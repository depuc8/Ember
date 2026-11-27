//! Reading a streamed chat completion: Server-Sent Events carrying
//! OpenAI-style chunks, as llama-server sends them.
//!
//! The format was recorded from llama.cpp build 12359; see
//! `fixtures/stream.sse`. Each event is one `data: {json}` line followed by
//! a blank line, the last JSON chunk carries token usage, and the stream
//! ends with `data: [DONE]`.

use serde::Deserialize;

/// Splits a byte stream into the `data` payloads of complete events. Bytes
/// may arrive cut anywhere, including in the middle of a line.
#[derive(Default)]
pub struct SseDecoder {
    /// Bytes of a line that has not ended yet.
    line: Vec<u8>,
    /// `data` lines of the event being read.
    data: Vec<String>,
}

impl SseDecoder {
    /// Feed the next bytes; returns the payload of every event they complete.
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<String> {
        let mut events = Vec::new();
        for &byte in chunk {
            if byte != b'\n' {
                self.line.push(byte);
                continue;
            }
            // Lines end in LF or CRLF. Both are ASCII, so a multi-byte
            // character is never split between two lines.
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            let line = String::from_utf8_lossy(&self.line).into_owned();
            self.line.clear();

            if line.is_empty() {
                // A blank line ends the event.
                if !self.data.is_empty() {
                    events.push(self.data.join("\n"));
                    self.data.clear();
                }
            } else if let Some(value) = line.strip_prefix("data:") {
                self.data
                    .push(value.strip_prefix(' ').unwrap_or(value).to_owned());
            }
            // Comments (":…") and other fields (event, id, retry) are not used.
        }
        events
    }
}

/// What one event means for the answer being written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    /// More text of the answer.
    Delta(String),
    /// The model stopped: "stop" at a natural end, "length" at the token limit.
    Finished(String),
    /// `[DONE]`: nothing more will come.
    Done,
}

#[derive(Deserialize)]
struct Chunk {
    #[serde(default)]
    choices: Vec<Choice>,
    error: Option<ErrorBody>,
}

#[derive(Deserialize)]
struct Choice {
    #[serde(default)]
    delta: Delta,
    finish_reason: Option<String>,
}

#[derive(Deserialize, Default)]
struct Delta {
    content: Option<String>,
}

#[derive(Deserialize)]
pub struct ErrorBody {
    pub message: String,
}

/// Interpret one event's payload. `Err` carries a message from the server
/// or says the payload could not be understood.
pub fn parse_event(data: &str) -> Result<Vec<StreamEvent>, String> {
    if data.trim() == "[DONE]" {
        return Ok(vec![StreamEvent::Done]);
    }
    let chunk: Chunk = serde_json::from_str(data)
        .map_err(|e| format!("The model sent something that could not be read ({e})"))?;
    if let Some(error) = chunk.error {
        return Err(error.message);
    }

    let mut events = Vec::new();
    for choice in chunk.choices {
        if let Some(text) = choice.delta.content.filter(|text| !text.is_empty()) {
            events.push(StreamEvent::Delta(text));
        }
        if let Some(reason) = choice.finish_reason {
            events.push(StreamEvent::Finished(reason));
        }
    }
    Ok(events)
}

/// The message in an error response body (`{"error":{"message":…}}`), if it
/// has that shape.
pub fn error_message(body: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Wrapper {
        error: ErrorBody,
    }
    serde_json::from_str::<Wrapper>(body)
        .ok()
        .map(|wrapper| wrapper.error.message)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real streamed answer from llama-server.
    const RECORDED: &str = include_str!("fixtures/stream.sse");

    fn answer(events: &[StreamEvent]) -> String {
        events
            .iter()
            .filter_map(|event| match event {
                StreamEvent::Delta(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn decode_all(chunks: &[&[u8]]) -> Vec<StreamEvent> {
        let mut decoder = SseDecoder::default();
        let mut events = Vec::new();
        for chunk in chunks {
            for data in decoder.feed(chunk) {
                events.extend(parse_event(&data).unwrap());
            }
        }
        events
    }

    #[test]
    fn reads_a_recorded_answer() {
        let events = decode_all(&[RECORDED.as_bytes()]);
        let text = answer(&events);
        assert!(text.starts_with("Water is"), "{text}");
        assert!(text.len() > 20, "{text}");
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, StreamEvent::Finished(_)))
                .count(),
            1
        );
        assert!(events.contains(&StreamEvent::Finished("stop".to_owned())));
        assert_eq!(events.last(), Some(&StreamEvent::Done));
    }

    #[test]
    fn the_answer_is_the_same_however_the_bytes_are_cut() {
        let whole = answer(&decode_all(&[RECORDED.as_bytes()]));
        for size in [1, 2, 3, 7, 64, 500] {
            let chunks: Vec<&[u8]> = RECORDED.as_bytes().chunks(size).collect();
            assert_eq!(
                answer(&decode_all(&chunks)),
                whole,
                "cut every {size} bytes"
            );
        }
    }

    #[test]
    fn multi_byte_characters_survive_being_cut_in_half() {
        let stream = "data: {\"choices\":[{\"delta\":{\"content\":\"été — 水\"},\"finish_reason\":null}]}\n\n";
        let whole = answer(&decode_all(&[stream.as_bytes()]));
        assert_eq!(whole, "été — 水");
        let bytes: Vec<&[u8]> = stream.as_bytes().chunks(1).collect();
        assert_eq!(answer(&decode_all(&bytes)), whole);
    }

    #[test]
    fn handles_crlf_comments_and_events_split_over_several_data_lines() {
        let mut decoder = SseDecoder::default();
        let events = decoder.feed(
            b": keep-alive\r\n\r\ndata: one\r\ndata: two\r\n\r\nevent: x\r\ndata:three\r\n\r\n",
        );
        assert_eq!(events, ["one\ntwo", "three"]);
    }

    #[test]
    fn an_unfinished_event_is_held_back_until_its_blank_line() {
        let mut decoder = SseDecoder::default();
        assert!(decoder
            .feed(b"data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"}")
            .is_empty());
        assert!(decoder.feed(b",\"finish_reason\":null}]}\n").is_empty());
        let events = decoder.feed(b"\n");
        assert_eq!(events.len(), 1);
        assert_eq!(
            parse_event(&events[0]).unwrap(),
            [StreamEvent::Delta("Hi".to_owned())]
        );
    }

    #[test]
    fn role_only_and_usage_only_chunks_add_no_text() {
        assert_eq!(
            parse_event(r#"{"choices":[{"finish_reason":null,"index":0,"delta":{"role":"assistant","content":null}}]}"#).unwrap(),
            []
        );
        assert_eq!(
            parse_event(r#"{"choices":[],"usage":{"completion_tokens":13,"prompt_tokens":22}}"#)
                .unwrap(),
            []
        );
    }

    #[test]
    fn a_final_chunk_can_carry_both_text_and_the_finish_reason() {
        assert_eq!(
            parse_event(r#"{"choices":[{"delta":{"content":"."},"finish_reason":"length"}]}"#)
                .unwrap(),
            [
                StreamEvent::Delta(".".to_owned()),
                StreamEvent::Finished("length".to_owned())
            ]
        );
    }

    #[test]
    fn an_error_inside_the_stream_is_reported_with_the_servers_words() {
        let error = parse_event(
            r#"{"error":{"code":500,"message":"context size exceeded","type":"server_error"}}"#,
        )
        .unwrap_err();
        assert_eq!(error, "context size exceeded");
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        assert!(parse_event("{not json")
            .unwrap_err()
            .contains("could not be read"));
    }

    #[test]
    fn reads_the_message_from_an_error_response() {
        assert_eq!(
            error_message(r#"{"error":{"message":"Invalid API Key","type":"authentication_error","code":401}}"#)
                .as_deref(),
            Some("Invalid API Key")
        );
        assert_eq!(error_message("<html>502</html>"), None);
    }
}
