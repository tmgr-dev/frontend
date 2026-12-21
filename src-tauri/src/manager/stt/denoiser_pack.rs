use std::path::{Path, PathBuf};

use super::pack::PackFile;

pub const DENOISER_ID: &str = "dpdfnet-baseline-1";
pub const DENOISER_CODE: &str = "dpdfnet-baseline";
pub const DENOISER_LABEL: &str = "DPDFNet (noise & background voice suppression)";
pub const DENOISER_MODEL_FILE: &str = "dpdfnet_baseline.onnx";
pub const DENOISER_FAST_OVERRIDE_FILE: &str = "dpdfnet_fast_int8.onnx";
pub const DENOISER_BASE_URL: &str =
  "https://github.com/k2-fsa/sherpa-onnx/releases/download/speech-enhancement-models";

pub const DENOISER_FILES: [PackFile; 1] = [PackFile {
  name: DENOISER_MODEL_FILE,
  sha256: "debaf0e8893479fca91b8b4c1eae8db195aa8980ccc9012f5809fde2b738151a",
  size: 8_791_035,
}];

pub fn denoiser_dir(app_data: &Path) -> PathBuf {
  app_data.join("stt").join(DENOISER_ID)
}

pub fn denoiser_model_path(dir: &Path) -> PathBuf {
  let override_path = dir.join(DENOISER_FAST_OVERRIDE_FILE);
  if override_path.is_file() {
    return override_path;
  }
  dir.join(DENOISER_MODEL_FILE)
}

pub fn pcm16_to_f32(samples: &[i16]) -> Vec<f32> {
  samples.iter().map(|&s| f32::from(s) / 32768.0).collect()
}

pub fn f32_to_pcm16(samples: &[f32]) -> Vec<i16> {
  samples
    .iter()
    .map(|&s| {
      let clamped = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
      if clamped < 0.0 {
        (clamped * 32768.0).round() as i16
      } else {
        (clamped * 32767.0).round() as i16
      }
    })
    .collect()
}

pub fn resample_linear_f32(input: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
  if input.is_empty() || from_rate == 0 || to_rate == 0 {
    return Vec::new();
  }
  if from_rate == to_rate {
    return input.to_vec();
  }
  let ratio = f64::from(from_rate) / f64::from(to_rate);
  let out_len = ((input.len() as f64) / ratio).round().max(1.0) as usize;
  let mut out = Vec::with_capacity(out_len);
  let last = input.len() - 1;
  for i in 0..out_len {
    let src_pos = (i as f64) * ratio;
    let idx = (src_pos.floor() as usize).min(last);
    let next = (idx + 1).min(last);
    let frac = (src_pos - (idx as f64)) as f32;
    out.push(input[idx] + (input[next] - input[idx]) * frac);
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;

  #[test]
  fn manifest_is_pinned_with_valid_sha256() {
    assert_eq!(DENOISER_FILES.len(), 1);
    let f = &DENOISER_FILES[0];
    assert_eq!(f.name, DENOISER_MODEL_FILE);
    assert_eq!(f.sha256.len(), 64);
    assert!(f.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
    assert!(f.size > 0);
    assert!(DENOISER_BASE_URL.starts_with("https://github.com/k2-fsa/sherpa-onnx/releases/download/"));
  }

  #[test]
  fn prefers_fast_int8_override_when_present() {
    let dir = std::env::temp_dir().join(format!("tmgr-denoiser-override-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    assert_eq!(denoiser_model_path(&dir), dir.join(DENOISER_MODEL_FILE));
    fs::write(dir.join(DENOISER_FAST_OVERRIDE_FILE), b"onnx").unwrap();
    assert_eq!(denoiser_model_path(&dir), dir.join(DENOISER_FAST_OVERRIDE_FILE));
    let _ = fs::remove_dir_all(&dir);
  }

  #[test]
  fn resample_and_pcm_roundtrip_preserve_length_and_bounds() {
    let input: Vec<f32> = (0..320).map(|i| ((i as f32) / 320.0 * 2.0 - 1.0) * 0.5).collect();
    let up = resample_linear_f32(&input, 16_000, 24_000);
    assert_eq!(up.len(), 480);
    let down = resample_linear_f32(&up, 24_000, 16_000);
    assert_eq!(down.len(), 320);

    let pcm = f32_to_pcm16(&[-1.5, -1.0, 0.0, 0.5, 1.0, 1.5, f32::NAN]);
    assert_eq!(pcm, vec![-32768, -32768, 0, 16384, 32767, 32767, 0]);
  }
}
