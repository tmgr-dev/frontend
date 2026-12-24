use super::types::VoiceSnippet;

fn is_trailing_ignorable(c: char) -> bool {
  c.is_whitespace() || matches!(c, '.' | '!' | '?' | ',' | ';' | ':' | '…' | '"' | '\'' | '»' | '”' | '’')
}

pub fn normalize_trigger(input: &str) -> String {
  let trimmed = input
    .trim()
    .trim_end_matches(is_trailing_ignorable)
    .trim();
  let mut out = String::with_capacity(trimmed.len());
  let mut prev_space = false;
  for c in trimmed.chars() {
    if c.is_whitespace() {
      if !prev_space {
        out.push(' ');
        prev_space = true;
      }
    } else {
      prev_space = false;
      for lc in c.to_lowercase() {
        out.push(if lc == 'ё' { 'е' } else { lc });
      }
    }
  }
  out
}

pub fn match_snippet<'a>(utterance: &str, snippets: &'a [VoiceSnippet]) -> Option<&'a str> {
  let needle = normalize_trigger(utterance);
  if needle.is_empty() {
    return None;
  }
  for snippet in snippets {
    let trigger = normalize_trigger(&snippet.trigger);
    if !trigger.is_empty() && trigger == needle {
      return Some(snippet.content.as_str());
    }
  }
  None
}

#[cfg(test)]
mod tests {
  use super::*;

  fn snippet(trigger: &str, content: &str) -> VoiceSnippet {
    VoiceSnippet {
      trigger: trigger.to_owned(),
      content: content.to_owned(),
    }
  }

  #[test]
  fn matches_exact_case_insensitive_and_trailing_punctuation() {
    let list = vec![
      snippet("my calendar", "https://cal.example.com/team?tz=UTC"),
      snippet("мой календарь", "https://cal.example.com/ru"),
      snippet("моё расписание", "Пн-Пт 10:00–18:00"),
    ];

    assert_eq!(match_snippet("my calendar", &list), Some("https://cal.example.com/team?tz=UTC"));
    assert_eq!(match_snippet("  MY   CALENDAR! ", &list), Some("https://cal.example.com/team?tz=UTC"));
    assert_eq!(match_snippet("My Calendar.", &list), Some("https://cal.example.com/team?tz=UTC"));
    assert_eq!(match_snippet("Мой календарь?!", &list), Some("https://cal.example.com/ru"));
    assert_eq!(match_snippet("мое расписание.", &list), Some("Пн-Пт 10:00–18:00"));
    assert_eq!(match_snippet("my calendar link", &list), None);
    assert_eq!(match_snippet("   ", &list), None);
  }

  #[test]
  fn expands_multiline_urls_emails_and_addresses_verbatim() {
    let content = "Best regards,\nAlex\nmailto:alex+work@example.com\nhttps://tmgr.dev/docs?ref=42#top";
    let list = vec![
      snippet("", "ignored"),
      snippet("   ", "ignored"),
      snippet("my signature", content),
    ];

    assert_eq!(match_snippet("My signature...", &list), Some(content));
    assert_eq!(match_snippet("", &list), None);
  }
}
