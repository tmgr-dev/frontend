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

pub fn detect_mode(bundle_id: &str, app_name: &str) -> WritingMode {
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
  auto_enabled: bool,
  overrides: &[AppModeOverride],
) -> WritingMode {
  if !auto_enabled {
    return WritingMode::Default;
  }
  let bid = bundle_id.trim().to_lowercase();
  let name = app_name.trim().to_lowercase();
  for ov in overrides {
    let target = ov.app.trim().to_lowercase();
    if target.is_empty() {
      continue;
    }
    if (!bid.is_empty() && bid == target) || (!name.is_empty() && name == target) {
      return ov.mode;
    }
  }
  detect_mode(bundle_id, app_name)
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

pub fn build_postprocess_system_prompt(mode: WritingMode, terms: &[String]) -> String {
  let mut parts = vec![
    "You clean up voice dictation transcripts.".to_owned(),
    mode_instruction(mode).to_owned(),
  ];
  if let Some(glossary) = build_llm_glossary(terms) {
    parts.push(glossary);
  }
  parts.push(
    "Keep the original language. Return ONLY the cleaned text with no quotes, labels, or explanations.".to_owned(),
  );
  parts.join("\n")
}

pub fn build_rewrite_system_prompt(mode: WritingMode, terms: &[String]) -> String {
  let mut parts = vec![
    "You edit or rewrite the user's selected text according to their spoken instruction.".to_owned(),
    mode_instruction(mode).to_owned(),
  ];
  if let Some(glossary) = build_llm_glossary(terms) {
    parts.push(glossary);
  }
  parts.push(
    "Apply the instruction to the selected text and return ONLY the resulting replacement text with no quotes, labels, or commentary.".to_owned(),
  );
  parts.join("\n")
}

pub fn build_rewrite_user_prompt(selected_text: &str, instruction: &str) -> String {
  format!("<selected_text>\n{selected_text}\n</selected_text>\n<instruction>\n{instruction}\n</instruction>")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn detects_chat_code_formal_and_unknown_by_bundle_id() {
    assert_eq!(detect_mode("ru.keepcoder.Telegram", ""), WritingMode::Chat);
    assert_eq!(detect_mode("com.tinyspeck.slackmacgap", ""), WritingMode::Chat);
    assert_eq!(detect_mode("com.hnc.Discord", ""), WritingMode::Chat);
    assert_eq!(detect_mode("com.todesktop.230313mzl4w4u92", ""), WritingMode::Code);
    assert_eq!(detect_mode("com.microsoft.VSCode", ""), WritingMode::Code);
    assert_eq!(detect_mode("com.mitchellh.ghostty", ""), WritingMode::Code);
    assert_eq!(detect_mode("com.jetbrains.intellij", ""), WritingMode::Code);
    assert_eq!(detect_mode("com.apple.mail", ""), WritingMode::Formal);
    assert_eq!(detect_mode("notion.id", ""), WritingMode::Formal);
    assert_eq!(detect_mode("com.linear", ""), WritingMode::Formal);
    assert_eq!(detect_mode("com.example.UnknownApp", ""), WritingMode::Default);
  }

  #[test]
  fn falls_back_to_app_name_when_bundle_id_unknown() {
    assert_eq!(detect_mode("", "Telegram"), WritingMode::Chat);
    assert_eq!(detect_mode("com.unknown", "Cursor"), WritingMode::Code);
    assert_eq!(detect_mode("", "Mail"), WritingMode::Formal);
    assert_eq!(detect_mode("", "Почта"), WritingMode::Formal);
    assert_eq!(detect_mode("", "Random App"), WritingMode::Default);
  }

  #[test]
  fn resolve_mode_respects_auto_flag_and_user_overrides() {
    let overrides = vec![
      AppModeOverride { app: "ru.keepcoder.Telegram".into(), mode: WritingMode::Formal },
      AppModeOverride { app: "Safari".into(), mode: WritingMode::Chat },
    ];
    assert_eq!(
      resolve_mode("ru.keepcoder.Telegram", "Telegram", true, &overrides),
      WritingMode::Formal
    );
    assert_eq!(
      resolve_mode("com.apple.Safari", "Safari", true, &overrides),
      WritingMode::Chat
    );
    assert_eq!(
      resolve_mode("ru.keepcoder.Telegram", "Telegram", false, &overrides),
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
}
