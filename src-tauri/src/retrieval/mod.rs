//! Finding what the library says about a question.
//!
//! 1. Search each archive through kiwix-serve. Its search needs every word
//!    to match, so the question is reduced to its meaningful words, and if
//!    that finds too little, each word is searched on its own and the
//!    results merged. Archives without a full-text index, or searches that
//!    find nothing, fall back to title suggestions.
//! 2. Fetch the best articles and take their readable text.
//! 3. Score every paragraph against the question (BM25) and keep the best
//!    ones that fit the space set aside for sources.

pub mod extract;
pub mod kiwix;
pub mod score;
pub mod text;

use std::collections::HashSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

use kiwix::Hit;
use score::Candidate;

/// Which archives answers may draw on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceScope {
    /// The library chosen in the sidebar.
    Active,
    /// Every library.
    All,
    /// None: plain chat.
    Off,
}

impl SourceScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::All => "all",
            Self::Off => "off",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "active" => Some(Self::Active),
            "all" => Some(Self::All),
            "off" => Some(Self::Off),
            _ => None,
        }
    }
}

/// How much the library may contribute to one answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetrievalParams {
    /// The most articles an answer can cite.
    pub max_articles: usize,
    /// Characters of article text given to the model.
    pub budget_chars: usize,
}

impl Default for RetrievalParams {
    fn default() -> Self {
        Self {
            max_articles: 5,
            budget_chars: 6000,
        }
    }
}

/// An archive that can be searched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Book {
    pub library_id: String,
    /// Shown to the reader and the model, e.g. "Vikidia".
    pub title: String,
    /// The name kiwix-serve serves it under.
    pub book_name: String,
    /// `Some(false)` means search by title only.
    pub has_fulltext_index: Option<bool>,
}

/// A numbered source given to the model for one answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Source {
    /// What the answer cites it as: `[1]`, `[2]`, …
    pub number: u32,
    pub library_id: String,
    pub library_title: String,
    /// The article's path inside its library, URL-encoded as in links.
    pub path: String,
    pub title: String,
    /// The paragraphs the model was given, separated by blank lines.
    pub excerpt: String,
}

/// Where kiwix-serve answers right now, e.g. `http://127.0.0.1:43210`.
pub type KiwixBase = Arc<dyn Fn() -> Option<String> + Send + Sync>;

pub struct Retriever {
    http: reqwest::Client,
    kiwix: KiwixBase,
}

impl Retriever {
    pub fn new(http: reqwest::Client, kiwix: KiwixBase) -> Self {
        Self { http, kiwix }
    }

    /// Find sources for `query` in `books`, within `params`. An empty result
    /// means nothing relevant was found; `Err` that the library could not be
    /// searched.
    pub async fn retrieve_with(
        &self,
        books: &[Book],
        query: &str,
        params: RetrievalParams,
    ) -> Result<Vec<Source>, String> {
        if books.is_empty() {
            return Ok(Vec::new());
        }
        let base = (self.kiwix)().ok_or_else(|| "The library server is not running.".to_owned())?;
        let words = text::search_words(query);
        let terms = text::keywords(query);
        if words.is_empty() {
            return Ok(Vec::new());
        }

        // 1. Search every archive at once. Each gets the same share of the
        // articles fetched, and scoring decides between them afterwards.
        let per_book = per_book_share(params.max_articles, books.len());
        let mut searches = JoinSet::new();
        for (index, book) in books.iter().enumerate() {
            let (http, base, book, words) =
                (self.http.clone(), base.clone(), book.clone(), words.clone());
            searches
                .spawn(async move { (index, find(&http, &base, &book, &words, per_book).await) });
        }
        let mut found: Vec<Vec<Hit>> = vec![Vec::new(); books.len()];
        while let Some(result) = searches.join_next().await {
            if let Ok((index, hits)) = result {
                found[index] = hits;
            }
        }

        let picks: Vec<(usize, Hit)> = found
            .into_iter()
            .enumerate()
            .flat_map(|(index, hits)| hits.into_iter().take(per_book).map(move |hit| (index, hit)))
            .collect();
        if picks.is_empty() {
            return Ok(Vec::new());
        }

        // 2. Fetch and read them.
        let mut fetches = JoinSet::new();
        for (order, (index, hit)) in picks.iter().enumerate() {
            let url = kiwix::content_url(&base, &books[*index].book_name, &hit.path);
            let http = self.http.clone();
            fetches.spawn(async move { (order, fetch_text(&http, &url).await) });
        }
        let mut texts: Vec<Option<extract::ArticleText>> = vec![None; picks.len()];
        while let Some(result) = fetches.join_next().await {
            if let Ok((order, text)) = result {
                texts[order] = text;
            }
        }

        let mut candidates = Vec::new();
        let mut origins = Vec::new();
        for (order, text) in texts.into_iter().enumerate() {
            let Some(text) = text.filter(|t| !t.paragraphs.is_empty()) else {
                continue;
            };
            let (index, hit) = &picks[order];
            candidates.push(Candidate {
                // The search's title is the article's; the page's <title>
                // can carry the site's name.
                title: if hit.title.is_empty() {
                    text.title
                } else {
                    hit.title.clone()
                },
                paragraphs: text.paragraphs,
            });
            origins.push((*index, hit.path.clone()));
        }

        // 3. Keep the paragraphs that answer best.
        let scored = score::score(&candidates, &terms);
        let chosen = score::select(
            &candidates,
            scored,
            params.budget_chars,
            params.max_articles,
        );
        Ok(chosen
            .into_iter()
            .enumerate()
            .map(|(i, (candidate, paragraphs))| {
                let (index, path) = &origins[candidate];
                Source {
                    number: i as u32 + 1,
                    library_id: books[*index].library_id.clone(),
                    library_title: books[*index].title.clone(),
                    path: path.clone(),
                    title: candidates[candidate].title.clone(),
                    excerpt: paragraphs
                        .iter()
                        .map(|&p| candidates[candidate].paragraphs[p].text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n\n"),
                }
            })
            .collect())
    }
}

/// How many articles to fetch from each archive: twice the number that can
/// be cited from a single archive, shared out when there are several, but
/// never fewer than three each and never more than twenty in total.
fn per_book_share(max_articles: usize, books: usize) -> usize {
    const MOST_FETCHED: usize = 20;
    let books = books.max(1);
    (max_articles * 2).min(MOST_FETCHED / books).max(3)
}

/// The articles of one archive that best match `words`, best first.
async fn find(
    http: &reqwest::Client,
    base: &str,
    book: &Book,
    words: &[String],
    count: usize,
) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |found: Vec<Hit>, hits: &mut Vec<Hit>| {
        for hit in found {
            if seen.insert(hit.path.clone()) {
                hits.push(hit);
            }
        }
    };

    if book.has_fulltext_index != Some(false) {
        let words: Vec<String> = words.iter().take(6).cloned().collect();
        add(
            search(http, base, &book.book_name, &words, count).await,
            &mut hits,
        );

        // Every word at once found too little: look for each word on its own
        // and favour articles found by more of them.
        if hits.len() < count && words.len() > 1 {
            let mut by_word: Vec<Vec<Hit>> = Vec::new();
            for word in words.iter().take(4) {
                by_word.push(
                    search(
                        http,
                        base,
                        &book.book_name,
                        std::slice::from_ref(word),
                        count,
                    )
                    .await,
                );
            }
            add(merge_by_agreement(&by_word), &mut hits);
        }
    }

    if hits.is_empty() {
        add(
            suggest(http, base, &book.book_name, &words.join(" "), count).await,
            &mut hits,
        );
        for word in words.iter().take(4) {
            if hits.len() >= count {
                break;
            }
            add(
                suggest(http, base, &book.book_name, word, count).await,
                &mut hits,
            );
        }
    }
    hits.truncate(count);
    hits
}

/// Combine several ranked lists: articles found by more lists come first,
/// then by their best position in any list.
fn merge_by_agreement(lists: &[Vec<Hit>]) -> Vec<Hit> {
    let mut entries: Vec<(Hit, usize, usize)> = Vec::new(); // hit, lists found in, best rank
    for list in lists {
        for (rank, hit) in list.iter().enumerate() {
            match entries
                .iter_mut()
                .find(|(known, _, _)| known.path == hit.path)
            {
                Some(entry) => {
                    entry.1 += 1;
                    entry.2 = entry.2.min(rank);
                }
                None => entries.push((hit.clone(), 1, rank)),
            }
        }
    }
    entries.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
    entries.into_iter().map(|(hit, _, _)| hit).collect()
}

async fn search(
    http: &reqwest::Client,
    base: &str,
    book: &str,
    words: &[String],
    count: usize,
) -> Vec<Hit> {
    let url = kiwix::search_url(base, book, words, count);
    match get_text(http, url.as_str()).await {
        Some(xml) => kiwix::parse_search(&xml, book).unwrap_or_default(),
        None => Vec::new(),
    }
}

async fn suggest(
    http: &reqwest::Client,
    base: &str,
    book: &str,
    term: &str,
    count: usize,
) -> Vec<Hit> {
    let url = kiwix::suggest_url(base, book, term, count);
    match get_text(http, url.as_str()).await {
        Some(json) => kiwix::parse_suggest(&json).unwrap_or_default(),
        None => Vec::new(),
    }
}

async fn get_text(http: &reqwest::Client, url: &str) -> Option<String> {
    let response = http.get(url).send().await.ok()?.error_for_status().ok()?;
    response.text().await.ok()
}

/// The readable text of an article, if it is an HTML page. PDFs and other
/// files are skipped: their text cannot be read here.
async fn fetch_text(http: &reqwest::Client, url: &str) -> Option<extract::ArticleText> {
    let response = http.get(url).send().await.ok()?.error_for_status().ok()?;
    let is_html = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.to_ascii_lowercase().starts_with("text/html"));
    if !is_html {
        return None;
    }
    let html = response.text().await.ok()?;
    // Parsing is CPU work; keep it off the async threads.
    tokio::task::spawn_blocking(move || extract::extract(&html))
        .await
        .ok()
}

#[cfg(test)]
mod tests;
