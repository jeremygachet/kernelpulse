//! The simplified Markdown of the AI answers: blocks and styles, without an interface.

use kernelpulse::ui::widgets::{Block, inline_spans, markdown_blocks};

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
