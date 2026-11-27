//! A tiny HTTP server for download tests. It serves one file and its
//! `.sha256`, honours range requests the way Kiwix mirrors do, and can be
//! told to misbehave on the next request.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

use crate::zim;

/// Something the server does wrong on the next request for the file.
#[derive(Debug, Clone, Copy)]
pub enum Fault {
    /// Send this many body bytes, then cut the connection.
    DropAfter(usize),
    /// Send this many body bytes, then go quiet until `release`.
    StallAfter(usize),
    /// Answer 200 with the whole file whatever range was asked for.
    IgnoreRange,
    /// Answer with this status and no body.
    Status(u16),
}

struct State {
    content: Vec<u8>,
    sha256: Mutex<Option<String>>,
    faults: Mutex<VecDeque<Fault>>,
    /// The `Range` header of each request for the file ("-" if none).
    file_requests: Mutex<Vec<String>>,
    checksum_requests: AtomicUsize,
    released: CancellationToken,
}

pub struct TestServer {
    addr: SocketAddr,
    state: Arc<State>,
    accepting: tokio::task::JoinHandle<()>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.accepting.abort();
        self.state.released.cancel();
    }
}

impl TestServer {
    /// `len` bytes that start like a ZIM archive and are otherwise noise.
    pub fn zim_content(len: usize) -> Vec<u8> {
        let mut bytes = zim::MAGIC.to_vec();
        bytes.extend_from_slice(&[6, 0, 3, 0]);
        let mut state: u32 = 0x1234_5678;
        while bytes.len() < len {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            bytes.push((state >> 24) as u8);
        }
        bytes.truncate(len);
        bytes
    }

    pub async fn start(content: Vec<u8>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let sha256 = Sha256::digest(&content)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let state = Arc::new(State {
            content,
            sha256: Mutex::new(Some(sha256)),
            faults: Mutex::new(VecDeque::new()),
            file_requests: Mutex::new(Vec::new()),
            checksum_requests: AtomicUsize::new(0),
            released: CancellationToken::new(),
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

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    pub fn content(&self) -> &[u8] {
        &self.state.content
    }

    /// The real checksum of the content.
    pub fn sha256(&self) -> String {
        Sha256::digest(&self.state.content)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// Change what `.sha256` answers; `None` makes it a 404.
    pub fn publish_sha256(&self, sha256: Option<String>) {
        *self.state.sha256.lock().unwrap() = sha256;
    }

    pub fn inject(&self, fault: Fault) {
        self.state.faults.lock().unwrap().push_back(fault);
    }

    /// Let stalled responses carry on.
    pub fn release(&self) {
        self.state.released.cancel();
    }

    pub fn file_requests(&self) -> Vec<String> {
        self.state.file_requests.lock().unwrap().clone()
    }

    pub fn checksum_requests(&self) -> usize {
        self.state.checksum_requests.load(Ordering::SeqCst)
    }
}

async fn serve(mut stream: TcpStream, state: Arc<State>) {
    let mut request = Vec::new();
    let mut buffer = [0u8; 1024];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(n) => request.extend_from_slice(&buffer[..n]),
        }
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let range = request.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("range")
            .then(|| value.trim().to_owned())
    });

    if path.ends_with(".sha256") {
        state.checksum_requests.fetch_add(1, Ordering::SeqCst);
        let published = state.sha256.lock().unwrap().clone();
        match published {
            Some(hash) => {
                respond(
                    &mut stream,
                    "200 OK",
                    &[],
                    format!("{hash}  book.zim\n").as_bytes(),
                )
                .await
            }
            None => respond(&mut stream, "404 Not Found", &[], b"").await,
        }
        return;
    }

    state
        .file_requests
        .lock()
        .unwrap()
        .push(range.clone().unwrap_or_else(|| "-".to_owned()));
    let fault = state.faults.lock().unwrap().pop_front();

    if let Some(Fault::Status(code)) = fault {
        let reason = match code {
            404 => "Not Found",
            503 => "Service Unavailable",
            _ => "Error",
        };
        respond(&mut stream, &format!("{code} {reason}"), &[], b"").await;
        return;
    }

    let len = state.content.len();
    let start = match (&fault, &range) {
        (Some(Fault::IgnoreRange), _) | (_, None) => None,
        (_, Some(range)) => range
            .strip_prefix("bytes=")
            .and_then(|r| r.split('-').next())
            .and_then(|s| s.parse::<usize>().ok()),
    };

    let (status, headers, body) = match start {
        Some(start) if start >= len => {
            let headers = [format!("Content-Range: bytes */{len}")];
            respond(&mut stream, "416 Range Not Satisfiable", &headers, b"").await;
            return;
        }
        Some(start) => (
            "206 Partial Content",
            vec![format!("Content-Range: bytes {start}-{}/{len}", len - 1)],
            &state.content[start..],
        ),
        None => ("200 OK", Vec::new(), &state.content[..]),
    };

    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n",
        body.len()
    );
    for header in &headers {
        head.push_str(header);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    if stream.write_all(head.as_bytes()).await.is_err() {
        return;
    }

    match fault {
        Some(Fault::DropAfter(n)) => {
            let _ = stream.write_all(&body[..n.min(body.len())]).await;
            let _ = stream.flush().await;
            // Dropping the stream here cuts the response short.
        }
        Some(Fault::StallAfter(n)) => {
            let n = n.min(body.len());
            let _ = stream.write_all(&body[..n]).await;
            let _ = stream.flush().await;
            state.released.cancelled().await;
            let _ = stream.write_all(&body[n..]).await;
            let _ = stream.shutdown().await;
        }
        _ => {
            let _ = stream.write_all(body).await;
            let _ = stream.shutdown().await;
        }
    }
}

async fn respond(stream: &mut TcpStream, status: &str, headers: &[String], body: &[u8]) {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for header in headers {
        head.push_str(header);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body).await;
    let _ = stream.shutdown().await;
}
