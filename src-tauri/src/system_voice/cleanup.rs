fn is_punctuation(c: char) -> bool {
  !c.is_alphanumeric() && c != '-' && c != '\'' && c != '’'
}

fn split_token(token: &str) -> (&str, &str, &str) {
  let lead_end = token
    .char_indices()
    .find(|(_, c)| !is_punctuation(*c))
    .map(|(idx, _)| idx)
    .unwrap_or(token.len());
  let rest = &token[lead_end..];
  let trail_start = rest
    .char_indices()
    .rev()
    .find(|(_, c)| !is_punctuation(*c))
    .map(|(idx, c)| idx + c.len_utf8())
    .unwrap_or(0);
  (&token[..lead_end], &rest[..trail_start], &rest[trail_start..])
}

pub fn is_filler_word(word: &str) -> bool {
  if word.is_empty() || !word.chars().all(char::is_alphabetic) {
    return false;
  }
  let lower = word.to_lowercase();
  let mut chars = lower.chars();
  let Some(first) = chars.next() else {
    return false;
  };
  let rest: String = chars.collect();

  match first {
    'u' => {
      (rest.starts_with('h') && rest.chars().all(|c| c == 'h'))
        || (rest.starts_with('m') && rest.chars().all(|c| c == 'm'))
    }
    'e' => {
      rest.starts_with("rm") && rest[2..].chars().all(|c| c == 'm')
    }
    'э' => {
      (!rest.is_empty() && rest.chars().all(|c| c == 'э'))
        || (!rest.is_empty() && rest.chars().all(|c| c == 'м'))
    }
    'а' => !rest.is_empty() && rest.chars().all(|c| c == 'а'),
    'м' => !rest.is_empty() && rest.chars().all(|c| c == 'м'),
    'н' => rest.starts_with("уу") && rest.chars().all(|c| c == 'у'),
    _ => false,
  }
}

fn starts_uppercase(s: &str) -> bool {
  s.chars().next().is_some_and(char::is_uppercase)
}

fn capitalize_first(s: &str) -> String {
  let mut chars = s.chars();
  let Some(first) = chars.next() else {
    return String::new();
  };
  let mut out = String::with_capacity(s.len());
  for c in first.to_uppercase() {
    out.push(c);
  }
  out.push_str(chars.as_str());
  out
}

fn strip_fillers_line(line: &str) -> String {
  let mut kept: Vec<String> = Vec::new();
  let mut promote_cap = false;

  for token in line.split_whitespace() {
    let (lead, core, trail) = split_token(token);
    if is_filler_word(core) {
      if kept.is_empty() && starts_uppercase(core) {
        promote_cap = true;
      }
      let sentence_punct: String = trail
        .chars()
        .filter(|c| matches!(c, '.' | '!' | '?' | ';' | ':' | '…'))
        .collect();
      if !sentence_punct.is_empty() {
        if let Some(prev) = kept.last_mut() {
          while prev.ends_with(',') {
            prev.pop();
          }
          prev.push_str(&sentence_punct);
        }
      }
      continue;
    }

    if promote_cap && !core.is_empty() {
      let mut rebuilt = String::with_capacity(token.len());
      rebuilt.push_str(lead);
      rebuilt.push_str(&capitalize_first(core));
      rebuilt.push_str(trail);
      kept.push(rebuilt);
      promote_cap = false;
    } else {
      kept.push(token.to_owned());
    }
  }

  kept.join(" ")
}

pub fn strip_fillers(text: &str) -> String {
  if text.is_empty() {
    return String::new();
  }
  text
    .split('\n')
    .map(strip_fillers_line)
    .collect::<Vec<_>>()
    .join("\n")
    .trim()
    .to_owned()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn strips_russian_and_english_standalone_hesitations() {
    assert_eq!(strip_fillers("Um, let's meet at 3pm."), "Let's meet at 3pm.");
    assert_eq!(strip_fillers("I think, uh, we should erm ship it."), "I think, we should ship it.");
    assert_eq!(strip_fillers("Привет, эээ, как дела?"), "Привет, как дела?");
    assert_eq!(strip_fillers("Нуу, давай завтра ммм созвонимся."), "Давай завтра созвонимся.");
    assert_eq!(strip_fillers("Ааа, эм, всё готово!"), "Всё готово!");
    assert_eq!(strip_fillers("We should ship it, uh."), "We should ship it.");
  }

  #[test]
  fn preserves_meaningful_words_and_hyphenated_expressions() {
    let ru = "Ну да, а почему нет? Ум, эхо, мама и эмоция.";
    assert_eq!(strip_fillers(ru), ru);

    let en = "Uh-huh, the umbrella term is human.";
    assert_eq!(strip_fillers(en), en);
  }

  #[test]
  fn handles_only_fillers_and_multiline_text() {
    assert_eq!(strip_fillers("эээ ааа ммм"), "");
    assert_eq!(strip_fillers("Uh, um."), "");
    assert_eq!(
      strip_fillers("First line uh here\nUm, second line"),
      "First line here\nSecond line"
    );
  }
}
