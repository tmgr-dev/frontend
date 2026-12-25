mod actions;
mod diff;
mod hub;
pub mod phone;
pub mod push;
mod server;
mod store;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;
use tmgr_ipc::actions::ActionResult;
use tmgr_ipc::decisions::{decisions_dir, Event, DB};

use diff::DiffGroups;
use hub::{pid_alive, Change, Hub};
use server::Server;
pub(crate) use store::AnswerIn;
use store::{CardView, MessageIn, PendingAction, PendingTaskComment, Store};

pub const LABEL: &str = "decisions";
pub const TRAY_ID: &str = "decisions";
const LIVENESS_EVERY: Duration = Duration::from_secs(15);

static OPEN: AtomicUsize = AtomicUsize::new(0);

pub fn open_count() -> usize {
  OPEN.load(Ordering::SeqCst)
}

pub struct Decisions {
  hub: Arc<Hub>,
  queue: Arc<push::Queue>,
  _server: Mutex<Option<Server>>,
}

fn hub_of<R: Runtime>(app: &AppHandle<R>) -> Result<Arc<Hub>, String> {
  app.try_state::<Decisions>().map(|d| d.hub.clone()).ok_or_else(|| "the decisions inbox is not running".to_owned())
}

fn focus_existing<R: Runtime>(app: &AppHandle<R>) -> bool {
  let Some(surface) = crate::screens::find(app, LABEL) else { return false };
  surface.reveal();
  true
}

pub fn window_path(card: Option<&str>) -> String {
  match card {
    Some(id) if tmgr_ipc::decisions::valid_card_id(id) => format!("decisions.html?card={id}"),
    _ => "decisions.html".to_owned(),
  }
}

pub fn focus_card<R: Runtime>(app: &AppHandle<R>, id: &str) {
  let existed = crate::screens::find(app, LABEL).is_some();
  crate::screens::show_at(app, crate::screens::Screen::Decisions, (!existed).then_some(id));
  if existed {
    let _ = app.emit_to(LABEL, "decisions://focus", json!({ "id": id }));
  }
}

#[cfg(target_os = "macos")]
pub fn docked_builder<R: Runtime>(app: &AppHandle<R>, card: Option<&str>) -> tauri::WebviewBuilder<R> {
  crate::with_app_child_handlers(crate::screens::child_builder(LABEL, &window_path(card)).disable_drag_drop_handler(), app)
}

pub(crate) fn open_window_at<R: Runtime>(app: &AppHandle<R>, card: Option<&str>) {
  if focus_existing(app) {
    return;
  }
  let builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(window_path(card).into()))
    .title(crate::native_i18n::tr(crate::native_i18n::Key::DecisionsWindow))
    .inner_size(1280.0, 820.0)
    .min_inner_size(980.0, 640.0)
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
    Err(e) => log::error!("[decisions] window failed: {e}"),
  }
}

fn on_change<R: Runtime>(app: &AppHandle<R>, change: &Change, count: usize) {
  OPEN.store(count, Ordering::SeqCst);
  let _ = app.emit_to(LABEL, "decisions://changed", json!({ "count": count }));
  let _ = app.emit_to("main", "decisions://changed", json!({ "count": count }));
  let _ = app.emit_to(crate::manager::LABEL, "decisions://changed", json!({ "count": count }));
  let _ = app.emit_to(crate::popover::LABEL, "decisions://changed", json!({ "count": count }));
  crate::tray::refresh_current(app);
  phone::on_hub_change(app);
  match change {
    Change::Created { id, title, body, meta, options } => {
      let seen = hub_of(app)
        .ok()
        .and_then(|hub| hub.get(id).ok())
        .map(|card| card.updated_ms.unwrap_or(card.created_ms));
      let toast = crate::toast::decision_toast(id, title, meta.clone(), options, seen);
      crate::toast::push_with_fallback(app, toast, (title.clone(), body.clone()));
    }
    Change::Finished(event) => {
      crate::toast::decision_answered(app, &event.card_id);
      spawn_route(app, event.card_id.clone(), (**event).clone());
    }
    Change::Reroute(event) => {
      spawn_route(app, event.card_id.clone(), (**event).clone());
    }
    Change::Updated => sync_toasts(app),
  }
}

fn sync_toasts<R: Runtime>(app: &AppHandle<R>) {
  if !crate::toast::has_decision_toasts(app) {
    return;
  }
  let Ok(cards) = hub_of(app).and_then(|hub| hub.list()) else { return };
  let open = cards
    .into_iter()
    .filter(|c| c.state == "open")
    .map(|c| {
      let options = c.options.iter().map(|o| (o.id.clone(), o.label.clone(), o.recommended)).collect();
      (c.id.clone(), (c.updated_ms.unwrap_or(c.created_ms), options))
    })
    .collect();
  crate::toast::sync_decisions(app, &open);
}

pub fn setup<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
  let dir = decisions_dir().map_err(|e| e.to_string())?;
  tmgr_ipc::dirs::ensure_private_dir(&dir).map_err(|e| e.to_string())?;
  let store = Store::open(&dir.join(DB))?;
  let handle = app.clone();
  let gh_dir = dir.clone();
  let exec: hub::Exec = Arc::new(move |action| match actions::Gh::resolve(&gh_dir) {
    Ok(gh) => actions::execute(&gh, action),
    Err(e) => actions::Outcome::failed(e),
  });
  let hub = Arc::new(
    Hub::new(store, Box::new(move |change, count| on_change(&handle, change, count)))
      .with_spool(dir.clone())
      .with_executor(exec),
  );
  OPEN.store(hub.open_count(), Ordering::SeqCst);
  hub.ingest_spool(&dir);
  let server = match Server::start(hub.clone(), &dir) {
    Ok(s) => Some(s),
    Err(e) => {
      log::error!("[decisions] receiver failed to start: {e}");
      None
    }
  };
  let queue = Arc::new(push::Queue::default());
  push::spawn_worker(app, Arc::downgrade(&hub), queue.clone());
  app.manage(Decisions { hub: hub.clone(), queue, _server: Mutex::new(server) });
  phone::setup(app, hub.clone(), &dir);
  crate::tray::refresh_current(app);

  let weak = Arc::downgrade(&hub);
  let spawned = std::thread::Builder::new().name("decisions-liveness".into()).spawn(move || loop {
    std::thread::sleep(LIVENESS_EVERY);
    let Some(hub) = weak.upgrade() else { break };
    hub.check_liveness(pid_alive);
  });
  if spawned.is_err() {
    log::warn!("[decisions] liveness thread failed to start");
  }
  Ok(())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
  tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

fn spawn_route<R: Runtime>(app: &AppHandle<R>, id: String, event: Event) {
  let app = app.clone();
  std::thread::spawn(move || {
    push::route(&app, &id, &event, None);
  });
}

#[tauri::command]
pub fn decisions_open_count() -> usize {
  open_count()
}

#[tauri::command]
pub async fn decisions_list<R: Runtime>(app: AppHandle<R>) -> Result<Vec<CardView>, String> {
  let hub = hub_of(&app)?;
  blocking(move || hub.list()).await
}

#[tauri::command]
pub async fn decisions_open_for_session<R: Runtime>(app: AppHandle<R>, session: String) -> Result<Vec<String>, String> {
  let hub = hub_of(&app)?;
  blocking(move || Ok(open_ids_for_session(hub.list()?.iter().map(|c| (c.id.as_str(), c.state.as_str(), c.source.runner_session.as_deref())), &session)))
    .await
}

fn open_ids_for_session<'a>(cards: impl Iterator<Item = (&'a str, &'a str, Option<&'a str>)>, session: &str) -> Vec<String> {
  cards.filter(|(_, state, runner)| *state == "open" && *runner == Some(session)).map(|(id, ..)| id.to_owned()).collect()
}

#[tauri::command]
pub fn decisions_focus_card<R: Runtime>(app: AppHandle<R>, id: String) -> Result<(), String> {
  if !tmgr_ipc::decisions::valid_card_id(&id) {
    return Err("invalid card id".into());
  }
  focus_card(&app, &id);
  Ok(())
}

#[tauri::command]
pub async fn decisions_get<R: Runtime>(app: AppHandle<R>, id: String) -> Result<CardView, String> {
  let hub = hub_of(&app)?;
  blocking(move || hub.get(&id)).await
}

#[tauri::command]
pub async fn decisions_answer<R: Runtime>(app: AppHandle<R>, id: String, answer: AnswerIn) -> Result<CardView, String> {
  let hub = hub_of(&app)?;
  let (event, view) = blocking(move || {
    let (event, _) = hub.answer_and_run(&id, answer)?;
    Ok((event, hub.get(&id)?))
  })
  .await?;
  spawn_route(&app, view.id.clone(), event);
  Ok(view)
}

#[tauri::command]
pub async fn decisions_dismiss_all<R: Runtime>(app: AppHandle<R>, ids: Vec<String>) -> Result<usize, String> {
  let hub = hub_of(&app)?;
  let events = blocking(move || hub.dismiss_cards(&ids)).await?;
  let count = events.len();
  if count > 0 {
    let app = app.clone();
    std::thread::spawn(move || {
      for event in events {
        push::route(&app, &event.card_id, &event, None);
      }
    });
  }
  Ok(count)
}

#[tauri::command]
pub async fn decisions_move_card<R: Runtime>(app: AppHandle<R>, id: String, position: String) -> Result<(), String> {
  let hub = hub_of(&app)?;
  blocking(move || hub.move_card(&id, &position).map(|_| ())).await
}

#[tauri::command]
pub async fn decisions_message<R: Runtime>(
  app: AppHandle<R>,
  id: String,
  message: MessageIn,
) -> Result<CardView, String> {
  let hub = hub_of(&app)?;
  let (event, view) = blocking(move || {
    let event = hub.message(&id, message)?;
    Ok((event, hub.get(&id)?))
  })
  .await?;
  spawn_route(&app, view.id.clone(), event);
  Ok(view)
}

#[tauri::command]
pub async fn decisions_diff<R: Runtime>(app: AppHandle<R>, id: String) -> Result<DiffGroups, String> {
  let hub = hub_of(&app)?;
  blocking(move || {
    let (card, patches) = hub.get_with_patches(&id)?;
    let repos: Vec<_> = card.diff.iter().chain(&card.diffs).cloned().collect();
    Ok(diff::groups(&repos, &patches))
  })
  .await
}

fn main_window_only<R: Runtime>(window: &tauri::Window<R>, command: &str) -> Result<(), String> {
  if window.label() != "main" {
    return Err(format!("{command} may only be called from the main window"));
  }
  Ok(())
}

#[tauri::command]
pub async fn decisions_pending_task_comments<R: Runtime>(
  app: AppHandle<R>,
  window: tauri::Window<R>,
) -> Result<Vec<PendingTaskComment>, String> {
  main_window_only(&window, "decisions_pending_task_comments")?;
  let hub = hub_of(&app)?;
  blocking(move || hub.pending_task_comments()).await
}

#[tauri::command]
pub async fn decisions_mark_task_comment<R: Runtime>(
  app: AppHandle<R>,
  window: tauri::Window<R>,
  card_id: String,
  seq: u64,
) -> Result<(), String> {
  main_window_only(&window, "decisions_mark_task_comment")?;
  let hub = hub_of(&app)?;
  blocking(move || hub.mark_task_comment(&card_id, seq)).await
}

#[tauri::command]
pub async fn decisions_skip_task_comment<R: Runtime>(
  app: AppHandle<R>,
  window: tauri::Window<R>,
  card_id: String,
  seq: u64,
  reason: String,
) -> Result<(), String> {
  main_window_only(&window, "decisions_skip_task_comment")?;
  let hub = hub_of(&app)?;
  blocking(move || hub.skip_task_comment(&card_id, seq, &reason)).await
}

#[tauri::command]
pub fn decisions_open_link<R: Runtime>(app: AppHandle<R>, url: String) -> Result<(), String> {
  let parsed = url::Url::parse(&url).map_err(|_| "invalid link".to_owned())?;
  if !matches!(parsed.scheme(), "http" | "https") {
    return Err("only http and https links open".to_owned());
  }
  app.opener().open_url(parsed.as_str(), None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn decisions_pending_actions<R: Runtime>(
  app: AppHandle<R>,
  window: tauri::Window<R>,
) -> Result<Vec<PendingAction>, String> {
  main_window_only(&window, "decisions_pending_actions")?;
  let hub = hub_of(&app)?;
  blocking(move || hub.pending_actions()).await
}

#[tauri::command]
pub async fn decisions_claim_action<R: Runtime>(
  app: AppHandle<R>,
  window: tauri::Window<R>,
  run_id: String,
) -> Result<PendingAction, String> {
  main_window_only(&window, "decisions_claim_action")?;
  let hub = hub_of(&app)?;
  blocking(move || hub.claim_action(&run_id)).await
}

#[tauri::command]
pub async fn decisions_finish_action<R: Runtime>(
  app: AppHandle<R>,
  window: tauri::Window<R>,
  run_id: String,
  result: ActionResult,
) -> Result<(), String> {
  main_window_only(&window, "decisions_finish_action")?;
  let hub = hub_of(&app)?;
  blocking(move || hub.finish_claimed_action(&run_id, result)).await
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct MeetingDecisionIn {
  pub key: String,
  pub title: String,
  pub context: Option<String>,
  pub question: Option<String>,
  #[serde(default)]
  pub facts: Vec<tmgr_ipc::decisions::Fact>,
  #[serde(default)]
  pub options: Vec<tmgr_ipc::decisions::Opt>,
  pub priority: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MeetingDecisionResult {
  pub id: String,
  pub fresh: bool,
  pub outcome: String,
}

#[tauri::command]
pub async fn recorder_send_decision<R: Runtime>(
  app: AppHandle<R>,
  window: tauri::Window<R>,
  input: MeetingDecisionIn,
) -> Result<MeetingDecisionResult, String> {
  main_window_only(&window, "recorder_send_decision")?;
  let key = input.key.trim().to_owned();
  if !key.starts_with("meeting-") || key.len() > 160 {
    return Err("meeting decision key must start with \"meeting-\"".into());
  }
  let title = input.title.trim().to_owned();
  if title.is_empty() {
    return Err("meeting decision title must not be empty".into());
  }
  let card = tmgr_ipc::decisions::CardIn {
    source: tmgr_ipc::decisions::Source {
      agent: "meeting-recorder".to_owned(),
      title: Some("Meeting Recorder".to_owned()),
      ..Default::default()
    },
    kind: "decision".to_owned(),
    blocking: false,
    title,
    context: input.context,
    question: input.question,
    facts: input.facts,
    options: input.options,
    key: Some(key),
    priority: input.priority,
    ..Default::default()
  };
  let hub = hub_of(&app)?;
  let created = blocking(move || hub.create_with(card, None)).await?;
  Ok(MeetingDecisionResult { id: created.id, fresh: created.fresh, outcome: created.outcome.to_owned() })
}

#[cfg(test)]
mod window_path_tests {
  use super::window_path;

  #[test]
  fn a_valid_card_id_goes_into_the_window_url_and_anything_else_is_dropped() {
    let id = format!("c_{}", "b".repeat(32));
    assert_eq!(window_path(Some(&id)), format!("decisions.html?card={id}"));
    assert_eq!(window_path(Some("../x?y")), "decisions.html");
    assert_eq!(window_path(None), "decisions.html");
  }
}

#[cfg(test)]
mod session_cards_tests {
  use super::open_ids_for_session;

  #[test]
  fn only_open_cards_of_that_runner_session_are_listed_in_order() {
    let cards = [("c1", "open", Some("s_a")), ("c2", "answered", Some("s_a")), ("c3", "open", Some("s_b")), ("c4", "open", None), ("c5", "open", Some("s_a"))];
    assert_eq!(open_ids_for_session(cards.into_iter(), "s_a"), vec!["c1", "c5"]);
  }
}
