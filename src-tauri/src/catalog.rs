//! The online Kiwix catalog: searching it and listing its filters.
//!
//! This is the only part of Ember, besides downloads, that talks to the
//! internet. Checked against library.kiwix.org, which redirects to
//! opds.library.kiwix.org and accepts `q`, `lang`, `category`, `start` and
//! `count` on `/catalog/v2/entries`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::downloads::DownloadRequest;
use crate::error::{AppError, AppResult};
use crate::opds::{self, Entry};

const CATALOG_URL: &str = "https://library.kiwix.org/catalog/v2";
pub const PAGE_SIZE: u64 = 30;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct CatalogQuery {
    /// Free-text search; empty lists everything.
    #[serde(default)]
    pub text: String,
    /// ISO 639-3 code, e.g. "eng".
    pub language: Option<String>,
    pub category: Option<String>,
    /// Index of the first result wanted.
    #[serde(default)]
    pub start: u64,
}

/// One downloadable archive in the catalog.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CatalogBook {
    pub id: String,
    pub title: String,
    pub description: String,
    pub languages: Vec<String>,
    pub name: String,
    pub flavour: String,
    pub category: String,
    pub creator: String,
    pub publisher: String,
    pub published_at: Option<String>,
    pub article_count: Option<u64>,
    pub media_count: Option<u64>,
    pub has_fulltext_index: Option<bool>,
    pub size_bytes: Option<u64>,
    pub file_name: String,
    /// Direct URL of the `.zim` file. Kept on the Rust side: the UI starts
    /// a download by id, never by URL.
    #[serde(skip)]
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CatalogPage {
    /// How many books match in total.
    pub total: u64,
    pub start: u64,
    pub books: Vec<CatalogBook>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CatalogLanguage {
    pub code: String,
    pub name: String,
    /// Number of books in this language.
    pub count: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CatalogFilters {
    pub languages: Vec<CatalogLanguage>,
    pub categories: Vec<String>,
}

pub struct Catalog {
    http: reqwest::Client,
    /// Books seen in this session, by id, so a download can be started from
    /// an id alone.
    seen: Mutex<HashMap<String, CatalogBook>>,
}

impl Catalog {
    pub fn new() -> AppResult<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("Ember/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(20))
            // No overall timeout: archives can take hours. A connection that
            // goes silent for a minute counts as broken.
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| AppError::msg(format!("could not create the HTTP client: {e}")))?;
        Ok(Self {
            http,
            seen: Mutex::new(HashMap::new()),
        })
    }

    /// The client used for the catalog and for downloads.
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    async fn fetch(&self, url: Url) -> AppResult<opds::Feed> {
        let unreachable = |e: reqwest::Error| {
            let reason = if e.is_timeout() {
                "the connection timed out".to_owned()
            } else if e.is_connect() {
                "no connection could be made".to_owned()
            } else if let Some(status) = e.status() {
                format!("the server answered {status}")
            } else {
                "the request failed".to_owned()
            };
            AppError::msg(format!(
                "The Kiwix catalog could not be reached: {reason}. Check your internet connection."
            ))
        };
        let body = self
            .http
            .get(url)
            .send()
            .await
            .and_then(|response| response.error_for_status())
            .map_err(unreachable)?
            .text()
            .await
            .map_err(unreachable)?;
        opds::parse_feed(&body).map_err(|e| AppError::msg(e.to_string()))
    }

    pub async fn search(&self, query: &CatalogQuery) -> AppResult<CatalogPage> {
        let feed = self.fetch(search_url(query)).await?;
        let books: Vec<CatalogBook> = feed.entries.iter().filter_map(book_from_entry).collect();

        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        for book in &books {
            seen.insert(book.id.clone(), book.clone());
        }
        Ok(CatalogPage {
            total: feed.total_results.unwrap_or(books.len() as u64),
            start: feed.start_index.unwrap_or(query.start),
            books,
        })
    }

    pub async fn filters(&self) -> AppResult<CatalogFilters> {
        let base = Url::parse(CATALOG_URL).expect("the catalog URL is valid");
        let join = |leaf: &str| {
            let mut url = base.clone();
            url.path_segments_mut()
                .expect("the catalog URL has a path")
                .push(leaf);
            url
        };
        let (languages, categories) = tokio::try_join!(
            self.fetch(join("languages")),
            self.fetch(join("categories"))
        )?;

        Ok(CatalogFilters {
            languages: languages
                .entries
                .into_iter()
                .filter_map(|entry| {
                    Some(CatalogLanguage {
                        code: entry.languages.first()?.clone(),
                        name: entry.title,
                        count: entry.count,
                    })
                })
                .collect(),
            categories: categories
                .entries
                .into_iter()
                .map(|entry| entry.title)
                .filter(|title| !title.is_empty())
                .collect(),
        })
    }

    /// What is needed to download a book that a search in this session returned.
    pub fn download_request(&self, id: &str) -> AppResult<DownloadRequest> {
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let book = seen.get(id).ok_or_else(|| {
            AppError::msg("That archive is not in the catalog results. Search again and retry.")
        })?;
        Ok(DownloadRequest {
            id: book.id.clone(),
            title: book.title.clone(),
            url: book.url.clone(),
            file_name: book.file_name.clone(),
            size_bytes: book.size_bytes,
        })
    }
}

fn search_url(query: &CatalogQuery) -> Url {
    let mut url = Url::parse(CATALOG_URL).expect("the catalog URL is valid");
    url.path_segments_mut()
        .expect("the catalog URL has a path")
        .push("entries");
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("count", &PAGE_SIZE.to_string());
        if query.start > 0 {
            pairs.append_pair("start", &query.start.to_string());
        }
        let text = query.text.trim();
        if !text.is_empty() {
            pairs.append_pair("q", text);
        }
        for (name, value) in [("lang", &query.language), ("category", &query.category)] {
            if let Some(value) = value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                pairs.append_pair(name, value);
            }
        }
    }
    url
}

/// A catalog entry as something that can be downloaded. Entries without a
/// usable download link are left out.
fn book_from_entry(entry: &Entry) -> Option<CatalogBook> {
    let (url, file_name) = direct_download(entry.download_href.as_deref()?)?;
    if entry.id.is_empty() {
        return None;
    }
    Some(CatalogBook {
        id: entry.id.clone(),
        title: entry.title.clone(),
        description: entry.summary.clone(),
        languages: entry.languages.clone(),
        name: entry.name.clone(),
        flavour: entry.flavour.clone(),
        category: entry.category.clone(),
        creator: entry.author.clone(),
        publisher: entry.publisher.clone(),
        published_at: entry.issued.clone(),
        article_count: entry.article_count,
        media_count: entry.media_count,
        has_fulltext_index: entry.has_fulltext_index(),
        size_bytes: entry.download_size,
        file_name,
        url,
    })
}

/// Turn a catalog acquisition link into the URL of the file itself and its
/// file name. The catalog links to a `.meta4` metalink; the file is at the
/// same address without that suffix. Only HTTPS links to kiwix.org hosts
/// that name a `.zim` file are accepted.
fn direct_download(href: &str) -> Option<(String, String)> {
    let mut url = Url::parse(href).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    let host = url.host_str()?;
    if host != "kiwix.org" && !host.ends_with(".kiwix.org") {
        return None;
    }
    let path = url
        .path()
        .strip_suffix(".meta4")
        .unwrap_or(url.path())
        .to_owned();
    url.set_path(&path);
    url.set_query(None);
    url.set_fragment(None);

    let file_name = url.path_segments()?.next_back()?.to_owned();
    let safe = file_name.len() > ".zim".len()
        && file_name.ends_with(".zim")
        && !file_name.starts_with('.')
        && file_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c));
    safe.then(|| (url.to_string(), file_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(
        text: &str,
        language: Option<&str>,
        category: Option<&str>,
        start: u64,
    ) -> CatalogQuery {
        CatalogQuery {
            text: text.to_owned(),
            language: language.map(str::to_owned),
            category: category.map(str::to_owned),
            start,
        }
    }

    #[test]
    fn builds_a_search_url_with_only_the_filters_that_are_set() {
        assert_eq!(
            search_url(&query("", None, None, 0)).as_str(),
            "https://library.kiwix.org/catalog/v2/entries?count=30"
        );
        assert_eq!(
            search_url(&query("  ray tracing & c++ ", Some("eng"), Some("stack_exchange"), 60)).as_str(),
            "https://library.kiwix.org/catalog/v2/entries?count=30&start=60&q=ray+tracing+%26+c%2B%2B&lang=eng&category=stack_exchange"
        );
        assert_eq!(
            search_url(&query("", Some("  "), Some(""), 0)).as_str(),
            "https://library.kiwix.org/catalog/v2/entries?count=30"
        );
    }

    #[test]
    fn turns_a_metalink_into_the_file_url_and_name() {
        assert_eq!(
            direct_download(
                "https://lb.download.kiwix.org/zim/wikipedia/wikipedia_en_100_2026-08.zim.meta4"
            ),
            Some((
                "https://lb.download.kiwix.org/zim/wikipedia/wikipedia_en_100_2026-08.zim"
                    .to_owned(),
                "wikipedia_en_100_2026-08.zim".to_owned()
            ))
        );
        // Already direct.
        assert_eq!(
            direct_download("https://download.kiwix.org/zim/other/a.b_c-d.zim")
                .unwrap()
                .1,
            "a.b_c-d.zim"
        );
    }

    #[test]
    fn refuses_links_that_are_not_https_kiwix_zim_files() {
        for bad in [
            "http://download.kiwix.org/zim/x.zim.meta4",
            "https://evil.example/zim/x.zim.meta4",
            "https://kiwix.org.evil.example/x.zim",
            "https://download.kiwix.org/zim/x.exe",
            "https://download.kiwix.org/zim/.zim",
            "https://download.kiwix.org/zim/..%2F..%2Fetc.zim",
            "https://download.kiwix.org/zim/a%20b.zim",
            "https://download.kiwix.org/",
            "ftp://download.kiwix.org/x.zim",
            "not a url",
        ] {
            assert_eq!(direct_download(bad), None, "should refuse {bad}");
        }
    }

    #[test]
    fn real_catalog_entries_become_downloadable_books() {
        let feed = opds::parse_feed(include_str!("opds/fixtures/online_entries.xml")).unwrap();
        let books: Vec<_> = feed.entries.iter().filter_map(book_from_entry).collect();
        assert_eq!(books.len(), 2);

        let first = &books[0];
        assert_eq!(first.id, "dd8a2bd2-c05b-ac6c-8074-6c30e14803fb");
        assert_eq!(first.title, "Wikipedia 100");
        assert_eq!(first.languages, ["eng"]);
        assert_eq!(first.size_bytes, Some(333_430_784));
        assert_eq!(first.has_fulltext_index, Some(true));
        assert_eq!(first.file_name, "wikipedia_en_100_2026-08.zim");
        assert_eq!(
            first.url,
            "https://lb.download.kiwix.org/zim/wikipedia/wikipedia_en_100_2026-08.zim"
        );

        // The URL stays on the Rust side.
        let json = serde_json::to_value(first).unwrap();
        assert!(json.get("url").is_none());
        assert_eq!(json["file_name"], "wikipedia_en_100_2026-08.zim");
    }

    #[test]
    fn local_entries_have_nothing_to_download() {
        let feed = opds::parse_feed(include_str!("opds/fixtures/local_entries.xml")).unwrap();
        assert_eq!(feed.entries.iter().filter_map(book_from_entry).count(), 0);
    }

    #[test]
    fn a_download_can_only_be_requested_for_a_book_that_was_listed() {
        let catalog = Catalog::new().unwrap();
        assert!(catalog.download_request("dd8a2bd2").is_err());

        let feed = opds::parse_feed(include_str!("opds/fixtures/online_entries.xml")).unwrap();
        let book = book_from_entry(&feed.entries[0]).unwrap();
        catalog.seen.lock().unwrap().insert(book.id.clone(), book);

        let request = catalog
            .download_request("dd8a2bd2-c05b-ac6c-8074-6c30e14803fb")
            .unwrap();
        assert_eq!(request.file_name, "wikipedia_en_100_2026-08.zim");
        assert_eq!(request.size_bytes, Some(333_430_784));
        assert!(request.url.starts_with("https://lb.download.kiwix.org/"));
    }
}
