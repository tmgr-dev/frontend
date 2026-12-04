#[derive(Clone, Copy, Debug)]
pub struct Clock {
  start_ns: u64,
}

impl Clock {
  pub fn new(start_ns: u64) -> Self {
    Self { start_ns }
  }

  pub fn rel_ns(&self, host_ns: u64) -> u64 {
    host_ns.saturating_sub(self.start_ns)
  }
}

pub fn ticks_to_ns(ticks: u64, numer: u32, denom: u32) -> u64 {
  if denom == 0 {
    return ticks;
  }
  (ticks as u128 * numer as u128 / denom as u128) as u64
}

pub fn frames_to_ns(frames: u64, rate: u32) -> u64 {
  if rate == 0 {
    return 0;
  }
  (frames as u128 * 1_000_000_000 / rate as u128) as u64
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn rel_ns_is_relative_and_saturating() {
    let c = Clock::new(1_000);
    assert_eq!(c.rel_ns(5_000), 4_000);
    assert_eq!(c.rel_ns(400), 0);
  }

  #[test]
  fn ticks_convert_with_timebase() {
    assert_eq!(ticks_to_ns(24_000_000, 125, 3), 1_000_000_000);
    assert_eq!(ticks_to_ns(1_000, 1, 1), 1_000);
    assert_eq!(ticks_to_ns(1 << 62, 125, 3), ((1u128 << 62) * 125 / 3) as u64);
  }

  #[test]
  fn frames_map_to_ns() {
    assert_eq!(frames_to_ns(48_000, 48_000), 1_000_000_000);
    assert_eq!(frames_to_ns(441, 44_100), 10_000_000);
    assert_eq!(frames_to_ns(10, 0), 0);
  }
}
