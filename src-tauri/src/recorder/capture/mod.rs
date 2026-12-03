use std::sync::Arc;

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

pub fn system_audio_supported() -> bool {
  false
}

pub fn start(_sink: ChunkSink) -> Result<Box<dyn CaptureSession>, CaptureError> {
  Err(CaptureError::Unsupported("meeting recording is not available on this platform".to_owned()))
}
