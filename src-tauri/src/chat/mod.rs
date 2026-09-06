//! Conversations with the language model: sending a question, streaming
//! the answer, stopping it, and keeping everything in the database.
//!
//! One answer is written at a time. Asking a new question, in any
//! conversation, first stops the one being written; its text so far is
//! kept and marked as stopped. Stopping aborts the HTTP request, which
//! makes llama-server stop generating at once (checked against build 12359).

pub mod prompt;
pub mod sse;
#[cfg(test)]
mod testserver;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::db::{ChatMessage, ChatRole, ConversationSummary, Db, MessageStatus};
use crate::error::{AppError, AppResult};
use crate::helpers::LlmEndpoint;
use prompt::WireMessage;
use sse::{SseDecoder, StreamEvent};

/// How often the text written so far is saved while an answer streams, so a
/// crash loses little.
const SAVE_INTERVAL: Duration = Duration::from_secs(2);
/// How long stopping waits for the answer's task to wind up.
const STOP_WAIT: Duration = Duration::from_secs(5);

/// How the model is asked to answer. These become settings in a later milestone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChatParams {
    pub temperature: f32,
    pub top_p: f32,
    /// The most tokens an answer may have.
    pub max_tokens: u32,
}

impl Default for ChatParams {
    fn default() -> Self {
        Self {
            temperature: 0.7,
            top_p: 0.95,
            max_tokens: 1024,
        }
    }
}

/// A piece of an answer as it is being written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatDelta {
    pub conversation_id: String,
    pub message_id: i64,
    pub text: String,
}

/// What the UI needs after a question has been accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatStarted {
    pub conversation: ConversationSummary,
    pub question: ChatMessage,
    /// The answer, empty for now; its text arrives as deltas.
    pub answer: ChatMessage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Conversation {
    pub summary: ConversationSummary,
    pub messages: Vec<ChatMessage>,
}

/// Tells the chat where the model is right now, if it is ready.
pub type EndpointSource = Arc<dyn Fn() -> Option<LlmEndpoint> + Send + Sync>;

struct Active {
    generation: u64,
    conversation_id: String,
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

struct Inner {
    db: Arc<Db>,
    endpoint: EndpointSource,
    http: reqwest::Client,
    runtime: Handle,
    params: ChatParams,
    /// The answer being written, if any.
    active: Mutex<Option<Active>>,
    generation: AtomicU64,
    /// Called with each piece of an answer as it arrives.
    on_delta: Box<dyn Fn(&ChatDelta) + Send + Sync>,
    /// Called with the final state of an answer when it ends, however it ends.
    on_finished: Box<dyn Fn(&ChatMessage) + Send + Sync>,
}

#[derive(Clone)]
pub struct Chat {
    inner: Arc<Inner>,
}

/// How an answer's stream ended.
enum StreamEnd {
    Complete,
    Cancelled,
}

impl Chat {
    pub fn new(
        db: Arc<Db>,
        endpoint: EndpointSource,
        runtime: Handle,
        params: ChatParams,
        on_delta: impl Fn(&ChatDelta) + Send + Sync + 'static,
        on_finished: impl Fn(&ChatMessage) + Send + Sync + 'static,
    ) -> AppResult<Self> {
        // Answers cut off by the app closing keep their text.
        db.stop_interrupted_messages()?;
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            // No overall timeout: a long answer on a slow machine takes minutes.
            .build()
            .map_err(|e| AppError::msg(format!("could not create the HTTP client: {e}")))?;
        Ok(Self {
            inner: Arc::new(Inner {
                db,
                endpoint,
                http,
                runtime,
                params,
                active: Mutex::new(None),
                generation: AtomicU64::new(0),
                on_delta: Box::new(on_delta),
                on_finished: Box::new(on_finished),
            }),
        })
    }

    fn active(&self) -> MutexGuard<'_, Option<Active>> {
        self.inner.active.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Conversations, most recently used first.
    pub fn conversations(&self) -> AppResult<Vec<ConversationSummary>> {
        self.inner.db.conversations()
    }

    pub fn conversation(&self, id: &str) -> AppResult<Conversation> {
        let summary = self
            .inner
            .db
            .conversation(id)?
            .ok_or_else(|| AppError::msg("That conversation no longer exists."))?;
        Ok(Conversation {
            messages: self.inner.db.messages(id)?,
            summary,
        })
    }

    /// The conversation an answer is being written in, if any.
    pub fn answering(&self) -> Option<String> {
        self.active().as_ref().map(|active| active.conversation_id.clone())
    }

    /// Ask `text` in a conversation, or in a new one if `conversation_id`
    /// is `None`. Returns as soon as the question is stored; the answer
    /// arrives through the callbacks.
    pub async fn send(&self, conversation_id: Option<&str>, text: &str) -> AppResult<ChatStarted> {
        let question = text.trim();
        if question.is_empty() {
            return Err(AppError::msg("Type a question first."));
        }
        let endpoint = (self.inner.endpoint)()
            .ok_or_else(|| AppError::msg("The language model is not running."))?;

        // One answer at a time: whatever is being written stops here.
        self.stop_current().await;

        let db = &self.inner.db;
        let summary = match conversation_id {
            Some(id) => db
                .conversation(id)?
                .ok_or_else(|| AppError::msg("That conversation no longer exists."))?,
            None => db.create_conversation(&new_id()?, &prompt::title_from(question))?,
        };
        let history = db.messages(&summary.id)?;
        let messages = prompt::build_messages(
            prompt::SYSTEM_PROMPT,
            &history,
            question,
            prompt::prompt_budget(endpoint.context_size, self.inner.params.max_tokens),
        );

        let asked = db.add_message(&summary.id, ChatRole::User, question, MessageStatus::Complete)?;
        let answer = db.add_message(&summary.id, ChatRole::Assistant, "", MessageStatus::Streaming)?;

        let generation = self.inner.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let cancel = CancellationToken::new();
        let this = self.clone();
        let (token, placeholder) = (cancel.clone(), answer.clone());
        {
            // Spawned with the lock held, so the task cannot finish and try
            // to unregister itself before it has been registered.
            let mut active = self.active();
            let task = self.inner.runtime.spawn(async move {
                this.write_answer(generation, &endpoint, messages, placeholder, &token)
                    .await;
            });
            *active = Some(Active {
                generation,
                conversation_id: summary.id.clone(),
                cancel,
                task,
            });
        }

        Ok(ChatStarted {
            conversation: db.conversation(&summary.id)?.unwrap_or(summary),
            question: asked,
            answer,
        })
    }

    /// Stop the answer being written in `conversation_id`, if one is.
    /// Returns once its final text has been saved.
    pub async fn stop(&self, conversation_id: &str) {
        let is_this_one = self
            .active()
            .as_ref()
            .is_some_and(|active| active.conversation_id == conversation_id);
        if is_this_one {
            self.stop_current().await;
        }
    }

    /// Stop whatever answer is being written. Safe to call at any time.
    pub async fn stop_current(&self) {
        let Some(active) = self.active().take() else {
            return;
        };
        active.cancel.cancel();
        // The task saves the text written so far and announces the end.
        let _ = tokio::time::timeout(STOP_WAIT, active.task).await;
    }

    /// Delete a conversation, stopping its answer first if one is being written.
    pub async fn delete(&self, conversation_id: &str) -> AppResult<()> {
        self.stop(conversation_id).await;
        self.inner.db.delete_conversation(conversation_id)
    }

    // --- one answer ----------------------------------------------------------

    /// Stream the answer into `answer`'s row, then record how it ended.
    async fn write_answer(
        &self,
        generation: u64,
        endpoint: &LlmEndpoint,
        messages: Vec<WireMessage>,
        answer: ChatMessage,
        cancel: &CancellationToken,
    ) {
        let mut text = String::new();
        let end = self
            .stream(endpoint, &messages, &answer, cancel, &mut text)
            .await;
        let (status, error) = match end {
            Ok(StreamEnd::Complete) => (MessageStatus::Complete, None),
            Ok(StreamEnd::Cancelled) => (MessageStatus::Stopped, None),
            Err(message) => (MessageStatus::Error, Some(message)),
        };

        let db = &self.inner.db;
        if let Err(e) = db.update_message(answer.id, &text, status, error.as_deref()) {
            eprintln!("ember: could not save an answer: {e}");
        }
        // Unregister only if this is still the registered answer. One that
        // was stopped has already been taken out by whoever stopped it.
        {
            let mut active = self.active();
            if active.as_ref().is_some_and(|a| a.generation == generation) {
                *active = None;
            }
        }
        (self.inner.on_finished)(&ChatMessage {
            content: text,
            status,
            error,
            ..answer
        });
    }

    /// Send the request and collect the streamed text into `text`.
    async fn stream(
        &self,
        endpoint: &LlmEndpoint,
        messages: &[WireMessage],
        answer: &ChatMessage,
        cancel: &CancellationToken,
        text: &mut String,
    ) -> Result<StreamEnd, String> {
        let params = self.inner.params;
        let body = serde_json::json!({
            "messages": messages,
            "stream": true,
            "temperature": params.temperature,
            "top_p": params.top_p,
            "max_tokens": params.max_tokens,
        });
        let request = self
            .inner
            .http
            .post(format!("{}/v1/chat/completions", endpoint.base_url))
            .bearer_auth(&endpoint.api_key)
            .json(&body)
            .send();
        let mut response = tokio::select! {
            _ = cancel.cancelled() => return Ok(StreamEnd::Cancelled),
            response = request => response.map_err(|e| describe(&e))?,
        };

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(sse::error_message(&body)
                .unwrap_or_else(|| format!("The language model answered {status}.")));
        }

        let mut decoder = SseDecoder::default();
        let mut finished = false;
        let mut saved_at = Instant::now();
        loop {
            // Dropping `response` when cancelled closes the connection,
            // which is what tells llama-server to stop generating.
            let chunk = tokio::select! {
                _ = cancel.cancelled() => return Ok(StreamEnd::Cancelled),
                chunk = response.chunk() => chunk.map_err(|e| describe(&e))?,
            };
            let Some(bytes) = chunk else {
                // The stream ended. Without a finish marker it was cut short.
                return if finished {
                    Ok(StreamEnd::Complete)
                } else {
                    Err("The language model stopped answering before it was finished.".to_owned())
                };
            };

            for data in decoder.feed(&bytes) {
                for event in sse::parse_event(&data)? {
                    match event {
                        StreamEvent::Delta(piece) => {
                            text.push_str(&piece);
                            (self.inner.on_delta)(&ChatDelta {
                                conversation_id: answer.conversation_id.clone(),
                                message_id: answer.id,
                                text: piece,
                            });
                        }
                        StreamEvent::Finished(_) => finished = true,
                        StreamEvent::Done => return Ok(StreamEnd::Complete),
                    }
                }
            }

            if saved_at.elapsed() >= SAVE_INTERVAL {
                saved_at = Instant::now();
                let _ = self
                    .inner
                    .db
                    .update_message(answer.id, text, MessageStatus::Streaming, None);
            }
        }
    }
}

fn describe(error: &reqwest::Error) -> String {
    if error.is_connect() {
        "The language model could not be reached. It may have stopped; see its log.".to_owned()
    } else {
        "The connection to the language model was lost while it was answering.".to_owned()
    }
}

/// A random id for a new conversation.
fn new_id() -> AppResult<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|e| AppError::msg(format!("the system could not provide random bytes: {e}")))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::testserver::{Reply, TestModel};
    use super::*;

    struct Fixture {
        model: TestModel,
        db: Arc<Db>,
        chat: Chat,
        deltas: Arc<Mutex<Vec<ChatDelta>>>,
        finished: Arc<Mutex<Vec<ChatMessage>>>,
        /// Flip to false to make the model "not running".
        ready: Arc<std::sync::atomic::AtomicBool>,
    }

    impl Fixture {
        async fn new() -> Self {
            let model = TestModel::start().await;
            let db = Arc::new(Db::open_in_memory());
            let deltas = Arc::new(Mutex::new(Vec::new()));
            let finished = Arc::new(Mutex::new(Vec::new()));
            let ready = Arc::new(std::sync::atomic::AtomicBool::new(true));

            let (base_url, is_ready) = (model.base_url(), ready.clone());
            let endpoint: EndpointSource = Arc::new(move || {
                is_ready.load(Ordering::SeqCst).then(|| LlmEndpoint {
                    base_url: base_url.clone(),
                    api_key: "test-key".to_owned(),
                    context_size: 8192,
                })
            });
            let (delta_sink, finished_sink) = (deltas.clone(), finished.clone());
            let chat = Chat::new(
                db.clone(),
                endpoint,
                Handle::current(),
                ChatParams::default(),
                move |delta: &ChatDelta| delta_sink.lock().unwrap().push(delta.clone()),
                move |message: &ChatMessage| finished_sink.lock().unwrap().push(message.clone()),
            )
            .unwrap();
            Self {
                model,
                db,
                chat,
                deltas,
                finished,
                ready,
            }
        }

        /// Wait until `count` answers have ended, and return the last one.
        async fn ended(&self, count: usize) -> ChatMessage {
            for _ in 0..1000 {
                if self.finished.lock().unwrap().len() >= count {
                    return self.finished.lock().unwrap()[count - 1].clone();
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            panic!("answer {count} never ended; got {:?}", self.finished.lock().unwrap());
        }

        async fn until(&self, what: &str, condition: impl Fn() -> bool) {
            for _ in 0..1000 {
                if condition() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            panic!("timed out waiting until {what}");
        }

        fn streamed_text(&self) -> String {
            self.deltas.lock().unwrap().iter().map(|d| d.text.as_str()).collect()
        }
    }

    #[tokio::test]
    async fn a_question_starts_a_conversation_and_its_answer_is_streamed_and_saved() {
        let f = Fixture::new().await;
        f.model.reply(Reply::words(&["Water", " is", " H2O", "."]));

        let started = f.chat.send(None, "  What is water?  ").await.unwrap();
        assert_eq!(started.conversation.title, "What is water?");
        assert_eq!(started.question.content, "What is water?");
        assert_eq!(started.question.role, ChatRole::User);
        assert_eq!(started.answer.status, MessageStatus::Streaming);
        assert_eq!(started.answer.content, "");

        let answer = f.ended(1).await;
        assert_eq!(answer.id, started.answer.id);
        assert_eq!(answer.content, "Water is H2O.");
        assert_eq!(answer.status, MessageStatus::Complete);
        assert_eq!(answer.error, None);
        assert_eq!(f.streamed_text(), "Water is H2O.", "the pieces add up to the answer");
        assert!(f.deltas.lock().unwrap().iter().all(|d| d.message_id == answer.id));

        // It is all in the database.
        let stored = f.chat.conversation(&started.conversation.id).unwrap();
        let shape: Vec<_> = stored
            .messages
            .iter()
            .map(|m| (m.role, m.content.as_str(), m.status))
            .collect();
        assert_eq!(
            shape,
            [
                (ChatRole::User, "What is water?", MessageStatus::Complete),
                (ChatRole::Assistant, "Water is H2O.", MessageStatus::Complete),
            ]
        );
        assert_eq!(f.chat.answering(), None);
    }

    #[tokio::test]
    async fn the_request_carries_the_key_the_instructions_and_the_question() {
        let f = Fixture::new().await;
        f.model.reply(Reply::words(&["ok"]));
        f.chat.send(None, "What is water?").await.unwrap();
        f.ended(1).await;

        let request = f.model.requests().remove(0);
        assert_eq!(request.authorization.as_deref(), Some("Bearer test-key"));
        assert_eq!(request.body["stream"], true);
        assert_eq!(request.body["max_tokens"], 1024);
        let messages = request.body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["role"], "system");
        assert_eq!(messages[0]["content"], prompt::SYSTEM_PROMPT);
        assert_eq!(messages[1]["role"], "user");
        assert_eq!(messages[1]["content"], "What is water?");
    }

    #[tokio::test]
    async fn a_follow_up_sends_the_earlier_turns_as_memory() {
        let f = Fixture::new().await;
        f.model.reply(Reply::words(&["H2O."]));
        let first = f.chat.send(None, "What is water?").await.unwrap();
        f.ended(1).await;

        f.model.reply(Reply::words(&["Frozen water."]));
        let second = f
            .chat
            .send(Some(&first.conversation.id), "And ice?")
            .await
            .unwrap();
        f.ended(2).await;
        assert_eq!(second.conversation.id, first.conversation.id);
        assert_eq!(second.conversation.message_count, 4);

        let sent: Vec<(String, String)> = f.model.requests()[1].body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .skip(1)
            .map(|m| (m["role"].as_str().unwrap().to_owned(), m["content"].as_str().unwrap().to_owned()))
            .collect();
        assert_eq!(
            sent,
            [
                ("user".to_owned(), "What is water?".to_owned()),
                ("assistant".to_owned(), "H2O.".to_owned()),
                ("user".to_owned(), "And ice?".to_owned()),
            ]
        );
    }

    #[tokio::test]
    async fn stopping_ends_the_answer_at_once_and_keeps_what_was_written() {
        let f = Fixture::new().await;
        f.model.reply(Reply::words(&["Water", " is"]).then_hang());
        let started = f.chat.send(None, "What is water?").await.unwrap();
        f.until("two pieces have arrived", || f.streamed_text() == "Water is").await;
        assert_eq!(f.chat.answering().as_deref(), Some(started.conversation.id.as_str()));

        let before = Instant::now();
        f.chat.stop(&started.conversation.id).await;
        assert!(before.elapsed() < Duration::from_secs(2), "stop must not wait for the model");

        // By the time stop returns, the final state is saved and announced.
        let stored = f.db.message(started.answer.id).unwrap().unwrap();
        assert_eq!(stored.content, "Water is");
        assert_eq!(stored.status, MessageStatus::Stopped);
        assert_eq!(f.finished.lock().unwrap().len(), 1);
        assert_eq!(f.chat.answering(), None);

        // The model saw the connection close, which is what stops it generating.
        f.until("the model noticed the disconnect", || f.model.disconnects() == 1).await;

        // Stopping again, or stopping something else, is harmless.
        f.chat.stop(&started.conversation.id).await;
        f.chat.stop("no-such-conversation").await;
        f.chat.stop_current().await;
        assert_eq!(f.finished.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn stopping_one_conversation_does_not_stop_another() {
        let f = Fixture::new().await;
        f.model.reply(Reply::words(&["Still"]).then_hang());
        let started = f.chat.send(None, "Question").await.unwrap();
        f.until("a piece has arrived", || f.streamed_text() == "Still").await;

        f.chat.stop("a-different-conversation").await;
        assert_eq!(f.chat.answering().as_deref(), Some(started.conversation.id.as_str()));
        assert!(f.finished.lock().unwrap().is_empty());
        f.chat.stop_current().await;
    }

    #[tokio::test]
    async fn asking_again_stops_the_answer_in_progress_and_keeps_its_text() {
        let f = Fixture::new().await;
        f.model.reply(Reply::words(&["First", " answer"]).then_hang());
        let first = f.chat.send(None, "First question").await.unwrap();
        f.until("the first answer is under way", || f.streamed_text() == "First answer").await;

        f.model.reply(Reply::words(&["Second."]));
        let second = f.chat.send(None, "Second question").await.unwrap();
        assert_ne!(second.conversation.id, first.conversation.id);

        let stopped = f.ended(1).await;
        assert_eq!(stopped.id, first.answer.id);
        assert_eq!((stopped.status, stopped.content.as_str()), (MessageStatus::Stopped, "First answer"));

        let done = f.ended(2).await;
        assert_eq!(done.id, second.answer.id);
        assert_eq!((done.status, done.content.as_str()), (MessageStatus::Complete, "Second."));
        assert_eq!(f.chat.answering(), None);
    }

    #[tokio::test]
    async fn a_stopped_answer_is_remembered_in_the_next_question() {
        let f = Fixture::new().await;
        f.model.reply(Reply::words(&["Water is"]).then_hang());
        let started = f.chat.send(None, "What is water?").await.unwrap();
        f.until("a piece has arrived", || f.streamed_text() == "Water is").await;
        f.chat.stop(&started.conversation.id).await;

        f.model.reply(Reply::words(&["Sure."]));
        f.chat.send(Some(&started.conversation.id), "Go on").await.unwrap();
        f.ended(2).await;
        let sent = &f.model.requests()[1].body["messages"];
        assert_eq!(sent[2]["role"], "assistant");
        assert_eq!(sent[2]["content"], "Water is");
        assert_eq!(sent[3]["content"], "Go on");
    }

    #[tokio::test]
    async fn an_error_from_the_model_is_stored_with_its_own_words() {
        let f = Fixture::new().await;
        f.model.reply(Reply::error(
            400,
            r#"{"error":{"code":400,"message":"the request exceeds the available context size","type":"exceed_context_size_error"}}"#,
        ));
        let started = f.chat.send(None, "A question").await.unwrap();
        let answer = f.ended(1).await;

        assert_eq!(answer.status, MessageStatus::Error);
        assert_eq!(
            answer.error.as_deref(),
            Some("the request exceeds the available context size")
        );
        assert_eq!(answer.content, "");
        assert_eq!(f.db.message(started.answer.id).unwrap().unwrap(), answer);
        // The question is kept, so it can be seen and asked again.
        assert_eq!(f.db.messages(&started.conversation.id).unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_connection_that_drops_mid_answer_is_an_error_that_keeps_the_text() {
        let f = Fixture::new().await;
        f.model.reply(Reply::words(&["Half", " an"]).then_drop());
        f.chat.send(None, "A question").await.unwrap();
        let answer = f.ended(1).await;

        assert_eq!(answer.status, MessageStatus::Error);
        assert_eq!(answer.content, "Half an");
        assert!(answer.error.as_deref().unwrap().contains("before it was finished"), "{answer:?}");
    }

    #[tokio::test]
    async fn a_failed_question_is_left_out_of_later_memory() {
        let f = Fixture::new().await;
        f.model.reply(Reply::error(500, "boom"));
        let started = f.chat.send(None, "Failed question").await.unwrap();
        let failed = f.ended(1).await;
        assert_eq!(failed.error.as_deref(), Some("The language model answered 500 Internal Server Error."));

        f.model.reply(Reply::words(&["Fine."]));
        f.chat.send(Some(&started.conversation.id), "Second try").await.unwrap();
        f.ended(2).await;
        let sent = f.model.requests()[1].body["messages"].as_array().unwrap().clone();
        let roles: Vec<_> = sent.iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["system", "user"], "the unanswered question is not repeated");
        assert_eq!(sent[1]["content"], "Second try");
    }

    #[tokio::test]
    async fn nothing_is_stored_when_the_model_is_not_running_or_the_question_is_empty() {
        let f = Fixture::new().await;
        f.ready.store(false, Ordering::SeqCst);
        let error = f.chat.send(None, "Hello?").await.unwrap_err();
        assert_eq!(error.to_string(), "The language model is not running.");

        f.ready.store(true, Ordering::SeqCst);
        let error = f.chat.send(None, "   \n ").await.unwrap_err();
        assert_eq!(error.to_string(), "Type a question first.");

        assert!(f.chat.conversations().unwrap().is_empty());
        assert!(f.model.requests().is_empty());
    }

    #[tokio::test]
    async fn asking_in_a_conversation_that_was_deleted_is_refused() {
        let f = Fixture::new().await;
        let error = f.chat.send(Some("gone"), "Hello?").await.unwrap_err();
        assert_eq!(error.to_string(), "That conversation no longer exists.");
        assert!(f.chat.conversation("gone").is_err());
    }

    #[tokio::test]
    async fn deleting_a_conversation_stops_its_answer_and_removes_everything() {
        let f = Fixture::new().await;
        f.model.reply(Reply::words(&["Writing"]).then_hang());
        let started = f.chat.send(None, "Question").await.unwrap();
        f.until("a piece has arrived", || f.streamed_text() == "Writing").await;

        f.chat.delete(&started.conversation.id).await.unwrap();
        assert_eq!(f.chat.answering(), None);
        assert!(f.chat.conversations().unwrap().is_empty());
        assert!(f.db.messages(&started.conversation.id).unwrap().is_empty());
        assert_eq!(f.db.message(started.answer.id).unwrap(), None);
    }

    #[tokio::test]
    async fn conversations_are_listed_with_the_most_recent_first() {
        let f = Fixture::new().await;
        for question in ["First topic", "Second topic"] {
            f.model.reply(Reply::words(&["ok"]));
            f.chat.send(None, question).await.unwrap();
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        f.ended(2).await;
        let titles: Vec<_> = f.chat.conversations().unwrap().into_iter().map(|c| c.title).collect();
        assert_eq!(titles, ["Second topic", "First topic"]);
    }

    #[test]
    fn ids_are_random_hex() {
        let (a, b) = (new_id().unwrap(), new_id().unwrap());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }
}
