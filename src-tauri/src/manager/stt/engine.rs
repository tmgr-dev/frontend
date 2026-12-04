use std::path::Path;
use std::sync::Mutex;

use sherpa_onnx::{OfflineModelConfig, OfflineRecognizer, OfflineRecognizerConfig, OfflineWhisperModelConfig};

use super::pack::{self, ModelId};

const THREADS: i32 = 2;

pub const SUPPORTED: bool = true;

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

  pub fn whisper_lang(self) -> Option<String> {
    match self {
      Self::Auto => Some(String::new()),
      Self::Ru => Some("ru".to_owned()),
      Self::En => Some("en".to_owned()),
    }
  }
}

pub struct Engine {
  recognizer: OfflineRecognizer,
  busy: Mutex<()>,
}

impl Engine {
  pub fn load(dir: &Path, model: ModelId, lang: LangMode) -> Result<Self, String> {
    Self::load_with_threads(dir, model, lang, THREADS)
  }

  pub fn load_with_threads(dir: &Path, model: ModelId, lang: LangMode, threads: i32) -> Result<Self, String> {
    let s = pack::spec(model);
    let path = |n: &str| {
      dir
        .join(n)
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| "the speech model path is not valid UTF-8".to_owned())
    };
    let config = OfflineRecognizerConfig {
      model_config: OfflineModelConfig {
        whisper: OfflineWhisperModelConfig {
          encoder: Some(path(s.encoder)?),
          decoder: Some(path(s.decoder)?),
          language: lang.whisper_lang(),
          task: Some("transcribe".to_owned()),
          tail_paddings: -1,
          ..Default::default()
        },
        tokens: Some(path(s.tokens)?),
        num_threads: threads,
        provider: Some("cpu".to_owned()),
        ..Default::default()
      },
      ..Default::default()
    };
    let recognizer = OfflineRecognizer::create(&config).ok_or_else(|| "the speech model failed to load".to_owned())?;
    Ok(Self { recognizer, busy: Mutex::new(()) })
  }

  pub fn transcribe(&self, sample_rate: i32, samples: &[f32]) -> Result<String, String> {
    let _turn = self.busy.lock().unwrap_or_else(|e| e.into_inner());
    let stream = self.recognizer.create_stream();
    stream.accept_waveform(sample_rate, samples);
    self.recognizer.decode(&stream);
    let result = stream.get_result().ok_or_else(|| "speech recognition returned no result".to_owned())?;
    Ok(result.text.trim().to_owned())
  }
}
