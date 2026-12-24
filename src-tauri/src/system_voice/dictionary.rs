use std::collections::HashSet;

use super::types::ReplacementRule;

pub const MAX_STT_PROMPT_CHARS: usize = 800;

pub fn normalize_terms(terms: &[String]) -> Vec<String> {
  let mut seen = HashSet::new();
  let mut out = Vec::new();
  for raw in terms {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
      continue;
    }
    let key = trimmed.to_lowercase();
    if seen.insert(key) {
      out.push(trimmed.to_owned());
    }
  }
  out
}

pub fn build_stt_prompt(terms: &[String]) -> Option<String> {
  let normalized = normalize_terms(terms);
  if normalized.is_empty() {
    return None;
  }
  let mut out = String::new();
  let mut used_chars = 0usize;
  for term in normalized {
    let term_chars = term.chars().count();
    if used_chars == 0 {
      if term_chars > MAX_STT_PROMPT_CHARS {
        out.extend(term.chars().take(MAX_STT_PROMPT_CHARS));
        break;
      }
      out.push_str(&term);
      used_chars = term_chars;
    } else if used_chars + 2 + term_chars <= MAX_STT_PROMPT_CHARS {
      out.push_str(", ");
      out.push_str(&term);
      used_chars += 2 + term_chars;
    } else {
      break;
    }
  }
  (!out.is_empty()).then_some(out)
}

pub fn build_llm_glossary(terms: &[String]) -> Option<String> {
  let prompt = build_stt_prompt(terms)?;
  Some(format!(
    "Preserve exact spelling for these custom terms and names when relevant: {prompt}."
  ))
}

pub fn apply_replacements(text: &str, rules: &[ReplacementRule]) -> String {
  rules.iter().fold(text.to_owned(), |acc, rule| {
    let from = rule.from.trim();
    if from.is_empty() {
      acc
    } else {
      replace_whole_phrase_ci(&acc, from, &rule.to)
    }
  })
}

fn replace_whole_phrase_ci(text: &str, from: &str, to: &str) -> String {
  let orig: Vec<char> = text.chars().collect();
  let folded: Vec<char> = orig.iter().map(|c| fold_char(*c)).collect();
  let needle_orig: Vec<char> = from.chars().collect();
  let needle: Vec<char> = needle_orig.iter().map(|c| fold_char(*c)).collect();
  let m = needle.len();
  if m == 0 || m > orig.len() {
    return text.to_owned();
  }
  let check_left = needle_orig[0].is_alphanumeric();
  let check_right = needle_orig[m - 1].is_alphanumeric();
  let mut out = String::with_capacity(text.len());
  let mut i = 0;
  while i < orig.len() {
    let is_match = i + m <= orig.len()
      && (!check_left || i == 0 || !orig[i - 1].is_alphanumeric())
      && (!check_right || i + m == orig.len() || !orig[i + m].is_alphanumeric())
      && folded[i..i + m] == needle[..];
    if is_match {
      out.push_str(to);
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

  fn rule(from: &str, to: &str) -> ReplacementRule {
    ReplacementRule { from: from.to_owned(), to: to.to_owned() }
  }

  #[test]
  fn normalize_terms_trims_drops_empty_and_deduplicates_case_insensitively() {
    let terms = vec![
      "  TMGR ".into(),
      "".into(),
      "   ".into(),
      "tmgr".into(),
      "Hetzner".into(),
      "HETZNER".into(),
      "Infisical".into(),
      "Манул".into(),
      "манул".into(),
    ];
    assert_eq!(normalize_terms(&terms), vec!["TMGR", "Hetzner", "Infisical", "Манул"]);
  }

  #[test]
  fn build_stt_prompt_returns_none_when_empty_and_caps_length() {
    assert_eq!(build_stt_prompt(&[]), None);
    assert_eq!(build_stt_prompt(&["   ".into()]), None);
    let prompt = build_stt_prompt(&["TMGR".into(), "Hetzner".into(), "R2DBC".into()]);
    assert_eq!(prompt.as_deref(), Some("TMGR, Hetzner, R2DBC"));

    let many: Vec<String> = (0..100).map(|i| format!("CustomTermNumber{i:03}")).collect();
    let capped = build_stt_prompt(&many).unwrap();
    assert!(capped.chars().count() <= MAX_STT_PROMPT_CHARS);
    assert!(!capped.ends_with(", "));
  }

  #[test]
  fn build_llm_glossary_formats_custom_terms() {
    assert_eq!(build_llm_glossary(&[]), None);
    let glossary = build_llm_glossary(&["Semgrep".into(), "Infisical".into()]).unwrap();
    assert!(glossary.contains("Semgrep, Infisical"));
  }

  #[test]
  fn apply_replacements_matches_whole_words_and_unicode_boundaries() {
    let rules = vec![
      rule("манул", "Manul"),
      rule("тире", "—"),
      rule("тмгр", "TMGR"),
    ];
    assert_eq!(
      apply_replacements("Привет, Манул! Манулы любят ТМГР тире всегда.", &rules),
      "Привет, Manul! Манулы любят TMGR — всегда."
    );
    assert_eq!(
      apply_replacements("(манул) «МАнул» манулов", &rules),
      "(Manul) «Manul» манулов"
    );
  }

  #[test]
  fn apply_replacements_handles_phrases_empty_rules_and_order() {
    let rules = vec![
      rule("", "ignored"),
      rule("   ", "ignored"),
      rule("доброе утро", "GM"),
      rule("GM", "Good morning"),
    ];
    assert_eq!(
      apply_replacements("Доброе утро, команда!", &rules),
      "Good morning, команда!"
    );
  }
}
