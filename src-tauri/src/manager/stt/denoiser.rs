use std::path::Path;
use std::sync::Mutex;

use sherpa_onnx::{
  OfflineSpeechDenoiser, OfflineSpeechDenoiserConfig, OfflineSpeechDenoiserDpdfNetModelConfig,
  OfflineSpeechDenoiserModelConfig, OnlineSpeechDenoiser, OnlineSpeechDenoiserConfig,
};

use super::denoiser_pack::{denoiser_model_path, f32_to_pcm16, pcm16_to_f32, resample_linear_f32};

const THREADS: i32 = 1;

pub const SUPPORTED: bool = true;

fn model_config(dir: &Path) -> Result<OfflineSpeechDenoiserModelConfig, String> {
  let path = denoiser_model_path(dir);
  let path_str = path
    .to_str()
    .map(str::to_owned)
    .ok_or_else(|| "the denoiser model path is not valid UTF-8".to_owned())?;
  Ok(OfflineSpeechDenoiserModelConfig {
    dpdfnet: OfflineSpeechDenoiserDpdfNetModelConfig {
      model: Some(path_str),
      attenuation_limit_db: 0.0,
    },
    num_threads: THREADS,
    debug: false,
    provider: Some("cpu".to_owned()),
    ..Default::default()
  })
}

pub struct OfflineDenoiser {
  inner: OfflineSpeechDenoiser,
  busy: Mutex<()>,
}

impl OfflineDenoiser {
  pub fn load(dir: &Path) -> Result<Self, String> {
    let config = OfflineSpeechDenoiserConfig { model: model_config(dir)? };
    let inner = OfflineSpeechDenoiser::create(&config)
      .ok_or_else(|| "the speech denoiser model failed to load".to_owned())?;
    Ok(Self { inner, busy: Mutex::new(()) })
  }

  pub fn denoise_pcm16(&self, samples: &[i16], sample_rate: u32) -> Result<Vec<i16>, String> {
    if samples.is_empty() {
      return Ok(Vec::new());
    }
    let input_f32 = pcm16_to_f32(samples);
    let _turn = self.busy.lock().unwrap_or_else(|e| e.into_inner());
    let out = self.inner.run(&input_f32, sample_rate as i32);
    let out_rate = out.sample_rate.max(1) as u32;
    let resampled = resample_linear_f32(&out.samples, out_rate, sample_rate);
    Ok(f32_to_pcm16(&resampled))
  }
}

pub struct StreamingDenoiser {
  inner: OnlineSpeechDenoiser,
  busy: Mutex<()>,
}

impl StreamingDenoiser {
  pub fn load(dir: &Path) -> Result<Self, String> {
    let config = OnlineSpeechDenoiserConfig { model: model_config(dir)? };
    let inner = OnlineSpeechDenoiser::create(&config)
      .ok_or_else(|| "the streaming speech denoiser failed to load".to_owned())?;
    Ok(Self { inner, busy: Mutex::new(()) })
  }

  pub fn process_pcm16(&self, samples: &[i16], sample_rate: u32) -> Result<Vec<i16>, String> {
    if samples.is_empty() {
      return Ok(Vec::new());
    }
    let input_f32 = pcm16_to_f32(samples);
    let _turn = self.busy.lock().unwrap_or_else(|e| e.into_inner());
    let out = self.inner.run(&input_f32, sample_rate as i32);
    if out.samples.is_empty() {
      return Ok(Vec::new());
    }
    let out_rate = out.sample_rate.max(1) as u32;
    let resampled = resample_linear_f32(&out.samples, out_rate, sample_rate);
    Ok(f32_to_pcm16(&resampled))
  }
}
