use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictEntry {
  pub said: String,
  pub insert: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplacementRule {
  pub from: String,
  pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSnippet {
  pub trigger: String,
  pub content: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TriggerMode {
  #[default]
  Hold,
  Toggle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WritingMode {
  #[default]
  Default,
  Chat,
  Code,
  Formal,
}

#[cfg(any(target_os = "macos", test))]
impl WritingMode {
  pub fn as_key(self) -> &'static str {
    match self {
      WritingMode::Default => "default",
      WritingMode::Chat => "chat",
      WritingMode::Code => "code",
      WritingMode::Formal => "formal",
    }
  }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppModeOverride {
  pub app: String,
  pub mode: WritingMode,
}

fn default_true() -> bool {
  true
}

pub const DEFAULT_HOTKEY: &str = "Control+Shift+Space";
pub const DEFAULT_ACTION_HOTKEY: &str = "Control+Shift+A";
pub const DEFAULT_ACTION_PAGE: &str = "Quick Notes";

fn default_action_hotkey() -> String {
  DEFAULT_ACTION_HOTKEY.to_owned()
}

fn default_action_page() -> String {
  DEFAULT_ACTION_PAGE.to_owned()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SystemVoiceSettings {
  pub enabled: bool,
  pub hotkey: String,
  pub trigger_mode: TriggerMode,
  pub send_command_enabled: bool,
  pub switch_command_enabled: bool,
  pub aliases: String,
  pub blocked_apps: Vec<String>,
  pub cues: bool,
  #[serde(default = "default_true")]
  pub pause_media_during_dictation: bool,
  #[serde(default = "default_true")]
  pub pin_target_window: bool,
  pub follow_keyboard_layout_lang: bool,
  pub live_streaming_preview: bool,
  pub input_device_name: String,
  pub dictionary: Vec<DictEntry>,
  pub send_phrases: Vec<String>,
  pub dictionary_terms: Vec<String>,
  pub replacements: Vec<ReplacementRule>,
  pub auto_modes_enabled: bool,
  pub app_mode_overrides: Vec<AppModeOverride>,
  pub selected_text_rewrite_enabled: bool,
  pub snippets: Vec<VoiceSnippet>,
  #[serde(default = "default_true")]
  pub filler_cleanup_enabled: bool,
  #[serde(default = "default_true")]
  pub self_correction_enabled: bool,
  pub translate_target_lang: String,
  pub custom_mode_prompts: HashMap<String, String>,
  pub action_enabled: bool,
  #[serde(default = "default_action_hotkey")]
  pub action_hotkey: String,
  #[serde(default = "default_action_page")]
  pub action_default_page: String,
}

impl Default for SystemVoiceSettings {
  fn default() -> Self {
    Self {
      enabled: false,
      hotkey: DEFAULT_HOTKEY.to_owned(),
      trigger_mode: TriggerMode::Hold,
      send_command_enabled: false,
      switch_command_enabled: true,
      aliases: String::new(),
      blocked_apps: Vec::new(),
      cues: true,
      pause_media_during_dictation: true,
      pin_target_window: true,
      follow_keyboard_layout_lang: false,
      live_streaming_preview: false,
      input_device_name: String::new(),
      dictionary: Vec::new(),
      send_phrases: Vec::new(),
      dictionary_terms: Vec::new(),
      replacements: Vec::new(),
      auto_modes_enabled: true,
      app_mode_overrides: Vec::new(),
      selected_text_rewrite_enabled: true,
      snippets: Vec::new(),
      filler_cleanup_enabled: true,
      self_correction_enabled: true,
      translate_target_lang: String::new(),
      custom_mode_prompts: HashMap::new(),
      action_enabled: false,
      action_hotkey: DEFAULT_ACTION_HOTKEY.to_owned(),
      action_default_page: DEFAULT_ACTION_PAGE.to_owned(),
    }
  }
}
