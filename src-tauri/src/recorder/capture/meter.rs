use std::sync::Mutex;

pub const ACTIVE_PEAK: f32 = 0.002;
pub const ACTIVE_WINDOW_NS: u64 = 5_000_000_000;
const DECAY_NS: f64 = 300_000_000.0;

#[derive(Default)]
struct State {
  level: f32,
  level_at: u64,
  active_at: Option<u64>,
}

#[derive(Default)]
pub struct Meter {
  state: Mutex<State>,
}

impl Meter {
  pub fn update(&self, peak: f32, now_ns: u64) {
    let Ok(mut s) = self.state.lock() else {
      return;
    };
    let decayed = decay(s.level, now_ns.saturating_sub(s.level_at));
    s.level = decayed.max(peak).min(1.0);
    s.level_at = now_ns;
    if peak > ACTIVE_PEAK {
      s.active_at = Some(now_ns);
    }
  }

  pub fn level(&self, now_ns: u64) -> f32 {
    let Ok(s) = self.state.lock() else {
      return 0.0;
    };
    decay(s.level, now_ns.saturating_sub(s.level_at))
  }

  pub fn active(&self, now_ns: u64) -> bool {
    let Ok(s) = self.state.lock() else {
      return false;
    };
    matches!(s.active_at, Some(at) if now_ns.saturating_sub(at) <= ACTIVE_WINDOW_NS)
  }
}

fn decay(level: f32, dt_ns: u64) -> f32 {
  level * (-(dt_ns as f64) / DECAY_NS).exp() as f32
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn level_holds_peak_then_decays() {
    let m = Meter::default();
    m.update(0.8, 1_000_000_000);
    assert!((m.level(1_000_000_000) - 0.8).abs() < 1e-6);
    assert!(m.level(1_300_000_000) < 0.8 * 0.4);
    assert!(m.level(3_000_000_000) < 0.01);
  }

  #[test]
  fn smaller_peak_does_not_lower_level() {
    let m = Meter::default();
    m.update(0.5, 0);
    m.update(0.1, 1_000);
    assert!(m.level(1_000) > 0.49);
  }

  #[test]
  fn active_requires_recent_sample_above_threshold() {
    let m = Meter::default();
    assert!(!m.active(0));
    m.update(0.001, 1_000_000_000);
    assert!(!m.active(1_000_000_000));
    m.update(0.01, 2_000_000_000);
    assert!(m.active(2_000_000_000));
    assert!(m.active(7_000_000_000));
    assert!(!m.active(7_000_000_001));
  }
}
