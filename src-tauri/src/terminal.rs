use std::sync::Mutex;

use serde_json::json;
use tauri::ipc::Channel;
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::{AppHandle, Emitter, Manager, Runtime, State, Webview, WebviewUrl, WebviewWindowBuilder, Window, WindowEvent};
use tauri_plugin_opener::OpenerExt;

use crate::runner::commands::{is_page_url, validate_link};
use crate::runner::pump::TermFrame;
use crate::runner::sanitize;
use crate::runner::shell::{self, ShellAttach, ShellCaps, ShellSession};
use crate::runner::Runner;

pub const LABEL: &str = "terminal";
pub const TRAY_ID: &str = "terminal";
pub const TITLE: &str = "Terminal";
const NEW_SHELL_EVENT: &str = "terminal:new-shell";
const PAGE: &str = "/terminal.html";
const MAX_CWD: usize = 4096;
const REMOTE_UNAVAILABLE: &str = "Remote terminals are not available yet";
const NOT_ALLOWED: &str = "not allowed";

pub fn require_label(label: &str, allowed: &str) -> Result<(), String> {
  if label == allowed {
    Ok(())
  } else {
    Err(NOT_ALLOWED.to_owned())
  }
}

fn local_only(machine: &Option<String>) -> Result<(), String> {
  if machine.is_some() {
    Err(REMOTE_UNAVAILABLE.to_owned())
  } else {
    Ok(())
  }
}

pub fn is_terminal_page(url: &url::Url, dev: Option<&url::Url>) -> bool {
  is_page_url(url, dev, PAGE)
}

fn emit_new_shell<R: Runtime>(app: &AppHandle<R>, cwd: &str) {
  let _ = app.emit_to(LABEL, NEW_SHELL_EVENT, json!({ "cwd": cwd }));
}

#[derive(Default)]
pub struct PendingCwd(Mutex<Option<String>>);

impl PendingCwd {
  fn put(&self, cwd: String) {
    *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(cwd);
  }

  fn take(&self) -> Option<String> {
    self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
  }
}

pub fn open_window<R: Runtime>(app: &AppHandle<R>, cwd: Option<String>) {
  let cwd = cwd.map(|c| sanitize::text(&c, MAX_CWD)).filter(|c| !c.is_empty());
  if let Some(window) = app.get_webview_window(LABEL) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    if let Some(cwd) = cwd {
      emit_new_shell(app, &cwd);
    }
    return;
  }
  if let (Some(cwd), Some(pending)) = (cwd, app.try_state::<PendingCwd>()) {
    pending.put(cwd);
  }
  let dev = app.config().build.dev_url.clone().filter(|_| cfg!(debug_assertions));
  let builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("terminal.html".into()))
    .title(TITLE)
    .inner_size(1100.0, 700.0)
    .min_inner_size(520.0, 320.0)
    .resizable(true)
    .disable_drag_drop_handler()
    .background_throttling(BackgroundThrottlingPolicy::Disabled)
    .center()
    .on_navigation(move |url| is_terminal_page(url, dev.as_ref()))
    .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny);
  #[cfg(target_os = "macos")]
  let builder = builder.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
  match builder.build() {
    Ok(window) => {
      let _ = window.show();
      let _ = window.set_focus();
    }
    Err(e) => log::error!("[terminal] window failed: {e}"),
  }
}

pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
  if matches!(event, WindowEvent::Destroyed) && window.label() == LABEL {
    if let Some(runner) = window.try_state::<Runner>() {
      runner.shell_window_destroyed(LABEL);
    }
  }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
  tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn terminal_show<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, cwd: Option<String>) -> Result<(), String> {
  require_label(webview.label(), "main")?;
  open_window(&app, cwd);
  Ok(())
}

#[tauri::command]
pub fn shell_take_pending_cwd<R: Runtime>(webview: Webview<R>, pending: State<'_, PendingCwd>) -> Result<Option<String>, String> {
  require_label(webview.label(), LABEL)?;
  Ok(pending.take())
}

#[tauri::command]
pub async fn shell_caps<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, machine: Option<String>) -> Result<ShellCaps, String> {
  require_label(webview.label(), LABEL)?;
  local_only(&machine)?;
  let runner = runner.inner().clone();
  blocking(move || Ok(runner.shell_caps())).await
}

#[tauri::command]
pub async fn shell_list<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, machine: Option<String>) -> Result<Vec<ShellSession>, String> {
  require_label(webview.label(), LABEL)?;
  local_only(&machine)?;
  let runner = runner.inner().clone();
  blocking(move || runner.shell_list()).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn shell_create<R: Runtime>(
  webview: Webview<R>,
  app: AppHandle<R>,
  runner: State<'_, Runner>,
  machine: Option<String>,
  cwd: String,
  command: Option<String>,
  name: Option<String>,
  cols: u32,
  rows: u32,
) -> Result<ShellSession, String> {
  require_label(webview.label(), LABEL)?;
  local_only(&machine)?;
  let runner = runner.inner().clone();
  let home = app.path().home_dir().ok();
  blocking(move || {
    let params = shell::create_params(&cwd, command.as_deref(), name.as_deref(), (cols, rows), home.as_deref())?;
    runner.shell_create(&params)
  })
  .await
}

#[tauri::command]
pub async fn shell_attach<R: Runtime>(
  webview: Webview<R>,
  runner: State<'_, Runner>,
  machine: Option<String>,
  session: String,
  cols: u32,
  rows: u32,
  on_frame: Channel<TermFrame>,
) -> Result<ShellAttach, String> {
  require_label(webview.label(), LABEL)?;
  local_only(&machine)?;
  let runner = runner.inner().clone();
  let label = webview.label().to_owned();
  blocking(move || runner.shell_attach(&label, &session, cols, rows, move |f| on_frame.send(f).is_ok())).await
}

#[tauri::command]
pub async fn shell_input<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, handle: String, data: String) -> Result<(), String> {
  require_label(webview.label(), LABEL)?;
  let (runner, label) = (runner.inner().clone(), webview.label().to_owned());
  blocking(move || runner.shell_input(&label, &handle, &data)).await
}

#[tauri::command]
pub async fn shell_resize<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, handle: String, cols: u32, rows: u32) -> Result<(), String> {
  require_label(webview.label(), LABEL)?;
  let (runner, label) = (runner.inner().clone(), webview.label().to_owned());
  blocking(move || runner.shell_resize(&label, &handle, cols, rows)).await
}

#[tauri::command]
pub async fn shell_scroll<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, handle: String, offset: u32) -> Result<(), String> {
  require_label(webview.label(), LABEL)?;
  let (runner, label) = (runner.inner().clone(), webview.label().to_owned());
  blocking(move || runner.shell_scroll(&label, &handle, offset)).await
}

#[tauri::command]
pub async fn shell_ack<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, handle: String, seq: u64) -> Result<(), String> {
  require_label(webview.label(), LABEL)?;
  runner.shell_ack(webview.label(), &handle, seq)
}

#[tauri::command]
pub fn shell_detach<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, handle: String) -> Result<(), String> {
  require_label(webview.label(), LABEL)?;
  runner.shell_detach(webview.label(), &handle);
  Ok(())
}

#[tauri::command]
pub async fn shell_kill<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, machine: Option<String>, session: String, force: Option<bool>) -> Result<(), String> {
  require_label(webview.label(), LABEL)?;
  local_only(&machine)?;
  let runner = runner.inner().clone();
  blocking(move || runner.shell_kill(&session, force.unwrap_or(false))).await
}

#[tauri::command]
pub async fn shell_open_link<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, url: String) -> Result<(), String> {
  require_label(webview.label(), LABEL)?;
  let url = validate_link(&url)?;
  app.opener().open_url(url.as_str(), None::<&str>).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_the_named_webview_passes_the_label_check() {
    assert!(require_label("terminal", LABEL).is_ok());
    for bad in ["main", "runner-s_abcdefghij", "terminal2", "Terminal", "", "terminal ", "outbox"] {
      assert_eq!(require_label(bad, LABEL).unwrap_err(), "not allowed", "{bad}");
    }
    assert!(require_label("main", "main").is_ok());
    assert!(require_label("terminal", "main").is_err());
  }

  #[test]
  fn only_the_terminal_capability_grants_shell_commands() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    for entry in std::fs::read_dir(&dir).unwrap() {
      let path = entry.unwrap().path();
      let cap: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
      let perms: Vec<String> = cap["permissions"].as_array().unwrap().iter().filter_map(|p| p.as_str().map(str::to_owned)).collect();
      let windows: Vec<&str> = cap["windows"].as_array().map(|w| w.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
      let name = path.file_name().unwrap().to_string_lossy().into_owned();
      if name == "terminal.json" {
        assert_eq!(windows, ["terminal"]);
        for p in &perms {
          assert!(p.starts_with("allow-shell-") || p.starts_with("core:event:") || p.starts_with("core:window:"), "{p}");
        }
      } else {
        assert!(!perms.iter().any(|p| p.starts_with("allow-shell-")), "{name}");
        assert!(!windows.iter().any(|w| *w == "terminal" || *w == "*"), "{name}");
        if perms.iter().any(|p| p == "allow-terminal-show") {
          assert_eq!(windows, ["main"], "{name}");
        }
      }
    }
  }

  #[test]
  fn remote_machines_are_refused() {
    assert!(local_only(&None).is_ok());
    assert_eq!(local_only(&Some("m1".into())).unwrap_err(), "Remote terminals are not available yet");
  }

  #[test]
  fn terminal_window_stays_on_its_page() {
    for ok in ["tauri://localhost/terminal.html", "http://tauri.localhost/terminal.html", "https://tauri.localhost/terminal.html"] {
      assert!(is_terminal_page(&url::Url::parse(ok).unwrap(), None), "{ok}");
    }
    let page = url::Url::parse("http://localhost:5191/terminal.html").unwrap();
    let dev = url::Url::parse("http://localhost:5191/").unwrap();
    assert!(is_terminal_page(&page, Some(&dev)));
    assert!(!is_terminal_page(&page, None));
    assert!(!is_terminal_page(&page, Some(&url::Url::parse("http://localhost:5173/").unwrap())));
    for bad in [
      "tauri://localhost/index.html",
      "tauri://localhost/runner-terminal.html",
      "http://localhost:5173/",
      "http://localhost/terminal.html",
      "https://localhost:5173/terminal.html",
      "http://tauri.localhost:8080/terminal.html",
      "http://user@tauri.localhost/terminal.html",
      "https://example.com/terminal.html",
      "http://tauri.localhost.evil.com/terminal.html",
      "blob:http://tauri.localhost/terminal.html",
      "data:text/html,x",
      "about:blank",
    ] {
      assert!(!is_terminal_page(&url::Url::parse(bad).unwrap(), Some(&dev)), "{bad}");
    }
  }
}
