use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, DeviceId, SampleFormat, SizedSample, Stream, StreamConfig, StreamInstant};

use super::super::clock::Clock;
use super::super::mix::{mix_interleaved, Sample32};
use super::super::pipeline::LaneTx;
use super::super::CaptureError;

const SCRATCH_FRAMES: usize = 1 << 15;

pub struct MicCapture {
  _stream: Stream,
  device_id: Option<DeviceId>,
  failed: Arc<AtomicBool>,
}

fn default_input_id() -> Option<DeviceId> {
  cpal::default_host().default_input_device().and_then(|d| d.id().ok())
}

impl MicCapture {
  pub fn start(clock: Clock, tx: LaneTx) -> Result<Self, CaptureError> {
    let device = cpal::default_host()
      .default_input_device()
      .ok_or_else(|| CaptureError::Device("no microphone found".to_owned()))?;
    let supported = device
      .default_input_config()
      .map_err(|e| CaptureError::Device(format!("microphone config unavailable: {e}")))?;
    let config = supported.config();
    let failed = Arc::new(AtomicBool::new(false));
    let stream = match supported.sample_format() {
      SampleFormat::F32 => build::<f32>(&device, &config, clock, tx, &failed),
      SampleFormat::I16 => build::<i16>(&device, &config, clock, tx, &failed),
      SampleFormat::I32 => build::<i32>(&device, &config, clock, tx, &failed),
      SampleFormat::U16 => build::<u16>(&device, &config, clock, tx, &failed),
      other => {
        return Err(CaptureError::Device(format!(
          "unsupported microphone sample format {other:?}"
        )))
      }
    }
    .map_err(|e| CaptureError::Device(format!("cannot open microphone: {e}")))?;
    stream
      .play()
      .map_err(|e| CaptureError::Device(format!("cannot start microphone: {e}")))?;
    Ok(Self {
      _stream: stream,
      device_id: device.id().ok(),
      failed,
    })
  }

  pub fn needs_restart(&self) -> bool {
    self.failed.load(Ordering::Acquire) || (self.device_id.is_some() && default_input_id() != self.device_id)
  }
}

fn build<T>(
  device: &Device,
  config: &StreamConfig,
  clock: Clock,
  mut tx: LaneTx,
  failed: &Arc<AtomicBool>,
) -> Result<Stream, cpal::BuildStreamError>
where
  T: SizedSample + Sample32 + Send + 'static,
{
  let channels = config.channels as usize;
  let rate = config.sample_rate;
  let mut scratch: Vec<f32> = Vec::with_capacity(SCRATCH_FRAMES);
  let failed = failed.clone();
  device.build_input_stream(
    config,
    move |data: &[T], info| {
      let host_ns = info
        .timestamp()
        .capture
        .duration_since(&StreamInstant::new(0, 0))
        .map_or(0, |d| d.as_nanos() as u64);
      scratch.clear();
      mix_interleaved(data, channels, &mut scratch);
      tx.push(clock.rel_ns(host_ns), rate, &scratch);
    },
    move |e| {
      log::warn!("[recorder] microphone stream error: {e}");
      failed.store(true, Ordering::Release);
    },
    None,
  )
}
