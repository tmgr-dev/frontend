use unicode_width::UnicodeWidthChar;

pub fn unsafe_char(c: char) -> bool {
  c.is_control()
    || matches!(
      c,
      '\u{00AD}'
        | '\u{034F}'
        | '\u{061C}'
        | '\u{115F}'..='\u{11FF}'
        | '\u{17B4}' | '\u{17B5}'
        | '\u{180B}'..='\u{180F}'
        | '\u{200B}'..='\u{200F}'
        | '\u{2028}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}'
        | '\u{2800}'
        | '\u{3164}'
        | '\u{FE00}'..='\u{FE0F}'
        | '\u{FEFF}'
        | '\u{FFA0}'
        | '\u{FFF9}'..='\u{FFFB}'
        | '\u{E0000}'..='\u{E007F}'
        | '\u{E0100}'..='\u{E01EF}'
    )
}

pub fn text(s: &str, max: usize) -> String {
  let out = s.chars().filter(|c| !unsafe_char(*c)).take(max).collect::<String>().trim().to_owned();
  if out.chars().any(|c| c.width().unwrap_or(0) > 0) {
    out
  } else {
    String::new()
  }
}

pub fn multiline(s: &str, max_bytes: usize) -> String {
  let mut out = String::with_capacity(s.len().min(max_bytes));
  for c in s.chars() {
    if c != '\n' && c != '\t' && unsafe_char(c) {
      continue;
    }
    if out.len() + c.len_utf8() > max_bytes {
      break;
    }
    out.push(c);
  }
  out
}

#[cfg(test)]
mod tests {
  use super::{text, unsafe_char};

  #[test]
  fn strips_controls_and_caps_length() {
    assert_eq!(text("a\x1b]52;c;x\x07b\u{9b}31m\n\tc", 100), "a]52;c;xb31mc");
    assert_eq!(text(&"x".repeat(300), 120).chars().count(), 120);
    assert_eq!(text("  hi \u{202E}there ", 50), "hi there");
    assert_eq!(text("a\u{061C}b", 50), "ab");
  }

  #[test]
  fn strips_invisible_format_and_tag_characters() {
    assert_eq!(text("Manager\u{E0041}", 50), "Manager");
    assert_eq!(text("Manager\u{200B}", 50), "Manager");
    assert_eq!(text("Man\u{2060}ager", 50), "Manager");
    assert_eq!(text("Man\u{180E}\u{FFF9}ager\u{206A}", 50), "Manager");
    assert!(unsafe_char('\u{E007F}') && unsafe_char('\u{2065}'));
    for hidden in ["\u{FE0F}", "\u{34F}", "\u{AD}", "\u{E0100}", "\u{17B4}", "\u{1160}", "\u{3164}", "\u{FFA0}", "\u{2800}", "\u{115F}"] {
      assert_eq!(text(&format!("Manager{hidden}"), 50), "Manager", "{hidden:?}");
    }
  }

  #[test]
  fn names_without_visible_width_become_empty() {
    for raw in ["\u{301}\u{301}", "\u{200D}", "\u{E0041}\u{202E}", "  ", "\u{301}\u{200B}", "\u{3164}", "\u{2800}", "\u{FFA0}"] {
      assert_eq!(text(raw, 50), "", "{raw:?}");
    }
    assert_eq!(text("e\u{301}", 50), "e\u{301}");
  }
}
