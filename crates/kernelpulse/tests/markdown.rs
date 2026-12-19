//! The simplified Markdown of the AI answers: blocks and styles, without an interface.

use kernelpulse::ui::widgets::{Block, inline_spans, markdown_blocks};
use kernelpulse_ai::sheet::Sheet;

fn styles(line: &str) -> Vec<(&str, bool, bool)> {
    inline_spans(line)
        .into_iter()
        .map(|s| (s.text, s.bold, s.code))
        .collect()
}

fn item(depth: usize, marker: &str, text: &str) -> Block {
    Block::Item(depth, marker.into(), text.into())
}

#[test]
fn bold_adds_no_space_of_its_own() {
    assert_eq!(
        styles("**Disque** : 3 Mo"),
        [("Disque", true, false), (" : 3 Mo", false, false)]
    );
    assert_eq!(
        styles("a**b `c` d**e"),
        [
            ("a", false, false),
            ("b ", true, false),
            ("c", true, true),
            (" d", true, false),
            ("e", false, false)
        ]
    );
}

#[test]
fn unclosed_markers_stay_in_the_text() {
    assert_eq!(styles("2 ** 3"), [("2 ** 3", false, false)]);
    assert_eq!(styles("a ` b"), [("a ` b", false, false)]);
    // Stars inside code are code.
    assert_eq!(styles("`**/*.log`"), [("**/*.log", false, true)]);
    assert_eq!(
        styles("é **à**"),
        [("é ", false, false), ("à", true, false)]
    );
}

#[test]
fn nested_lists_follow_their_indentation() {
    let text = "- one\n    - two\n      continued\n    - three\n* four\n1. five\n   - six\n\nend";
    assert_eq!(
        markdown_blocks(text),
        [
            item(0, "•", "one"),
            item(1, "•", "two"),
            Block::Text(2, "continued".into()),
            item(1, "•", "three"),
            item(0, "•", "four"),
            item(0, "1.", "five"),
            item(1, "•", "six"),
            Block::Gap,
            Block::Text(0, "end".into()),
        ]
    );
}

#[test]
fn code_blocks_are_kept_as_written() {
    let text = "1. Run:\n   ```powershell\n   Get-Process |\n     Sort-Object **CPU**\n   ```\nthen\n```\nno end";
    assert_eq!(
        markdown_blocks(text),
        [
            item(0, "1.", "Run:"),
            Block::Code("Get-Process |\n  Sort-Object **CPU**".into()),
            Block::Text(0, "then".into()),
            Block::Code("no end".into()),
        ]
    );
}

#[test]
fn headings_lose_their_markers() {
    assert_eq!(
        markdown_blocks("## **Title**\n#hashtag\n### Sub"),
        [
            Block::Heading(2, "Title".into()),
            Block::Text(0, "#hashtag".into()),
            Block::Heading(3, "Sub".into()),
        ]
    );
}

/// A command must not read otherwise than it is copied.
#[test]
fn hidden_characters_are_removed() {
    assert_eq!(
        markdown_blocks("a\u{202e}b\r\n```\nx\u{200b}y\n```"),
        [Block::Text(0, "a b".into()), Block::Code("x y".into())]
    );
}

#[test]
fn links_and_images_stay_plain_text() {
    let text = "![img](https://y/z.png) [clic](https://x)";
    assert_eq!(markdown_blocks(text), [Block::Text(0, text.into())]);
    assert_eq!(styles(text), [(text, false, false)]);
}

/// `trim_start` also strips spaces of several bytes: cutting the indentation by bytes panicked.
#[test]
fn an_indented_code_block_may_start_with_wide_spaces() {
    for (text, code) in [
        (
            "1. Run:\n   ```\n\u{a0}\u{a0}Get-Process\n   ```",
            "\u{a0}\u{a0}Get-Process",
        ),
        ("  ```\n\u{3000}x\n  ```", "\u{3000}x"),
        (" ```\n\u{a0}x\n ```", "\u{a0}x"),
        // Only the indentation of the fence goes.
        ("  ```\n    x\n y\n  ```", "  x\ny"),
    ] {
        assert_eq!(
            markdown_blocks(text).last(),
            Some(&Block::Code(code.into())),
            "{text:?}"
        );
    }
}

/// A code block keeps its tabs (a Makefile needs them); elsewhere a tab is a space.
#[test]
fn tabs_are_kept_in_code_blocks_only() {
    assert_eq!(
        markdown_blocks("a\tb\n```\nall:\n\tmake\n```"),
        [
            Block::Text(0, "a b".into()),
            Block::Code("all:\n\tmake".into())
        ]
    );
}

/// An answer is untrusted: whatever it holds, drawing it must not panic.
#[test]
fn odd_answers_never_panic() {
    let indents = [
        "",
        " ",
        "  ",
        "\t",
        "\u{a0}",
        " \u{3000}",
        "\u{2003}  ",
        "\u{202e}",
    ];
    let bodies = [
        "",
        "```",
        "```sh",
        "```a```",
        "- x",
        "1. é",
        "# t",
        "**",
        "`",
        "**\u{a0}`é",
        "\u{1f600}",
    ];
    let mut lines = Vec::new();
    for indent in indents {
        for body in bodies {
            lines.push(format!("{indent}{body}"));
        }
    }
    for a in &lines {
        for b in &lines {
            for text in [format!("{a}\n{b}"), format!("{a}\n{b}\r\n{a}\n\n{b}")] {
                for block in markdown_blocks(&text) {
                    if let Block::Text(_, line) | Block::Item(_, _, line) = &block {
                        inline_spans(line);
                    }
                }
                Sheet::parse(&text);
            }
        }
    }
}

/// The sheet and the display read the same fences: a command written on one line opens nothing.
#[test]
fn a_fence_on_one_line_opens_no_block() {
    let text = "## What it is\n```Get-Process```\n## In short\nA tool.";
    assert!(
        !markdown_blocks(text)
            .iter()
            .any(|b| matches!(b, Block::Code(_)))
    );
    assert_eq!(Sheet::parse(text).brief.as_deref(), Some("A tool."));
    // A hidden character does not keep a block open for one and closed for the other.
    let text = "```\nx\n```\u{200b}\n## In short\nA tool.";
    assert!(markdown_blocks(text).contains(&Block::Code("x".into())));
    assert_eq!(Sheet::parse(text).brief.as_deref(), Some("A tool."));
}
