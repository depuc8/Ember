//! Taking the readable text out of an archived article.
//!
//! Written against real pages: Wikipedia archives (text in
//! `#mw-content-text`), Vikidia's older MediaWiki layout (text in
//! `.mw-parser-output`), and plain archived sites. Navigation, footers,
//! reference lists, banners and scripts are left out; what remains is split
//! into paragraphs, each remembering the heading it sits under.

use scraper::{ElementRef, Html, Node, Selector};

/// Where the article's own text is, most specific first.
const CONTENT_ROOTS: &[&str] = &[
    "#mw-content-text",
    ".mw-parser-output",
    "main",
    "article",
    "[role=main]",
    "#content",
    "body",
];

/// Elements that are never part of the text.
const SKIPPED_TAGS: &[&str] = &[
    "script", "style", "noscript", "template", "nav", "footer", "header", "aside", "form",
    "button", "input", "select", "textarea", "svg", "math", "iframe", "object", "audio", "video",
    "canvas", "img", "picture",
    // Pictures and their captions. Archives without pictures keep the
    // captions ("Photomontage on the theme of water."), which answer nothing.
    "figure",
];

/// Class or id fragments of boxes that are not article text.
const SKIPPED_MARKERS: &[&str] = &[
    "navbox",
    "vertical-navbox",
    "reference",
    "reflist",
    "mw-editsection",
    "mw-jump-link",
    "zim-footer",
    "catlinks",
    "noprint",
    "metadata",
    "hatnote",
    "toc",
    "multi-banner",
    "banner-level",
    "sistersitebox",
    "mw-cite-backlink",
    "printfooter",
];

/// Links to portal pages. A table holding one is a portal banner ("Human
/// body Portal — All articles about the Human body"), which some archives
/// mark only with inline styles.
const PORTAL_LINKS: &str = r#"a[href^="Portal:"], a[href^="Portal%3A"], a[href^="Portal%3a"]"#;

/// Elements that start a new paragraph.
const BLOCK_TAGS: &[&str] = &[
    "p",
    "div",
    "section",
    "li",
    "ul",
    "ol",
    "dl",
    "dd",
    "dt",
    "blockquote",
    "pre",
    "table",
    "tr",
    "caption",
    "details",
    "summary",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "br",
    "hr",
];

/// Paragraphs longer than this are split at sentence ends.
const MAX_PARAGRAPH_CHARS: usize = 700;
/// Shorter text is navigation crumbs or labels, not content.
const MIN_PARAGRAPH_WORDS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paragraph {
    /// The heading this paragraph sits under, if any.
    pub heading: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArticleText {
    pub title: String,
    pub paragraphs: Vec<Paragraph>,
}

pub fn extract(html: &str) -> ArticleText {
    let document = Html::parse_document(html);
    let title = page_title(&document);

    let root = CONTENT_ROOTS.iter().find_map(|css| {
        let selector = Selector::parse(css).expect("the content selectors are valid");
        document.select(&selector).next()
    });

    let mut walker = Walker::new();
    if let Some(root) = root {
        walker.walk(root);
    }
    walker.flush();

    let paragraphs = walker
        .paragraphs
        .into_iter()
        .filter(|p| p.text.split_whitespace().count() >= MIN_PARAGRAPH_WORDS)
        .flat_map(split_long)
        .collect();
    ArticleText { title, paragraphs }
}

fn page_title(document: &Html) -> String {
    for css in ["title", "h1"] {
        let selector = Selector::parse(css).expect("valid selector");
        if let Some(element) = document.select(&selector).next() {
            let text = collapse(&element.text().collect::<String>());
            if !text.is_empty() {
                return text;
            }
        }
    }
    String::new()
}

struct Walker {
    portal_links: Selector,
    paragraphs: Vec<Paragraph>,
    heading: Option<String>,
    current: String,
    /// Inside a heading: its text becomes the heading, not a paragraph.
    in_heading: bool,
}

impl Walker {
    fn new() -> Self {
        Self {
            portal_links: Selector::parse(PORTAL_LINKS).expect("the portal selector is valid"),
            paragraphs: Vec::new(),
            heading: None,
            current: String::new(),
            in_heading: false,
        }
    }
}

impl Walker {
    fn walk(&mut self, element: ElementRef<'_>) {
        for child in element.children() {
            match child.value() {
                Node::Text(text) => {
                    if self.in_heading {
                        self.heading.get_or_insert_with(String::new).push_str(text);
                    } else {
                        self.current.push_str(text);
                    }
                }
                Node::Element(el) => {
                    let Some(child_el) = ElementRef::wrap(child) else {
                        continue;
                    };
                    let tag = el.name();
                    if skipped(tag, el.attr("class"), el.attr("id")) {
                        continue;
                    }
                    if tag == "table" && child_el.select(&self.portal_links).next().is_some() {
                        continue;
                    }
                    if tag.len() == 2 && tag.starts_with('h') && tag.as_bytes()[1].is_ascii_digit()
                    {
                        self.flush();
                        self.heading = Some(String::new());
                        self.in_heading = true;
                        self.walk(child_el);
                        self.in_heading = false;
                        self.heading = self
                            .heading
                            .take()
                            .map(|h| collapse(&h))
                            .filter(|h| !h.is_empty());
                        continue;
                    }
                    let block = BLOCK_TAGS.contains(&tag);
                    if block {
                        self.flush();
                    } else if matches!(tag, "td" | "th") && !self.current.trim().is_empty() {
                        // Table cells on one row read as one line.
                        self.current.push_str(" | ");
                    }
                    self.walk(child_el);
                    if block {
                        self.flush();
                    }
                }
                _ => {}
            }
        }
    }

    fn flush(&mut self) {
        let text = collapse(&self.current);
        self.current.clear();
        let text = text
            .trim_matches(|c: char| c == '|' || c.is_whitespace())
            .to_owned();
        if !text.is_empty() {
            self.paragraphs.push(Paragraph {
                heading: self.heading.clone(),
                text,
            });
        }
    }
}

fn skipped(tag: &str, class: Option<&str>, id: Option<&str>) -> bool {
    if SKIPPED_TAGS.contains(&tag) {
        return true;
    }
    // Footnote markers like "[1]" would be confused with Ember's own citations.
    if tag == "sup" && class.is_some_and(|c| c.contains("reference")) {
        return true;
    }
    let marked = |value: Option<&str>| {
        value.is_some_and(|value| {
            value.split_whitespace().any(|word| {
                SKIPPED_MARKERS
                    .iter()
                    .any(|marker| word == *marker || word.starts_with(&format!("{marker}-")))
            })
        })
    };
    marked(class) || marked(id)
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Split an overlong paragraph at sentence ends into pieces that fit.
fn split_long(paragraph: Paragraph) -> Vec<Paragraph> {
    if paragraph.text.chars().count() <= MAX_PARAGRAPH_CHARS {
        return vec![paragraph];
    }
    let mut pieces = Vec::new();
    let mut piece = String::new();
    for sentence in sentences(&paragraph.text) {
        if !piece.is_empty()
            && piece.chars().count() + sentence.chars().count() > MAX_PARAGRAPH_CHARS
        {
            pieces.push(std::mem::take(&mut piece));
        }
        if !piece.is_empty() {
            piece.push(' ');
        }
        piece.push_str(sentence);
    }
    if !piece.is_empty() {
        pieces.push(piece);
    }
    pieces
        .into_iter()
        .map(|text| Paragraph {
            heading: paragraph.heading.clone(),
            text,
        })
        .collect()
}

/// Sentences of `text`: split after `.`, `!` or `?` followed by a space.
fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if matches!(b, b'.' | b'!' | b'?') && bytes.get(i + 1) == Some(&b' ') {
            out.push(text[start..=i].trim());
            start = i + 1;
        }
    }
    let rest = text[start..].trim();
    if !rest.is_empty() {
        out.push(rest);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIKIDIA_WATER: &str = include_str!("fixtures/vikidia_water.html");
    const VIKIDIA_STUB: &str = include_str!("fixtures/vikidia_article.html");
    const WIKIPEDIA_TS: &str = include_str!("fixtures/wikipedia_ts_mati.html");

    fn all_text(article: &ArticleText) -> String {
        article
            .paragraphs
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn reads_a_vikidia_article_without_its_banners_and_categories() {
        let article = extract(VIKIDIA_WATER);
        assert_eq!(article.title, "Water");
        assert!(
            article.paragraphs.len() > 20,
            "{}",
            article.paragraphs.len()
        );
        assert!(article.paragraphs[0]
            .text
            .starts_with("Water is the most abundant liquid element on the Earth's surface."));

        let text = all_text(&article);
        assert!(
            !text.contains("Photomontage"),
            "picture captions are left out"
        );
        assert!(
            !text.contains("All articles about science"),
            "portal banners are left out"
        );
        assert!(!text.contains("Category"), "category links are left out");
        // No tags. A bare "<" is fine: the article has "2H2O <==> H3O+ + OH-".
        let has_tag = text
            .match_indices('<')
            .any(|(i, _)| text[i + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/'));
        assert!(!has_tag, "no markup");
        assert!(
            text.contains("2H2O <==> H3O+"),
            "text with symbols is kept as written"
        );
    }

    #[test]
    fn paragraphs_remember_their_heading() {
        let article = extract(VIKIDIA_WATER);
        let with_heading = article
            .paragraphs
            .iter()
            .filter(|p| p.heading.is_some())
            .count();
        assert!(with_heading > 10, "{with_heading}");
        assert_eq!(
            article.paragraphs[0].heading, None,
            "the lead has no heading"
        );
        // Headings are not paragraphs themselves.
        let headings: Vec<_> = article
            .paragraphs
            .iter()
            .filter_map(|p| p.heading.clone())
            .collect();
        assert!(!article
            .paragraphs
            .iter()
            .any(|p| headings.contains(&p.text)));
    }

    #[test]
    fn reads_a_recent_wikipedia_article_without_references_or_footer() {
        let article = extract(WIKIPEDIA_TS);
        assert_eq!(article.title, "Mati");
        let text = all_text(&article);
        assert!(text.contains("H2O") || text.contains("H 2 O"), "{text}");
        assert!(!text.contains("[1]"), "footnote markers are left out");
        assert!(
            !text.to_lowercase().contains("kiwix"),
            "the ZIM footer is left out"
        );
    }

    #[test]
    fn a_portal_banner_marked_only_by_inline_styles_is_left_out() {
        let article = extract(include_str!("fixtures/vikidia_homeopathy.html"));
        let text = all_text(&article);
        assert!(!text.contains("All articles about"), "{text}");
        assert!(
            text.to_lowercase().contains("homeopathy"),
            "the article itself is kept: {text}"
        );
    }

    #[test]
    fn a_stub_still_yields_its_text() {
        let article = extract(VIKIDIA_STUB);
        assert_eq!(article.title, "Hydrology");
        assert!(!article.paragraphs.is_empty());
        assert!(all_text(&article).to_lowercase().contains("water"));
    }

    #[test]
    fn scripts_navigation_and_short_crumbs_are_dropped() {
        let html = r#"<html><head><title>T</title><script>var x = "secret";</script></head>
            <body><nav>Home | Back | Next item here</nav>
            <main><p>Rivers carry water from the hills down to the sea.</p>
            <p>Edit</p><div class="navbox">Lots of links to other places entirely</div>
            <footer>Copyright someone somewhere always</footer></main></body></html>"#;
        let article = extract(html);
        let texts: Vec<_> = article.paragraphs.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(
            texts,
            ["Rivers carry water from the hills down to the sea."]
        );
    }

    #[test]
    fn table_rows_read_as_one_line() {
        let html = "<main><table><tr><th>Boiling point</th><td>100 degrees Celsius at sea level</td></tr></table></main>";
        let article = extract(html);
        assert_eq!(
            article.paragraphs[0].text,
            "Boiling point | 100 degrees Celsius at sea level"
        );
    }

    #[test]
    fn inline_markup_does_not_break_words_or_paragraphs() {
        let html = "<main><p>Water is <b>H<sub>2</sub>O</b>, a <a href='x'>compound</a> of two elements.</p></main>";
        assert_eq!(
            extract(html).paragraphs[0].text,
            "Water is H2O, a compound of two elements."
        );
    }

    #[test]
    fn long_paragraphs_are_split_at_sentence_ends() {
        let sentence = "This sentence about rivers is here to make the paragraph long enough. ";
        let html = format!("<main><h2>Rivers</h2><p>{}</p></main>", sentence.repeat(25));
        let article = extract(&html);
        assert!(article.paragraphs.len() > 1);
        for p in &article.paragraphs {
            assert!(
                p.text.chars().count() <= MAX_PARAGRAPH_CHARS,
                "{}",
                p.text.len()
            );
            assert!(
                p.text.ends_with('.'),
                "split at a sentence end: {:?}",
                &p.text[p.text.len() - 10..]
            );
            assert_eq!(p.heading.as_deref(), Some("Rivers"));
        }
    }

    #[test]
    fn a_page_with_no_body_text_has_no_paragraphs() {
        assert!(
            extract("<html><head><title>Empty</title></head><body></body></html>")
                .paragraphs
                .is_empty()
        );
        assert!(extract("").paragraphs.is_empty());
    }
}
