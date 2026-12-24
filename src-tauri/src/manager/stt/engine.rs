use std::path::Path;
use std::sync::Mutex;

use sherpa_onnx::{
  OfflineModelConfig, OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig,
  OfflineWhisperModelConfig,
};

use super::pack::{self, ModelId, PackKind};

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

pub(crate) fn build_recognizer_config(
  dir: &Path,
  model: ModelId,
  lang: LangMode,
  threads: i32,
) -> Result<OfflineRecognizerConfig, String> {
  let s = pack::spec(model);
  let path = |n: &str| {
    dir
      .join(n)
      .to_str()
      .map(str::to_owned)
      .ok_or_else(|| "the speech model path is not valid UTF-8".to_owned())
  };
  let model_config = match s.kind {
    PackKind::Whisper { encoder, decoder, tokens } => OfflineModelConfig {
      whisper: OfflineWhisperModelConfig {
        encoder: Some(path(encoder)?),
        decoder: Some(path(decoder)?),
        language: lang.whisper_lang(),
        task: Some("transcribe".to_owned()),
        tail_paddings: -1,
        ..Default::default()
      },
      tokens: Some(path(tokens)?),
      num_threads: threads,
      provider: Some("cpu".to_owned()),
      ..Default::default()
    },
    PackKind::NemoTransducer { encoder, decoder, joiner, tokens } => OfflineModelConfig {
      transducer: OfflineTransducerModelConfig {
        encoder: Some(path(encoder)?),
        decoder: Some(path(decoder)?),
        joiner: Some(path(joiner)?),
      },
      tokens: Some(path(tokens)?),
      num_threads: threads,
      provider: Some("cpu".to_owned()),
      model_type: Some("nemo_transducer".to_owned()),
      ..Default::default()
    },
  };
  Ok(OfflineRecognizerConfig { model_config, ..Default::default() })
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
    let config = build_recognizer_config(dir, model, lang, threads)?;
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

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;

  #[test]
  fn routes_whisper_models_to_whisper_config() {
    let dir = PathBuf::from("/tmp/stt/whisper-base");
    let cfg = build_recognizer_config(&dir, ModelId::Base, LangMode::Ru, 4).unwrap();
    assert_eq!(cfg.model_config.whisper.encoder.as_deref(), Some("/tmp/stt/whisper-base/base-encoder.int8.onnx"));
    assert_eq!(cfg.model_config.whisper.decoder.as_deref(), Some("/tmp/stt/whisper-base/base-decoder.int8.onnx"));
    assert_eq!(cfg.model_config.whisper.language.as_deref(), Some("ru"));
    assert_eq!(cfg.model_config.tokens.as_deref(), Some("/tmp/stt/whisper-base/base-tokens.txt"));
    assert_eq!(cfg.model_config.transducer.encoder, None);
    assert_eq!(cfg.model_config.model_type, None);
    assert_eq!(cfg.model_config.num_threads, 4);
  }

  #[test]
  fn routes_gigaam_to_nemo_transducer_config() {
    let dir = PathBuf::from("/tmp/stt/gigaam");
    let cfg = build_recognizer_config(&dir, ModelId::GigaAm, LangMode::Auto, 2).unwrap();
    assert_eq!(cfg.model_config.transducer.encoder.as_deref(), Some("/tmp/stt/gigaam/encoder.int8.onnx"));
    assert_eq!(cfg.model_config.transducer.decoder.as_deref(), Some("/tmp/stt/gigaam/decoder.onnx"));
    assert_eq!(cfg.model_config.transducer.joiner.as_deref(), Some("/tmp/stt/gigaam/joiner.onnx"));
    assert_eq!(cfg.model_config.tokens.as_deref(), Some("/tmp/stt/gigaam/tokens.txt"));
    assert_eq!(cfg.model_config.model_type.as_deref(), Some("nemo_transducer"));
    assert_eq!(cfg.model_config.whisper.encoder, None);
    assert_eq!(cfg.model_config.provider.as_deref(), Some("cpu"));
    assert_eq!(cfg.model_config.num_threads, 2);
  }
}
