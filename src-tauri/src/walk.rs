use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

use crate::tray::now_secs;

pub const TOGGLE_EVENT: &str = "walk://toggle";
pub const FORCE_OFF_EVENT: &str = "walk://force-off";
pub const SYSTEM_AWAY_EVENT: &str = "walk://system-away";
pub const TRAY_ITEM_ID: &str = "walk-toggle";
pub const TRAY_LABEL: &str = "Walk Mode";
pub const TOOLTIP_ACTIVE: &str = "TMGR - Walk Mode is listening";

const POLL_SECS: u64 = 2;
const SLEEP_GAP_SECS: i64 = 20;
const TOGGLE_TOKEN_TTL: Duration = Duration::from_secs(5);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AwayReason {
  Sleep,
  Lock,
}

impl AwayReason {
  fn as_str(self) -> &'static str {
    match self {
      AwayReason::Sleep => "sleep",
      AwayReason::Lock => "lock",
    }
  }
}

#[derive(Debug, Default)]
pub struct WalkAwayTracker {
  active: bool,
  last_poll: Option<i64>,
  away: bool,
}

impl WalkAwayTracker {
  pub fn set_active(&mut self, active: bool) {
    self.active = active;
    self.last_poll = None;
    self.away = false;
  }

  pub fn tick(&mut self, now_secs: i64, locked: bool) -> Option<AwayReason> {
    if !self.active {
      return None;
    }
    let previous = self.last_poll.replace(now_secs);
    let slept = previous.is_some_and(|p| now_secs - p > SLEEP_GAP_SECS);
    let reason = if slept {
      Some(AwayReason::Sleep)
    } else if locked {
      Some(AwayReason::Lock)
    } else {
      None
    };
    match reason {
      Some(r) if !self.away => {
        self.away = true;
        Some(r)
      }
      Some(_) => None,
      None => {
        self.away = false;
        None
      }
    }
  }
}

#[derive(Default)]
struct Inner {
  active: bool,
  last_heartbeat: Option<Instant>,
}

#[derive(Default)]
pub struct WalkState {
  inner: Mutex<Inner>,
  changed: Condvar,
  toggle_requested: Mutex<Option<Instant>>,
}

impl WalkState {
  fn lock(&self) -> MutexGuard<'_, Inner> {
    self.inner.lock().unwrap_or_else(|e| e.into_inner())
  }

  pub fn is_active(&self) -> bool {
    self.lock().active
  }

  fn set_active(&self, active: bool, now: Instant) -> bool {
    let mut inner = self.lock();
    let changed = inner.active != active;
    inner.active = active;
    inner.last_heartbeat = active.then_some(now);
    drop(inner);
    self.changed.notify_all();
    changed
  }

  fn beat(&self, now: Instant) -> bool {
    let mut inner = self.lock();
    if inner.active {
      inner.last_heartbeat = Some(now);
    }
    inner.active
  }

  fn heartbeat_expired(&self, now: Instant) -> bool {
    let inner = self.lock();
    inner.active && inner.last_heartbeat.is_none_or(|t| now.saturating_duration_since(t) > HEARTBEAT_TIMEOUT)
  }

  fn wait_until_active(&self) {
    let mut inner = self.lock();
    while !inner.active {
      inner = self.changed.wait(inner).unwrap_or_else(|e| e.into_inner());
    }
  }
}

fn force_off<R: Runtime>(app: &AppHandle<R>, event: &str, payload: serde_json::Value) {
  let state = app.state::<WalkState>();
  if !state.set_active(false, Instant::now()) {
    return;
  }
  crate::tray::set_walk_look(app, false);
  log::info!("[walk] forced off: {event} {payload}");
  let _ = app.emit_to(crate::manager::LABEL, event, payload.clone());
  let _ = app.emit_to("main", event, payload);
}

pub fn on_manager_destroyed<R: Runtime>(app: &AppHandle<R>) {
  force_off(app, FORCE_OFF_EVENT, json!({ "reason": "window-closed" }));
}

pub fn emit_toggle<R: Runtime>(app: &AppHandle<R>) {
  let state = app.state::<WalkState>();
  if state.is_active() {
    force_off(app, FORCE_OFF_EVENT, json!({ "reason": "tray" }));
    return;
  }
  *state.toggle_requested.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
  let existed = crate::screens::find(app, crate::manager::LABEL).is_some() || crate::screens::main_window(app).is_some();
  crate::screens::show(app, crate::screens::Screen::Manager);
  if existed {
    let _ = app.emit_to(crate::manager::LABEL, TOGGLE_EVENT, ());
    let _ = app.emit_to("main", TOGGLE_EVENT, ());
    return;
  }
  let app = app.clone();
  std::thread::spawn(move || {
    std::thread::sleep(Duration::from_millis(2000));
    let _ = app.emit_to(crate::manager::LABEL, TOGGLE_EVENT, ());
    let _ = app.emit_to("main", TOGGLE_EVENT, ());
    std::thread::sleep(TOGGLE_TOKEN_TTL);
    app.state::<WalkState>().toggle_requested.lock().unwrap_or_else(|e| e.into_inner()).take();
  });
}

pub fn start<R: Runtime>(app: &AppHandle<R>) {
  let app = app.clone();
  std::thread::spawn(move || {
    let mut tracker = WalkAwayTracker::default();
    loop {
      app.state::<WalkState>().wait_until_active();
      tracker.set_active(true);
      while app.state::<WalkState>().is_active() {
        std::thread::sleep(Duration::from_secs(POLL_SECS));
        let state = app.state::<WalkState>();
        if !state.is_active() {
          break;
        }
        if (crate::screens::find(&app, crate::manager::LABEL).is_none() && crate::screens::main_window(&app).is_none()) || state.heartbeat_expired(Instant::now()) {
          force_off(&app, FORCE_OFF_EVENT, json!({ "reason": "heartbeat" }));
          break;
        }
        if let Some(reason) = tracker.tick(now_secs(), screen_locked()) {
          force_off(&app, SYSTEM_AWAY_EVENT, json!({ "reason": reason.as_str() }));
          break;
        }
      }
      tracker.set_active(false);
    }
  });
}

#[cfg(target_os = "macos")]
fn screen_locked() -> bool {
  use core_foundation::base::{CFType, TCFType};
  use core_foundation::boolean::CFBoolean;
  use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
  use core_foundation::string::CFString;

  #[link(name = "CoreGraphics", kind = "framework")]
  extern "C" {
    fn CGSessionCopyCurrentDictionary() -> CFDictionaryRef;
  }

  // SAFETY: the call returns a retained dictionary or null; ownership passes to the wrapper (create rule).
  let raw = unsafe { CGSessionCopyCurrentDictionary() };
  if raw.is_null() {
    return true;
  }
  let dict: CFDictionary<CFString, CFType> = unsafe { CFDictionary::wrap_under_create_rule(raw) };
  let flag = |key: &'static str| {
    dict
      .find(CFString::from_static_string(key))
      .and_then(|value| value.downcast::<CFBoolean>())
      .map(bool::from)
  };
  flag("CGSSessionScreenIsLocked").unwrap_or(false) || flag("kCGSSessionOnConsoleKey") == Some(false)
}

#[cfg(not(target_os = "macos"))]
fn screen_locked() -> bool {
  false
}

#[tauri::command]
pub fn walk_mode_indicator<R: Runtime>(app: AppHandle<R>, state: State<'_, WalkState>, active: bool) -> Result<(), String> {
  if active {
    if !cfg!(target_os = "macos") {
      return Err("Walk Mode needs screen lock detection, available on macOS only".to_owned());
    }
    state.set_active(true, Instant::now());
    if !crate::tray::set_walk_look(&app, true) {
      state.set_active(false, Instant::now());
      crate::tray::set_walk_look(&app, false);
      return Err("tray indicator unavailable".to_owned());
    }
    return Ok(());
  }
  state.set_active(false, Instant::now());
  crate::tray::set_walk_look(&app, false);
  Ok(())
}

#[tauri::command]
pub fn walk_mode_heartbeat(state: State<'_, WalkState>) -> bool {
  state.beat(Instant::now())
}

#[tauri::command]
pub fn walk_take_toggle(state: State<'_, WalkState>) -> bool {
  let requested = state.toggle_requested.lock().unwrap_or_else(|e| e.into_inner()).take();
  requested.is_some_and(|at| at.elapsed() <= TOGGLE_TOKEN_TTL)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn active_tracker() -> WalkAwayTracker {
    let mut t = WalkAwayTracker::default();
    t.set_active(true);
    t
  }

  #[test]
  fn regular_polls_produce_nothing() {
    let mut t = active_tracker();
    for i in 0..10 {
      assert_eq!(t.tick(1000 + i * 2, false), None);
    }
  }

  #[test]
  fn wall_clock_gap_means_sleep() {
    let mut t = active_tracker();
    assert_eq!(t.tick(1000, false), None);
    assert_eq!(t.tick(1002, false), None);
    assert_eq!(t.tick(1100, false), Some(AwayReason::Sleep));
  }

  #[test]
  fn gap_of_exactly_the_threshold_is_not_sleep() {
    let mut t = active_tracker();
    t.tick(1000, false);
    assert_eq!(t.tick(1020, false), None);
  }

  #[test]
  fn lock_fires_once_per_episode() {
    let mut t = active_tracker();
    assert_eq!(t.tick(1000, false), None);
    assert_eq!(t.tick(1002, true), Some(AwayReason::Lock));
    assert_eq!(t.tick(1004, true), None);
    assert_eq!(t.tick(1006, false), None);
    assert_eq!(t.tick(1008, true), Some(AwayReason::Lock));
  }

  #[test]
  fn inactive_tracker_never_fires() {
    let mut t = WalkAwayTracker::default();
    assert_eq!(t.tick(1000, true), None);
    assert_eq!(t.tick(5000, true), None);
    t.set_active(true);
    t.set_active(false);
    assert_eq!(t.tick(9000, true), None);
  }

  #[test]
  fn reactivation_forgets_old_gap() {
    let mut t = active_tracker();
    t.tick(1000, false);
    t.set_active(false);
    t.set_active(true);
    assert_eq!(t.tick(9000, false), None);
  }

  #[test]
  fn state_heartbeat_expiry() {
    let s = WalkState::default();
    let t0 = Instant::now();
    assert!(!s.heartbeat_expired(t0));
    assert!(s.set_active(true, t0));
    assert!(!s.set_active(true, t0));
    assert!(!s.heartbeat_expired(t0 + Duration::from_secs(19)));
    assert!(s.heartbeat_expired(t0 + Duration::from_secs(21)));
    s.beat(t0 + Duration::from_secs(20));
    assert!(!s.heartbeat_expired(t0 + Duration::from_secs(21)));
    assert!(s.set_active(false, t0));
    assert!(!s.heartbeat_expired(t0 + Duration::from_secs(100)));
  }
}
