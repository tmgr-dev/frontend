use std::path::Path;

pub const SUPPORTED: bool = false;

pub struct OfflineDenoiser;

impl OfflineDenoiser {
  pub fn load(_dir: &Path) -> Result<Self, String> {
    Err("speech denoising is not available on this platform".to_owned())
  }

  pub fn denoise_pcm16(&self, _samples: &[i16], _sample_rate: u32) -> Result<Vec<i16>, String> {
    Err("speech denoising is not available on this platform".to_owned())
  }
}

pub struct StreamingDenoiser;

impl StreamingDenoiser {
  pub fn load(_dir: &Path) -> Result<Self, String> {
    Err("speech denoising is not available on this platform".to_owned())
  }

  pub fn process_pcm16(&self, _samples: &[i16], _sample_rate: u32) -> Result<Vec<i16>, String> {
    Err("speech denoising is not available on this platform".to_owned())
  }
}
