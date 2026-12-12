//! Helpers for text that comes from the computer (process names, paths) and is shown or sent
//! somewhere that must not interpret it.

/// Control characters, line and paragraph separators, and invisible formatting characters
/// (zero-width, bidirectional controls, Unicode tag characters that spell ASCII invisibly,
/// variation selectors, fillers) that must not survive in a field.
pub fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{2028}'..='\u{2029}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E007F}'
                | '\u{E0100}'..='\u{E01EF}'
        )
}

/// Makes a name coming from the computer safe to show in a surface that may render markup
/// (desktop notifications: freedesktop daemons interpret `<b>` and `<a href>`, Windows toasts
/// are XML). Hidden characters become spaces, then `& < > " '` become entities. The result is
/// at most `max_chars` characters long, counted after escaping, and never ends inside an
/// entity.
pub fn plain_text_name(value: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    for c in value.chars() {
        let mut buf = [0u8; 4];
        let piece: &str = match c {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' => "&quot;",
            '\'' => "&#39;",
            c if is_hidden(c) => " ",
            c => &*c.encode_utf8(&mut buf),
        };
        let len = piece.chars().count();
        if count + len > max_chars {
            break;
        }
        out.push_str(piece);
        count += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_escaped_and_hidden_characters_flattened() {
        assert_eq!(
            plain_text_name(r#"<a href="x">&'"#, 100),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;"
        );
        assert_eq!(plain_text_name("a\u{202e}b\nc", 100), "a b c");
        // Non-ASCII letters are kept (escaped here: the sources hold no French text).
        let accented = "caf\u{e9} \u{65e5}\u{672c}";
        assert_eq!(plain_text_name(accented, 100), accented);
    }

    #[test]
    fn limit_counts_escaped_characters_and_never_cuts_an_entity() {
        assert_eq!(plain_text_name("abcdef", 3), "abc");
        assert_eq!(plain_text_name("<<", 7), "&lt;");
        assert_eq!(plain_text_name("<<", 8), "&lt;&lt;");
        assert_eq!(plain_text_name("a<", 4), "a");
    }
}
