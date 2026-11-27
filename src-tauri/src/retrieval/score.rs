//! Ranking paragraphs against a question with BM25, and choosing the best
//! ones that fit in the space the prompt has for sources.

use std::collections::HashMap;

use super::extract::Paragraph;
use super::text;

/// BM25's term-frequency saturation and length normalisation.
const K1: f64 = 1.2;
const B: f64 = 0.75;
/// Extra weight for query terms that appear in an article's title or a
/// paragraph's heading: they say what the paragraph is about.
const TITLE_BONUS: f64 = 0.6;
const HEADING_BONUS: f64 = 0.3;
/// Table rows ("Tafa | natural geographic object, body of water") are terse
/// lists of values. BM25 rates short text with repeated terms highly, which
/// lets them outrank prose that actually explains something.
const TABLE_ROW_WEIGHT: f64 = 0.5;

/// One article that search found, with its text.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub title: String,
    pub paragraphs: Vec<Paragraph>,
}

/// A paragraph chosen to go into the prompt.
#[derive(Debug, Clone, PartialEq)]
pub struct Chosen {
    /// Index into the candidates passed to `select`.
    pub candidate: usize,
    /// Index of the paragraph inside its candidate.
    pub paragraph: usize,
    pub score: f64,
}

/// Score every paragraph of every candidate against `query_terms`.
/// Returns `(candidate, paragraph, score)` for paragraphs that share at
/// least one term with the query.
pub fn score(candidates: &[Candidate], query_terms: &[String]) -> Vec<Chosen> {
    let docs: Vec<(usize, usize, Vec<String>)> = candidates
        .iter()
        .enumerate()
        .flat_map(|(c, candidate)| {
            candidate
                .paragraphs
                .iter()
                .enumerate()
                .map(move |(p, paragraph)| (c, p, text::tokens(&paragraph.text)))
        })
        .collect();
    if docs.is_empty() || query_terms.is_empty() {
        return Vec::new();
    }

    let n = docs.len() as f64;
    let average_length = docs.iter().map(|(_, _, t)| t.len()).sum::<usize>() as f64 / n;
    let mut document_frequency: HashMap<&str, usize> = HashMap::new();
    for (_, _, terms) in &docs {
        let mut seen = std::collections::HashSet::new();
        for term in terms {
            if seen.insert(term.as_str()) {
                *document_frequency.entry(term.as_str()).or_default() += 1;
            }
        }
    }

    let mut scored = Vec::new();
    for (c, p, terms) in &docs {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for term in terms {
            *counts.entry(term.as_str()).or_default() += 1;
        }
        let length = terms.len() as f64;
        let mut total = 0.0;
        let mut matched = false;
        for query_term in query_terms {
            let Some(&tf) = counts.get(query_term.as_str()) else {
                continue;
            };
            matched = true;
            let df = document_frequency[query_term.as_str()] as f64;
            let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
            let tf = tf as f64;
            total += idf * tf * (K1 + 1.0)
                / (tf + K1 * (1.0 - B + B * length / average_length.max(1.0)));
        }
        if !matched {
            continue;
        }

        let title_terms = text::tokens(&candidates[*c].title);
        let heading_terms = candidates[*c].paragraphs[*p]
            .heading
            .as_deref()
            .map(text::tokens)
            .unwrap_or_default();
        if candidates[*c].paragraphs[*p].text.contains(" | ") {
            total *= TABLE_ROW_WEIGHT;
        }
        for query_term in query_terms {
            if title_terms.contains(query_term) {
                total += TITLE_BONUS;
            }
            if heading_terms.contains(query_term) {
                total += HEADING_BONUS;
            }
        }
        scored.push(Chosen {
            candidate: *c,
            paragraph: *p,
            score: total,
        });
    }
    scored
}

/// Choose the best-scoring paragraphs whose text fits in `budget_chars`,
/// from at most `max_articles` articles. Every article that makes the cut
/// gets its best paragraph before any article gets a second, so one long
/// article cannot crowd out the others. The result is grouped by article
/// (best article first) and in reading order inside each article.
pub fn select(
    candidates: &[Candidate],
    mut scored: Vec<Chosen>,
    budget_chars: usize,
    max_articles: usize,
) -> Vec<(usize, Vec<usize>)> {
    scored.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.candidate.cmp(&b.candidate))
            .then(a.paragraph.cmp(&b.paragraph))
    });

    let size = |c: &Chosen| {
        candidates[c.candidate].paragraphs[c.paragraph]
            .text
            .chars()
            .count()
    };
    let mut used = 0;
    // Articles in the order their best paragraph was taken.
    let mut order: Vec<usize> = Vec::new();
    let mut taken: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut rest = Vec::new();

    // First, the best paragraph of each article, best articles first.
    for chosen in scored {
        if taken.contains_key(&chosen.candidate) || order.len() >= max_articles {
            rest.push(chosen);
            continue;
        }
        if used + size(&chosen) > budget_chars {
            rest.push(chosen);
            continue;
        }
        used += size(&chosen);
        order.push(chosen.candidate);
        taken.insert(chosen.candidate, vec![chosen.paragraph]);
    }
    // Then fill what room is left, best paragraphs first, from those articles.
    for chosen in rest {
        let Some(paragraphs) = taken.get_mut(&chosen.candidate) else {
            continue;
        };
        if paragraphs.contains(&chosen.paragraph) || used + size(&chosen) > budget_chars {
            continue;
        }
        used += size(&chosen);
        paragraphs.push(chosen.paragraph);
    }

    order
        .into_iter()
        .map(|candidate| {
            let mut paragraphs = taken.remove(&candidate).unwrap_or_default();
            paragraphs.sort_unstable();
            (candidate, paragraphs)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retrieval::extract;

    fn candidate(title: &str, paragraphs: &[&str]) -> Candidate {
        Candidate {
            title: title.to_owned(),
            paragraphs: paragraphs
                .iter()
                .map(|text| Paragraph {
                    heading: None,
                    text: (*text).to_owned(),
                })
                .collect(),
        }
    }

    fn terms(query: &str) -> Vec<String> {
        text::keywords(query)
    }

    #[test]
    fn paragraphs_that_share_no_term_with_the_question_are_left_out() {
        let candidates = [candidate(
            "A",
            &["rivers flow to the sea", "mountains are tall and old"],
        )];
        let scored = score(&candidates, &terms("Where do rivers go?"));
        assert_eq!(scored.len(), 1);
        assert_eq!(scored[0].paragraph, 0);
    }

    #[test]
    fn rarer_terms_count_for_more() {
        // "water" is in every paragraph; "evaporation" in only one.
        let candidates = [candidate(
            "Water",
            &[
                "water is everywhere on the planet",
                "water falls as rain onto the land",
                "water rises through evaporation in the sun",
            ],
        )];
        let mut scored = score(&candidates, &terms("water evaporation"));
        scored.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap());
        assert_eq!(scored[0].paragraph, 2);
    }

    #[test]
    fn the_title_and_heading_say_what_a_paragraph_is_about() {
        let mut candidates = vec![
            candidate("Volcano", &["it can erupt with lava and ash"]),
            candidate(
                "Cooking",
                &["a volcano cake can erupt with frosting and sugar"],
            ),
        ];
        let scored = score(&candidates, &terms("volcano erupt"));
        let volcano = scored.iter().find(|s| s.candidate == 0).unwrap().score;
        let cake = scored.iter().find(|s| s.candidate == 1).unwrap().score;
        assert!(volcano > 0.0 && cake > 0.0);

        candidates[1].paragraphs[0].heading = Some("Volcano cakes".to_owned());
        let with_heading = score(&candidates, &terms("volcano erupt"));
        let cake_with_heading = with_heading
            .iter()
            .find(|s| s.candidate == 1)
            .unwrap()
            .score;
        assert!(cake_with_heading > cake);
    }

    #[test]
    fn selection_respects_the_budget_and_the_article_limit() {
        let candidates = [
            candidate(
                "One",
                &["river one alpha text here", "river one beta text here"],
            ),
            candidate("Two", &["river two text here"]),
            candidate("Three", &["river three text here"]),
        ];
        let scored = score(&candidates, &terms("river"));

        let two_articles = select(&candidates, scored.clone(), 10_000, 2);
        assert_eq!(two_articles.len(), 2);

        // Room for one paragraph only.
        let tight = select(&candidates, scored.clone(), 26, 5);
        let paragraphs: usize = tight.iter().map(|(_, p)| p.len()).sum();
        assert_eq!(paragraphs, 1);

        assert!(select(&candidates, scored, 5, 5).is_empty(), "nothing fits");
    }

    #[test]
    fn chosen_paragraphs_are_returned_in_reading_order() {
        let candidates = [candidate(
            "Water",
            &[
                "the water cycle moves water around",
                "unrelated words about something else",
                "water cycle water cycle water cycle",
            ],
        )];
        let scored = score(&candidates, &terms("water cycle"));
        let chosen = select(&candidates, scored, 10_000, 5);
        assert_eq!(
            chosen,
            [(0, vec![0, 2])],
            "best scoring third paragraph still comes after the first"
        );
    }

    #[test]
    fn on_a_real_article_the_answering_paragraph_comes_first() {
        let article = extract::extract(include_str!("fixtures/vikidia_water.html"));
        let candidates = [Candidate {
            title: article.title,
            paragraphs: article.paragraphs,
        }];
        let mut scored = score(
            &candidates,
            &terms("What percentage of an adult human is water?"),
        );
        scored.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap());
        let best = &candidates[0].paragraphs[scored[0].paragraph].text;
        assert!(best.contains("65%"), "best paragraph: {best}");
    }

    #[test]
    fn prose_outranks_a_table_row_with_the_same_terms() {
        let candidates = [
            candidate(
                "Sea",
                &["Tafa | natural geographic object, body of water, marine water body"],
            ),
            candidate(
                "Human body",
                &["An adult human body is made of about 65% water."],
            ),
        ];
        let mut scored = score(&candidates, &terms("human body water"));
        scored.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap());
        assert_eq!(scored[0].candidate, 1);
    }

    #[test]
    fn one_long_article_cannot_crowd_out_the_others() {
        let long: Vec<String> = (0..30)
            .map(|i| format!("river river river paragraph number {i}"))
            .collect();
        let long: Vec<&str> = long.iter().map(String::as_str).collect();
        let candidates = [
            candidate("Rivers", &long),
            candidate("Nile", &["the nile is a river"]),
        ];
        let scored = score(&candidates, &terms("river"));
        // Room for a handful of paragraphs only.
        let chosen = select(&candidates, scored, 200, 5);
        let articles: Vec<usize> = chosen.iter().map(|(c, _)| *c).collect();
        assert_eq!(
            articles,
            [0, 1],
            "the weaker article still gets its best paragraph"
        );
        assert!(
            chosen[0].1.len() > 1,
            "the rest of the room goes to the strongest article"
        );
    }

    #[test]
    fn nothing_to_score_gives_nothing() {
        assert!(score(&[], &terms("water")).is_empty());
        assert!(score(&[candidate("A", &["water"])], &[]).is_empty());
    }
}
