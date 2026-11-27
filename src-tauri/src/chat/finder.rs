//! Finding sources in the user's libraries for the chat.

use std::sync::Arc;

use crate::libraries::{Libraries, Library};
use crate::retrieval::{Book, RetrievalParams, Retriever, Source, SourceScope};
use crate::supervisor::BoxFuture;

use super::SourceFinder;

pub struct LibraryFinder {
    pub retriever: Retriever,
    pub libraries: Arc<Libraries>,
}

/// The archives `scope` covers, of those that can be searched now.
fn books_for(scope: SourceScope, libraries: &[Library], active_id: Option<&str>) -> Vec<Book> {
    let readable = |library: &&Library| library.file_exists && library.error.is_none();
    let to_book = |library: &Library| {
        library.book_name.as_ref().map(|book_name| Book {
            library_id: library.id.clone(),
            title: library
                .title
                .clone()
                .unwrap_or_else(|| library.file_name.clone()),
            book_name: book_name.clone(),
            has_fulltext_index: library.has_fulltext_index,
        })
    };
    match scope {
        SourceScope::Off => Vec::new(),
        SourceScope::Active => libraries
            .iter()
            .filter(readable)
            .filter(|library| Some(library.id.as_str()) == active_id)
            .filter_map(to_book)
            .collect(),
        SourceScope::All => libraries
            .iter()
            .filter(readable)
            .filter_map(to_book)
            .collect(),
    }
}

impl SourceFinder for LibraryFinder {
    fn find<'a>(
        &'a self,
        scope: SourceScope,
        query: &'a str,
        params: RetrievalParams,
    ) -> BoxFuture<'a, Result<Vec<Source>, String>> {
        Box::pin(async move {
            let list = self.libraries.list().map_err(|e| e.to_string())?;
            let books = books_for(scope, &list.libraries, list.active_id.as_deref());
            self.retriever.retrieve_with(&books, query, params).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::LibrarySource;

    fn library(id: &str, book_name: Option<&str>) -> Library {
        Library {
            id: id.to_owned(),
            path: format!("/z/{id}.zim"),
            file_name: format!("{id}.zim"),
            source: LibrarySource::File,
            added_at: String::new(),
            managed: false,
            file_exists: true,
            size_bytes: Some(1),
            book_name: book_name.map(str::to_owned),
            title: Some(format!("Title {id}")),
            description: None,
            languages: Vec::new(),
            category: None,
            creator: None,
            publisher: None,
            published_at: None,
            article_count: None,
            media_count: None,
            has_fulltext_index: Some(true),
            metadata_at: None,
            error: None,
        }
    }

    fn ids(books: &[Book]) -> Vec<&str> {
        books.iter().map(|b| b.library_id.as_str()).collect()
    }

    #[test]
    fn active_means_only_the_chosen_library() {
        let libraries = [library("a", Some("book_a")), library("b", Some("book_b"))];
        assert_eq!(
            ids(&books_for(SourceScope::Active, &libraries, Some("b"))),
            ["b"]
        );
        assert!(books_for(SourceScope::Active, &libraries, None).is_empty());
    }

    #[test]
    fn all_means_every_library_that_can_be_read() {
        let mut missing = library("missing", Some("book_m"));
        missing.file_exists = false;
        let mut broken = library("broken", Some("book_x"));
        broken.error = Some("kiwix-serve could not read this archive.".to_owned());
        let not_served_yet = library("new", None);
        let libraries = [
            library("a", Some("book_a")),
            missing,
            broken,
            not_served_yet,
            library("b", Some("book_b")),
        ];
        assert_eq!(
            ids(&books_for(SourceScope::All, &libraries, Some("a"))),
            ["a", "b"]
        );
    }

    #[test]
    fn off_means_none_and_books_carry_what_search_needs() {
        let mut titles_only = library("a", Some("book_a"));
        titles_only.has_fulltext_index = Some(false);
        let libraries = [titles_only];
        assert!(books_for(SourceScope::Off, &libraries, Some("a")).is_empty());
        let book = &books_for(SourceScope::All, &libraries, None)[0];
        assert_eq!(book.book_name, "book_a");
        assert_eq!(book.title, "Title a");
        assert_eq!(book.has_fulltext_index, Some(false));
    }
}
