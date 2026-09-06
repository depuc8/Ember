//! Building the list of messages sent to the model: instructions, as much
//! of the conversation so far as fits, and the new question.

use serde::Serialize;

use crate::db::{ChatMessage, ChatRole, MessageStatus};

/// What the model is told about itself when it is not answering from
/// library sources.
pub const SYSTEM_PROMPT: &str = "You are Ember, an assistant that runs entirely on the user's \
computer with no internet access. Answer clearly and concisely. If you are not sure of something, \
say so instead of guessing. Use Markdown when it makes the answer easier to read.";

/// A rough upper bound on characters per token, used to keep the prompt
/// inside the context window without tokenising. Erring low means sending
/// a little less history, never overflowing.
const CHARS_PER_TOKEN: usize = 3;
/// Tokens set aside for the chat template's own markup.
const TEMPLATE_MARGIN_TOKENS: usize = 256;

/// One message in the request to the model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WireMessage {
    pub role: &'static str,
    pub content: String,
}

impl WireMessage {
    fn new(role: &'static str, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
        }
    }
}

/// How many characters of prompt fit, leaving room for the answer.
pub fn prompt_budget(context_tokens: u32, answer_tokens: u32) -> usize {
    (context_tokens as usize)
        .saturating_sub(answer_tokens as usize)
        .saturating_sub(TEMPLATE_MARGIN_TOKENS)
        * CHARS_PER_TOKEN
}

/// The messages to send for `question`, given the conversation so far.
///
/// History is kept as whole question-and-answer pairs, newest first, until
/// `budget_chars` is used up; the oldest are dropped. Questions that never
/// got an answer (an error, or stopped before any text) are left out, so
/// the roles always alternate, which the model's chat template requires.
pub fn build_messages(
    system: &str,
    history: &[ChatMessage],
    question: &str,
    budget_chars: usize,
) -> Vec<WireMessage> {
    // Pair each question with the answer that followed it.
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    let mut pending_question: Option<&str> = None;
    for message in history {
        match message.role {
            ChatRole::User => pending_question = Some(&message.content),
            ChatRole::Assistant => {
                let answered = !message.content.trim().is_empty()
                    && matches!(message.status, MessageStatus::Complete | MessageStatus::Stopped);
                if let (Some(asked), true) = (pending_question.take(), answered) {
                    pairs.push((asked, &message.content));
                }
            }
        }
    }

    let mut used = system.chars().count() + question.chars().count();
    let mut kept: Vec<(&str, &str)> = Vec::new();
    for (asked, answer) in pairs.into_iter().rev() {
        let size = asked.chars().count() + answer.chars().count();
        if used + size > budget_chars {
            break;
        }
        used += size;
        kept.push((asked, answer));
    }

    let mut messages = vec![WireMessage::new("system", system)];
    for (asked, answer) in kept.into_iter().rev() {
        messages.push(WireMessage::new("user", asked));
        messages.push(WireMessage::new("assistant", answer));
    }
    messages.push(WireMessage::new("user", question));
    messages
}

/// A title for a new conversation: the first line of its first message,
/// cut to a readable length.
pub fn title_from(text: &str) -> String {
    const MAX_CHARS: usize = 60;
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("");
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MAX_CHARS {
        return line;
    }
    let cut: String = line.chars().take(MAX_CHARS).collect();
    // Prefer to end on a whole word: unless the cut already fell between
    // two words, back up to the last space.
    let mid_word = line.chars().nth(MAX_CHARS).is_some_and(|next| !next.is_whitespace());
    let cut = match cut.rfind(' ') {
        Some(space) if mid_word && space > MAX_CHARS / 2 => &cut[..space],
        _ => cut.as_str(),
    };
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(role: ChatRole, content: &str, status: MessageStatus) -> ChatMessage {
        ChatMessage {
            id: 0,
            conversation_id: "c".to_owned(),
            role,
            content: content.to_owned(),
            status,
            error: None,
            created_at: String::new(),
        }
    }
    fn user(content: &str) -> ChatMessage {
        message(ChatRole::User, content, MessageStatus::Complete)
    }
    fn assistant(content: &str) -> ChatMessage {
        message(ChatRole::Assistant, content, MessageStatus::Complete)
    }
    fn shape(messages: &[WireMessage]) -> Vec<(&str, &str)> {
        messages.iter().map(|m| (m.role, m.content.as_str())).collect()
    }

    #[test]
    fn a_first_question_is_just_instructions_and_the_question() {
        let messages = build_messages("SYS", &[], "What is water?", 10_000);
        assert_eq!(shape(&messages), [("system", "SYS"), ("user", "What is water?")]);
    }

    #[test]
    fn earlier_turns_are_sent_in_order_before_the_new_question() {
        let history = [
            user("What is water?"),
            assistant("H2O."),
            user("And ice?"),
            assistant("Frozen water."),
        ];
        let messages = build_messages("SYS", &history, "And steam?", 10_000);
        assert_eq!(
            shape(&messages),
            [
                ("system", "SYS"),
                ("user", "What is water?"),
                ("assistant", "H2O."),
                ("user", "And ice?"),
                ("assistant", "Frozen water."),
                ("user", "And steam?"),
            ]
        );
    }

    #[test]
    fn the_oldest_turns_are_dropped_when_the_budget_runs_out() {
        let history = [
            user("old question, forty characters long...."),
            assistant("old answer, forty characters long......."),
            user("recent question"),
            assistant("recent answer"),
        ];
        // Room for the instructions, the new question and the recent pair only.
        let messages = build_messages("SYS", &history, "new", 3 + 3 + 28 + 10);
        assert_eq!(
            shape(&messages),
            [
                ("system", "SYS"),
                ("user", "recent question"),
                ("assistant", "recent answer"),
                ("user", "new"),
            ]
        );
    }

    #[test]
    fn the_question_is_always_sent_even_if_nothing_else_fits() {
        let history = [user("q"), assistant("a")];
        let messages = build_messages("SYS", &history, "a very long question", 0);
        assert_eq!(shape(&messages), [("system", "SYS"), ("user", "a very long question")]);
    }

    #[test]
    fn a_pair_is_kept_whole_or_not_at_all() {
        let history = [user("12345"), assistant("1234567890")];
        // Room for the question of the pair but not its answer.
        let messages = build_messages("", &history, "", 8);
        assert_eq!(shape(&messages), [("system", ""), ("user", "")]);
    }

    #[test]
    fn unanswered_questions_are_left_out_so_roles_alternate() {
        let history = [
            user("answered"),
            assistant("yes"),
            user("this one failed"),
            message(ChatRole::Assistant, "", MessageStatus::Error),
            user("stopped before any text"),
            message(ChatRole::Assistant, "  ", MessageStatus::Stopped),
            user("stopped part way"),
            message(ChatRole::Assistant, "partial ans", MessageStatus::Stopped),
            user("never answered at all"),
        ];
        let messages = build_messages("SYS", &history, "next", 10_000);
        assert_eq!(
            shape(&messages),
            [
                ("system", "SYS"),
                ("user", "answered"),
                ("assistant", "yes"),
                ("user", "stopped part way"),
                ("assistant", "partial ans"),
                ("user", "next"),
            ]
        );
        // After the instructions, roles strictly alternate and end on the user.
        let roles: Vec<_> = messages.iter().skip(1).map(|m| m.role).collect();
        for pair in roles.windows(2) {
            assert_ne!(pair[0], pair[1]);
        }
        assert_eq!(roles.last(), Some(&"user"));
    }

    #[test]
    fn an_answer_still_being_written_is_not_history() {
        let history = [user("q"), message(ChatRole::Assistant, "half", MessageStatus::Streaming)];
        let messages = build_messages("SYS", &history, "next", 10_000);
        assert_eq!(shape(&messages), [("system", "SYS"), ("user", "next")]);
    }

    #[test]
    fn the_budget_leaves_room_for_the_answer_and_never_underflows() {
        assert_eq!(prompt_budget(8192, 1024), (8192 - 1024 - 256) * 3);
        assert_eq!(prompt_budget(512, 1024), 0);
    }

    #[test]
    fn titles_are_the_first_line_tidied_and_cut_on_a_word() {
        assert_eq!(title_from("  What is water?  "), "What is water?");
        assert_eq!(title_from("\n\nFirst   real line\nsecond line"), "First real line");
        assert_eq!(title_from(""), "");
        let long = "Explain in detail how the water cycle moves moisture between oceans and land";
        let title = title_from(long);
        assert_eq!(title, "Explain in detail how the water cycle moves moisture between…");
        assert!(title.chars().count() <= 61);
        assert_eq!(
            title_from("Explain in detail how the water cycle moves moisture betweenness of things"),
            "Explain in detail how the water cycle moves moisture…"
        );
        // No spaces to cut on: cut mid-word rather than return nothing.
        assert_eq!(title_from(&"x".repeat(100)).chars().count(), 61);
    }
}
