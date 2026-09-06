//! Commands for the chat panel.

use std::sync::Arc;

use serde::Serialize;
use tauri::State;

use crate::chat::{Chat, ChatStarted, Conversation};
use crate::db::{keys, ConversationSummary, Db};
use crate::error::AppResult;

/// What the chat panel shows when it opens.
#[derive(Debug, Serialize)]
pub struct ChatState {
    /// Every conversation, most recently used first.
    pub conversations: Vec<ConversationSummary>,
    /// The conversation that was open last time, if it still exists.
    pub current: Option<Conversation>,
    /// The conversation an answer is being written in right now, if any.
    pub answering: Option<String>,
}

#[tauri::command]
pub fn chat_state(chat: State<'_, Chat>, db: State<'_, Arc<Db>>) -> AppResult<ChatState> {
    let current = match db.get_setting(keys::ACTIVE_CONVERSATION)? {
        // It may have been deleted since; then the panel starts empty.
        Some(id) => chat.conversation(&id).ok(),
        None => None,
    };
    Ok(ChatState {
        conversations: chat.conversations()?,
        current,
        answering: chat.answering(),
    })
}

#[tauri::command]
pub fn list_conversations(chat: State<'_, Chat>) -> AppResult<Vec<ConversationSummary>> {
    chat.conversations()
}

/// Open a conversation and remember it as the one showing.
#[tauri::command]
pub fn open_conversation(
    chat: State<'_, Chat>,
    db: State<'_, Arc<Db>>,
    id: String,
) -> AppResult<Conversation> {
    let conversation = chat.conversation(&id)?;
    db.set_setting(keys::ACTIVE_CONVERSATION, &id)?;
    Ok(conversation)
}

/// Remember that the panel shows a new, empty chat.
#[tauri::command]
pub fn start_new_chat(db: State<'_, Arc<Db>>) -> AppResult<()> {
    db.delete_setting(keys::ACTIVE_CONVERSATION)
}

/// Ask a question, in `conversation_id` or in a new conversation. The
/// answer arrives as `chat:delta` events and ends with `chat:finished`.
#[tauri::command]
pub async fn send_chat_message(
    chat: State<'_, Chat>,
    db: State<'_, Arc<Db>>,
    conversation_id: Option<String>,
    text: String,
) -> AppResult<ChatStarted> {
    let started = chat.send(conversation_id.as_deref(), &text).await?;
    db.set_setting(keys::ACTIVE_CONVERSATION, &started.conversation.id)?;
    Ok(started)
}

/// Stop the answer being written in a conversation. What was written is kept.
#[tauri::command]
pub async fn stop_chat(chat: State<'_, Chat>, conversation_id: String) -> AppResult<()> {
    chat.stop(&conversation_id).await;
    Ok(())
}

#[tauri::command]
pub async fn delete_conversation(
    chat: State<'_, Chat>,
    db: State<'_, Arc<Db>>,
    id: String,
) -> AppResult<()> {
    chat.delete(&id).await?;
    if db.get_setting(keys::ACTIVE_CONVERSATION)?.as_deref() == Some(id.as_str()) {
        db.delete_setting(keys::ACTIVE_CONVERSATION)?;
    }
    Ok(())
}
