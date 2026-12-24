use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictEntry {
  pub said: String,
  pub insert: String,
}

fn default_true() -> bool {
  true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SystemVoiceSettings {
  pub enabled: bool,
  pub hotkey: String,
  pub send_command_enabled: bool,
  pub switch_command_enabled: bool,
  pub aliases: String,
  pub blocked_apps: Vec<String>,
  pub cues: bool,
  #[serde(default = "default_true")]
  pub pause_media_during_dictation: bool,
  pub input_device_name: String,
  pub dictionary: Vec<DictEntry>,
  pub send_phrases: Vec<String>,
}

pub const DEFAULT_HOTKEY: &str = "Control+Shift+Space";

impl Default for SystemVoiceSettings {
  fn default() -> Self {
    Self {
      enabled: false,
      hotkey: DEFAULT_HOTKEY.to_owned(),
      send_command_enabled: false,
      switch_command_enabled: true,
      aliases: String::new(),
      blocked_apps: Vec::new(),
      cues: true,
      pause_media_during_dictation: true,
      input_device_name: String::new(),
      dictionary: Vec::new(),
      send_phrases: Vec::new(),
    }
  }
}
