use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager, Runtime};

use super::types::{SystemVoiceSettings, DEFAULT_ACTION_PAGE};

const FILE_NAME: &str = "system-voice.json";
const MAX_ALIASES_CHARS: usize = 4_000;
const MAX_ENTRIES: usize = 500;
const MAX_FIELD_CHARS: usize = 200;
const MAX_PHRASES: usize = 50;
const MAX_PHRASE_CHARS: usize = 64;
const MAX_BLOCKED: usize = 200;
const MAX_TERMS: usize = 500;
const MAX_REPLACEMENTS: usize = 500;
const MAX_MODE_OVERRIDES: usize = 200;
const MAX_SNIPPETS: usize = 200;
const MAX_SNIPPET_CONTENT_CHARS: usize = 4_000;
const MAX_CUSTOM_MODE_PROMPTS: usize = 16;
const MAX_CUSTOM_PROMPT_CHARS: usize = 1_000;
const MAX_LANG_CODE_CHARS: usize = 16;

pub fn validate(input: SystemVoiceSettings) -> Result<SystemVoiceSettings, String> {
  let mut s = input;
  s.hotkey = s.hotkey.trim().to_owned();
  s.translate_target_lang = s.translate_target_lang.trim().to_owned();
  s.action_hotkey = s.action_hotkey.trim().to_owned();
  s.action_default_page = s.action_default_page.trim().to_owned();
  if s.action_default_page.is_empty() {
    s.action_default_page = DEFAULT_ACTION_PAGE.to_owned();
  }
  if s.action_hotkey.chars().count() > MAX_FIELD_CHARS {
    return Err("the action hotkey is too long".to_owned());
  }
  if s.action_default_page.chars().count() > MAX_FIELD_CHARS {
    return Err(format!("the default notes page is limited to {MAX_FIELD_CHARS} characters"));
  }
  if s.aliases.chars().count() > MAX_ALIASES_CHARS {
    return Err(format!("aliases are limited to {MAX_ALIASES_CHARS} characters"));
  }
  if s.dictionary.len() > MAX_ENTRIES {
    return Err(format!("the dictionary is limited to {MAX_ENTRIES} entries"));
  }
  if s.dictionary.iter().any(|e| e.said.chars().count() > MAX_FIELD_CHARS || e.insert.chars().count() > MAX_FIELD_CHARS) {
    return Err(format!("dictionary entries are limited to {MAX_FIELD_CHARS} characters"));
  }
  if s.send_phrases.len() > MAX_PHRASES || s.send_phrases.iter().any(|p| p.chars().count() > MAX_PHRASE_CHARS) {
    return Err("too many or too long send phrases".to_owned());
  }
  if s.blocked_apps.len() > MAX_BLOCKED || s.blocked_apps.iter().any(|b| b.chars().count() > MAX_FIELD_CHARS) {
    return Err("too many or too long blocked app ids".to_owned());
  }
  if s.input_device_name.chars().count() > MAX_FIELD_CHARS {
    return Err("the input device name is too long".to_owned());
  }
  if s.dictionary_terms.len() > MAX_TERMS || s.dictionary_terms.iter().any(|t| t.chars().count() > MAX_FIELD_CHARS) {
    return Err(format!("dictionary terms are limited to {MAX_TERMS} entries of {MAX_FIELD_CHARS} characters"));
  }
  if s.replacements.len() > MAX_REPLACEMENTS
    || s.replacements.iter().any(|r| r.from.chars().count() > MAX_FIELD_CHARS || r.to.chars().count() > MAX_FIELD_CHARS)
  {
    return Err(format!("replacements are limited to {MAX_REPLACEMENTS} entries of {MAX_FIELD_CHARS} characters"));
  }
  if s.app_mode_overrides.len() > MAX_MODE_OVERRIDES || s.app_mode_overrides.iter().any(|o| o.app.chars().count() > MAX_FIELD_CHARS) {
    return Err(format!("app mode overrides are limited to {MAX_MODE_OVERRIDES} entries of {MAX_FIELD_CHARS} characters"));
  }
  if s.snippets.len() > MAX_SNIPPETS
    || s.snippets.iter().any(|sn| {
      sn.trigger.chars().count() > MAX_FIELD_CHARS || sn.content.chars().count() > MAX_SNIPPET_CONTENT_CHARS
    })
  {
    return Err(format!(
      "snippets are limited to {MAX_SNIPPETS} entries (trigger {MAX_FIELD_CHARS}, content {MAX_SNIPPET_CONTENT_CHARS} characters)"
    ));
  }
  if s.translate_target_lang.chars().count() > MAX_LANG_CODE_CHARS {
    return Err(format!("translation language code is limited to {MAX_LANG_CODE_CHARS} characters"));
  }
  if s.custom_mode_prompts.len() > MAX_CUSTOM_MODE_PROMPTS
    || s.custom_mode_prompts.iter().any(|(k, v)| {
      k.chars().count() > MAX_FIELD_CHARS || v.chars().count() > MAX_CUSTOM_PROMPT_CHARS
    })
  {
    return Err(format!(
      "custom mode prompts are limited to {MAX_CUSTOM_MODE_PROMPTS} entries of {MAX_CUSTOM_PROMPT_CHARS} characters"
    ));
  }
  Ok(s)
}

fn path<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
  app.path().app_data_dir().map(|d| d.join(FILE_NAME)).map_err(|e| e.to_string())
}

pub fn load_from(path: &Path) -> SystemVoiceSettings {
  std::fs::read(path)
    .ok()
    .and_then(|bytes| serde_json::from_slice::<SystemVoiceSettings>(&bytes).ok())
    .and_then(|s| validate(s).ok())
    .unwrap_or_default()
}

pub fn save_to(path: &Path, settings: &SystemVoiceSettings) -> Result<(), String> {
  if let Some(parent) = path.parent() {
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
  }
  let bytes = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
  let tmp = path.with_extension("json.tmp");
  std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
  std::fs::rename(&tmp, path).map_err(|e| {
    let _ = std::fs::remove_file(&tmp);
    e.to_string()
  })
}

pub fn load<R: Runtime>(app: &AppHandle<R>) -> SystemVoiceSettings {
  path(app).map(|p| load_from(&p)).unwrap_or_default()
}

pub fn save<R: Runtime>(app: &AppHandle<R>, settings: &SystemVoiceSettings) -> Result<(), String> {
  save_to(&path(app)?, settings)
}

#[cfg(test)]
mod tests {
  use std::collections::HashMap;

  use super::*;
  use crate::system_voice::types::{AppModeOverride, DictEntry, ReplacementRule, TriggerMode, VoiceSnippet, WritingMode};

  #[test]
  fn the_full_snapshot_round_trips_through_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("nested").join(FILE_NAME);
    let settings = SystemVoiceSettings {
      enabled: true,
      hotkey: "Command+Shift+K".into(),
      trigger_mode: TriggerMode::Toggle,
      send_command_enabled: true,
      aliases: "telegram = телеграм".into(),
      blocked_apps: vec!["com.1password.1password".into()],
      input_device_name: "USB Mic".into(),
      dictionary: vec![DictEntry { said: "тмгр".into(), insert: "TMGR".into() }],
      send_phrases: vec!["поехали".into()],
      dictionary_terms: vec!["TMGR".into(), "Hetzner".into(), "Infisical".into()],
      replacements: vec![ReplacementRule { from: "манул".into(), to: "Manul".into() }],
      auto_modes_enabled: true,
      app_mode_overrides: vec![AppModeOverride { app: "ru.keepcoder.Telegram".into(), mode: WritingMode::Formal }],
      selected_text_rewrite_enabled: false,
      snippets: vec![VoiceSnippet {
        trigger: "my calendar".into(),
        content: "https://cal.example.com/me".into(),
      }],
      filler_cleanup_enabled: false,
      self_correction_enabled: false,
      translate_target_lang: "en".into(),
      custom_mode_prompts: HashMap::from([("chat".into(), "Keep it ultra brief.".into())]),
      ..SystemVoiceSettings::default()
    };
    save_to(&file, &settings).unwrap();
    assert_eq!(load_from(&file), settings);
  }

  #[test]
  fn a_missing_or_corrupt_file_gives_the_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(FILE_NAME);
    assert_eq!(load_from(&file), SystemVoiceSettings::default());
    std::fs::write(&file, b"{nope").unwrap();
    assert_eq!(load_from(&file), SystemVoiceSettings::default());
  }

  #[test]
  fn pause_media_defaults_to_true_for_legacy_files_and_persists_false() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(FILE_NAME);
    std::fs::write(&file, br#"{"enabled":true}"#).unwrap();
    let loaded = load_from(&file);
    assert!(loaded.enabled);
    assert!(loaded.pause_media_during_dictation);
    assert!(loaded.pin_target_window);
    assert!(!loaded.follow_keyboard_layout_lang);
    assert!(!loaded.live_streaming_preview);
    assert_eq!(loaded.trigger_mode, TriggerMode::Hold);

    let toggled = SystemVoiceSettings {
      pause_media_during_dictation: false,
      pin_target_window: false,
      follow_keyboard_layout_lang: true,
      live_streaming_preview: true,
      ..SystemVoiceSettings::default()
    };
    save_to(&file, &toggled).unwrap();
    let roundtrip = load_from(&file);
    assert!(!roundtrip.pause_media_during_dictation);
    assert!(!roundtrip.pin_target_window);
    assert!(roundtrip.follow_keyboard_layout_lang);
    assert!(roundtrip.live_streaming_preview);
  }

  #[test]
  fn oversized_input_is_rejected() {
    let long = SystemVoiceSettings { aliases: "a".repeat(MAX_ALIASES_CHARS + 1), ..SystemVoiceSettings::default() };
    assert!(validate(long).is_err());
    let many = SystemVoiceSettings { send_phrases: vec!["x".into(); MAX_PHRASES + 1], ..SystemVoiceSettings::default() };
    assert!(validate(many).is_err());
    let trimmed = validate(SystemVoiceSettings {
      hotkey: "  Control+Shift+Space ".into(),
      action_hotkey: "  Control+Shift+A  ".into(),
      action_default_page: "   ".into(),
      ..SystemVoiceSettings::default()
    })
    .unwrap();
    assert_eq!(trimmed.hotkey, "Control+Shift+Space");
    assert_eq!(trimmed.action_hotkey, "Control+Shift+A");
    assert_eq!(trimmed.action_default_page, DEFAULT_ACTION_PAGE);

    let long_page = SystemVoiceSettings {
      action_default_page: "x".repeat(MAX_FIELD_CHARS + 1),
      ..SystemVoiceSettings::default()
    };
    assert!(validate(long_page).is_err());

    let many_snippets = SystemVoiceSettings {
      snippets: vec![VoiceSnippet { trigger: "a".into(), content: "b".into() }; MAX_SNIPPETS + 1],
      ..SystemVoiceSettings::default()
    };
    assert!(validate(many_snippets).is_err());

    let long_snippet = SystemVoiceSettings {
      snippets: vec![VoiceSnippet { trigger: "a".into(), content: "x".repeat(MAX_SNIPPET_CONTENT_CHARS + 1) }],
      ..SystemVoiceSettings::default()
    };
    assert!(validate(long_snippet).is_err());

    let long_prompt = SystemVoiceSettings {
      custom_mode_prompts: HashMap::from([("chat".into(), "p".repeat(MAX_CUSTOM_PROMPT_CHARS + 1))]),
      ..SystemVoiceSettings::default()
    };
    assert!(validate(long_prompt).is_err());
  }

  #[test]
  fn legacy_settings_file_gets_default_action_fields() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(FILE_NAME);
    std::fs::write(&file, br#"{"enabled":true}"#).unwrap();
    let loaded = load_from(&file);
    assert!(!loaded.action_enabled);
    assert_eq!(loaded.action_hotkey, crate::system_voice::types::DEFAULT_ACTION_HOTKEY);
    assert_eq!(loaded.action_default_page, DEFAULT_ACTION_PAGE);
  }
}
