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
    /// Plain-text questions of the last section; these lines are not in `body`.
    pub suggestions: Vec<String>,
}

enum Section {
    Body,
    Brief,
    More,
}

impl Sheet {
    /// Splits `text`, cleaned by [`clean_answer`]. The titles are recognized in every language:
    /// the interface may have changed language since the question was sent.
    pub fn parse(text: &str) -> Self {
        let text = clean_answer(text);
        let mut section = Section::Body;
        let mut in_code = false;
        let (mut brief, mut body, mut more) = (Vec::new(), Vec::new(), Vec::new());
        let mut suggestions = Vec::new();
        // Whether the last section holds something else than its title and the suggestions.
        let mut more_is_read = false;
        for line in text.lines() {
            let fence = if in_code {
                closes_fence(line)
            } else {
                opens_fence(line)
            };
            let is_code = in_code || fence;
            in_code ^= fence;
            if !is_code && let Some(title) = heading(line) {
                if is_title(&title, |t| t.brief) {
                    section = Section::Brief;
                    continue;
                }
                if is_title(&title, |t| t.more) {
                    section = Section::More;
                    more.push(line);
                    continue;
                }
                section = Section::Body;
            }
            match section {
                Section::Body => body.push(line),
                Section::Brief => brief.push(line),
                Section::More => match suggestion(line) {
                    Some(question) if !is_code && suggestions.len() < MAX_SUGGESTIONS => {
                        suggestions.push(question);
                    }
                    _ => {
                        more_is_read |= !line.trim().is_empty();
                        more.push(line);
                    }
                },
            }
        }
        if more_is_read {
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

/// The text of an answer as it may be shown and copied: hidden characters (bidirectional controls
/// could show another command than the one copied) become spaces; only line breaks and tabs
/// (a Makefile, tab-separated text) stay.
pub fn clean_answer(text: &str) -> String {
    text.chars()
        .filter(|c| *c != '\r')
        .map(|c| {
            if !matches!(c, '\n' | '\t') && is_hidden(c) {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// Whether `line` starts a code block. A command between fences on one line does not.
pub fn opens_fence(line: &str) -> bool {
    line.trim()
        .strip_prefix("```")
        .is_some_and(|info| !info.contains('`'))
}

/// Whether `line` ends the code block it is in.
pub fn closes_fence(line: &str) -> bool {
    line.trim() == "```"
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
    let plain: String = line.chars().filter(|c| !matches!(c, '*' | '`')).collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    (plain.ends_with('?') && plain.chars().count() <= MAX_SUGGESTION_CHARS).then_some(plain)
}
