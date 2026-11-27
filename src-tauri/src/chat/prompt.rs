//! Building the list of messages sent to the model: instructions (with the
//! numbered library sources, when there are any), as much of the
//! conversation so far as fits, and the new question.

use serde::Serialize;

use crate::db::{ChatMessage, ChatRole, MessageSource, MessageStatus};

/// What the model is told about itself when it is not answering from
/// library sources.
pub const SYSTEM_PROMPT: &str = "You are Ember, a helpful and knowledgeable assistant. Answer the \
user's question directly and concisely. If you do not know something, say so instead of guessing. \
Use Markdown when it makes the answer easier to read.";

/// Instructions when the answer has library sources to draw on.
const GROUNDED_PROMPT: &str = "You are Ember, a helpful and knowledgeable assistant. Answer the \
user's question using the numbered sources below, which come from the user's offline library. \
After each fact you take from a source, cite that source's number in square brackets, like [1]. \
Cite only a source that actually says what you wrote, never all of them at once. If the sources \
do not answer the question, say so, then answer from your own knowledge without citing. Use Markdown when it makes the answer easier to read.";

/// Instructions for turning a follow-up into a standalone search.
const REWRITE_PROMPT: &str = "Rewrite the user's last question as a short standalone search query \
for an encyclopedia, using the conversation for context. Reply with the query only: a few words, \
no explanation, no quotes.";

/// How much of each earlier answer the rewrite sees; the topic is what matters.
const REWRITE_ANSWER_CHARS: usize = 300;
/// The longest query a rewrite may produce before it is not trusted.
const REWRITE_MAX_CHARS: usize = 120;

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

/// The instructions for an answer drawing on `sources`: what to do, then
/// each source with its number, title, library and text.
pub fn grounded_system(sources: &[MessageSource]) -> String {
    let mut system = String::from(GROUNDED_PROMPT);
    system.push_str("\n\nSources:");
    for source in sources {
        system.push_str(&format!(
            "\n\n[{}] {} ({})\n{}",
            source.number, source.title, source.library_title, source.excerpt
        ));
    }
    system
}

/// Remove citation markers such as `[1]` or `[2, 3]` from an earlier
/// answer. Its sources are not given to the model again, so the numbers
/// would point at the wrong ones.
pub fn strip_citations(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('[') {
        let (before, from) = rest.split_at(start);
        out.push_str(before);
        let marker_end = from.find(']').filter(|&end| {
            let inside = &from[1..end];
            !inside.is_empty()
                && inside.split(',').all(|n| {
                    let n = n.trim();
                    !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit())
                })
                // `[1](...)` is a Markdown link, not a citation.
                && !from[end + 1..].starts_with('(')
        });
        match marker_end {
            Some(end) => {
                // Drop the space before the marker too: "water [1]." -> "water."
                if out.ends_with(' ') {
                    out.pop();
                }
                rest = &from[end + 1..];
            }
            None => {
                out.push('[');
                rest = &from[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The question-and-answer pairs of a conversation that got an answer.
fn answered_pairs(history: &[ChatMessage]) -> Vec<(&str, &str)> {
    let mut pairs = Vec::new();
    let mut pending_question: Option<&str> = None;
    for message in history {
        match message.role {
            ChatRole::User => pending_question = Some(&message.content),
            ChatRole::Assistant => {
                let answered = !message.content.trim().is_empty()
                    && matches!(
                        message.status,
                        MessageStatus::Complete | MessageStatus::Stopped
                    );
                if let (Some(asked), true) = (pending_question.take(), answered) {
                    pairs.push((asked, message.content.as_str()));
                }
            }
        }
    }
    pairs
}

/// Whether the conversation has earlier turns a follow-up could refer to.
pub fn has_earlier_turns(history: &[ChatMessage]) -> bool {
    !answered_pairs(history).is_empty()
}

/// The request that turns `question` into a standalone search query, using
/// the last two turns of the conversation.
pub fn rewrite_messages(history: &[ChatMessage], question: &str) -> Vec<WireMessage> {
    let pairs = answered_pairs(history);
    let mut messages = vec![WireMessage::new("system", REWRITE_PROMPT)];
    for (asked, answer) in pairs.iter().rev().take(2).rev() {
        let answer: String = strip_citations(answer)
            .chars()
            .take(REWRITE_ANSWER_CHARS)
            .collect();
        messages.push(WireMessage::new("user", *asked));
        messages.push(WireMessage::new("assistant", answer));
    }
    messages.push(WireMessage::new("user", question));
    messages
}

/// The search query in a rewrite's reply, or `fallback` if the reply is not
/// a usable query.
pub fn clean_rewrite(reply: &str, fallback: &str) -> String {
    let line = reply
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let line = line
        .strip_prefix("Query:")
        .or_else(|| line.strip_prefix("query:"))
        .or_else(|| line.strip_prefix("Search query:"))
        .unwrap_or(line);
    let query = line
        .trim()
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '*' | '`' | '“' | '”'))
        .trim();
    if query.is_empty() || query.chars().count() > REWRITE_MAX_CHARS {
        fallback.to_owned()
    } else {
        query.to_owned()
    }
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
    let pairs: Vec<(&str, String)> = answered_pairs(history)
        .into_iter()
        .map(|(asked, answer)| (asked, strip_citations(answer)))
        .collect();

    let mut used = system.chars().count() + question.chars().count();
    let mut kept: Vec<(&str, String)> = Vec::new();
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
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MAX_CHARS {
        return line;
    }
    let cut: String = line.chars().take(MAX_CHARS).collect();
    // Prefer to end on a whole word: unless the cut already fell between
    // two words, back up to the last space.
    let mid_word = line
        .chars()
        .nth(MAX_CHARS)
        .is_some_and(|next| !next.is_whitespace());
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
            grounding: None,
            sources: Vec::new(),
        }
    }
    fn user(content: &str) -> ChatMessage {
        message(ChatRole::User, content, MessageStatus::Complete)
    }
    fn assistant(content: &str) -> ChatMessage {
        message(ChatRole::Assistant, content, MessageStatus::Complete)
    }
    fn shape(messages: &[WireMessage]) -> Vec<(&str, &str)> {
        messages
            .iter()
            .map(|m| (m.role, m.content.as_str()))
            .collect()
    }

    #[test]
    fn a_first_question_is_just_instructions_and_the_question() {
        let messages = build_messages("SYS", &[], "What is water?", 10_000);
        assert_eq!(
            shape(&messages),
            [("system", "SYS"), ("user", "What is water?")]
        );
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
        assert_eq!(
            shape(&messages),
            [("system", "SYS"), ("user", "a very long question")]
        );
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
        let history = [
            user("q"),
            message(ChatRole::Assistant, "half", MessageStatus::Streaming),
        ];
        let messages = build_messages("SYS", &history, "next", 10_000);
        assert_eq!(shape(&messages), [("system", "SYS"), ("user", "next")]);
    }

    #[test]
    fn the_budget_leaves_room_for_the_answer_and_never_underflows() {
        assert_eq!(prompt_budget(8192, 1024), (8192 - 1024 - 256) * 3);
        assert_eq!(prompt_budget(512, 1024), 0);
    }

    fn source(number: u32, title: &str, excerpt: &str) -> MessageSource {
        MessageSource {
            number,
            library_id: "lib".to_owned(),
            library_title: "Vikidia".to_owned(),
            path: title.to_owned(),
            title: title.to_owned(),
            excerpt: excerpt.to_owned(),
        }
    }

    #[test]
    fn the_grounded_instructions_list_each_numbered_source() {
        let system = grounded_system(&[
            source(1, "Water", "Water is H2O."),
            source(2, "Ice", "Ice is frozen water.\n\nIt floats."),
        ]);
        assert!(system.starts_with(GROUNDED_PROMPT));
        assert!(
            system.contains("[1] Water (Vikidia)\nWater is H2O."),
            "{system}"
        );
        assert!(
            system.contains("[2] Ice (Vikidia)\nIce is frozen water.\n\nIt floats."),
            "{system}"
        );
        assert!(system.find("[1]").unwrap() < system.find("[2] Ice").unwrap());
    }

    #[test]
    fn citation_markers_are_removed_from_earlier_answers() {
        assert_eq!(
            strip_citations("Water is H2O [1]. Ice floats [2, 3]."),
            "Water is H2O. Ice floats."
        );
        assert_eq!(strip_citations("No markers here."), "No markers here.");
        // Things that only look a bit like markers stay.
        assert_eq!(
            strip_citations("See [note] and [1](http://x) and [1234] and [ ]."),
            "See [note] and [1](http://x) and [1234] and [ ]."
        );
        assert_eq!(strip_citations("Unclosed [1"), "Unclosed [1");
    }

    #[test]
    fn earlier_answers_go_to_the_model_without_their_citations() {
        let history = [user("What is water?"), assistant("Water is H2O [1].")];
        let messages = build_messages("SYS", &history, "And ice?", 10_000);
        assert_eq!(messages[2].content, "Water is H2O.");
    }

    #[test]
    fn a_rewrite_sees_the_last_two_turns_and_the_question() {
        let history = [
            user("first"),
            assistant("one"),
            user("What is water?"),
            assistant("Water is H2O [1]."),
            user("Tell me about ice"),
            assistant(&"Ice is frozen water. ".repeat(50)),
        ];
        let messages = rewrite_messages(&history, "And steam?");
        let shape: Vec<_> = messages.iter().map(|m| m.role).collect();
        assert_eq!(
            shape,
            ["system", "user", "assistant", "user", "assistant", "user"]
        );
        assert_eq!(messages[0].content, REWRITE_PROMPT);
        assert_eq!(
            messages[1].content, "What is water?",
            "only the last two turns"
        );
        assert_eq!(messages[2].content, "Water is H2O.");
        assert!(messages[4].content.chars().count() <= REWRITE_ANSWER_CHARS);
        assert_eq!(messages[5].content, "And steam?");
    }

    #[test]
    fn earlier_turns_are_only_those_that_got_an_answer() {
        assert!(!has_earlier_turns(&[]));
        assert!(!has_earlier_turns(&[
            user("q"),
            message(ChatRole::Assistant, "", MessageStatus::Error)
        ]));
        assert!(has_earlier_turns(&[user("q"), assistant("a")]));
    }

    #[test]
    fn a_rewrite_reply_is_tidied_and_rejected_when_unusable() {
        assert_eq!(
            clean_rewrite("water vapour steam\n", "And steam?"),
            "water vapour steam"
        );
        assert_eq!(
            clean_rewrite("\n  \"steam water cycle\"  ", "x"),
            "steam water cycle"
        );
        assert_eq!(clean_rewrite("Query: ice formation", "x"), "ice formation");
        assert_eq!(clean_rewrite("**steam**", "x"), "steam");
        assert_eq!(clean_rewrite("", "And steam?"), "And steam?");
        assert_eq!(
            clean_rewrite(&"word ".repeat(40), "And steam?"),
            "And steam?",
            "a rambling reply is not a query"
        );
    }

    #[test]
    fn titles_are_the_first_line_tidied_and_cut_on_a_word() {
        assert_eq!(title_from("  What is water?  "), "What is water?");
        assert_eq!(
            title_from("\n\nFirst   real line\nsecond line"),
            "First real line"
        );
        assert_eq!(title_from(""), "");
        let long = "Explain in detail how the water cycle moves moisture between oceans and land";
        let title = title_from(long);
        assert_eq!(
            title,
            "Explain in detail how the water cycle moves moisture between…"
        );
        assert!(title.chars().count() <= 61);
        assert_eq!(
            title_from(
                "Explain in detail how the water cycle moves moisture betweenness of things"
            ),
            "Explain in detail how the water cycle moves moisture…"
        );
        // No spaces to cut on: cut mid-word rather than return nothing.
        assert_eq!(title_from(&"x".repeat(100)).chars().count(), 61);
    }
}
