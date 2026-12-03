use std::collections::VecDeque;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceState {
  Idle,
  Listening,
  Transcribing,
  Executing,
  Paused,
  Error,
}

impl VoiceState {
  pub fn code(self) -> &'static str {
    match self {
      VoiceState::Idle => "idle",
      VoiceState::Listening => "listening",
      VoiceState::Transcribing => "transcribing",
      VoiceState::Executing => "executing",
      VoiceState::Paused => "paused",
      VoiceState::Error => "error",
    }
  }
}

#[derive(Debug)]
pub struct Machine {
  state: VoiceState,
  last_error: Option<String>,
  last_command: Option<String>,
}

impl Machine {
  pub fn new() -> Self {
    Self { state: VoiceState::Idle, last_error: None, last_command: None }
  }

  pub fn state(&self) -> VoiceState {
    self.state
  }

  pub fn last_error(&self) -> Option<&str> {
    self.last_error.as_deref()
  }

  pub fn last_command(&self) -> Option<&str> {
    self.last_command.as_deref()
  }

  fn go(&mut self, allowed: &[VoiceState], next: VoiceState) -> bool {
    if !allowed.contains(&self.state) {
      return false;
    }
    self.state = next;
    true
  }

  pub fn listen(&mut self) -> bool {
    let ok = self.go(&[VoiceState::Idle, VoiceState::Error], VoiceState::Listening);
    if ok {
      self.last_error = None;
    }
    ok
  }

  pub fn transcribe(&mut self) -> bool {
    self.go(&[VoiceState::Listening], VoiceState::Transcribing)
  }

  pub fn execute(&mut self) -> bool {
    self.go(&[VoiceState::Transcribing], VoiceState::Executing)
  }

  pub fn finish(&mut self, command: Option<String>) -> bool {
    let ok = self.go(&[VoiceState::Listening, VoiceState::Transcribing, VoiceState::Executing], VoiceState::Idle);
    if ok && command.is_some() {
      self.last_command = command;
    }
    ok
  }

  pub fn fail(&mut self, reason: String) -> bool {
    let ok = self.go(&[VoiceState::Idle, VoiceState::Listening, VoiceState::Transcribing, VoiceState::Executing, VoiceState::Error], VoiceState::Error);
    if ok {
      self.last_error = Some(reason);
    }
    ok
  }

  pub fn pause(&mut self) -> bool {
    let changed = self.state != VoiceState::Paused;
    self.state = VoiceState::Paused;
    changed
  }

  pub fn resume(&mut self) -> bool {
    self.go(&[VoiceState::Paused], VoiceState::Idle)
  }

  pub fn clear_error(&mut self) -> bool {
    if self.state == VoiceState::Error {
      self.state = VoiceState::Idle;
    }
    self.last_error.take().is_some()
  }
}

pub struct Shared {
  machine: Mutex<Machine>,
  notify: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
  pub fn new(notify: Box<dyn Fn() + Send + Sync>) -> Self {
    Self { machine: Mutex::new(Machine::new()), notify }
  }

  pub fn with<T>(&self, read: impl FnOnce(&Machine) -> T) -> T {
    read(&self.machine.lock().unwrap_or_else(|e| e.into_inner()))
  }

  pub fn apply(&self, change: impl FnOnce(&mut Machine) -> bool) -> bool {
    let changed = change(&mut self.machine.lock().unwrap_or_else(|e| e.into_inner()));
    if changed {
      (self.notify)();
    }
    changed
  }

  pub fn state(&self) -> VoiceState {
    self.with(Machine::state)
  }
}

pub const RATE_LIMIT: usize = 10;
const RATE_WINDOW_MS: u64 = 60_000;

#[derive(Default)]
pub struct RateLimiter {
  stamps: VecDeque<u64>,
}

impl RateLimiter {
  pub fn allow(&mut self, now_ms: u64) -> bool {
    while self.stamps.front().is_some_and(|&t| now_ms.saturating_sub(t) >= RATE_WINDOW_MS) {
      self.stamps.pop_front();
    }
    if self.stamps.len() >= RATE_LIMIT {
      return false;
    }
    self.stamps.push_back(now_ms);
    true
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn happy_path_walks_every_state_and_keeps_the_last_command() {
    let mut m = Machine::new();
    assert!(m.listen());
    assert_eq!(m.state(), VoiceState::Listening);
    assert!(m.transcribe());
    assert!(m.execute());
    assert!(m.finish(Some("open mail".into())));
    assert_eq!(m.state(), VoiceState::Idle);
    assert_eq!(m.last_command(), Some("open mail"));
  }

  #[test]
  fn transitions_out_of_order_are_refused() {
    let mut m = Machine::new();
    assert!(!m.transcribe());
    assert!(!m.execute());
    assert!(!m.finish(None));
    assert!(m.listen());
    assert!(!m.listen());
    assert!(!m.execute());
  }

  #[test]
  fn failure_keeps_the_reason_and_the_next_press_clears_it() {
    let mut m = Machine::new();
    assert!(m.listen());
    assert!(m.fail("no mic".into()));
    assert_eq!(m.state(), VoiceState::Error);
    assert_eq!(m.last_error(), Some("no mic"));
    assert!(m.listen());
    assert_eq!(m.last_error(), None);
  }

  #[test]
  fn pause_blocks_everything_until_resume() {
    let mut m = Machine::new();
    assert!(m.listen());
    assert!(m.pause());
    assert!(!m.transcribe());
    assert!(!m.fail("x".into()));
    assert!(!m.listen());
    assert!(!m.pause());
    assert!(m.resume());
    assert_eq!(m.state(), VoiceState::Idle);
    assert!(!m.resume());
  }

  #[test]
  fn clear_error_returns_to_idle() {
    let mut m = Machine::new();
    m.fail("boom".into());
    assert!(m.clear_error());
    assert_eq!(m.state(), VoiceState::Idle);
    assert!(!m.clear_error());
  }

  #[test]
  fn shared_notifies_only_on_change() {
    let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let c = count.clone();
    let shared = Shared::new(Box::new(move || {
      c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));
    assert!(shared.apply(Machine::listen));
    assert!(!shared.apply(Machine::listen));
    assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(shared.state(), VoiceState::Listening);
  }

  #[test]
  fn rate_limiter_allows_ten_per_minute_then_recovers() {
    let mut r = RateLimiter::default();
    for i in 0..10 {
      assert!(r.allow(i * 1000), "{i}");
    }
    assert!(!r.allow(10_000));
    assert!(!r.allow(59_999));
    assert!(r.allow(60_000));
    assert!(!r.allow(60_001));
  }
}
