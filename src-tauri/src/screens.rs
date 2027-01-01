use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde_json::json;
use tauri::{AppHandle, Emitter, EventTarget, Manager, Runtime, Webview, WebviewWindow, Window};

use crate::terminal::require_label;

pub fn main_window<R: Runtime>(app: &AppHandle<R>) -> Option<Window<R>> {
  app.get_window("main")
}

pub enum Surface<R: Runtime> {
  Standalone(WebviewWindow<R>),
}

pub fn find<R: Runtime>(app: &AppHandle<R>, label: &str) -> Option<Surface<R>> {
  app.get_webview_window(label).map(Surface::Standalone)
}

impl<R: Runtime> Surface<R> {
  pub fn is_visible(&self) -> bool {
    match self {
      Self::Standalone(w) => w.is_visible().unwrap_or(false),
    }
  }

  pub fn is_minimized(&self) -> bool {
    match self {
      Self::Standalone(w) => w.is_minimized().unwrap_or(false),
    }
  }

  pub fn reveal(&self) {
    match self {
      Self::Standalone(w) => {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
      }
    }
  }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Screen {
  Tasks,
  Pages,
  Manager,
  Decisions,
  Outbox,
  Terminal,
}

impl Screen {
  fn parse(name: &str) -> Option<Self> {
    match name {
      "tasks" => Some(Self::Tasks),
      "pages" => Some(Self::Pages),
      "manager" => Some(Self::Manager),
      "decisions" => Some(Self::Decisions),
      "outbox" => Some(Self::Outbox),
      "terminal" => Some(Self::Terminal),
      _ => None,
    }
  }

  #[cfg_attr(target_os = "macos", allow(dead_code))]
  fn has_window(self) -> bool {
    !matches!(self, Self::Tasks | Self::Pages)
  }

  fn name(self) -> &'static str {
    match self {
      Self::Tasks => "tasks",
      Self::Pages => "pages",
      Self::Manager => "manager",
      Self::Decisions => "decisions",
      Self::Outbox => "outbox",
      Self::Terminal => "terminal",
    }
  }

  #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
  fn window_label(self) -> Option<&'static str> {
    match self {
      Self::Manager => Some(crate::manager::LABEL),
      Self::Terminal => Some(crate::terminal::LABEL),
      #[cfg(unix)]
      Self::Decisions => Some(crate::decisions::LABEL),
      #[cfg(unix)]
      Self::Outbox => Some(crate::outbox::LABEL),
      _ => None,
    }
  }
}

#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const DOCKED: [Screen; 4] = [Screen::Manager, Screen::Decisions, Screen::Outbox, Screen::Terminal];
#[cfg(not(unix))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const DOCKED: [Screen; 2] = [Screen::Manager, Screen::Terminal];

const POPPED_FILE: &str = "popped-screens.json";

#[derive(Debug, Default, PartialEq, Eq, Clone)]
pub struct PoppedSet(Vec<Screen>);

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl PoppedSet {
  fn add(&mut self, screen: Screen) -> bool {
    if self.0.contains(&screen) {
      return false;
    }
    self.0.push(screen);
    true
  }

  fn remove(&mut self, screen: Screen) -> bool {
    let before = self.0.len();
    self.0.retain(|s| *s != screen);
    self.0.len() != before
  }

  fn contains(&self, screen: Screen) -> bool {
    self.0.contains(&screen)
  }

  fn names(&self) -> Vec<&'static str> {
    self.0.iter().map(|s| s.name()).collect()
  }

  fn to_json(&self) -> String {
    json!({ "screens": self.names() }).to_string()
  }

  fn from_json(text: &str) -> Self {
    let mut set = Self::default();
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else { return set };
    for name in value.get("screens").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_str()) {
      if let Some(screen) = Screen::parse(name).filter(|s| DOCKED.contains(s)) {
        set.add(screen);
      }
    }
    set
  }

  fn load(path: &Path) -> Self {
    std::fs::read_to_string(path).map(|text| Self::from_json(&text)).unwrap_or_default()
  }

  fn save(&self, path: &Path) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, self.to_json()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
  }
}

#[derive(Default)]
pub struct ScreensState {
  active: Mutex<Option<Screen>>,
  popped: Mutex<PoppedSet>,
  docking: Mutex<Vec<Screen>>,
  exiting: AtomicBool,
}

fn popped_path<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
  app.path().app_data_dir().ok().map(|d| d.join(POPPED_FILE))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn restore_popped<R: Runtime>(app: &AppHandle<R>) {
  if !cfg!(target_os = "macos") {
    return;
  }
  let (Some(state), Some(path)) = (app.try_state::<ScreensState>(), popped_path(app)) else { return };
  *state.popped.lock().unwrap_or_else(|e| e.into_inner()) = PoppedSet::load(&path);
}

fn popped_set<R: Runtime>(app: &AppHandle<R>) -> PoppedSet {
  app.try_state::<ScreensState>().map(|s| s.popped.lock().unwrap_or_else(|e| e.into_inner()).clone()).unwrap_or_default()
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn update_popped<R: Runtime>(app: &AppHandle<R>, change: impl FnOnce(&mut PoppedSet) -> bool) {
  let Some(state) = app.try_state::<ScreensState>() else { return };
  let snapshot = {
    let mut set = state.popped.lock().unwrap_or_else(|e| e.into_inner());
    if !change(&mut set) {
      return;
    }
    set.clone()
  };
  if let Some(path) = popped_path(app) {
    if let Some(dir) = path.parent() {
      let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = snapshot.save(&path) {
      log::error!("[screens] popped state not saved: {e}");
    }
  }
  let _ = app.emit_to(EventTarget::webview("main"), "screens://popped", json!({ "screens": snapshot.names() }));
}

fn active_screen<R: Runtime>(app: &AppHandle<R>) -> Option<Screen> {
  app.try_state::<ScreensState>().and_then(|s| *s.active.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn is_screen_visible<R: Runtime>(app: &AppHandle<R>, screen: Screen) -> bool {
  active_screen(app) == Some(screen)
    && main_window(app).is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
}

fn should_release(active: Option<Screen>) -> bool {
  active.is_some()
}

pub fn release_docked<R: Runtime>(app: &AppHandle<R>) {
  if !should_release(active_screen(app)) {
    return;
  }
  set_active(app, None);
}

fn set_active<R: Runtime>(app: &AppHandle<R>, screen: Option<Screen>) {
  if let Some(state) = app.try_state::<ScreensState>() {
    *state.active.lock().unwrap_or_else(|e| e.into_inner()) = screen;
  }
  let _ = app.emit_to(EventTarget::webview("main"), "screens://active", json!({ "screen": screen.map(Screen::name) }));
}

const TRACE_FILE: &str = "switch-trace.log";
const TRACE_MAX_BYTES: u64 = 256 * 1024;

fn trace<R: Runtime>(app: &AppHandle<R>, who: &str, event: &str) {
  use std::io::Write;
  let Ok(dir) = app.path().app_log_dir() else { return };
  let _ = std::fs::create_dir_all(&dir);
  let path = dir.join(TRACE_FILE);
  let oversized = std::fs::metadata(&path).map(|m| m.len() > TRACE_MAX_BYTES).unwrap_or(false);
  let mut options = std::fs::OpenOptions::new();
  options.create(true);
  if oversized {
    options.write(true).truncate(true);
  } else {
    options.append(true);
  }
  let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
  if let Ok(mut file) = options.open(path) {
    let _ = writeln!(file, "t={ms} {who} {event}");
  }
}

#[cfg(target_os = "macos")]
fn show_embedded_in_main<R: Runtime>(app: &AppHandle<R>, screen: Screen, card: Option<&str>) {
  trace(app, "rust", &format!("show_embedded_in_main {} begin", screen.name()));
  let Some(label) = screen.window_label() else { return };
  if let Some(surface @ Surface::Standalone(_)) = find(app, label) {
    surface.reveal();
    if screen == Screen::Decisions {
      if let Some(id) = card {
        let _ = app.emit_to(label, "decisions://focus", json!({ "id": id }));
      }
    }
    return;
  }
  if popped_set(app).contains(screen) {
    open_standalone(app, screen, card);
    if matches!(find(app, label), Some(Surface::Standalone(_))) {
      return;
    }
    update_popped(app, |set| set.remove(screen));
  }
  let Some(main) = main_window(app) else {
    open_standalone(app, screen, card);
    return;
  };
  if !main.is_visible().unwrap_or(false) || main.is_minimized().unwrap_or(false) {
    crate::tray::show_main_keep_docked(app);
  }
  set_active(app, Some(screen));
  if let Some(webview) = app.get_webview("main") {
    let _ = webview.set_focus();
  }
  if screen == Screen::Decisions {
    if let Some(id) = card {
      let _ = app.emit_to(EventTarget::webview("main"), "decisions://focus", json!({ "id": id }));
    }
  }
}

fn open_standalone<R: Runtime>(app: &AppHandle<R>, screen: Screen, card: Option<&str>) {
  match screen {
    Screen::Manager => crate::manager::open_window(app),
    #[cfg(unix)]
    Screen::Decisions => crate::decisions::open_window_at(app, card),
    #[cfg(unix)]
    Screen::Outbox => crate::outbox::open_window(app),
    Screen::Terminal => crate::terminal::open_window(app),
    _ => {}
  }
  #[cfg(not(unix))]
  let _ = card;
}

pub fn show<R: Runtime>(app: &AppHandle<R>, screen: Screen) {
  show_at(app, screen, None);
}

#[cfg(not(target_os = "macos"))]
static STANDALONE_OPEN: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn show_at<R: Runtime>(app: &AppHandle<R>, screen: Screen, card: Option<&str>) {
  #[cfg(target_os = "macos")]
  match screen {
    Screen::Tasks | Screen::Pages => set_active(app, None),
    Screen::Manager | Screen::Decisions | Screen::Outbox | Screen::Terminal => show_embedded_in_main(app, screen, card),
  }
  #[cfg(not(target_os = "macos"))]
  {
    if screen.has_window() {
      let app = app.clone();
      let card = card.map(str::to_owned);
      std::thread::spawn(move || {
        let _serial = STANDALONE_OPEN.lock().unwrap_or_else(|e| e.into_inner());
        open_standalone(&app, screen, card.as_deref());
      });
    }
    set_active(app, None);
  }
}

#[tauri::command]
pub fn screen_show<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, screen: String) -> Result<(), String> {
  require_label(webview.label(), "main")?;
  let screen = Screen::parse(&screen).ok_or_else(|| format!("unknown screen: {screen}"))?;
  #[cfg(not(unix))]
  if matches!(screen, Screen::Decisions | Screen::Outbox) {
    return Err(format!("{} is not available on this platform", screen.name()));
  }
  show(&app, screen);
  Ok(())
}

fn dockable(name: &str) -> Result<Screen, String> {
  let screen = Screen::parse(name).ok_or_else(|| format!("unknown screen: {name}"))?;
  if DOCKED.contains(&screen) {
    Ok(screen)
  } else {
    Err(format!("{name} cannot be popped out"))
  }
}

#[cfg(target_os = "macos")]
fn pop_out<R: Runtime>(app: &AppHandle<R>, screen: Screen) -> Result<(), String> {
  let label = screen.window_label().ok_or_else(|| "not supported".to_owned())?;
  if let Some(surface @ Surface::Standalone(_)) = find(app, label) {
    update_popped(app, |set| set.add(screen));
    surface.reveal();
    return Ok(());
  }
  open_standalone(app, screen, None);
  if !matches!(find(app, label), Some(Surface::Standalone(_))) {
    return Err(format!("{} window failed to open", screen.name()));
  }
  update_popped(app, |set| set.add(screen));
  Ok(())
}

#[cfg(not(target_os = "macos"))]
fn pop_out<R: Runtime>(_app: &AppHandle<R>, _screen: Screen) -> Result<(), String> {
  Err("not supported".to_owned())
}

#[cfg(target_os = "macos")]
fn dock_back<R: Runtime>(app: &AppHandle<R>, screen: Screen) -> Result<(), String> {
  let label = screen.window_label().ok_or_else(|| "not supported".to_owned())?;
  let Some(window) = app.get_webview_window(label) else { return Err("not a standalone window".to_owned()) };
  if let Some(state) = app.try_state::<ScreensState>() {
    let mut docking = state.docking.lock().unwrap_or_else(|e| e.into_inner());
    if !docking.contains(&screen) {
      docking.push(screen);
    }
  }
  window.destroy().map_err(|e| {
    if let Some(state) = app.try_state::<ScreensState>() {
      state.docking.lock().unwrap_or_else(|e| e.into_inner()).retain(|s| *s != screen);
    }
    e.to_string()
  })
}

#[cfg(not(target_os = "macos"))]
fn dock_back<R: Runtime>(_app: &AppHandle<R>, _screen: Screen) -> Result<(), String> {
  Err("not supported".to_owned())
}

pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &tauri::WindowEvent) {
  if !cfg!(target_os = "macos") {
    return;
  }
  if !matches!(event, tauri::WindowEvent::Destroyed) {
    return;
  }
  let Some(screen) = Screen::parse(window.label()).filter(|s| DOCKED.contains(s)) else { return };
  let app = window.app_handle();
  let Some(state) = app.try_state::<ScreensState>() else { return };
  if state.exiting.load(Ordering::SeqCst) {
    return;
  }
  update_popped(app, |set| set.remove(screen));
  let redock = {
    let mut docking = state.docking.lock().unwrap_or_else(|e| e.into_inner());
    let before = docking.len();
    docking.retain(|s| *s != screen);
    docking.len() != before
  };
  if redock {
    show(app, screen);
  }
}

pub fn mark_exiting<R: Runtime>(app: &AppHandle<R>) {
  if let Some(state) = app.try_state::<ScreensState>() {
    state.exiting.store(true, Ordering::SeqCst);
  }
}

#[tauri::command]
pub fn screen_pop_out<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, screen: String) -> Result<(), String> {
  require_label(webview.label(), "main")?;
  pop_out(&app, dockable(&screen)?)
}

fn can_dock_back(webview_label: &str, window_label: &str, screen: Screen) -> bool {
  webview_label == "main" || (webview_label == screen.name() && window_label == screen.name())
}

#[tauri::command]
pub fn screen_dock_back<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, screen: String) -> Result<(), String> {
  let screen = dockable(&screen)?;
  if !can_dock_back(webview.label(), webview.window().label(), screen) {
    return Err("not authorized".to_owned());
  }
  dock_back(&app, screen)
}

#[tauri::command]
pub fn screens_popped<R: Runtime>(webview: Webview<R>, app: AppHandle<R>) -> Result<Vec<&'static str>, String> {
  require_label(webview.label(), "main")?;
  Ok(popped_set(&app).names())
}

#[tauri::command]
pub fn screens_active<R: Runtime>(webview: Webview<R>, app: AppHandle<R>) -> Result<Option<&'static str>, String> {
  require_label(webview.label(), "main")?;
  Ok(active_screen(&app).map(Screen::name))
}

#[tauri::command]
pub fn screens_trace<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, event: String) {
  let event: String = event.chars().filter(|c| c.is_ascii_alphanumeric() || " =_-".contains(*c)).take(48).collect();
  trace(&app, webview.label(), &event);
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_the_main_window_screens_have_no_window() {
    assert!(!Screen::Tasks.has_window());
    assert!(!Screen::Pages.has_window());
    assert!(Screen::Manager.has_window());
    assert!(Screen::Decisions.has_window());
    assert!(Screen::Outbox.has_window());
    assert!(Screen::Terminal.has_window());
  }

  #[test]
  fn maps_every_screen() {
    assert_eq!(Screen::parse("tasks"), Some(Screen::Tasks));
    assert_eq!(Screen::parse("pages"), Some(Screen::Pages));
    assert_eq!(Screen::parse("manager"), Some(Screen::Manager));
    assert_eq!(Screen::parse("decisions"), Some(Screen::Decisions));
    assert_eq!(Screen::parse("outbox"), Some(Screen::Outbox));
    assert_eq!(Screen::parse("terminal"), Some(Screen::Terminal));
  }

  #[test]
  fn can_dock_back_from_main_or_matching_standalone_window_only() {
    assert!(can_dock_back("main", "main", Screen::Decisions));
    assert!(can_dock_back("main", "main", Screen::Manager));
    assert!(can_dock_back("main", "main", Screen::Terminal));
    assert!(can_dock_back("decisions", "decisions", Screen::Decisions));
    assert!(can_dock_back("outbox", "outbox", Screen::Outbox));
    assert!(can_dock_back("manager", "manager", Screen::Manager));
    assert!(can_dock_back("terminal", "terminal", Screen::Terminal));
    assert!(!can_dock_back("outbox", "main", Screen::Outbox));
    assert!(!can_dock_back("decisions", "decisions", Screen::Outbox));
    assert!(!can_dock_back("plugin-foo", "plugin-foo", Screen::Decisions));
  }

  #[test]
  fn rejects_anything_else() {
    assert_eq!(Screen::parse("Tasks"), None);
    assert_eq!(Screen::parse(""), None);
  }

  #[test]
  fn popped_set_dedupes_and_removes() {
    let mut set = PoppedSet::default();
    assert!(set.add(Screen::Manager));
    assert!(!set.add(Screen::Manager));
    assert!(set.add(Screen::Terminal));
    assert!(set.contains(Screen::Manager));
    assert_eq!(set.names(), ["manager", "terminal"]);
    assert!(set.remove(Screen::Manager));
    assert!(!set.remove(Screen::Manager));
    assert!(!set.contains(Screen::Manager));
    assert_eq!(set.names(), ["terminal"]);
  }

  #[test]
  fn popped_set_round_trips_through_json() {
    let mut set = PoppedSet::default();
    set.add(Screen::Manager);
    set.add(Screen::Terminal);
    assert_eq!(PoppedSet::from_json(&set.to_json()), set);
    assert_eq!(PoppedSet::from_json(&PoppedSet::default().to_json()), PoppedSet::default());
  }

  #[test]
  fn popped_set_ignores_unknown_and_non_dockable_names() {
    let set = PoppedSet::from_json(r#"{"screens":["manager","tasks","pages","nope",7,"manager","terminal"]}"#);
    assert_eq!(set.names(), ["manager", "terminal"]);
  }

  #[test]
  fn popped_set_from_corrupt_or_missing_input_is_empty() {
    for text in ["", "not json", "[]", r#"{"screens":"manager"}"#, r#"{"other":1}"#] {
      assert_eq!(PoppedSet::from_json(text), PoppedSet::default(), "{text}");
    }
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(PoppedSet::load(&dir.path().join("missing.json")), PoppedSet::default());
    std::fs::write(dir.path().join("bad.json"), "{{{").unwrap();
    assert_eq!(PoppedSet::load(&dir.path().join("bad.json")), PoppedSet::default());
  }

  #[test]
  fn popped_set_saves_atomically_and_loads_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(POPPED_FILE);
    let mut set = PoppedSet::default();
    set.add(Screen::Manager);
    set.save(&path).unwrap();
    assert_eq!(PoppedSet::load(&path), set);
    assert!(!path.with_extension("json.tmp").exists());
    set.remove(Screen::Manager);
    set.save(&path).unwrap();
    assert_eq!(PoppedSet::load(&path), PoppedSet::default());
  }

  #[test]
  fn only_docked_screens_can_pop_out() {
    for name in ["manager", "terminal"] {
      assert!(dockable(name).is_ok(), "{name}");
    }
    #[cfg(unix)]
    for name in ["decisions", "outbox"] {
      assert!(dockable(name).is_ok(), "{name}");
    }
    for name in ["tasks", "pages", "nope", ""] {
      assert!(dockable(name).is_err(), "{name}");
    }
  }

  #[test]
  fn showing_main_releases_docked_pages_only_when_one_is_active() {
    assert!(!should_release(None));
    for screen in DOCKED {
      assert!(should_release(Some(screen)));
    }
  }

  #[test]
  fn no_screen_uses_add_child_webviews() {
    let src = include_str!("screens.rs").split("#[cfg(test)]").next().unwrap();
    assert!(!src.contains("add_child"), "screens.rs must not create child webviews");
  }

  #[test]
  fn window_labels_are_unique() {
    let labels: Vec<_> = DOCKED.iter().filter_map(|s| s.window_label()).collect();
    assert_eq!(labels.len(), DOCKED.len());
    for (i, a) in labels.iter().enumerate() {
      assert!(!labels[i + 1..].contains(a), "{a}");
    }
  }

  #[test]
  fn screen_names_round_trip() {
    for screen in [Screen::Tasks, Screen::Pages, Screen::Manager, Screen::Decisions, Screen::Outbox, Screen::Terminal] {
      assert_eq!(Screen::parse(screen.name()), Some(screen));
    }
  }

  fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
      let path = entry.unwrap().path();
      if path.is_dir() {
        rust_files(&path, out);
      } else if path.extension().is_some_and(|e| e == "rs") {
        out.push(path);
      }
    }
  }

  #[test]
  fn docked_surfaces_never_take_a_webview_window_argument() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![src.join("manager/mod.rs"), src.join("manager/open_in_app.rs"), src.join("manager/secret_drop.rs"), src.join("outbox/mod.rs")];
    rust_files(&src.join("decisions"), &mut files);
    for file in files {
      let text = std::fs::read_to_string(&file).unwrap();
      assert!(!text.contains("WebviewWindow<R>"), "{}", file.display());
    }
  }
}
