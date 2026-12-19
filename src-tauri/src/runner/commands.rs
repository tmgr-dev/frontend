use std::path::Path;

use serde::Serialize;
use serde_json::Value;
use tmgr_ipc::api::AutopilotCommand;
use tauri::ipc::Channel;
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::{AppHandle, Manager, Runtime, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Window, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_opener::OpenerExt;

use super::api::{self, build_start, confirm_run_message, require_caps, session_from_label, validate_start, RunnerSession};
use super::folder;
use super::task_lookup::lookup_in;
use super::pump::{TermFrame, WatchEvent};
use super::{ManagerTermInfo, Runner, RunnerStatus, TermInfo};

const MAX_LINK: usize = 2048;

pub fn setup<R: Runtime>(app: &AppHandle<R>) {
  let path = app
    .path()
    .app_config_dir()
    .map(|d| d.join("runner.json"))
    .unwrap_or_else(|_| std::env::temp_dir().join("tmgr-runner.json"));
  app.manage(Runner::with_default_connector(path));
}

pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
  if !matches!(event, WindowEvent::Destroyed) {
    return;
  }
  let Some(runner) = window.try_state::<Runner>() else {
    return;
  };
  let label = window.label();
  if label.starts_with("runner-") {
    runner.window_destroyed(label);
  } else if label == "manager" || label == "main" {
    runner.manager_window_destroyed();
  }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
  tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

async fn confirm<R: Runtime>(app: &AppHandle<R>, title: &'static str, message: String, ok: &'static str) -> bool {
  let app = app.clone();
  tauri::async_runtime::spawn_blocking(move || {
    app
      .dialog()
      .message(message)
      .title(title)
      .kind(MessageDialogKind::Warning)
      .buttons(MessageDialogButtons::OkCancelCustom(ok.to_owned(), "Cancel".to_owned()))
      .blocking_show()
  })
  .await
  .unwrap_or(false)
}

#[tauri::command]
pub async fn runner_allowed_list() -> Result<super::allowed::AllowedList, String> {
  blocking(|| Ok(super::allowed::read_allowed(chrono::Utc::now()))).await
}

#[tauri::command]
pub fn runner_enabled(runner: State<'_, Runner>) -> bool {
  runner.enabled()
}

#[tauri::command]
pub async fn runner_set_enabled(runner: State<'_, Runner>, enabled: bool) -> Result<(), String> {
  let runner = runner.inner().clone();
  blocking(move || runner.set_enabled(enabled)).await
}

#[tauri::command]
pub async fn runner_status(runner: State<'_, Runner>) -> Result<RunnerStatus, String> {
  let runner = runner.inner().clone();
  blocking(move || Ok(runner.status())).await
}

#[tauri::command]
pub fn runner_profiles(runner: State<'_, Runner>) -> Result<Vec<Value>, String> {
  runner.profiles()
}

#[tauri::command]
pub async fn runner_sessions(runner: State<'_, Runner>) -> Result<Vec<RunnerSession>, String> {
  let runner = runner.inner().clone();
  blocking(move || runner.sessions()).await
}

fn local_workspace_code<R: Runtime>(app: &AppHandle<R>, workspace_id: i64) -> Result<String, String> {
  if workspace_id >= 0 {
    return Err("Agent runs are available only for local workspaces".to_owned());
  }
  workspace_code_in(&crate::local_workspaces::root(app)?, workspace_id)
}

fn workspace_code_in(root: &std::path::Path, workspace_id: i64) -> Result<String, String> {
  let found = crate::local_workspaces::list_in(root).into_iter().find(|w| w.manifest.id == workspace_id).ok_or_else(|| "workspace not found".to_owned())?;
  if found.demo {
    return Err("Agent runs are not available in the demo workspace".to_owned());
  }
  Ok(found.manifest.code)
}

async fn stored_folder<R: Runtime>(app: &AppHandle<R>, runner: &Runner, code: String) -> Option<String> {
  let (config, home) = (runner.config_path().to_path_buf(), app.path().home_dir().ok());
  blocking(move || Ok(folder::get(&config, &code, home.as_deref()))).await.ok().flatten()
}

async fn pick_folder<R: Runtime>(app: &AppHandle<R>, runner: &Runner, code: String) -> Result<Option<String>, String> {
  let handle = app.clone();
  let picked = tauri::async_runtime::spawn_blocking(move || {
    handle.dialog().file().set_title("Choose the project folder for the agent").blocking_pick_folder()
  })
  .await
  .map_err(|e| e.to_string())?;
  let Some(picked) = picked else { return Ok(None) };
  let path = picked.into_path().map_err(|_| "The selected folder is not a local path".to_owned())?;
  let (config, home) = (runner.config_path().to_path_buf(), app.path().home_dir().ok());
  blocking(move || folder::set(&config, &code, &path, home.as_deref())).await.map(Some)
}

#[tauri::command]
pub async fn runner_project_folder<R: Runtime>(app: AppHandle<R>, runner: State<'_, Runner>, workspace_id: i64) -> Result<Option<String>, String> {
  let runner = runner.inner().clone();
  if !runner.enabled() {
    return Err("disabled".to_owned());
  }
  let code = local_workspace_code(&app, workspace_id)?;
  Ok(stored_folder(&app, &runner, code).await)
}

#[tauri::command]
pub async fn runner_pick_folder<R: Runtime>(app: AppHandle<R>, runner: State<'_, Runner>, workspace_id: i64) -> Result<Option<String>, String> {
  let runner = runner.inner().clone();
  if !runner.enabled() {
    return Err("disabled".to_owned());
  }
  let code = local_workspace_code(&app, workspace_id)?;
  pick_folder(&app, &runner, code).await
}

#[tauri::command]
pub async fn runner_start_run<R: Runtime>(
  app: AppHandle<R>,
  runner: State<'_, Runner>,
  workspace_id: i64,
  task_id: i64,
  profile: String,
) -> Result<RunnerSession, String> {
  let runner = runner.inner().clone();
  if !runner.enabled() {
    return Err("disabled".to_owned());
  }
  validate_start(workspace_id, task_id, &profile)?;
  let code = local_workspace_code(&app, workspace_id)?;
  let root = crate::local_workspaces::root(&app)?;
  let info = blocking(move || lookup_in(&root, workspace_id, task_id)).await?;
  let caps = {
    let runner = runner.clone();
    blocking(move || runner.caps()).await?
  };
  require_caps(&caps)?;
  let chosen = match stored_folder(&app, &runner, code.clone()).await {
    Some(folder) => folder,
    None => pick_folder(&app, &runner, code).await?.ok_or_else(|| "cancelled".to_owned())?,
  };
  let home = app.path().home_dir().ok();
  let h = home.clone();
  let snapshot = blocking(move || folder::Snapshot::capture(Path::new(&chosen), h.as_deref())).await?;
  let req = build_start(&info, (workspace_id, task_id), &profile, snapshot.path(), snapshot.pin(), &caps)?;
  if !confirm(&app, "Run with agent", confirm_run_message(&req), "Run").await {
    return Err("cancelled".to_owned());
  }
  blocking(move || {
    snapshot.verify(home.as_deref())?;
    runner.start_run(&req)
  })
  .await
}

#[tauri::command]
pub async fn runner_halt<R: Runtime>(app: AppHandle<R>, runner: State<'_, Runner>, session: String) -> Result<(), String> {
  let runner = runner.inner().clone();
  api::check_session_id(&session)?;
  let (r, s) = (runner.clone(), session.clone());
  let found = blocking(move || r.sessions()).await?.into_iter().find(|x| x.id == s).ok_or_else(|| "session not found".to_owned())?;
  let message = format!("Stop agent session \"{}\"?\nThe agent process receives a termination signal.", api::display_text(&found.name));
  if !confirm(&app, "Stop agent", message, "Stop").await {
    return Err("cancelled".to_owned());
  }
  blocking(move || runner.kill(&session)).await
}

const AUTO_SWITCH_KEY: &str = "auto_switch";
const AUTO_SWITCH_MAX_CHAIN: usize = 2;
const AUTO_SWITCH_CONFIRM: &str = "When an agent hits its usage limit, the desktop will stop that session and continue the task in the other agent, in the same folder, without asking. It works only while this app is open and switches a task at most twice.";
const DEPTH_KEY: &str = "switch_depth";

fn depth_of(runner: &Runner, all: &[tmgr_ipc::api::SessionInfo], old: &tmgr_ipc::api::SessionInfo) -> usize {
  let stored = super::flag::read_object(runner.config_path())
    .get(DEPTH_KEY)
    .and_then(|v| v.get(&old.id))
    .and_then(Value::as_u64)
    .unwrap_or(0) as usize;
  stored.max(tmgr_session::switch::ancestors(all, old).len())
}

fn record_depth(runner: &Runner, all: &[tmgr_ipc::api::SessionInfo], new_id: &str, depth: usize) {
  let live: std::collections::HashSet<&str> = all.iter().map(|s| s.id.as_str()).collect();
  let _ = super::flag::update_object(runner.config_path(), |o| {
    let mut map = o.get(DEPTH_KEY).and_then(Value::as_object).cloned().unwrap_or_default();
    map.retain(|k, _| live.contains(k.as_str()));
    map.insert(new_id.to_owned(), Value::from(depth as u64));
    o.insert(DEPTH_KEY.to_owned(), Value::Object(map));
  });
}

#[tauri::command]
pub fn runner_auto_switch(runner: State<'_, Runner>) -> bool {
  super::flag::read_object(runner.config_path()).get(AUTO_SWITCH_KEY).and_then(Value::as_bool).unwrap_or(false)
}

#[tauri::command]
pub async fn runner_set_auto_switch<R: Runtime>(app: AppHandle<R>, runner: State<'_, Runner>, enabled: bool) -> Result<(), String> {
  if enabled && !confirm(&app, "Automatic agent switching", AUTO_SWITCH_CONFIRM.to_owned(), "Turn on").await {
    return Err("cancelled".to_owned());
  }
  let path = runner.config_path().to_path_buf();
  blocking(move || {
    super::flag::update_object(&path, |o| {
      o.insert(AUTO_SWITCH_KEY.to_owned(), Value::Bool(enabled));
    })
    .map_err(|e| e.to_string())
  })
  .await
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchResult {
  pub session: RunnerSession,
  pub safe_mode_note: Option<String>,
  pub warning: Option<String>,
}

fn target_of(to: Option<&str>) -> Result<Option<tmgr_session::switch::Target>, String> {
  match to {
    None => Ok(None),
    Some(p) => tmgr_session::switch::Target::of_profile(Some(p)).map(Some).ok_or_else(|| "Unknown agent".to_owned()),
  }
}

#[tauri::command]
pub async fn runner_switch_agent<R: Runtime>(
  app: AppHandle<R>,
  runner: State<'_, Runner>,
  session: String,
  to: Option<String>,
  auto: bool,
) -> Result<SwitchResult, String> {
  use tmgr_session::switch as sw;
  let runner = runner.inner().clone();
  if !runner.enabled() {
    return Err("disabled".to_owned());
  }
  api::check_session_id(&session)?;
  if auto && !runner_auto_switch_value(&runner) {
    return Err("Automatic switching is off".to_owned());
  }
  let target_hint = target_of(to.as_deref())?;
  let (r, sid) = (runner.clone(), session.clone());
  let all = blocking(move || r.session_infos()).await?;
  let old = all.iter().find(|s| s.id == sid).cloned().ok_or_else(|| "session not found".to_owned())?;
  let target = sw::check(&old, target_hint).map_err(|e| e.to_string())?;
  if target.agent().is_none() || sw::Target::of_profile(old.profile.as_deref()).and_then(sw::Target::agent).is_none() {
    return Err("Switching to or from opencode or agy works in the tmgr CLI only".to_owned());
  }
  if auto && old.limit.is_none() {
    return Err("The agent has not hit its usage limit".to_owned());
  }
  let _guard = runner.begin_switch(&session)?;
  let depth = depth_of(&runner, &all, &old);
  if auto && depth >= AUTO_SWITCH_MAX_CHAIN {
    return Err("This task was already switched twice; switch it by hand".to_owned());
  }
  let task = old.task.ok_or_else(|| "The session has no task".to_owned())?;
  local_workspace_code(&app, task.workspace_id)?;
  let root = crate::local_workspaces::root(&app)?;
  let info = blocking(move || lookup_in(&root, task.workspace_id, task.task_id)).await?;
  let caps = {
    let runner = runner.clone();
    blocking(move || runner.caps()).await?
  };
  require_caps(&caps)?;
  let home = app.path().home_dir().ok();
  let (cwd, h) = (old.cwd.clone(), home.clone());
  let snapshot = blocking(move || folder::Snapshot::capture(Path::new(&cwd), h.as_deref())).await?;
  let safe_note = (old.permission_mode.as_deref() == Some("bypass") || old.no_sandbox)
    .then(|| "The old session ran with bypass or without the sandbox. The new one starts in safe mode and will ask for approvals.".to_owned());
  let ref_text = format!("#{}", task.task_id);
  let ids = (task.workspace_id, task.task_id);
  let pin = (snapshot.path().to_owned(), snapshot.pin());
  api::build_switch(&info, ids, target.profile(), (&pin.0, pin.1), &caps, (&"x".repeat(api::SWITCH_NOTE_MAX), &old.id))
    .map_err(|e| format!("The task is too large to carry a handoff note: {e}"))?;
  sw::ensure_readable(&old).map_err(|e| e.to_string())?;
  let (r, profile) = (runner.clone(), target.profile().to_owned());
  if let Some(problem) = blocking(move || r.login_problem(&profile)).await? {
    return Err(problem);
  }
  if !auto {
    let mut message = format!(
      "Stop \"{}\" and continue this task in {}?\nThe old session is stopped and the new agent starts in the same folder with a note of what was done.",
      api::display_text(&old.name),
      api::profile_label(target.profile())
    );
    if let Some(n) = &safe_note {
      message.push_str("\n\n");
      message.push_str(n);
    }
    if !confirm(&app, "Switch agent", message, "Switch").await {
      return Err("cancelled".to_owned());
    }
  }
  let resume = "Resume the old session from the session list.";
  let reason = format!("handed to {}", target.name());
  let (r, sid) = (runner.clone(), session.clone());
  blocking(move || r.stop_for_switch(&sid, &reason))
    .await
    .map_err(|e| format!("{e}. The old session got a terminate signal and may have stopped in the middle of a turn. {resume}"))?;
  let (o2, a2) = (old.clone(), all.clone());
  let note = blocking(move || sw::prepare_note(&o2, &a2, target, Some(ref_text.as_str()), &[]).map_err(|e| e.to_string()))
    .await
    .map_err(|e| format!("The old session stopped, but the new agent did not start: {e}. {resume}"))?;
  let req = api::build_switch(&info, ids, target.profile(), (&pin.0, pin.1), &caps, (&note.text, &old.id))
    .map_err(|e| format!("The old session stopped, but the new agent could not start: {e}. {resume}"))?;
  let exports = note.exports;
  let r = runner.clone();
  let started = blocking(move || {
    snapshot.verify(home.as_deref())?;
    r.start_run(&req)
  })
  .await
  .map_err(|e| format!("The old session stopped, but the new agent did not start: {e}. {resume}"))?;
  let new_id = started.id.clone();
  record_depth(&runner, &all, &new_id, depth + 1);
  let warning = blocking(move || Ok(sw::export_all(&new_id, &exports))).await?;
  Ok(SwitchResult { session: started, safe_mode_note: safe_note, warning })
}

fn runner_auto_switch_value(runner: &Runner) -> bool {
  super::flag::read_object(runner.config_path()).get(AUTO_SWITCH_KEY).and_then(Value::as_bool).unwrap_or(false)
}

#[derive(Debug, Clone, Serialize)]
pub struct AutopilotInfo {
  pub running: bool,
  pub pid: Option<u32>,
  pub status: Value,
}

#[tauri::command]
pub async fn runner_autopilot_status(runner: State<'_, Runner>) -> Result<AutopilotInfo, String> {
  let runner = runner.inner().clone();
  blocking(move || runner.autopilot_status().map(|s| AutopilotInfo { running: s.running, pid: s.pid, status: s.status })).await
}

pub fn parse_autopilot_command(raw: &str) -> Result<AutopilotCommand, String> {
  match raw {
    "pause" => Ok(AutopilotCommand::Pause),
    "resume" => Ok(AutopilotCommand::Resume),
    "stop" => Ok(AutopilotCommand::Stop),
    _ => Err("unknown autopilot command".to_owned()),
  }
}

pub fn autopilot_stop_message(status: &Value) -> String {
  let text = |key: &str| status[key].as_str().map_or_else(|| "unknown".to_owned(), api::display_text);
  let runs = status["runs"].as_array().map_or(0, Vec::len);
  format!(
    "Stop the autopilot?\nRule: {}\nMode: {}\nActive runs: {}\nIt will stop picking up new tasks.",
    text("rule"),
    text("mode"),
    runs
  )
}

#[tauri::command]
pub async fn runner_autopilot_control<R: Runtime>(app: AppHandle<R>, runner: State<'_, Runner>, command: String) -> Result<u64, String> {
  let runner = runner.inner().clone();
  let command = parse_autopilot_command(&command)?;
  if command == AutopilotCommand::Stop {
    let r = runner.clone();
    let current = blocking(move || r.autopilot_status()).await?;
    if !confirm(&app, "Stop autopilot", autopilot_stop_message(&current.status), "Stop").await {
      return Err("cancelled".to_owned());
    }
  }
  blocking(move || runner.autopilot_control(command)).await
}

fn focus_existing<R: Runtime>(app: &AppHandle<R>, label: &str) -> Option<WebviewWindow<R>> {
  let window = app.get_webview_window(label)?;
  let _ = window.unminimize();
  let _ = window.show();
  let _ = window.set_focus();
  Some(window)
}

#[tauri::command]
pub async fn runner_open_terminal<R: Runtime>(app: AppHandle<R>, runner: State<'_, Runner>, session: String) -> Result<(), String> {
  let runner = runner.inner().clone();
  api::check_session_id(&session)?;
  let label = format!("runner-{session}");
  if focus_existing(&app, &label).is_some() {
    return Ok(());
  }
  let s = session.clone();
  if !blocking(move || runner.session_exists(&s)).await? {
    return Err("session not found".to_owned());
  }
  let builder = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App("runner-terminal.html".into()))
    .title(crate::native_i18n::tr(crate::native_i18n::Key::AgentTerminal))
    .inner_size(980.0, 640.0)
    .min_inner_size(480.0, 300.0)
    .resizable(true)
    .disable_drag_drop_handler()
    .background_throttling(BackgroundThrottlingPolicy::Disabled)
    .center();
  let dev = app.config().build.dev_url.clone().filter(|_| cfg!(debug_assertions));
  let window = builder
    .on_navigation(move |url| is_terminal_url(url, dev.as_ref()))
    .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
    .build()
    .map_err(|e| e.to_string())?;
  let _ = window.show();
  let _ = window.set_focus();
  Ok(())
}

#[tauri::command]
pub async fn runner_watch(runner: State<'_, Runner>, on_event: Channel<WatchEvent>) -> Result<u64, String> {
  let runner = runner.inner().clone();
  blocking(move || runner.watch(move |ev| on_event.send(ev).is_ok())).await
}

#[tauri::command]
pub fn runner_unwatch(runner: State<'_, Runner>, id: u64) {
  runner.unwatch(id);
}

fn term_session<R: Runtime>(window: &WebviewWindow<R>) -> Result<String, String> {
  session_from_label(window.label())
}

#[tauri::command]
pub async fn runner_term_attach<R: Runtime>(
  window: WebviewWindow<R>,
  runner: State<'_, Runner>,
  on_frame: Channel<TermFrame>,
  cols: u32,
  rows: u32,
) -> Result<TermInfo, String> {
  let sid = term_session(&window)?;
  let runner = runner.inner().clone();
  blocking(move || runner.term_attach(&sid, cols, rows, move |f| on_frame.send(f).is_ok())).await
}

#[tauri::command]
pub async fn runner_term_ack<R: Runtime>(window: WebviewWindow<R>, runner: State<'_, Runner>, seq: u64) -> Result<(), String> {
  runner.term_ack(&term_session(&window)?, seq)
}

#[tauri::command]
pub async fn runner_term_input<R: Runtime>(window: WebviewWindow<R>, runner: State<'_, Runner>, data: String, binary: Option<bool>) -> Result<(), String> {
  let (runner, sid) = (runner.inner().clone(), term_session(&window)?);
  blocking(move || runner.term_input_as(&sid, &data, binary.unwrap_or(false))).await
}

#[tauri::command]
pub async fn runner_term_resize<R: Runtime>(
  window: WebviewWindow<R>,
  runner: State<'_, Runner>,
  cols: u32,
  rows: u32,
) -> Result<(), String> {
  let (runner, sid) = (runner.inner().clone(), term_session(&window)?);
  blocking(move || runner.term_resize(&sid, cols, rows)).await
}

#[tauri::command]
pub async fn runner_term_scroll<R: Runtime>(window: WebviewWindow<R>, runner: State<'_, Runner>, offset: u32) -> Result<(), String> {
  let (runner, sid) = (runner.inner().clone(), term_session(&window)?);
  blocking(move || runner.term_scroll(&sid, offset)).await
}

#[tauri::command]
pub async fn runner_term_detach<R: Runtime>(window: WebviewWindow<R>, runner: State<'_, Runner>) -> Result<(), String> {
  runner.term_detach(&term_session(&window)?);
  let _ = window.close();
  Ok(())
}

fn require_manager_webview<R: Runtime>(webview: &tauri::Webview<R>) -> Result<(), String> {
  if !crate::manager::is_manager_label(webview.label()) {
    return Err("not allowed from this window".to_owned());
  }
  Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn manager_pty_attach<R: Runtime>(
  webview: tauri::Webview<R>,
  runner: State<'_, Runner>,
  on_frame: Channel<TermFrame>,
  session: Option<String>,
  cols: u32,
  rows: u32,
  machine: Option<String>,
  room_kind: Option<String>,
) -> Result<ManagerTermInfo, String> {
  require_manager_webview(&webview)?;
  let kind = match room_kind.as_deref() {
    None | Some("session") => crate::manager::backend::RoomKind::Session,
    Some("manager") => crate::manager::backend::RoomKind::Manager,
    Some(_) => return Err("invalid room kind".to_owned()),
  };
  let session = match kind {
    crate::manager::backend::RoomKind::Session => {
      let sid = session.filter(|s| !s.is_empty()).ok_or_else(|| "missing session id".to_owned())?;
      api::check_session_id(&sid)?;
      Some(sid)
    }
    crate::manager::backend::RoomKind::Manager => None,
  };
  let ticket = runner.begin_manager_attach();
  let runner = runner.inner().clone();
  if let Some(m) = machine.filter(|s| !s.is_empty()) {
    if !crate::manager::relay::rooms::valid_machine(&m) {
      return Err("invalid machine id".to_owned());
    }
    let relay = crate::manager::relay_of(webview.app_handle())?;
    let room = crate::manager::backend::RoomRef {
      kind,
      machine: m,
      session,
    };
    if !relay.owns(&room) {
      return Err("remote room is not available".to_owned());
    }
    return blocking(move || runner.manager_term_attach_remote_with_ticket(ticket, relay, room, cols, rows, move |f| on_frame.send(f).is_ok())).await;
  }
  match session {
    Some(sid) => blocking(move || runner.manager_term_attach_with_ticket(ticket, &sid, cols, rows, move |f| on_frame.send(f).is_ok())).await,
    None => blocking(move || runner.manager_term_attach_manager_with_ticket(ticket, cols, rows, move |f| on_frame.send(f).is_ok())).await,
  }
}

#[tauri::command]
pub async fn manager_pty_ack<R: Runtime>(
  webview: tauri::Webview<R>,
  runner: State<'_, Runner>,
  attach_id: u64,
  seq: u64,
) -> Result<(), String> {
  require_manager_webview(&webview)?;
  let runner = runner.inner().clone();
  blocking(move || runner.manager_term_ack(attach_id, seq)).await
}

#[tauri::command]
pub async fn manager_pty_input<R: Runtime>(
  webview: tauri::Webview<R>,
  runner: State<'_, Runner>,
  attach_id: u64,
  data: String,
  binary: Option<bool>,
) -> Result<(), String> {
  require_manager_webview(&webview)?;
  let runner = runner.inner().clone();
  blocking(move || runner.manager_term_input(attach_id, &data, binary.unwrap_or(false))).await
}

#[tauri::command]
pub async fn manager_pty_resize<R: Runtime>(
  webview: tauri::Webview<R>,
  runner: State<'_, Runner>,
  attach_id: u64,
  cols: u32,
  rows: u32,
) -> Result<(), String> {
  require_manager_webview(&webview)?;
  let runner = runner.inner().clone();
  blocking(move || runner.manager_term_resize(attach_id, cols, rows)).await
}

#[tauri::command]
pub async fn manager_pty_scroll<R: Runtime>(
  webview: tauri::Webview<R>,
  runner: State<'_, Runner>,
  attach_id: u64,
  offset: u32,
) -> Result<(), String> {
  require_manager_webview(&webview)?;
  let runner = runner.inner().clone();
  blocking(move || runner.manager_term_scroll(attach_id, offset)).await
}

#[tauri::command]
pub async fn manager_pty_detach<R: Runtime>(
  webview: tauri::Webview<R>,
  runner: State<'_, Runner>,
  attach_id: u64,
) -> Result<(), String> {
  require_manager_webview(&webview)?;
  let runner = runner.inner().clone();
  blocking(move || {
    runner.manager_term_detach(attach_id);
    Ok(())
  })
  .await
}

pub fn is_terminal_url(url: &url::Url, dev: Option<&url::Url>) -> bool {
  is_page_url(url, dev, "/runner-terminal.html")
}

pub(crate) fn is_page_url(url: &url::Url, dev: Option<&url::Url>, path: &str) -> bool {
  if url.path() != path || !url.username().is_empty() || url.password().is_some() {
    return false;
  }
  let dev = dev.is_some_and(|d| d.scheme() == "http" && d.host_str() == Some("localhost") && d.port().is_some() && (d.scheme(), d.host_str(), d.port()) == (url.scheme(), url.host_str(), url.port()));
  dev
    || matches!(
      (url.scheme(), url.host_str(), url.port()),
      ("tauri", Some("localhost"), None) | ("http" | "https", Some("tauri.localhost"), None)
    )
}

pub fn validate_link(raw: &str) -> Result<url::Url, String> {
  if raw.len() > MAX_LINK {
    return Err("link too long".to_owned());
  }
  let url = url::Url::parse(raw).map_err(|_| "invalid link".to_owned())?;
  if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
    return Err("only http and https links can be opened".to_owned());
  }
  Ok(url)
}

#[tauri::command]
pub async fn runner_term_open_link<R: Runtime>(window: WebviewWindow<R>, app: AppHandle<R>, url: String) -> Result<(), String> {
  term_session(&window)?;
  let url = validate_link(&url)?;
  app.opener().open_url(url.as_str(), None::<&str>).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
  use super::{autopilot_stop_message, is_terminal_url, parse_autopilot_command, validate_link, workspace_code_in};
  use serde_json::json;
  use tmgr_ipc::api::AutopilotCommand;
  #[test]
  fn the_runner_refuses_the_demo_workspace() {
    let root = std::env::temp_dir().join(format!("tmgr-runner-demo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let real = crate::local_workspaces::create_in(&root, "Mine", "now").unwrap();
    let demo = crate::local_demo::create_demo_in(&root, "Demo", "now").unwrap();
    assert_eq!(workspace_code_in(&root, real.manifest.id).unwrap(), "mine");
    assert!(workspace_code_in(&root, demo.manifest.id).is_err());
    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn terminal_window_stays_on_its_page() {
    for ok in ["tauri://localhost/runner-terminal.html", "http://tauri.localhost/runner-terminal.html", "https://tauri.localhost/runner-terminal.html"] {
      assert!(is_terminal_url(&url::Url::parse(ok).unwrap(), None), "{ok}");
    }
    let page = url::Url::parse("http://localhost:5191/runner-terminal.html").unwrap();
    let dev = url::Url::parse("http://localhost:5191/").unwrap();
    assert!(is_terminal_url(&page, Some(&dev)));
    assert!(!is_terminal_url(&page, None));
    assert!(!is_terminal_url(&page, Some(&url::Url::parse("http://localhost:5173/").unwrap())));
    assert!(!is_terminal_url(&page, Some(&url::Url::parse("https://localhost:5191/").unwrap())));
    for bad in [
      "tauri://localhost/index.html",
      "http://localhost:5173/",
      "http://localhost/runner-terminal.html",
      "http://localhost:8080/runner-terminal.html",
      "https://localhost:5173/runner-terminal.html",
      "http://tauri.localhost:8080/runner-terminal.html",
      "http://user@tauri.localhost/runner-terminal.html",
      "https://example.com/runner-terminal.html",
      "http://tauri.localhost.evil.com/runner-terminal.html",
      "blob:http://tauri.localhost/runner-terminal.html",
      "data:text/html,x",
      "about:blank",
    ] {
      assert!(!is_terminal_url(&url::Url::parse(bad).unwrap(), Some(&dev)), "{bad}");
    }
  }

  #[test]
  fn only_http_links_open() {
    assert!(validate_link("https://example.com/a?b=1").is_ok());
    assert!(validate_link("http://localhost:3000").is_ok());
    for bad in [
      "file:///etc/passwd",
      "javascript:alert(1)",
      "mailto:a@b.c",
      "ssh://host",
      "tmgr://x",
      "http://",
      "not a url",
      "data:text/html,x",
      "",
    ] {
      assert!(validate_link(bad).is_err(), "{bad}");
    }
    assert!(validate_link(&format!("https://example.com/{}", "a".repeat(3000))).is_err());
  }

  #[test]
  fn only_known_autopilot_commands_parse() {
    assert_eq!(parse_autopilot_command("pause"), Ok(AutopilotCommand::Pause));
    assert_eq!(parse_autopilot_command("resume"), Ok(AutopilotCommand::Resume));
    assert_eq!(parse_autopilot_command("stop"), Ok(AutopilotCommand::Stop));
    for bad in ["suspend", "Stop", "", "start", "stop "] {
      assert!(parse_autopilot_command(bad).is_err(), "{bad}");
    }
  }

  #[test]
  fn stop_confirmation_shows_rule_mode_and_runs() {
    let m = autopilot_stop_message(&json!({"rule": "all", "mode": "pr", "runs": [{}, {}]}));
    assert!(m.contains("Rule: all") && m.contains("Mode: pr") && m.contains("Active runs: 2"), "{m}");
    assert!(autopilot_stop_message(&json!(null)).contains("Active runs: 0"));
  }
}
