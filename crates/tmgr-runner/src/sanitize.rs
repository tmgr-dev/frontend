use std::borrow::Cow;

use unicode_width::UnicodeWidthChar;

pub(crate) fn is_unsafe(c: char) -> bool {
    matches!(c,
        '\u{0}'..='\u{1f}'
        | '\u{7f}'
        | '\u{80}'..='\u{9f}'
        | '\u{61c}'
        | '\u{200e}' | '\u{200f}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2066}'..='\u{2069}'
        | '\u{feff}')
}

pub(crate) fn is_hidden(c: char) -> bool {
    matches!(c,
        '\u{0}'..='\u{1f}'
        | '\u{7f}'..='\u{9f}'
        | '\u{ad}'
        | '\u{34f}'
        | '\u{61c}'
        | '\u{115f}'..='\u{11ff}'
        | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{2800}'
        | '\u{3164}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}'
        | '\u{ffa0}'
        | '\u{fff9}'..='\u{fffb}'
        | '\u{e0000}'..='\u{e007f}'
        | '\u{e0100}'..='\u{e01ef}')
}

pub fn clean_line(raw: &str, max: usize) -> String {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    for n in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']' | 'P' | 'X' | '^' | '_') => {
                    while let Some(n) = chars.next() {
                        if n == '\u{7}' {
                            break;
                        }
                        if n == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\n' | '\r' | '\t' => out.push(' '),
            c if is_hidden(c) => {}
            c => out.push(c),
        }
        if out.len() > max.saturating_mul(8) {
            break;
        }
    }
    let joined = out.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(max).collect()
}

pub fn session_name(raw: &str, max: usize) -> Option<String> {
    let clean = clean_line(raw, max);
    clean
        .chars()
        .any(|c| c.width().unwrap_or(0) > 0)
        .then_some(clean)
}

pub fn name_key(raw: &str) -> String {
    session_name(raw, 64).unwrap_or_else(|| raw.to_string())
}

pub fn sanitize_text(s: &str) -> Cow<'_, str> {
    if !s.chars().any(is_unsafe) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(
        s.chars()
            .map(|c| if is_unsafe(c) { '?' } else { c })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_text_is_borrowed() {
        assert!(matches!(sanitize_text("héllo 世界"), Cow::Borrowed(_)));
    }

    #[test]
    fn replaces_controls_c1_bidi_bom() {
        let input = "a\u{1b}b\u{7f}c\u{9b}d\u{202e}e\u{2066}f\u{feff}g\u{200f}h\0";
        assert_eq!(sanitize_text(input), "a?b?c?d?e?f?g?h?");
    }

    #[test]
    fn replaces_the_arabic_letter_mark() {
        assert_eq!(sanitize_text("a\u{61c}b"), "a?b");
    }

    #[test]
    fn keeps_combining_marks() {
        assert_eq!(sanitize_text("e\u{301}\u{1}"), "e\u{301}?");
    }

    #[test]
    fn session_names_drop_invisible_characters() {
        assert_eq!(
            session_name("Manager\u{e0041}", 64).as_deref(),
            Some("Manager")
        );
        assert_eq!(
            session_name("Manager\u{200b}", 64).as_deref(),
            Some("Manager")
        );
        assert_eq!(
            session_name("Man\u{2060}ager", 64).as_deref(),
            Some("Manager")
        );
        assert_eq!(
            session_name("Man\u{180e}\u{fff9}ager", 64).as_deref(),
            Some("Manager")
        );
        assert_eq!(
            session_name("Ma\u{202e}n\u{2066}a\u{e0041}g\u{206a}er", 64).as_deref(),
            Some("Manager")
        );
        assert_eq!(
            session_name("  two \n lines ", 64).as_deref(),
            Some("two lines")
        );
    }

    #[test]
    fn blank_and_variation_characters_are_dropped() {
        for hidden in [
            "\u{fe0f}",
            "\u{34f}",
            "\u{ad}",
            "\u{e0100}",
            "\u{17b4}",
            "\u{1160}",
            "\u{3164}",
            "\u{ffa0}",
            "\u{2800}",
            "\u{115f}",
        ] {
            assert_eq!(
                session_name(&format!("Manager{hidden}"), 64).as_deref(),
                Some("Manager"),
                "{hidden:?}"
            );
        }
        assert_eq!(name_key("Manager\u{fe0f}"), "Manager");
        assert_eq!(name_key("\u{3164}"), "\u{3164}");
    }

    #[test]
    fn session_names_without_visible_width_are_rejected() {
        for raw in [
            "",
            "   ",
            "\u{301}\u{301}",
            "\u{200d}",
            "\u{e0041}\u{202e}",
            "\u{301}\u{200b}",
        ] {
            assert_eq!(session_name(raw, 64), None, "{raw:?}");
        }
        assert_eq!(session_name("e\u{301}", 64).as_deref(), Some("e\u{301}"));
    }
}
