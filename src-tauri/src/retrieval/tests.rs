//! The retriever against a stand-in for kiwix-serve that serves real
//! archive pages and searches them the way kiwix-serve does: every word
//! must match.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;

struct Page {
    title: String,
    content_type: &'static str,
    body: String,
}

/// One archive's pages, by path.
type Library = HashMap<String, Page>;

struct FakeKiwix {
    base: String,
    requests: Arc<Mutex<Vec<String>>>,
    accepting: tokio::task::JoinHandle<()>,
}

impl Drop for FakeKiwix {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

fn page(title: &str, body: &str) -> Page {
    Page {
        title: title.to_owned(),
        content_type: "text/html; charset=utf-8",
        body: body.to_owned(),
    }
}

fn simple_page(title: &str, paragraphs: &[&str]) -> Page {
    let body: String = paragraphs.iter().map(|p| format!("<p>{p}</p>")).collect();
    page(
        title,
        &format!(
            "<html><head><title>{title}</title></head><body><main>{body}</main></body></html>"
        ),
    )
}

impl FakeKiwix {
    async fn start(books: HashMap<&'static str, Library>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let books = Arc::new(books);
        let log = requests.clone();
        let accepting = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let (books, log) = (books.clone(), log.clone());
                tokio::spawn(async move {
                    let mut buffer = vec![0u8; 8192];
                    let n = stream.read(&mut buffer).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buffer[..n]).into_owned();
                    let target = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    log.lock().unwrap().push(target.clone());
                    let (status, content_type, body) = answer(&books, &target);
                    let response = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                    let _ = stream.write_all(body.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        Self {
            base,
            requests,
            accepting,
        }
    }

    fn base_source(&self) -> KiwixBase {
        let base = self.base.clone();
        Arc::new(move || Some(base.clone()))
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

fn answer(
    books: &HashMap<&'static str, Library>,
    target: &str,
) -> (&'static str, &'static str, String) {
    let url = reqwest::Url::parse(&format!("http://x{target}")).unwrap();
    let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
    let words_of = |text: &str| -> Vec<String> {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    };

    match url.path() {
        "/search" => {
            let book = &query["books.name"];
            let Some(library) = books.get(book.as_str()) else {
                return ("400 Bad Request", "text/plain", "no such book".to_owned());
            };
            let wanted = words_of(&query["pattern"]);
            let mut items = String::new();
            let mut paths: Vec<&String> = library.keys().collect();
            paths.sort();
            for path in paths {
                let page = &library[path];
                if page.content_type != "text/html; charset=utf-8" {
                    continue;
                }
                let words = words_of(&page.body);
                if wanted.iter().all(|w| words.contains(w)) {
                    items.push_str(&format!(
                        "<item><title>{}</title><link>/content/{book}/{path}</link><book><title>Lib</title></book></item>",
                        page.title
                    ));
                }
            }
            (
                "200 OK",
                "application/rss+xml",
                format!("<rss><channel><title>Search</title>{items}</channel></rss>"),
            )
        }
        "/suggest" => {
            let library = &books[query["content"].as_str()];
            let term = query["term"].to_lowercase();
            let mut out = Vec::new();
            for (path, page) in library {
                if page.title.to_lowercase().contains(&term) {
                    out.push(format!(
                        r#"{{"value":"{}","label":"x","kind":"path","path":"{}"}}"#,
                        page.title, path
                    ));
                }
            }
            ("200 OK", "application/json", format!("[{}]", out.join(",")))
        }
        path => {
            let mut parts = path.trim_start_matches("/content/").splitn(2, '/');
            let (book, page_path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            match books.get(book).and_then(|library| library.get(page_path)) {
                Some(page) => ("200 OK", page.content_type, page.body.clone()),
                None => (
                    "404 Not Found",
                    "text/html",
                    "<html>missing</html>".to_owned(),
                ),
            }
        }
    }
}

fn vikidia() -> Library {
    let mut library = Library::new();
    library.insert(
        "Water".to_owned(),
        page("Water", include_str!("fixtures/vikidia_water.html")),
    );
    library.insert(
        "Hydrology".to_owned(),
        page("Hydrology", include_str!("fixtures/vikidia_article.html")),
    );
    library.insert(
        "Volcano".to_owned(),
        simple_page(
            "Volcano",
            &["A volcano is an opening in the crust where lava and ash erupt."],
        ),
    );
    library.insert(
        "Manual.pdf".to_owned(),
        Page {
            title: "Manual".to_owned(),
            content_type: "application/pdf",
            body: "%PDF-1.4 water water water".to_owned(),
        },
    );
    library
}

fn book(library_id: &str, title: &str, book_name: &str) -> Book {
    Book {
        library_id: library_id.to_owned(),
        title: title.to_owned(),
        book_name: book_name.to_owned(),
        has_fulltext_index: Some(true),
    }
}

/// A retriever with fixed limits, so each test reads as one call.
struct Limited {
    retriever: Retriever,
    params: RetrievalParams,
}

impl Limited {
    async fn retrieve(&self, books: &[Book], query: &str) -> Result<Vec<Source>, String> {
        self.retriever
            .retrieve_with(books, query, self.params)
            .await
    }
}

fn retriever(kiwix: &FakeKiwix, params: RetrievalParams) -> Limited {
    Limited {
        retriever: Retriever::new(
            reqwest::Client::builder().no_proxy().build().unwrap(),
            kiwix.base_source(),
        ),
        params,
    }
}

#[tokio::test]
async fn finds_cites_and_quotes_the_paragraph_that_answers() {
    let kiwix = FakeKiwix::start(HashMap::from([("vikidia", vikidia())])).await;
    let sources = retriever(&kiwix, RetrievalParams::default())
        .retrieve(
            &[book("lib-v", "Vikidia", "vikidia")],
            "How much of the human body is water?",
        )
        .await
        .unwrap();

    assert!(!sources.is_empty());
    let first = &sources[0];
    assert_eq!(first.number, 1);
    assert_eq!(first.title, "Water");
    assert_eq!(first.path, "Water");
    assert_eq!(
        (first.library_id.as_str(), first.library_title.as_str()),
        ("lib-v", "Vikidia")
    );
    assert!(first.excerpt.contains("65%"), "{}", first.excerpt);
    let numbers: Vec<u32> = sources.iter().map(|s| s.number).collect();
    assert_eq!(numbers, (1..=sources.len() as u32).collect::<Vec<_>>());
}

#[tokio::test]
async fn when_no_article_has_every_word_each_word_is_searched_on_its_own() {
    let kiwix = FakeKiwix::start(HashMap::from([("vikidia", vikidia())])).await;
    let sources = retriever(&kiwix, RetrievalParams::default())
        .retrieve(
            &[book("lib-v", "Vikidia", "vikidia")],
            "volcano lava and water rain",
        )
        .await
        .unwrap();

    let titles: Vec<&str> = sources.iter().map(|s| s.title.as_str()).collect();
    assert!(titles.contains(&"Volcano"), "{titles:?}");
    assert!(titles.contains(&"Water"), "{titles:?}");
    let searches = kiwix
        .requests()
        .iter()
        .filter(|r| r.starts_with("/search"))
        .count();
    assert!(
        searches > 1,
        "the all-words search found little, so words were searched one by one"
    );
}

#[tokio::test]
async fn an_archive_without_a_full_text_index_is_searched_by_title() {
    let kiwix = FakeKiwix::start(HashMap::from([("vikidia", vikidia())])).await;
    let mut titles_only = book("lib-v", "Vikidia", "vikidia");
    titles_only.has_fulltext_index = Some(false);
    let sources = retriever(&kiwix, RetrievalParams::default())
        .retrieve(&[titles_only], "Tell me about the volcano")
        .await
        .unwrap();

    assert_eq!(sources[0].title, "Volcano");
    assert!(
        kiwix.requests().iter().all(|r| !r.starts_with("/search")),
        "{:?}",
        kiwix.requests()
    );
    assert!(kiwix.requests().iter().any(|r| r.starts_with("/suggest")));
}

#[tokio::test]
async fn nothing_relevant_gives_no_sources() {
    let kiwix = FakeKiwix::start(HashMap::from([("vikidia", vikidia())])).await;
    let sources = retriever(&kiwix, RetrievalParams::default())
        .retrieve(
            &[book("lib-v", "Vikidia", "vikidia")],
            "quantum chromodynamics",
        )
        .await
        .unwrap();
    assert!(sources.is_empty());

    let none = retriever(&kiwix, RetrievalParams::default())
        .retrieve(&[], "water")
        .await
        .unwrap();
    assert!(none.is_empty(), "no libraries to search");
}

#[tokio::test]
async fn pdfs_are_skipped_because_their_text_cannot_be_read() {
    let mut only_pdf = Library::new();
    only_pdf.insert(
        "Manual.pdf".to_owned(),
        Page {
            title: "Water manual".to_owned(),
            content_type: "application/pdf",
            body: "%PDF water".to_owned(),
        },
    );
    let kiwix = FakeKiwix::start(HashMap::from([("pdfs", only_pdf)])).await;
    let mut titles_only = book("lib-p", "PDFs", "pdfs");
    titles_only.has_fulltext_index = Some(false);
    let sources = retriever(&kiwix, RetrievalParams::default())
        .retrieve(&[titles_only], "water manual")
        .await
        .unwrap();
    assert!(sources.is_empty());
    assert!(
        kiwix.requests().iter().any(|r| r.contains("Manual.pdf")),
        "it was looked at"
    );
}

#[tokio::test]
async fn with_several_libraries_each_one_gets_a_say() {
    let mut rivers = Library::new();
    rivers.insert(
        "Nile".to_owned(),
        simple_page(
            "Nile",
            &["The Nile carries water north through Egypt to the sea."],
        ),
    );
    let kiwix = FakeKiwix::start(HashMap::from([("vikidia", vikidia()), ("rivers", rivers)])).await;
    let sources = retriever(&kiwix, RetrievalParams::default())
        .retrieve(
            &[
                book("lib-v", "Vikidia", "vikidia"),
                book("lib-r", "Rivers", "rivers"),
            ],
            "water",
        )
        .await
        .unwrap();
    let libraries: HashSet<&str> = sources.iter().map(|s| s.library_id.as_str()).collect();
    assert_eq!(libraries, HashSet::from(["lib-v", "lib-r"]));
}

#[tokio::test]
async fn the_quoted_text_stays_within_the_budget() {
    let kiwix = FakeKiwix::start(HashMap::from([("vikidia", vikidia())])).await;
    let params = RetrievalParams {
        max_articles: 5,
        budget_chars: 800,
    };
    let sources = retriever(&kiwix, params)
        .retrieve(&[book("lib-v", "Vikidia", "vikidia")], "water")
        .await
        .unwrap();
    assert!(!sources.is_empty());
    let quoted: usize = sources
        .iter()
        .flat_map(|s| s.excerpt.split("\n\n"))
        .map(|p| p.chars().count())
        .sum();
    assert!(quoted <= 800, "{quoted}");
}

#[tokio::test]
async fn an_unreachable_library_server_is_an_error_not_an_empty_answer() {
    let down: KiwixBase = Arc::new(|| None);
    let retriever = Retriever::new(reqwest::Client::new(), down);
    let error = retriever
        .retrieve_with(&[book("l", "L", "b")], "water", RetrievalParams::default())
        .await
        .unwrap_err();
    assert_eq!(error, "The library server is not running.");
}

#[test]
fn fetching_is_shared_fairly_between_archives() {
    assert_eq!(per_book_share(5, 1), 10);
    assert_eq!(per_book_share(5, 2), 10);
    assert_eq!(per_book_share(5, 4), 5);
    assert_eq!(per_book_share(5, 10), 3, "at least three each");
}

#[test]
fn merging_favours_articles_found_by_more_words() {
    let hit = |p: &str| Hit {
        title: p.to_owned(),
        path: p.to_owned(),
    };
    let merged = merge_by_agreement(&[vec![hit("A"), hit("B")], vec![hit("C"), hit("B")]]);
    let order: Vec<&str> = merged.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(order, ["B", "A", "C"]);
}

#[test]
fn scopes_round_trip_through_their_names() {
    for scope in [SourceScope::Active, SourceScope::All, SourceScope::Off] {
        assert_eq!(SourceScope::parse(scope.as_str()), Some(scope));
    }
    assert_eq!(SourceScope::parse("everything"), None);
}
