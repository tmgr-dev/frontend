use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::json;
#[cfg(target_os = "macos")]
use tauri::{LogicalPosition, LogicalSize};
use tauri::{AppHandle, Emitter, EventTarget, Manager, Runtime, State, Webview, WebviewWindow, Window};

use crate::terminal::require_label;

pub fn main_window<R: Runtime>(app: &AppHandle<R>) -> Option<Window<R>> {
  app.get_window("main")
}

pub enum Surface<R: Runtime> {
  Docked(Webview<R>),
  Standalone(WebviewWindow<R>),
}

pub fn find<R: Runtime>(app: &AppHandle<R>, label: &str) -> Option<Surface<R>> {
  if let Some(window) = app.get_webview_window(label) {
    return Some(Surface::Standalone(window));
  }
  app.get_webview(label).map(Surface::Docked)
}

impl<R: Runtime> Surface<R> {
  pub fn is_visible(&self) -> bool {
    match self {
      Self::Docked(w) => w.window().is_visible().unwrap_or(false) && active_screen(w.app_handle()).and_then(Screen::child_label) == Some(w.label()),
      Self::Standalone(w) => w.is_visible().unwrap_or(false),
    }
  }

  pub fn is_minimized(&self) -> bool {
    match self {
      Self::Docked(w) => w.window().is_minimized().unwrap_or(false),
      Self::Standalone(w) => w.is_minimized().unwrap_or(false),
    }
  }

  pub fn reveal(&self) {
    match self {
      Self::Docked(w) => {
        let window = w.window();
        let _ = window.unminimize();
        let _ = window.show();
        let _ = w.set_focus();
      }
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

  #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
  fn child_label(self) -> Option<&'static str> {
    match self {
      Self::Manager => Some(crate::manager::LABEL),
      Self::Terminal => Some(crate::terminal::LABEL),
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

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const FALLBACK_BACKGROUND: (u8, u8, u8) = (17, 24, 39);

const DEFAULT_RAIL: f64 = 72.0;
const DEFAULT_TITLEBAR: f64 = 40.0;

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

const SUSPEND_TIMEOUT: Duration = Duration::from_secs(120);

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn should_restore(since: Instant, now: Instant) -> bool {
  now.saturating_duration_since(since) >= SUSPEND_TIMEOUT
}

#[derive(Debug, Default)]
struct Suspension(Option<(Screen, Instant)>);

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Suspension {
  fn begin(&mut self, screen: Screen, now: Instant) -> bool {
    if self.0.is_some() {
      return false;
    }
    self.0 = Some((screen, now));
    true
  }

  fn is_active(&self) -> bool {
    self.0.is_some()
  }

  fn take(&mut self) -> Option<Screen> {
    self.0.take().map(|(screen, _)| screen)
  }

  fn take_if_expired(&mut self, now: Instant) -> Option<Screen> {
    match self.0 {
      Some((_, since)) if should_restore(since, now) => self.take(),
      _ => None,
    }
  }
}

pub struct ScreensState {
  insets: Mutex<(f64, f64)>,
  active: Mutex<Option<Screen>>,
  popped: Mutex<PoppedSet>,
  docking: Mutex<Vec<Screen>>,
  #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
  suspension: Mutex<Suspension>,
  exiting: AtomicBool,
  #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
  background: Mutex<Option<(u8, u8, u8)>>,
}

impl Default for ScreensState {
  fn default() -> Self {
    Self {
      insets: Mutex::new((DEFAULT_RAIL, DEFAULT_TITLEBAR)),
      active: Mutex::new(None),
      popped: Mutex::new(PoppedSet::default()),
      docking: Mutex::new(Vec::new()),
      suspension: Mutex::new(Suspension::default()),
      exiting: AtomicBool::new(false),
      background: Mutex::new(None),
    }
  }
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

#[cfg(target_os = "macos")]
pub fn child_bounds(inner_w: f64, inner_h: f64, rail: f64, titlebar: f64) -> (f64, f64, f64, f64) {
  let x = rail.max(0.0);
  let y = titlebar.max(0.0);
  (x, y, (inner_w - x).max(0.0), (inner_h - y).max(0.0))
}

#[cfg(target_os = "macos")]
const THEME_BOOTSTRAP: &str = r#"(function(){try{var h=document.documentElement,b=localStorage.getItem('tmgr.screenBg'),d=localStorage.getItem('tmgr.screenDark');if(b){h.style.backgroundColor=b;}h.classList.toggle('dark',d===null?matchMedia('(prefers-color-scheme: dark)').matches:d==='1');}catch(e){}})();"#;

#[cfg(target_os = "macos")]
pub fn child_builder<R: Runtime>(label: &str, path: &str) -> tauri::WebviewBuilder<R> {
  let url = if path.contains('?') { format!("{path}&embedded=1") } else { format!("{path}?embedded=1") };
  tauri::WebviewBuilder::new(label, tauri::WebviewUrl::App(url.into()))
    .initialization_script("window.__TMGR_EMBEDDED__ = true;")
    .initialization_script(THEME_BOOTSTRAP)
    .background_throttling(tauri::utils::config::BackgroundThrottlingPolicy::Disabled)
}

fn active_screen<R: Runtime>(app: &AppHandle<R>) -> Option<Screen> {
  app.try_state::<ScreensState>().and_then(|s| *s.active.lock().unwrap_or_else(|e| e.into_inner()))
}

fn should_release(active: Option<Screen>) -> bool {
  active.is_some()
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn focus_target(active: Option<Screen>, suspended: bool) -> Option<&'static str> {
  if suspended {
    return None;
  }
  active.and_then(Screen::child_label)
}

pub fn focus_active_docked<R: Runtime>(app: &AppHandle<R>) {
  #[cfg(target_os = "macos")]
  {
    let Some(state) = app.try_state::<ScreensState>() else { return };
    let suspended = state.suspension.lock().unwrap_or_else(|e| e.into_inner()).is_active();
    if let Some(label) = focus_target(active_screen(app), suspended) {
      if let Some(webview) = app.get_webview(label) {
        let _ = webview.set_focus();
      }
    }
  }
  #[cfg(not(target_os = "macos"))]
  let _ = app;
}

pub fn release_docked<R: Runtime>(app: &AppHandle<R>) {
  if !should_release(active_screen(app)) {
    return;
  }
  #[cfg(target_os = "macos")]
  {
    clear_suspension(app);
    hide_docked_except(app, None);
  }
  set_active(app, None);
}

fn set_active<R: Runtime>(app: &AppHandle<R>, screen: Option<Screen>) {
  if let Some(state) = app.try_state::<ScreensState>() {
    *state.active.lock().unwrap_or_else(|e| e.into_inner()) = screen;
  }
  let _ = app.emit_to(EventTarget::webview("main"), "screens://active", json!({ "screen": screen.map(Screen::name) }));
}

#[cfg(target_os = "macos")]
fn current_bounds<R: Runtime>(app: &AppHandle<R>, main: &Window<R>) -> (f64, f64, f64, f64) {
  let (rail, titlebar) = app.try_state::<ScreensState>().map(|s| *s.insets.lock().unwrap_or_else(|e| e.into_inner())).unwrap_or((DEFAULT_RAIL, DEFAULT_TITLEBAR));
  let scale = main.scale_factor().unwrap_or(1.0);
  let (w, h) = main.inner_size().map(|s| (s.width as f64 / scale, s.height as f64 / scale)).unwrap_or((0.0, 0.0));
  child_bounds(w, h, rail, titlebar)
}

#[cfg(target_os = "macos")]
fn background_color<R: Runtime>(app: &AppHandle<R>) -> tauri::utils::config::Color {
  let (r, g, b) = app.try_state::<ScreensState>().and_then(|s| *s.background.lock().unwrap_or_else(|e| e.into_inner())).unwrap_or(FALLBACK_BACKGROUND);
  tauri::utils::config::Color(r, g, b, 255)
}

#[cfg(target_os = "macos")]
fn place<R: Runtime>(webview: &Webview<R>, (x, y, w, h): (f64, f64, f64, f64)) {
  let _ = webview.set_position(LogicalPosition::new(x, y));
  let _ = webview.set_size(LogicalSize::new(w, h));
}

pub fn relayout<R: Runtime>(app: &AppHandle<R>) {
  #[cfg(target_os = "macos")]
  if let Some(main) = main_window(app) {
    let bounds = current_bounds(app, &main);
    for label in DOCKED.iter().filter_map(|s| s.child_label()) {
      if let Some(webview) = app.get_webview(label) {
        place(&webview, bounds);
      }
    }
  }
  #[cfg(not(target_os = "macos"))]
  let _ = app;
}

#[cfg(target_os = "macos")]
fn hide_docked_except<R: Runtime>(app: &AppHandle<R>, keep: Option<Screen>) {
  for screen in DOCKED.iter().copied().filter(|s| Some(*s) != keep) {
    let Some(label) = screen.child_label() else { continue };
    if let Some(webview) = app.get_webview(label) {
      let _ = webview.hide();
    }
  }
}

#[cfg(target_os = "macos")]
fn clear_suspension<R: Runtime>(app: &AppHandle<R>) {
  if let Some(state) = app.try_state::<ScreensState>() {
    state.suspension.lock().unwrap_or_else(|e| e.into_inner()).take();
  }
}

#[cfg(target_os = "macos")]
fn reveal_suspended<R: Runtime>(app: &AppHandle<R>, screen: Screen) {
  if active_screen(app) != Some(screen) {
    return;
  }
  let Some(webview) = screen.child_label().and_then(|label| app.get_webview(label)) else { return };
  if let Some(main) = main_window(app) {
    place(&webview, current_bounds(app, &main));
  }
  let _ = webview.show();
}

#[cfg(target_os = "macos")]
fn resume_suspended<R: Runtime>(app: &AppHandle<R>) {
  let Some(state) = app.try_state::<ScreensState>() else { return };
  let taken = state.suspension.lock().unwrap_or_else(|e| e.into_inner()).take();
  if let Some(screen) = taken {
    reveal_suspended(app, screen);
  }
}

#[cfg(target_os = "macos")]
fn suspend_active<R: Runtime>(app: &AppHandle<R>) {
  let Some(state) = app.try_state::<ScreensState>() else { return };
  let Some(screen) = active_screen(app) else { return };
  let Some(webview) = screen.child_label().and_then(|label| app.get_webview(label)) else { return };
  let began = state.suspension.lock().unwrap_or_else(|e| e.into_inner()).begin(screen, Instant::now());
  if !began {
    return;
  }
  let _ = webview.hide();
  let app = app.clone();
  tauri::async_runtime::spawn(async move {
    tokio::time::sleep(SUSPEND_TIMEOUT).await;
    let Some(state) = app.try_state::<ScreensState>() else { return };
    let expired = state.suspension.lock().unwrap_or_else(|e| e.into_inner()).take_if_expired(Instant::now());
    if let Some(screen) = expired {
      let handle = app.clone();
      let _ = app.run_on_main_thread(move || reveal_suspended(&handle, screen));
    }
  });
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
  resume_suspended(app);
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
  clear_suspension(app);
  hide_docked_except(app, None);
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

#[cfg(target_os = "macos")]
fn show_docked<R: Runtime>(app: &AppHandle<R>, screen: Screen, card: Option<&str>) {
  trace(app, "rust", &format!("show_docked {} begin", screen.name()));
  resume_suspended(app);
  let Some(label) = screen.child_label() else { return };
  if let Some(surface @ Surface::Standalone(_)) = find(app, label) {
    surface.reveal();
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
  let bounds = current_bounds(app, &main);
  let webview = match app.get_webview(label) {
    Some(webview) => {
      place(&webview, bounds);
      trace(app, "rust", &format!("{label} placed (warm)"));
      webview
    }
    None => {
      let builder = match screen {
        Screen::Manager => crate::manager::docked_builder(app),
        Screen::Terminal => crate::terminal::docked_builder(app),
        _ => return,
      };
      match main.add_child(builder, LogicalPosition::new(bounds.0, bounds.1), LogicalSize::new(bounds.2, bounds.3)) {
        Ok(webview) => {
          trace(app, "rust", &format!("{label} add_child done (cold)"));
          webview
        }
        Err(e) => {
          log::error!("[screens] {label} child failed: {e}");
          open_standalone(app, screen, card);
          set_active(app, None);
          return;
        }
      }
    }
  };
  hide_docked_except(app, Some(screen));
  trace(app, "rust", &format!("{label} others hidden"));
  let _ = webview.show();
  trace(app, "rust", &format!("{label} shown"));
  let _ = webview.set_focus();
  trace(app, "rust", &format!("{label} focused"));
  set_active(app, Some(screen));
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
    Screen::Tasks | Screen::Pages => {
      clear_suspension(app);
      hide_docked_except(app, None);
      set_active(app, None);
    }
    Screen::Decisions | Screen::Outbox => show_embedded_in_main(app, screen, card),
    Screen::Manager | Screen::Terminal => show_docked(app, screen, card),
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
  resume_suspended(app);
  let label = screen.window_label().ok_or_else(|| "not supported".to_owned())?;
  match find(app, label) {
    Some(Surface::Docked(child)) => {
      child.close().map_err(|e| e.to_string())?;
      if screen == Screen::Terminal {
        crate::terminal::release_attachments(app);
      }
      if screen == Screen::Manager {
        crate::walk::on_manager_destroyed(app);
        if let Some(runner) = app.try_state::<crate::runner::Runner>() {
          runner.manager_window_destroyed();
        }
      }
      if active_screen(app) == Some(screen) {
        set_active(app, None);
      }
    }
    Some(surface @ Surface::Standalone(_)) => {
      update_popped(app, |set| set.add(screen));
      surface.reveal();
      return Ok(());
    }
    None => {}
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
  resume_suspended(app);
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

pub fn resume_on_main_load<R: Runtime>(app: &AppHandle<R>) {
  #[cfg(target_os = "macos")]
  resume_suspended(app);
  #[cfg(not(target_os = "macos"))]
  let _ = app;
}

pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &tauri::WindowEvent) {
  if !cfg!(target_os = "macos") {
    return;
  }
  #[cfg(target_os = "macos")]
  if window.label() == "main" {
    match event {
      tauri::WindowEvent::Focused(false) => resume_suspended(window.app_handle()),
      tauri::WindowEvent::Destroyed => clear_suspension(window.app_handle()),
      _ => {}
    }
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
pub fn screens_suspend<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, suspend: bool) -> Result<(), String> {
  require_label(webview.label(), "main")?;
  #[cfg(target_os = "macos")]
  if suspend {
    suspend_active(&app);
  } else {
    resume_suspended(&app);
  }
  #[cfg(not(target_os = "macos"))]
  let _ = (app, suspend);
  Ok(())
}

#[tauri::command]
pub fn screens_layout<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, state: State<'_, ScreensState>, rail_width: f64, titlebar_height: f64) -> Result<(), String> {
  require_label(webview.label(), "main")?;
  if !rail_width.is_finite() || !titlebar_height.is_finite() {
    return Err("insets must be finite numbers".to_owned());
  }
  *state.insets.lock().unwrap_or_else(|e| e.into_inner()) = (rail_width.max(0.0), titlebar_height.max(0.0));
  relayout(&app);
  Ok(())
}

#[tauri::command]
pub fn screens_trace<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, event: String) {
  let event: String = event.chars().filter(|c| c.is_ascii_alphanumeric() || " =_-".contains(*c)).take(48).collect();
  trace(&app, webview.label(), &event);
}

#[tauri::command]
pub fn screens_set_background<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, state: State<'_, ScreensState>, r: u8, g: u8, b: u8) -> Result<(), String> {
  require_label(webview.label(), "main")?;
  *state.background.lock().unwrap_or_else(|e| e.into_inner()) = Some((r, g, b));
  #[cfg(target_os = "macos")]
  {
    let color = background_color(&app);
    if let Some(main) = main_window(&app) {
      let _ = main.set_background_color(Some(color));
    }
  }
  #[cfg(not(target_os = "macos"))]
  let _ = app;
  Ok(())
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
    assert!(can_dock_back("decisions", "decisions", Screen::Decisions));
    assert!(can_dock_back("outbox", "outbox", Screen::Outbox));
    assert!(!can_dock_back("outbox", "main", Screen::Outbox));
    assert!(!can_dock_back("decisions", "decisions", Screen::Outbox));
    assert!(!can_dock_back("plugin-foo", "plugin-foo", Screen::Decisions));
  }

  #[test]
  fn rejects_anything_else() {
    assert_eq!(Screen::parse("Tasks"), None);
    assert_eq!(Screen::parse(""), None);
  }

  #[cfg(target_os = "macos")]
  #[test]
  fn child_fills_the_space_right_of_the_rail_and_below_the_titlebar() {
    assert_eq!(child_bounds(1280.0, 800.0, 72.0, 40.0), (72.0, 40.0, 1208.0, 760.0));
  }

  #[cfg(target_os = "macos")]
  #[test]
  fn child_bounds_never_go_negative() {
    assert_eq!(child_bounds(50.0, 20.0, 72.0, 40.0), (72.0, 40.0, 0.0, 0.0));
    assert_eq!(child_bounds(500.0, 500.0, -5.0, -1.0), (0.0, 0.0, 500.0, 500.0));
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
  fn focus_target_returns_child_label_only_when_active_and_not_suspended() {
    assert_eq!(focus_target(None, false), None);
    assert_eq!(focus_target(Some(Screen::Tasks), false), None);
    assert_eq!(focus_target(Some(Screen::Pages), false), None);
    assert_eq!(focus_target(Some(Screen::Decisions), false), None);
    assert_eq!(focus_target(Some(Screen::Outbox), false), None);
    for screen in [Screen::Manager, Screen::Terminal] {
      assert_eq!(focus_target(Some(screen), false), screen.child_label());
      assert_eq!(focus_target(Some(screen), true), None);
    }
  }

  #[test]
  fn only_manager_and_terminal_use_child_webviews() {
    assert_eq!(Screen::Manager.child_label(), Some("manager"));
    assert_eq!(Screen::Terminal.child_label(), Some("terminal"));
    for screen in [Screen::Tasks, Screen::Pages, Screen::Decisions, Screen::Outbox] {
      assert_eq!(screen.child_label(), None);
    }
    assert!(DOCKED.contains(&Screen::Terminal));
    assert!(should_release(Some(Screen::Terminal)));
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

  #[test]
  fn suspension_begins_once_and_resumes_once() {
    let now = Instant::now();
    let mut s = Suspension::default();
    assert_eq!(s.take(), None);
    assert!(s.begin(Screen::Manager, now));
    assert!(!s.begin(Screen::Manager, now));
    assert!(!s.begin(Screen::Terminal, now));
    assert_eq!(s.take(), Some(Screen::Manager));
    assert_eq!(s.take(), None);
    assert!(s.begin(Screen::Terminal, now));
  }

  #[test]
  fn a_cleared_suspension_has_nothing_to_restore() {
    let now = Instant::now();
    let mut s = Suspension::default();
    s.begin(Screen::Outbox, now);
    s.take();
    assert_eq!(s.take_if_expired(now + SUSPEND_TIMEOUT * 2), None);
  }

  #[test]
  fn restores_only_after_the_timeout() {
    let since = Instant::now();
    assert!(!should_restore(since, since));
    assert!(!should_restore(since, since + SUSPEND_TIMEOUT - Duration::from_millis(1)));
    assert!(should_restore(since, since + SUSPEND_TIMEOUT));
    assert!(should_restore(since, since + SUSPEND_TIMEOUT * 3));
  }

  #[test]
  fn a_stale_timer_does_not_restore_a_newer_suspension() {
    let first = Instant::now();
    let mut s = Suspension::default();
    s.begin(Screen::Manager, first);
    s.take();
    s.begin(Screen::Decisions, first + Duration::from_secs(100));
    assert_eq!(s.take_if_expired(first + SUSPEND_TIMEOUT), None);
    assert_eq!(s.take_if_expired(first + Duration::from_secs(100) + SUSPEND_TIMEOUT), Some(Screen::Decisions));
    assert_eq!(s.take(), None);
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
