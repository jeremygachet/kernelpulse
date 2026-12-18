//! Reads the sheet written by the model (see [`crate::prompt`]): its summary, which the interface
//! puts forward, and the questions it suggests.
//!
//! The answer is untrusted text. What comes out of here is shown or copied into the question
//! field, never executed: a suggestion is kept only when it is a short, one-line question.

use kernelpulse_core::lang::Lang;
use kernelpulse_core::text::is_hidden;

use crate::prompt::{SheetTitles, sheet_titles};

/// Most suggested questions kept.
pub const MAX_SUGGESTIONS: usize = 3;
/// Longest suggested question, in characters.
pub const MAX_SUGGESTION_CHARS: usize = 120;

/// The first answer of the model, split for display.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sheet {
    /// Content of the summary section, without its heading.
    pub brief: Option<String>,
    /// Everything else, as written.
    pub body: String,
    /// Plain-text questions of the last section (removed from `body` when there are some).
    pub suggestions: Vec<String>,
}

enum Section {
    Body,
    Brief,
    More,
}

impl Sheet {
    /// Splits `text`. The titles are recognized in every language: the interface may have
    /// changed language since the question was sent.
    pub fn parse(text: &str) -> Self {
        let mut section = Section::Body;
        let mut in_code = false;
        let (mut brief, mut body, mut more) = (Vec::new(), Vec::new(), Vec::new());
        for line in text.lines() {
            if line.trim_start().starts_with("```") {
                in_code = !in_code;
            } else if !in_code && let Some(title) = heading(line) {
                section = if is_title(&title, |t| t.brief) {
                    Section::Brief
                } else if is_title(&title, |t| t.more) {
                    Section::More
                } else {
                    Section::Body
                };
                match section {
                    Section::Brief => continue,
                    Section::More => {
                        more.push(line);
                        continue;
                    }
                    Section::Body => {}
                }
            }
            match section {
                Section::Body => body.push(line),
                Section::Brief => brief.push(line),
                Section::More => more.push(line),
            }
        }
        let suggestions: Vec<String> = more
            .iter()
            .skip(1)
            .filter_map(|line| suggestion(line))
            .take(MAX_SUGGESTIONS)
            .collect();
        if suggestions.is_empty() {
            body.append(&mut more);
        }
        let brief = brief.join("\n").trim().to_string();
        Self {
            brief: (!brief.is_empty()).then_some(brief),
            body: body.join("\n").trim().to_string(),
            suggestions,
        }
    }
}

/// Text of a heading line: `## Title`, or a line entirely in bold.
fn heading(line: &str) -> Option<String> {
    let line = line.trim();
    let text = match line.strip_prefix('#') {
        Some(rest) => rest.trim_start_matches('#').strip_prefix(' ')?,
        None => line.strip_prefix("**")?.strip_suffix("**")?,
    };
    Some(text.replace("**", "").replace('\u{2019}', "'"))
}

fn is_title(text: &str, pick: fn(&SheetTitles) -> &'static str) -> bool {
    let text = text.trim().trim_end_matches(':').trim_end().to_lowercase();
    [Lang::En, Lang::Fr]
        .into_iter()
        .any(|lang| pick(sheet_titles(lang)).to_lowercase() == text)
}

/// The question of a list line, without its Markdown, or `None` when it is not a short question.
fn suggestion(line: &str) -> Option<String> {
    let line = line.trim_start_matches(|c: char| {
        c.is_whitespace() || c.is_ascii_digit() || matches!(c, '-' | '*' | '.' | ')')
    });
    let plain: String = line
        .chars()
        .filter(|c| !matches!(c, '*' | '`'))
        .map(|c| if is_hidden(c) { ' ' } else { c })
        .collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    (plain.ends_with('?') && plain.chars().count() <= MAX_SUGGESTION_CHARS).then_some(plain)
}
