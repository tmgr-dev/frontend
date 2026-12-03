use super::types::DictEntry;

#[derive(Clone, Debug, PartialEq)]
pub struct RouteOptions {
  pub switch_enabled: bool,
  pub send_enabled: bool,
  pub custom_send_phrases: Vec<String>,
  pub speech_ms: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RejectReason {
  Empty,
  Hallucination,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Routed {
  Switch { app: String },
  Send,
  Dictate(String),
  Reject(RejectReason),
}

pub const MAX_DICTATION_CHARS: usize = 8_000;

const SEND_WORDS: [&str; 6] = ["send", "enter", "отправь", "отправить", "энтер", "ввод"];

const SWITCH_VERBS: [&str; 10] = [
  "switch to",
  "go to",
  "open",
  "focus",
  "переключись на",
  "переключись в",
  "перейди в",
  "открой",
  "запусти",
  "включи",
];

const HALLUCINATION_PHRASES: [&str; 13] = [
  "thank you",
  "thanks for watching",
  "subtitles by",
  "продолжение следует",
  "субтитры сделал dimatorzok",
  "субтитры создавал dimatorzok",
  "редактор субтитров",
  "спасибо за просмотр",
  "подписывайтесь на канал",
  "you",
  "bye",
  "угу",
  "аминь",
];

const MIN_SPEECH_MS: u32 = 250;
const MIN_SEND_SPEECH_MS: u32 = 400;
const MAX_SWITCH_APP_WORDS: usize = 4;
const REPEAT_HALLUCINATION_COUNT: usize = 4;

pub fn route(utterance: &str, opts: &RouteOptions) -> Routed {
  let normalized = normalize(utterance);
  if normalized.is_empty() {
    return Routed::Reject(RejectReason::Empty);
  }
  if is_hallucination(utterance, opts.speech_ms) {
    return Routed::Reject(RejectReason::Hallucination);
  }
  if opts.switch_enabled {
    if let Some(app) = switch_target(&normalized) {
      return Routed::Switch { app };
    }
  }
  if opts.send_enabled
    && opts.speech_ms >= MIN_SEND_SPEECH_MS
    && (SEND_WORDS.contains(&normalized.as_str()) || opts.custom_send_phrases.iter().any(|phrase| normalize(phrase) == normalized))
  {
    return Routed::Send;
  }
  let dictation = sanitize_dictation(utterance);
  if dictation.is_empty() {
    Routed::Reject(RejectReason::Empty)
  } else {
    Routed::Dictate(dictation)
  }
}

pub fn is_hallucination(text: &str, speech_ms: u32) -> bool {
  if speech_ms < MIN_SPEECH_MS {
    return true;
  }
  let normalized = normalize(text);
  if HALLUCINATION_PHRASES.iter().any(|phrase| {
    if phrase.contains(' ') {
      normalized == *phrase
        || normalized
          .strip_prefix(phrase)
          .is_some_and(|rest| rest.starts_with(' ') && normalized.split_whitespace().count() <= phrase.split_whitespace().count() + 2)
    } else {
      normalized == *phrase
    }
  }) {
    return true;
  }
  let words: Vec<&str> = normalized.split_whitespace().collect();
  words.len() >= REPEAT_HALLUCINATION_COUNT && words.iter().all(|word| *word == words[0])
}

pub fn apply_dictionary(text: &str, entries: &[DictEntry]) -> String {
  entries.iter().fold(text.to_owned(), |acc, entry| {
    replace_whole_word_ci(&acc, &entry.said, &entry.insert)
  })
}

pub fn sanitize_dictation(text: &str) -> String {
  let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
  joined.chars().take(MAX_DICTATION_CHARS).collect::<String>().trim_end().to_owned()
}

fn normalize(text: &str) -> String {
  let mapped: String = text
    .to_lowercase()
    .chars()
    .map(|c| match c {
      'ё' => 'е',
      c if c.is_alphanumeric() || c.is_whitespace() => c,
      _ => ' ',
    })
    .collect();
  mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn switch_target(normalized: &str) -> Option<String> {
  SWITCH_VERBS.iter().find_map(|verb| {
    let rest = normalized.strip_prefix(verb)?.strip_prefix(' ')?;
    let words = rest.split_whitespace().count();
    (1..=MAX_SWITCH_APP_WORDS).contains(&words).then(|| rest.to_owned())
  })
}

fn replace_whole_word_ci(text: &str, said: &str, insert: &str) -> String {
  if said.is_empty() {
    return text.to_owned();
  }
  let orig: Vec<char> = text.chars().collect();
  let folded: Vec<char> = orig.iter().map(|c| fold_char(*c)).collect();
  let needle: Vec<char> = said.chars().map(fold_char).collect();
  let m = needle.len();
  let mut out = String::with_capacity(text.len());
  let mut i = 0;
  while i < orig.len() {
    let is_match = i + m <= orig.len()
      && folded[i..i + m] == needle[..]
      && (i == 0 || !orig[i - 1].is_alphanumeric())
      && (i + m == orig.len() || !orig[i + m].is_alphanumeric());
    if is_match {
      out.push_str(insert);
      i += m;
    } else {
      out.push(orig[i]);
      i += 1;
    }
  }
  out
}

fn fold_char(c: char) -> char {
  let mut lower = c.to_lowercase();
  match (lower.next(), lower.next()) {
    (Some(l), None) => l,
    _ => c,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn opts() -> RouteOptions {
    RouteOptions {
      switch_enabled: true,
      send_enabled: false,
      custom_send_phrases: Vec::new(),
      speech_ms: 900,
    }
  }

  fn switch(app: &str) -> Routed {
    Routed::Switch { app: app.to_owned() }
  }

  fn dictate(text: &str) -> Routed {
    Routed::Dictate(text.to_owned())
  }

  #[test]
  fn switch_grammar_table() {
    let cases = [
      ("Switch to Telegram.", switch("telegram")),
      ("switch to   Visual Studio Code", switch("visual studio code")),
      ("go to slack", switch("slack")),
      ("open Chrome", switch("chrome")),
      ("focus Terminal!", switch("terminal")),
      ("переключись на телеграм", switch("телеграм")),
      ("Переключись в Почту.", switch("почту")),
      ("перейди в Заметки", switch("заметки")),
      ("открой хром", switch("хром")),
      ("Запусти терминал", switch("терминал")),
      ("включи слак", switch("слак")),
      (
        "open the file in the editor now please",
        dictate("open the file in the editor now please"),
      ),
      (
        "открой файл в редакторе прямо сейчас пожалуйста",
        dictate("открой файл в редакторе прямо сейчас пожалуйста"),
      ),
      ("switch to", dictate("switch to")),
      ("send me the file", dictate("send me the file")),
      ("hello switch to telegram", dictate("hello switch to telegram")),
    ];
    for (input, expected) in cases {
      assert_eq!(route(input, &opts()), expected, "{input}");
    }
  }

  #[test]
  fn switch_disabled_is_dictation() {
    let o = RouteOptions {
      switch_enabled: false,
      ..opts()
    };
    assert_eq!(route("open chrome", &o), dictate("open chrome"));
  }

  #[test]
  fn send_is_exact_match_only() {
    let o = RouteOptions {
      send_enabled: true,
      ..opts()
    };
    assert_eq!(route("send me the file", &o), dictate("send me the file"));
    assert_eq!(route("Отправить.", &o), Routed::Send);
    assert_eq!(
      route(
        "Send.",
        &RouteOptions {
          speech_ms: 399,
          ..o.clone()
        }
      ),
      dictate("Send.")
    );
    assert_eq!(
      route(
        "Отправить.",
        &RouteOptions {
          speech_ms: 400,
          ..o.clone()
        }
      ),
      Routed::Send
    );
    assert_eq!(
      route(
        "Отправить.",
        &RouteOptions {
          speech_ms: 200,
          ..o.clone()
        }
      ),
      Routed::Reject(RejectReason::Hallucination)
    );
  }

  #[test]
  fn send_disabled_is_dictation() {
    assert_eq!(route("Отправить.", &opts()), dictate("Отправить."));
    assert_eq!(route("enter", &opts()), dictate("enter"));
  }

  #[test]
  fn custom_send_phrases_are_normalized() {
    let o = RouteOptions {
      send_enabled: true,
      custom_send_phrases: vec!["Ок, Отправляй".to_owned()],
      ..opts()
    };
    assert_eq!(route("ок отправляй.", &o), Routed::Send);
    assert_eq!(route("Ок, Отправляй!", &o), Routed::Send);
    assert_eq!(route("ок отправляй сейчас", &o), dictate("ок отправляй сейчас"));
  }

  #[test]
  fn hallucination_table() {
    let cases = [
      ("Thank you.", 900, true),
      ("thanks for watching!", 900, true),
      ("Субтитры сделал DimaTorzok", 900, true),
      ("Продолжение следует...", 900, true),
      ("Редактор субтитров А.Синецкая", 900, true),
      ("спасибо за просмотр", 900, true),
      ("Подписывайтесь на канал", 900, true),
      ("You", 900, true),
      ("Bye.", 900, true),
      ("Угу", 900, true),
      ("Аминь", 900, true),
      ("you know what I mean", 900, false),
      ("Отправить.", 900, false),
      ("ok", 900, false),
      ("ok ok ok", 900, false),
      ("ok ok ok ok", 900, true),
      ("hello", 200, true),
      ("hello there", 249, true),
      ("hello there", 250, false),
    ];
    for (text, speech_ms, expected) in cases {
      assert_eq!(is_hallucination(text, speech_ms), expected, "{text} {speech_ms}");
    }
  }

  #[test]
  fn sanitize_flattens_and_trims() {
    assert_eq!(sanitize_dictation("привет\nмир\r\nкак дела\n"), "привет мир как дела");
    assert_eq!(sanitize_dictation("a \t b\n\n\nc"), "a b c");
    assert_eq!(sanitize_dictation("  \n "), "");
  }

  #[test]
  fn sanitize_caps_length_without_trailing_space() {
    let long = "a ".repeat(MAX_DICTATION_CHARS);
    let out = sanitize_dictation(&long);
    assert!(out.chars().count() <= MAX_DICTATION_CHARS);
    assert!(!out.ends_with(char::is_whitespace));
    let cyrillic = "я".repeat(MAX_DICTATION_CHARS + 10);
    assert_eq!(sanitize_dictation(&cyrillic).chars().count(), MAX_DICTATION_CHARS);
  }

  fn entry(said: &str, insert: &str) -> DictEntry {
    DictEntry {
      said: said.to_owned(),
      insert: insert.to_owned(),
    }
  }

  #[test]
  fn dictionary_whole_word_case_insensitive() {
    let entries = [entry("tg", "Telegram")];
    assert_eq!(apply_dictionary("TG and tgx and (tg)", &entries), "Telegram and tgx and (Telegram)");
    let cat = [entry("cat", "dog")];
    assert_eq!(apply_dictionary("cat catalog concatenate cat", &cat), "dog catalog concatenate dog");
    let cyr = [entry("телеграм", "Telegram")];
    assert_eq!(apply_dictionary("Открой ТЕЛЕГРАМ", &cyr), "Открой Telegram");
  }

  #[test]
  fn dictionary_applies_in_order_and_keeps_newlines() {
    let chained = [entry("a", "b"), entry("b", "c")];
    assert_eq!(apply_dictionary("a", &chained), "c");
    let newline = [entry("new line", "\n")];
    assert_eq!(apply_dictionary("hello new line world", &newline), "hello \n world");
  }

  #[test]
  fn random_utterances_never_route_to_send() {
    const WORDS: &[&str] = &[
      "hello",
      "world",
      "file",
      "me",
      "please",
      "switch",
      "open",
      "to",
      "telegram",
      "chrome",
      "the",
      "report",
      "привет",
      "мир",
      "файл",
      "сейчас",
      "ёж",
    ];
    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = move || {
      state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
      state >> 33
    };
    for _ in 0..500 {
      let count = (next() % 6 + 1) as usize;
      let utterance = (0..count)
        .map(|_| WORDS[next() as usize % WORDS.len()])
        .collect::<Vec<_>>()
        .join(" ");
      let o = RouteOptions {
        switch_enabled: next() % 2 == 0,
        send_enabled: true,
        custom_send_phrases: vec!["ping".to_owned()],
        speech_ms: (next() % 2_000) as u32,
      };
      assert_ne!(route(&utterance, &o), Routed::Send, "{utterance}");
    }
  }
}
