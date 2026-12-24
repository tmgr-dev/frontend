use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SizedSample};

pub const TARGET_RATE: u32 = 16_000;
const FRAME_MS: u32 = 20;
const MIN_RMS: f32 = 350.0;
const MAX_RMS: f32 = 1500.0;
const NOISE_FACTOR: f32 = 3.0;
const MAX_BUFFER_SECONDS: usize = 35;

pub fn downmix_mono(data: &[f32], channels: usize) -> Vec<f32> {
  if channels <= 1 {
    return data.to_vec();
  }
  data.chunks_exact(channels).map(|frame| frame.iter().sum::<f32>() / channels as f32).collect()
}

pub fn resample_to_16k(input: &[f32], rate: u32) -> Vec<i16> {
  if input.is_empty() || rate == 0 {
    return Vec::new();
  }
  let ratio = f64::from(rate) / f64::from(TARGET_RATE);
  let out_len = (input.len() as f64 / ratio).floor() as usize;
  let at = |i: usize| f64::from(input[i.min(input.len() - 1)]);
  (0..out_len)
    .map(|n| {
      let start = n as f64 * ratio;
      let value = if ratio <= 1.0 {
        let i = start.floor() as usize;
        let frac = start - i as f64;
        at(i) * (1.0 - frac) + at(i + 1) * frac
      } else {
        let end = start + ratio;
        let mut acc = 0.0;
        let mut i = start.floor() as usize;
        while (i as f64) < end {
          let lo = (i as f64).max(start);
          let hi = ((i + 1) as f64).min(end);
          acc += at(i) * (hi - lo);
          i += 1;
        }
        acc / ratio
      };
      (value.clamp(-1.0, 1.0) * 32767.0).round() as i16
    })
    .collect()
}

pub fn speech_ms(samples: &[i16]) -> u32 {
  let frame_len = (TARGET_RATE * FRAME_MS / 1000) as usize;
  let rms: Vec<f32> = samples
    .chunks_exact(frame_len)
    .map(|f| (f.iter().map(|&s| f32::from(s) * f32::from(s)).sum::<f32>() / frame_len as f32).sqrt())
    .collect();
  if rms.is_empty() {
    return 0;
  }
  let mut sorted = rms.clone();
  sorted.sort_by(f32::total_cmp);
  let floor = sorted[sorted.len() / 10];
  let threshold = MIN_RMS.max((floor * NOISE_FACTOR).min(MAX_RMS));
  rms.iter().filter(|&&r| r > threshold).count() as u32 * FRAME_MS
}

pub fn input_device_names() -> Vec<String> {
  let host = cpal::default_host();
  let mut names: Vec<String> = host
    .input_devices()
    .map(|devices| devices.filter_map(|d| d.description().ok().map(|d| d.name().to_owned())).collect())
    .unwrap_or_default();
  names.sort();
  names.dedup();
  names
}

pub type LevelCallback = Arc<dyn Fn(f32) + Send + Sync>;

pub fn normalized_rms(mono: &[f32]) -> f32 {
  if mono.is_empty() {
    return 0.0;
  }
  let rms = (mono.iter().map(|&s| s * s).sum::<f32>() / mono.len() as f32).sqrt();
  (rms * 6.0).clamp(0.0, 1.0)
}

pub struct Recording {
  stream: cpal::Stream,
  buffer: Arc<Mutex<Vec<f32>>>,
  rate: u32,
}

impl Recording {
  pub fn start_with_level(device_name: &str, on_level: Option<LevelCallback>) -> Result<Self, String> {
    let host = cpal::default_host();
    let named = (!device_name.is_empty())
      .then(|| host.input_devices().ok())
      .flatten()
      .and_then(|mut all| all.find(|d| d.description().is_ok_and(|d| d.name() == device_name)));
    let device = named.or_else(|| host.default_input_device()).ok_or_else(|| "no microphone found".to_owned())?;
    let supported = device.default_input_config().map_err(|e| e.to_string())?;
    let rate = supported.sample_rate();
    let channels = usize::from(supported.channels());
    let config = supported.config();
    let buffer = Arc::new(Mutex::new(Vec::<f32>::new()));
    let max = rate as usize * MAX_BUFFER_SECONDS;
    let emit_every = (rate as usize / 20).max(1);
    let stream = match supported.sample_format() {
      SampleFormat::F32 => build::<f32>(&device, &config, channels, max, emit_every, &buffer, on_level),
      SampleFormat::I16 => build::<i16>(&device, &config, channels, max, emit_every, &buffer, on_level),
      SampleFormat::U16 => build::<u16>(&device, &config, channels, max, emit_every, &buffer, on_level),
      other => Err(format!("unsupported microphone format: {other:?}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(Self { stream, buffer, rate })
  }

  pub fn snapshot_16k(&self) -> Vec<i16> {
    let mono = self.buffer.lock().unwrap_or_else(|e| e.into_inner()).clone();
    resample_to_16k(&mono, self.rate)
  }

  pub fn finish(self) -> Vec<i16> {
    drop(self.stream);
    let mono = std::mem::take(&mut *self.buffer.lock().unwrap_or_else(|e| e.into_inner()));
    resample_to_16k(&mono, self.rate)
  }

  pub fn cancel(self) {
    drop(self.stream);
  }
}

fn build<T: SizedSample + Send + 'static>(
  device: &cpal::Device,
  config: &cpal::StreamConfig,
  channels: usize,
  max: usize,
  emit_every: usize,
  buffer: &Arc<Mutex<Vec<f32>>>,
  on_level: Option<LevelCallback>,
) -> Result<cpal::Stream, String>
where
  f32: cpal::FromSample<T>,
{
  let sink = buffer.clone();
  let mut since_emit: usize = 0;
  let mut peak: f32 = 0.0;
  device
    .build_input_stream(
      config,
      move |data: &[T], _| {
        let floats: Vec<f32> = data.iter().map(|s| s.to_sample::<f32>()).collect();
        let mono = downmix_mono(&floats, channels);
        if let Some(cb) = &on_level {
          peak = peak.max(normalized_rms(&mono));
          since_emit += mono.len();
          if since_emit >= emit_every {
            cb(peak);
            peak = 0.0;
            since_emit = 0;
          }
        }
        let mut guard = sink.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() < max {
          guard.extend_from_slice(&mono);
        }
      },
      |err| log::error!("[system-voice] input stream error: {err}"),
      None,
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
  use super::*;

  fn tone(ms: usize, amp: f32) -> Vec<i16> {
    (0..16 * ms).map(|i| ((i as f32 * 0.3).sin() * amp) as i16).collect()
  }

  #[test]
  fn downmix_averages_channels() {
    assert_eq!(downmix_mono(&[1.0, 0.0, 0.5, 0.5], 2), vec![0.5, 0.5]);
    assert_eq!(downmix_mono(&[0.25, 0.75], 1), vec![0.25, 0.75]);
  }

  #[test]
  fn resample_48k_keeps_dc_level_and_length() {
    let out = resample_to_16k(&vec![0.5; 4800], 48_000);
    assert_eq!(out.len(), 1600);
    assert!(out.iter().all(|&s| (s - 16384).abs() <= 1), "{:?}", &out[..4]);
  }

  #[test]
  fn resample_44k1_golden_length() {
    assert_eq!(resample_to_16k(&vec![0.0; 44_100], 44_100).len(), 16_000);
  }

  #[test]
  fn resample_averages_a_ramp_over_each_window() {
    let ramp: Vec<f32> = (0..9).map(|i| i as f32 / 10.0).collect();
    let out = resample_to_16k(&ramp, 48_000);
    assert_eq!(out, vec![(0.1f32 * 32767.0).round() as i16, (0.4f32 * 32767.0).round() as i16, (0.7f32 * 32767.0).round() as i16]);
  }

  #[test]
  fn resample_upsamples_8k_linearly() {
    let out = resample_to_16k(&[0.0, 1.0, 0.0, 1.0], 8_000);
    assert_eq!(out.len(), 8);
    assert_eq!(out[0], 0);
    assert_eq!(out[1], 16384);
    assert_eq!(out[2], 32767);
  }

  #[test]
  fn silence_has_no_speech() {
    assert_eq!(speech_ms(&vec![0; 16_000]), 0);
    assert_eq!(speech_ms(&[]), 0);
  }

  #[test]
  fn a_tone_counts_as_speech_for_its_duration() {
    assert_eq!(speech_ms(&tone(1000, 8000.0)), 1000);
  }

  #[test]
  fn a_short_burst_in_silence_counts_only_the_burst() {
    let mut audio = vec![0i16; 16 * 400];
    audio.extend(tone(200, 8000.0));
    audio.extend(vec![0i16; 16 * 400]);
    assert_eq!(speech_ms(&audio), 200);
  }

  #[test]
  fn steady_background_noise_is_not_speech() {
    let noise: Vec<i16> = (0..32_000).map(|i| if i % 2 == 0 { 400 } else { -400 }).collect();
    assert_eq!(speech_ms(&noise), 0);
  }
}
