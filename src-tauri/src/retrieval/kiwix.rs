//! Reading kiwix-serve's search answers.
//!
//! Checked against kiwix-tools 3.8.2:
//! - `/search?books.name=<book>&pattern=<words>&format=xml` answers RSS. All
//!   words must match. Searching several archives in different languages at
//!   once is refused with 400, so each archive is searched on its own.
//! - `/suggest?content=<book>&term=<text>` answers JSON title matches. It
//!   works without a full-text index. (`books.name=` gives 404 here.)

use quick_xml::events::Event;
use quick_xml::Reader;
use reqwest::Url;
use serde::Deserialize;

/// One article a search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub title: String,
    /// The path inside the book, as kiwix-serve writes it in links.
    pub path: String,
}

pub fn search_url(base: &str, book: &str, words: &[String], count: usize) -> Url {
    let mut url = Url::parse(&format!("{base}/search")).expect("a loopback URL is valid");
    url.query_pairs_mut()
        .append_pair("books.name", book)
        .append_pair("pattern", &words.join(" "))
        .append_pair("format", "xml")
        .append_pair("pageLength", &count.to_string());
    url
}

pub fn suggest_url(base: &str, book: &str, term: &str, count: usize) -> Url {
    let mut url = Url::parse(&format!("{base}/suggest")).expect("a loopback URL is valid");
    url.query_pairs_mut()
        .append_pair("content", book)
        .append_pair("term", term)
        .append_pair("count", &count.to_string());
    url
}

/// The URL of an article on kiwix-serve.
pub fn content_url(base: &str, book: &str, path: &str) -> String {
    format!("{base}/content/{book}/{path}")
}

/// MediaWiki pages that are not articles: portals, categories, help and the
/// like. Some archives (Vikidia) include them, and they are navigation.
const NON_ARTICLE_PREFIXES: &[&str] = &[
    "Portal:",
    "Category:",
    "Template:",
    "Help:",
    "File:",
    "Special:",
    "Talk:",
    "User:",
    "Wikipedia:",
    "Vikidia:",
    "Project:",
    "MediaWiki:",
    "Module:",
];

/// Whether a path is an article rather than a navigation page.
pub fn is_article(path: &str) -> bool {
    let decoded = path.replace("%3A", ":").replace("%3a", ":");
    !NON_ARTICLE_PREFIXES
        .iter()
        .any(|prefix| decoded.starts_with(prefix))
}

/// The articles in a search answer, best first. Links to other books, and
/// navigation pages, are ignored.
pub fn parse_search(xml: &str, book: &str) -> Result<Vec<Hit>, String> {
    let prefix = format!("/content/{book}/");
    let mut reader = Reader::from_str(xml);
    let mut hits = Vec::new();
    let mut in_item = false;
    let mut field: Option<&'static str> = None;
    let (mut title, mut link) = (String::new(), String::new());

    loop {
        match reader
            .read_event()
            .map_err(|e| format!("the search answer could not be read: {e}"))?
        {
            Event::Start(start) => match start.local_name().as_ref() {
                b"item" => {
                    in_item = true;
                    title.clear();
                    link.clear();
                }
                // `<book><title>` inside an item names the archive, not the article.
                b"book" => field = Some("book"),
                b"title" if in_item && field != Some("book") => field = Some("title"),
                b"link" if in_item => field = Some("link"),
                _ => {}
            },
            Event::Text(text) => {
                let value = text.decode().map_err(|e| e.to_string())?;
                match field {
                    Some("title") => title.push_str(&value),
                    Some("link") => link.push_str(&value),
                    _ => {}
                }
            }
            Event::GeneralRef(reference) => {
                let name = reference.decode().map_err(|e| e.to_string())?;
                let value = match reference.resolve_char_ref().ok().flatten() {
                    Some(c) => c.to_string(),
                    None => quick_xml::escape::resolve_predefined_entity(&name)
                        .unwrap_or_default()
                        .to_owned(),
                };
                match field {
                    Some("title") => title.push_str(&value),
                    Some("link") => link.push_str(&value),
                    _ => {}
                }
            }
            Event::End(end) => match end.local_name().as_ref() {
                b"item" => {
                    in_item = false;
                    if let Some(path) = link.trim().strip_prefix(&prefix) {
                        if !path.is_empty() && is_article(path) {
                            hits.push(Hit {
                                title: title.trim().to_owned(),
                                path: path.to_owned(),
                            });
                        }
                    }
                }
                b"book" => field = None,
                b"title" | b"link" if field != Some("book") => field = None,
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(hits)
}

#[derive(Deserialize)]
struct Suggestion {
    value: String,
    kind: String,
    path: Option<String>,
}

/// The articles in a suggestion answer. Its paths are not URL-encoded, so
/// they are encoded here to match search links.
pub fn parse_suggest(json: &str) -> Result<Vec<Hit>, String> {
    let suggestions: Vec<Suggestion> = serde_json::from_str(json)
        .map_err(|e| format!("the suggestions could not be read: {e}"))?;
    Ok(suggestions
        .into_iter()
        .filter(|s| s.kind == "path" && s.path.as_deref().is_some_and(is_article))
        .filter_map(|s| {
            let path = s.path?;
            Some(Hit {
                title: s.value,
                path: encode_path(&path),
            })
        })
        .collect())
}

/// Percent-encode each segment of a path, keeping the slashes.
fn encode_path(path: &str) -> String {
    path.split('/')
        .map(|segment| {
            let mut url = Url::parse("http://x/").expect("valid");
            url.path_segments_mut().expect("has a path").push(segment);
            url.path().trim_start_matches('/').to_owned()
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOOK: &str = "vikidia_en_all_nopic_2026-09a";

    #[test]
    fn reads_a_recorded_search_answer() {
        let hits = parse_search(include_str!("fixtures/search_water_cycle.xml"), BOOK).unwrap();
        let shape: Vec<_> = hits
            .iter()
            .map(|h| (h.title.as_str(), h.path.as_str()))
            .collect();
        assert_eq!(
            shape,
            [
                ("Hydrology", "Hydrology"),
                ("Water", "Water"),
                ("The Rhine Gold", "The_Rhine_Gold"),
                ("Evaporation", "Evaporation"),
                ("Nile", "Nile"),
            ]
        );
    }

    #[test]
    fn the_archive_title_inside_an_item_is_not_the_article_title() {
        let xml = r#"<rss><channel><title>Search: x</title><item><title>Rivers &amp; Seas</title>
            <link>/content/b/Rivers_%26_Seas</link><description>..</description>
            <book><title>Vikidia</title></book><wordCount>10</wordCount></item></channel></rss>"#;
        let hits = parse_search(xml, "b").unwrap();
        assert_eq!(
            hits,
            [Hit {
                title: "Rivers & Seas".to_owned(),
                path: "Rivers_%26_Seas".to_owned()
            }]
        );
    }

    #[test]
    fn navigation_pages_are_not_articles() {
        assert!(!is_article("Portal:Water/Tools"));
        assert!(!is_article("Portal%3AWater"));
        assert!(!is_article("Category:Rivers"));
        assert!(is_article("Water"));
        assert!(is_article("Human_body"));
        assert!(
            is_article("Star_Wars:_A_New_Hope"),
            "a colon later in a title is fine"
        );

        let xml = r#"<rss><channel><item><title>Portal:Water</title><link>/content/b/Portal:Water</link></item>
            <item><title>Water</title><link>/content/b/Water</link></item></channel></rss>"#;
        let hits = parse_search(xml, "b").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, "Water");
    }

    #[test]
    fn an_empty_answer_has_no_hits_and_garbage_is_an_error() {
        let empty = "<rss><channel><title>Search: zz</title></channel></rss>";
        assert!(parse_search(empty, "b").unwrap().is_empty());
        assert!(parse_suggest("not json").is_err());
    }

    #[test]
    fn reads_title_suggestions_and_encodes_their_paths() {
        let hits = parse_suggest(include_str!("fixtures/suggest_volcan.json")).unwrap();
        let shape: Vec<_> = hits
            .iter()
            .map(|h| (h.title.as_str(), h.path.as_str()))
            .collect();
        // kiwix-serve writes these paths with underscores, which need no encoding.
        assert_eq!(
            shape,
            [
                ("Volcano", "Volcano"),
                ("List of active volcanos", "List_of_active_volcanos")
            ]
        );
    }

    #[test]
    fn suggestion_paths_with_special_characters_are_encoded_like_links() {
        let json = r#"[{"value":"A & B","label":"x","kind":"path","path":"Wiki/A & B?"}]"#;
        let hits = parse_suggest(json).unwrap();
        assert_eq!(hits[0].path, "Wiki/A%20&%20B%3F");
    }

    #[test]
    fn builds_urls_with_every_word_and_the_book() {
        let url = search_url(
            "http://127.0.0.1:9",
            BOOK,
            &["water".to_owned(), "cycle".to_owned()],
            8,
        );
        assert_eq!(
            url.as_str(),
            "http://127.0.0.1:9/search?books.name=vikidia_en_all_nopic_2026-09a&pattern=water+cycle&format=xml&pageLength=8"
        );
        assert_eq!(
            suggest_url("http://127.0.0.1:9", BOOK, "volcan", 5).as_str(),
            "http://127.0.0.1:9/suggest?content=vikidia_en_all_nopic_2026-09a&term=volcan&count=5"
        );
        assert_eq!(
            content_url("http://h", "b", "A%20B"),
            "http://h/content/b/A%20B"
        );
    }
}
