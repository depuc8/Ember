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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatMessage {
    pub id: i64,
    pub conversation_id: String,
    pub role: ChatRole,
    pub content: String,
    pub status: MessageStatus,
    pub error: Option<String>,
    pub created_at: String,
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

const MESSAGE_COLUMNS: &str = "id, conversation_id, role, content, status, error, created_at";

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
    })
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
            let mut stmt =
                conn.prepare(&format!("{SUMMARY_QUERY} ORDER BY c.updated_at DESC, c.rowid DESC"))?;
            let rows = stmt.query_map([], read_summary)?;
            rows.collect()
        })
    }

    pub fn conversation(&self, id: &str) -> AppResult<Option<ConversationSummary>> {
        self.with(|conn| {
            conn.query_row(&format!("{SUMMARY_QUERY} WHERE c.id = ?1"), params![id], read_summary)
                .optional()
        })
    }

    /// Delete a conversation and all its messages.
    pub fn delete_conversation(&self, id: &str) -> AppResult<()> {
        self.with(|conn| conn.execute("DELETE FROM conversations WHERE id = ?1", params![id]))?;
        Ok(())
    }

    /// The messages of a conversation, oldest first.
    pub fn messages(&self, conversation_id: &str) -> AppResult<Vec<ChatMessage>> {
        self.with(|conn| {
            let mut stmt = conn.prepare(&format!(
                "SELECT {MESSAGE_COLUMNS} FROM messages WHERE conversation_id = ?1 ORDER BY id"
            ))?;
            let rows = stmt.query_map(params![conversation_id], read_message)?;
            rows.collect()
        })
    }

    #[cfg(test)]
    pub fn message(&self, id: i64) -> AppResult<Option<ChatMessage>> {
        self.with(|conn| {
            conn.query_row(
                &format!("SELECT {MESSAGE_COLUMNS} FROM messages WHERE id = ?1"),
                params![id],
                read_message,
            )
            .optional()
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
                params![conversation_id, role.as_str(), content, status.as_str(), now],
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
            conn.execute("UPDATE messages SET status = 'stopped' WHERE status = 'streaming'", [])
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
            .add_message("c1", ChatRole::User, "What is water?", MessageStatus::Complete)
            .unwrap();
        let answer = db
            .add_message("c1", ChatRole::Assistant, "", MessageStatus::Streaming)
            .unwrap();
        assert!(answer.id > question.id);

        db.update_message(answer.id, "H2O.", MessageStatus::Complete, None).unwrap();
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
        db.add_message("new", ChatRole::User, "hi", MessageStatus::Complete).unwrap();
        // Using the older conversation again moves it to the top.
        std::thread::sleep(std::time::Duration::from_millis(3));
        db.add_message("old", ChatRole::User, "again", MessageStatus::Complete).unwrap();
        db.add_message("old", ChatRole::Assistant, "ok", MessageStatus::Complete).unwrap();

        let listed = db.conversations().unwrap();
        let shape: Vec<_> = listed.iter().map(|c| (c.id.as_str(), c.message_count)).collect();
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
        db.add_message("a", ChatRole::User, "one", MessageStatus::Complete).unwrap();
        db.add_message("b", ChatRole::User, "two", MessageStatus::Complete).unwrap();

        db.delete_conversation("a").unwrap();
        assert!(db.messages("a").unwrap().is_empty());
        assert_eq!(db.messages("b").unwrap().len(), 1);
        assert_eq!(db.conversations().unwrap().len(), 1);
        db.delete_conversation("a").unwrap();
    }

    #[test]
    fn a_message_cannot_be_added_to_a_conversation_that_does_not_exist() {
        let db = Db::open_in_memory();
        assert!(db.add_message("ghost", ChatRole::User, "hi", MessageStatus::Complete).is_err());
    }

    #[test]
    fn an_error_is_stored_with_whatever_text_was_written() {
        let db = Db::open_in_memory();
        db.create_conversation("c", "C").unwrap();
        let answer = db.add_message("c", ChatRole::Assistant, "", MessageStatus::Streaming).unwrap();
        db.update_message(answer.id, "Half an", MessageStatus::Error, Some("connection lost")).unwrap();
        let stored = db.message(answer.id).unwrap().unwrap();
        assert_eq!(stored.content, "Half an");
        assert_eq!(stored.status, MessageStatus::Error);
        assert_eq!(stored.error.as_deref(), Some("connection lost"));
    }

    #[test]
    fn answers_cut_off_by_an_app_exit_become_stopped_and_keep_their_text() {
        let db = Db::open_in_memory();
        db.create_conversation("c", "C").unwrap();
        let cut = db.add_message("c", ChatRole::Assistant, "", MessageStatus::Streaming).unwrap();
        db.update_message(cut.id, "Partly wr", MessageStatus::Streaming, None).unwrap();
        let done = db.add_message("c", ChatRole::Assistant, "Done.", MessageStatus::Complete).unwrap();

        assert_eq!(db.stop_interrupted_messages().unwrap(), 1);
        let cut = db.message(cut.id).unwrap().unwrap();
        assert_eq!((cut.status, cut.content.as_str()), (MessageStatus::Stopped, "Partly wr"));
        assert_eq!(db.message(done.id).unwrap().unwrap().status, MessageStatus::Complete);
    }
}
