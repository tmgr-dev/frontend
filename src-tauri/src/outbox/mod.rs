use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;
use tmgr_ipc::outbox::{outbox_dir, validate_deep_link, OutboxCreateIn, OutboxItem, OutboxStore};

pub const LABEL: &str = "outbox";

static PENDING: AtomicUsize = AtomicUsize::new(0);
static EMIT_LOCK: Mutex<()> = Mutex::new(());

pub struct Outbox {
  store: Arc<OutboxStore>,
}

fn store_of<R: Runtime>(app: &AppHandle<R>) -> Result<Arc<OutboxStore>, String> {
  app
    .try_state::<Outbox>()
    .map(|o| o.store.clone())
    .ok_or_else(|| "the outbox store is not running".to_owned())
}

fn focus_existing<R: Runtime>(app: &AppHandle<R>) -> bool {
  let Some(surface) = crate::screens::find(app, LABEL) else { return false };
  surface.reveal();
  true
}

#[cfg(target_os = "macos")]
pub fn docked_builder<R: Runtime>(app: &AppHandle<R>) -> tauri::WebviewBuilder<R> {
  crate::with_app_child_handlers(crate::screens::child_builder(LABEL, "outbox.html").disable_drag_drop_handler(), app)
}

pub fn open_window<R: Runtime>(app: &AppHandle<R>) {
  if focus_existing(app) {
    return;
  }
  let builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("outbox.html".into()))
    .title("Outbox · TMGR")
    .inner_size(1240.0, 800.0)
    .min_inner_size(920.0, 600.0)
    .resizable(true)
    .disable_drag_drop_handler()
    .background_throttling(BackgroundThrottlingPolicy::Disabled)
    .center();
  #[cfg(target_os = "macos")]
  let builder = builder.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
  match crate::with_app_webview_handlers(builder, app).build() {
    Ok(window) => {
      let _ = window.show();
      let _ = window.set_focus();
    }
    Err(e) => log::error!("[outbox] window failed: {e}"),
  }
}

fn emit_changed<R: Runtime>(app: &AppHandle<R>, count: usize) {
  PENDING.store(count, Ordering::SeqCst);
  let payload = json!({ "count": count });
  let _ = app.emit_to(LABEL, "outbox://changed", payload.clone());
  let _ = app.emit_to("main", "outbox://changed", payload.clone());
  let _ = app.emit_to(crate::manager::LABEL, "outbox://changed", payload.clone());
  let _ = app.emit_to(crate::popover::LABEL, "outbox://changed", payload);
}

fn refresh_and_emit<R: Runtime>(app: &AppHandle<R>, store: &OutboxStore) {
  let _guard = EMIT_LOCK.lock().unwrap_or_else(|p| p.into_inner());
  if let Ok(count) = store.pending_count() {
    emit_changed(app, count);
  }
}

#[cfg(unix)]
fn start_notify_listener<R: Runtime>(app: AppHandle<R>, store: Arc<OutboxStore>) {
  use std::io::Read;
  use std::os::unix::fs::PermissionsExt;
  use std::os::unix::net::UnixListener;

  let sock_path = store.dir().join(tmgr_ipc::outbox::SOCK);
  let _ = std::fs::remove_file(&sock_path);
  let Ok(listener) = UnixListener::bind(&sock_path) else {
    log::warn!("[outbox] failed to bind notify socket at {}", sock_path.display());
    return;
  };
  let _ = std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600));
  std::thread::Builder::new()
    .name("outbox-notify".into())
    .spawn(move || {
      for stream in listener.incoming().flatten() {
        let mut s = stream;
        let mut buf = [0u8; 64];
        let _ = s.read(&mut buf);
        refresh_and_emit(&app, &store);
      }
    })
    .ok();
}

fn start_snooze_watcher<R: Runtime>(app: AppHandle<R>, store: Arc<OutboxStore>) {
  std::thread::Builder::new()
    .name("outbox-snooze-watcher".into())
    .spawn(move || loop {
      std::thread::sleep(std::time::Duration::from_secs(15));
      if matches!(store.wake_expired(), Ok(true)) {
        refresh_and_emit(&app, &store);
      }
    })
    .ok();
}

pub fn setup<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
  let dir = outbox_dir().map_err(|e| e.to_string())?;
  let store = Arc::new(OutboxStore::open(&dir)?);
  let initial = store.pending_count().unwrap_or(0);
  PENDING.store(initial, Ordering::SeqCst);
  #[cfg(unix)]
  start_notify_listener(app.clone(), store.clone());
  start_snooze_watcher(app.clone(), store.clone());
  app.manage(Outbox { store });
  Ok(())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
  tauri::async_runtime::spawn_blocking(f)
    .await
    .map_err(|e| format!("outbox worker failed: {e}"))?
}

pub fn validate_open_link(raw: &str) -> Result<url::Url, String> {
  let clean = validate_deep_link(raw)?;
  let parsed = url::Url::parse(&clean).map_err(|_| "invalid link".to_owned())?;
  if !matches!(parsed.scheme(), "http" | "https" | "tg" | "slack" | "mailto") {
    return Err("unsupported link scheme".to_owned());
  }
  Ok(parsed)
}

#[tauri::command]
pub async fn outbox_list<R: Runtime>(app: AppHandle<R>) -> Result<Vec<OutboxItem>, String> {
  let store = store_of(&app)?;
  let store_clone = store.clone();
  let (items, woken) = blocking(move || store_clone.list_with_woken()).await?;
  if woken {
    let count = items.iter().filter(|i| i.state == tmgr_ipc::outbox::OutboxState::Pending).count();
    emit_changed(&app, count);
  }
  Ok(items)
}

#[tauri::command]
pub async fn outbox_pending_count<R: Runtime>(app: AppHandle<R>) -> Result<usize, String> {
  let store = store_of(&app)?;
  let store_clone = store.clone();
  let (items, woken) = blocking(move || store_clone.list_with_woken()).await?;
  let count = items.iter().filter(|i| i.state == tmgr_ipc::outbox::OutboxState::Pending).count();
  if woken {
    emit_changed(&app, count);
  } else {
    PENDING.store(count, Ordering::SeqCst);
  }
  Ok(count)
}

#[tauri::command]
pub async fn outbox_create<R: Runtime>(app: AppHandle<R>, input: OutboxCreateIn) -> Result<OutboxItem, String> {
  let store = store_of(&app)?;
  let store_clone = store.clone();
  let item = blocking(move || store_clone.create(input)).await?;
  refresh_and_emit(&app, &store);
  Ok(item)
}

#[tauri::command]
pub async fn outbox_update_draft<R: Runtime>(
  app: AppHandle<R>,
  id: String,
  draft_text: String,
  active_variant_index: Option<usize>,
) -> Result<OutboxItem, String> {
  let store = store_of(&app)?;
  let store_clone = store.clone();
  let item = blocking(move || store_clone.update_draft(&id, draft_text, active_variant_index)).await?;
  refresh_and_emit(&app, &store);
  Ok(item)
}

#[tauri::command]
pub async fn outbox_mark_done<R: Runtime>(app: AppHandle<R>, id: String) -> Result<OutboxItem, String> {
  let store = store_of(&app)?;
  let store_clone = store.clone();
  let item = blocking(move || store_clone.mark_done(&id)).await?;
  refresh_and_emit(&app, &store);
  Ok(item)
}

#[tauri::command]
pub async fn outbox_snooze<R: Runtime>(app: AppHandle<R>, id: String, snoozed_until: i64) -> Result<OutboxItem, String> {
  let store = store_of(&app)?;
  let store_clone = store.clone();
  let item = blocking(move || store_clone.snooze(&id, snoozed_until)).await?;
  refresh_and_emit(&app, &store);
  Ok(item)
}

#[tauri::command]
pub async fn outbox_restore<R: Runtime>(app: AppHandle<R>, id: String) -> Result<OutboxItem, String> {
  let store = store_of(&app)?;
  let store_clone = store.clone();
  let item = blocking(move || store_clone.restore(&id)).await?;
  refresh_and_emit(&app, &store);
  Ok(item)
}

#[tauri::command]
pub async fn outbox_delete<R: Runtime>(app: AppHandle<R>, id: String) -> Result<bool, String> {
  let store = store_of(&app)?;
  let store_clone = store.clone();
  let removed = blocking(move || store_clone.delete(&id)).await?;
  if removed {
    refresh_and_emit(&app, &store);
  }
  Ok(removed)
}

#[tauri::command]
pub fn outbox_open_link<R: Runtime>(app: AppHandle<R>, url: String) -> Result<(), String> {
  let parsed = validate_open_link(&url)?;
  app.opener().open_url(parsed.as_str(), None::<&str>).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
  use super::validate_open_link;

  #[test]
  fn allows_expected_schemes_and_blocks_unsafe_ones() {
    assert!(validate_open_link("https://gitlab.com/org/repo/-/merge_requests/1").is_ok());
    assert!(validate_open_link("http://localhost:3000/channel/backend").is_ok());
    assert!(validate_open_link("tg://resolve?domain=alex_pm").is_ok());
    assert!(validate_open_link("slack://channel?team=T1&id=C1").is_ok());
    assert!(validate_open_link("mailto:alex@example.com").is_ok());

    assert!(validate_open_link("javascript:alert(1)").is_err());
    assert!(validate_open_link("file:///etc/passwd").is_err());
    assert!(validate_open_link("data:text/html,hi").is_err());
  }
}
