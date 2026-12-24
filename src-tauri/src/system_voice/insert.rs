#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::sync::Mutex;
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
mod mac;

#[derive(Clone, Debug, PartialEq)]
pub enum InsertError {
  NotTrusted,
  SecureInput,
  FrontmostChanged,
  Blocked,
  ModifiersHeld,
  TooLong,
  Pasteboard(String),
  Event(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrontApp {
  pub pid: i32,
  pub bundle_id: String,
  pub app_name: String,
}

pub(crate) const MAX_CHARS: usize = 8000;
const MODIFIER_WAIT: Duration = Duration::from_millis(600);
const PASTE_MIN: Duration = Duration::from_millis(180);
const PASTE_MAX: Duration = Duration::from_millis(400);
const PASTE_POLL: Duration = Duration::from_millis(50);
const UNDO_WINDOW: Duration = Duration::from_secs(10);
const SNAPSHOT_BUDGET: usize = 8 * 1024 * 1024;

pub(crate) type PasteItems = Vec<Vec<(String, Vec<u8>)>>;

pub(crate) trait Board {
  type Snap;
  fn snapshot(&mut self) -> Result<Self::Snap, String>;
  fn write_transient(&mut self, text: &str) -> Result<i64, String>;
  fn change_count(&self) -> i64;
  fn restore(&mut self, snap: &Self::Snap);
}

pub(crate) trait Keys {
  fn wait_modifiers_clear(&mut self, timeout: Duration) -> bool;
  fn post_cmd_v(&mut self) -> Result<(), String>;
  fn post_ax_paste(&mut self, _pid: i32) -> Result<(), String> {
    Err("AX paste unsupported".to_owned())
  }
  fn post_return(&mut self) -> Result<(), String>;
  fn post_cmd_z(&mut self) -> Result<(), String>;
}

pub(crate) trait System {
  fn trusted(&self) -> bool;
  fn secure_input(&self) -> bool;
  fn frontmost(&self) -> Option<FrontApp>;
  fn sleep(&mut self, d: Duration);
}

#[derive(Default)]
pub(crate) struct UndoTracker(Mutex<Option<(Instant, i32)>>);

impl UndoTracker {
  fn record(&self, pid: i32, at: Instant) {
    *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some((at, pid));
  }

  fn take_if_valid(&self, pid: i32, now: Instant) -> bool {
    let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
    match *slot {
      Some((at, p)) if p == pid && now.saturating_duration_since(at) <= UNDO_WINDOW => {
        *slot = None;
        true
      }
      _ => false,
    }
  }
}

pub(crate) fn is_promised_type(t: &str) -> bool {
  let l = t.to_ascii_lowercase();
  l.contains("promise") || l.contains("filepromise")
}

pub(crate) struct SizeBudget {
  left: usize,
}

impl SizeBudget {
  pub(crate) fn new() -> Self {
    Self { left: SNAPSHOT_BUDGET }
  }

  pub(crate) fn take(&mut self, len: usize) -> bool {
    if len > self.left {
      return false;
    }
    self.left -= len;
    true
  }
}

pub(crate) fn is_chromium_app(front: &FrontApp) -> bool {
  let bid = front.bundle_id.trim().to_ascii_lowercase();
  let name = front.app_name.trim().to_ascii_lowercase();
  matches!(
    bid.as_str(),
    "com.google.chrome"
      | "company.thebrowser.browser"
      | "com.brave.browser"
      | "com.microsoft.edgemac"
      | "org.chromium.chromium"
      | "com.vivaldi.vivaldi"
      | "company.thebrowser.dia"
  ) || matches!(
    name.as_str(),
    "google chrome" | "arc" | "brave browser" | "microsoft edge" | "chromium" | "vivaldi" | "dia"
  )
}

pub(crate) fn parse_input_source_lang(value: &str) -> Option<String> {
  let lower = value.trim().to_ascii_lowercase();
  if lower.is_empty() {
    return None;
  }
  if lower == "ru"
    || lower.starts_with("ru-")
    || lower.starts_with("ru_")
    || lower.contains("russian")
    || lower.contains("cyrillic")
  {
    return Some("ru".to_owned());
  }
  if lower == "en"
    || lower.starts_with("en-")
    || lower.starts_with("en_")
    || lower.contains(".us")
    || lower.contains(".abc")
    || lower.contains("british")
    || lower.contains("english")
  {
    return Some("en".to_owned());
  }
  None
}

fn check_front(system: &impl System, expect_pid: i32, blocked: &[String]) -> Result<FrontApp, InsertError> {
  if !system.trusted() {
    return Err(InsertError::NotTrusted);
  }
  if system.secure_input() {
    return Err(InsertError::SecureInput);
  }
  let front = system.frontmost().ok_or(InsertError::FrontmostChanged)?;
  if front.pid != expect_pid {
    return Err(InsertError::FrontmostChanged);
  }
  if blocked.iter().any(|b| b == &front.bundle_id) {
    return Err(InsertError::Blocked);
  }
  Ok(front)
}

struct RestoreGuard<'a, B: Board> {
  board: &'a mut B,
  snap: B::Snap,
  expected: i64,
}

impl<B: Board> Drop for RestoreGuard<'_, B> {
  fn drop(&mut self) {
    if self.board.change_count() == self.expected {
      self.board.restore(&self.snap);
    }
  }
}

pub(crate) fn paste_with<B: Board>(
  board: &mut B,
  keys: &mut impl Keys,
  system: &mut impl System,
  tracker: &UndoTracker,
  text: &str,
  expect_pid: i32,
  blocked: &[String],
) -> Result<(), InsertError> {
  let front = check_front(system, expect_pid, blocked)?;
  if text.chars().count() > MAX_CHARS {
    return Err(InsertError::TooLong);
  }
  let snap = board.snapshot().map_err(InsertError::Pasteboard)?;
  let expected = match board.write_transient(text) {
    Ok(c) => c,
    Err(e) => {
      board.restore(&snap);
      return Err(InsertError::Pasteboard(e));
    }
  };
  let _guard = RestoreGuard { board, snap, expected };
  if !keys.wait_modifiers_clear(MODIFIER_WAIT) {
    return Err(InsertError::ModifiersHeld);
  }
  if let Err(err) = keys.post_cmd_v() {
    if is_chromium_app(&front) {
      keys.post_ax_paste(expect_pid).map_err(InsertError::Event)?;
    } else {
      return Err(InsertError::Event(err));
    }
  }
  tracker.record(expect_pid, Instant::now());
  system.sleep(PASTE_MIN);
  let mut waited = PASTE_MIN;
  while waited < PASTE_MAX && system.frontmost().map(|f| f.pid) != Some(expect_pid) {
    system.sleep(PASTE_POLL);
    waited += PASTE_POLL;
  }
  Ok(())
}

pub(crate) fn enter_with(keys: &mut impl Keys, system: &impl System, expect_pid: i32, blocked: &[String]) -> Result<(), InsertError> {
  check_front(system, expect_pid, blocked)?;
  if !keys.wait_modifiers_clear(MODIFIER_WAIT) {
    return Err(InsertError::ModifiersHeld);
  }
  keys.post_return().map_err(InsertError::Event)
}

pub(crate) fn undo_with(
  keys: &mut impl Keys,
  system: &impl System,
  tracker: &UndoTracker,
  expect_pid: i32,
  now: Instant,
) -> Result<(), InsertError> {
  check_front(system, expect_pid, &[])?;
  if !tracker.take_if_valid(expect_pid, now) {
    return Err(InsertError::FrontmostChanged);
  }
  if !keys.wait_modifiers_clear(MODIFIER_WAIT) {
    return Err(InsertError::ModifiersHeld);
  }
  keys.post_cmd_z().map_err(InsertError::Event)
}

#[cfg(target_os = "macos")]
pub use mac::{
  accessibility_trusted, active_browser_url, current_keyboard_layout_lang, frontmost, paste_text, press_enter, request_accessibility,
  selected_text, undo_paste, v_key_code,
};

#[cfg(test)]
mod tests {
  use super::*;
  use std::cell::RefCell;
  use std::rc::Rc;

  struct State {
    log: Vec<String>,
    count: i64,
    trusted: bool,
    secure: bool,
    front: Option<FrontApp>,
    modifiers_clear: bool,
    steal_clipboard_on_post: bool,
    write_fails: bool,
    cmd_v_fails: bool,
    ax_paste_ok: bool,
  }

  type Shared = Rc<RefCell<State>>;

  fn shared() -> Shared {
    Rc::new(RefCell::new(State {
      log: vec![],
      count: 10,
      trusted: true,
      secure: false,
      front: Some(FrontApp {
        pid: 42,
        bundle_id: "com.example.app".into(),
        app_name: "Example".into(),
      }),
      modifiers_clear: true,
      steal_clipboard_on_post: false,
      write_fails: false,
      cmd_v_fails: false,
      ax_paste_ok: true,
    }))
  }

  struct FakeBoard(Shared);
  struct FakeKeys(Shared);
  struct FakeSystem(Shared);

  impl Board for FakeBoard {
    type Snap = ();
    fn snapshot(&mut self) -> Result<(), String> {
      self.0.borrow_mut().log.push("snapshot".into());
      Ok(())
    }
    fn write_transient(&mut self, text: &str) -> Result<i64, String> {
      let mut s = self.0.borrow_mut();
      s.log.push(format!("write:{text}"));
      s.count += 1;
      if s.write_fails {
        return Err("boom".into());
      }
      Ok(s.count)
    }
    fn change_count(&self) -> i64 {
      self.0.borrow().count
    }
    fn restore(&mut self, _: &()) {
      self.0.borrow_mut().log.push("restore".into());
    }
  }

  impl Keys for FakeKeys {
    fn wait_modifiers_clear(&mut self, _: Duration) -> bool {
      let mut s = self.0.borrow_mut();
      s.log.push("wait_modifiers".into());
      s.modifiers_clear
    }
    fn post_cmd_v(&mut self) -> Result<(), String> {
      let mut s = self.0.borrow_mut();
      s.log.push("cmd_v".into());
      if s.cmd_v_fails {
        return Err("cg event failed".into());
      }
      if s.steal_clipboard_on_post {
        s.count += 1;
      }
      Ok(())
    }
    fn post_ax_paste(&mut self, pid: i32) -> Result<(), String> {
      let mut s = self.0.borrow_mut();
      s.log.push(format!("ax_paste:{pid}"));
      if s.ax_paste_ok {
        Ok(())
      } else {
        Err("ax paste failed".into())
      }
    }
    fn post_return(&mut self) -> Result<(), String> {
      self.0.borrow_mut().log.push("return".into());
      Ok(())
    }
    fn post_cmd_z(&mut self) -> Result<(), String> {
      self.0.borrow_mut().log.push("cmd_z".into());
      Ok(())
    }
  }

  impl System for FakeSystem {
    fn trusted(&self) -> bool {
      self.0.borrow().trusted
    }
    fn secure_input(&self) -> bool {
      self.0.borrow().secure
    }
    fn frontmost(&self) -> Option<FrontApp> {
      self.0.borrow().front.clone()
    }
    fn sleep(&mut self, d: Duration) {
      self.0.borrow_mut().log.push(format!("sleep:{}", d.as_millis()));
    }
  }

  fn run_paste(s: &Shared, text: &str, pid: i32, blocked: &[String]) -> (Result<(), InsertError>, UndoTracker) {
    let tracker = UndoTracker::default();
    let r = paste_with(
      &mut FakeBoard(s.clone()),
      &mut FakeKeys(s.clone()),
      &mut FakeSystem(s.clone()),
      &tracker,
      text,
      pid,
      blocked,
    );
    (r, tracker)
  }

  fn pos(log: &[String], item: &str) -> usize {
    log
      .iter()
      .position(|l| l == item)
      .unwrap_or_else(|| panic!("{item} missing in {log:?}"))
  }

  #[test]
  fn guards_leave_clipboard_and_keys_untouched() {
    type Setup = Box<dyn Fn(&Shared)>;
    let cases: Vec<(Setup, InsertError, &str, i32)> = vec![
      (Box::new(|s| s.borrow_mut().trusted = false), InsertError::NotTrusted, "hi", 42),
      (Box::new(|s| s.borrow_mut().secure = true), InsertError::SecureInput, "hi", 42),
      (Box::new(|_| {}), InsertError::FrontmostChanged, "hi", 7),
      (Box::new(|s| s.borrow_mut().front = None), InsertError::FrontmostChanged, "hi", 42),
    ];
    for (setup, expected, text, pid) in cases {
      let s = shared();
      setup(&s);
      let (r, _) = run_paste(&s, text, pid, &[]);
      assert_eq!(r, Err(expected));
      assert!(s.borrow().log.is_empty(), "{:?}", s.borrow().log);
    }

    let s = shared();
    let (r, _) = run_paste(&s, "hi", 42, &["com.example.app".to_string()]);
    assert_eq!(r, Err(InsertError::Blocked));
    assert!(s.borrow().log.is_empty());

    let s = shared();
    let long = "a".repeat(8001);
    let (r, _) = run_paste(&s, &long, 42, &[]);
    assert_eq!(r, Err(InsertError::TooLong));
    assert!(s.borrow().log.is_empty());

    let s = shared();
    let exact = "a".repeat(8000);
    assert_eq!(run_paste(&s, &exact, 42, &[]).0, Ok(()));
  }

  #[test]
  fn guard_order_trust_before_secure_before_front() {
    let s = shared();
    {
      let mut st = s.borrow_mut();
      st.trusted = false;
      st.secure = true;
    }
    assert_eq!(run_paste(&s, "x", 1, &[]).0, Err(InsertError::NotTrusted));
    s.borrow_mut().trusted = true;
    assert_eq!(run_paste(&s, "x", 1, &[]).0, Err(InsertError::SecureInput));
  }

  #[test]
  fn paste_restores_after_key_post() {
    let s = shared();
    let (r, _) = run_paste(&s, "hello", 42, &[]);
    assert_eq!(r, Ok(()));
    let log = s.borrow().log.clone();
    assert!(pos(&log, "snapshot") < pos(&log, "write:hello"));
    assert!(pos(&log, "write:hello") < pos(&log, "wait_modifiers"));
    assert!(pos(&log, "wait_modifiers") < pos(&log, "cmd_v"));
    assert!(pos(&log, "cmd_v") < pos(&log, "sleep:180"));
    assert!(pos(&log, "sleep:180") < pos(&log, "restore"));
    assert_eq!(log.iter().filter(|l| *l == "restore").count(), 1);
  }

  #[test]
  fn chromium_falls_back_to_ax_paste_when_cmd_v_fails() {
    let s = shared();
    s.borrow_mut().front = Some(FrontApp {
      pid: 42,
      bundle_id: "com.google.Chrome".into(),
      app_name: "Google Chrome".into(),
    });
    s.borrow_mut().cmd_v_fails = true;
    let (r, _) = run_paste(&s, "hello", 42, &[]);
    assert_eq!(r, Ok(()));
    let log = s.borrow().log.clone();
    assert!(pos(&log, "cmd_v") < pos(&log, "ax_paste:42"));
    assert!(pos(&log, "ax_paste:42") < pos(&log, "sleep:180"));
    assert!(pos(&log, "sleep:180") < pos(&log, "restore"));

    let non_chromium = shared();
    non_chromium.borrow_mut().cmd_v_fails = true;
    let (r2, _) = run_paste(&non_chromium, "hello", 42, &[]);
    assert_eq!(r2, Err(InsertError::Event("cg event failed".into())));
    assert!(!non_chromium.borrow().log.iter().any(|l| l.starts_with("ax_paste:")));
  }

  #[test]
  fn parse_input_source_lang_detects_ru_en_and_unknown() {
    assert_eq!(parse_input_source_lang("ru").as_deref(), Some("ru"));
    assert_eq!(parse_input_source_lang("ru-RU").as_deref(), Some("ru"));
    assert_eq!(parse_input_source_lang("com.apple.keylayout.Russian").as_deref(), Some("ru"));
    assert_eq!(parse_input_source_lang("en-US").as_deref(), Some("en"));
    assert_eq!(parse_input_source_lang("com.apple.keylayout.ABC").as_deref(), Some("en"));
    assert_eq!(parse_input_source_lang("ja"), None);
    assert_eq!(parse_input_source_lang(""), None);
  }

  #[test]
  fn foreign_clipboard_change_is_not_overwritten() {
    let s = shared();
    s.borrow_mut().steal_clipboard_on_post = true;
    let (r, _) = run_paste(&s, "hello", 42, &[]);
    assert_eq!(r, Ok(()));
    assert!(!s.borrow().log.iter().any(|l| l == "restore"));
  }

  #[test]
  fn modifiers_held_posts_nothing_and_restores() {
    let s = shared();
    s.borrow_mut().modifiers_clear = false;
    let (r, _) = run_paste(&s, "hello", 42, &[]);
    assert_eq!(r, Err(InsertError::ModifiersHeld));
    let log = s.borrow().log.clone();
    assert!(!log.iter().any(|l| l == "cmd_v"));
    assert!(pos(&log, "write:hello") < pos(&log, "restore"));
  }

  #[test]
  fn write_failure_restores_snapshot() {
    let s = shared();
    s.borrow_mut().write_fails = true;
    let (r, _) = run_paste(&s, "hello", 42, &[]);
    assert_eq!(r, Err(InsertError::Pasteboard("boom".into())));
    let log = s.borrow().log.clone();
    assert!(!log.iter().any(|l| l == "cmd_v"));
    assert!(pos(&log, "write:hello") < pos(&log, "restore"));
  }

  #[test]
  fn paste_waits_longer_while_target_not_frontmost() {
    struct Flaky(Shared, u32);
    impl System for Flaky {
      fn trusted(&self) -> bool {
        true
      }
      fn secure_input(&self) -> bool {
        false
      }
      fn frontmost(&self) -> Option<FrontApp> {
        let pid = if self.0.borrow().log.iter().any(|l| l == "cmd_v") && self.1 < 2 {
          1
        } else {
          42
        };
        Some(FrontApp {
          pid,
          bundle_id: "x".into(),
          app_name: "X".into(),
        })
      }
      fn sleep(&mut self, d: Duration) {
        self.1 += 1;
        self.0.borrow_mut().log.push(format!("sleep:{}", d.as_millis()));
      }
    }
    let s = shared();
    let tracker = UndoTracker::default();
    let mut sys = Flaky(s.clone(), 0);
    paste_with(
      &mut FakeBoard(s.clone()),
      &mut FakeKeys(s.clone()),
      &mut sys,
      &tracker,
      "x",
      42,
      &[],
    )
    .unwrap();
    let log = s.borrow().log.clone();
    assert!(log.iter().any(|l| l == "sleep:50"));
    assert!(pos(&log, "sleep:50") < pos(&log, "restore"));
  }

  #[test]
  fn enter_guards_and_never_touches_pasteboard() {
    let s = shared();
    s.borrow_mut().trusted = false;
    let r = enter_with(&mut FakeKeys(s.clone()), &FakeSystem(s.clone()), 42, &[]);
    assert_eq!(r, Err(InsertError::NotTrusted));

    s.borrow_mut().trusted = true;
    s.borrow_mut().secure = true;
    assert_eq!(
      enter_with(&mut FakeKeys(s.clone()), &FakeSystem(s.clone()), 42, &[]),
      Err(InsertError::SecureInput)
    );
    s.borrow_mut().secure = false;
    assert_eq!(
      enter_with(&mut FakeKeys(s.clone()), &FakeSystem(s.clone()), 5, &[]),
      Err(InsertError::FrontmostChanged)
    );
    assert_eq!(
      enter_with(&mut FakeKeys(s.clone()), &FakeSystem(s.clone()), 42, &["com.example.app".into()]),
      Err(InsertError::Blocked)
    );
    assert!(s.borrow().log.is_empty());

    s.borrow_mut().modifiers_clear = false;
    assert_eq!(
      enter_with(&mut FakeKeys(s.clone()), &FakeSystem(s.clone()), 42, &[]),
      Err(InsertError::ModifiersHeld)
    );
    assert!(!s.borrow().log.iter().any(|l| l == "return"));

    s.borrow_mut().modifiers_clear = true;
    enter_with(&mut FakeKeys(s.clone()), &FakeSystem(s.clone()), 42, &[]).unwrap();
    let log = s.borrow().log.clone();
    assert_eq!(log.iter().filter(|l| *l == "return").count(), 1);
    assert!(!log.iter().any(|l| l == "snapshot" || l.starts_with("write:")));
  }

  #[test]
  fn undo_only_within_window_for_same_pid_and_once() {
    let s = shared();
    let (r, tracker) = run_paste(&s, "hi", 42, &[]);
    r.unwrap();
    let t0 = Instant::now();
    let undo = |pid: i32, now: Instant| undo_with(&mut FakeKeys(s.clone()), &FakeSystem(s.clone()), &tracker, pid, now);
    assert_eq!(undo(7, t0), Err(InsertError::FrontmostChanged));
    assert_eq!(undo(42, t0 + Duration::from_secs(11)), Err(InsertError::FrontmostChanged));
    assert_eq!(undo(42, t0), Ok(()));
    assert_eq!(undo(42, t0), Err(InsertError::FrontmostChanged));
    assert_eq!(s.borrow().log.iter().filter(|l| *l == "cmd_z").count(), 1);
  }

  #[test]
  fn undo_without_paste_is_refused() {
    let s = shared();
    let tracker = UndoTracker::default();
    let r = undo_with(&mut FakeKeys(s.clone()), &FakeSystem(s.clone()), &tracker, 42, Instant::now());
    assert_eq!(r, Err(InsertError::FrontmostChanged));
    assert!(s.borrow().log.is_empty());
  }

  #[test]
  fn promised_types_and_budget() {
    assert!(is_promised_type("com.apple.pasteboard.promised-file-url"));
    assert!(is_promised_type("Apple files promise pasteboard type"));
    assert!(is_promised_type("com.apple.NSFilePromiseItemMetaData"));
    assert!(!is_promised_type("public.utf8-plain-text"));
    let mut b = SizeBudget::new();
    assert!(b.take(5 * 1024 * 1024));
    assert!(!b.take(4 * 1024 * 1024));
    assert!(b.take(3 * 1024 * 1024));
  }
}
