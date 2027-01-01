pub mod agent_models;
pub mod alarms;
pub mod audit;
pub mod backend;
pub mod bridge;
pub mod composite;
pub mod files;
pub mod followers;
pub mod local;
pub mod machines;
pub mod open_in_app;
pub mod pair;
pub mod permit_policy;
pub mod presence;
pub mod relay;
pub mod remote_policy;
pub mod secret_drop;
pub mod spawn_pairing;
pub mod stt;
pub mod subagents;
pub mod tts;
pub mod voice_call;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Emitter, Listener, Manager, Runtime, Url, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;
use tmgr_ipc::chat::{ActivityState, ChatActivity};

use backend::{ChatMessage, HistoryParams, ManagerBackend, RoomInfo, RoomRef, SearchParams, SendParams, SlashCommand, StopOutcome, StubBackend};

pub const LABEL: &str = "manager";
pub const CHAT_WINDOW_PREFIX: &str = "manager-chat-";
pub const POPOUT_ROOMS_EVENT: &str = "manager://popout-rooms";
pub const TRAY_ID: &str = "manager";
pub const TITLE: &str = "Manager";
const MAX_ROOM_KEY_LEN: usize = 256;
const MAX_CHAT_WINDOW_TITLE_LEN: usize = 120;

pub(crate) fn is_manager_label(label: &str) -> bool {
  label == LABEL || label == "main" || label.starts_with(CHAT_WINDOW_PREFIX)
}

pub(crate) fn emit_to_manager_windows<R: Runtime, S: serde::Serialize + Clone>(
  app: &AppHandle<R>,
  event: &str,
  payload: S,
) {
  let _ = tauri::Emitter::emit_to(app, LABEL, event, payload.clone());
  let _ = tauri::Emitter::emit_to(app, "main", event, payload.clone());
  for label in app.webview_windows().keys() {
    if label.starts_with(CHAT_WINDOW_PREFIX) {
      let _ = tauri::Emitter::emit_to(app, label.as_str(), event, payload.clone());
    }
  }
}

fn emit_to_manager_hosts<R: Runtime, S: serde::Serialize + Clone>(
  app: &AppHandle<R>,
  event: &str,
  payload: S,
) {
  let _ = tauri::Emitter::emit_to(app, LABEL, event, payload.clone());
  let _ = tauri::Emitter::emit_to(app, "main", event, payload);
}

fn validate_room_key(room_key: &str) -> Result<&str, String> {
  if room_key.is_empty()
    || room_key.len() > MAX_ROOM_KEY_LEN
    || room_key.chars().any(char::is_control)
    || room_key.trim() != room_key
  {
    return Err("invalid room key".to_owned());
  }
  if let Some(machine) = room_key.strip_prefix("manager:") {
    if !machine.is_empty() && !machine.contains(':') {
      return Ok(room_key);
    }
    return Err("invalid room key".to_owned());
  }
  if let Some(rest) = room_key.strip_prefix("session:") {
    if let Some((machine, session)) = rest.split_once(':') {
      if !machine.is_empty() && !session.is_empty() {
        return Ok(room_key);
      }
    }
    return Err("invalid room key".to_owned());
  }
  Err("invalid room key".to_owned())
}

pub(crate) fn chat_window_label(room_key: &str) -> Result<String, String> {
  let key = validate_room_key(room_key)?;
  let digest = Sha256::digest(key.as_bytes());
  let mut hex = String::with_capacity(16);
  for byte in &digest[..8] {
    use std::fmt::Write as _;
    let _ = write!(&mut hex, "{byte:02x}");
  }
  Ok(format!("{CHAT_WINDOW_PREFIX}{hex}"))
}

fn chat_window_url(room_key: &str) -> Result<String, String> {
  let key = validate_room_key(room_key)?;
  let mut serializer = url::form_urlencoded::Serializer::new(String::new());
  serializer.append_pair("room", key);
  serializer.append_pair("popout", "1");
  Ok(format!("manager.html?{}", serializer.finish()))
}

fn format_chat_window_title(title: Option<&str>) -> String {
  let collapsed = title
    .unwrap_or("")
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ");
  if collapsed.is_empty() {
    return format!("TMGR \u{2014} {TITLE}");
  }
  let clipped: String = collapsed.chars().take(MAX_CHAT_WINDOW_TITLE_LEN).collect();
  format!("TMGR \u{2014} {clipped}")
}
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
        cleared.push(ChatActivity { v: 1, room: entry.event.room.clone(), state: ActivityState::Idle, current: None, used: Vec::new(), calls: Vec::new() });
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
  voice_call: Arc<voice_call::VoiceCallManager>,
  auth_notify: Arc<tokio::sync::Notify>,
}

pub(super) fn backend_of<R: Runtime>(app: &AppHandle<R>) -> Result<Arc<dyn ManagerBackend>, String> {
  app.try_state::<ManagerState>().map(|m| m.backend.clone()).ok_or_else(|| "the manager chat is not running".to_owned())
}

fn capture_target(rooms: &[RoomInfo], room: &RoomRef) -> Result<tmgr_usage::consent::ConsentAgent, String> {
  use tmgr_usage::consent::ConsentAgent;
  let info = rooms
    .iter()
    .find(|r| local_switch_room(rooms, room) && r.room == *room)
    .ok_or_else(|| "Reply capture can only be allowed for a session on this computer.".to_owned())?;
  let blocked = info.capture_blocked.ok_or_else(|| "Reply capture is not blocked in this room.".to_owned())?;
  Ok(match blocked.agent {
    tmgr_ipc::chat::CaptureAgent::Claude => ConsentAgent::Claude,
    tmgr_ipc::chat::CaptureAgent::Codex => ConsentAgent::Codex,
    tmgr_ipc::chat::CaptureAgent::Agy => ConsentAgent::Agy,
    tmgr_ipc::chat::CaptureAgent::Opencode => ConsentAgent::Opencode,
  })
}

fn local_switch_room(rooms: &[RoomInfo], room: &RoomRef) -> bool {
  let local_machine = rooms.iter().find(|r| r.room.kind == backend::RoomKind::Manager && r.local).map(|r| r.room.machine.as_str());
  local_machine == Some(room.machine.as_str()) && rooms.iter().any(|r| r.room == *room && r.local && r.room.kind == backend::RoomKind::Session)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
  tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

fn focus_existing<R: Runtime>(app: &AppHandle<R>) -> bool {
  let Some(surface) = crate::screens::find(app, LABEL) else {
    return false;
  };
  surface.reveal();
  true
}

const MAX_EXTERNAL_URL: usize = 8192;

pub(crate) fn is_manager_url(url: &Url, dev: Option<&Url>) -> bool {
  if url.path() != "/manager.html" || !url.username().is_empty() || url.password().is_some() {
    return false;
  }
  let is_dev = dev.is_some_and(|d| {
    d.scheme() == "http" && matches!(d.host_str(), Some("localhost") | Some("127.0.0.1")) && d.port().is_some() && (d.scheme(), d.host_str(), d.port()) == (url.scheme(), url.host_str(), url.port())
  });
  is_dev || matches!((url.scheme(), url.host_str(), url.port()), ("tauri", Some("localhost"), None) | ("http" | "https", Some("tauri.localhost"), None))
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
pub async fn manager_open_external_url<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, url: String) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let parsed = validate_external_url(&url)?;
  app.opener().open_url(parsed.as_str(), None::<&str>).map_err(|e| e.to_string())
}

const OPEN_CHAT_LINK_EVENT: &str = "open-chat-link";
const OPEN_CHAT_LINK_ACK_EVENT: &str = "open-chat-link-ack";
const CHAT_LINK_ACK_TIMEOUT: Duration = Duration::from_secs(4);
static CHAT_LINK_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(serde::Deserialize)]
struct ChatLinkAck {
  id: String,
  ok: bool,
}

async fn open_in_main<R: Runtime>(app: &AppHandle<R>, url: &str) -> bool {
  let id = CHAT_LINK_SEQ.fetch_add(1, Ordering::Relaxed).to_string();
  let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
  let tx = Mutex::new(Some(tx));
  let wanted = id.clone();
  let listener = app.listen(OPEN_CHAT_LINK_ACK_EVENT, move |event| {
    let Ok(ack) = serde_json::from_str::<ChatLinkAck>(event.payload()) else {
      return;
    };
    if ack.id != wanted {
      return;
    }
    if let Some(tx) = tx.lock().ok().and_then(|mut t| t.take()) {
      let _ = tx.send(ack.ok);
    }
  });
  let deadline = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) + CHAT_LINK_ACK_TIMEOUT.as_millis() as u64;
  let emitted = app.emit_to("main", OPEN_CHAT_LINK_EVENT, serde_json::json!({ "id": id, "url": url, "deadline": deadline }));
  let ok = match emitted {
    Ok(()) => matches!(tokio::time::timeout(CHAT_LINK_ACK_TIMEOUT, rx).await, Ok(Ok(true))),
    Err(_) => false,
  };
  app.unlisten(listener);
  ok
}

#[tauri::command]
pub async fn manager_open_app_link<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, url: String) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let trimmed = url.trim();
  let in_app = trimmed.len() <= MAX_EXTERNAL_URL && Url::parse(trimmed).is_ok_and(|u| crate::app_links::is_chat_app_link(&u));
  if in_app && open_in_main(&app, trimmed).await {
    return Ok(());
  }
  let parsed = validate_external_url(trimmed)?;
  app.opener().open_url(parsed.as_str(), None::<&str>).map_err(|e| e.to_string())
}

fn navigation_guard<R: Runtime>(app: &AppHandle<R>) -> impl Fn(&Url) -> bool + Send + 'static {
  let dev = crate::configured_dev_url(app);
  let nav_handle = app.clone();
  move |url| {
    if is_manager_url(url, dev.as_ref()) {
      return true;
    }
    if validate_external_url(url.as_str()).is_ok() {
      let _ = nav_handle.opener().open_url(url.as_str(), None::<&str>);
    }
    false
  }
}

fn new_window_guard<R: Runtime>(app: &AppHandle<R>) -> impl Fn(Url, tauri::webview::NewWindowFeatures) -> NewWindowResponse<R> + Send + 'static {
  let popup_handle = app.clone();
  move |url, _features| {
    if validate_external_url(url.as_str()).is_ok() {
      let _ = popup_handle.opener().open_url(url.as_str(), None::<&str>);
    }
    NewWindowResponse::Deny
  }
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
    .disable_drag_drop_handler()
    .background_throttling(BackgroundThrottlingPolicy::Disabled)
    .center();
  #[cfg(target_os = "macos")]
  let builder = builder.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
  let builder = builder.on_navigation(navigation_guard(app)).on_new_window(new_window_guard(app));
  match builder.build() {
    Ok(window) => {
      let _ = window.show();
      let _ = window.set_focus();
    }
    Err(e) => log::error!("[manager] window failed: {e}"),
  }
}

struct PopoutRooms {
  by_label: Mutex<std::collections::BTreeMap<String, String>>,
}

impl PopoutRooms {
  const fn new() -> Self {
    Self { by_label: Mutex::new(std::collections::BTreeMap::new()) }
  }

  #[cfg(test)]
  fn insert_if_live(&self, label: String, room_key: String, is_live: bool) -> (bool, Vec<String>) {
    let mut map = self.by_label.lock().unwrap_or_else(|e| e.into_inner());
    if !is_live {
      let removed = map.remove(&label).is_some();
      return (removed, Self::keys_from(&map));
    }
    let changed = map.insert(label, room_key.clone()).as_deref() != Some(room_key.as_str());
    (changed, Self::keys_from(&map))
  }

  fn insert_and_notify<R: Runtime>(&self, app: &AppHandle<R>, label: String, room_key: String) {
    let mut map = self.by_label.lock().unwrap_or_else(|e| e.into_inner());
    let changed = if app.get_webview_window(&label).is_none() {
      map.remove(&label).is_some()
    } else {
      map.insert(label, room_key.clone()).as_deref() != Some(room_key.as_str())
    };
    if changed {
      emit_to_manager_hosts(app, POPOUT_ROOMS_EVENT, Self::keys_from(&map));
    }
  }

  fn remove_and_notify<R: Runtime>(&self, app: &AppHandle<R>, label: &str) {
    let mut map = self.by_label.lock().unwrap_or_else(|e| e.into_inner());
    if map.remove(label).is_some() {
      emit_to_manager_hosts(app, POPOUT_ROOMS_EVENT, Self::keys_from(&map));
    }
  }

  #[cfg(test)]
  fn remove(&self, label: &str) -> (bool, Vec<String>) {
    let mut map = self.by_label.lock().unwrap_or_else(|e| e.into_inner());
    let removed = map.remove(label).is_some();
    (removed, Self::keys_from(&map))
  }

  fn reconcile_and_list<R: Runtime>(&self, app: &AppHandle<R>) -> Vec<String> {
    let mut map = self.by_label.lock().unwrap_or_else(|e| e.into_inner());
    let live: std::collections::HashSet<String> = app
      .webview_windows()
      .keys()
      .filter(|label| label.starts_with(CHAT_WINDOW_PREFIX))
      .cloned()
      .collect();
    let before = map.len();
    map.retain(|label, _| live.contains(label));
    let rooms = Self::keys_from(&map);
    if map.len() != before {
      emit_to_manager_hosts(app, POPOUT_ROOMS_EVENT, rooms.clone());
    }
    rooms
  }

  #[cfg(test)]
  fn reconcile(&self, live_labels: &std::collections::HashSet<String>) -> Vec<String> {
    let mut map = self.by_label.lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|label, _| live_labels.contains(label));
    Self::keys_from(&map)
  }

  fn keys_from(map: &std::collections::BTreeMap<String, String>) -> Vec<String> {
    let mut keys: Vec<String> = map.values().cloned().collect();
    keys.sort();
    keys.dedup();
    keys
  }
}

static POPOUT_ROOMS: PopoutRooms = PopoutRooms::new();

#[tauri::command]
pub fn manager_popout_rooms<R: Runtime>(
  app: AppHandle<R>,
  window: tauri::Webview<R>,
) -> Result<Vec<String>, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  Ok(POPOUT_ROOMS.reconcile_and_list(&app))
}

#[tauri::command]
pub async fn manager_open_chat_window<R: Runtime>(
  app: AppHandle<R>,
  window: tauri::Webview<R>,
  room_key: String,
  title: Option<String>,
) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let label = chat_window_label(&room_key)?;
  let window_title = format_chat_window_title(title.as_deref());

  if let Some(existing) = app.get_webview_window(&label) {
    let _ = existing.set_title(&window_title);
    let _ = existing.unminimize();
    let _ = existing.show();
    let _ = existing.set_focus();
    POPOUT_ROOMS.insert_and_notify(&app, label, room_key);
    return Ok(());
  }

  let url = WebviewUrl::App(chat_window_url(&room_key)?.into());
  log::info!("[manager-chat-window] open {label}");
  let builder = WebviewWindowBuilder::new(&app, &label, url)
    .title(&window_title)
    .inner_size(760.0, 820.0)
    .min_inner_size(480.0, 520.0)
    .resizable(true)
    .background_throttling(BackgroundThrottlingPolicy::Disabled)
    .center()
    .on_navigation(navigation_guard(&app))
    .on_new_window(new_window_guard(&app));
  let created = builder.build().map_err(|e| e.to_string())?;
  let destroy_app = app.clone();
  let destroy_label = label.clone();
  created.on_window_event(move |event| {
    if matches!(event, tauri::WindowEvent::Destroyed) {
      POPOUT_ROOMS.remove_and_notify(&destroy_app, &destroy_label);
    }
  });
  POPOUT_ROOMS.insert_and_notify(&app, label, room_key);
  let _ = created.show();
  let _ = created.set_focus();
  Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FocusRoomTarget {
  pub session: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub card_id: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub created_at_ms: Option<i64>,
}

static PENDING_ROOM: Mutex<Option<(FocusRoomTarget, Instant)>> = Mutex::new(None);

const FOCUS_ROOM_TTL: Duration = Duration::from_secs(10);

fn pending_room(session: &str) -> Result<String, String> {
  if !tmgr_ipc::proto::valid_session_id(session) {
    return Err("invalid session id".into());
  }
  Ok(session.to_owned())
}

fn valid_decision_card_id(s: &str) -> bool {
  s.strip_prefix("c_")
    .is_some_and(|r| r.len() == 32 && r.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

fn build_focus_room_target(
  session: &str,
  card_id: Option<String>,
  created_at_ms: Option<i64>,
) -> Result<FocusRoomTarget, String> {
  let session = pending_room(session)?;
  let card_id = card_id.filter(|id| valid_decision_card_id(id));
  Ok(FocusRoomTarget { session, card_id, created_at_ms })
}

fn local_session_room(rooms: &[RoomInfo], session: &str) -> bool {
  rooms.iter().any(|r| r.room.session.as_deref() == Some(session) && local_switch_room(rooms, &r.room))
}

#[tauri::command]
pub async fn manager_focus_room<R: Runtime>(
  app: AppHandle<R>,
  session: String,
  card_id: Option<String>,
  created_at_ms: Option<i64>,
) -> Result<(), String> {
  let target = build_focus_room_target(&session, card_id, created_at_ms)?;
  let backend = backend_of(&app)?;
  let found = blocking(move || backend.rooms().map(|rooms| local_session_room(&rooms, &session))).await?;
  if !found {
    return Err("This session has no chat room.".into());
  }
  let existed = crate::screens::find(&app, LABEL).is_some() || crate::screens::main_window(&app).is_some();
  *PENDING_ROOM.lock().unwrap_or_else(|e| e.into_inner()) = Some((target.clone(), Instant::now()));
  crate::screens::show(&app, crate::screens::Screen::Manager);
  if existed {
    emit_to_manager_hosts(&app, "manager://focus-room", &target);
  }
  let app = app.clone();
  std::thread::spawn(move || {
    std::thread::sleep(Duration::from_millis(2000));
    emit_to_manager_hosts(&app, "manager://focus-room", &target);
  });
  Ok(())
}

#[tauri::command]
pub fn manager_take_focus_room() -> Option<FocusRoomTarget> {
  PENDING_ROOM.lock().unwrap_or_else(|e| e.into_inner()).take().filter(|(_, at)| at.elapsed() < FOCUS_ROOM_TTL).map(|(target, _)| target)
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StagedDraft {
  pub room: RoomRef,
  pub text: String,
}

static PENDING_DRAFTS: Mutex<std::collections::VecDeque<(StagedDraft, Instant)>> = Mutex::new(std::collections::VecDeque::new());
const STAGED_DRAFT_TTL: Duration = Duration::from_secs(15);
const MAX_STAGED_DRAFT_BYTES: usize = 65_536;
const MAX_PENDING_DRAFTS: usize = 16;

fn validate_staged_draft(room: RoomRef, text: String) -> Result<StagedDraft, String> {
  if room.machine.trim().is_empty() {
    return Err("invalid machine id".into());
  }
  if let Some(session) = room.session.as_deref() {
    if !tmgr_ipc::proto::valid_session_id(session) {
      return Err("invalid session id".into());
    }
  }
  if text.trim().is_empty() {
    return Err("draft text is empty".into());
  }
  if text.len() > MAX_STAGED_DRAFT_BYTES {
    return Err("draft text is too large".into());
  }
  Ok(StagedDraft { room, text })
}

fn enqueue_staged_draft(queue: &mut std::collections::VecDeque<(StagedDraft, Instant)>, draft: StagedDraft, now: Instant) {
  queue.retain(|(_, at)| now.saturating_duration_since(*at) < STAGED_DRAFT_TTL);
  while queue.len() >= MAX_PENDING_DRAFTS {
    queue.pop_front();
  }
  queue.push_back((draft, now));
}

fn dequeue_staged_draft(queue: &mut std::collections::VecDeque<(StagedDraft, Instant)>, now: Instant) -> Option<StagedDraft> {
  while let Some((draft, at)) = queue.pop_front() {
    if now.saturating_duration_since(at) < STAGED_DRAFT_TTL {
      return Some(draft);
    }
  }
  None
}

#[tauri::command]
pub async fn manager_stage_draft<R: Runtime>(webview: tauri::Webview<R>, app: AppHandle<R>, room: RoomRef, text: String) -> Result<(), String> {
  let label = webview.label();
  if label != LABEL && label != crate::terminal::LABEL && label != "main" {
    return Err("not allowed from this window".to_owned());
  }
  let draft = validate_staged_draft(room, text)?;
  let existed = crate::screens::find(&app, LABEL).is_some() || crate::screens::main_window(&app).is_some();
  enqueue_staged_draft(&mut PENDING_DRAFTS.lock().unwrap_or_else(|e| e.into_inner()), draft, Instant::now());
  crate::screens::show(&app, crate::screens::Screen::Manager);
  if existed {
    emit_to_manager_hosts(&app, "manager://stage-draft", ());
  }
  let app = app.clone();
  std::thread::spawn(move || {
    std::thread::sleep(Duration::from_millis(1500));
    emit_to_manager_hosts(&app, "manager://stage-draft", ());
  });
  Ok(())
}

#[tauri::command]
pub fn manager_take_staged_draft<R: Runtime>(webview: tauri::Webview<R>) -> Result<Option<StagedDraft>, String> {
  let label = webview.label();
  if label != LABEL && label != "main" {
    return Err("not allowed from this window".to_owned());
  }
  Ok(dequeue_staged_draft(&mut PENDING_DRAFTS.lock().unwrap_or_else(|e| e.into_inner()), Instant::now()))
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
          crate::recorder_overlay::on_manager_message(&handle, &message);
          emit_to_manager_windows(&handle, "manager://message", message);
        },
        move |event| {
          local_cache.record(&event, false);
          emit_to_manager_windows(&activity_handle, "manager://activity", event);
        },
        move || {
          emit_to_manager_windows(&resync_handle, "manager://resync", ());
        },
        move || {
          for cleared in disconnect_cache.clear_source(false) {
            emit_to_manager_windows(&disconnect_handle, "manager://activity", cleared);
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
        let message = composite::without_mention(message);
        crate::recorder_overlay::on_manager_message(&handle, &message);
        emit_to_manager_windows(&handle, "manager://message", message);
      },
      move |receipt| {
        emit_to_manager_windows(&receipt_handle, "manager://receipt", receipt);
      },
      move |event| {
        remote_cache.record(&event, true);
        emit_to_manager_windows(&remote_activity_handle, "manager://activity", event);
      },
      move || trust_changed(&trust_handle),
      move || {
        emit_to_manager_windows(&resync_handle, "manager://resync", ());
      },
      move || manager_window_visible(&visible_handle),
    );
  }
  let voice_call = Arc::new(voice_call::VoiceCallManager::new());
  let auth_notify = Arc::new(tokio::sync::Notify::new());
  app.manage(ManagerState { backend, relay, switch, presence, activity, voice_call, auth_notify });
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

fn presence_of<R: Runtime>(window: &tauri::Webview<R>, app: &AppHandle<R>) -> Result<Option<Arc<presence::Presence>>, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  app.try_state::<ManagerState>().map(|m| m.presence.clone()).ok_or_else(|| "the manager chat is not running".to_owned())
}

#[tauri::command]
pub async fn manager_presence_status<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>) -> Result<Option<presence::PresenceStatus>, String> {
  let p = presence_of(&window, &app)?;
  blocking(move || Ok(p.map(|p| p.status()))).await
}

#[tauri::command]
pub async fn manager_presence_setup<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>) -> Result<usize, String> {
  let p = presence_of(&window, &app)?.ok_or_else(|| "Desktop approvals need macOS".to_owned())?;
  let relay = relay_of(&app)?;
  blocking(move || {
    p.setup()?;
    relay.publish_presence()
  })
  .await
}

#[tauri::command]
pub async fn manager_presence_publish<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>) -> Result<usize, String> {
  presence_of(&window, &app)?.ok_or_else(|| "Desktop approvals need macOS".to_owned())?;
  let relay = relay_of(&app)?;
  blocking(move || relay.publish_presence()).await
}

#[tauri::command]
pub async fn manager_presence_lock<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>) -> Result<(), String> {
  if let Some(p) = presence_of(&window, &app)? {
    p.lock_now();
  }
  Ok(())
}

fn manager_window_visible<R: Runtime>(app: &AppHandle<R>) -> bool {
  if crate::screens::is_screen_visible(app, crate::screens::Screen::Manager) {
    return true;
  }
  if crate::screens::find(app, LABEL).is_some_and(|w| w.is_visible() && !w.is_minimized()) {
    return true;
  }
  app.webview_windows().iter().any(|(label, w)| {
    label.starts_with(CHAT_WINDOW_PREFIX)
      && w.is_visible().unwrap_or(false)
      && !w.is_minimized().unwrap_or(false)
  })
}

#[tauri::command]
pub async fn manager_set_relay_auth<R: Runtime>(app: AppHandle<R>, token: String, user_id: u64, api_base: String) -> Result<(), String> {
  let auth = relay::auth::RelayAuth::new(token, user_id, &api_base)?;
  let (switch, auth_notify) = {
    let state = app.try_state::<ManagerState>().ok_or_else(|| "the manager chat is not running".to_owned())?;
    (state.switch.clone(), state.auth_notify.clone())
  };
  blocking(move || {
    switch.set_auth(auth);
    Ok(())
  })
  .await?;
  auth_notify.notify_waiters();
  trust_changed(&app);
  emit_to_manager_windows(&app, "manager://resync", ());
  Ok(())
}

fn clear_remote_activity<R: Runtime>(app: &AppHandle<R>) {
  if let Some(state) = app.try_state::<ManagerState>() {
    for cleared in state.activity.clear_source(true) {
      emit_to_manager_windows(app, "manager://activity", cleared);
    }
  }
}

#[tauri::command]
pub async fn manager_clear_relay_auth<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
  let (switch, auth_notify) = {
    let state = app.try_state::<ManagerState>().ok_or_else(|| "the manager chat is not running".to_owned())?;
    (state.switch.clone(), state.auth_notify.clone())
  };
  blocking(move || {
    switch.clear();
    Ok(())
  })
  .await?;
  auth_notify.notify_waiters();
  clear_remote_activity(&app);
  trust_changed(&app);
  emit_to_manager_windows(&app, "manager://resync", ());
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
  let (machine, session) = (params.room.machine.clone(), params.room.session.clone());
  let sent = blocking(move || backend.send(params)).await;
  if let Err(e) = &sent {
    log::warn!("[manager] send failed (machine {machine}, session {}): {e}", session.as_deref().unwrap_or("manager"));
  }
  sent
}

const RECORDER_HANDOFF_MAX_CHARS: usize = 16_000;

#[tauri::command]
pub async fn recorder_manager_rooms<R: Runtime>(
  app: AppHandle<R>,
  window: tauri::Window<R>,
) -> Result<Vec<RoomInfo>, String> {
  if window.label() != "main" {
    return Err("recorder_manager_rooms may only be called from the main window".into());
  }
  manager_rooms(app).await
}

#[tauri::command]
pub async fn recorder_manager_send<R: Runtime>(
  app: AppHandle<R>,
  window: tauri::Window<R>,
  mut params: SendParams,
) -> Result<ChatMessage, String> {
  if window.label() != "main" {
    return Err("recorder_manager_send may only be called from the main window".into());
  }
  if params.body_md.chars().count() > RECORDER_HANDOFF_MAX_CHARS {
    return Err("meeting handoff message is too long".into());
  }
  let trimmed = params.body_md.trim().to_owned();
  if trimmed.is_empty() {
    return Err("meeting handoff message must not be empty".into());
  }
  params.body_md = trimmed;
  manager_send(app, params).await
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

#[tauri::command]
pub async fn manager_get_blob<R: Runtime>(app: AppHandle<R>, room: RoomRef, sha256: String) -> Result<tauri::ipc::Response, String> {
  let backend = backend_of(&app)?;
  let bytes = blocking(move || backend.blob_get(&room, &sha256)).await?;
  Ok(tauri::ipc::Response::new(bytes))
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
pub async fn manager_submit_draft<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, room: RoomRef, expected_fingerprint: String) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  let res = blocking(move || backend.submit_draft(&room, &expected_fingerprint)).await;
  emit_to_manager_windows(&app, "manager://resync", ());
  res
}

#[tauri::command]
pub async fn manager_clear_draft<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, room: RoomRef, expected_fingerprint: String) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  let res = blocking(move || backend.clear_draft(&room, &expected_fingerprint)).await;
  emit_to_manager_windows(&app, "manager://resync", ());
  res
}

#[tauri::command]
pub async fn manager_dismiss_question<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, room: RoomRef, question_id: String) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  let res = blocking(move || backend.dismiss_question(&room, &question_id)).await;
  emit_to_manager_windows(&app, "manager://resync", ());
  res
}

#[tauri::command]
pub async fn manager_dismiss_all_questions<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, room: RoomRef) -> Result<usize, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  let res = blocking(move || backend.dismiss_all_questions(&room)).await;
  emit_to_manager_windows(&app, "manager://resync", ());
  res
}

#[tauri::command]
pub async fn manager_resolve_dialog<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  room: RoomRef,
  dialog_id: String,
  option_index: Option<u8>,
  cancel: Option<bool>,
) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  let res = blocking(move || backend.resolve_dialog(&room, &dialog_id, option_index, cancel)).await;
  emit_to_manager_windows(&app, "manager://resync", ());
  res
}

#[tauri::command]
pub async fn manager_allow_capture<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, room: RoomRef) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  let agent = blocking(move || capture_target(&backend.rooms()?, &room)).await?;
  let res = crate::usage::grant_agent(agent).await;
  emit_to_manager_windows(&app, "manager://resync", ());
  res
}

#[tauri::command]
pub async fn manager_artifact_list<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, room: RoomRef) -> Result<Vec<tmgr_ipc::artifacts::ArtifactSummary>, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  blocking(move || backend.artifact_list(&room)).await
}

#[tauri::command]
pub async fn manager_artifact_read<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  room: RoomRef,
  name: String,
  version: Option<u32>,
) -> Result<tmgr_ipc::artifacts::ArtifactDocument, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  blocking(move || backend.artifact_read(&room, &name, version)).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn manager_artifact_write<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  room: RoomRef,
  name: String,
  content: String,
  mime: Option<String>,
  summary: Option<String>,
  expected_version: Option<u32>,
) -> Result<tmgr_ipc::artifacts::ArtifactDocument, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  let res = blocking(move || backend.artifact_write(&room, &name, &content, mime.as_deref(), summary.as_deref(), expected_version)).await;
  if res.is_ok() {
    emit_to_manager_windows(&app, "manager://resync", ());
  }
  res
}

#[tauri::command]
pub async fn manager_artifact_versions<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, room: RoomRef, name: String) -> Result<tmgr_ipc::artifacts::ArtifactVersionsResult, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  blocking(move || backend.artifact_versions(&room, &name)).await
}

#[tauri::command]
pub async fn manager_artifact_rollback<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  room: RoomRef,
  name: String,
  target_version: u32,
  expected_version: Option<u32>,
  summary: Option<String>,
) -> Result<tmgr_ipc::artifacts::ArtifactDocument, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  let res = blocking(move || backend.artifact_rollback(&room, &name, target_version, expected_version, summary.as_deref())).await;
  if res.is_ok() {
    emit_to_manager_windows(&app, "manager://resync", ());
  }
  res
}

fn agent_to_profile(agent: &str) -> Option<&'static str> {
  match agent {
    "claude" | "claude-code" => Some("claude-code"),
    "codex" => Some("codex"),
    "opencode" => Some("opencode"),
    "agy" => Some("agy"),
    "cursor-agent" => Some("cursor-agent"),
    "aider" => Some("aider"),
    _ => None,
  }
}

#[tauri::command]
pub async fn manager_agent_models<R: Runtime>(app: AppHandle<R>, agent: String, room: Option<RoomRef>) -> Result<Vec<agent_models::ModelChoice>, String> {
  if let Some(room) = room {
    let backend = backend_of(&app)?;
    let room_for_check = room.clone();
    let is_local = blocking(move || Ok(local_switch_room(&backend.rooms()?, &room_for_check))).await.unwrap_or(false);
    if !is_local {
      let profile = agent_to_profile(&agent).ok_or_else(|| "unknown agent".to_owned())?;
      let relay = relay_of(&app)?;
      let machine = room.machine;
      let models = blocking(move || Ok(relay.switch_models_for(&machine, profile))).await?;
      return Ok(
        models
          .into_iter()
          .map(|value| {
            let label = if value == "default" { "Default".to_owned() } else { value.clone() };
            agent_models::ModelChoice { value, label }
          })
          .collect(),
      );
    }
  }
  let home = app.path().home_dir().ok();
  blocking(move || agent_models::load(&agent, home.as_deref())).await
}

#[tauri::command]
pub async fn manager_folder_projects<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, machine: String) -> Result<tmgr_ipc::folders::FolderProjectsResult, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  blocking(move || backend.folder_projects(&machine)).await
}

#[tauri::command]
pub async fn manager_folder_browse<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, machine: String, dir: String) -> Result<tmgr_ipc::folders::FolderBrowseResult, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  blocking(move || backend.folder_browse(&machine, &dir)).await
}

#[tauri::command]
pub async fn manager_folder_worktrees<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  machine: String,
  repo: Option<String>,
) -> Result<tmgr_ipc::folders::FolderWorktreesResult, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  blocking(move || backend.folder_worktrees(&machine, repo.as_deref())).await
}

#[tauri::command]
pub async fn manager_folder_pin<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, machine: String, path: String) -> Result<tmgr_ipc::folders::FolderPinResult, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  blocking(move || backend.folder_pin(&machine, &path)).await
}

#[tauri::command]
pub async fn manager_folder_unpin<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, machine: String, path: String) -> Result<tmgr_ipc::folders::FolderPinResult, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  blocking(move || backend.folder_unpin(&machine, &path)).await
}

#[tauri::command]
pub async fn manager_folder_mkdir<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  machine: String,
  parent: String,
  name: String,
) -> Result<tmgr_ipc::folders::FolderMkdirResult, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  blocking(move || backend.folder_mkdir(&machine, &parent, &name)).await
}

#[tauri::command]
pub async fn manager_folder_create_worktree<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  machine: String,
  repo: String,
  branch: String,
) -> Result<tmgr_ipc::folders::FolderCreateWorktreeResult, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  blocking(move || backend.folder_create_worktree(&machine, &repo, &branch)).await
}

#[tauri::command]
pub async fn manager_switch_agent<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  room: RoomRef,
  agent: String,
  model: String,
  keep_bypass: Option<bool>,
) -> Result<serde_json::Value, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  if room.kind != backend::RoomKind::Session {
    return Err("select an agent session".to_owned());
  }
  let session = room.session.clone().ok_or("missing session id")?;
  let target = agent_to_profile(&agent).ok_or_else(|| "unknown agent".to_owned())?;
  let keep_bypass = keep_bypass.unwrap_or(false);
  let backend = backend_of(&app)?;
  let room_for_check = room.clone();
  let local = blocking(move || Ok(local_switch_room(&backend.rooms()?, &room_for_check))).await?;
  if !local {
    let relay = relay_of(&app)?;
    let next_id = blocking(move || relay.switch_session(&room, target, &model, keep_bypass)).await?;
    emit_to_manager_windows(&app, "manager://resync", ());
    return Ok(serde_json::json!({ "new_session": { "id": next_id } }));
  }
  let runner = app.try_state::<crate::runner::Runner>().ok_or("the runner is not available")?.inner().clone();
  let result = blocking(move || runner.switch_plain(&session, target, &model, keep_bypass)).await?;
  emit_to_manager_windows(&app, "manager://resync", ());
  serde_json::to_value(result).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn manager_stop<R: Runtime>(app: AppHandle<R>, room: RoomRef, force: bool) -> Result<StopOutcome, String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.stop(&room, force)).await
}

#[tauri::command]
pub async fn manager_interrupt<R: Runtime>(app: AppHandle<R>, room: RoomRef) -> Result<(), String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.interrupt(&room)).await
}

#[tauri::command]
pub async fn manager_lifecycle<R: Runtime>(
  app: AppHandle<R>,
  room: RoomRef,
  op: backend::LifecycleOp,
  no_sandbox: Option<bool>,
  bypass: Option<bool>,
) -> Result<RoomRef, String> {
  let backend = backend_of(&app)?;
  let opts = backend::LifecycleOpts { no_sandbox: no_sandbox.unwrap_or(false), bypass: bypass.unwrap_or(false) };
  blocking(move || backend.lifecycle(&room, op, opts)).await
}

#[tauri::command]
pub async fn manager_remove<R: Runtime>(app: AppHandle<R>, room: RoomRef) -> Result<(), String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.remove(&room)).await
}

#[tauri::command]
pub async fn manager_rename<R: Runtime>(app: AppHandle<R>, room: RoomRef, name: String) -> Result<(), String> {
  let backend = backend_of(&app)?;
  blocking(move || backend.rename(&room, &name)).await
}

pub(crate) fn relay_of<R: Runtime>(app: &AppHandle<R>) -> Result<Arc<dyn relay::port::RelayPort>, String> {
  app.try_state::<ManagerState>().map(|m| m.relay.clone()).ok_or_else(|| "the manager chat is not running".to_owned())
}

fn trust_changed<R: Runtime>(app: &AppHandle<R>) {
  emit_to_manager_windows(app, "manager://trust", ());
}

#[tauri::command]
pub async fn manager_trust_state<R: Runtime>(app: AppHandle<R>) -> Result<relay::port::TrustState, String> {
  let relay = relay_of(&app)?;
  blocking(move || relay.trust_state()).await
}

#[tauri::command]
pub async fn manager_permit_answer<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, card_id: String, choice: relay::permit::PermitAnswer, confirmed: bool) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let relay = relay_of(&app)?;
  blocking(move || relay.answer_permit(&card_id, choice, confirmed)).await
}

#[tauri::command]
pub async fn manager_poll_answer<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  room: backend::RoomRef,
  card_id: String,
  answers: Vec<tmgr_ipc::chat::PollPick>,
) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let backend = backend_of(&app)?;
  blocking(move || backend.poll_answer(&room, &card_id, &answers)).await
}

#[tauri::command]
pub async fn manager_permit_refresh<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, card_id: String) -> Result<(), String> {
  if !is_manager_label(window.label()) {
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

#[tauri::command]
pub async fn manager_session_subagents(session: String) -> Result<Vec<subagents::SubagentNode>, String> {
  blocking(move || Ok(subagents::inspect_session_subagents(&session))).await
}

fn valid_card_id(id: &str) -> bool {
  id.strip_prefix("card_").is_some_and(|hex| hex.len() == 32 && hex.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SpawnProfile {
  pub id: String,
  pub label: String,
  pub bypass: bool,
  pub builtin: bool,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagerSpawnReq {
  pub agent: String,
  pub machine: String,
  pub folder: String,
  #[serde(default)]
  pub name: String,
  #[serde(default)]
  pub task: String,
  #[serde(default)]
  pub prompt: String,
  #[serde(default)]
  pub model: Option<String>,
  #[serde(default)]
  pub no_sandbox: bool,
  #[serde(default)]
  pub bypass: bool,
  #[serde(default)]
  pub permission_cards: bool,
  #[serde(default)]
  pub checkpoints: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ManagerSpawnRes {
  pub state: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub session_id: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub card_id: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub warning: Option<String>,
}

const BUILTIN_SPAWN_PROFILES: [(&str, &str, bool); 6] =
  [("claude-code", "Claude Code", true), ("codex", "Codex", true), ("opencode", "opencode", true), ("agy", "Antigravity CLI", true), ("cursor-agent", "Cursor CLI", false), ("aider", "Aider", false)];

fn valid_profile_id(id: &str) -> bool {
  let b = id.as_bytes();
  (1..=32).contains(&b.len()) && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit()) && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-' || *c == b'_')
}

pub(crate) fn canonical_profile_id(agent: &str) -> &str {
  match agent.trim() {
    "claude" => "claude-code",
    other => other,
  }
}

fn user_agents_dir(home: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
  if let Some(dir) = std::env::var_os("TMGR_AGENTS_DIR").filter(|v| !v.is_empty()) {
    return Some(std::path::PathBuf::from(dir));
  }
  if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
    return Some(std::path::PathBuf::from(xdg).join("tmgr").join("agents"));
  }
  home.map(|h| h.join(".config").join("tmgr").join("agents"))
}

fn parse_toml_string_field(text: &str, key: &str) -> Option<String> {
  let mut in_root = true;
  for line in text.lines() {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
      continue;
    }
    if trimmed.starts_with('[') {
      in_root = false;
      continue;
    }
    if !in_root {
      continue;
    }
    let Some((k, rest)) = trimmed.split_once('=') else {
      continue;
    };
    if k.trim() != key {
      continue;
    }
    let val = rest.trim();
    if let Some(inner) = val.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
      return Some(inner.to_owned());
    }
    if let Some(inner) = val.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
      return Some(inner.to_owned());
    }
  }
  None
}

fn parse_toml_has_bypass(text: &str) -> bool {
  let mut in_modes = false;
  for line in text.lines() {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
      continue;
    }
    if trimmed.starts_with('[') {
      in_modes = trimmed == "[modes]" || trimmed == "[permission_modes]";
      continue;
    }
    if in_modes {
      if let Some((k, rest)) = trimmed.split_once('=') {
        if k.trim() == "bypass" && rest.trim().starts_with('[') && !rest.trim().starts_with("[]") {
          return true;
        }
      }
    }
  }
  false
}

pub(crate) fn load_spawn_profiles(dir: Option<&std::path::Path>) -> Vec<SpawnProfile> {
  let mut out: Vec<SpawnProfile> = BUILTIN_SPAWN_PROFILES.iter().map(|(id, label, bypass)| SpawnProfile { id: (*id).to_owned(), label: (*label).to_owned(), bypass: *bypass, builtin: true }).collect();
  let Some(dir) = dir else {
    return out;
  };
  let Ok(entries) = std::fs::read_dir(dir) else {
    return out;
  };
  let mut paths: Vec<std::path::PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().and_then(|s| s.to_str()) == Some("toml")).take(50).collect();
  paths.sort();
  for path in paths {
    let Ok(meta) = std::fs::metadata(&path) else {
      continue;
    };
    if !meta.is_file() || meta.len() > 64 * 1024 {
      continue;
    }
    let Ok(text) = std::fs::read_to_string(&path) else {
      continue;
    };
    let Some(id) = parse_toml_string_field(&text, "id").filter(|id| valid_profile_id(id)) else {
      continue;
    };
    let label = parse_toml_string_field(&text, "name").map(|s| s.chars().filter(|c| !c.is_control()).take(64).collect::<String>()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| id.clone());
    let bypass = parse_toml_has_bypass(&text);
    if let Some(existing) = out.iter_mut().find(|p| p.id == id) {
      existing.label = label;
      existing.bypass = bypass;
    } else {
      out.push(SpawnProfile { id, label, bypass, builtin: false });
    }
  }
  out
}

fn expand_tilde_path(raw: &str, home: Option<&std::path::Path>) -> Result<std::path::PathBuf, String> {
  let trimmed = raw.trim();
  if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
    return Err("folder is required".to_owned());
  }
  if trimmed == "~" {
    return home.map(std::path::Path::to_path_buf).ok_or_else(|| "cannot resolve ~ without a home directory".to_owned());
  }
  if let Some(rest) = trimmed.strip_prefix("~/") {
    return home.map(|h| h.join(rest)).ok_or_else(|| "cannot resolve ~ without a home directory".to_owned());
  }
  Ok(std::path::PathBuf::from(trimmed))
}

fn sanitize_single_line(s: &str, max: usize) -> String {
  s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

pub(crate) fn build_local_run_req(req: &ManagerSpawnReq, home: Option<&std::path::Path>) -> Result<tmgr_ipc::api::RunCreateReq, String> {
  let profile = canonical_profile_id(&req.agent);
  if !valid_profile_id(profile) {
    return Err("invalid agent profile".to_owned());
  }
  let expanded = expand_tilde_path(&req.folder, home)?;
  if !expanded.is_absolute() {
    return Err("folder must be an absolute path or start with ~".to_owned());
  }
  let canon = std::fs::canonicalize(&expanded).map_err(|_| "folder does not exist".to_owned())?;
  if !canon.is_dir() {
    return Err("folder is not a directory".to_owned());
  }
  let cwd = canon.to_str().ok_or_else(|| "folder path is not valid UTF-8".to_owned())?.to_owned();
  let task = req.task.trim();
  if task.chars().count() > 128 || task.chars().any(char::is_control) {
    return Err("task must be at most 128 printable characters".to_owned());
  }
  let raw_name = req.name.trim();
  if raw_name.chars().count() > 64 || raw_name.chars().any(char::is_control) {
    return Err("name must be at most 64 printable characters".to_owned());
  }
  let name = if !raw_name.is_empty() {
    Some(raw_name.to_owned())
  } else if !task.is_empty() {
    let fallback = sanitize_single_line(task, 64);
    (!fallback.is_empty()).then_some(fallback)
  } else {
    None
  };
  let raw_prompt = req.prompt.trim();
  let prompt = match (task.is_empty(), raw_prompt.is_empty()) {
    (true, true) => None,
    (true, false) => Some(raw_prompt.to_owned()),
    (false, true) => Some(format!("Work on {}", sanitize_single_line(task, 128))),
    (false, false) => Some(format!("Work on {}\n\n{raw_prompt}", sanitize_single_line(task, 128))),
  };
  let model = req.model.as_deref().map(str::trim).filter(|m| !m.is_empty() && *m != "default").map(str::to_owned);
  if let Some(m) = &model {
    if m.len() > 128 || m.chars().any(char::is_control) {
      return Err("invalid model".to_owned());
    }
  }
  Ok(tmgr_ipc::api::RunCreateReq {
    profile: profile.to_owned(),
    task: None,
    cwd,
    name,
    model,
    cols: 120,
    rows: 32,
    bundle: None,
    bundle_sha256: None,
    cwd_pin: None,
    origin: None,
    permission_mode: req.bypass.then(|| "bypass".to_owned()),
    start_key: None,
    clone_of: None,
    clones: Vec::new(),
    trust_cwd: None,
    trust_via_repo: None,
    agent_work: false,
    cloud: None,
    unattended: false,
    exe_pin: None,
    argv_sha256: None,
    team: None,
    parent_session: None,
    finish_marker: false,
    no_sandbox: req.no_sandbox.then(tmgr_ipc::api::NoSandbox::default),
    external_resume: None,
    permission_cards: req.permission_cards,
    checkpoints: req.checkpoints,
    manager: false,
    prompt,
    spawn_card: None,
  })
}

pub(crate) fn build_remote_spawn_params(req: &ManagerSpawnReq) -> Result<serde_json::Value, String> {
  let profile = canonical_profile_id(&req.agent);
  if !BUILTIN_SPAWN_PROFILES.iter().any(|(id, _, _)| *id == profile) {
    return Err("remote sessions support built-in agents only".to_owned());
  }
  if !tmgr_ipc::mgr_rpc::valid_machine_id(&req.machine) {
    return Err("invalid machine id".to_owned());
  }
  let cwd = req.folder.trim();
  if cwd.is_empty() || cwd.len() > 4096 || cwd.chars().any(char::is_control) {
    return Err("folder on the remote machine is required".to_owned());
  }
  let mut params = serde_json::json!({
    "machine": req.machine,
    "profile": profile,
    "cwd": cwd,
    "permission_mode": if req.bypass { "bypass" } else { "ask" },
  });
  if req.no_sandbox {
    params["no_sandbox"] = serde_json::json!(true);
  }
  if req.permission_cards {
    params["permission_cards"] = serde_json::json!(true);
  }
  if req.checkpoints {
    params["checkpoints"] = serde_json::json!(true);
  }
  if let Some(model) = req.model.as_deref().map(str::trim).filter(|m| !m.is_empty() && *m != "default") {
    if model.len() > 128 || model.chars().any(char::is_control) {
      return Err("invalid model".to_owned());
    }
    params["model"] = serde_json::json!(model);
  }
  let name = req.name.trim();
  if !name.is_empty() {
    if name.chars().count() > 64 || name.chars().any(char::is_control) {
      return Err("name must be at most 64 printable characters".to_owned());
    }
    params["name"] = serde_json::json!(name);
  }
  let task = req.task.trim();
  if !task.is_empty() {
    if task.chars().count() > 128 || task.chars().any(char::is_control) {
      return Err("task must be at most 128 printable characters".to_owned());
    }
    params["task"] = serde_json::json!(task);
  }
  let prompt = req.prompt.trim();
  if !prompt.is_empty() {
    if prompt.len() > tmgr_ipc::manager::limits::REMOTE_PROMPT_MAX {
      return Err("prompt is too long for a remote session".to_owned());
    }
    if !tmgr_ipc::manager::remote_prompt_ok(prompt) {
      return Err(tmgr_ipc::manager::REMOTE_PROMPT_CHARS.to_owned());
    }
    params["prompt"] = serde_json::json!(prompt);
  }
  Ok(params)
}

#[tauri::command]
pub async fn manager_available_agents<R: Runtime>(app: AppHandle<R>) -> Result<Vec<agent_models::ManagerAgentOption>, String> {
  let home = app.path().home_dir().ok();
  blocking(move || Ok(agent_models::available_manager_agents(home.as_deref()))).await
}

#[tauri::command]
pub async fn manager_start<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  agent: String,
  top: Option<bool>,
  restart: Option<bool>,
) -> Result<tmgr_ipc::chat::StartManagerRes, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  if !matches!(agent.as_str(), "claude-code" | "codex" | "agy") {
    return Err("agent must be claude-code, codex or agy".to_owned());
  }
  let runner = runner_of(&app)?;
  let req = tmgr_ipc::chat::StartManagerReq { agent, top, restart: restart.unwrap_or(false) };
  let params = serde_json::to_value(&req).map_err(|e| e.to_string())?;
  let res = blocking(move || {
    let reply = runner
      .chat_call_within(
        tmgr_ipc::chat::method::START_MANAGER,
        params,
        std::time::Duration::from_secs(95),
      )
      .map_err(outdated)?;
    serde_json::from_value::<tmgr_ipc::chat::StartManagerRes>(reply)
      .map_err(|e| format!("unexpected runner reply: {e}"))
  })
  .await;
  if res.is_ok() {
    emit_to_manager_windows(&app, "manager://resync", ());
  }
  res
}

#[tauri::command]
pub async fn manager_spawn_profiles<R: Runtime>(app: AppHandle<R>) -> Result<Vec<SpawnProfile>, String> {
  let home = app.path().home_dir().ok();
  blocking(move || Ok(load_spawn_profiles(user_agents_dir(home.as_deref()).as_deref()))).await
}

#[tauri::command]
pub async fn manager_spawn_session<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, req: ManagerSpawnReq) -> Result<ManagerSpawnRes, String> {
  let label = window.label();
  if !is_manager_label(label) && label != crate::terminal::LABEL {
    return Err("not allowed from this window".to_owned());
  }
  let runner = runner_of(&app)?;
  let home = app.path().home_dir().ok();
  let res = blocking(move || {
    let local_id = local::LocalPort::machine(&local::RunnerLocal::new(Arc::new(runner.clone()))).ok();
    let is_local = req.machine == "local" || local_id.as_deref() == Some(req.machine.as_str());
    if is_local {
      let run_req = build_local_run_req(&req, home.as_deref())?;
      let params = serde_json::to_value(&run_req).map_err(|e| e.to_string())?;
      let reply = runner.chat_call(tmgr_ipc::api::method::RUNS_CREATE, params)?;
      let info: tmgr_ipc::api::SessionInfo = serde_json::from_value(reply).map_err(|e| format!("unexpected runner reply: {e}"))?;
      Ok(ManagerSpawnRes { state: "started".to_owned(), session_id: Some(info.id), card_id: None, warning: None })
    } else {
      let params = build_remote_spawn_params(&req)?;
      let reply = runner.chat_call(tmgr_ipc::chat::method::PROPOSE_REMOTE_SPAWN, params).map_err(outdated)?;
      let card_id = reply.get("card_id").and_then(|v| v.as_str()).map(str::to_owned);
      Ok(ManagerSpawnRes { state: "proposed".to_owned(), session_id: None, card_id, warning: None })
    }
  })
  .await;
  if res.is_ok() {
    emit_to_manager_windows(&app, "manager://resync", ());
  }
  res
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
pub async fn manager_remote_policy<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>) -> Result<tmgr_ipc::api::RemotePolicyInfo, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let runner = runner_of(&app)?;
  blocking(move || remote_policy::get(&runner)).await
}

#[tauri::command]
pub async fn manager_remote_policy_set<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, leader: String, ask: bool) -> Result<tmgr_ipc::api::RemotePolicyInfo, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let runner = runner_of(&app)?;
  blocking(move || remote_policy::set_ask(&runner, &leader, ask)).await
}

#[tauri::command]
pub async fn manager_permit_policy<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>) -> Result<tmgr_ipc::api::PermitPolicyInfo, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let runner = runner_of(&app)?;
  blocking(move || permit_policy::get(&runner)).await
}

#[tauri::command]
pub async fn manager_permit_policy_set<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, desktop: String) -> Result<tmgr_ipc::api::PermitPolicyInfo, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let runner = runner_of(&app)?;
  blocking(move || permit_policy::set(&runner, &desktop, &presence::confirm_desktop_all)).await
}

#[tauri::command]
pub async fn manager_spawn_sign<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>, card_id: String) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let relay = relay_of(&app)?;
  blocking(move || relay.sign_spawn_card(&card_id)).await
}

#[tauri::command]
pub async fn manager_spawn_decide<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  card_id: String,
  request: String,
  decision: String,
  edit: Option<SpawnEdit>,
) -> Result<serde_json::Value, String> {
  if !is_manager_label(window.label()) {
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
  use super::{decide_params, local_session_room, local_switch_room, outdated, pending_room, request_sha256, valid_card_id, RoomInfo, RoomRef, SpawnEdit};

  const CARD: &str = "card_0123456789abcdef0123456789abcdef";

  #[test]
  fn switch_room_must_belong_to_the_local_manager_machine() {
    let rooms: Vec<RoomInfo> = serde_json::from_value(serde_json::json!([
      {"room":{"kind":"manager","machine":"mx_local"},"title":"Manager","local":true},
      {"room":{"kind":"session","machine":"mx_local","session":"s_abcdefghij"},"title":"Local","local":true},
      {"room":{"kind":"session","machine":"mx_remote","session":"s_klmnopqrst"},"title":"Remote","local":true}
    ]))
    .unwrap();
    let local: RoomRef = serde_json::from_value(serde_json::json!({"kind":"session","machine":"mx_local","session":"s_abcdefghij"})).unwrap();
    let remote: RoomRef = serde_json::from_value(serde_json::json!({"kind":"session","machine":"mx_remote","session":"s_klmnopqrst"})).unwrap();
    assert!(local_switch_room(&rooms, &local));
    assert!(!local_switch_room(&rooms, &remote));
  }

  #[test]
  fn a_session_room_is_found_by_its_runner_session_id_on_the_local_machine_only() {
    let rooms: Vec<RoomInfo> = serde_json::from_value(serde_json::json!([
      {"room":{"kind":"manager","machine":"mx_local"},"title":"Manager","local":true},
      {"room":{"kind":"session","machine":"mx_local","session":"s_abcdefghij"},"title":"Local","local":true},
      {"room":{"kind":"session","machine":"mx_remote","session":"s_klmnopqrst"},"title":"Remote","local":true}
    ]))
    .unwrap();
    assert!(local_session_room(&rooms, "s_abcdefghij"));
    assert!(!local_session_room(&rooms, "s_klmnopqrst"));
    assert!(!local_session_room(&rooms, "s_zzzzzzzzzz"));
  }

  #[test]
  fn focus_request_accepts_only_a_runner_session_id() {
    assert_eq!(pending_room("s_abcdefghij").unwrap(), "s_abcdefghij");
    assert!(pending_room("../x").is_err());
    assert!(pending_room("r9|claude:evil").is_err());

    let valid_card = format!("c_{}", "a".repeat(32));
    let target = super::build_focus_room_target("s_abcdefghij", Some(valid_card.clone()), Some(1_700_000_000_000)).unwrap();
    assert_eq!(target.session, "s_abcdefghij");
    assert_eq!(target.card_id.as_deref(), Some(valid_card.as_str()));
    assert_eq!(target.created_at_ms, Some(1_700_000_000_000));

    let sanitized = super::build_focus_room_target("s_abcdefghij", Some("../bad".into()), None).unwrap();
    assert_eq!(sanitized.card_id, None);
    assert_eq!(sanitized.created_at_ms, None);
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
      "tauri://localhost/manager.html?room=session%3Amac%3Asess-1&popout=1",
      "http://tauri.localhost/manager.html",
      "https://tauri.localhost/manager.html",
    ] {
      assert!(super::is_manager_url(&tauri::Url::parse(ok).unwrap(), None), "{ok}");
    }
    let dev_page = tauri::Url::parse("http://localhost:5173/manager.html").unwrap();
    assert!(super::is_manager_url(&dev_page, Some(&dev)));
    assert!(!super::is_manager_url(&dev_page, None));
    let dev_popout = tauri::Url::parse("http://localhost:5173/manager.html?room=manager%3Amac&popout=1").unwrap();
    assert!(super::is_manager_url(&dev_popout, Some(&dev)));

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
    for ok in ["https://example.com/a?b=1#c", "http://localhost:3000/dashboard", "https://tmgr.dev/tmgrdev/tasks/11541", "mailto:team@tmgr.dev", "mailto:?subject=Hello"] {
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

  #[test]
  fn load_spawn_profiles_includes_all_builtins_and_valid_user_profiles() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("custom.toml"), "id = \"my-cli\"\nname = \"My CLI\"\n[modes]\nbypass = [\"--yes\"]\n").unwrap();
    std::fs::write(dir.path().join("bad.toml"), "id = \"BAD ID!\"\nname = \"Bad\"\n").unwrap();
    let list = super::load_spawn_profiles(Some(dir.path()));
    let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["claude-code", "codex", "opencode", "agy", "cursor-agent", "aider", "my-cli"]);
    assert!(list.iter().find(|p| p.id == "agy").unwrap().bypass);
    assert!(list.iter().find(|p| p.id == "opencode").unwrap().bypass);
    assert!(!list.iter().find(|p| p.id == "cursor-agent").unwrap().bypass);
    let custom = list.iter().find(|p| p.id == "my-cli").unwrap();
    assert!(!custom.builtin && custom.bypass && custom.label == "My CLI");
  }

  #[test]
  fn build_local_run_req_propagates_task_model_and_switches() {
    let dir = tempfile::tempdir().unwrap();
    let req = super::ManagerSpawnReq {
      agent: "claude".into(),
      machine: "mx_local".into(),
      folder: dir.path().display().to_string(),
      name: String::new(),
      task: "TM-1181".into(),
      prompt: "fix it".into(),
      model: Some("claude-sonnet-4".into()),
      no_sandbox: true,
      bypass: true,
      permission_cards: true,
      checkpoints: true,
    };
    let out = super::build_local_run_req(&req, None).unwrap();
    assert_eq!(out.profile, "claude-code");
    assert_eq!(out.name.as_deref(), Some("TM-1181"));
    assert_eq!(out.prompt.as_deref(), Some("Work on TM-1181\n\nfix it"));
    assert_eq!(out.model.as_deref(), Some("claude-sonnet-4"));
    assert_eq!(out.permission_mode.as_deref(), Some("bypass"));
    assert!(out.no_sandbox.is_some());
    assert!(out.permission_cards);
  }

  #[test]
  fn build_remote_spawn_params_restricts_to_builtins_and_forwards_options() {
    let req = super::ManagerSpawnReq {
      agent: "codex".into(),
      machine: "mx_0123456789abcdef".into(),
      folder: "/srv/repo".into(),
      name: "remote-codex".into(),
      task: "TM-1181".into(),
      prompt: "hello".into(),
      model: Some("gpt-5.4".into()),
      no_sandbox: true,
      bypass: true,
      permission_cards: true,
      checkpoints: true,
    };
    let params = super::build_remote_spawn_params(&req).unwrap();
    assert_eq!(params["profile"], "codex");
    assert_eq!(params["permission_mode"], "bypass");
    assert_eq!(params["no_sandbox"], true);
    assert_eq!(params["model"], "gpt-5.4");
    assert_eq!(params["permission_cards"], true);
    assert_eq!(params["checkpoints"], true);

    let agy_remote = super::ManagerSpawnReq {
      agent: "agy".into(),
      permission_cards: false,
      model: Some("gemini-4-neon-medium".into()),
      ..req.clone()
    };
    let agy_params = super::build_remote_spawn_params(&agy_remote).unwrap();
    assert_eq!(agy_params["profile"], "agy");
    assert_eq!(agy_params["permission_mode"], "bypass");
    assert_eq!(agy_params["no_sandbox"], true);
    assert_eq!(agy_params["model"], "gemini-4-neon-medium");
    assert_eq!(agy_params["checkpoints"], true);
    assert_eq!(agy_params["prompt"], "hello");
    assert!(agy_params.get("permission_cards").is_none());

    let local_agy = super::ManagerSpawnReq {
      agent: "agy".into(),
      folder: "/tmp".into(),
      ..req.clone()
    };
    assert_eq!(super::build_local_run_req(&local_agy, None).unwrap().profile, "agy");

    let custom = super::ManagerSpawnReq { agent: "my-cli".into(), ..req };
    assert!(super::build_remote_spawn_params(&custom).is_err());
  }

  fn capture_fixture(rooms: serde_json::Value) -> Vec<RoomInfo> {
    serde_json::from_value(rooms).unwrap()
  }

  fn session_ref(machine: &str) -> RoomRef {
    serde_json::from_value(serde_json::json!({"kind":"session","machine":machine,"session":"s_abcdefghij"})).unwrap()
  }

  #[test]
  fn allow_capture_grants_the_agent_the_local_room_reports() {
    let rooms = capture_fixture(serde_json::json!([
      {"room":{"kind":"manager","machine":"mx_local"},"title":"Manager","local":true},
      {"room":{"kind":"session","machine":"mx_local","session":"s_abcdefghij"},"title":"Local","local":true,"capture_blocked":{"agent":"agy","state":"unset"}}
    ]));
    assert_eq!(super::capture_target(&rooms, &session_ref("mx_local")), Ok(tmgr_usage::consent::ConsentAgent::Agy));
  }

  #[test]
  fn allow_capture_rejects_a_local_flagged_room_of_another_machine() {
    let rooms = capture_fixture(serde_json::json!([
      {"room":{"kind":"manager","machine":"mx_local"},"title":"Manager","local":true},
      {"room":{"kind":"session","machine":"mx_remote","session":"s_abcdefghij"},"title":"Remote","local":true,"capture_blocked":{"agent":"codex","state":"denied"}}
    ]));
    assert!(super::capture_target(&rooms, &session_ref("mx_remote")).is_err());
  }

  #[test]
  fn allow_capture_rejects_when_the_local_machine_is_unknown() {
    let rooms = capture_fixture(serde_json::json!([
      {"room":{"kind":"session","machine":"mx_local","session":"s_abcdefghij"},"title":"Local","local":true,"capture_blocked":{"agent":"agy","state":"unset"}}
    ]));
    assert!(super::capture_target(&rooms, &session_ref("mx_local")).is_err());
  }

  #[test]
  fn allow_capture_rejects_a_room_of_another_machine() {
    let rooms = capture_fixture(serde_json::json!([
      {"room":{"kind":"session","machine":"mx_remote","session":"s_abcdefghij"},"title":"Remote","local":false,"capture_blocked":{"agent":"codex","state":"denied"}}
    ]));
    assert!(super::capture_target(&rooms, &session_ref("mx_remote")).is_err());
  }

  #[test]
  fn allow_capture_rejects_a_room_without_capture_blocked() {
    let rooms = capture_fixture(serde_json::json!([
      {"room":{"kind":"session","machine":"mx_local","session":"s_abcdefghij"},"title":"Local","local":true}
    ]));
    assert!(super::capture_target(&rooms, &session_ref("mx_local")).is_err());
  }

  #[test]
  fn allow_capture_rejects_a_room_that_is_not_a_session() {
    let rooms = capture_fixture(serde_json::json!([
      {"room":{"kind":"manager","machine":"mx_local"},"title":"Manager","local":true,"capture_blocked":{"agent":"claude","state":"unset"}}
    ]));
    let manager: RoomRef = serde_json::from_value(serde_json::json!({"kind":"manager","machine":"mx_local"})).unwrap();
    assert!(super::capture_target(&rooms, &manager).is_err());
  }

  #[test]
  fn validate_staged_draft_accepts_valid_room_and_rejects_invalid_inputs() {
    let valid: RoomRef = serde_json::from_value(serde_json::json!({"kind":"session","machine":"mx_local","session":"s_abcdefghij"})).unwrap();
    assert!(super::validate_staged_draft(valid.clone(), "hello".into()).is_ok());
    assert!(super::validate_staged_draft(valid.clone(), "   ".into()).is_err());
    assert!(super::validate_staged_draft(valid, "x".repeat(super::MAX_STAGED_DRAFT_BYTES + 1)).is_err());

    let bad_machine: RoomRef = serde_json::from_value(serde_json::json!({"kind":"manager","machine":"  "})).unwrap();
    assert!(super::validate_staged_draft(bad_machine, "hello".into()).is_err());

    let bad_session: RoomRef = serde_json::from_value(serde_json::json!({"kind":"session","machine":"mx_local","session":"../bad"})).unwrap();
    assert!(super::validate_staged_draft(bad_session, "hello".into()).is_err());

    let mut q = std::collections::VecDeque::new();
    let now = std::time::Instant::now();
    let r1: RoomRef = serde_json::from_value(serde_json::json!({"kind":"session","machine":"mx_local","session":"s_1111111111"})).unwrap();
    let r2: RoomRef = serde_json::from_value(serde_json::json!({"kind":"session","machine":"mx_local","session":"s_2222222222"})).unwrap();
    super::enqueue_staged_draft(&mut q, super::StagedDraft { room: r1.clone(), text: "first".into() }, now);
    super::enqueue_staged_draft(&mut q, super::StagedDraft { room: r2.clone(), text: "second".into() }, now);
    assert_eq!(super::dequeue_staged_draft(&mut q, now).unwrap().text, "first");
    assert_eq!(super::dequeue_staged_draft(&mut q, now).unwrap().text, "second");
    assert!(super::dequeue_staged_draft(&mut q, now).is_none());
  }

  #[test]
  fn manager_label_allows_main_and_popout_chat_windows_only() {
    assert!(super::is_manager_label("manager"));
    assert!(super::is_manager_label("main"));
    assert!(super::is_manager_label("manager-chat-0123456789abcdef"));
    assert!(!super::is_manager_label("terminal"));
    assert!(!super::is_manager_label("manager2"));
    assert!(!super::is_manager_label("task-1"));
    assert!(!super::is_manager_label("plugin-demo"));
  }

  #[test]
  fn chat_window_label_is_deterministic_sanitized_and_validated() {
    let a1 = super::chat_window_label("session:mac-1:sess_alpha").unwrap();
    let a2 = super::chat_window_label("session:mac-1:sess_alpha").unwrap();
    let b = super::chat_window_label("session:mac-1:sess_beta").unwrap();
    let m = super::chat_window_label("manager:mac-1").unwrap();
    assert_eq!(a1, a2);
    assert_ne!(a1, b);
    assert_ne!(a1, m);
    for lbl in [&a1, &b, &m] {
      assert!(lbl.starts_with(super::CHAT_WINDOW_PREFIX));
      assert!(lbl.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
    }

    for bad in [
      "",
      "   ",
      "manager:",
      "manager:a:b",
      "session:mac",
      "session:mac:",
      "session::sess",
      "other:mac:sess",
      "session:mac:bad\nline",
      "session:mac:sess\n",
      " session:mac:sess",
      "session:mac:sess ",
      &format!("{}session:mac:sess", " ".repeat(super::MAX_ROOM_KEY_LEN)),
      &format!("session:mac:{}", "a".repeat(super::MAX_ROOM_KEY_LEN)),
    ] {
      assert!(super::chat_window_label(bad).is_err(), "{bad:?}");
    }
  }

  #[test]
  fn chat_window_url_encodes_room_and_sets_popout() {
    let url = super::chat_window_url("session:mac-1:sess/a+b").unwrap();
    assert_eq!(url, "manager.html?room=session%3Amac-1%3Asess%2Fa%2Bb&popout=1");
  }

  #[test]
  fn chat_window_title_formats_and_falls_back() {
    assert_eq!(super::format_chat_window_title(Some("  Fix   bug\n#42  ")), "TMGR \u{2014} Fix bug #42");
    assert_eq!(super::format_chat_window_title(Some("   ")), "TMGR \u{2014} Manager");
    assert_eq!(super::format_chat_window_title(None), "TMGR \u{2014} Manager");
  }

  #[test]
  fn popout_rooms_tracks_inserts_removes_and_reconciles() {
    let tracker = super::PopoutRooms::new();
    let live = std::collections::HashSet::new();
    assert!(tracker.reconcile(&live).is_empty());

    let (changed_dead, rooms) = tracker.insert_if_live("manager-chat-dead".into(), "session:mac:gone".into(), false);
    assert!(!changed_dead);
    assert!(rooms.is_empty());

    let (changed, rooms) = tracker.insert_if_live("manager-chat-aaaa".into(), "session:mac:sess-b".into(), true);
    assert!(changed);
    assert_eq!(rooms, vec!["session:mac:sess-b"]);

    let (changed_again, rooms) = tracker.insert_if_live("manager-chat-aaaa".into(), "session:mac:sess-b".into(), true);
    assert!(!changed_again);
    assert_eq!(rooms, vec!["session:mac:sess-b"]);

    let (changed2, rooms) = tracker.insert_if_live("manager-chat-bbbb".into(), "manager:mac".into(), true);
    assert!(changed2);
    assert_eq!(rooms, vec!["manager:mac", "session:mac:sess-b"]);

    let mut live = std::collections::HashSet::new();
    live.insert("manager-chat-bbbb".to_owned());
    assert_eq!(tracker.reconcile(&live), vec!["manager:mac"]);

    let (removed_missing, rooms) = tracker.remove("manager-chat-aaaa");
    assert!(!removed_missing);
    assert_eq!(rooms, vec!["manager:mac"]);

    let (removed, rooms) = tracker.remove("manager-chat-bbbb");
    assert!(removed);
    assert!(rooms.is_empty());
  }
}
