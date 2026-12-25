#![allow(dead_code)] // the consumer is wired in separately

use std::sync::Arc;

#[cfg(any(target_os = "macos", test))]
mod clock;
#[cfg(any(target_os = "macos", test))]
mod meter;
#[cfg(any(target_os = "macos", test))]
mod mix;
#[cfg(any(target_os = "macos", test))]
mod pipeline;
#[cfg(any(target_os = "macos", test))]
mod resample;
#[cfg(any(target_os = "macos", test))]
mod ring;

pub mod tap;

#[cfg(target_os = "macos")]
mod mac;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Channel {
  Mic,
  System,
}

pub type ChunkSink = Arc<dyn Fn(Channel, u64, &[i16]) + Send + Sync>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Levels {
  pub mic: f32,
  pub system: f32,
}

#[derive(Debug)]
pub enum CaptureError {
  Unsupported(String),
  Permission(String),
  Device(String),
}

impl std::fmt::Display for CaptureError {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Unsupported(m) | Self::Permission(m) | Self::Device(m) => f.write_str(m),
    }
  }
}

pub trait CaptureSession: Send {
  fn levels(&self) -> Levels;
  fn system_active(&self) -> bool;
  fn stop(self: Box<Self>);
}

#[cfg(target_os = "macos")]
pub fn system_audio_supported() -> bool {
  mac::system_audio_supported()
}

#[cfg(not(target_os = "macos"))]
pub fn system_audio_supported() -> bool {
  false
}

#[cfg(target_os = "macos")]
pub fn start(sink: ChunkSink) -> Result<Box<dyn CaptureSession>, CaptureError> {
  mac::start(sink)
}

#[cfg(not(target_os = "macos"))]
pub fn start(_sink: ChunkSink) -> Result<Box<dyn CaptureSession>, CaptureError> {
  Err(CaptureError::Unsupported(
    "meeting recording is not available on this platform".to_owned(),
  ))
}
