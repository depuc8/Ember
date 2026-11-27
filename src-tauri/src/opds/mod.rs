//! Parsing OPDS (Atom) feeds as served by kiwix-serve and by the online
//! Kiwix catalog. Both use the same format: `/catalog/v2/entries` lists
//! books, `/catalog/v2/languages` and `/catalog/v2/categories` list filters.
//!
//! The parser is written against real responses from kiwix-tools 3.8.2 and
//! library.kiwix.org; trimmed copies are in `fixtures/`.

use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Feed {
    pub total_results: Option<u64>,
    pub start_index: Option<u64>,
    pub items_per_page: Option<u64>,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    /// The book's UUID, without the `urn:uuid:` prefix.
    pub id: String,
    pub title: String,
    pub summary: String,
    /// ISO 639-3 codes. A book can be in several languages. In a language
    /// feed this holds the one code the entry stands for.
    pub languages: Vec<String>,
    pub name: String,
    pub flavour: String,
    pub category: String,
    pub tags: Vec<String>,
    pub article_count: Option<u64>,
    pub media_count: Option<u64>,
    /// Publication date as given (RFC 3339), if it is a usable date.
    pub issued: Option<String>,
    pub author: String,
    pub publisher: String,
    /// Where the book's content is served, e.g. `/content/wikipedia_en_100_2026-08`.
    pub content_href: Option<String>,
    /// The acquisition link. In the online catalog this is a `.meta4` metalink.
    pub download_href: Option<String>,
    pub download_size: Option<u64>,
    /// Number of books, in a language feed.
    pub count: Option<u64>,
}

impl Entry {
    /// Whether the archive carries a full-text search index, as declared by
    /// its `_ftindex` tag. `None` if the tag is absent.
    pub fn has_fulltext_index(&self) -> Option<bool> {
        self.tags.iter().find_map(|tag| match tag.as_str() {
            "_ftindex:yes" | "_ftindex" => Some(true),
            "_ftindex:no" => Some(false),
            _ => None,
        })
    }

    /// The last path segment of `content_href`: the name kiwix-serve serves
    /// the book under.
    pub fn book_name(&self) -> Option<&str> {
        let href = self.content_href.as_deref()?;
        href.trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
    }
}

#[derive(Debug, thiserror::Error)]
#[error("the catalog response could not be read: {0}")]
pub struct ParseError(String);

pub fn parse_feed(xml: &str) -> Result<Feed, ParseError> {
    let mut reader = Reader::from_str(xml);
    let mut feed = Feed::default();
    // Local names of the elements we are inside, outermost first.
    let mut path: Vec<String> = Vec::new();
    let mut entry: Option<Entry> = None;
    let mut text = String::new();
    let mut saw_feed = false;

    loop {
        let event = reader
            .read_event()
            .map_err(|e| ParseError(format!("{e} at byte {}", reader.buffer_position())))?;
        match event {
            Event::Start(start) => {
                let name = local_name(&start);
                if path.is_empty() {
                    if name != "feed" {
                        return Err(ParseError(format!("expected <feed>, found <{name}>")));
                    }
                    saw_feed = true;
                } else if name == "entry" && path.len() == 1 {
                    entry = Some(Entry::default());
                } else if name == "link" {
                    if let Some(entry) = entry.as_mut() {
                        read_link(&start, entry)?;
                    }
                }
                path.push(name);
                text.clear();
            }
            Event::Empty(start) => {
                if path.is_empty() {
                    return Err(ParseError("expected <feed>".to_owned()));
                }
                if local_name(&start) == "link" {
                    if let Some(entry) = entry.as_mut() {
                        read_link(&start, entry)?;
                    }
                }
            }
            Event::Text(t) => {
                text.push_str(&t.decode().map_err(|e| ParseError(e.to_string()))?);
            }
            Event::CData(t) => {
                text.push_str(&t.decode().map_err(|e| ParseError(e.to_string()))?);
            }
            Event::GeneralRef(reference) => {
                if let Some(ch) = reference
                    .resolve_char_ref()
                    .map_err(|e| ParseError(e.to_string()))?
                {
                    text.push(ch);
                } else {
                    let name = reference.decode().map_err(|e| ParseError(e.to_string()))?;
                    match resolve_predefined_entity(&name) {
                        Some(value) => text.push_str(value),
                        None => return Err(ParseError(format!("unknown entity &{name};"))),
                    }
                }
            }
            Event::End(_) => {
                let Some(name) = path.pop() else {
                    return Err(ParseError("unbalanced closing tag".to_owned()));
                };
                let value = text.trim();
                if name == "entry" && path.len() == 1 {
                    if let Some(finished) = entry.take() {
                        feed.entries.push(finished);
                    }
                } else if let Some(current) = entry.as_mut() {
                    let parent = path.last().map(String::as_str).unwrap_or_default();
                    read_entry_field(current, parent, &name, value);
                } else if path.len() == 1 {
                    match name.as_str() {
                        "totalResults" => feed.total_results = value.parse().ok(),
                        "startIndex" => feed.start_index = value.parse().ok(),
                        "itemsPerPage" => feed.items_per_page = value.parse().ok(),
                        _ => {}
                    }
                }
                text.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }

    if !saw_feed {
        return Err(ParseError("the response is not an OPDS feed".to_owned()));
    }
    if !path.is_empty() {
        return Err(ParseError(
            "the response ended in the middle of the feed".to_owned(),
        ));
    }
    Ok(feed)
}

fn local_name(start: &BytesStart<'_>) -> String {
    String::from_utf8_lossy(start.local_name().as_ref()).into_owned()
}

fn read_entry_field(entry: &mut Entry, parent: &str, name: &str, value: &str) {
    match (parent, name) {
        ("entry", "id") => entry.id = value.strip_prefix("urn:uuid:").unwrap_or(value).to_owned(),
        ("entry", "title") => entry.title = value.to_owned(),
        ("entry", "summary") => entry.summary = value.to_owned(),
        // `<language>` in book entries, `<dc:language>` in the language feed.
        ("entry", "language") => entry.languages = split_list(value, ','),
        ("entry", "name") => entry.name = value.to_owned(),
        ("entry", "flavour") => entry.flavour = value.to_owned(),
        ("entry", "category") => entry.category = value.to_owned(),
        ("entry", "tags") => entry.tags = split_list(value, ';'),
        ("entry", "articleCount") => entry.article_count = value.parse().ok(),
        ("entry", "mediaCount") => entry.media_count = value.parse().ok(),
        ("entry", "count") => entry.count = value.parse().ok(),
        ("entry", "issued") => entry.issued = usable_date(value),
        ("author", "name") => entry.author = value.to_owned(),
        ("publisher", "name") => entry.publisher = value.to_owned(),
        _ => {}
    }
}

fn read_link(start: &BytesStart<'_>, entry: &mut Entry) -> Result<(), ParseError> {
    let (mut rel, mut kind, mut href, mut length) = (None, None, None, None);
    for attribute in start.attributes() {
        let attribute = attribute.map_err(|e| ParseError(e.to_string()))?;
        let value = attribute
            .unescape_value()
            .map_err(|e| ParseError(e.to_string()))?
            .into_owned();
        match attribute.key.local_name().as_ref() {
            b"rel" => rel = Some(value),
            b"type" => kind = Some(value),
            b"href" => href = Some(value),
            b"length" => length = value.parse::<u64>().ok(),
            _ => {}
        }
    }
    let rel = rel.unwrap_or_default();
    let kind = kind.unwrap_or_default();
    if rel.starts_with("http://opds-spec.org/acquisition") {
        entry.download_href = href;
        entry.download_size = length;
    } else if rel.is_empty() && kind == "text/html" {
        entry.content_href = href;
    }
    Ok(())
}

fn split_list(value: &str, separator: char) -> Vec<String> {
    value
        .split(separator)
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

/// kiwix-serve prints `T00:00:00Z` for a book without a date. Keep only
/// values that start with a real `YYYY-MM-DD`.
fn usable_date(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let looks_like_date = bytes.len() >= 10
        && bytes[..10].iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            _ => b.is_ascii_digit(),
        });
    looks_like_date.then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONLINE_ENTRIES: &str = include_str!("fixtures/online_entries.xml");
    const ONLINE_LANGUAGES: &str = include_str!("fixtures/online_languages.xml");
    const ONLINE_CATEGORIES: &str = include_str!("fixtures/online_categories.xml");
    const LOCAL_ENTRIES: &str = include_str!("fixtures/local_entries.xml");

    #[test]
    fn parses_a_page_of_the_online_catalog() {
        let feed = parse_feed(ONLINE_ENTRIES).unwrap();
        assert_eq!(feed.total_results, Some(65));
        assert_eq!(feed.start_index, Some(0));
        assert_eq!(feed.items_per_page, Some(2));
        assert_eq!(feed.entries.len(), 2);

        let first = &feed.entries[0];
        assert_eq!(first.id, "dd8a2bd2-c05b-ac6c-8074-6c30e14803fb");
        assert_eq!(first.title, "Wikipedia 100");
        assert_eq!(first.summary, "Top one hundred Wikipedia articles");
        assert_eq!(first.languages, ["eng"]);
        assert_eq!(first.name, "wikipedia_en_100");
        assert_eq!(first.flavour, "");
        assert_eq!(first.category, "wikipedia");
        assert_eq!(first.article_count, Some(5056));
        assert_eq!(first.media_count, Some(4122));
        assert_eq!(first.issued.as_deref(), Some("2026-08-20T00:00:00Z"));
        assert_eq!(first.author, "Wikipedia");
        assert_eq!(first.publisher, "openZIM");
        assert_eq!(first.has_fulltext_index(), Some(true));
        assert_eq!(
            first.download_href.as_deref(),
            Some("https://lb.download.kiwix.org/zim/wikipedia/wikipedia_en_100_2026-08.zim.meta4")
        );
        assert_eq!(first.download_size, Some(333_430_784));
        assert_eq!(first.book_name(), Some("wikipedia_en_100_2026-08"));

        let second = &feed.entries[1];
        assert_eq!(second.title, "Football by Wikipedia");
        assert_eq!(second.flavour, "maxi");
        assert_eq!(second.download_size, Some(3_989_071_872));
    }

    #[test]
    fn the_feed_title_and_id_do_not_leak_into_entries() {
        let feed = parse_feed(ONLINE_ENTRIES).unwrap();
        assert!(feed.entries.iter().all(|e| !e.title.contains("Filtered")));
        assert!(feed.entries.iter().all(|e| e.id.len() == 36));
    }

    #[test]
    fn parses_what_the_local_kiwix_serve_reports() {
        let feed = parse_feed(LOCAL_ENTRIES).unwrap();
        assert_eq!(feed.total_results, Some(2));
        let ids: Vec<_> = feed.entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "3e2460aa-0edf-7448-5221-3f00d30cd557",
                "71b38aa8-a034-4525-b24f-77ada19c76a6"
            ]
        );

        let wikipedia = &feed.entries[0];
        assert_eq!(wikipedia.title, "Wikipedia");
        assert_eq!(wikipedia.languages, ["kcg"]);
        assert_eq!(wikipedia.article_count, Some(2625));
        assert_eq!(wikipedia.has_fulltext_index(), Some(true));
        assert_eq!(
            wikipedia.content_href.as_deref(),
            Some("/content/wikipedia_kcg_all_maxi_2026-07")
        );
        assert_eq!(
            wikipedia.book_name(),
            Some("wikipedia_kcg_all_maxi_2026-07")
        );
        // A local book has nothing to download.
        assert_eq!(wikipedia.download_href, None);

        let medicine = &feed.entries[1];
        assert_eq!(medicine.title, "Military Medicine");
        assert_eq!(medicine.author, "-");
        assert_eq!(
            medicine.book_name(),
            Some("irp.fas.org_en_military-medicine_2026-05")
        );
        assert!(medicine.tags.contains(&"preppers".to_owned()));
    }

    #[test]
    fn parses_the_language_list() {
        let feed = parse_feed(ONLINE_LANGUAGES).unwrap();
        let languages: Vec<_> = feed
            .entries
            .iter()
            .map(|e| (e.title.as_str(), e.languages[0].as_str(), e.count))
            .collect();
        assert_eq!(
            languages,
            [
                ("Abkhazian", "abk", Some(2)),
                ("Achinese", "ace", Some(2)),
                ("Adyghe", "ady", Some(2)),
            ]
        );
    }

    #[test]
    fn parses_the_category_list() {
        let feed = parse_feed(ONLINE_CATEGORIES).unwrap();
        let titles: Vec<_> = feed.entries.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles[..2], ["gutenberg", "iFixit"]);
    }

    fn feed_with(entry_body: &str) -> String {
        format!(
            "<?xml version=\"1.0\"?><feed xmlns=\"http://www.w3.org/2005/Atom\" xmlns:dc=\"http://purl.org/dc/terms/\">\
             <title>t</title><entry>{entry_body}</entry></feed>"
        )
    }

    #[test]
    fn decodes_entities_without_losing_the_spaces_around_them() {
        let feed = parse_feed(&feed_with(
            "<title>Tom &amp; Jerry &lt;3 &#233;t&#xe9; &quot;ok&quot;</title>\
             <link type=\"text/html\" href=\"/content/a?x=1&amp;y=2\"/>",
        ))
        .unwrap();
        assert_eq!(feed.entries[0].title, "Tom & Jerry <3 été \"ok\"");
        assert_eq!(
            feed.entries[0].content_href.as_deref(),
            Some("/content/a?x=1&y=2")
        );
    }

    #[test]
    fn splits_several_languages_and_ignores_empty_tags() {
        let feed = parse_feed(&feed_with(
            "<language>eng, ara,spa</language><tags>;wikipedia;;_ftindex:no;</tags>",
        ))
        .unwrap();
        assert_eq!(feed.entries[0].languages, ["eng", "ara", "spa"]);
        assert_eq!(feed.entries[0].tags, ["wikipedia", "_ftindex:no"]);
        assert_eq!(feed.entries[0].has_fulltext_index(), Some(false));
    }

    #[test]
    fn a_missing_ftindex_tag_is_unknown_not_false() {
        let feed = parse_feed(&feed_with("<tags>wikipedia</tags>")).unwrap();
        assert_eq!(feed.entries[0].has_fulltext_index(), None);
    }

    #[test]
    fn the_placeholder_date_of_an_undated_book_is_dropped() {
        // What kiwix-serve 3.8.2 prints when a book has no date.
        let feed = parse_feed(&feed_with("<dc:issued>T00:00:00Z</dc:issued>")).unwrap();
        assert_eq!(feed.entries[0].issued, None);
    }

    #[test]
    fn an_empty_feed_has_no_entries() {
        let feed = parse_feed(
            "<feed xmlns=\"http://www.w3.org/2005/Atom\"><title>All Entries</title></feed>",
        )
        .unwrap();
        assert!(feed.entries.is_empty());
        assert_eq!(feed.total_results, None);
    }

    #[test]
    fn rejects_things_that_are_not_feeds() {
        for bad in [
            "",
            "<html><body>301 Moved Permanently</body></html>",
            "not xml at all",
            "<feed><entry><title>cut off",
        ] {
            assert!(parse_feed(bad).is_err(), "should reject {bad:?}");
        }
    }
}
