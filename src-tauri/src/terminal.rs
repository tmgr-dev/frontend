use tauri::ipc::Channel;
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::{AppHandle, Emitter, EventTarget, Manager, Runtime, State, Webview, WebviewUrl, WebviewWindowBuilder, Window, WindowEvent};
use tauri_plugin_opener::OpenerExt;
use zeroize::Zeroizing;

use crate::runner::commands::{is_page_url, validate_link};
use crate::runner::pump::TermFrame;
use crate::runner::remote_shell::{RemoteCreate, RemoteShells, ShellMachine};
use crate::runner::shell::{self, ShellAttach, ShellCaps, ShellSession};
use crate::runner::Runner;

pub const LABEL: &str = "terminal";
pub const TRAY_ID: &str = "terminal";
pub const TITLE: &str = "Terminal";
const PAGE: &str = "/terminal.html";
const NOT_ALLOWED: &str = "not allowed";

pub fn require_label(label: &str, allowed: &str) -> Result<(), String> {
  if label == allowed {
    Ok(())
  } else {
    Err(NOT_ALLOWED.to_owned())
  }
}

pub fn require_terminal_webview(label: &str) -> Result<(), String> {
  if label == LABEL || label == "main" {
    Ok(())
  } else {
    Err(NOT_ALLOWED.to_owned())
  }
}

fn remote_target(machine: &Option<String>) -> Result<Option<String>, String> {
  match machine.as_deref() {
    None | Some("local") => Ok(None),
    Some(m) => Ok(Some(m.to_owned())),
  }
}

pub fn is_terminal_page(url: &url::Url, dev: Option<&url::Url>) -> bool {
  is_page_url(url, dev, PAGE)
}

pub fn open_window<R: Runtime>(app: &AppHandle<R>) {
  if let Some(window) = app.get_webview_window(LABEL) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    return;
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
  if matches!(event, WindowEvent::Destroyed) && (window.label() == LABEL || (cfg!(target_os = "macos") && window.label() == "main")) {
    release_attachments(window, window.label());
  }
}

pub fn release_attachments<M: Manager<R>, R: Runtime>(manager: &M, label: &str) {
  if let Some(remote) = manager.try_state::<RemoteShells>() {
    remote.window_destroyed(label);
  }
  if let Some(runner) = manager.try_state::<Runner>() {
    runner.shell_window_destroyed(label);
  }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
  tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

const MAX_TITLE: usize = 80;

fn is_invisible_format(c: char) -> bool {
  matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2028}' | '\u{2029}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}' | '\u{FEFF}' | '\u{00AD}')
}

pub(crate) fn sanitize_title(raw: &str) -> String {
  let cleaned: String = raw.chars().filter(|c| !c.is_control() && !is_invisible_format(*c)).collect();
  cleaned.trim().chars().take(MAX_TITLE).collect::<String>().trim_end().to_owned()
}

#[tauri::command]
pub fn terminal_set_title<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, title: String) -> Result<(), String> {
  require_terminal_webview(webview.label())?;
  app.emit_to(EventTarget::webview("main"), "screens://title", serde_json::json!({ "screen": "terminal", "title": sanitize_title(&title) })).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn terminal_show<R: Runtime>(webview: Webview<R>, app: AppHandle<R>) -> Result<(), String> {
  require_label(webview.label(), "main")?;
  crate::screens::show(&app, crate::screens::Screen::Terminal);
  Ok(())
}

#[tauri::command]
pub async fn shell_machines<R: Runtime>(webview: Webview<R>, remote: State<'_, RemoteShells>) -> Result<Vec<ShellMachine>, String> {
  require_terminal_webview(webview.label())?;
  let remote = remote.inner().clone();
  blocking(move || Ok(remote.machines())).await
}

#[tauri::command]
pub async fn shell_caps<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, remote: State<'_, RemoteShells>, machine: Option<String>) -> Result<ShellCaps, String> {
  require_terminal_webview(webview.label())?;
  if let Some(m) = remote_target(&machine)? {
    let remote = remote.inner().clone();
    return blocking(move || {
      remote.link_name(&m)?;
      Ok(ShellCaps { shell: true, program_status: true, remote_allowed: Some(true), reason: None })
    })
    .await;
  }
  let runner = runner.inner().clone();
  blocking(move || Ok(runner.shell_caps())).await
}

#[tauri::command]
pub async fn shell_list<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, remote: State<'_, RemoteShells>, machine: Option<String>) -> Result<Vec<ShellSession>, String> {
  require_terminal_webview(webview.label())?;
  if let Some(m) = remote_target(&machine)? {
    let remote = remote.inner().clone();
    return blocking(move || remote.list(&m)).await;
  }
  let runner = runner.inner().clone();
  blocking(move || runner.shell_list()).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn shell_create<R: Runtime>(
  webview: Webview<R>,
  app: AppHandle<R>,
  runner: State<'_, Runner>,
  remote: State<'_, RemoteShells>,
  machine: Option<String>,
  cwd: String,
  command: Option<String>,
  name: Option<String>,
  cols: u32,
  rows: u32,
  pin: Option<String>,
) -> Result<ShellSession, String> {
  require_terminal_webview(webview.label())?;
  let pin = pin.map(Zeroizing::new);
  if let Some(m) = remote_target(&machine)? {
    let remote = remote.inner().clone();
    let pin = pin.unwrap_or_default();
    return blocking(move || remote.create(&m, &RemoteCreate { cwd: &cwd, command: command.as_deref(), name: name.as_deref(), size: (cols, rows), pin })).await;
  }
  if pin.is_some_and(|p| !p.is_empty()) {
    return Err("A PIN is only used for remote terminals".to_owned());
  }
  let runner = runner.inner().clone();
  let home = app.path().home_dir().ok();
  blocking(move || {
    let params = shell::create_params(&cwd, command.as_deref(), name.as_deref(), (cols, rows), home.as_deref())?;
    runner.shell_create(&params)
  })
  .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn shell_attach<R: Runtime>(
  webview: Webview<R>,
  runner: State<'_, Runner>,
  remote: State<'_, RemoteShells>,
  machine: Option<String>,
  session: String,
  cols: u32,
  rows: u32,
  on_frame: Channel<TermFrame>,
) -> Result<ShellAttach, String> {
  require_terminal_webview(webview.label())?;
  let label = webview.label().to_owned();
  if let Some(m) = remote_target(&machine)? {
    let remote = remote.inner().clone();
    return blocking(move || remote.attach(&label, &m, &session, cols, rows, move |f| on_frame.send(f).is_ok())).await;
  }
  let runner = runner.inner().clone();
  blocking(move || runner.shell_attach(&label, &session, cols, rows, move |f| on_frame.send(f).is_ok())).await
}

#[tauri::command]
pub async fn shell_input<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, remote: State<'_, RemoteShells>, handle: String, data: String, binary: Option<bool>) -> Result<(), String> {
  require_terminal_webview(webview.label())?;
  let label = webview.label().to_owned();
  let binary = binary.unwrap_or(false);
  if remote.owns(&handle) {
    if binary && !data.is_ascii() {
      return Ok(());
    }
    let remote = remote.inner().clone();
    return blocking(move || remote.input(&label, &handle, &data)).await;
  }
  let runner = runner.inner().clone();
  blocking(move || runner.shell_input_as(&label, &handle, &data, binary)).await
}

#[tauri::command]
pub async fn shell_resize<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, remote: State<'_, RemoteShells>, handle: String, cols: u32, rows: u32) -> Result<(), String> {
  require_terminal_webview(webview.label())?;
  let label = webview.label().to_owned();
  if remote.owns(&handle) {
    let remote = remote.inner().clone();
    return blocking(move || remote.resize(&label, &handle, cols, rows)).await;
  }
  let runner = runner.inner().clone();
  blocking(move || runner.shell_resize(&label, &handle, cols, rows)).await
}

#[tauri::command]
pub async fn shell_scroll<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, remote: State<'_, RemoteShells>, handle: String, offset: u32) -> Result<(), String> {
  require_terminal_webview(webview.label())?;
  let label = webview.label().to_owned();
  if remote.owns(&handle) {
    let remote = remote.inner().clone();
    return blocking(move || remote.scroll(&label, &handle, offset)).await;
  }
  let runner = runner.inner().clone();
  blocking(move || runner.shell_scroll(&label, &handle, offset)).await
}

#[tauri::command]
pub async fn shell_ack<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, remote: State<'_, RemoteShells>, handle: String, seq: u64) -> Result<(), String> {
  require_terminal_webview(webview.label())?;
  if remote.owns(&handle) {
    return remote.ack(webview.label(), &handle, seq);
  }
  runner.shell_ack(webview.label(), &handle, seq)
}

#[tauri::command]
pub async fn shell_detach<R: Runtime>(webview: Webview<R>, runner: State<'_, Runner>, remote: State<'_, RemoteShells>, handle: String) -> Result<(), String> {
  require_terminal_webview(webview.label())?;
  let label = webview.label().to_owned();
  let (remote, runner) = (remote.inner().clone(), runner.inner().clone());
  blocking(move || {
    remote.detach(&label, &handle);
    runner.shell_detach(&label, &handle);
    Ok(())
  })
  .await
}

#[tauri::command]
pub async fn shell_kill<R: Runtime>(
  webview: Webview<R>,
  runner: State<'_, Runner>,
  remote: State<'_, RemoteShells>,
  machine: Option<String>,
  session: String,
  force: Option<bool>,
) -> Result<(), String> {
  require_terminal_webview(webview.label())?;
  if let Some(m) = remote_target(&machine)? {
    let remote = remote.inner().clone();
    return blocking(move || remote.kill(&m, &session, force.unwrap_or(false))).await;
  }
  let runner = runner.inner().clone();
  blocking(move || runner.shell_kill(&session, force.unwrap_or(false))).await
}

#[tauri::command]
pub async fn shell_open_link<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, url: String) -> Result<(), String> {
  require_terminal_webview(webview.label())?;
  let url = validate_link(&url)?;
  app.opener().open_url(url.as_str(), None::<&str>).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn title_is_trimmed_and_stripped_of_control_characters() {
    assert_eq!(sanitize_title("  vim  main.rs \n"), "vim  main.rs");
    assert_eq!(sanitize_title("a\u{1b}[31mb\u{7}\r\nc\t"), "a[31mbc");
    assert_eq!(sanitize_title("\n\t "), "");
    assert_eq!(sanitize_title(""), "");
  }

  #[test]
  fn title_drops_bidi_and_invisible_format_characters() {
    assert_eq!(sanitize_title("a\u{202E}b\u{2066}c\u{2069}d"), "abcd");
    assert_eq!(sanitize_title("\u{200B}x\u{200F}y\u{FEFF}z\u{2028}w\u{2029}"), "xyzw");
    assert_eq!(sanitize_title("\u{202A}\u{202B}\u{202C}\u{202D}"), "");
  }

  #[test]
  fn title_is_capped_at_eighty_characters() {
    assert_eq!(sanitize_title(&"x".repeat(200)).chars().count(), 80);
    assert_eq!(sanitize_title(&"ж".repeat(200)).chars().count(), 80);
    assert_eq!(sanitize_title(&format!("{} tail", "y".repeat(79))), "y".repeat(79));
  }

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
  fn set_title_is_terminal_only_and_suspend_is_main_only() {
    assert!(require_label("terminal", LABEL).is_ok());
    for bad in ["manager", "main", "decisions", "outbox"] {
      assert!(require_label(bad, LABEL).is_err(), "{bad}");
    }
    assert!(require_label("main", "main").is_ok());
    for bad in ["manager", "terminal", "decisions", "outbox"] {
      assert!(require_label(bad, "main").is_err(), "{bad}");
    }
  }

  #[test]
  fn terminal_webview_allows_terminal_and_main_only() {
    assert!(require_terminal_webview("terminal").is_ok());
    assert!(require_terminal_webview("main").is_ok());
    for bad in ["plugin-demo", "task-1", "page-1", "runner-s_abcdefghij", "terminal2", "Terminal", "", "terminal ", "outbox", "manager", "decisions"] {
      assert_eq!(require_terminal_webview(bad).unwrap_err(), "not allowed", "{bad}");
    }
  }

  #[test]
  fn only_the_terminal_capability_grants_shell_commands() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    for entry in std::fs::read_dir(&dir).unwrap() {
      let path = entry.unwrap().path();
      let cap: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
      let perms: Vec<String> = cap["permissions"].as_array().unwrap().iter().filter_map(|p| p.as_str().or_else(|| p["identifier"].as_str()).map(str::to_owned)).collect();
      let windows: Vec<&str> = cap["windows"].as_array().map(|w| w.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
      let name = path.file_name().unwrap().to_string_lossy().into_owned();
      if name == "terminal-window.json" {
        assert_eq!(windows, ["terminal"]);
        assert!(cap.get("webviews").is_none());
        assert!(perms.iter().all(|p| p.starts_with("core:window:") || p == "allow-screen-dock-back"), "{perms:?}");
      } else if name == "terminal.json" {
        assert_eq!(windows, ["terminal"]);
        assert_eq!(cap["webviews"], serde_json::json!(["terminal", "main"]));
        let voice = ["allow-manager-stt-settings-get", "allow-manager-stt-transcribe", "allow-manager-stt-llm-chat"];
        let chat = ["allow-manager-rooms", "allow-manager-send", "allow-manager-stage-draft", "allow-manager-spawn-profiles", "allow-manager-spawn-session", "allow-manager-focus-room"];
        for p in &perms {
          assert!(
            p.starts_with("allow-shell-")
              || p == "allow-terminal-set-title"
              || p == "allow-terminal-llm-suggest"
              || p == "allow-terminal-ai-generate"
              || p == "allow-screens-trace"
              || p.starts_with("core:event:")
              || voice.contains(&p.as_str())
              || chat.contains(&p.as_str()),
            "{p}"
          );
        }
      } else {
        assert!(!perms.iter().any(|p| p.starts_with("allow-shell-")), "{name}");
        assert!(!windows.iter().any(|w| *w == "terminal" || *w == "*"), "{name}");
        if perms.iter().any(|p| p == "allow-terminal-show") {
          let webviews: Vec<&str> = cap["webviews"].as_array().map(|w| w.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
          assert!(windows.is_empty() && webviews == ["main"], "{name}");
        }
      }
    }
  }

  #[test]
  fn terminal_show_takes_no_cwd() {
    let src = include_str!("terminal.rs");
    let sig = src.split("pub fn terminal_show").nth(1).unwrap().split(") ->").next().unwrap();
    assert!(!sig.contains("cwd"), "{sig}");
    assert!(!src.contains(concat!("shell_take", "_pending_cwd")));
  }

  #[test]
  fn only_local_or_link_machines_are_targets() {
    assert_eq!(remote_target(&None).unwrap(), None);
    assert_eq!(remote_target(&Some("local".into())).unwrap(), None);
    assert_eq!(remote_target(&Some("link:box".into())).unwrap().as_deref(), Some("link:box"));
  }

  #[test]
  fn the_machines_command_is_granted_to_the_terminal_window_only() {
    let terminal = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities/terminal.json")).unwrap();
    assert!(terminal.contains("\"allow-shell-machines\""));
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
