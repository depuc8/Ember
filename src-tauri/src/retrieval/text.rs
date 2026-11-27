//! Turning text into the terms that search and scoring work on.
//!
//! Archives come in many languages, so this stays simple: lower-case,
//! split on anything that is not a letter or digit, and drop common
//! English words. The only stemming is removing a plural `s`, applied the
//! same way to questions and articles so that "rivers" matches "river".

/// Common English words that say nothing about what a question is about.
const STOPWORDS: &[&str] = &[
    "a", "about", "above", "after", "again", "against", "all", "also", "am", "an", "and", "any",
    "are", "as", "at", "be", "because", "been", "before", "being", "below", "between", "both",
    "but", "by", "can", "could", "did", "do", "does", "doing", "down", "during", "each", "explain",
    "few", "for", "from", "further", "give", "had", "has", "have", "having", "he", "her", "here",
    "hers", "him", "his", "how", "i", "if", "in", "into", "is", "it", "its", "just", "know",
    "many", "me", "more", "most", "much", "my", "no", "nor", "not", "of", "off", "on", "once",
    "only", "or", "other", "our", "out", "over", "own", "please", "same", "she", "should", "so",
    "some", "such", "tell", "than", "that", "the", "their", "them", "then", "there", "these",
    "they", "this", "those", "through", "to", "too", "under", "until", "up", "us", "very", "was",
    "we", "were", "what", "when", "where", "which", "while", "who", "whom", "why", "will", "with",
    "would", "you", "your",
];

/// Split `text` into normalised terms, keeping stopwords.
pub fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| normalise(&word.to_lowercase()))
        .collect()
}

fn normalise(word: &str) -> String {
    // A plural "s", but not "ss" ("glass") and not on short words ("is", "gas").
    if word.chars().count() > 3 && word.ends_with('s') && !word.ends_with("ss") {
        word[..word.len() - 1].to_owned()
    } else {
        word.to_owned()
    }
}

fn is_stopword(term: &str) -> bool {
    STOPWORDS.binary_search(&term).is_ok()
}

/// The terms of `text` that carry meaning, in order and without repeats.
/// If every word is a stopword (or the text is not English), all terms are
/// kept rather than none.
pub fn keywords(text: &str) -> Vec<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    // Stopwords are judged as written: normalising first would turn "does"
    // into "doe" and "this" into "thi", which are not on the list.
    let meaningful: Vec<String> = words
        .iter()
        .filter(|word| !is_stopword(word) && word.chars().count() > 1)
        .map(|word| normalise(word))
        .collect();
    let chosen = if meaningful.is_empty() {
        words.iter().map(|word| normalise(word)).collect()
    } else {
        meaningful
    };

    let mut seen = std::collections::HashSet::new();
    chosen
        .into_iter()
        .filter(|term| seen.insert(term.clone()))
        .collect()
}

/// The words of `text` worth searching for, as written (not normalised),
/// for kiwix-serve's own search, which does its own matching.
pub fn search_words(text: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let meaningful: Vec<&str> = words
        .iter()
        .copied()
        .filter(|word| !is_stopword(&word.to_lowercase()) && word.chars().count() > 1)
        .collect();
    let chosen = if meaningful.is_empty() {
        words
    } else {
        meaningful
    };
    chosen
        .into_iter()
        .map(str::to_lowercase)
        .filter(|word| seen.insert(word.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stopword_list_is_sorted_for_binary_search() {
        let mut sorted = STOPWORDS.to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, STOPWORDS);
    }

    #[test]
    fn splits_on_anything_that_is_not_a_letter_or_digit_and_lowercases() {
        assert_eq!(
            tokens("H2O, the Water-cycle!"),
            ["h2o", "the", "water", "cycle"]
        );
        assert_eq!(tokens("  "), Vec::<String>::new());
    }

    #[test]
    fn letters_of_any_script_are_kept() {
        assert_eq!(
            tokens("Ndzhavuko ya Xitsonga"),
            ["ndzhavuko", "ya", "xitsonga"]
        );
        assert_eq!(tokens("水 été Ωmega"), ["水", "été", "ωmega"]);
    }

    #[test]
    fn plurals_match_their_singular() {
        assert_eq!(tokens("rivers river"), ["river", "river"]);
        assert_eq!(
            tokens("glass gas is"),
            ["glass", "gas", "is"],
            "short words and ss are left alone"
        );
    }

    #[test]
    fn keywords_drop_question_words_and_repeats() {
        assert_eq!(keywords("What is water made of?"), ["water", "made"]);
        assert_eq!(keywords("Tell me about rivers and more rivers"), ["river"]);
    }

    #[test]
    fn words_of_quantity_are_not_searched_for() {
        // Searching Vikidia for "much human body water" ranks Blood first;
        // without "much", Human body comes first.
        assert_eq!(
            search_words("How much of the human body is water?"),
            ["human", "body", "water"]
        );
        assert_eq!(
            keywords("How many legs does a spider have?"),
            ["leg", "spider"]
        );
        // "this" must not survive as "thi"; "always" becoming "alway" is fine,
        // since article text is normalised the same way.
        assert_eq!(keywords("Is this always true?"), ["alway", "true"]);
    }

    #[test]
    fn a_question_of_only_stopwords_keeps_its_words() {
        assert_eq!(keywords("Who is he?"), ["who", "is", "he"]);
        // Not English: nothing is dropped.
        assert_eq!(keywords("Ta Vutshila"), ["ta", "vutshila"]);
    }

    #[test]
    fn search_words_keep_the_written_form() {
        assert_eq!(
            search_words("How do Volcanoes erupt?"),
            ["volcanoes", "erupt"]
        );
        assert_eq!(search_words("mati ya nambu"), ["mati", "ya", "nambu"]);
        assert_eq!(search_words("what is it"), ["what", "is", "it"]);
    }
}
