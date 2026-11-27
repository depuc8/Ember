//! A stand-in for llama-server in chat tests. It records each request and
//! answers with a scripted reply, streamed the way llama-server streams.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// What the model does when it has sent its words.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Ending {
    /// Finish normally: a finish chunk, then `[DONE]`.
    Finish,
    /// Stay silent with the connection open, like a model still thinking.
    Hang,
    /// Close the connection without finishing.
    Drop,
}

#[derive(Debug, Clone)]
pub struct Reply {
    status: u16,
    /// For an error status, or a whole (not streamed) answer, the body.
    body: String,
    /// Answer with `body` as JSON in one piece instead of streaming.
    whole: bool,
    words: Vec<String>,
    ending: Ending,
}

impl Reply {
    /// Stream these pieces of text, then finish.
    pub fn words(words: &[&str]) -> Self {
        Self {
            status: 200,
            body: String::new(),
            words: words.iter().map(|w| (*w).to_owned()).collect(),
            ending: Ending::Finish,
            whole: false,
        }
    }

    /// Answer in one piece, as llama-server does when `stream` is false.
    pub fn completion(content: &str) -> Self {
        let body = serde_json::json!({
            "choices": [{ "index": 0, "message": { "role": "assistant", "content": content }, "finish_reason": "stop" }],
            "object": "chat.completion",
        });
        Self {
            status: 200,
            body: body.to_string(),
            words: Vec::new(),
            ending: Ending::Finish,
            whole: true,
        }
    }

    pub fn then_hang(mut self) -> Self {
        self.ending = Ending::Hang;
        self
    }

    pub fn then_drop(mut self) -> Self {
        self.ending = Ending::Drop;
        self
    }

    /// Answer with an error status and this body.
    pub fn error(status: u16, body: &str) -> Self {
        Self {
            status,
            body: body.to_owned(),
            words: Vec::new(),
            ending: Ending::Finish,
            whole: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Recorded {
    pub authorization: Option<String>,
    pub body: serde_json::Value,
}

struct State {
    replies: Mutex<VecDeque<Reply>>,
    requests: Mutex<Vec<Recorded>>,
    /// How many times a client closed the connection on a hanging reply.
    disconnects: AtomicUsize,
}

pub struct TestModel {
    addr: SocketAddr,
    state: Arc<State>,
    accepting: tokio::task::JoinHandle<()>,
}

impl Drop for TestModel {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

impl TestModel {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(State {
            replies: Mutex::new(VecDeque::new()),
            requests: Mutex::new(Vec::new()),
            disconnects: AtomicUsize::new(0),
        });
        let shared = state.clone();
        let accepting = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(stream, shared.clone()));
            }
        });
        Self {
            addr,
            state,
            accepting,
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Queue the reply to the next request.
    pub fn reply(&self, reply: Reply) {
        self.state.replies.lock().unwrap().push_back(reply);
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.state.requests.lock().unwrap().clone()
    }

    pub fn disconnects(&self) -> usize {
        self.state.disconnects.load(Ordering::SeqCst)
    }
}

fn chunk(delta: serde_json::Value, finish: Option<&str>) -> String {
    let payload = serde_json::json!({
        "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }],
        "object": "chat.completion.chunk",
    });
    format!("data: {payload}\n\n")
}

async fn serve(mut stream: TcpStream, state: Arc<State>) {
    // Read the head, then exactly as many body bytes as it announces.
    let mut received = Vec::new();
    let mut buffer = [0u8; 4096];
    let head_end = loop {
        if let Some(at) = received.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(n) => received.extend_from_slice(&buffer[..n]),
        }
    };
    let head = String::from_utf8_lossy(&received[..head_end]).into_owned();
    let header = |name: &str| {
        head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name)
                .then(|| value.trim().to_owned())
        })
    };
    let length: usize = header("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    while received.len() < head_end + length {
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(n) => received.extend_from_slice(&buffer[..n]),
        }
    }
    let body = serde_json::from_slice(&received[head_end..head_end + length])
        .unwrap_or(serde_json::Value::Null);
    state.requests.lock().unwrap().push(Recorded {
        authorization: header("authorization"),
        body,
    });

    let reply = state
        .replies
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or_else(|| Reply::error(500, "no reply was scripted for this request"));

    if reply.status != 200 || reply.whole {
        let reason = match reply.status {
            200 => "OK",
            400 => "Bad Request",
            401 => "Unauthorized",
            _ => "Internal Server Error",
        };
        let response = format!(
            "HTTP/1.1 {} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            reply.status,
            reply.body.len(),
            reply.body
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
        return;
    }

    // No Content-Length: the body lasts until the connection closes, which
    // is how the pieces can be sent one by one.
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
    if stream.write_all(head.as_bytes()).await.is_err() {
        return;
    }
    let first = chunk(
        serde_json::json!({ "role": "assistant", "content": null }),
        None,
    );
    let _ = stream.write_all(first.as_bytes()).await;
    for word in &reply.words {
        let piece = chunk(serde_json::json!({ "content": word }), None);
        if stream.write_all(piece.as_bytes()).await.is_err() {
            return;
        }
        let _ = stream.flush().await;
        tokio::time::sleep(Duration::from_millis(2)).await;
    }

    match reply.ending {
        Ending::Finish => {
            let last = chunk(serde_json::json!({}), Some("stop"));
            let _ = stream.write_all(last.as_bytes()).await;
            let _ = stream.write_all(b"data: [DONE]\n\n").await;
            let _ = stream.shutdown().await;
        }
        Ending::Drop => {
            // Dropping the stream closes the connection mid-answer.
        }
        Ending::Hang => {
            // Wait for the client to go away; a read of zero bytes is that.
            loop {
                match stream.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            state.disconnects.fetch_add(1, Ordering::SeqCst);
        }
    }
}
