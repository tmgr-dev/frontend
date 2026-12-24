use std::collections::HashMap;

use super::dictionary::build_llm_glossary;
use super::types::{AppModeOverride, WritingMode};

const CHAT_BUNDLE_IDS: &[&str] = &[
  "ru.keepcoder.telegram",
  "org.telegram.desktop",
  "com.tinyspeck.slackmacgap",
  "com.hnc.discord",
  "net.whatsapp.whatsapp",
  "desktop.whatsapp",
  "com.apple.mobilesms",
  "org.whispersystems.signal-desktop",
  "im.riot.app",
  "com.viber.osx",
  "com.facebook.archon",
];

const CODE_BUNDLE_IDS: &[&str] = &[
  "com.todesktop.230313mzl4w4u92",
  "com.microsoft.vscode",
  "com.microsoft.vscodeinsiders",
  "com.exafunction.windsurf",
  "dev.zed.zed",
  "com.apple.dt.xcode",
  "com.apple.terminal",
  "com.googlecode.iterm2",
  "com.mitchellh.ghostty",
  "dev.warp.warp-stable",
  "org.alacritty",
  "net.kovidgoyal.kitty",
  "com.github.wez.wezterm",
  "com.sublimetext.4",
  "com.sublimetext.3",
];

const FORMAL_BUNDLE_IDS: &[&str] = &[
  "com.apple.mail",
  "com.readdle.smartemail-mac",
  "com.readdle.sparkdesktop",
  "com.microsoft.outlook",
  "org.mozilla.thunderbird",
  "notion.id",
  "com.linear",
  "com.atlassian.jira",
  "com.apple.notes",
  "com.apple.iwork.pages",
  "com.microsoft.word",
  "com.superhuman.electron",
  "com.mimestream.mimestream",
];

const CHAT_APP_NAMES: &[&str] = &[
  "telegram",
  "slack",
  "discord",
  "whatsapp",
  "messages",
  "сообщения",
  "signal",
  "element",
];

const CODE_APP_NAMES: &[&str] = &[
  "cursor",
  "visual studio code",
  "code",
  "zed",
  "xcode",
  "terminal",
  "терминал",
  "iterm2",
  "iterm",
  "ghostty",
  "warp",
  "windsurf",
  "alacritty",
  "kitty",
  "wezterm",
  "intellij idea",
  "webstorm",
  "pycharm",
  "goland",
  "rustrover",
  "clion",
];

const FORMAL_APP_NAMES: &[&str] = &[
  "mail",
  "почта",
  "spark",
  "spark desktop",
  "outlook",
  "microsoft outlook",
  "gmail",
  "notion",
  "linear",
  "jira",
  "notes",
  "заметки",
  "pages",
  "microsoft word",
  "superhuman",
  "mimestream",
];

const FORMAL_URL_DOMAINS: &[&str] = &[
  "mail.google.com",
  "outlook.live.com",
  "outlook.office.com",
  "atlassian.net",
  "jira.",
  "linear.app",
  "notion.so",
  "docs.google.com",
];

const CODE_URL_DOMAINS: &[&str] = &[
  "github.com",
  "gitlab.com",
  "bitbucket.org",
  "stackoverflow.com",
  "localhost",
  "127.0.0.1",
];

const CHAT_URL_DOMAINS: &[&str] = &[
  "web.telegram.org",
  "app.slack.com",
  "discord.com",
  "web.whatsapp.com",
  "messenger.com",
  "x.com",
  "twitter.com",
];

pub fn extract_url_host(raw: &str) -> Option<String> {
  let trimmed = raw.trim();
  let rest = trimmed
    .strip_prefix("https://")
    .or_else(|| trimmed.strip_prefix("http://"))?;
  let authority = rest.split(['/', '?', '#']).next()?;
  let host_port = authority.rsplit('@').next()?;
  let host = if host_port.starts_with('[') {
    host_port
      .strip_prefix('[')?
      .split(']')
      .next()?
  } else {
    host_port.split(':').next()?
  };
  let normalized = host.trim_end_matches('.').to_ascii_lowercase();
  if normalized.is_empty() || normalized.chars().any(char::is_whitespace) {
    return None;
  }
  Some(normalized)
}

fn host_matches_rule(host: &str, rule: &str) -> bool {
  if rule.ends_with('.') {
    host.starts_with(rule) || host.contains(&format!(".{rule}"))
  } else {
    host == rule || host.ends_with(&format!(".{rule}"))
  }
}

fn detect_url_mode(active_url: Option<&str>) -> Option<WritingMode> {
  let host = active_url.and_then(extract_url_host)?;
  if FORMAL_URL_DOMAINS.iter().any(|rule| host_matches_rule(&host, rule)) {
    return Some(WritingMode::Formal);
  }
  if CODE_URL_DOMAINS.iter().any(|rule| host_matches_rule(&host, rule)) {
    return Some(WritingMode::Code);
  }
  if CHAT_URL_DOMAINS.iter().any(|rule| host_matches_rule(&host, rule)) {
    return Some(WritingMode::Chat);
  }
  None
}

pub fn detect_mode(bundle_id: &str, app_name: &str, active_url: Option<&str>) -> WritingMode {
  if let Some(mode) = detect_url_mode(active_url) {
    return mode;
  }

  let bid = bundle_id.trim().to_lowercase();
  if !bid.is_empty() {
    if CHAT_BUNDLE_IDS.contains(&bid.as_str()) {
      return WritingMode::Chat;
    }
    if CODE_BUNDLE_IDS.contains(&bid.as_str()) || bid.starts_with("com.jetbrains.") {
      return WritingMode::Code;
    }
    if FORMAL_BUNDLE_IDS.contains(&bid.as_str()) {
      return WritingMode::Formal;
    }
  }

  let name = app_name.trim().to_lowercase();
  if !name.is_empty() {
    if CHAT_APP_NAMES.contains(&name.as_str()) {
      return WritingMode::Chat;
    }
    if CODE_APP_NAMES.contains(&name.as_str()) {
      return WritingMode::Code;
    }
    if FORMAL_APP_NAMES.contains(&name.as_str()) {
      return WritingMode::Formal;
    }
  }

  WritingMode::Default
}

pub fn resolve_mode(
  bundle_id: &str,
  app_name: &str,
  active_url: Option<&str>,
  auto_enabled: bool,
  overrides: &[AppModeOverride],
) -> WritingMode {
  if !auto_enabled {
    return WritingMode::Default;
  }
  let bid = bundle_id.trim().to_lowercase();
  let name = app_name.trim().to_lowercase();
  let url_host = active_url.and_then(extract_url_host);
  let url_lower = active_url.map(|u| u.trim().to_ascii_lowercase());
  for ov in overrides {
    let target = ov.app.trim().to_lowercase();
    if target.is_empty() {
      continue;
    }
    let app_matched = (!bid.is_empty() && bid == target) || (!name.is_empty() && name == target);
    let url_matched = url_host
      .as_deref()
      .is_some_and(|h| host_matches_rule(h, &target))
      || url_lower
        .as_deref()
        .is_some_and(|u| !u.is_empty() && u.contains(&target));
    if app_matched || url_matched {
      return ov.mode;
    }
  }
  detect_mode(bundle_id, app_name, active_url)
}

pub fn mode_instruction(mode: WritingMode) -> &'static str {
  match mode {
    WritingMode::Chat => {
      "Mode: Chat. Keep the text concise, natural, and conversational. Remove filler words without making it stiff or overly formal."
    }
    WritingMode::Code => {
      "Mode: Code / Terminal. Preserve technical terms, identifiers, flags, commands, and file paths verbatim. Do not add a trailing period to short commands or single identifiers."
    }
    WritingMode::Formal => {
      "Mode: Formal. Produce clear, well-punctuated professional prose. Fix grammar and filler words while keeping the speaker's exact meaning."
    }
    WritingMode::Default => {
      "Mode: Default. Clean up punctuation, capitalization, and obvious speech recognition errors while preserving the speaker's tone and meaning."
    }
  }
}

pub fn mode_instruction_with_override(
  mode: WritingMode,
  custom_prompts: &HashMap<String, String>,
) -> &str {
  if let Some(custom) = custom_prompts.get(mode.as_key()).map(|s| s.trim()).filter(|s| !s.is_empty()) {
    return custom;
  }
  mode_instruction(mode)
}

pub fn language_display_name(code: &str) -> Option<&'static str> {
  match code.trim().to_lowercase().as_str() {
    "en" => Some("English"),
    "ru" => Some("Russian"),
    "pl" => Some("Polish"),
    "de" => Some("German"),
    "es" => Some("Spanish"),
    "fr" => Some("French"),
    "uk" => Some("Ukrainian"),
    "zh" => Some("Chinese"),
    "ja" => Some("Japanese"),
    _ => None,
  }
}

#[derive(Clone, Copy, Debug)]
pub struct PostprocessPromptOptions<'a> {
  pub filler_cleanup_enabled: bool,
  pub self_correction_enabled: bool,
  pub translate_target_lang: &'a str,
  pub custom_mode_prompts: &'a HashMap<String, String>,
}

pub fn build_postprocess_system_prompt_with_options(
  mode: WritingMode,
  terms: &[String],
  opts: &PostprocessPromptOptions<'_>,
) -> String {
  let mut parts = vec![
    "You clean up voice dictation transcripts.".to_owned(),
    mode_instruction_with_override(mode, opts.custom_mode_prompts).to_owned(),
  ];
  match (opts.filler_cleanup_enabled, opts.self_correction_enabled) {
    (true, true) => parts.push(
      "Remove filler words (uh, um, erm, эээ, ну, типа). If the speaker corrects themselves ('Tuesday, no wait, Wednesday' / 'во вторник, ой нет, в среду'), output ONLY the corrected version.".to_owned(),
    ),
    (true, false) => parts.push(
      "Remove filler words and hesitations (uh, um, erm, эээ, ну, типа).".to_owned(),
    ),
    (false, true) => parts.push(
      "If the speaker corrects themselves ('Tuesday, no wait, Wednesday' / 'во вторник, ой нет, в среду'), output ONLY the corrected version.".to_owned(),
    ),
    (false, false) => {}
  }
  if let Some(glossary) = build_llm_glossary(terms) {
    parts.push(glossary);
  }
  let target_lang = opts.translate_target_lang.trim();
  if !target_lang.is_empty() {
    let lang_name = language_display_name(target_lang).unwrap_or(target_lang);
    parts.push(format!(
      "Translate the dictated text naturally into {lang_name}. Return ONLY the translated text with no quotes, labels, or explanations."
    ));
  } else {
    parts.push(
      "Keep the original language. Return ONLY the cleaned text with no quotes, labels, or explanations.".to_owned(),
    );
  }
  parts.join("\n")
}

#[allow(dead_code)]
pub fn build_postprocess_system_prompt(mode: WritingMode, terms: &[String]) -> String {
  let empty = HashMap::new();
  build_postprocess_system_prompt_with_options(
    mode,
    terms,
    &PostprocessPromptOptions {
      filler_cleanup_enabled: true,
      self_correction_enabled: true,
      translate_target_lang: "",
      custom_mode_prompts: &empty,
    },
  )
}

pub fn build_rewrite_system_prompt_with_overrides(
  mode: WritingMode,
  terms: &[String],
  custom_mode_prompts: &HashMap<String, String>,
) -> String {
  let mut parts = vec![
    "You edit or rewrite the user's selected text according to their spoken instruction.".to_owned(),
    mode_instruction_with_override(mode, custom_mode_prompts).to_owned(),
  ];
  if let Some(glossary) = build_llm_glossary(terms) {
    parts.push(glossary);
  }
  parts.push(
    "Apply the instruction to the selected text and return ONLY the resulting replacement text with no quotes, labels, or commentary.".to_owned(),
  );
  parts.join("\n")
}

#[allow(dead_code)]
pub fn build_rewrite_system_prompt(mode: WritingMode, terms: &[String]) -> String {
  build_rewrite_system_prompt_with_overrides(mode, terms, &HashMap::new())
}

pub fn build_rewrite_user_prompt(selected_text: &str, instruction: &str) -> String {
  format!("<selected_text>\n{selected_text}\n</selected_text>\n<instruction>\n{instruction}\n</instruction>")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn detects_chat_code_formal_and_unknown_by_bundle_id() {
    assert_eq!(detect_mode("ru.keepcoder.Telegram", "", None), WritingMode::Chat);
    assert_eq!(detect_mode("com.tinyspeck.slackmacgap", "", None), WritingMode::Chat);
    assert_eq!(detect_mode("com.hnc.Discord", "", None), WritingMode::Chat);
    assert_eq!(detect_mode("com.todesktop.230313mzl4w4u92", "", None), WritingMode::Code);
    assert_eq!(detect_mode("com.microsoft.VSCode", "", None), WritingMode::Code);
    assert_eq!(detect_mode("com.mitchellh.ghostty", "", None), WritingMode::Code);
    assert_eq!(detect_mode("com.jetbrains.intellij", "", None), WritingMode::Code);
    assert_eq!(detect_mode("com.apple.mail", "", None), WritingMode::Formal);
    assert_eq!(detect_mode("notion.id", "", None), WritingMode::Formal);
    assert_eq!(detect_mode("com.linear", "", None), WritingMode::Formal);
    assert_eq!(detect_mode("com.example.UnknownApp", "", None), WritingMode::Default);
  }

  #[test]
  fn falls_back_to_app_name_when_bundle_id_unknown() {
    assert_eq!(detect_mode("", "Telegram", None), WritingMode::Chat);
    assert_eq!(detect_mode("com.unknown", "Cursor", None), WritingMode::Code);
    assert_eq!(detect_mode("", "Mail", None), WritingMode::Formal);
    assert_eq!(detect_mode("", "Почта", None), WritingMode::Formal);
    assert_eq!(detect_mode("", "Random App", None), WritingMode::Default);
  }

  #[test]
  fn detects_browser_url_domains_for_formal_code_and_chat() {
    assert_eq!(
      detect_mode("com.google.Chrome", "Google Chrome", Some("https://mail.google.com/mail/u/0/#inbox")),
      WritingMode::Formal
    );
    assert_eq!(
      detect_mode("com.apple.Safari", "Safari", Some("https://acme.atlassian.net/browse/TMGR-42")),
      WritingMode::Formal
    );
    assert_eq!(
      detect_mode("company.thebrowser.Browser", "Arc", Some("https://jira.internal.corp/issues")),
      WritingMode::Formal
    );
    assert_eq!(
      detect_mode("com.google.Chrome", "Google Chrome", Some("https://docs.google.com/document/d/1")),
      WritingMode::Formal
    );
    assert_eq!(
      detect_mode("com.google.Chrome", "Google Chrome", Some("https://github.com/tmgr-dev/frontend/pulls")),
      WritingMode::Code
    );
    assert_eq!(
      detect_mode("com.google.Chrome", "Google Chrome", Some("http://localhost:5173/settings")),
      WritingMode::Code
    );
    assert_eq!(
      detect_mode("com.google.Chrome", "Google Chrome", Some("http://127.0.0.1:8080/api")),
      WritingMode::Code
    );
    assert_eq!(
      detect_mode("com.google.Chrome", "Google Chrome", Some("https://web.telegram.org/k/")),
      WritingMode::Chat
    );
    assert_eq!(
      detect_mode("com.google.Chrome", "Google Chrome", Some("https://app.slack.com/client/T1/C1")),
      WritingMode::Chat
    );
    assert_eq!(
      detect_mode("com.google.Chrome", "Google Chrome", Some("https://x.com/home")),
      WritingMode::Chat
    );
  }

  #[test]
  fn malformed_or_empty_urls_fall_back_to_app_or_default() {
    for bad in ["", "   ", "not a url", "about:blank", "chrome://settings", "file:///tmp/a.txt"] {
      assert_eq!(detect_mode("com.google.Chrome", "Google Chrome", Some(bad)), WritingMode::Default);
      assert_eq!(detect_mode("ru.keepcoder.Telegram", "Telegram", Some(bad)), WritingMode::Chat);
    }
  }

  #[test]
  fn resolve_mode_respects_auto_flag_and_user_overrides_including_domains() {
    let overrides = vec![
      AppModeOverride { app: "ru.keepcoder.Telegram".into(), mode: WritingMode::Formal },
      AppModeOverride { app: "jira.example.com".into(), mode: WritingMode::Chat },
      AppModeOverride { app: "Safari".into(), mode: WritingMode::Chat },
    ];
    assert_eq!(
      resolve_mode("ru.keepcoder.Telegram", "Telegram", None, true, &overrides),
      WritingMode::Formal
    );
    assert_eq!(
      resolve_mode("com.apple.Safari", "Safari", None, true, &overrides),
      WritingMode::Chat
    );
    assert_eq!(
      resolve_mode(
        "com.google.Chrome",
        "Google Chrome",
        Some("https://jira.example.com/browse/OPS-1"),
        true,
        &overrides,
      ),
      WritingMode::Chat
    );
    assert_eq!(
      resolve_mode(
        "com.google.Chrome",
        "Google Chrome",
        Some("https://github.com/tmgr-dev/frontend"),
        false,
        &overrides,
      ),
      WritingMode::Default
    );
  }

  #[test]
  fn prompt_builders_include_mode_and_glossary() {
    let post = build_postprocess_system_prompt(WritingMode::Code, &["TMGR".into(), "R2DBC".into()]);
    assert!(post.contains("Mode: Code / Terminal"));
    assert!(post.contains("TMGR, R2DBC"));

    let rewrite_sys = build_rewrite_system_prompt(WritingMode::Formal, &["Hetzner".into()]);
    assert!(rewrite_sys.contains("Mode: Formal"));
    assert!(rewrite_sys.contains("Hetzner"));

    let rewrite_usr = build_rewrite_user_prompt("hello world", "переведи на русский");
    assert!(rewrite_usr.contains("<selected_text>\nhello world\n</selected_text>"));
    assert!(rewrite_usr.contains("<instruction>\nпереведи на русский\n</instruction>"));
  }

  #[test]
  fn prompt_builder_supports_translation_custom_prompts_and_cleanup_flags() {
    let custom = HashMap::from([("chat".into(), "Reply in ultra-short bullet style.".into())]);
    let prompt = build_postprocess_system_prompt_with_options(
      WritingMode::Chat,
      &["TMGR".into()],
      &PostprocessPromptOptions {
        filler_cleanup_enabled: true,
        self_correction_enabled: true,
        translate_target_lang: "en",
        custom_mode_prompts: &custom,
      },
    );
    assert!(prompt.contains("Reply in ultra-short bullet style."));
    assert!(!prompt.contains("Mode: Chat."));
    assert!(prompt.contains("Remove filler words"));
    assert!(prompt.contains("corrects themselves"));
    assert!(prompt.contains("Translate the dictated text naturally into English."));
    assert!(!prompt.contains("Keep the original language."));

    let no_cleanup = build_postprocess_system_prompt_with_options(
      WritingMode::Formal,
      &[],
      &PostprocessPromptOptions {
        filler_cleanup_enabled: false,
        self_correction_enabled: false,
        translate_target_lang: "pl",
        custom_mode_prompts: &custom,
      },
    );
    assert!(no_cleanup.contains("Mode: Formal."));
    assert!(!no_cleanup.contains("Remove filler words"));
    assert!(!no_cleanup.contains("corrects themselves"));
    assert!(no_cleanup.contains("Translate the dictated text naturally into Polish."));
  }
}
