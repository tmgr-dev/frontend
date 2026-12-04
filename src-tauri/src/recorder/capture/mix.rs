pub trait Sample32: Copy {
  fn to_f32(self) -> f32;
}

impl Sample32 for f32 {
  fn to_f32(self) -> f32 {
    self
  }
}

impl Sample32 for i16 {
  fn to_f32(self) -> f32 {
    self as f32 / 32768.0
  }
}

impl Sample32 for i32 {
  fn to_f32(self) -> f32 {
    (self as f64 / 2_147_483_648.0) as f32
  }
}

impl Sample32 for u16 {
  fn to_f32(self) -> f32 {
    (self as f32 - 32768.0) / 32768.0
  }
}

pub fn mix_interleaved<T: Sample32>(data: &[T], channels: usize, out: &mut Vec<f32>) {
  if channels == 0 {
    return;
  }
  if channels == 1 {
    out.extend(data.iter().map(|s| s.to_f32()));
    return;
  }
  let inv = 1.0 / channels as f32;
  out.extend(
    data
      .chunks_exact(channels)
      .map(|frame| frame.iter().map(|s| s.to_f32()).sum::<f32>() * inv),
  );
}

pub fn mix_planar<T: Sample32>(planes: &[&[T]], out: &mut Vec<f32>) {
  let Some(frames) = planes.iter().map(|p| p.len()).min() else {
    return;
  };
  let inv = 1.0 / planes.len() as f32;
  out.extend((0..frames).map(|i| planes.iter().map(|p| p[i].to_f32()).sum::<f32>() * inv));
}

pub fn peak(samples: &[f32]) -> f32 {
  samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn stereo_interleaved_is_averaged() {
    let mut out = Vec::new();
    mix_interleaved(&[1.0f32, 0.0, 0.5, 0.5, -1.0, 1.0], 2, &mut out);
    assert_eq!(out, vec![0.5, 0.5, 0.0]);
  }

  #[test]
  fn mono_passes_through_and_partial_frames_are_dropped() {
    let mut out = Vec::new();
    mix_interleaved(&[0.1f32, 0.2, 0.3], 1, &mut out);
    assert_eq!(out, vec![0.1, 0.2, 0.3]);
    out.clear();
    mix_interleaved(&[0.1f32, 0.3, 0.9], 2, &mut out);
    assert_eq!(out.len(), 1);
  }

  #[test]
  fn planar_planes_are_averaged_up_to_shortest() {
    let a = [1.0f32, 1.0, 1.0];
    let b = [0.0f32, -1.0];
    let mut out = Vec::new();
    mix_planar(&[&a[..], &b[..]], &mut out);
    assert_eq!(out, vec![0.5, 0.0]);
  }

  #[test]
  fn integer_formats_map_to_unit_range() {
    assert_eq!(i16::MIN.to_f32(), -1.0);
    assert!((i16::MAX.to_f32() - 1.0).abs() < 1e-4);
    assert_eq!(0u16.to_f32(), -1.0);
    assert_eq!(32768u16.to_f32(), 0.0);
    assert_eq!(i32::MIN.to_f32(), -1.0);
  }

  #[test]
  fn peak_is_absolute_max() {
    assert_eq!(peak(&[0.1, -0.7, 0.3]), 0.7);
    assert_eq!(peak(&[]), 0.0);
  }
}
