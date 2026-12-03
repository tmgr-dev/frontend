use std::f64::consts::PI;

pub const TARGET_RATE: u32 = 16_000;

const HALF_TAPS: f64 = 8.0;

pub struct Resampler {
  ratio: f64,
  scale: f64,
  half: f64,
  buf: Vec<f32>,
  pos: f64,
}

fn sinc(x: f64) -> f64 {
  if x.abs() < 1e-9 {
    1.0
  } else {
    (PI * x).sin() / (PI * x)
  }
}

fn blackman(t: f64) -> f64 {
  0.42 + 0.5 * (PI * t).cos() + 0.08 * (2.0 * PI * t).cos()
}

impl Resampler {
  pub fn new(in_rate: u32, out_rate: u32) -> Self {
    let ratio = in_rate as f64 / out_rate as f64;
    let scale = ratio.max(1.0);
    let half = HALF_TAPS * scale;
    let lead = half.ceil() as usize;
    Self {
      ratio,
      scale,
      half,
      buf: vec![0.0; lead],
      pos: lead as f64,
    }
  }

  pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
    self.buf.extend_from_slice(input);
    let reach = self.half.ceil() as usize;
    while self.pos.floor() as usize + reach < self.buf.len() {
      let lo = (self.pos - self.half).ceil() as usize;
      let hi = (self.pos + self.half).floor() as usize;
      let mut acc = 0.0f64;
      let mut norm = 0.0f64;
      for i in lo..=hi {
        let d = self.pos - i as f64;
        let w = sinc(d / self.scale) * blackman(d / self.half);
        acc += self.buf[i] as f64 * w;
        norm += w;
      }
      out.push(if norm.abs() > 1e-12 { (acc / norm) as f32 } else { 0.0 });
      self.pos += self.ratio;
    }
    let drop = ((self.pos - self.half).floor().max(0.0) as usize).min(self.buf.len());
    if drop > 0 {
      self.buf.drain(..drop);
      self.pos -= drop as f64;
    }
  }
}

pub fn f32_to_i16(input: &[f32], out: &mut Vec<i16>) {
  out.extend(input.iter().map(|s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16));
}

#[cfg(test)]
mod tests {
  use super::*;

  fn sine(freq: f64, rate: u32, secs: f64, amp: f32) -> Vec<f32> {
    let n = (rate as f64 * secs) as usize;
    (0..n)
      .map(|i| amp * (2.0 * PI * freq * i as f64 / rate as f64).sin() as f32)
      .collect()
  }

  fn crossings(x: &[f32]) -> usize {
    x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
  }

  fn resample_all(input: &[f32], in_rate: u32) -> Vec<f32> {
    let mut r = Resampler::new(in_rate, TARGET_RATE);
    let mut out = Vec::new();
    r.process(input, &mut out);
    out
  }

  fn check_sine(in_rate: u32) {
    let input = sine(440.0, in_rate, 1.0, 0.5);
    let out = resample_all(&input, in_rate);
    assert!((out.len() as i64 - 16_000).abs() <= 12, "len {}", out.len());
    let mid = &out[1000..out.len() - 1000];
    let secs = mid.len() as f64 / 16_000.0;
    let freq = crossings(mid) as f64 / secs;
    assert!((freq - 440.0).abs() < 3.0, "freq {freq}");
    let peak = mid.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!((peak - 0.5).abs() < 0.02, "peak {peak}");
  }

  #[test]
  fn sine_440_from_48k() {
    check_sine(48_000);
  }

  #[test]
  fn sine_440_from_44k1() {
    check_sine(44_100);
  }

  #[test]
  fn sine_440_from_24k() {
    check_sine(24_000);
  }

  #[test]
  fn sine_440_upsampled_from_8k() {
    let input = sine(440.0, 8_000, 1.0, 0.5);
    let out = resample_all(&input, 8_000);
    assert!((out.len() as i64 - 16_000).abs() <= 20, "len {}", out.len());
    let mid = &out[1000..out.len() - 1000];
    let freq = crossings(mid) as f64 / (mid.len() as f64 / 16_000.0);
    assert!((freq - 440.0).abs() < 3.0, "freq {freq}");
  }

  #[test]
  fn chunked_input_matches_whole_input() {
    let input = sine(1000.0, 44_100, 0.5, 0.4);
    let whole = resample_all(&input, 44_100);
    let mut r = Resampler::new(44_100, TARGET_RATE);
    let mut chunked = Vec::new();
    for c in input.chunks(441) {
      r.process(c, &mut chunked);
    }
    assert_eq!(whole.len(), chunked.len());
    for (a, b) in whole.iter().zip(&chunked) {
      assert!((a - b).abs() < 1e-5);
    }
  }

  #[test]
  fn tone_above_target_nyquist_is_attenuated() {
    let input = sine(12_000.0, 48_000, 0.5, 0.5);
    let out = resample_all(&input, 48_000);
    let peak = out[500..out.len() - 500].iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(peak < 0.03, "peak {peak}");
  }

  #[test]
  fn dc_level_is_preserved() {
    let out = resample_all(&vec![0.25f32; 4800], 48_000);
    for s in &out[20..out.len() - 20] {
      assert!((s - 0.25).abs() < 1e-4);
    }
  }

  #[test]
  fn f32_to_i16_clamps_and_scales() {
    let mut out = Vec::new();
    f32_to_i16(&[0.0, 1.0, -1.0, 2.0, -3.0, 0.5], &mut out);
    assert_eq!(out, vec![0, 32767, -32767, 32767, -32767, 16384]);
  }
}
