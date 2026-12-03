use std::path::Path;

use super::pack::ModelId;

pub const SUPPORTED: bool = false;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LangMode {
  Auto,
  Ru,
  En,
}

impl LangMode {
  pub fn parse(code: Option<&str>) -> Result<Self, String> {
    match code.map(str::trim) {
      None | Some("") | Some("auto") => Ok(Self::Auto),
      Some("ru") => Ok(Self::Ru),
      Some("en") => Ok(Self::En),
      Some(other) => Err(format!("unknown speech language: {other}")),
    }
  }
}

pub struct Engine;

impl Engine {
  pub fn load(_dir: &Path, _model: ModelId, _lang: LangMode) -> Result<Self, String> {
    Err("local speech recognition is not available on this platform".to_owned())
  }

  pub fn load_with_threads(_dir: &Path, _model: ModelId, _lang: LangMode, _threads: i32) -> Result<Self, String> {
    Err("local speech recognition is not available on this platform".to_owned())
  }

  pub fn transcribe(&self, _sample_rate: i32, _samples: &[f32]) -> Result<String, String> {
    Err("local speech recognition is not available on this platform".to_owned())
  }
}
