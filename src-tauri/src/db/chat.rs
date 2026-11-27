use rusqlite::{params, OptionalExtension, Row};
use serde::Serialize;

use super::Db;
use crate::error::AppResult;
use crate::timeutil;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    User,
    Assistant,
}

impl ChatRole {
    fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageStatus {
    Complete,
    /// The answer is being written right now.
    Streaming,
    /// The user stopped the answer; what was written is kept.
    Stopped,
    /// The answer failed; `error` says why.
    Error,
}

impl MessageStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Streaming => "streaming",
            Self::Stopped => "stopped",
            Self::Error => "error",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "streaming" => Self::Streaming,
            "stopped" => Self::Stopped,
            "error" => Self::Error,
            _ => Self::Complete,
        }
    }
}

/// How an answer was grounded in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Grounding {
    /// It was given numbered sources from the library.
    Sources,
    /// The library was searched and had nothing relevant.
    NoneFound,
    /// The library could not be searched (e.g. its server was not running).
    Unavailable,
    /// Library sources were switched off.
    Off,
}

impl Grounding {
    fn as_str(self) -> &'static str {
        match self {
            Self::Sources => "sources",
            Self::NoneFound => "none_found",
            Self::Unavailable => "unavailable",
            Self::Off => "off",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "sources" => Some(Self::Sources),
            "none_found" => Some(Self::NoneFound),
            "unavailable" => Some(Self::Unavailable),
            "off" => Some(Self::Off),
            _ => None,
        }
    }
}

/// A numbered source an answer was given, which it may cite as `[n]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MessageSource {
    pub number: u32,
    pub library_id: String,
    /// The library's title when the answer was written; kept in case the
    /// library is removed later.
    pub library_title: String,
    /// The article's path inside its library, URL-encoded as in links.
    pub path: String,
    pub title: String,
    /// The text the model was given.
    pub excerpt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatMessage {
    pub id: i64,
    pub conversation_id: String,
    pub role: ChatRole,
    pub content: String,
    pub status: MessageStatus,
    pub error: Option<String>,
    pub created_at: String,
    /// For answers: how they were grounded. `None` for questions, for
    /// answers still looking for sources, and for answers from before
    /// citations existed.
    pub grounding: Option<Grounding>,
    pub sources: Vec<MessageSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConversationSummary {
    pub id: String,
    pub title: String,
    pub created_at: String,
    /// When the last message was added.
    pub updated_at: String,
    pub message_count: u32,
}

const MESSAGE_COLUMNS: &str =
    "id, conversation_id, role, content, status, error, created_at, grounding";

fn read_message(row: &Row<'_>) -> rusqlite::Result<ChatMessage> {
    Ok(ChatMessage {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        role: if row.get::<_, String>(2)? == "user" {
            ChatRole::User
        } else {
            ChatRole::Assistant
        },
        content: row.get(3)?,
        status: MessageStatus::parse(&row.get::<_, String>(4)?),
        error: row.get(5)?,
        created_at: row.get(6)?,
        grounding: row
            .get::<_, Option<String>>(7)?
            .as_deref()
            .and_then(Grounding::parse),
        sources: Vec::new(),
    })
}

fn read_source(row: &Row<'_>) -> rusqlite::Result<(i64, MessageSource)> {
    Ok((
        row.get(0)?,
        MessageSource {
            number: row.get(1)?,
            library_id: row.get(2)?,
            library_title: row.get(3)?,
            path: row.get(4)?,
            title: row.get(5)?,
            excerpt: row.get(6)?,
        },
    ))
}

const SUMMARY_QUERY: &str = "SELECT c.id, c.title, c.created_at, c.updated_at,
        (SELECT count(*) FROM messages m WHERE m.conversation_id = c.id)
     FROM conversations c";

fn read_summary(row: &Row<'_>) -> rusqlite::Result<ConversationSummary> {
    Ok(ConversationSummary {
        id: row.get(0)?,
        title: row.get(1)?,
        created_at: row.get(2)?,
        updated_at: row.get(3)?,
        message_count: row.get(4)?,
    })
}

impl Db {
    pub fn create_conversation(&self, id: &str, title: &str) -> AppResult<ConversationSummary> {
        let now = timeutil::now_rfc3339();
        self.with(|conn| {
            conn.execute(
                "INSERT INTO conversations (id, title, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
                params![id, title, now],
            )
        })?;
        Ok(ConversationSummary {
            id: id.to_owned(),
            title: title.to_owned(),
            created_at: now.clone(),
            updated_at: now,
            message_count: 0,
        })
    }

    /// Conversations, most recently used first.
    pub fn conversations(&self) -> AppResult<Vec<ConversationSummary>> {
        self.with(|conn| {
            let mut stmt = conn.prepare(&format!(
                "{SUMMARY_QUERY} ORDER BY c.updated_at DESC, c.rowid DESC"
            ))?;
            let rows = stmt.query_map([], read_summary)?;
            rows.collect()
        })
    }

    pub fn conversation(&self, id: &str) -> AppResult<Option<ConversationSummary>> {
        self.with(|conn| {
            conn.query_row(
                &format!("{SUMMARY_QUERY} WHERE c.id = ?1"),
                params![id],
                read_summary,
            )
            .optional()
        })
    }

    /// Delete a conversation and all its messages.
    pub fn delete_conversation(&self, id: &str) -> AppResult<()> {
        self.with(|conn| conn.execute("DELETE FROM conversations WHERE id = ?1", params![id]))?;
        Ok(())
    }

    /// The messages of a conversation with their sources, oldest first.
    pub fn messages(&self, conversation_id: &str) -> AppResult<Vec<ChatMessage>> {
        self.with(|conn| {
            let mut stmt = conn.prepare(&format!(
                "SELECT {MESSAGE_COLUMNS} FROM messages WHERE conversation_id = ?1 ORDER BY id"
            ))?;
            let mut messages: Vec<ChatMessage> = stmt
                .query_map(params![conversation_id], read_message)?
                .collect::<rusqlite::Result<_>>()?;

            let mut stmt = conn.prepare(
                "SELECT s.message_id, s.number, s.library_id, s.library_title, s.path, s.title, s.excerpt
                 FROM message_sources s JOIN messages m ON m.id = s.message_id
                 WHERE m.conversation_id = ?1 ORDER BY s.message_id, s.number",
            )?;
            for row in stmt.query_map(params![conversation_id], read_source)? {
                let (message_id, source) = row?;
                if let Some(message) = messages.iter_mut().find(|m| m.id == message_id) {
                    message.sources.push(source);
                }
            }
            Ok(messages)
        })
    }

    #[cfg(test)]
    pub fn message(&self, id: i64) -> AppResult<Option<ChatMessage>> {
        self.message_by_id(id)
    }

    /// One message with its sources.
    pub fn message_by_id(&self, id: i64) -> AppResult<Option<ChatMessage>> {
        let conversation: Option<String> = self.with(|conn| {
            conn.query_row(
                "SELECT conversation_id FROM messages WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()
        })?;
        Ok(match conversation {
            Some(conversation) => self
                .messages(&conversation)?
                .into_iter()
                .find(|m| m.id == id),
            None => None,
        })
    }

    /// Record how an answer was grounded and the sources it was given,
    /// replacing anything recorded before.
    pub fn set_grounding(
        &self,
        message_id: i64,
        grounding: Grounding,
        sources: &[MessageSource],
    ) -> AppResult<()> {
        self.with(|conn| {
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "UPDATE messages SET grounding = ?2 WHERE id = ?1",
                params![message_id, grounding.as_str()],
            )?;
            tx.execute(
                "DELETE FROM message_sources WHERE message_id = ?1",
                params![message_id],
            )?;
            for source in sources {
                tx.execute(
                    "INSERT INTO message_sources
                        (message_id, number, library_id, library_title, path, title, excerpt)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        message_id,
                        source.number,
                        source.library_id,
                        source.library_title,
                        source.path,
                        source.title,
                        source.excerpt
                    ],
                )?;
            }
            tx.commit()
        })
    }

    /// Add a message and mark the conversation as just used.
    pub fn add_message(
        &self,
        conversation_id: &str,
        role: ChatRole,
        content: &str,
        status: MessageStatus,
    ) -> AppResult<ChatMessage> {
        let now = timeutil::now_rfc3339();
        let id = self.with(|conn| {
            conn.execute(
                "INSERT INTO messages (conversation_id, role, content, status, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    conversation_id,
                    role.as_str(),
                    content,
                    status.as_str(),
                    now
                ],
            )?;
            let id = conn.last_insert_rowid();
            conn.execute(
                "UPDATE conversations SET updated_at = ?2 WHERE id = ?1",
                params![conversation_id, now],
            )?;
            Ok(id)
        })?;
        Ok(ChatMessage {
            id,
            conversation_id: conversation_id.to_owned(),
            role,
            content: content.to_owned(),
            status,
            error: None,
            created_at: now,
            grounding: None,
            sources: Vec::new(),
        })
    }

    /// Store the text written so far, or the final text, of an answer.
    pub fn update_message(
        &self,
        id: i64,
        content: &str,
        status: MessageStatus,
        error: Option<&str>,
    ) -> AppResult<()> {
        self.with(|conn| {
            conn.execute(
                "UPDATE messages SET content = ?2, status = ?3, error = ?4 WHERE id = ?1",
                params![id, content, status.as_str(), error],
            )
        })?;
        Ok(())
    }

    /// An answer still marked as being written when the app starts was cut
    /// off by the app closing. Keep what was written and mark it stopped.
    pub fn stop_interrupted_messages(&self) -> AppResult<usize> {
        self.with(|conn| {
            conn.execute(
                "UPDATE messages SET status = 'stopped' WHERE status = 'streaming'",
                [],
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_holds_its_messages_in_order() {
        let db = Db::open_in_memory();
        db.create_conversation("c1", "Water").unwrap();
        let question = db
            .add_message(
                "c1",
                ChatRole::User,
                "What is water?",
                MessageStatus::Complete,
            )
            .unwrap();
        let answer = db
            .add_message("c1", ChatRole::Assistant, "", MessageStatus::Streaming)
            .unwrap();
        assert!(answer.id > question.id);

        db.update_message(answer.id, "H2O.", MessageStatus::Complete, None)
            .unwrap();
        let messages = db.messages("c1").unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0], question);
        assert_eq!(messages[1].role, ChatRole::Assistant);
        assert_eq!(messages[1].content, "H2O.");
        assert_eq!(messages[1].status, MessageStatus::Complete);
        assert_eq!(db.message(answer.id).unwrap().unwrap(), messages[1]);
    }

    #[test]
    fn conversations_are_listed_most_recently_used_first_with_counts() {
        let db = Db::open_in_memory();
        db.create_conversation("old", "Old").unwrap();
        db.create_conversation("new", "New").unwrap();
        db.add_message("new", ChatRole::User, "hi", MessageStatus::Complete)
            .unwrap();
        // Using the older conversation again moves it to the top.
        std::thread::sleep(std::time::Duration::from_millis(3));
        db.add_message("old", ChatRole::User, "again", MessageStatus::Complete)
            .unwrap();
        db.add_message("old", ChatRole::Assistant, "ok", MessageStatus::Complete)
            .unwrap();

        let listed = db.conversations().unwrap();
        let shape: Vec<_> = listed
            .iter()
            .map(|c| (c.id.as_str(), c.message_count))
            .collect();
        assert_eq!(shape, [("old", 2), ("new", 1)]);
        assert!(listed[0].updated_at >= listed[0].created_at);
        assert_eq!(db.conversation("new").unwrap().unwrap().title, "New");
        assert_eq!(db.conversation("nope").unwrap(), None);
    }

    #[test]
    fn deleting_a_conversation_deletes_its_messages_and_nothing_else() {
        let db = Db::open_in_memory();
        db.create_conversation("a", "A").unwrap();
        db.create_conversation("b", "B").unwrap();
        db.add_message("a", ChatRole::User, "one", MessageStatus::Complete)
            .unwrap();
        db.add_message("b", ChatRole::User, "two", MessageStatus::Complete)
            .unwrap();

        db.delete_conversation("a").unwrap();
        assert!(db.messages("a").unwrap().is_empty());
        assert_eq!(db.messages("b").unwrap().len(), 1);
        assert_eq!(db.conversations().unwrap().len(), 1);
        db.delete_conversation("a").unwrap();
    }

    #[test]
    fn a_message_cannot_be_added_to_a_conversation_that_does_not_exist() {
        let db = Db::open_in_memory();
        assert!(db
            .add_message("ghost", ChatRole::User, "hi", MessageStatus::Complete)
            .is_err());
    }

    #[test]
    fn an_error_is_stored_with_whatever_text_was_written() {
        let db = Db::open_in_memory();
        db.create_conversation("c", "C").unwrap();
        let answer = db
            .add_message("c", ChatRole::Assistant, "", MessageStatus::Streaming)
            .unwrap();
        db.update_message(
            answer.id,
            "Half an",
            MessageStatus::Error,
            Some("connection lost"),
        )
        .unwrap();
        let stored = db.message(answer.id).unwrap().unwrap();
        assert_eq!(stored.content, "Half an");
        assert_eq!(stored.status, MessageStatus::Error);
        assert_eq!(stored.error.as_deref(), Some("connection lost"));
    }

    fn source(number: u32, title: &str) -> MessageSource {
        MessageSource {
            number,
            library_id: "lib-v".to_owned(),
            library_title: "Vikidia".to_owned(),
            path: title.replace(' ', "_"),
            title: title.to_owned(),
            excerpt: format!("Text about {title}."),
        }
    }

    #[test]
    fn grounding_and_sources_come_back_with_the_conversation() {
        let db = Db::open_in_memory();
        db.create_conversation("c", "C").unwrap();
        let question = db
            .add_message(
                "c",
                ChatRole::User,
                "What is water?",
                MessageStatus::Complete,
            )
            .unwrap();
        let answer = db
            .add_message("c", ChatRole::Assistant, "", MessageStatus::Streaming)
            .unwrap();
        assert_eq!(answer.grounding, None);

        db.set_grounding(
            answer.id,
            Grounding::Sources,
            &[source(2, "Ice"), source(1, "Water")],
        )
        .unwrap();
        let messages = db.messages("c").unwrap();
        assert_eq!(messages[0].id, question.id);
        assert!(messages[0].sources.is_empty());
        assert_eq!(messages[1].grounding, Some(Grounding::Sources));
        let titles: Vec<_> = messages[1]
            .sources
            .iter()
            .map(|s| (s.number, s.title.as_str()))
            .collect();
        assert_eq!(titles, [(1, "Water"), (2, "Ice")], "in citation order");
        assert_eq!(db.message(answer.id).unwrap().unwrap(), messages[1]);
    }

    #[test]
    fn recording_grounding_again_replaces_the_sources() {
        let db = Db::open_in_memory();
        db.create_conversation("c", "C").unwrap();
        let answer = db
            .add_message("c", ChatRole::Assistant, "", MessageStatus::Streaming)
            .unwrap();
        db.set_grounding(answer.id, Grounding::Sources, &[source(1, "Water")])
            .unwrap();
        db.set_grounding(answer.id, Grounding::NoneFound, &[])
            .unwrap();
        let stored = db.message(answer.id).unwrap().unwrap();
        assert_eq!(stored.grounding, Some(Grounding::NoneFound));
        assert!(stored.sources.is_empty());
    }

    #[test]
    fn deleting_a_conversation_deletes_its_sources() {
        let db = Db::open_in_memory();
        db.create_conversation("c", "C").unwrap();
        let answer = db
            .add_message("c", ChatRole::Assistant, "", MessageStatus::Streaming)
            .unwrap();
        db.set_grounding(answer.id, Grounding::Sources, &[source(1, "Water")])
            .unwrap();
        db.delete_conversation("c").unwrap();
        let left: i64 = db
            .with(|conn| conn.query_row("SELECT count(*) FROM message_sources", [], |r| r.get(0)))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn answers_cut_off_by_an_app_exit_become_stopped_and_keep_their_text() {
        let db = Db::open_in_memory();
        db.create_conversation("c", "C").unwrap();
        let cut = db
            .add_message("c", ChatRole::Assistant, "", MessageStatus::Streaming)
            .unwrap();
        db.update_message(cut.id, "Partly wr", MessageStatus::Streaming, None)
            .unwrap();
        let done = db
            .add_message("c", ChatRole::Assistant, "Done.", MessageStatus::Complete)
            .unwrap();

        assert_eq!(db.stop_interrupted_messages().unwrap(), 1);
        let cut = db.message(cut.id).unwrap().unwrap();
        assert_eq!(
            (cut.status, cut.content.as_str()),
            (MessageStatus::Stopped, "Partly wr")
        );
        assert_eq!(
            db.message(done.id).unwrap().unwrap().status,
            MessageStatus::Complete
        );
    }
}
