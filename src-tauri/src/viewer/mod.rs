//! The viewer proxy: a loopback-only HTTP server that sits between the
//! article viewer and kiwix-serve.
//!
//! Articles are shown in an iframe on a different origin from the Ember
//! window, so the app cannot see which page a tab is on or what was
//! clicked. The proxy adds one script to every HTML page (`bridge.js`) that
//! reports this back. It also gives the viewer an address that stays the
//! same when kiwix-serve restarts on another port.
//!
//! Everything else is passed through untouched and unbuffered, including
//! range requests, redirects and kiwix-serve's own Content-Security-Policy,
//! which keeps archived pages from loading anything off the machine.

use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use hyper::body::Incoming;
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;

type Body = reqwest::Body;

const BRIDGE_PATH: &str = "/__ember__/bridge.js";
const BRIDGE_JS: &str = include_str!("bridge.js");
const BRIDGE_TAG: &str = "<script src=\"/__ember__/bridge.js\"></script>";

/// How far into a page to look for where the script goes.
const INJECT_SEARCH_LIMIT: usize = 64 * 1024;

/// Request headers passed on to kiwix-serve. `Accept-Encoding` is left out
/// on purpose: HTML has to arrive uncompressed to be edited.
const FORWARDED_REQUEST_HEADERS: [HeaderName; 5] = [
    header::RANGE,
    header::IF_NONE_MATCH,
    header::IF_MODIFIED_SINCE,
    header::ACCEPT,
    header::ACCEPT_LANGUAGE,
];

/// Response headers that describe one connection, not the content.
const HOP_BY_HOP: [HeaderName; 4] = [
    header::CONNECTION,
    header::TRANSFER_ENCODING,
    header::UPGRADE,
    header::CONTENT_LENGTH,
];

/// Shown while kiwix-serve is not answering, e.g. during the second it
/// takes to restart after the library changed. It reloads itself.
const STARTING_PAGE: &str = concat!(
    "<!doctype html><html><head><meta charset=\"utf-8\">",
    "<meta name=\"ember-transient\" content=\"1\">",
    "<title>Starting…</title>",
    "<script src=\"/__ember__/bridge.js\"></script>",
    "<style>html{color-scheme:dark}body{margin:0;height:100vh;display:grid;place-items:center;",
    "background:#0f0f11;color:#71717a;font:13px system-ui,sans-serif}</style></head>",
    "<body><p>The library server is starting…</p>",
    "<script>setTimeout(function(){location.reload()},700)</script></body></html>"
);

/// Sent instead of a PDF when a tab navigates to one. The webview cannot
/// display PDFs itself; this page's bridge script tells the app, which shows
/// the file in its own PDF viewer (fetching it without this substitution).
const PDF_PAGE: &str = concat!(
    "<!doctype html><html><head><meta charset=\"utf-8\">",
    "<meta name=\"ember-pdf\" content=\"1\"><title></title>",
    "<script src=\"/__ember__/bridge.js\"></script></head><body></body></html>"
);

/// Tells the proxy which port kiwix-serve is on right now, if it is ready.
pub type Upstream = Arc<dyn Fn() -> Option<u16> + Send + Sync>;

struct State {
    port: u16,
    upstream: Upstream,
    http: reqwest::Client,
    /// Whether pages should start out with the dark rendering.
    dark: Arc<AtomicBool>,
}

pub struct ViewerProxy {
    port: u16,
    dark: Arc<AtomicBool>,
    accepting: tokio::task::JoinHandle<()>,
}

impl Drop for ViewerProxy {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

impl ViewerProxy {
    /// Start listening on a free loopback port. Must be called from within
    /// the Tokio runtime.
    pub fn start(upstream: Upstream, dark: bool) -> std::io::Result<Self> {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let listener = TcpListener::from_std(listener)?;
        let port = listener.local_addr()?.port();

        let http = reqwest::Client::builder()
            .no_proxy()
            // Redirects go back to the viewer so its address follows them.
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(2))
            .build()
            .map_err(std::io::Error::other)?;
        let dark = Arc::new(AtomicBool::new(dark));
        let state = Arc::new(State {
            port,
            upstream,
            http,
            dark: dark.clone(),
        });

        let accepting = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                let state = state.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |request| handle(state.clone(), request));
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Ok(Self {
            port,
            dark,
            accepting,
        })
    }

    /// Choose how pages loaded from now on start out. Pages already open
    /// are switched by the app itself.
    pub fn set_dark(&self, dark: bool) {
        self.dark.store(dark, Ordering::Relaxed);
    }

    /// The origin article URLs are built on, e.g. `http://127.0.0.1:43210`.
    pub fn origin(&self) -> String {
        format!(
            "http://{}",
            SocketAddr::from((Ipv4Addr::LOCALHOST, self.port))
        )
    }
}

async fn handle(
    state: Arc<State>,
    request: Request<Incoming>,
) -> Result<Response<Body>, Infallible> {
    Ok(respond(&state, request).await)
}

async fn respond(state: &State, request: Request<Incoming>) -> Response<Body> {
    // A page on some other site must not be able to reach the archives by
    // pointing a host name at 127.0.0.1.
    if !host_is_ours(request.headers(), state.port) {
        return plain(
            StatusCode::FORBIDDEN,
            "This server only answers on its loopback address.",
        );
    }
    let method = request.method().clone();
    if method != Method::GET && method != Method::HEAD {
        return plain(StatusCode::METHOD_NOT_ALLOWED, "Only reading is supported.");
    }

    if request.uri().path() == BRIDGE_PATH {
        return Response::builder()
            .header(header::CONTENT_TYPE, "text/javascript; charset=utf-8")
            // Never cached: it carries the current dark setting.
            .header(header::CACHE_CONTROL, "no-store")
            .body(Body::from(bridge_script(
                state.dark.load(Ordering::Relaxed),
            )))
            .expect("a static response is valid");
    }

    let Some(kiwix_port) = (state.upstream)() else {
        return starting();
    };
    let path_and_query = request
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/");
    let url = format!("http://127.0.0.1:{kiwix_port}{path_and_query}");

    let navigation = is_navigation(request.headers());
    let mut forwarded = state.http.request(method.clone(), url);
    for name in &FORWARDED_REQUEST_HEADERS {
        if let Some(value) = request.headers().get(name) {
            forwarded = forwarded.header(name, value);
        }
    }
    let upstream = match forwarded.send().await {
        Ok(upstream) => upstream,
        // kiwix-serve is between two lives.
        Err(_) => return starting(),
    };

    let status = upstream.status();
    let mut headers = HeaderMap::new();
    for (name, value) in upstream.headers() {
        if !HOP_BY_HOP.contains(name) {
            headers.append(name, value.clone());
        }
    }
    // Let the app's PDF viewer see how much of a file it was given.
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("Accept-Ranges, Content-Length, Content-Range"),
    );

    let content_type = upstream
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim_start().to_ascii_lowercase())
        .unwrap_or_default();
    let is_html = content_type.starts_with("text/html");

    // A tab that navigates to a PDF gets a page that hands it to the app's
    // PDF viewer. What a file is comes from its content type, never its name.
    if navigation
        && method == Method::GET
        && status == StatusCode::OK
        && content_type.starts_with("application/pdf")
    {
        return Response::builder()
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header(header::CACHE_CONTROL, "no-store")
            .body(Body::from(PDF_PAGE))
            .expect("a static response is valid");
    }

    // Every complete page gets the script, error pages included, so the app
    // always knows where a tab ended up. A partial response (a range) or one
    // without a body (a redirect, "not modified") must not be touched.
    let whole_page =
        status == StatusCode::OK || status.is_client_error() || status.is_server_error();
    let body = if is_html && whole_page && method == Method::GET {
        match upstream.bytes().await {
            Ok(page) => {
                let page = inject_bridge(&page);
                headers.insert(header::CONTENT_LENGTH, HeaderValue::from(page.len()));
                Body::from(page)
            }
            Err(_) => return starting(),
        }
    } else {
        if let Some(length) = upstream.headers().get(header::CONTENT_LENGTH) {
            headers.insert(header::CONTENT_LENGTH, length.clone());
        }
        if method == Method::HEAD {
            Body::from("")
        } else {
            // Streamed through as it arrives; archives hold large media.
            Body::from(upstream)
        }
    };

    let mut response = Response::new(body);
    *response.status_mut() = status;
    *response.headers_mut() = headers;
    response
}

/// True if the request is a tab or frame loading a document, as opposed to
/// a page fetching a resource. Browsers say so in `Sec-Fetch-Dest`; without
/// it, a document load is recognised by asking for HTML.
fn is_navigation(headers: &HeaderMap) -> bool {
    let text = |name: HeaderName| headers.get(name).and_then(|value| value.to_str().ok());
    match text(HeaderName::from_static("sec-fetch-dest")) {
        Some(dest) => matches!(dest, "document" | "iframe" | "frame"),
        None => text(header::ACCEPT).is_some_and(|accept| accept.contains("text/html")),
    }
}

/// The bridge script, told whether to start dark. Sending the setting with
/// the script, which runs before the page is painted, avoids a white flash.
fn bridge_script(dark: bool) -> String {
    format!("window.__emberDark = {dark};\n{BRIDGE_JS}")
}

/// True if the request was addressed to this server's own loopback address.
fn host_is_ours(headers: &HeaderMap, port: u16) -> bool {
    let Some(host) = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

fn plain(status: StatusCode, message: &'static str) -> Response<Body> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from(message))
        .expect("a static response is valid")
}

fn starting() -> Response<Body> {
    Response::builder()
        .status(StatusCode::SERVICE_UNAVAILABLE)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::RETRY_AFTER, "1")
        .body(Body::from(STARTING_PAGE))
        .expect("a static response is valid")
}

/// Add the bridge script to a page so that it runs before anything else:
/// right after `<head>` if there is one, else after `<html>`, else at the
/// very start. Works on bytes, so the page's encoding does not matter.
fn inject_bridge(page: &[u8]) -> Vec<u8> {
    let searched = &page[..page.len().min(INJECT_SEARCH_LIMIT)];
    let at = end_of_open_tag(searched, b"head")
        .or_else(|| end_of_open_tag(searched, b"html"))
        .unwrap_or(0);

    let mut out = Vec::with_capacity(page.len() + BRIDGE_TAG.len());
    out.extend_from_slice(&page[..at]);
    out.extend_from_slice(BRIDGE_TAG.as_bytes());
    out.extend_from_slice(&page[at..]);
    out
}

/// The index just past the `>` of the first `<name ...>` tag, matching the
/// name case-insensitively and as a whole word (`<head>` but not `<header>`).
fn end_of_open_tag(page: &[u8], name: &[u8]) -> Option<usize> {
    let mut from = 0;
    while let Some(offset) = page[from..].iter().position(|&b| b == b'<') {
        let start = from + offset;
        let after_name = start + 1 + name.len();
        let rest = page.get(start + 1..after_name)?;
        if rest.eq_ignore_ascii_case(name) {
            match page.get(after_name) {
                Some(b'>') => return Some(after_name + 1),
                Some(b) if b.is_ascii_whitespace() || *b == b'/' => {
                    let close = page[after_name..].iter().position(|&b| b == b'>')?;
                    return Some(after_name + close + 1);
                }
                _ => {}
            }
        }
        from = start + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU16;
    use std::sync::Mutex;

    fn injected(page: &str) -> String {
        String::from_utf8(inject_bridge(page.as_bytes())).unwrap()
    }

    #[test]
    fn puts_the_script_first_in_the_head() {
        assert_eq!(
            injected("<!DOCTYPE html><html><head><title>A</title></head><body>x</body></html>"),
            format!("<!DOCTYPE html><html><head>{BRIDGE_TAG}<title>A</title></head><body>x</body></html>")
        );
    }

    #[test]
    fn copes_with_attributes_and_upper_case() {
        assert_eq!(
            injected("<HTML lang=en><HEAD\n data-x=\"1\"><META charset=utf-8>"),
            format!("<HTML lang=en><HEAD\n data-x=\"1\">{BRIDGE_TAG}<META charset=utf-8>")
        );
    }

    #[test]
    fn a_header_element_is_not_the_head() {
        assert_eq!(
            injected("<html><body><header>Top</header></body></html>"),
            format!("<html>{BRIDGE_TAG}<body><header>Top</header></body></html>")
        );
    }

    #[test]
    fn falls_back_to_the_very_start() {
        assert_eq!(
            injected("<p>bare fragment</p>"),
            format!("{BRIDGE_TAG}<p>bare fragment</p>")
        );
        assert_eq!(injected(""), BRIDGE_TAG);
    }

    #[test]
    fn leaves_bytes_that_are_not_utf8_alone() {
        let mut page = b"<html><head>".to_vec();
        page.extend_from_slice(&[0xff, 0xfe, 0x00, 0xe9]);
        let out = inject_bridge(&page);
        assert!(out.ends_with(&[0xff, 0xfe, 0x00, 0xe9]));
        assert_eq!(out.len(), page.len() + BRIDGE_TAG.len());
    }

    #[test]
    fn only_answers_to_its_own_loopback_address() {
        let host = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::HOST, HeaderValue::from_str(value).unwrap());
            headers
        };
        assert!(host_is_ours(&host("127.0.0.1:4000"), 4000));
        assert!(host_is_ours(&host("localhost:4000"), 4000));
        assert!(!host_is_ours(&host("127.0.0.1:4001"), 4000));
        assert!(!host_is_ours(&host("evil.example:4000"), 4000));
        assert!(!host_is_ours(&host("127.0.0.1"), 4000));
        assert!(!host_is_ours(&HeaderMap::new(), 4000));
    }

    // --- against a stand-in for kiwix-serve ----------------------------------

    const ARTICLE: &str = "<html><head><title>Mati</title></head><body>water</body></html>";

    /// A request kiwix-serve got: path and query, `Range`, and whether it
    /// asked for compression.
    type SeenRequest = (String, Option<String>, bool);

    /// A stand-in for kiwix-serve that records the requests it gets.
    struct FakeKiwix {
        port: u16,
        seen: Arc<Mutex<Vec<SeenRequest>>>,
        accepting: tokio::task::JoinHandle<()>,
    }

    impl Drop for FakeKiwix {
        fn drop(&mut self) {
            self.accepting.abort();
        }
    }

    impl FakeKiwix {
        async fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let seen = Arc::new(Mutex::new(Vec::new()));
            let log = seen.clone();
            let accepting = tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let log = log.clone();
                    tokio::spawn(async move {
                        let service = service_fn(move |request: Request<Incoming>| {
                            let log = log.clone();
                            async move { Ok::<_, Infallible>(Self::answer(&log, request)) }
                        });
                        let _ = hyper::server::conn::http1::Builder::new()
                            .serve_connection(TokioIo::new(stream), service)
                            .await;
                    });
                }
            });
            Self {
                port,
                seen,
                accepting,
            }
        }

        fn answer(log: &Mutex<Vec<SeenRequest>>, request: Request<Incoming>) -> Response<Body> {
            let range = request
                .headers()
                .get(header::RANGE)
                .map(|v| v.to_str().unwrap().to_owned());
            let wants_compression = request.headers().contains_key(header::ACCEPT_ENCODING);
            let target = request.uri().to_string();
            log.lock()
                .unwrap()
                .push((target.clone(), range.clone(), wants_compression));

            let media: Vec<u8> = (0..=255u8).cycle().take(5000).collect();
            match request.uri().path() {
                "/content/book/Mati" => Response::builder()
                    .header(header::CONTENT_TYPE, "text/html")
                    .header(header::ETAG, "\"abc/Z\"")
                    .header(
                        header::CONTENT_SECURITY_POLICY,
                        "default-src 'self' data: blob: about: 'unsafe-inline' 'unsafe-eval'; sandbox allow-scripts",
                    )
                    .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                    .body(Body::from(ARTICLE))
                    .unwrap(),
                "/content/book/" => Response::builder()
                    .status(StatusCode::FOUND)
                    .header(header::LOCATION, "/content/book/Mati")
                    .body(Body::from(""))
                    .unwrap(),
                "/content/book/clip.webm" => match range.as_deref() {
                    Some("bytes=100-199") => Response::builder()
                        .status(StatusCode::PARTIAL_CONTENT)
                        .header(header::CONTENT_TYPE, "video/webm")
                        .header(header::CONTENT_RANGE, "bytes 100-199/5000")
                        .header(header::ACCEPT_RANGES, "bytes")
                        .body(Body::from(media[100..200].to_vec()))
                        .unwrap(),
                    _ => Response::builder()
                        .header(header::CONTENT_TYPE, "video/webm")
                        .header(header::ACCEPT_RANGES, "bytes")
                        .body(Body::from(media))
                        .unwrap(),
                },
                "/content/book/manual" => Response::builder()
                    .header(header::CONTENT_TYPE, "application/pdf")
                    .header(header::ACCEPT_RANGES, "bytes")
                    .body(Body::from("%PDF-1.4 pretend"))
                    .unwrap(),
                "/content/book/Long" => match range.as_deref() {
                    Some("bytes=6-11") => Response::builder()
                        .status(StatusCode::PARTIAL_CONTENT)
                        .header(header::CONTENT_TYPE, "text/html")
                        .header(header::CONTENT_RANGE, "bytes 6-11/63")
                        .body(Body::from(ARTICLE.as_bytes()[6..12].to_vec()))
                        .unwrap(),
                    _ => Response::builder()
                        .status(StatusCode::NOT_MODIFIED)
                        .header(header::CONTENT_TYPE, "text/html")
                        .body(Body::from(""))
                        .unwrap(),
                },
                "/search" => Response::builder()
                    .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
                    .body(Body::from(format!("<html><body>{target}</body></html>")))
                    .unwrap(),
                _ => Response::builder()
                    .status(StatusCode::NOT_FOUND)
                    .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
                    .body(Body::from("<html><head></head><body>Not found</body></html>"))
                    .unwrap(),
            }
        }
    }

    struct Setup {
        kiwix: FakeKiwix,
        proxy: ViewerProxy,
        /// Which port the proxy believes kiwix-serve is on; 0 means not ready.
        kiwix_port: Arc<AtomicU16>,
        http: reqwest::Client,
    }

    impl Setup {
        async fn new() -> Self {
            let kiwix = FakeKiwix::start().await;
            let kiwix_port = Arc::new(AtomicU16::new(kiwix.port));
            let current = kiwix_port.clone();
            let proxy = ViewerProxy::start(
                Arc::new(move || Some(current.load(Ordering::SeqCst)).filter(|port| *port != 0)),
                false,
            )
            .unwrap();
            let http = reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap();
            Self {
                kiwix,
                proxy,
                kiwix_port,
                http,
            }
        }

        async fn get(&self, path: &str) -> reqwest::Response {
            let url = format!("{}{path}", self.proxy.origin());
            self.http.get(url).send().await.unwrap()
        }
    }

    #[tokio::test]
    async fn serves_articles_with_the_bridge_added_and_headers_kept() {
        let s = Setup::new().await;
        let response = s.get("/content/book/Mati").await;

        assert_eq!(response.status(), StatusCode::OK);
        let headers = response.headers().clone();
        let body = response.text().await.unwrap();
        assert_eq!(
            body,
            format!("<html><head>{BRIDGE_TAG}<title>Mati</title></head><body>water</body></html>")
        );
        assert_eq!(
            headers[header::CONTENT_LENGTH].to_str().unwrap(),
            body.len().to_string(),
            "the length accounts for the added script"
        );
        assert_eq!(headers[header::ETAG], "\"abc/Z\"");
        assert!(headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .starts_with("default-src 'self'"));

        // HTML must reach the proxy uncompressed to be edited.
        let seen = s.kiwix.seen.lock().unwrap().clone();
        assert_eq!(seen, [("/content/book/Mati".to_owned(), None, false)]);
    }

    #[tokio::test]
    async fn serves_the_bridge_script_itself() {
        let s = Setup::new().await;
        let response = s.get(BRIDGE_PATH).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/javascript"));
        assert_eq!(
            response.text().await.unwrap(),
            format!("window.__emberDark = false;\n{BRIDGE_JS}")
        );
        assert!(s.kiwix.seen.lock().unwrap().is_empty(), "not forwarded");
    }

    #[tokio::test]
    async fn the_bridge_script_carries_the_current_dark_setting() {
        let s = Setup::new().await;
        s.proxy.set_dark(true);
        let script = s.get(BRIDGE_PATH).await.text().await.unwrap();
        assert!(
            script.starts_with("window.__emberDark = true;\n"),
            "{}",
            &script[..40]
        );

        s.proxy.set_dark(false);
        let script = s.get(BRIDGE_PATH).await.text().await.unwrap();
        assert!(script.starts_with("window.__emberDark = false;\n"));
    }

    #[tokio::test]
    async fn passes_redirects_back_instead_of_following_them() {
        let s = Setup::new().await;
        let response = s.get("/content/book/").await;
        assert_eq!(response.status(), StatusCode::FOUND);
        assert_eq!(response.headers()[header::LOCATION], "/content/book/Mati");
    }

    #[tokio::test]
    async fn passes_media_and_range_requests_through_untouched() {
        let s = Setup::new().await;
        let whole = s.get("/content/book/clip.webm").await;
        assert_eq!(whole.status(), StatusCode::OK);
        assert_eq!(whole.headers()[header::CONTENT_LENGTH], "5000");
        let bytes = whole.bytes().await.unwrap();
        assert_eq!(bytes.len(), 5000);
        assert_eq!(&bytes[..4], &[0, 1, 2, 3]);

        let url = format!("{}/content/book/clip.webm", s.proxy.origin());
        let part = s
            .http
            .get(url)
            .header(header::RANGE, "bytes=100-199")
            .send()
            .await
            .unwrap();
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(part.headers()[header::CONTENT_RANGE], "bytes 100-199/5000");
        assert_eq!(part.headers()[header::CONTENT_LENGTH], "100");
        assert!(part.headers()[header::ACCESS_CONTROL_EXPOSE_HEADERS]
            .to_str()
            .unwrap()
            .contains("Content-Range"));
        assert_eq!(part.bytes().await.unwrap()[0], 100);
    }

    #[tokio::test]
    async fn keeps_the_query_string() {
        let s = Setup::new().await;
        let body = s
            .get("/search?books.name=book&pattern=ray%20tracing&start=5")
            .await
            .text()
            .await
            .unwrap();
        assert!(
            body.contains("/search?books.name=book&pattern=ray%20tracing&start=5"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn error_pages_keep_their_status_and_report_too() {
        let s = Setup::new().await;
        let response = s.get("/content/nope/A").await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            response.text().await.unwrap(),
            format!("<html><head>{BRIDGE_TAG}</head><body>Not found</body></html>")
        );
    }

    #[tokio::test]
    async fn shows_a_self_reloading_page_while_kiwix_serve_is_away() {
        let s = Setup::new().await;

        // Not ready at all.
        s.kiwix_port.store(0, Ordering::SeqCst);
        let response = s.get("/content/book/Mati").await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let page = response.text().await.unwrap();
        assert!(page.contains("ember-transient"));
        assert!(page.contains("location.reload()"));

        // Said to be ready, but nothing is listening there yet.
        s.kiwix_port.store(9, Ordering::SeqCst);
        assert_eq!(
            s.get("/content/book/Mati").await.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );

        // Back again, on the same proxy address.
        s.kiwix_port.store(s.kiwix.port, Ordering::SeqCst);
        assert_eq!(s.get("/content/book/Mati").await.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn refuses_writes_and_foreign_host_names() {
        let s = Setup::new().await;
        let url = format!("{}/content/book/Mati", s.proxy.origin());

        let post = s.http.post(&url).body("x").send().await.unwrap();
        assert_eq!(post.status(), StatusCode::METHOD_NOT_ALLOWED);

        let rebound = s
            .http
            .get(&url)
            .header(header::HOST, "attacker.example")
            .send()
            .await
            .unwrap();
        assert_eq!(rebound.status(), StatusCode::FORBIDDEN);
        assert!(
            s.kiwix.seen.lock().unwrap().is_empty(),
            "neither reached kiwix-serve"
        );
    }

    #[tokio::test]
    async fn partial_and_bodiless_html_responses_are_left_exactly_as_they_are() {
        let s = Setup::new().await;
        let url = format!("{}/content/book/Long", s.proxy.origin());

        let part = s
            .http
            .get(&url)
            .header(header::RANGE, "bytes=6-11")
            .send()
            .await
            .unwrap();
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(part.headers()[header::CONTENT_RANGE], "bytes 6-11/63");
        assert_eq!(
            part.text().await.unwrap(),
            "<head>",
            "the six bytes asked for, nothing added"
        );

        let unchanged = s.http.get(&url).send().await.unwrap();
        assert_eq!(unchanged.status(), StatusCode::NOT_MODIFIED);
        assert!(unchanged.bytes().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_tab_navigating_to_a_pdf_gets_a_page_that_hands_it_to_the_app() {
        let s = Setup::new().await;
        let url = format!("{}/content/book/manual", s.proxy.origin());

        // The address has no .pdf in it: the content type decides.
        for (name, value) in [
            ("sec-fetch-dest", "iframe"),
            ("accept", "text/html,application/xhtml+xml"),
        ] {
            let page = s.http.get(&url).header(name, value).send().await.unwrap();
            assert_eq!(page.status(), StatusCode::OK);
            assert!(page.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/html"));
            let html = page.text().await.unwrap();
            assert!(
                html.contains("ember-pdf") && html.contains(BRIDGE_PATH),
                "{html}"
            );
        }

        // The PDF viewer fetching the same address gets the real file.
        for (name, value) in [("sec-fetch-dest", "empty"), ("accept", "*/*")] {
            let file = s.http.get(&url).header(name, value).send().await.unwrap();
            assert_eq!(file.headers()[header::CONTENT_TYPE], "application/pdf");
            assert_eq!(file.text().await.unwrap(), "%PDF-1.4 pretend");
        }
    }

    #[test]
    fn tells_document_loads_from_resource_fetches() {
        let headers = |pairs: &[(&'static str, &'static str)]| {
            let mut map = HeaderMap::new();
            for (name, value) in pairs {
                map.insert(
                    HeaderName::from_static(name),
                    HeaderValue::from_static(value),
                );
            }
            map
        };
        assert!(is_navigation(&headers(&[("sec-fetch-dest", "iframe")])));
        assert!(is_navigation(&headers(&[("sec-fetch-dest", "document")])));
        // When the browser says what it is, that wins over the Accept header.
        assert!(!is_navigation(&headers(&[
            ("sec-fetch-dest", "empty"),
            ("accept", "text/html")
        ])));
        assert!(!is_navigation(&headers(&[("sec-fetch-dest", "image")])));
        assert!(is_navigation(&headers(&[(
            "accept",
            "text/html,*/*;q=0.8"
        )])));
        assert!(!is_navigation(&headers(&[("accept", "*/*")])));
        assert!(!is_navigation(&headers(&[])));
    }

    #[tokio::test]
    async fn head_requests_carry_headers_but_no_body() {
        let s = Setup::new().await;
        let url = format!("{}/content/book/clip.webm", s.proxy.origin());
        let response = s.http.head(url).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "video/webm");
        assert!(response.bytes().await.unwrap().is_empty());
    }
}
