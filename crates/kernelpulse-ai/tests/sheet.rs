//! Reading the sheet the model writes: the summary put forward, the suggested questions.

use kernelpulse_ai::sheet::{MAX_SUGGESTION_CHARS, Sheet};

const FRENCH: &str = "\
## En bref
Un navigateur web. Comportement normal.

## Ce que c'est
Firefox, par Mozilla.

## Que faire
```powershell
# En bref
Get-Process firefox
```

## Pour aller plus loin
- **Pourquoi autant de m\u{e9}moire ?**
* `Puis-je le fermer ?`
3. Comment l'emp\u{ea}cher de d\u{e9}marrer ?
- Une quatri\u{e8}me question ?
";

#[test]
fn the_summary_the_body_and_the_questions_are_separated() {
    let s = Sheet::parse(FRENCH);
    assert_eq!(
        s.brief.as_deref(),
        Some("Un navigateur web. Comportement normal.")
    );
    assert!(s.body.starts_with("## Ce que c'est"), "{}", s.body);
    // A heading inside a code block is code.
    assert!(
        s.body.contains("# En bref\nGet-Process firefox"),
        "{}",
        s.body
    );
    // Only the questions kept as suggestions leave the body.
    assert!(
        s.body
            .ends_with("## Pour aller plus loin\n- Une quatri\u{e8}me question ?"),
        "{}",
        s.body
    );
    assert_eq!(
        s.suggestions,
        [
            "Pourquoi autant de m\u{e9}moire ?",
            "Puis-je le fermer ?",
            "Comment l'emp\u{ea}cher de d\u{e9}marrer ?"
        ]
    );
}

#[test]
fn headings_are_recognized_in_every_language_and_form() {
    for (brief, more) in [
        ("## In short", "## Going further"),
        ("# **IN SHORT**", "### Going further:"),
        ("**En bref**", "**Pour aller plus loin**"),
    ] {
        let s = Sheet::parse(&format!("{brief}\nA tool.\n{more}\n- Why?"));
        assert_eq!(s.brief.as_deref(), Some("A tool."), "{brief}");
        assert_eq!(s.suggestions, ["Why?"], "{more}");
    }
}

/// What the model or the provider wrote after the questions must still be read.
#[test]
fn only_the_suggestions_leave_the_last_section() {
    let long = format!("- {}?", "a".repeat(MAX_SUGGESTION_CHARS));
    let s = Sheet::parse(&format!(
        "## What it is\nA tool.\n## Going further\n- Why?\n{long}\n\n```\nis it code?\n```\n\n*The answer was cut.*"
    ));
    assert_eq!(s.suggestions, ["Why?"]);
    assert_eq!(
        s.body,
        format!(
            "## What it is\nA tool.\n## Going further\n{long}\n\n```\nis it code?\n```\n\n*The answer was cut.*"
        )
    );
    // A section holding nothing else goes with its title.
    let s = Sheet::parse("A tool.\n## Going further\n\n- Why?\n- How?\n");
    assert_eq!((s.body.as_str(), s.suggestions.len()), ("A tool.", 2));
}

#[test]
fn a_free_answer_stays_whole() {
    let text = "Looks like a browser.\n\n- one\n- two?";
    let s = Sheet::parse(text);
    assert_eq!(s.brief, None);
    assert_eq!(s.body, text);
    assert!(s.suggestions.is_empty());
}

/// Suggestions come from the model: plain, short questions, or nothing.
#[test]
fn suggestions_are_short_plain_questions() {
    let long = format!("{}?", "a".repeat(MAX_SUGGESTION_CHARS));
    let s = Sheet::parse(&format!(
        "## Going further\n- {long}\n- Terminate the process\n- Is\u{202e} it safe?\n-\n"
    ));
    assert_eq!(s.suggestions, ["Is it safe?"]);
    for q in &s.suggestions {
        assert!(q.chars().count() <= MAX_SUGGESTION_CHARS);
    }
    // Without a usable question, the section stays readable where the model wrote it.
    let s = Sheet::parse("## Going further\nAsk about the logs.");
    assert!(s.suggestions.is_empty());
    assert!(s.body.contains("Ask about the logs."));
}
