use std::collections::VecDeque;
use std::sync::Mutex;

use serde::Serialize;

use crate::timeutil;

/// Longest line kept; anything longer is cut so one runaway line cannot
/// balloon memory or the log drawer.
const MAX_LINE_CHARS: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LogStream {
    Stdout,
    Stderr,
    /// Lines written by Ember itself about the helper's lifecycle.
    Ember,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LogLine {
    /// Increases by one per line and never repeats, so the UI can ask for
    /// "everything after N".
    pub seq: u64,
    pub time: String,
    pub stream: LogStream,
    pub text: String,
}

/// The most recent output of one helper process.
pub struct LogBuffer {
    capacity: usize,
    inner: Mutex<Inner>,
}

struct Inner {
    lines: VecDeque<LogLine>,
    next_seq: u64,
}

impl LogBuffer {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            inner: Mutex::new(Inner {
                lines: VecDeque::with_capacity(capacity.min(1024)),
                next_seq: 1,
            }),
        }
    }

    pub fn push(&self, stream: LogStream, text: &str) {
        let text = text.trim_end_matches(['\r', '\n']);
        let text = match text.char_indices().nth(MAX_LINE_CHARS) {
            Some((cut, _)) => format!("{}…", &text[..cut]),
            None => text.to_owned(),
        };

        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let seq = inner.next_seq;
        inner.next_seq += 1;
        if inner.lines.len() == self.capacity {
            inner.lines.pop_front();
        }
        inner.lines.push_back(LogLine {
            seq,
            time: timeutil::now_rfc3339(),
            stream,
            text,
        });
    }

    /// Lines with a sequence number greater than `after`, oldest first.
    pub fn since(&self, after: u64) -> Vec<LogLine> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .lines
            .iter()
            .filter(|line| line.seq > after)
            .cloned()
            .collect()
    }

    /// The sequence number of the newest line, or 0 if nothing was logged yet.
    pub fn latest_seq(&self) -> u64 {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.next_seq - 1
    }

    /// The newest non-empty line a process printed after line `after`, for
    /// error messages. Passing the `latest_seq` taken just before a launch
    /// keeps output from earlier runs out of the answer.
    pub fn last_process_line(&self, after: u64) -> Option<String> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .lines
            .iter()
            .rev()
            .take_while(|line| line.seq > after)
            .find(|line| line.stream != LogStream::Ember && !line.text.trim().is_empty())
            .map(|line| line.text.trim().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_newest_lines() {
        let logs = LogBuffer::new(3);
        for i in 1..=5 {
            logs.push(LogStream::Stdout, &format!("line {i}"));
        }
        let lines = logs.since(0);
        let texts: Vec<_> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["line 3", "line 4", "line 5"]);
        assert_eq!(lines.iter().map(|l| l.seq).collect::<Vec<_>>(), [3, 4, 5]);
    }

    #[test]
    fn since_returns_only_newer_lines() {
        let logs = LogBuffer::new(10);
        logs.push(LogStream::Stdout, "a");
        logs.push(LogStream::Stderr, "b");
        logs.push(LogStream::Ember, "c");
        let texts: Vec<_> = logs.since(1).into_iter().map(|l| l.text).collect();
        assert_eq!(texts, ["b", "c"]);
        assert!(logs.since(3).is_empty());
    }

    #[test]
    fn strips_line_endings_and_cuts_overlong_lines() {
        let logs = LogBuffer::new(10);
        logs.push(LogStream::Stdout, "windows line\r\n");
        logs.push(LogStream::Stdout, &"é".repeat(MAX_LINE_CHARS + 50));
        let lines = logs.since(0);
        assert_eq!(lines[0].text, "windows line");
        assert_eq!(lines[1].text.chars().count(), MAX_LINE_CHARS + 1);
        assert!(lines[1].text.ends_with('…'));
    }

    #[test]
    fn last_process_line_ignores_ember_and_blank_lines() {
        let logs = LogBuffer::new(10);
        assert_eq!(logs.last_process_line(0), None);
        logs.push(LogStream::Stderr, "error: bad model file");
        logs.push(LogStream::Stdout, "   ");
        logs.push(LogStream::Ember, "process exited");
        assert_eq!(
            logs.last_process_line(0).as_deref(),
            Some("error: bad model file")
        );
    }

    #[test]
    fn last_process_line_does_not_reach_back_into_an_earlier_run() {
        let logs = LogBuffer::new(10);
        assert_eq!(logs.latest_seq(), 0);
        logs.push(LogStream::Stderr, "output of the previous run");
        let mark = logs.latest_seq();
        assert_eq!(mark, 1);
        logs.push(LogStream::Ember, "starting again");
        assert_eq!(logs.last_process_line(mark), None);
        logs.push(LogStream::Stdout, "output of this run");
        assert_eq!(
            logs.last_process_line(mark).as_deref(),
            Some("output of this run")
        );
    }
}
