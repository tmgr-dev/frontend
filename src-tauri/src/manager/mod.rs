pub mod agent_models;
pub mod backend;
pub mod bridge;
pub mod composite;
pub mod followers;
pub mod local;
pub mod machines;
pub mod pair;
pub mod presence;
pub mod relay;
pub mod remote_policy;
pub mod secret_drop;
pub mod tts;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, Runtime, Url, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;
use tmgr_ipc::chat::{ActivityState, ChatActivity};

use backend::{ChatMessage, HistoryParams, ManagerBackend, RoomInfo, RoomRef, SearchParams, SendParams, SlashCommand, StopOutcome, StubBackend};

pub const LABEL: &str = "manager";
pub const TRAY_ID: &str = "manager";
pub const TITLE: &str = "Manager";
const MAX_CACHED_ACTIVITY: usize = 256;
const REMOTE_ACTIVITY_TTL: Duration = Duration::from_secs(150);

struct CachedActivity {
  event: ChatActivity,
  remote: bool,
  updated_at: Instant,
}

#[derive(Default)]
pub(crate) struct ActivityCache {
  entries: Mutex<Vec<CachedActivity>>,
}

impl ActivityCache {
  fn record(&self, event: &ChatActivity, remote: bool) {
    self.record_at(event, remote, Instant::now());
  }

  fn record_at(&self, event: &ChatActivity, remote: bool, now: Instant) {
    let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
    entries.retain(|entry| entry.event.room != event.room);
    if event.state == ActivityState::Working {
      if entries.len() >= MAX_CACHED_ACTIVITY {
        entries.remove(0);
      }
      entries.push(CachedActivity { event: event.clone(), remote, updated_at: now });
    }
  }

  fn clear_source(&self, remote: bool) -> Vec<ChatActivity> {
    let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
    let mut cleared = Vec::new();
    entries.retain(|entry| {
      if entry.remote == remote {
        cleared.push(ChatActivity {
          v: 1,
          room: entry.event.room.clone(),
          state: ActivityState::Idle,
          current: None,
          used: Vec::new(),
          calls: Vec::new(),
        });
        false
      } else {
        true
      }
    });
    cleared
  }

  fn snapshot(&self) -> Vec<ChatActivity> {
    self.snapshot_at(Instant::now())
  }

  fn snapshot_at(&self, now: Instant) -> Vec<ChatActivity> {
    let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
    entries.retain(|entry| !entry.remote || now.saturating_duration_since(entry.updated_at) <= REMOTE_ACTIVITY_TTL);
    entries.iter().map(|entry| entry.event.clone()).collect()
  }
}

pub struct ManagerState {
  backend: Arc<dyn ManagerBackend>,
  relay: Arc<dyn relay::port::RelayPort>,
  switch: Arc<relay::switch::SwitchRelay>,
  presence: Option<Arc<presence::Presence>>,
  activity: Arc<ActivityCache>,
}

fn backend_of<R: Runtime>(app: &AppHandle<R>) -> Result<Arc<dyn ManagerBackend>, String> {
  app.try_state::<ManagerState>().map(|m| m.backend.clone()).ok_or_else(|| "the manager chat is not running".to_owned())
}

fn local_switch_room(rooms: &[RoomInfo], room: &RoomRef) -> bool {
  let local_machine = rooms.iter().find(|r| r.room.kind == backend::RoomKind::Manager && r.local).map(|r| r.room.machine.as_str());
  local_machine == Some(room.machine.as_str()) && rooms.iter().any(|r| r.room == *room && r.local && r.room.kind == backend::RoomKind::Session)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
  tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

fn focus_existing<R: Runtime>(app: &AppHandle<R>) -> bool {
  let Some(window) = app.get_webview_window(LABEL) else { return false };
  let _ = window.unminimize();
  let _ = window.show();
  let _ = window.set_focus();
  true
}

const MAX_EXTERNAL_URL: usize = 8192;

pub(crate) fn is_manager_url(url: &Url, dev: Option<&Url>) -> bool {
  if url.path() != "/manager.html" || !url.username().is_empty() || url.password().is_some() {
    return false;
  }
  let is_dev = dev.is_some_and(|d| {
    d.scheme() == "http"
      && matches!(d.host_str(), Some("localhost") | Some("127.0.0.1"))
      && d.port().is_some()
      && (d.scheme(), d.host_str(), d.port()) == (url.scheme(), url.host_str(), url.port())
  });
  is_dev
    || matches!(
      (url.scheme(), url.host_str(), url.port()),
      ("tauri", Some("localhost"), None) | ("http" | "https", Some("tauri.localhost"), None)
    )
}

pub(crate) fn validate_external_url(raw: &str) -> Result<Url, String> {
  let trimmed = raw.trim();
  if trimmed.is_empty() || trimmed.len() > MAX_EXTERNAL_URL {
    return Err("invalid link".to_owned());
  }
  let url = Url::parse(trimmed).map_err(|_| "invalid link".to_owned())?;
  match url.scheme() {
    "http" | "https" if url.host_str().is_some() => Ok(url),
    "mailto" if !url.path().is_empty() || url.query().is_some_and(|q| !q.is_empty()) => Ok(url),
    _ => Err("only http, https, and mailto links can be opened".to_owned()),
  }
}

#[tauri::command]
pub async fn manager_open_external_url<R: Runtime>(
  window: tauri::WebviewWindow<R>,
  app: AppHandle<R>,
  url: String,
) -> Result<(), String> {
  if window.label() != LABEL {
    return Err("not allowed from this window".to_owned());
  }
  let parsed = validate_external_url(&url)?;
  app.opener().open_url(parsed.as_str(), None::<&str>).map_err(|e| e.to_string())
}

pub fn open_window<R: Runtime>(app: &AppHandle<R>) {
  if focus_existing(app) {
    return;
  }
  let builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("manager.html".into()))
    .title(TITLE)
    .inner_size(1280.0, 820.0)
    .min_inner_size(900.0, 600.0)
    .resizable(true)
    .background_throttling(BackgroundThrottlingPolicy::Disabled)
    .center();
  #[cfg(target_os = "macos")]
  let builder = builder.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
  let dev = crate::configured_dev_url(app);
  let nav_handle = app.clone();
  let popup_handle = app.clone();
  let builder = builder
    .on_navigation(move |url| {
      if is_manager_url(url, dev.as_ref()) {
        return true;
      }
      if validate_external_url(url.as_str()).is_ok() {
        let _ = nav_handle.opener().open_url(url.as_str(), None::<&str>);
      }
      false
    })
    .on_new_window(move |url, _features| {
      if validate_external_url(url.as_str()).is_ok() {
        let _ = popup_handle.opener().open_url(url.as_str(), None::<&str>);
      }
      NewWindowResponse::Deny
    });
  match builder.build() {
    Ok(window) => {
      let _ = window.show();
      let _ = window.set_focus();
    }
    Err(e) => log::error!("[manager] window failed: {e}"),
  }
}

/// Flip once the chat-relay backend (Liquibase 230) ships and `relay_engine` has a real login token and user id.
const RELAY_ENABLED: bool = true;

pub fn setup<R: Runtime>(app: &AppHandle<R>) {
  let runner = app.try_state::<crate::runner::Runner>().map(|r| Arc::new(local::RunnerLocal::new(Arc::new(r.inner().clone()))));
  let machine_source = runner.clone();
  let machine: relay::switch::MachineSource = Box::new(move || match &machine_source {
    Some(local) => local::LocalPort::machine(&**local),
    None => Err("the runner is not available".to_owned()),
  });
  let presence = presence_setup(app);
  let data_dir = app.path().app_data_dir().map_err(|e| log::warn!("[chat-relay] no app data dir, the chat stays in the keychain: {e}")).ok();
  let switch = Arc::new(relay::switch::SwitchRelay::new(RELAY_ENABLED, relay::switch::vault_builder(presence.clone(), data_dir), machine));
  let relay: Arc<dyn relay::port::RelayPort> = switch.clone();
  let activity = Arc::new(ActivityCache::default());
  let backend: Arc<dyn ManagerBackend> = match (app.try_state::<crate::runner::Runner>(), runner) {
    (Some(runner), Some(local)) => {
      let handle = app.clone();
      let resync_handle = app.clone();
      let activity_handle = app.clone();
      let disconnect_handle = app.clone();
      let local_cache = activity.clone();
      let disconnect_cache = activity.clone();
      bridge::spawn(
        Arc::new(bridge::RunnerSource(runner.inner().clone())),
        move |message| {
          let _ = tauri::Emitter::emit_to(&handle, LABEL, "manager://message", message);
        },
        move |event| {
          local_cache.record(&event, false);
          let _ = tauri::Emitter::emit_to(&activity_handle, LABEL, "manager://activity", event);
        },
        move || {
          let _ = tauri::Emitter::emit_to(&resync_handle, LABEL, "manager://resync", ());
        },
        move || {
          for cleared in disconnect_cache.clear_source(false) {
            let _ = tauri::Emitter::emit_to(&disconnect_handle, LABEL, "manager://activity", cleared);
          }
        },
      );
      Arc::new(composite::CompositeBackend::new(local, relay.clone()))
    }
    _ => Arc::new(StubBackend::default()),
  };
  if switch.enabled() {
    let handle = app.clone();
    let trust_handle = app.clone();
    let resync_handle = app.clone();
    let receipt_handle = app.clone();
    let remote_activity_handle = app.clone();
    let remote_cache = activity.clone();
    let visible_handle = app.clone();
    relay::switch::spawn_poll(
      &switch,
      move |message| {
        let _ = tauri::Emitter::emit_to(&handle, LABEL, "manager://message", composite::without_mention(message));
      },
      move |receipt| {
        let _ = tauri::Emitter::emit_to(&receipt_handle, LABEL, "manager://receipt", receipt);
      },
      move |event| {
        remote_cache.record(&event, true);
        let _ = tauri::Emitter::emit_to(&remote_activity_handle, LABEL, "manager://activity", event);
      },
      move || trust_changed(&trust_handle),
      move || {
        let _ = tauri::Emitter::emit_to(&resync_handle, LABEL, "manager://resync", ());
      },
      move || manager_window_visible(&visible_handle),
    );
  }
  app.manage(ManagerState { backend, relay, switch, presence, activity });
}

#[cfg(target_os = "macos")]
fn presence_setup<R: Runtime>(app: &AppHandle<R>) -> Option<Arc<presence::Presence>> {
  let dir = app.path().app_data_dir().ok()?;
  presence::macos::SecureEnclave::watch();
  Some(Arc::new(presence::Presence::new(Box::new(presence::macos::SecureEnclave), dir, Box::new(presence::system_now))))
}

#[cfg(not(target_os = "macos"))]
fn presence_setup<R: Runtime>(_app: &AppHandle<R>) -> Option<Arc<presence::Presence>> {
  None
}

fn presence_of<R: Runtime>(window: &tauri::WebviewWindow<R>, app: &AppHandle<R>) -> Result<Option<Arc<presence::Presence>>, String> {
  if window.label() != LABEL {
    return Err("not allowed from this window".to_owned());
  }
  app.try_state::<ManagerState>().map(|m| m.presence.clone()).ok_or_else(|| "the manager chat is not running".to_owned())
}

#[tauri::command]
pub async fn manager_presence_status<R: Runtime>(window: tauri::WebviewWindow<R>, app: AppHandle<R>) -> Result<Option<presence::PresenceStatus>, String> {
  let p = presence_of(&window, &app)?;
  blocking(move || Ok(p.map(|p| p.status()))).await
}

#[tauri::command]
pub async fn manager_presence_setup<R: Runtime>(window: tauri::WebviewWindow<R>, app: AppHandle<R>) -> Result<usize, String> {
  let p = presence_of(&window, &app)?.ok_or_else(|| "Desktop approvals need macOS".to_owned())?;
  let relay = relay_of(&app)?;
  blocking(move || {
    p.setup()?;
    relay.publish_presence()
  })
  .await
}

#[tauri::command]
pub async fn manager_presence_publish<R: Runtime>(window: tauri::WebviewWindow<R>, app: AppHandle<R>) -> Result<usize, String> {
  presence_of(&window, &app)?.ok_or_else(|| "Desktop approvals need macOS".to_owned())?;
  let relay = relay_of(&app)?;
  blocking(move || relay.publish_presence()).await
}

#[tauri::command]
pub async fn manager_presence_lock<R: Runtime>(window: tauri::WebviewWindow<R>, app: AppHandle<R>) -> Result<(), String> {
  if let Some(p) = presence_of(&window, &app)? {
    p.lock_now();
  }
  Ok(())
}

fn manager_window_visible<R: Runtime>(app: &AppHandle<R>) -> bool {
  app.get_webview_window(LABEL).is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
}

fn switch_of<R: Runtime>(app: &AppHandle<R>) -> Result<Arc<relay::switch::SwitchRelay>, String> {
  app.try_state::<ManagerState>().map(|m| m.switch.clone()).ok_or_else(|| "the manager chat is not running".to_owned())
}

#[tauri::command]
pub async fn manager_set_relay_auth<R: Runtime>(app: AppHandle<R>, token: String, user_id: u64, api_base: String) -> Result<(), String> {
  let auth = relay::auth::RelayAuth::new(token, user_id, &api_base)?;
  let switch = switch_of(&app)?;
  blocking(move || {
    switch.set_auth(auth);
    Ok(())
  })
  .await?;
  trust_changed(&app);
  let _ = tauri::Emitter::emit_to(&app, LABEL, "manager://resync", ());
  Ok(())
}

fn clear_remote_activity<R: Runtime>(app: &AppHandle<R>) {
  if let Some(state) = app.try_state::<ManagerState>() {
    for cleared in state.activity.clear_source(true) {
      let _ = tauri::Emitter::emit_to(app, LABEL, "manager://activity", cleared);
    }
  }
}

#[tauri::command]
pub async fn manager_clear_relay_auth<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
  let switch = switch_of(&app)?;
  blocking(move || {
    switch.clear();
    Ok(())
  })
  .await?;
  clear_remote_activity(&app);
  trust_changed(&app);
  let _ = tauri::Emitter::emit_to(&app, LABEL, "manager://resync", ());
  Ok(())
}

#[tauri::command]
pub async fn manager_activity_snapshot<R: Runtime>(app: AppHandle<R>) -> Result<Vec<ChatActivity>, String> {
  Ok(app.try_state::<ManagerState>().map(|m| m.activity.snapshot()).unwrap_or_default())
}

#[tauri::command]
pub async fn manager_rooms<R: Runtime>(app: AppHandle<R>) -> Result<Vec<RoomInfo>, String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.rooms()).await
}

#[tauri::command]
pub async fn manager_history<R: Runtime>(app: AppHandle<R>, params: HistoryParams) -> Result<Vec<ChatMessage>, String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.history(params)).await
}

#[tauri::command]
pub async fn manager_send<R: Runtime>(app: AppHandle<R>, params: SendParams) -> Result<ChatMessage, String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.send(params)).await
}

#[tauri::command]
pub async fn manager_put_blob<R: Runtime>(app: AppHandle<R>, request: tauri::ipc::Request<'_>) -> Result<(), String> {
  let tauri::ipc::InvokeBody::Raw(body) = request.body() else {
    return Err("file body must be raw bytes".into());
  };
  let target = request.headers().get("x-tmgr-blob").and_then(|v| v.to_str().ok()).ok_or("missing file target")?;
  let BlobTarget { room, sha256 } = serde_json::from_str(target).map_err(|e| format!("bad file target: {e}"))?;
  let backend = backend_of(&app)?;
  let body = body.clone();
  blocking(move || backend.blob_put(&room, &sha256, &body)).await
}

#[derive(serde::Deserialize)]
struct BlobTarget {
  room: RoomRef,
  sha256: String,
}

#[tauri::command]
pub async fn manager_mention_inject<R: Runtime>(app: AppHandle<R>, room: RoomRef, mention_id: String, confirmed_risky: bool) -> Result<(), String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.mention_inject(&room, &mention_id, confirmed_risky)).await
}

#[tauri::command]
pub async fn manager_search<R: Runtime>(app: AppHandle<R>, params: SearchParams) -> Result<Vec<ChatMessage>, String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.search(params)).await
}

#[tauri::command]
pub async fn manager_commands<R: Runtime>(app: AppHandle<R>, room: RoomRef) -> Result<Vec<SlashCommand>, String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.commands(&room)).await
}

#[tauri::command]
pub async fn manager_queued_why<R: Runtime>(app: AppHandle<R>, room: RoomRef) -> Result<std::collections::HashMap<String, String>, String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.queued_why(&room)).await
}

#[tauri::command]
pub async fn manager_queued<R: Runtime>(app: AppHandle<R>, room: RoomRef) -> Result<Vec<String>, String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.queued(&room)).await
}

#[tauri::command]
pub async fn manager_cancel<R: Runtime>(app: AppHandle<R>, room: RoomRef, id: String) -> Result<bool, String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.cancel(&room, &id)).await
}

#[tauri::command]
pub async fn manager_submit_draft<R: Runtime>(window: tauri::WebviewWindow<R>, app: AppHandle<R>, room: RoomRef, expected_fingerprint: String) -> Result<(), String> {
  if window.label() != LABEL {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  let res = blocking(move || backend.submit_draft(&room, &expected_fingerprint)).await;
  let _ = tauri::Emitter::emit_to(&app, LABEL, "manager://resync", ());
  res
}

#[tauri::command]
pub async fn manager_clear_draft<R: Runtime>(window: tauri::WebviewWindow<R>, app: AppHandle<R>, room: RoomRef, expected_fingerprint: String) -> Result<(), String> {
  if window.label() != LABEL {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  let res = blocking(move || backend.clear_draft(&room, &expected_fingerprint)).await;
  let _ = tauri::Emitter::emit_to(&app, LABEL, "manager://resync", ());
  res
}

#[tauri::command]
pub async fn manager_dismiss_question<R: Runtime>(window: tauri::WebviewWindow<R>, app: AppHandle<R>, room: RoomRef, question_id: String) -> Result<(), String> {
  if window.label() != LABEL {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  let res = blocking(move || backend.dismiss_question(&room, &question_id)).await;
  let _ = tauri::Emitter::emit_to(&app, LABEL, "manager://resync", ());
  res
}

#[tauri::command]
pub async fn manager_dismiss_all_questions<R: Runtime>(window: tauri::WebviewWindow<R>, app: AppHandle<R>, room: RoomRef) -> Result<usize, String> {
  if window.label() != LABEL {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  let res = blocking(move || backend.dismiss_all_questions(&room)).await;
  let _ = tauri::Emitter::emit_to(&app, LABEL, "manager://resync", ());
  res
}

#[tauri::command]
pub async fn manager_agent_models<R: Runtime>(app: AppHandle<R>, agent: String) -> Result<Vec<agent_models::ModelChoice>, String> {
  let home = app.path().home_dir().ok();
  blocking(move || agent_models::load(&agent, home.as_deref())).await
}

#[tauri::command]
pub async fn manager_switch_agent<R: Runtime>(window: tauri::WebviewWindow<R>, app: AppHandle<R>, room: RoomRef, agent: String, model: String) -> Result<tmgr_ipc::api::SwitchResp, String> {
  if window.label() != LABEL {
    return Err("not allowed from this window".to_owned());
  }
  if room.kind != backend::RoomKind::Session {
    return Err("select an agent session".to_owned());
  }
  let session = room.session.clone().ok_or("missing session id")?;
  let target = match agent.as_str() {
    "claude" => "claude-code",
    "codex" => "codex",
    "opencode" => "opencode",
    "agy" => "agy",
    _ => return Err("unknown agent".to_owned()),
  };
  let backend = backend_of(&app)?;
  let room_for_check = room.clone();
  let local = blocking(move || Ok(local_switch_room(&backend.rooms()?, &room_for_check))).await?;
  if !local {
    return Err("Switch agent is available for local runner sessions only".to_owned());
  }
  let runner = app.try_state::<crate::runner::Runner>().ok_or("the runner is not available")?.inner().clone();
  let result = blocking(move || runner.switch_plain(&session, target, &model)).await;
  let _ = tauri::Emitter::emit_to(&app, LABEL, "manager://resync", ());
  result
}

#[tauri::command]
pub async fn manager_stop<R: Runtime>(app: AppHandle<R>, room: RoomRef, force: bool) -> Result<StopOutcome, String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.stop(&room, force)).await
}

#[tauri::command]
pub async fn manager_remove<R: Runtime>(app: AppHandle<R>, room: RoomRef) -> Result<(), String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.remove(&room)).await
}

fn relay_of<R: Runtime>(app: &AppHandle<R>) -> Result<Arc<dyn relay::port::RelayPort>, String> {
  app.try_state::<ManagerState>().map(|m| m.relay.clone()).ok_or_else(|| "the manager chat is not running".to_owned())
}

fn trust_changed<R: Runtime>(app: &AppHandle<R>) {
  let _ = tauri::Emitter::emit_to(app, LABEL, "manager://trust", ());
}

#[tauri::command]
pub async fn manager_trust_state<R: Runtime>(app: AppHandle<R>) -> Result<relay::port::TrustState, String> {
  let relay = relay_of(&app)?;
  blocking(move || relay.trust_state()).await
}

#[tauri::command]
pub async fn manager_permit_answer<R: Runtime>(window: tauri::WebviewWindow<R>, app: AppHandle<R>, card_id: String, choice: relay::permit::PermitAnswer, confirmed: bool) -> Result<(), String> {
  if window.label() != LABEL {
    return Err("not allowed from this window".to_owned());
  }
  let relay = relay_of(&app)?;
  blocking(move || relay.answer_permit(&card_id, choice, confirmed)).await
}

#[tauri::command]
pub async fn manager_poll_answer<R: Runtime>(window: tauri::WebviewWindow<R>, app: AppHandle<R>, room: backend::RoomRef, card_id: String, answers: Vec<tmgr_ipc::chat::PollPick>) -> Result<(), String> {
  if window.label() != LABEL {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  blocking(move || backend.poll_answer(&room, &card_id, &answers)).await
}

#[tauri::command]
pub async fn manager_permit_refresh<R: Runtime>(window: tauri::WebviewWindow<R>, app: AppHandle<R>, card_id: String) -> Result<(), String> {
  if window.label() != LABEL {
    return Err("not allowed from this window".to_owned());
  }
  let relay = relay_of(&app)?;
  blocking(move || relay.refresh_permit(&card_id)).await
}

#[tauri::command]
pub async fn manager_join_decide<R: Runtime>(app: AppHandle<R>, device_id: String, accept: bool) -> Result<(), String> {
  let relay = relay_of(&app)?;
  blocking(move || relay.decide_join(&device_id, accept)).await?;
  trust_changed(&app);
  Ok(())
}

#[tauri::command]
pub async fn manager_revoke_decide<R: Runtime>(app: AppHandle<R>, id: String, accept: bool) -> Result<(), String> {
  let relay = relay_of(&app)?;
  blocking(move || relay.decide_revoke(&id, accept)).await?;
  trust_changed(&app);
  Ok(())
}

#[tauri::command]
pub async fn manager_confirm_device_kind<R: Runtime>(app: AppHandle<R>, device_id: String, kind: String) -> Result<(), String> {
  let relay = relay_of(&app)?;
  blocking(move || relay.confirm_device_kind(&device_id, &kind)).await?;
  trust_changed(&app);
  Ok(())
}

#[tauri::command]
pub async fn manager_revoke<R: Runtime>(app: AppHandle<R>, device_id: String) -> Result<(), String> {
  let relay = relay_of(&app)?;
  blocking(move || relay.revoke(&device_id)).await?;
  trust_changed(&app);
  Ok(())
}

#[tauri::command]
pub async fn manager_reset_identity<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
  let relay = relay_of(&app)?;
  blocking(move || relay.reset_identity()).await?;
  clear_remote_activity(&app);
  trust_changed(&app);
  Ok(())
}

#[derive(serde::Serialize)]
pub struct JoinCodeView {
  code: String,
  qr: String,
  expires_at_ms: u64,
}

fn qr_data_url(text: &str) -> Result<String, String> {
  use base64::Engine;
  let code = qrcode::QrCode::new(text.as_bytes()).map_err(|_| "could not draw the QR code".to_owned())?;
  let svg = code.render::<qrcode::render::svg::Color>().min_dimensions(320, 320).quiet_zone(true).build();
  Ok(format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg)))
}

fn join_code_view(relay: &dyn relay::port::RelayPort) -> Result<JoinCodeView, String> {
  let code = relay.open_join_code()?;
  let expires_at_ms = tmgr_chat_relay::trust::decode_join_code(&code).map_err(|_| "could not read the join code".to_owned())?.exp_ms;
  let qr = qr_data_url(&code)?;
  Ok(JoinCodeView { code, qr, expires_at_ms })
}

#[tauri::command]
pub async fn manager_open_join_code<R: Runtime>(app: AppHandle<R>) -> Result<JoinCodeView, String> {
  let relay = relay_of(&app)?;
  blocking(move || join_code_view(relay.as_ref())).await
}

#[tauri::command]
pub async fn manager_close_join_code<R: Runtime>(app: AppHandle<R>, expires_at_ms: u64) -> Result<(), String> {
  let relay = relay_of(&app)?;
  blocking(move || relay.close_join_code(expires_at_ms)).await
}

#[tauri::command]
pub async fn manager_join_with_code<R: Runtime>(app: AppHandle<R>, code: String) -> Result<(), String> {
  let relay = relay_of(&app)?;
  blocking(move || relay.join_with_code(&code)).await?;
  trust_changed(&app);
  Ok(())
}

static PAIR_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[tauri::command]
pub async fn manager_pair_local_runner<R: Runtime>(app: AppHandle<R>) -> Result<pair::PairResult, String> {
  let relay = relay_of(&app)?;
  let runner = app.try_state::<crate::runner::Runner>().map(|r| r.inner().clone());
  let out = blocking(move || {
    let runner: Box<dyn local::ChatCall> = match runner {
      Some(r) => Box::new(r),
      None => Box::new(pair::NoRunner),
    };
    Ok(pair::pair_local_runner(relay.as_ref(), &*runner, &pair::CliSpawner, &PAIR_BUSY, pair::Timeouts::default()))
  })
  .await?;
  trust_changed(&app);
  Ok(out)
}

static FOLLOWERS_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[tauri::command]
pub async fn manager_connect_followers<R: Runtime>(app: AppHandle<R>) -> Result<Vec<followers::FollowerResult>, String> {
  let relay = relay_of(&app)?;
  let out = blocking(move || Ok(followers::connect_followers(relay.as_ref(), &followers::ProcLinkCli, &FOLLOWERS_BUSY))).await?;
  trust_changed(&app);
  Ok(out)
}

#[tauri::command]
pub async fn manager_followers() -> Result<Vec<followers::FollowerInfo>, String> {
  blocking(|| Ok(followers::followers(&followers::ProcLinkCli))).await
}

#[tauri::command]
pub async fn manager_machines<R: Runtime>(app: AppHandle<R>) -> Result<Vec<machines::MachineInfo>, String> {
  let relay = relay_of(&app)?;
  let runner = app.try_state::<crate::runner::Runner>().map(|r| r.inner().clone());
  blocking(move || {
    let local = runner.and_then(|r| local::LocalPort::machine(&local::RunnerLocal::new(Arc::new(r))).ok());
    Ok(machines::machines(local, machines::host_name(), relay.machine_indexes()))
  })
  .await
}

fn valid_card_id(id: &str) -> bool {
  id.strip_prefix("card_").is_some_and(|hex| hex.len() == 32 && hex.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

#[tauri::command]
pub async fn manager_spawn_card<R: Runtime>(app: AppHandle<R>, card_id: String) -> Result<serde_json::Value, String> {
  if !valid_card_id(&card_id) {
    return Err("invalid card id".to_owned());
  }
  let runner = app.try_state::<crate::runner::Runner>().ok_or_else(|| "the runner is not available".to_owned())?.inner().clone();
  blocking(move || runner.chat_call("spawn.card", serde_json::json!({ "card_id": card_id }))).await
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct SpawnEdit {
  pub cwd: String,
  pub mode: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub name: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub task: Option<String>,
}

fn request_sha256(request: &str) -> String {
  use sha2::{Digest, Sha256};
  Sha256::digest(request.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn decide_params(card_id: &str, request: &str, decision: &str, edit: Option<&SpawnEdit>) -> Result<serde_json::Value, String> {
  if !valid_card_id(card_id) {
    return Err("invalid card id".to_owned());
  }
  if !matches!(decision, "approve" | "reject" | "edit") {
    return Err("invalid decision".to_owned());
  }
  if !matches!((decision == "edit", edit.is_some()), (true, true) | (false, false)) {
    return Err("edit is required for, and only allowed with, the edit decision".to_owned());
  }
  if let Some(e) = edit {
    if e.cwd.trim().is_empty() || !matches!(e.mode.as_str(), "ask" | "accept-edits" | "bypass") {
      return Err("invalid edit".to_owned());
    }
  }
  let mut params = serde_json::json!({ "card_id": card_id, "req_sha256": request_sha256(request), "decision": decision });
  if let Some(e) = edit {
    params["edit"] = serde_json::to_value(e).map_err(|e| e.to_string())?;
  }
  Ok(params)
}

fn outdated(err: String) -> String {
  if err.to_lowercase().contains("unknown method") {
    "runner_outdated".to_owned()
  } else {
    err
  }
}

fn runner_of<R: Runtime>(app: &AppHandle<R>) -> Result<crate::runner::Runner, String> {
  app.try_state::<crate::runner::Runner>().map(|r| r.inner().clone()).ok_or_else(|| "the runner is not available".to_owned())
}

#[tauri::command]
pub async fn manager_remote_policy<R: Runtime>(window: tauri::WebviewWindow<R>, app: AppHandle<R>) -> Result<tmgr_ipc::api::RemotePolicyInfo, String> {
  if window.label() != LABEL {
    return Err("not allowed from this window".to_owned());
  }
  let runner = runner_of(&app)?;
  blocking(move || remote_policy::get(&runner)).await
}

#[tauri::command]
pub async fn manager_remote_policy_set<R: Runtime>(
  window: tauri::WebviewWindow<R>,
  app: AppHandle<R>,
  leader: String,
  ask: bool,
) -> Result<tmgr_ipc::api::RemotePolicyInfo, String> {
  if window.label() != LABEL {
    return Err("not allowed from this window".to_owned());
  }
  let runner = runner_of(&app)?;
  blocking(move || remote_policy::set_ask(&runner, &leader, ask)).await
}

#[tauri::command]
pub async fn manager_spawn_decide<R: Runtime>(
  window: tauri::WebviewWindow<R>,
  app: AppHandle<R>,
  card_id: String,
  request: String,
  decision: String,
  edit: Option<SpawnEdit>,
) -> Result<serde_json::Value, String> {
  if window.label() != LABEL {
    return Err("not allowed from this window".to_owned());
  }
  let params = decide_params(&card_id, &request, &decision, edit.as_ref())?;
  let runner = app.try_state::<crate::runner::Runner>().ok_or_else(|| "the runner is not available".to_owned())?.inner().clone();
  blocking(move || {
    if !runner.caps()?.iter().any(|c| c == tmgr_ipc::api::caps::SPAWN_DECIDE_V1) {
      return Err("runner_outdated".to_owned());
    }
    runner.chat_call("spawn.decide", params).map_err(outdated)
  })
  .await
}

#[cfg(test)]
mod tests {
  use super::{decide_params, local_switch_room, outdated, request_sha256, valid_card_id, RoomInfo, RoomRef, SpawnEdit};

  const CARD: &str = "card_0123456789abcdef0123456789abcdef";

  #[test]
  fn switch_room_must_belong_to_the_local_manager_machine() {
    let rooms: Vec<RoomInfo> = serde_json::from_value(serde_json::json!([
      {"room":{"kind":"manager","machine":"mx_local"},"title":"Manager","local":true},
      {"room":{"kind":"session","machine":"mx_local","session":"s_abcdefghij"},"title":"Local","local":true},
      {"room":{"kind":"session","machine":"mx_remote","session":"s_klmnopqrst"},"title":"Remote","local":true}
    ])).unwrap();
    let local: RoomRef = serde_json::from_value(serde_json::json!({"kind":"session","machine":"mx_local","session":"s_abcdefghij"})).unwrap();
    let remote: RoomRef = serde_json::from_value(serde_json::json!({"kind":"session","machine":"mx_remote","session":"s_klmnopqrst"})).unwrap();
    assert!(local_switch_room(&rooms, &local));
    assert!(!local_switch_room(&rooms, &remote));
  }

  fn edit() -> SpawnEdit {
    SpawnEdit { cwd: "/work".into(), mode: "ask".into(), name: None, task: Some("t".into()) }
  }

  #[test]
  fn hashes_request_bytes_as_lowercase_hex() {
    assert_eq!(request_sha256("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
  }

  #[test]
  fn decide_params_carry_the_hash_and_validate_inputs() {
    let p = decide_params(CARD, "abc", "approve", None).unwrap();
    assert_eq!(p["req_sha256"], request_sha256("abc"));
    assert_eq!(p["decision"], "approve");
    assert!(p.get("edit").is_none());
    assert!(decide_params("card_x", "abc", "approve", None).is_err());
    assert!(decide_params(CARD, "abc", "yes", None).is_err());
    assert!(decide_params(CARD, "abc", "approve", Some(&edit())).is_err());
    assert!(decide_params(CARD, "abc", "reject", Some(&edit())).is_err());
    assert!(decide_params(CARD, "abc", "edit", None).is_err());
    let p = decide_params(CARD, "abc", "edit", Some(&edit())).unwrap();
    assert_eq!(p["edit"], serde_json::json!({"cwd": "/work", "mode": "ask", "task": "t"}));
    let mut bad = edit();
    bad.mode = "default".into();
    assert!(decide_params(CARD, "abc", "edit", Some(&bad)).is_err());
    bad = edit();
    bad.cwd = " ".into();
    assert!(decide_params(CARD, "abc", "edit", Some(&bad)).is_err());
  }

  #[test]
  fn unknown_method_maps_to_runner_outdated() {
    assert_eq!(outdated("unknown method spawn.decide".into()), "runner_outdated");
    assert_eq!(outdated("card expired".into()), "card expired");
  }

  #[test]
  fn card_id_needs_prefix_and_32_lowercase_hex() {
    assert!(valid_card_id("card_0123456789abcdef0123456789abcdef"));
    assert!(!valid_card_id("card_0123456789ABCDEF0123456789abcdef"));
    assert!(!valid_card_id("card_0123456789abcdef0123456789abcde"));
    assert!(!valid_card_id("card_0123456789abcdef0123456789abcdef0"));
    assert!(!valid_card_id("0123456789abcdef0123456789abcdef"));
    assert!(!valid_card_id("card_0123456789abcdef0123456789abcdeg"));
    assert!(!valid_card_id(""));
  }

  fn working_event(machine: &str, session: &str, current: &str) -> super::ChatActivity {
    super::ChatActivity {
      v: 1,
      room: tmgr_ipc::chat::RoomRef { kind: tmgr_ipc::chat::RoomKind::Session, machine: machine.into(), session: Some(session.into()) },
      state: super::ActivityState::Working,
      current: Some(current.into()),
      used: vec![current.into()],
      calls: Vec::new(),
    }
  }

  #[test]
  fn activity_cache_retains_only_working_expires_remote_and_clears_by_source() {
    let cache = super::ActivityCache::default();
    let t0 = std::time::Instant::now();
    let local = working_event("mx_local", "s_1", "run_command");
    let remote = working_event("mx_remote", "s_2", "read_file");
    cache.record_at(&local, false, t0);
    cache.record_at(&remote, true, t0);
    assert_eq!(cache.snapshot_at(t0).len(), 2);

    let idle_local = super::ChatActivity { state: super::ActivityState::Idle, current: None, ..local.clone() };
    cache.record_at(&idle_local, false, t0);
    let snap = cache.snapshot_at(t0);
    assert_eq!(snap.len(), 1);
    assert_eq!(snap[0].room.machine, "mx_remote");

    cache.record_at(&local, false, t0);
    let after_ttl = t0 + super::REMOTE_ACTIVITY_TTL + std::time::Duration::from_secs(1);
    let snap = cache.snapshot_at(after_ttl);
    assert_eq!(snap.len(), 1);
    assert_eq!(snap[0].room.machine, "mx_local");

    let cleared = cache.clear_source(false);
    assert_eq!(cleared.len(), 1);
    assert_eq!(cleared[0].state, super::ActivityState::Idle);
    assert_eq!(cleared[0].room, local.room);
    assert!(cache.snapshot_at(after_ttl).is_empty());
  }

  #[test]
  fn manager_window_stays_on_its_own_page() {
    let dev = tauri::Url::parse("http://localhost:5173").unwrap();
    for ok in [
      "tauri://localhost/manager.html",
      "http://tauri.localhost/manager.html",
      "https://tauri.localhost/manager.html",
    ] {
      assert!(super::is_manager_url(&tauri::Url::parse(ok).unwrap(), None), "{ok}");
    }
    let dev_page = tauri::Url::parse("http://localhost:5173/manager.html").unwrap();
    assert!(super::is_manager_url(&dev_page, Some(&dev)));
    assert!(!super::is_manager_url(&dev_page, None));

    for bad in [
      "tauri://localhost/index.html",
      "http://localhost:5173/",
      "http://localhost:3000/manager.html",
      "http://localhost:3000/",
      "https://localhost:5173/manager.html",
      "http://tauri.localhost:8080/manager.html",
      "http://user@tauri.localhost/manager.html",
      "https://tmgr.dev/tmgrdev/tasks/11541",
      "https://www.youtube.com/embed/dQw4w9WgXcQ",
      "about:blank",
      "data:text/html,hi",
    ] {
      assert!(!super::is_manager_url(&tauri::Url::parse(bad).unwrap(), Some(&dev)), "{bad}");
    }
  }

  #[test]
  fn external_url_allowlist_accepts_only_http_https_and_mailto() {
    for ok in [
      "https://example.com/a?b=1#c",
      "http://localhost:3000/dashboard",
      "https://tmgr.dev/tmgrdev/tasks/11541",
      "mailto:team@tmgr.dev",
      "mailto:?subject=Hello",
    ] {
      assert!(super::validate_external_url(ok).is_ok(), "{ok}");
    }
    for bad in [
      "",
      "   ",
      "mailto:",
      "mailto:?",
      "mailto:?#fragment",
      "javascript:alert(1)",
      "data:text/html,<script>alert(1)</script>",
      "file:///etc/passwd",
      "tmgr://task/11541",
      "tel:+1234567890",
      "ssh://host",
      "/relative/path",
      "#anchor",
      "http://",
    ] {
      assert!(super::validate_external_url(bad).is_err(), "{bad}");
    }
    let too_long = format!("https://example.com/{}", "a".repeat(super::MAX_EXTERNAL_URL));
    assert!(super::validate_external_url(&too_long).is_err());
  }
}
