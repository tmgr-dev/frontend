use std::collections::HashMap;
use std::io::Write;
use std::net::SocketAddr;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde_json::json;
use tauri::{AppHandle, Manager, Runtime};
use tmgr_ipc::decisions::Event;
use tmgr_ipc::loopback::{self, HttpErr};

use super::hub::Hub;
use super::Decisions;

#[allow(unused_imports)]
pub use super::store::delivery_target;

const DELIVERY_MAX: usize = 4000;
const SOCK_DIRS: [&str; 2] = ["/tmp/cc-socks/", "/private/tmp/cc-socks/"];
const SOCK_TIMEOUT: Duration = Duration::from_millis(500);
const QUEUE_EVERY: Duration = Duration::from_secs(2);
const QUEUE_MAX: Duration = Duration::from_secs(2 * 3600);
const OPENCODE_TIMEOUT: Duration = Duration::from_millis(800);
const WAITING: &str = "Waiting for the agent's prompt";
const UNCONFIRMABLE: &str = "Can't confirm the agent's prompt";
const UNREAD: &str = "Waiting for the agent to read it";
pub const CHANGED: &str = "The agent session changed before delivery";
const PHONE_LABEL: &str = "Owner via phone: ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteOutcome {
  Listening,
  Sent,
  Queued,
  Undelivered,
  Skipped,
  TargetChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushErr {
  Gone,
  Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunErr {
  Busy,
  Gone,
  Other,
}

pub trait SocketSender {
  fn send(&self, endpoint: &str, token: &str, text: &str) -> Result<(), PushErr>;
}

pub trait OpencodeSender {
  fn send(&self, endpoint: &str, password: Option<&str>, session: &str, text: &str) -> Result<(), PushErr>;
}

pub trait RunnerSender {
  fn send_at_prompt(&self, session: &str, text: &str) -> Result<(), RunErr>;
}

fn flatten(s: &str) -> Option<String> {
  let flat: String = s
    .chars()
    .map(|c| if c.is_control() { ' ' } else { c })
    .collect::<String>()
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ");
  let flat: String = flat.chars().take(DELIVERY_MAX).collect();
  (!flat.is_empty()).then_some(flat)
}

fn with_quote(text: &str, quote: Option<&str>) -> String {
  match quote {
    Some(q) if !text.trim_start().starts_with('/') => format!("{text} (replying to: {q})"),
    _ => text.to_owned(),
  }
}

fn invisible(c: char) -> bool {
  matches!(c,
    '\u{00AD}' | '\u{034F}' | '\u{0600}'..='\u{0605}' | '\u{061C}' | '\u{06DD}' | '\u{070F}'
    | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}'
    | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{2800}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}'
    | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF9}'..='\u{FFFB}' | '\u{110BD}' | '\u{1BCA0}'..='\u{1BCA3}'
    | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E007F}' | '\u{E0100}'..='\u{E01EF}')
}

fn from_phone(text: &str) -> Option<String> {
  let visible: String = text.chars().filter(|c| !invisible(*c)).collect();
  flatten(visible.trim_end_matches(|c: char| c == '\\' || c.is_whitespace())).map(|t| format!("{PHONE_LABEL}{t}"))
}

pub fn types_into_terminal(card: &tmgr_ipc::decisions::CardIn) -> bool {
  card.reply_via == "hook" && card.kind == "stopped"
}

pub fn delivery_text(event: &Event) -> Option<String> {
  if event.dismissed || event.deferred || event.kind != "answer" {
    return None;
  }
  let mut parts: Vec<String> = Vec::new();
  parts.extend(event.free_text.clone());
  parts.extend(event.note.clone());
  for c in &event.line_comments {
    parts.push(format!("{}:{}: {}", c.file, c.line, c.text));
  }
  flatten(&parts.join("; "))
}

fn text_for(reply_via: &str, id: &str, event: &Event) -> Option<String> {
  if reply_via == "cli" {
    return match event.kind.as_str() {
      "answer" => Some(format!(
        "TMGR Decisions: the owner answered card {id}. Call get_answer (tmgr-notify MCP) with card_id {id} and continue; without the MCP tools run `tmgr decisions answers`."
      )),
      "message" => Some(format!(
        "TMGR Decisions: the owner wrote on card {id}. Call get_answer (tmgr-notify MCP) with card_id {id}, answer with reply_owner. Then continue your work."
      )),
      _ => None,
    };
  }
  if reply_via == "mcp" {
    return match event.kind.as_str() {
      "answer" => Some(format!(
        "TMGR Decisions: the owner answered card {id}. Call get_answer with card_id {id} and continue. If a background agent of yours asked it, pass it on."
      )),
      "message" => Some(format!(
        "TMGR Decisions: the owner wrote on card {id}. Call get_answer with card_id {id}, answer with reply_owner. If a background agent of yours asked it, pass it on."
      )),
      _ => None,
    };
  }
  let text = match event.kind.as_str() {
    "answer" => delivery_text(event),
    "message" => event.text.as_deref().and_then(|t| flatten(&with_quote(t, event.reply_quote.as_deref()))),
    _ => None,
  }?;
  if event.via.as_deref() == Some("phone") {
    return from_phone(&text);
  }
  Some(text)
}

struct Job {
  session: String,
  target: Option<String>,
  text: String,
  seq: u64,
  started: Instant,
}

#[derive(Default)]
pub struct Queue {
  jobs: Mutex<HashMap<String, Job>>,
}

impl Queue {
  fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Job>> {
    self.jobs.lock().unwrap_or_else(|p| p.into_inner())
  }

  fn put(&self, card: &str, job: Job) {
    let mut jobs = self.lock();
    if jobs.get(card).is_some_and(|j| j.seq > job.seq) {
      return;
    }
    jobs.insert(card.to_owned(), job);
  }

  pub fn is_empty(&self) -> bool {
    self.lock().is_empty()
  }

  fn finish(&self, card: &str, seq: u64) {
    let mut jobs = self.lock();
    if jobs.get(card).is_some_and(|j| j.seq == seq) {
      jobs.remove(card);
    }
  }

  pub fn tick(&self, hub: &Hub, runner: &dyn RunnerSender, now: Instant) {
    let snapshot: Vec<(String, u64, String, Option<String>, String, Instant)> = self
      .lock()
      .iter()
      .map(|(c, j)| (c.clone(), j.seq, j.session.clone(), j.target.clone(), j.text.clone(), j.started))
      .collect();
    for (card, seq, session, target, text, started) in snapshot {
      let Ok(Some(r)) = hub.routing(&card) else {
        self.finish(&card, seq);
        continue;
      };
      if r.state == "closed" || r.gone {
        hub.record_delivery(&card, seq, "undelivered", "runner", "session closed");
        self.finish(&card, seq);
        continue;
      }
      if r.latest_seq != seq || seq <= r.reopened_seq || hub.listening(&card) || hub.is_delivered(&card, seq) {
        self.finish(&card, seq);
        continue;
      }
      if target.is_some_and(|t| r.target.unwrap_or_default() != t) {
        hub.record_delivery(&card, seq, "undelivered", "runner", CHANGED);
        self.finish(&card, seq);
        continue;
      }
      match runner.send_at_prompt(&session, &format!("{text}\r")) {
        Ok(()) => {
          hub.record_delivery(&card, seq, "delivered", "runner", "");
          self.finish(&card, seq);
        }
        Err(RunErr::Gone) => {
          hub.record_delivery(&card, seq, "undelivered", "runner", "session closed");
          self.finish(&card, seq);
        }
        Err(RunErr::Busy | RunErr::Other) => {
          if now.saturating_duration_since(started) >= QUEUE_MAX {
            hub.record_delivery(&card, seq, "undelivered", "runner", "timed out");
            self.finish(&card, seq);
          }
        }
      }
    }
  }
}

pub fn route_with(
  hub: &Hub,
  queue: &Queue,
  socket: &dyn SocketSender,
  opencode: &dyn OpencodeSender,
  card_id: &str,
  event: &Event,
  bound_target: Option<&str>,
) -> RouteOutcome {
  if event.withdrawn {
    return RouteOutcome::Skipped;
  }
  let Ok(Some(r)) = hub.routing(card_id) else { return RouteOutcome::Skipped };
  if event.seq <= r.reopened_seq {
    return RouteOutcome::Skipped;
  }
  let card = &r.card;
  if !(matches!(card.reply_via.as_str(), "mcp" | "cli") || types_into_terminal(card)) {
    return RouteOutcome::Skipped;
  }
  let Some(text) = text_for(&card.reply_via, &r.id, event) else { return RouteOutcome::Skipped };
  if bound_target.is_some_and(|b| b != r.target.as_deref().unwrap_or_default()) {
    hub.record_delivery(&r.id, event.seq, "undelivered", "", CHANGED);
    return RouteOutcome::TargetChanged;
  }
  if hub.listening(&r.id) {
    return RouteOutcome::Listening;
  }
  if hub.is_delivered(&r.id, event.seq) {
    return RouteOutcome::Skipped;
  }
  let mut dropped = false;
  for t in r.targets.iter().filter(|t| t.kind == "claude") {
    let Some(token) = &t.token else { continue };
    match socket.send(&t.endpoint, token.expose(), &text) {
      Ok(()) => {
        hub.record_delivery(&r.id, event.seq, "sent", "claude", "");
        return RouteOutcome::Sent;
      }
      Err(PushErr::Gone) => {
        hub.drop_target(&r.id, &t.endpoint);
        dropped = true;
      }
      Err(PushErr::Other) => {}
    }
  }
  for t in r.targets.iter().filter(|t| t.kind == "opencode") {
    let Some(session) = t.session.as_deref() else { continue };
    match opencode.send(&t.endpoint, t.token.as_ref().map(|p| p.expose()), session, &text) {
      Ok(()) => {
        hub.record_delivery(&r.id, event.seq, "sent", "opencode", "");
        return RouteOutcome::Sent;
      }
      Err(PushErr::Gone) => {
        hub.drop_target(&r.id, &t.endpoint);
        dropped = true;
      }
      Err(PushErr::Other) => {}
    }
  }
  if let Some(session) = r.targets.iter().find(|t| t.kind == "runner").and_then(|t| t.session.clone()) {
    let now = hub.delivery_target(&r.id);
    if bound_target.is_some_and(|b| if dropped { !only_lost_parts(b, &now) } else { b != now }) {
      hub.record_delivery(&r.id, event.seq, "undelivered", "", CHANGED);
      return RouteOutcome::TargetChanged;
    }
    let target = bound_target.map(|_| now);
    queue.put(&r.id, Job { session, target, text, seq: event.seq, started: Instant::now() });
    hub.record_delivery(&r.id, event.seq, "queued", "runner", WAITING);
    return RouteOutcome::Queued;
  }
  if let Some(session) = card.source.runner_session.clone() {
    if matches!(card.source.agent.as_str(), "claude-code" | "codex") {
      let now = hub.delivery_target(&r.id);
      if bound_target.is_some_and(|b| if dropped { !only_lost_parts(b, &now) } else { b != now }) {
        hub.record_delivery(&r.id, event.seq, "undelivered", "", CHANGED);
        return RouteOutcome::TargetChanged;
      }
      let target = bound_target.map(|_| now);
      queue.put(&r.id, Job { session, target, text, seq: event.seq, started: Instant::now() });
      hub.record_delivery(&r.id, event.seq, "queued", "runner", WAITING);
    } else {
      hub.record_delivery(&r.id, event.seq, "queued", "runner", UNCONFIRMABLE);
    }
    return RouteOutcome::Queued;
  }
  hub.record_delivery(&r.id, event.seq, "undelivered", "", UNREAD);
  RouteOutcome::Undelivered
}

fn only_lost_parts(bound: &str, now: &str) -> bool {
  now.split('|').filter(|p| !p.is_empty()).all(|p| bound.split('|').any(|b| b == p))
}

pub fn route<R: Runtime>(
  app: &AppHandle<R>,
  card_id: &str,
  event: &Event,
  bound_target: Option<&str>,
) -> RouteOutcome {
  let Some(d) = app.try_state::<Decisions>() else { return RouteOutcome::Skipped };
  route_with(&d.hub, &d.queue, &ClaudeSocket, &HttpOpencode, card_id, event, bound_target)
}

struct RunnerLink(crate::runner::Runner);

impl RunnerSender for RunnerLink {
  fn send_at_prompt(&self, session: &str, text: &str) -> Result<(), RunErr> {
    self.0.session_send_at_prompt(session, text).map_err(|e| {
      if e.starts_with("busy") {
        RunErr::Busy
      } else if e.starts_with("not_found") || e.starts_with("not_running") {
        RunErr::Gone
      } else {
        RunErr::Other
      }
    })
  }
}

pub fn spawn_worker<R: Runtime>(app: &AppHandle<R>, hub: Weak<Hub>, queue: Arc<Queue>) {
  let app = app.clone();
  let spawned = std::thread::Builder::new().name("decisions-push-queue".into()).spawn(move || loop {
    std::thread::sleep(QUEUE_EVERY);
    let Some(hub) = hub.upgrade() else { break };
    if queue.is_empty() {
      continue;
    }
    if let Some(runner) = app.try_state::<crate::runner::Runner>() {
      queue.tick(&hub, &RunnerLink(runner.inner().clone()), Instant::now());
    }
  });
  if spawned.is_err() {
    log::warn!("[decisions] push queue thread failed to start");
  }
}

pub struct ClaudeSocket;

impl SocketSender for ClaudeSocket {
  fn send(&self, endpoint: &str, token: &str, text: &str) -> Result<(), PushErr> {
    if !valid_endpoint(endpoint) {
      return Err(PushErr::Gone);
    }
    deliver_at(Path::new(endpoint), token, text, unsafe { libc::getuid() })
  }
}

pub struct HttpOpencode;

impl OpencodeSender for HttpOpencode {
  fn send(&self, endpoint: &str, password: Option<&str>, session: &str, text: &str) -> Result<(), PushErr> {
    deliver_opencode(endpoint, password, session, text, unsafe { libc::getuid() }, &loopback::listener_owned)
  }
}

fn http_status(r: Result<(u16, Vec<u8>), HttpErr>) -> Result<Vec<u8>, PushErr> {
  match r {
    Ok((200..=299, body)) => Ok(body),
    Ok((401 | 403 | 404, _)) | Err(HttpErr::Refused) => Err(PushErr::Gone),
    _ => Err(PushErr::Other),
  }
}

fn last_user_prompt(body: &[u8]) -> Option<(String, serde_json::Value)> {
  let list: serde_json::Value = serde_json::from_slice(body).ok()?;
  let infos = || list.as_array().into_iter().flatten().rev().filter_map(|m| m.get("info"));
  if let Some(info) = infos().find(|i| i["role"] == "user") {
    let agent = info["agent"].as_str().filter(|a| !a.is_empty())?.to_owned();
    let model = &info["model"];
    let (provider, id) = (model["providerID"].as_str()?, model["modelID"].as_str()?);
    return Some((agent, json!({"providerID": provider, "modelID": id})));
  }
  let info = infos().find(|i| i["role"] == "assistant")?;
  let agent = ["agent", "mode"].iter().find_map(|k| info[*k].as_str().filter(|a| !a.is_empty()))?.to_owned();
  let (provider, id) = (info["providerID"].as_str()?, info["modelID"].as_str()?);
  Some((agent, json!({"providerID": provider, "modelID": id})))
}

fn deliver_opencode(
  endpoint: &str,
  password: Option<&str>,
  session: &str,
  text: &str,
  uid: u32,
  owned: &dyn Fn(u32, SocketAddr) -> Result<bool, ()>,
) -> Result<(), PushErr> {
  let addr = loopback::parse_url(endpoint).ok_or(PushErr::Gone)?;
  if !loopback::valid_session_id(session) {
    return Err(PushErr::Gone);
  }
  match owned(uid, addr) {
    Ok(true) => {}
    Ok(false) => return Err(PushErr::Gone),
    Err(()) => return Err(PushErr::Other),
  }
  let auth = password.map(loopback::basic_header);
  let auth = auth.as_deref();
  let listing = http_status(loopback::request(
    addr,
    "GET",
    &format!("/session/{session}/message?limit=20"),
    auth,
    None,
    OPENCODE_TIMEOUT,
  ))?;
  let (agent, model) = last_user_prompt(&listing).ok_or(PushErr::Other)?;
  let body = json!({"parts": [{"type": "text", "text": text}], "agent": agent, "model": model});
  let body = serde_json::to_vec(&body).map_err(|_| PushErr::Other)?;
  let r = loopback::request(addr, "POST", &format!("/session/{session}/prompt_async"), auth, Some(&body), OPENCODE_TIMEOUT);
  match r {
    Ok((200..=299, _)) => Ok(()),
    Ok((401 | 403 | 404, _)) | Err(HttpErr::Refused) => Err(PushErr::Gone),
    _ => Err(PushErr::Other),
  }
}

fn valid_endpoint(path: &str) -> bool {
  SOCK_DIRS.iter().any(|dir| {
    path
      .strip_prefix(dir)
      .and_then(|name| name.strip_suffix(".sock"))
      .is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
  })
}

fn check_socket(path: &Path, uid: u32) -> Result<(), PushErr> {
  if !path.is_absolute() {
    return Err(PushErr::Gone);
  }
  let meta = std::fs::symlink_metadata(path).map_err(|_| PushErr::Gone)?;
  if meta.file_type().is_symlink() || !meta.file_type().is_socket() || meta.uid() != uid {
    return Err(PushErr::Gone);
  }
  Ok(())
}

#[cfg(target_os = "macos")]
fn peer_uid(stream: &UnixStream) -> Option<u32> {
  let (mut uid, mut gid) = (0, 0);
  (unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } == 0).then_some(uid)
}

#[cfg(target_os = "linux")]
fn peer_uid(stream: &UnixStream) -> Option<u32> {
  let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
  let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
  let rc = unsafe {
    libc::getsockopt(
      stream.as_raw_fd(),
      libc::SOL_SOCKET,
      libc::SO_PEERCRED,
      (&mut cred as *mut libc::ucred).cast(),
      &mut len,
    )
  };
  (rc == 0).then_some(cred.uid)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn peer_uid(_: &UnixStream) -> Option<u32> {
  None
}

fn deliver_at(path: &Path, token: &str, text: &str, uid: u32) -> Result<(), PushErr> {
  check_socket(path, uid)?;
  let mut stream = UnixStream::connect(path).map_err(|e| match e.kind() {
    std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound => PushErr::Gone,
    _ => PushErr::Other,
  })?;
  stream.set_read_timeout(Some(SOCK_TIMEOUT)).map_err(|_| PushErr::Other)?;
  stream.set_write_timeout(Some(SOCK_TIMEOUT)).map_err(|_| PushErr::Other)?;
  match peer_uid(&stream) {
    Some(peer) if peer == uid => {}
    Some(_) => return Err(PushErr::Other),
    None => return Err(PushErr::Gone),
  }
  let auth = json!({"type": "auth", "token": token});
  let user = json!({"type": "user", "message": {"role": "user", "content": text}});
  let payload = format!("{auth}\n{user}\n");
  stream.write_all(payload.as_bytes()).map_err(|_| PushErr::Other)?;
  stream.flush().map_err(|_| PushErr::Other)?;
  let _ = stream.shutdown(std::net::Shutdown::Write);
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::decisions::hub::Sink;
  use crate::decisions::store::{AnswerIn, MessageIn, Store};
  use std::io::Read;
  use std::os::unix::net::UnixListener;
  use tmgr_ipc::decisions::{CardIn, Inbox, LineComment, Opt, Secret, Source};

  const TOKEN: &str = "tok-SECRET-9f3";

  #[derive(Default)]
  struct FakeSocket {
    result: Mutex<Vec<Result<(), PushErr>>>,
    calls: Mutex<Vec<(String, String, String)>>,
  }

  impl FakeSocket {
    fn with(results: Vec<Result<(), PushErr>>) -> FakeSocket {
      FakeSocket { result: Mutex::new(results), calls: Mutex::default() }
    }

    fn calls(&self) -> Vec<(String, String, String)> {
      self.calls.lock().unwrap().clone()
    }
  }

  impl SocketSender for FakeSocket {
    fn send(&self, endpoint: &str, token: &str, text: &str) -> Result<(), PushErr> {
      self.calls.lock().unwrap().push((endpoint.into(), token.into(), text.into()));
      let mut r = self.result.lock().unwrap();
      if r.is_empty() {
        Ok(())
      } else {
        r.remove(0)
      }
    }
  }

  type OcCall = (String, Option<String>, String, String);

  #[derive(Default)]
  struct FakeOpencode {
    results: Mutex<Vec<Result<(), PushErr>>>,
    calls: Mutex<Vec<OcCall>>,
  }

  impl FakeOpencode {
    fn with(results: Vec<Result<(), PushErr>>) -> FakeOpencode {
      FakeOpencode { results: Mutex::new(results), calls: Mutex::default() }
    }

    fn calls(&self) -> Vec<OcCall> {
      self.calls.lock().unwrap().clone()
    }
  }

  impl OpencodeSender for FakeOpencode {
    fn send(&self, endpoint: &str, password: Option<&str>, session: &str, text: &str) -> Result<(), PushErr> {
      self.calls.lock().unwrap().push((endpoint.into(), password.map(Into::into), session.into(), text.into()));
      let mut r = self.results.lock().unwrap();
      if r.is_empty() {
        Ok(())
      } else {
        r.remove(0)
      }
    }
  }

  struct FakeRunner {
    results: Mutex<Vec<Result<(), RunErr>>>,
    calls: Mutex<Vec<(String, String)>>,
  }

  impl FakeRunner {
    fn with(results: Vec<Result<(), RunErr>>) -> FakeRunner {
      FakeRunner { results: Mutex::new(results), calls: Mutex::default() }
    }

    fn calls(&self) -> Vec<(String, String)> {
      self.calls.lock().unwrap().clone()
    }
  }

  impl RunnerSender for FakeRunner {
    fn send_at_prompt(&self, session: &str, text: &str) -> Result<(), RunErr> {
      self.calls.lock().unwrap().push((session.into(), text.into()));
      let mut r = self.results.lock().unwrap();
      if r.is_empty() {
        Ok(())
      } else {
        r.remove(0)
      }
    }
  }

  fn hub() -> Arc<Hub> {
    let sink: Sink = Box::new(|_, _| {});
    Arc::new(Hub::new(Store::open(Path::new(":memory:")).unwrap(), sink))
  }

  fn inbox(endpoint: &str) -> Inbox {
    Inbox {
      kind: "claude".into(),
      endpoint: endpoint.into(),
      token: Some(Secret::new(TOKEN)),
      session: Some("sess-1".into()),
    }
  }

  fn mcp(title: &str) -> CardIn {
    CardIn {
      title: title.into(),
      options: vec![Opt { id: "a".into(), label: "Ship it now".into(), recommended: true }],
      source: Source { agent: "claude-code".into(), ..Default::default() },
      ..Default::default()
    }
  }

  fn hook(kind: &str, runner: Option<&str>, agent: &str) -> CardIn {
    CardIn {
      title: "Stopped".into(),
      kind: kind.into(),
      reply_via: "hook".into(),
      source: Source {
        agent: agent.into(),
        session: Some("s1".into()),
        runner_session: runner.map(Into::into),
        ..Default::default()
      },
      ..Default::default()
    }
  }

  const SOCK: &str = "/tmp/cc-socks/1.sock";

  fn answer(hub: &Hub, id: &str, text: Option<&str>) -> Event {
    hub
      .answer(id, AnswerIn { choice: text.is_none().then(|| "a".to_owned()), free_text: text.map(Into::into), ..Default::default() })
      .unwrap()
      .0
  }

  fn state(hub: &Hub, id: &str) -> Option<(String, String, String)> {
    hub.get(id).unwrap().delivery.map(|d| (d.state, d.via, d.detail))
  }

  fn new_route(hub: &Hub, q: &Queue, s: &FakeSocket, id: &str, e: &Event) -> RouteOutcome {
    route_with(hub, q, s, &FakeOpencode::default(), id, e, None)
  }

  fn listen(hub: &Arc<Hub>, id: &str, since: u64) -> std::thread::JoinHandle<()> {
    let (h, i) = (hub.clone(), id.to_owned());
    let t = std::thread::spawn(move || {
      h.wait(&i, since, Duration::from_secs(5), false).unwrap();
    });
    let start = Instant::now();
    while !hub.listening(id) {
      assert!(start.elapsed() < Duration::from_secs(5));
      std::thread::sleep(Duration::from_millis(10));
    }
    t
  }

  #[test]
  fn an_active_listener_gets_no_push() {
    let hub = hub();
    let id = hub.create_with(mcp("Q"), Some(inbox(SOCK))).unwrap().id;
    let waiter = listen(&hub, &id, 0);
    let e = answer(&hub, &id, None);
    let s = FakeSocket::default();
    assert_eq!(new_route(&hub, &Queue::default(), &s, &id, &e), RouteOutcome::Listening);
    waiter.join().unwrap();
    assert!(s.calls().is_empty());
    assert_eq!(state(&hub, &id), Some(("delivered".into(), "agent".into(), String::new())));
  }

  #[test]
  fn a_claude_target_is_pushed_and_recorded_as_sent() {
    let hub = hub();
    let id = hub.create_with(mcp("Q"), Some(inbox(SOCK))).unwrap().id;
    let e = answer(&hub, &id, None);
    let s = FakeSocket::default();
    assert_eq!(new_route(&hub, &Queue::default(), &s, &id, &e), RouteOutcome::Sent);
    let calls = s.calls();
    assert_eq!((calls[0].0.as_str(), calls[0].1.as_str()), (SOCK, TOKEN));
    assert_eq!(state(&hub, &id), Some(("sent".into(), "claude".into(), String::new())));
    assert!(hub.get(&id).unwrap().push);
  }

  #[test]
  fn a_dead_socket_is_dropped_and_the_runner_queue_takes_over() {
    let hub = hub();
    let card = CardIn { source: Source { runner_session: Some("r1".into()), ..mcp("Q").source }, ..mcp("Q") };
    let id = hub.create_with(card, Some(inbox(SOCK))).unwrap().id;
    let e = answer(&hub, &id, None);
    let s = FakeSocket::with(vec![Err(PushErr::Gone)]);
    let q = Queue::default();
    assert_eq!(new_route(&hub, &q, &s, &id, &e), RouteOutcome::Queued);
    assert!(!hub.get(&id).unwrap().push);
    assert_eq!(state(&hub, &id), Some(("queued".into(), "runner".into(), WAITING.into())));
    assert!(!q.is_empty());
  }

  #[test]
  fn another_socket_error_keeps_the_target() {
    let hub = hub();
    let id = hub.create_with(mcp("Q"), Some(inbox(SOCK))).unwrap().id;
    let e = answer(&hub, &id, None);
    let s = FakeSocket::with(vec![Err(PushErr::Other)]);
    assert_eq!(new_route(&hub, &Queue::default(), &s, &id, &e), RouteOutcome::Undelivered);
    assert!(hub.get(&id).unwrap().push);
  }

  #[test]
  fn a_cli_card_is_typed_into_the_runner_session() {
    let hub = hub();
    let card = CardIn {
      reply_via: "cli".into(),
      source: Source { runner_session: Some("r1".into()), ..mcp("Q").source },
      ..mcp("Q")
    };
    let id = hub.create(card).unwrap().id;
    let e = answer(&hub, &id, None);
    let q = Queue::default();
    assert_eq!(new_route(&hub, &q, &FakeSocket::default(), &id, &e), RouteOutcome::Queued);
    assert_eq!(state(&hub, &id), Some(("queued".into(), "runner".into(), WAITING.into())));
    let r = FakeRunner::with(vec![Ok(())]);
    q.tick(&hub, &r, Instant::now());
    let calls = r.calls();
    assert_eq!(calls[0].0, "r1");
    assert!(calls[0].1.contains(&format!("card {id}")) && calls[0].1.contains("get_answer"));
    assert_eq!(state(&hub, &id), Some(("delivered".into(), "runner".into(), String::new())));
  }

  #[test]
  fn reassigned_runner_target_routes_even_for_other_agent() {
    let hub = hub();
    let card = CardIn {
      reply_via: "mcp".into(),
      source: Source { agent: "other".into(), runner_session: Some("dead-1".into()), ..Default::default() },
      ..mcp("Q")
    };
    let id = hub.create(card).unwrap().id;
    let e = answer(&hub, &id, None);
    hub.record_delivery(&id, e.seq, "undelivered", "runner", "session closed");
    let (_, ev) = hub.reassign_pending(&id, Some("s_abcdefghij"), None).unwrap();
    let q = Queue::default();
    assert_eq!(new_route(&hub, &q, &FakeSocket::default(), &id, &ev), RouteOutcome::Queued);
    let r = FakeRunner::with(vec![Ok(())]);
    q.tick(&hub, &r, Instant::now());
    let calls = r.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "s_abcdefghij");
    assert_eq!(state(&hub, &id), Some(("delivered".into(), "runner".into(), String::new())));
  }

  #[test]
  fn queued_job_and_in_flight_route_skip_after_drain_ack_or_pickup() {
    let hub = hub();
    let card_ack = CardIn {
      reply_via: "cli".into(),
      source: Source { runner_session: Some("r1".into()), ..mcp("Q1").source },
      ..mcp("Q1")
    };
    let id_ack = hub.create(card_ack).unwrap().id;
    let e_ack = answer(&hub, &id_ack, None);
    let q = Queue::default();
    assert_eq!(new_route(&hub, &q, &FakeSocket::default(), &id_ack, &e_ack), RouteOutcome::Queued);
    hub.drain_pending(std::slice::from_ref(&id_ack), None, false, false, Some("handled")).unwrap();
    let r = FakeRunner::with(vec![Ok(())]);
    q.tick(&hub, &r, Instant::now());
    assert!(r.calls().is_empty());
    assert!(q.is_empty());
    assert_eq!(new_route(&hub, &q, &FakeSocket::default(), &id_ack, &e_ack), RouteOutcome::Skipped);

    let card_pick = CardIn {
      reply_via: "cli".into(),
      source: Source { runner_session: Some("r2".into()), ..mcp("Q2").source },
      ..mcp("Q2")
    };
    let id_pick = hub.create(card_pick).unwrap().id;
    let e_pick = answer(&hub, &id_pick, None);
    assert_eq!(new_route(&hub, &q, &FakeSocket::default(), &id_pick, &e_pick), RouteOutcome::Queued);
    hub.reassign_pending(&id_pick, None, Some("successor")).unwrap();
    q.tick(&hub, &r, Instant::now());
    assert!(r.calls().is_empty());
    assert!(q.is_empty());
    assert_eq!(new_route(&hub, &q, &FakeSocket::default(), &id_pick, &e_pick), RouteOutcome::Skipped);
  }

  #[test]
  fn an_older_event_never_replaces_a_newer_queued_job() {
    let q = Queue::default();
    let job = |seq| Job { session: "r1".into(), target: None, text: "t".into(), seq, started: Instant::now() };
    q.put("c1", job(2));
    q.put("c1", job(1));
    assert_eq!(q.lock().get("c1").unwrap().seq, 2);
    q.put("c1", job(3));
    assert_eq!(q.lock().get("c1").unwrap().seq, 3);
  }

  #[test]
  fn a_cli_listener_gets_no_push() {
    let hub = hub();
    let id = hub.create(CardIn { reply_via: "cli".into(), ..mcp("Q") }).unwrap().id;
    let waiter = listen(&hub, &id, 0);
    let e = answer(&hub, &id, None);
    let q = Queue::default();
    assert_eq!(new_route(&hub, &q, &FakeSocket::default(), &id, &e), RouteOutcome::Listening);
    waiter.join().unwrap();
    assert!(q.is_empty());
  }

  #[test]
  fn a_cli_message_text_names_the_card_and_hides_the_content() {
    let hub = hub();
    let card = CardIn {
      reply_via: "cli".into(),
      source: Source { runner_session: Some("r1".into()), ..mcp("Secret title").source },
      ..mcp("Secret title")
    };
    let id = hub.create(card).unwrap().id;
    let msg = Event { kind: "message".into(), text: Some("secret body".into()), seq: 1, ..Default::default() };
    let t = text_for("cli", &id, &msg).unwrap();
    assert!(t.contains(&format!("card {id}")) && t.contains("reply_owner"));
    assert!(!t.contains("secret body") && !t.contains("Secret title"));
    let a = text_for("cli", &id, &answer(&hub, &id, None)).unwrap();
    assert!(a.contains("get_answer") && a.contains("tmgr decisions answers"));
    assert!(!a.contains("Ship it now"));
    assert!(text_for("cli", &id, &Event { kind: "other".into(), ..Default::default() }).is_none());
    let q = Queue::default();
    assert_eq!(route_with(&hub, &q, &FakeSocket::default(), &FakeOpencode::default(), &id, &msg, None), RouteOutcome::Queued);
    assert_eq!(state(&hub, &id).unwrap().0, "queued");
  }

  #[test]
  fn an_agent_without_a_prompt_matcher_is_never_typed_into() {
    let hub = hub();
    let card = CardIn { source: Source { agent: "aider".into(), runner_session: Some("r1".into()), ..Default::default() }, ..mcp("Q") };
    let id = hub.create_with(card, None).unwrap().id;
    let e = answer(&hub, &id, None);
    let q = Queue::default();
    assert_eq!(new_route(&hub, &q, &FakeSocket::default(), &id, &e), RouteOutcome::Queued);
    assert!(q.is_empty());
    assert_eq!(state(&hub, &id), Some(("queued".into(), "runner".into(), UNCONFIRMABLE.into())));
  }

  #[test]
  fn no_target_is_undelivered() {
    let hub = hub();
    let id = hub.create(mcp("Q")).unwrap().id;
    let e = answer(&hub, &id, None);
    assert_eq!(new_route(&hub, &Queue::default(), &FakeSocket::default(), &id, &e), RouteOutcome::Undelivered);
    assert_eq!(state(&hub, &id), Some(("undelivered".into(), String::new(), UNREAD.into())));
  }

  #[test]
  fn permission_and_question_hook_cards_are_never_pushed() {
    let hub = hub();
    for kind in ["permission", "question"] {
      let id = hub.create_with(hook(kind, Some("r1"), "claude-code"), Some(inbox(SOCK))).unwrap().id;
      let e = answer(&hub, &id, Some("yes"));
      let s = FakeSocket::default();
      let q = Queue::default();
      assert_eq!(new_route(&hub, &q, &s, &id, &e), RouteOutcome::Skipped);
      assert!(s.calls().is_empty() && q.is_empty());
      assert!(state(&hub, &id).is_none());
    }
  }

  #[test]
  fn a_stopped_hook_card_carries_the_owner_text() {
    let hub = hub();
    let id = hub.create_with(hook("stopped", None, "claude-code"), Some(inbox(SOCK))).unwrap().id;
    let e = answer(&hub, &id, Some("do\u{1b}[31m X\n now"));
    let s = FakeSocket::default();
    assert_eq!(new_route(&hub, &Queue::default(), &s, &id, &e), RouteOutcome::Sent);
    assert_eq!(s.calls()[0].2, "do [31m X now");
  }

  #[test]
  fn a_stopped_hook_card_message_event_is_sanitized() {
    let event = Event { kind: "message".into(), text: Some("a\u{7}b\n c".into()), ..Default::default() };
    assert_eq!(text_for("hook", "c1", &event).unwrap(), "a b c");
    let long = Event { kind: "message".into(), text: Some("x".repeat(DELIVERY_MAX * 2)), ..Default::default() };
    assert_eq!(text_for("hook", "c1", &long).unwrap().len(), DELIVERY_MAX);
    assert!(text_for("hook", "c1", &Event { kind: "message".into(), ..Default::default() }).is_none());
  }

  #[test]
  fn a_bound_target_that_changed_pushes_nothing() {
    let hub = hub();
    let id = hub.create_with(mcp("Q"), Some(inbox(SOCK))).unwrap().id;
    let e = answer(&hub, &id, None);
    let s = FakeSocket::default();
    let q = Queue::default();
    let now = hub.routing(&id).unwrap().unwrap().target.unwrap();
    assert!(now.starts_with("claude:sess-1@"));
    assert_eq!(route_with(&hub, &q, &s, &FakeOpencode::default(), &id, &e, Some("claude:other")), RouteOutcome::TargetChanged);
    assert_eq!(route_with(&hub, &q, &s, &FakeOpencode::default(), &id, &e, Some("claude:sess-1@0000000000000000|runner:r2")), RouteOutcome::TargetChanged);
    assert!(s.calls().is_empty());
    assert_eq!(route_with(&hub, &q, &s, &FakeOpencode::default(), &id, &e, Some(&now)), RouteOutcome::Sent);
    let bare = hub.create(mcp("Other")).unwrap().id;
    let e2 = answer(&hub, &bare, None);
    assert_eq!(route_with(&hub, &q, &s, &FakeOpencode::default(), &bare, &e2, Some("claude:1")), RouteOutcome::TargetChanged);
  }

  #[test]
  fn a_changed_target_is_not_recorded_for_events_that_are_never_delivered() {
    let hub = hub();
    let card = CardIn { kind: "stopped".into(), reply_via: "hook".into(), ..mcp("Q") };
    let id = hub.create_with(card, Some(inbox(SOCK))).unwrap().id;
    let (e, _) = hub.answer(&id, AnswerIn { deferred: true, ..Default::default() }).unwrap();
    let s = FakeSocket::default();
    assert_eq!(route_with(&hub, &Queue::default(), &s, &FakeOpencode::default(), &id, &e, Some("claude:other")), RouteOutcome::Skipped);
    assert!(s.calls().is_empty());
    assert_eq!(state(&hub, &id), None);
  }

  #[test]
  fn a_target_re_registered_under_the_same_session_label_is_not_the_bound_target() {
    let hub = hub();
    let id = hub.create_with(mcp("Q"), Some(inbox(SOCK))).unwrap().id;
    let bound = hub.routing(&id).unwrap().unwrap().target.unwrap();
    hub.drop_target(&id, SOCK);
    let swapped = CardIn { id: Some(id.clone()), ..mcp("Q") };
    hub.create_with(swapped, Some(inbox("/tmp/cc-socks/9999.sock"))).unwrap();
    let e = answer(&hub, &id, Some("secret"));
    let s = FakeSocket::default();
    assert_eq!(route_with(&hub, &Queue::default(), &s, &FakeOpencode::default(), &id, &e, Some(&bound)), RouteOutcome::TargetChanged);
    assert!(s.calls().is_empty());
    assert_eq!(state(&hub, &id), Some(("undelivered".into(), String::new(), CHANGED.into())));
  }

  #[test]
  fn a_pipe_in_the_runner_session_cannot_add_a_delivery_target_part() {
    let hub = hub();
    let card = CardIn { source: Source { runner_session: Some("r9|claude:evil".into()), ..mcp("Q").source }, ..mcp("Q") };
    let id = hub.create_with(card, Some(Inbox { session: None, ..inbox("/tmp/cc-socks/77.sock") })).unwrap().id;
    assert_eq!(hub.routing(&id).unwrap().unwrap().target.unwrap(), "claude:77");
  }

  #[test]
  fn delivery_target_lists_sorted_entries_without_secrets() {
    let hub = hub();
    let card = CardIn { source: Source { runner_session: Some("r9".into()), ..mcp("Q").source }, ..mcp("Q") };
    let id = hub.create_with(card, Some(Inbox { session: None, ..inbox("/tmp/cc-socks/77.sock") })).unwrap().id;
    let t = hub.routing(&id).unwrap().unwrap().target.unwrap();
    assert_eq!(t, "claude:77|runner:r9");
    assert!(!t.contains(TOKEN));
    let none = hub.create(mcp("Z")).unwrap().id;
    assert!(hub.routing(&none).unwrap().unwrap().target.is_none());
  }

  #[test]
  fn mcp_text_never_carries_the_title_or_a_choice_label() {
    let ev = Event { kind: "answer".into(), choice_label: Some("Ship it now".into()), note: Some("N".into()), ..Default::default() };
    let t = text_for("mcp", "c_1", &ev).unwrap();
    assert_eq!(
      t,
      "TMGR Decisions: the owner answered card c_1. Call get_answer with card_id c_1 and continue. If a background agent of yours asked it, pass it on."
    );
    assert!(!t.contains("Ship") && !t.contains("Q"));
    let m = text_for("mcp", "c_1", &Event { kind: "message".into(), text: Some("secret body".into()), ..Default::default() }).unwrap();
    assert!(m.starts_with("TMGR Decisions: the owner wrote on card c_1. Call get_answer with card_id c_1, answer with reply_owner."));
    assert!(!m.contains("secret body"));
  }

  #[test]
  fn the_token_stays_out_of_views_debug_output_and_errors() {
    let hub = hub();
    let id = hub.create_with(mcp("Q"), Some(inbox(SOCK))).unwrap().id;
    let view = serde_json::to_string(&hub.get(&id).unwrap()).unwrap();
    assert!(!view.contains(TOKEN));
    let r = hub.routing(&id).unwrap().unwrap();
    assert!(!format!("{:?}", r.targets).contains(TOKEN));
    assert!(!format!("{:?}", inbox(SOCK)).contains(TOKEN));
    assert!(!format!("{:?} {:?}", PushErr::Gone, RunErr::Busy).contains(TOKEN));
    let dir = tempfile::tempdir().unwrap();
    let err = deliver_at(&dir.path().join("1.sock"), TOKEN, "x", unsafe { libc::getuid() }).unwrap_err();
    assert!(!format!("{err:?}").contains(TOKEN));
  }

  #[test]
  fn the_socket_gets_the_auth_line_then_the_user_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("123.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let reader = std::thread::spawn(move || {
      let (mut c, _) = listener.accept().unwrap();
      let mut got = String::new();
      c.read_to_string(&mut got).unwrap();
      got
    });
    deliver_at(&path, TOKEN, "hi \"there\"", unsafe { libc::getuid() }).unwrap();
    let got = reader.join().unwrap();
    let lines: Vec<serde_json::Value> = got.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], json!({"type": "auth", "token": TOKEN}));
    assert_eq!(lines[1], json!({"type": "user", "message": {"role": "user", "content": "hi \"there\""}}));
  }

  #[test]
  fn the_socket_check_rejects_relative_symlink_non_socket_and_foreign_paths() {
    let dir = tempfile::tempdir().unwrap();
    let uid = unsafe { libc::getuid() };
    let sock = dir.path().join("5.sock");
    let _l = UnixListener::bind(&sock).unwrap();
    assert!(check_socket(&sock, uid).is_ok());
    assert_eq!(check_socket(&sock, uid + 1), Err(PushErr::Gone));
    assert_eq!(check_socket(Path::new("5.sock"), uid), Err(PushErr::Gone));
    let link = dir.path().join("6.sock");
    std::os::unix::fs::symlink(&sock, &link).unwrap();
    assert_eq!(check_socket(&link, uid), Err(PushErr::Gone));
    let file = dir.path().join("7.sock");
    std::fs::write(&file, b"x").unwrap();
    assert_eq!(check_socket(&file, uid), Err(PushErr::Gone));
    assert_eq!(check_socket(&dir.path().join("none.sock"), uid), Err(PushErr::Gone));
    assert_eq!(deliver_at(&link, TOKEN, "x", uid), Err(PushErr::Gone));
  }

  #[test]
  fn only_the_claude_socket_pattern_is_accepted() {
    assert!(valid_endpoint("/tmp/cc-socks/123.sock"));
    assert!(valid_endpoint("/private/tmp/cc-socks/9.sock"));
    for bad in [
      "cc-socks/123.sock",
      "/tmp/cc-socks/abc.sock",
      "/tmp/cc-socks/.sock",
      "/tmp/cc-socks/1.sock.x",
      "/tmp/cc-socks/../x/1.sock",
      "/tmp/cc-socks/1/2.sock",
      "/tmp/other/1.sock",
      "/var/tmp/cc-socks/1.sock",
      "",
    ] {
      assert!(!valid_endpoint(bad), "{bad}");
      assert_eq!(ClaudeSocket.send(bad, TOKEN, "x"), Err(PushErr::Gone), "{bad}");
    }
  }

  fn queued(hub: &Hub, q: &Queue, session: &str) -> (String, Event) {
    let card = CardIn { source: Source { runner_session: Some(session.into()), ..mcp("Q").source }, ..mcp("Q") };
    let id = hub.create(card).unwrap().id;
    let e = answer(hub, &id, None);
    assert_eq!(new_route(hub, q, &FakeSocket::default(), &id, &e), RouteOutcome::Queued);
    (id, e)
  }

  fn phone_event(kind: &str, text: &str, seq: u64) -> Event {
    let mut e = Event { kind: kind.into(), seq, via: Some("phone".into()), ..Default::default() };
    if kind == "answer" {
      e.free_text = Some(text.into());
    } else {
      e.text = Some(text.into());
    }
    e
  }

  fn typed_from_phone(kind: &str, text: &str) -> (RouteOutcome, Vec<String>) {
    let hub = hub();
    let id = hub.create_with(hook("stopped", Some("r1"), "claude-code"), Some(inbox(SOCK))).unwrap().id;
    let s = FakeSocket::default();
    let out = new_route(&hub, &Queue::default(), &s, &id, &phone_event(kind, text, 1));
    (out, s.calls().into_iter().map(|c| c.2).collect())
  }

  #[test]
  fn phone_text_typed_into_a_terminal_never_starts_with_bang_or_slash() {
    assert_eq!(typed_from_phone("answer", "!rm -rf ~"), (RouteOutcome::Sent, vec!["Owner via phone: !rm -rf ~".to_owned()]));
    assert_eq!(typed_from_phone("message", "/clear"), (RouteOutcome::Sent, vec!["Owner via phone: /clear".to_owned()]));
    assert_eq!(typed_from_phone("message", "\u{200b}\u{feff}!x"), (RouteOutcome::Sent, vec!["Owner via phone: !x".to_owned()]));
  }

  #[test]
  fn phone_text_loses_bidi_invisible_and_line_breaking_characters() {
    let text = "a\u{202e}b\u{2066}c\u{200f}\u{061c}d\ne\r\u{2028}f\u{1b}[2Jg\u{e0021}\u{e0072}\u{e007f}h\u{fe0f}\u{2063}\u{ad}i\u{180e}j";
    assert_eq!(typed_from_phone("answer", text), (RouteOutcome::Sent, vec!["Owner via phone: abcd e f [2Jghij".to_owned()]));
  }

  #[test]
  fn phone_text_of_only_invisible_characters_is_not_typed() {
    assert_eq!(typed_from_phone("message", "\u{200b}\u{202e}\u{e0041}\n "), (RouteOutcome::Skipped, vec![]));
  }

  #[test]
  fn desktop_text_typed_into_a_terminal_has_no_label() {
    let hub = hub();
    let id = hub.create_with(hook("stopped", Some("r1"), "claude-code"), Some(inbox(SOCK))).unwrap().id;
    let e = answer(&hub, &id, Some("go on"));
    let s = FakeSocket::default();
    assert_eq!(new_route(&hub, &Queue::default(), &s, &id, &e), RouteOutcome::Sent);
    assert_eq!(s.calls()[0].2, "go on");
  }

  #[test]
  fn phone_text_queued_for_the_runner_keeps_the_label() {
    let hub = hub();
    let id = hub.create(hook("stopped", Some("r1"), "codex")).unwrap().id;
    let e = hub.message(&id, MessageIn { text: "/quit".into(), ..Default::default() }).unwrap();
    let e = Event { via: Some("phone".into()), ..e };
    let q = Queue::default();
    assert_eq!(new_route(&hub, &q, &FakeSocket::default(), &id, &e), RouteOutcome::Queued);
    let run = FakeRunner::with(vec![Ok(())]);
    q.tick(&hub, &run, Instant::now());
    assert_eq!(run.calls(), [("r1".to_owned(), "Owner via phone: /quit\r".to_owned())]);
  }

  fn bound_route(hub: &Hub, q: &Queue, s: &dyn SocketSender, id: &str, e: &Event) -> RouteOutcome {
    let target = hub.delivery_target(id);
    route_with(hub, q, s, &FakeOpencode::default(), id, e, Some(&target))
  }

  struct DropsTargetWhileSending<'a>(&'a Hub, String);

  impl SocketSender for DropsTargetWhileSending<'_> {
    fn send(&self, endpoint: &str, _: &str, _: &str) -> Result<(), PushErr> {
      self.0.drop_target(&self.1, endpoint);
      Err(PushErr::Other)
    }
  }

  #[test]
  fn a_bound_job_is_not_queued_when_the_target_changed_while_sending() {
    let hub = hub();
    let id = hub.create_with(hook("stopped", Some("r1"), "codex"), Some(inbox(SOCK))).unwrap().id;
    let e = hub.message(&id, MessageIn { text: "go on".into(), ..Default::default() }).unwrap();
    let q = Queue::default();
    let s = DropsTargetWhileSending(&hub, id.clone());
    assert_eq!(bound_route(&hub, &q, &s, &id, &e), RouteOutcome::TargetChanged);
    assert!(q.is_empty());
  }

  struct ReplacesTargetWhileSending<'a>(&'a Hub, String);

  impl SocketSender for ReplacesTargetWhileSending<'_> {
    fn send(&self, _: &str, _: &str, _: &str) -> Result<(), PushErr> {
      let card = CardIn { id: Some(self.1.clone()), ..hook("stopped", Some("r1"), "codex") };
      let fresh = Inbox { session: Some("sess-2".into()), ..inbox("/tmp/cc-socks/other.sock") };
      self.0.create_with(card, Some(fresh)).unwrap();
      Err(PushErr::Gone)
    }
  }

  #[test]
  fn a_bound_job_is_not_queued_when_a_dead_socket_was_replaced_while_sending() {
    let hub = hub();
    let id = hub.create_with(hook("stopped", Some("r1"), "codex"), Some(inbox(SOCK))).unwrap().id;
    let e = hub.message(&id, MessageIn { text: "go on".into(), ..Default::default() }).unwrap();
    let q = Queue::default();
    let s = ReplacesTargetWhileSending(&hub, id.clone());
    assert_eq!(bound_route(&hub, &q, &s, &id, &e), RouteOutcome::TargetChanged);
    assert!(q.is_empty());
  }

  #[test]
  fn a_bound_job_is_typed_through_the_runner_after_its_socket_died() {
    let hub = hub();
    let id = hub.create_with(hook("stopped", Some("r1"), "codex"), Some(inbox(SOCK))).unwrap().id;
    let e = hub.message(&id, MessageIn { text: "go on".into(), ..Default::default() }).unwrap();
    let q = Queue::default();
    assert_eq!(bound_route(&hub, &q, &FakeSocket::with(vec![Err(PushErr::Gone)]), &id, &e), RouteOutcome::Queued);
    let run = FakeRunner::with(vec![Ok(())]);
    q.tick(&hub, &run, Instant::now());
    assert_eq!(run.calls(), [("r1".to_owned(), "go on\r".to_owned())]);
  }

  #[test]
  fn a_desktop_job_is_typed_after_the_delivery_target_changed() {
    let hub = hub();
    let id = hub.create_with(hook("stopped", Some("r1"), "codex"), Some(inbox(SOCK))).unwrap().id;
    let e = hub.message(&id, MessageIn { text: "go on".into(), ..Default::default() }).unwrap();
    let q = Queue::default();
    assert_eq!(new_route(&hub, &q, &FakeSocket::with(vec![Err(PushErr::Other)]), &id, &e), RouteOutcome::Queued);
    hub.drop_target(&id, SOCK);
    let run = FakeRunner::with(vec![Ok(())]);
    q.tick(&hub, &run, Instant::now());
    assert_eq!(run.calls(), [("r1".to_owned(), "go on\r".to_owned())]);
  }

  #[test]
  fn a_bound_route_without_a_target_still_routes_while_the_card_has_none() {
    let hub = hub();
    let id = hub.create(hook("stopped", None, "codex")).unwrap().id;
    let e = hub.message(&id, MessageIn { text: "go on".into(), ..Default::default() }).unwrap();
    let out = route_with(&hub, &Queue::default(), &FakeSocket::default(), &FakeOpencode::default(), &id, &e, Some(""));
    assert_eq!(out, RouteOutcome::Undelivered);
  }

  #[test]
  fn a_bound_route_without_a_target_is_changed_when_the_card_has_one() {
    let hub = hub();
    let id = hub.create(hook("stopped", Some("r1"), "codex")).unwrap().id;
    let e = hub.message(&id, MessageIn { text: "go on".into(), ..Default::default() }).unwrap();
    let q = Queue::default();
    let out = route_with(&hub, &q, &FakeSocket::default(), &FakeOpencode::default(), &id, &e, Some(""));
    assert_eq!(out, RouteOutcome::TargetChanged);
    assert!(q.is_empty());
  }

  #[test]
  fn phone_text_cannot_end_in_a_line_continuation() {
    assert_eq!(typed_from_phone("message", "go on \\\\ \n"), (RouteOutcome::Sent, vec!["Owner via phone: go on".to_owned()]));
    for text in ["go on \\\u{7}", "go on \\\u{1b}", "go on \\\u{85}"] {
      assert_eq!(typed_from_phone("message", text), (RouteOutcome::Sent, vec!["Owner via phone: go on".to_owned()]));
    }
  }

  #[test]
  fn phone_text_loses_filler_and_format_characters() {
    let text = "a\u{34f}\u{3164}\u{ffa0}\u{2800}\u{115f}\u{17b4}\u{180b}\u{206a}\u{fff9}\u{600}\u{1d173}\u{1bca0}b";
    assert_eq!(typed_from_phone("message", text), (RouteOutcome::Sent, vec!["Owner via phone: ab".to_owned()]));
  }

  #[test]
  fn a_queued_job_is_not_typed_after_the_delivery_target_changed() {
    let hub = hub();
    let id = hub.create_with(hook("stopped", Some("r1"), "codex"), Some(inbox(SOCK))).unwrap().id;
    let e = hub.message(&id, MessageIn { text: "go on".into(), ..Default::default() }).unwrap();
    let q = Queue::default();
    let flaky = FakeSocket::with(vec![Err(PushErr::Other)]);
    assert_eq!(bound_route(&hub, &q, &flaky, &id, &e), RouteOutcome::Queued);
    hub.drop_target(&id, SOCK);
    let run = FakeRunner::with(vec![]);
    q.tick(&hub, &run, Instant::now());
    assert!(run.calls().is_empty(), "{:?}", run.calls());
    assert_eq!(state(&hub, &id), Some(("undelivered".into(), "runner".into(), CHANGED.into())));
    assert!(q.is_empty());
  }

  #[test]
  fn the_queue_retries_while_busy_and_delivers_when_ok() {
    let hub = hub();
    let q = Queue::default();
    let (id, e) = queued(&hub, &q, "r1");
    let run = FakeRunner::with(vec![Err(RunErr::Busy), Err(RunErr::Other), Ok(())]);
    let now = Instant::now();
    q.tick(&hub, &run, now);
    q.tick(&hub, &run, now);
    assert_eq!(state(&hub, &id).unwrap().0, "queued");
    q.tick(&hub, &run, now);
    assert_eq!(state(&hub, &id), Some(("delivered".into(), "runner".into(), String::new())));
    assert!(q.is_empty());
    assert_eq!(run.calls().len(), 3);
    assert_eq!(run.calls()[2].0, "r1");
    assert!(run.calls()[2].1.ends_with("continue. If a background agent of yours asked it, pass it on.\r"), "{e:?}");
    q.tick(&hub, &run, now);
    assert_eq!(run.calls().len(), 3);
  }

  #[test]
  fn the_queue_stops_when_the_session_is_gone() {
    let hub = hub();
    let q = Queue::default();
    let (id, _) = queued(&hub, &q, "r1");
    q.tick(&hub, &FakeRunner::with(vec![Err(RunErr::Gone)]), Instant::now());
    assert_eq!(state(&hub, &id), Some(("undelivered".into(), "runner".into(), "session closed".into())));
    assert!(q.is_empty());
  }

  #[test]
  fn the_queue_drops_a_job_when_a_newer_event_exists() {
    let hub = hub();
    let q = Queue::default();
    let card = CardIn { source: Source { runner_session: Some("r1".into()), ..mcp("Q").source }, ..mcp("Q") };
    let id = hub.create(card).unwrap().id;
    hub.answer(&id, AnswerIn { deferred: true, ..Default::default() }).unwrap();
    let first = hub.routing(&id).unwrap().unwrap().latest_seq;
    let e1 = Event { kind: "answer".into(), seq: first, ..Default::default() };
    new_route(&hub, &q, &FakeSocket::default(), &id, &e1);
    hub.message(&id, MessageIn { text: "newer".into(), ..Default::default() }).unwrap();
    let run = FakeRunner::with(vec![]);
    q.tick(&hub, &run, Instant::now());
    assert!(run.calls().is_empty());
    assert!(q.is_empty());
  }

  #[test]
  fn the_queue_replaces_an_entry_with_the_newer_event() {
    let hub = hub();
    let q = Queue::default();
    let card = CardIn { source: Source { runner_session: Some("r1".into()), ..mcp("Q").source }, ..mcp("Q") };
    let id = hub.create(card).unwrap().id;
    hub.answer(&id, AnswerIn { deferred: true, ..Default::default() }).unwrap();
    let m = hub.message(&id, MessageIn { text: "newer".into(), ..Default::default() }).unwrap();
    let s = FakeSocket::default();
    new_route(&hub, &q, &s, &id, &Event { kind: "answer".into(), seq: 1, ..Default::default() });
    new_route(&hub, &q, &s, &id, &m);
    assert_eq!(q.lock().len(), 1);
    let run = FakeRunner::with(vec![]);
    q.tick(&hub, &run, Instant::now());
    assert_eq!(run.calls().len(), 1);
    assert!(run.calls()[0].1.contains("wrote on card"));
  }

  #[test]
  fn the_queue_reports_a_closed_card_and_a_gone_session() {
    let hub = hub();
    let q = Queue::default();
    let open = hub.create(hook("stopped", Some("r1"), "claude-code")).unwrap().id;
    let m = hub.message(&open, MessageIn { text: "hey".into(), ..Default::default() }).unwrap();
    assert_eq!(new_route(&hub, &q, &FakeSocket::default(), &open, &m), RouteOutcome::Queued);
    hub.close_session("claude-code", "s1").unwrap();
    let pid = CardIn { source: Source { pid: Some(1), runner_session: Some("r2".into()), ..mcp("P").source }, ..mcp("P") };
    let gone = hub.create(pid).unwrap().id;
    let e = hub.message(&gone, MessageIn { text: "hey".into(), ..Default::default() }).unwrap();
    assert_eq!(new_route(&hub, &q, &FakeSocket::default(), &gone, &e), RouteOutcome::Queued);
    hub.check_liveness(|_| false);
    let run = FakeRunner::with(vec![]);
    q.tick(&hub, &run, Instant::now());
    assert!(run.calls().is_empty() && q.is_empty());
    assert_eq!(state(&hub, &open).unwrap().2, "session closed");
    assert_eq!(state(&hub, &gone).unwrap().2, "session closed");
  }

  #[test]
  fn the_queue_leaves_the_row_to_a_listening_agent() {
    let hub = hub();
    let q = Queue::default();
    let card = CardIn { source: Source { runner_session: Some("r2".into()), ..mcp("Q").source }, ..mcp("Q") };
    let id = hub.create(card).unwrap().id;
    let e = hub.message(&id, MessageIn { text: "hey".into(), ..Default::default() }).unwrap();
    assert_eq!(new_route(&hub, &q, &FakeSocket::default(), &id, &e), RouteOutcome::Queued);
    let waiter = listen(&hub, &id, e.seq);
    let run = FakeRunner::with(vec![]);
    q.tick(&hub, &run, Instant::now());
    assert!(run.calls().is_empty() && q.is_empty());
    assert_eq!(state(&hub, &id).unwrap().0, "delivered");
    hub.answer(&id, AnswerIn { dismissed: true, ..Default::default() }).unwrap();
    waiter.join().unwrap();
  }

  #[test]
  fn the_queue_gives_up_after_two_hours() {
    let hub = hub();
    let q = Queue::default();
    let (id, _) = queued(&hub, &q, "r1");
    let run = FakeRunner::with(vec![Err(RunErr::Busy), Err(RunErr::Busy)]);
    q.tick(&hub, &run, Instant::now() + QUEUE_MAX - Duration::from_secs(60));
    assert_eq!(state(&hub, &id).unwrap().0, "queued");
    q.tick(&hub, &run, Instant::now() + QUEUE_MAX + Duration::from_secs(1));
    assert_eq!(state(&hub, &id), Some(("undelivered".into(), "runner".into(), "timed out".into())));
    assert!(q.is_empty());
  }

  #[test]
  fn queued_rows_become_undelivered_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("d.db");
    let sink: Sink = Box::new(|_, _| {});
    let hub = Hub::new(Store::open(&path).unwrap(), sink);
    let (id, _) = queued(&hub, &Queue::default(), "r1");
    assert_eq!(state(&hub, &id).unwrap().0, "queued");
    drop(hub);
    let hub = Hub::new(Store::open(&path).unwrap(), Box::new(|_, _| {}));
    assert_eq!(state(&hub, &id), Some(("undelivered".into(), "runner".into(), "desktop restarted".into())));
  }

  #[test]
  fn line_comments_are_part_of_the_hook_text() {
    let e = Event {
      kind: "answer".into(),
      note: Some("after lunch".into()),
      line_comments: vec![LineComment { file: "a.rs".into(), line: 3, side: None, text: "rename".into() }],
      ..Default::default()
    };
    assert_eq!(delivery_text(&e).unwrap(), "after lunch; a.rs:3: rename");
  }

  fn answer_event() -> Event {
    Event { kind: "answer".into(), ..Default::default() }
  }

  #[test]
  fn delivery_never_types_the_choice() {
    let e = Event { choice_label: Some("rm -rf x".into()), choice: Some("$(id)".into()), ..answer_event() };
    assert!(delivery_text(&e).is_none());
    let with_note = Event { note: Some("ok".into()), ..e };
    assert_eq!(delivery_text(&with_note).unwrap(), "ok");
  }

  #[test]
  fn delivery_strips_control_characters_and_newlines() {
    let e = Event { free_text: Some("a\u{1b}[31m\nb\r\n\tc".into()), ..answer_event() };
    assert_eq!(delivery_text(&e).unwrap(), "a [31m b c");
  }

  #[test]
  fn delivery_skips_dismissed_deferred_and_empty() {
    assert!(delivery_text(&Event { dismissed: true, free_text: Some("x".into()), ..answer_event() }).is_none());
    assert!(delivery_text(&Event { deferred: true, free_text: Some("x".into()), ..answer_event() }).is_none());
    assert!(delivery_text(&answer_event()).is_none());
    let long = Event { free_text: Some("x".repeat(DELIVERY_MAX * 2)), ..answer_event() };
    assert_eq!(delivery_text(&long).unwrap().len(), DELIVERY_MAX);
  }

  const OC: &str = "http://127.0.0.1:4096";
  const OC_SES: &str = "ses_abc123";
  const PASS: &str = "pw-SECRET-77";

  fn oc_inbox(endpoint: &str, session: Option<&str>, password: Option<&str>) -> Inbox {
    Inbox {
      kind: "opencode".into(),
      endpoint: endpoint.into(),
      token: password.map(Secret::new),
      session: session.map(Into::into),
    }
  }

  fn oc_route(hub: &Hub, q: &Queue, s: &FakeSocket, o: &FakeOpencode, id: &str, e: &Event) -> RouteOutcome {
    route_with(hub, q, s, o, id, e, None)
  }

  #[test]
  fn an_opencode_target_is_pushed_and_recorded_as_sent() {
    let hub = hub();
    let id = hub.create_with(mcp("Q"), Some(oc_inbox(OC, Some(OC_SES), Some(PASS)))).unwrap().id;
    let e = answer(&hub, &id, None);
    let o = FakeOpencode::default();
    assert_eq!(oc_route(&hub, &Queue::default(), &FakeSocket::default(), &o, &id, &e), RouteOutcome::Sent);
    let calls = o.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!((calls[0].0.as_str(), calls[0].1.as_deref(), calls[0].2.as_str()), (OC, Some(PASS), OC_SES));
    assert!(calls[0].3.contains(&format!("card {id}")) && calls[0].3.contains("get_answer"));
    assert_eq!(state(&hub, &id), Some(("sent".into(), "opencode".into(), String::new())));
  }

  #[test]
  fn an_opencode_target_works_without_a_password() {
    let hub = hub();
    let id = hub.create_with(mcp("Q"), Some(oc_inbox(OC, Some(OC_SES), None))).unwrap().id;
    let e = answer(&hub, &id, None);
    let o = FakeOpencode::default();
    assert_eq!(oc_route(&hub, &Queue::default(), &FakeSocket::default(), &o, &id, &e), RouteOutcome::Sent);
    assert_eq!(o.calls()[0].1, None);
  }

  #[test]
  fn an_opencode_sent_row_turns_delivered_when_the_agent_reads_the_answer() {
    let hub = hub();
    let id = hub.create_with(mcp("Q"), Some(oc_inbox(OC, Some(OC_SES), None))).unwrap().id;
    let e = answer(&hub, &id, None);
    let o = FakeOpencode::default();
    assert_eq!(oc_route(&hub, &Queue::default(), &FakeSocket::default(), &o, &id, &e), RouteOutcome::Sent);
    hub.wait(&id, 0, Duration::from_secs(2), false).unwrap();
    assert_eq!(state(&hub, &id), Some(("delivered".into(), "agent".into(), String::new())));
  }

  #[test]
  fn a_gone_opencode_target_is_dropped_and_the_runner_queue_takes_over() {
    let hub = hub();
    let card = CardIn { source: Source { runner_session: Some("r1".into()), ..mcp("Q").source }, ..mcp("Q") };
    let id = hub.create_with(card, Some(oc_inbox(OC, Some(OC_SES), None))).unwrap().id;
    let e = answer(&hub, &id, None);
    let o = FakeOpencode::with(vec![Err(PushErr::Gone)]);
    let q = Queue::default();
    assert_eq!(oc_route(&hub, &q, &FakeSocket::default(), &o, &id, &e), RouteOutcome::Queued);
    assert!(hub.routing(&id).unwrap().unwrap().targets.is_empty());
    assert!(!q.is_empty());
    let bare = hub.create_with(mcp("R"), Some(oc_inbox(OC, Some(OC_SES), None))).unwrap().id;
    let e = answer(&hub, &bare, None);
    let o = FakeOpencode::with(vec![Err(PushErr::Gone)]);
    assert_eq!(oc_route(&hub, &Queue::default(), &FakeSocket::default(), &o, &bare, &e), RouteOutcome::Undelivered);
    assert!(hub.routing(&bare).unwrap().unwrap().targets.is_empty());
  }

  #[test]
  fn another_opencode_error_keeps_the_target_and_falls_through() {
    let hub = hub();
    let id = hub.create_with(mcp("Q"), Some(oc_inbox(OC, Some(OC_SES), None))).unwrap().id;
    let e = answer(&hub, &id, None);
    let o = FakeOpencode::with(vec![Err(PushErr::Other)]);
    assert_eq!(oc_route(&hub, &Queue::default(), &FakeSocket::default(), &o, &id, &e), RouteOutcome::Undelivered);
    assert_eq!(hub.routing(&id).unwrap().unwrap().targets.len(), 1);
  }

  #[test]
  fn a_gone_claude_target_falls_through_to_the_opencode_target() {
    let hub = hub();
    let id = hub.create_with(mcp("Q"), Some(inbox(SOCK))).unwrap().id;
    hub.create_with(CardIn { id: Some(id.clone()), ..mcp("Q") }, Some(oc_inbox(OC, Some(OC_SES), None))).unwrap();
    let e = answer(&hub, &id, None);
    let s = FakeSocket::with(vec![Err(PushErr::Gone)]);
    let o = FakeOpencode::default();
    assert_eq!(oc_route(&hub, &Queue::default(), &s, &o, &id, &e), RouteOutcome::Sent);
    assert_eq!(s.calls().len(), 1);
    assert_eq!(o.calls().len(), 1);
    assert_eq!(state(&hub, &id).unwrap().1, "opencode");
  }

  #[test]
  fn an_opencode_target_is_never_offered_to_the_claude_socket() {
    let hub = hub();
    let id = hub.create_with(mcp("Q"), Some(oc_inbox(OC, Some(OC_SES), Some(PASS)))).unwrap().id;
    let e = answer(&hub, &id, None);
    let s = FakeSocket::default();
    oc_route(&hub, &Queue::default(), &s, &FakeOpencode::default(), &id, &e);
    assert!(s.calls().is_empty());
  }

  #[test]
  fn an_opencode_port_swap_changes_the_bound_target() {
    let hub = hub();
    let id = hub.create_with(mcp("Q"), Some(oc_inbox(OC, Some(OC_SES), None))).unwrap().id;
    let bound = hub.routing(&id).unwrap().unwrap().target.unwrap();
    assert!(bound.starts_with(&format!("opencode:{OC_SES}@")));
    hub.drop_target(&id, OC);
    hub.create_with(CardIn { id: Some(id.clone()), ..mcp("Q") }, Some(oc_inbox("http://127.0.0.1:4097", Some(OC_SES), None)))
      .unwrap();
    let e = answer(&hub, &id, None);
    let o = FakeOpencode::default();
    let out = route_with(&hub, &Queue::default(), &FakeSocket::default(), &o, &id, &e, Some(&bound));
    assert_eq!(out, RouteOutcome::TargetChanged);
    assert!(o.calls().is_empty());
  }

  #[test]
  fn invalid_opencode_inboxes_are_not_stored() {
    let hub = hub();
    for (endpoint, session) in [
      ("http://localhost:4096", Some(OC_SES)),
      ("http://127.0.0.1:04096", Some(OC_SES)),
      ("http://127.0.0.1:4096/", Some(OC_SES)),
      ("http://192.0.2.1:4096", Some(OC_SES)),
      (OC, Some("bad/id")),
      (OC, Some("")),
      (OC, None),
    ] {
      let id = hub.create_with(mcp(endpoint), Some(oc_inbox(endpoint, session, None))).unwrap().id;
      assert!(hub.routing(&id).unwrap().unwrap().targets.is_empty(), "{endpoint} {session:?}");
    }
    let v6 = hub.create_with(mcp("v6"), Some(oc_inbox("http://[::1]:4096", Some(OC_SES), None))).unwrap().id;
    assert_eq!(hub.routing(&v6).unwrap().unwrap().targets.len(), 1);
  }

  #[test]
  fn the_opencode_password_never_leaves_the_routing_secret() {
    let hub = hub();
    let id = hub.create_with(mcp("Q"), Some(oc_inbox(OC, Some(OC_SES), Some(PASS)))).unwrap().id;
    let r = hub.routing(&id).unwrap().unwrap();
    assert!(!r.target.as_deref().unwrap().contains(PASS));
    assert!(!format!("{:?}", r.targets).contains(PASS));
    assert!(!serde_json::to_string(&hub.get(&id).unwrap()).unwrap().contains(PASS));
    let e = answer(&hub, &id, None);
    let o = FakeOpencode::with(vec![Err(PushErr::Other)]);
    oc_route(&hub, &Queue::default(), &FakeSocket::default(), &o, &id, &e);
    assert!(!format!("{:?}", hub.get(&id).unwrap()).contains(PASS));
    assert!(!format!("{:?} {:?}", PushErr::Gone, PushErr::Other).contains(PASS));
  }

  #[test]
  fn closing_the_session_purges_opencode_targets() {
    let hub = hub();
    let card = CardIn { kind: "stopped".into(), reply_via: "hook".into(), ..hook("stopped", None, "opencode") };
    let id = hub.create_with(card, Some(oc_inbox(OC, Some(OC_SES), Some(PASS)))).unwrap().id;
    assert_eq!(hub.routing(&id).unwrap().unwrap().targets.len(), 1);
    hub.close_session("opencode", "s1").unwrap();
    assert!(hub.routing(&id).unwrap().unwrap().targets.is_empty());
  }

  struct Fake {
    addr: std::net::SocketAddr,
    seen: Arc<Mutex<Vec<String>>>,
    accepted: Arc<std::sync::atomic::AtomicUsize>,
  }

  fn read_request(c: &mut std::net::TcpStream) -> String {
    use std::io::Read;
    c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
      let n = c.read(&mut chunk).unwrap_or(0);
      if n == 0 {
        break;
      }
      buf.extend_from_slice(&chunk[..n]);
      let text = String::from_utf8_lossy(&buf).to_string();
      if let Some(i) = text.find("\r\n\r\n") {
        let want = text[..i]
          .lines()
          .find_map(|l| l.strip_prefix("Content-Length: ").and_then(|v| v.parse::<usize>().ok()))
          .unwrap_or(0);
        if buf.len() >= i + 4 + want {
          break;
        }
      }
    }
    String::from_utf8_lossy(&buf).to_string()
  }

  fn fake_opencode(listing: &'static str, post_status: &'static str) -> Fake {
    use std::io::Write;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let accepted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (s2, a2) = (seen.clone(), accepted.clone());
    std::thread::spawn(move || {
      for c in listener.incoming() {
        let Ok(mut c) = c else { break };
        a2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let req = read_request(&mut c);
        let reply = if req.starts_with("GET ") {
          format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{listing}", listing.len())
        } else {
          format!("HTTP/1.1 {post_status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        };
        s2.lock().unwrap().push(req);
        let _ = c.write_all(reply.as_bytes());
      }
    });
    Fake { addr, seen, accepted }
  }

  const LISTING: &str = r#"[
    {"info":{"role":"user","agent":"old","model":{"providerID":"p0","modelID":"m0"}},"parts":[]},
    {"info":{"role":"user","agent":"build","model":{"providerID":"anthropic","modelID":"opus"}},"parts":[]},
    {"info":{"role":"assistant","agent":"build"},"parts":[]}
  ]"#;

  fn uid() -> u32 {
    unsafe { libc::getuid() }
  }

  fn lsof_ok() -> bool {
    std::process::Command::new("lsof").arg("-v").output().is_ok()
  }

  fn yes(_: u32, _: SocketAddr) -> Result<bool, ()> {
    Ok(true)
  }

  #[test]
  fn the_http_sender_reads_the_last_user_prompt_and_posts_it_back() {
    let f = fake_opencode(LISTING, "204 No Content");
    let url = loopback::canonical_url(f.addr);
    assert_eq!(deliver_opencode(&url, Some(PASS), OC_SES, "wake up", uid(), &yes), Ok(()));
    let seen = f.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert!(seen[0].starts_with(&format!("GET /session/{OC_SES}/message?limit=20 HTTP/1.1")));
    assert!(seen[1].starts_with(&format!("POST /session/{OC_SES}/prompt_async HTTP/1.1")));
    let header = loopback::basic_header(PASS);
    assert!(seen.iter().all(|r| r.contains(&format!("Authorization: {header}"))));
    let body: serde_json::Value = serde_json::from_str(seen[1].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(
      body,
      json!({"parts": [{"type": "text", "text": "wake up"}], "agent": "build", "model": {"providerID": "anthropic", "modelID": "opus"}})
    );
  }

  #[test]
  fn the_http_sender_sends_no_authorization_without_a_password() {
    let f = fake_opencode(LISTING, "204 No Content");
    let url = loopback::canonical_url(f.addr);
    assert_eq!(deliver_opencode(&url, None, OC_SES, "x", uid(), &yes), Ok(()));
    assert!(f.seen.lock().unwrap().iter().all(|r| !r.contains("Authorization")));
  }

  #[test]
  fn the_http_sender_checks_the_real_listener_owner() {
    if !lsof_ok() {
      eprintln!("lsof missing, skipped");
      return;
    }
    let f = fake_opencode(LISTING, "204 No Content");
    let url = loopback::canonical_url(f.addr);
    assert_eq!(deliver_opencode(&url, None, OC_SES, "x", uid(), &loopback::listener_owned), Ok(()));
  }

  #[test]
  fn nothing_is_sent_when_the_listener_is_not_ours() {
    let f = fake_opencode(LISTING, "204 No Content");
    let url = loopback::canonical_url(f.addr);
    let no = |_: u32, _: SocketAddr| Ok(false);
    assert_eq!(deliver_opencode(&url, Some(PASS), OC_SES, "x", uid(), &no), Err(PushErr::Gone));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(f.accepted.load(std::sync::atomic::Ordering::SeqCst), 0);
  }

  #[test]
  fn nothing_is_sent_and_the_target_is_kept_when_the_owner_check_fails() {
    let f = fake_opencode(LISTING, "204 No Content");
    let url = loopback::canonical_url(f.addr);
    let unknown = |_: u32, _: SocketAddr| Err(());
    assert_eq!(deliver_opencode(&url, Some(PASS), OC_SES, "x", uid(), &unknown), Err(PushErr::Other));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(f.accepted.load(std::sync::atomic::Ordering::SeqCst), 0);
  }

  #[test]
  fn a_long_turn_without_a_user_message_in_the_window_uses_the_newest_assistant() {
    let msg = |i: usize| format!(r#"{{"info":{{"role":"assistant","agent":"build","providerID":"p{i}","modelID":"m{i}"}},"parts":[]}}"#);
    let listing: &'static str = Box::leak(format!("[{}]", (0..25).map(msg).collect::<Vec<_>>().join(",")).into_boxed_str());
    let f = fake_opencode(listing, "204 No Content");
    let url = loopback::canonical_url(f.addr);
    assert_eq!(deliver_opencode(&url, None, OC_SES, "x", uid(), &yes), Ok(()));
    let seen = f.seen.lock().unwrap().clone();
    let body: serde_json::Value = serde_json::from_str(seen[1].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["agent"], "build");
    assert_eq!(body["model"], json!({"providerID": "p24", "modelID": "m24"}));
  }

  #[test]
  fn the_assistant_fallback_accepts_mode_and_a_user_message_wins() {
    let mode = r#"[{"info":{"role":"assistant","mode":"plan","providerID":"p","modelID":"m"}}]"#;
    let f = fake_opencode(mode, "204 No Content");
    let url = loopback::canonical_url(f.addr);
    assert_eq!(deliver_opencode(&url, None, OC_SES, "x", uid(), &yes), Ok(()));
    let seen = f.seen.lock().unwrap().clone();
    let body: serde_json::Value = serde_json::from_str(seen[1].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["agent"], "plan");
    let both = r#"[{"info":{"role":"user","agent":"build","model":{"providerID":"u","modelID":"um"}}},{"info":{"role":"assistant","agent":"a","providerID":"p","modelID":"m"}}]"#;
    assert_eq!(last_user_prompt(both.as_bytes()), Some(("build".to_string(), json!({"providerID": "u", "modelID": "um"}))));
  }

  #[test]
  fn an_unreadable_last_user_message_posts_nothing() {
    for listing in ["[]", "not json", r#"[{"info":{"role":"user"}}]"#, r#"[{"info":{"role":"assistant","agent":"a"}}]"#] {
      let f = fake_opencode(listing, "204 No Content");
      let url = loopback::canonical_url(f.addr);
      assert_eq!(deliver_opencode(&url, None, OC_SES, "x", uid(), &yes), Err(PushErr::Other), "{listing}");
      assert_eq!(f.seen.lock().unwrap().len(), 1);
    }
  }

  #[test]
  fn the_http_sender_maps_statuses() {
    for (status, want) in [
      ("404 Not Found", Err(PushErr::Gone)),
      ("401 Unauthorized", Err(PushErr::Gone)),
      ("403 Forbidden", Err(PushErr::Gone)),
      ("500 Internal Server Error", Err(PushErr::Other)),
      ("302 Found", Err(PushErr::Other)),
      ("200 OK", Ok(())),
    ] {
      let f = fake_opencode(LISTING, status);
      let url = loopback::canonical_url(f.addr);
      assert_eq!(deliver_opencode(&url, None, OC_SES, "x", uid(), &yes), want, "{status}");
    }
  }

  #[test]
  fn a_refused_port_and_bad_input_are_gone() {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}");
    assert_eq!(deliver_opencode(&url, None, OC_SES, "x", uid(), &yes), Err(PushErr::Gone));
    assert_eq!(deliver_opencode("http://example.com:80", None, OC_SES, "x", uid(), &yes), Err(PushErr::Gone));
    assert_eq!(deliver_opencode(&url, None, "../x", "x", uid(), &yes), Err(PushErr::Gone));
  }

  mod real_opencode {
    use super::*;

    fn var(name: &str) -> String {
      std::env::var(name).unwrap_or_else(|_| panic!("{name} is required"))
    }

    fn pass() -> Option<String> {
      std::env::var("TMGR_E2E_OPENCODE_PASSWORD").ok()
    }

    fn get(path: &str, password: Option<&str>) -> serde_json::Value {
      let addr = loopback::parse_url(&var("TMGR_E2E_OPENCODE_URL")).unwrap();
      let auth = password.map(loopback::basic_header);
      let (status, body) = loopback::request(addr, "GET", path, auth.as_deref(), None, Duration::from_secs(5)).unwrap();
      assert_eq!(status, 200, "{path}");
      serde_json::from_slice(&body).unwrap()
    }

    fn messages(session: &str) -> Vec<serde_json::Value> {
      get(&format!("/session/{session}/message"), pass().as_deref()).as_array().unwrap().clone()
    }

    fn user_with(session: &str, text: &str) -> Option<serde_json::Value> {
      messages(session).into_iter().find(|m| {
        m["info"]["role"] == "user" && m["parts"].as_array().is_some_and(|p| p.iter().any(|p| p["text"] == text))
      })
    }

    fn wait_for<T>(secs: u64, mut f: impl FnMut() -> Option<T>) -> T {
      let end = Instant::now() + Duration::from_secs(secs);
      loop {
        if let Some(v) = f() {
          return v;
        }
        assert!(Instant::now() < end, "timed out");
        std::thread::sleep(Duration::from_millis(500));
      }
    }

    fn send(session: &str, text: &str) -> Result<(), PushErr> {
      HttpOpencode.send(&var("TMGR_E2E_OPENCODE_URL"), pass().as_deref(), session, text)
    }

    #[test]
    #[ignore]
    fn an_idle_session_gets_the_message_and_keeps_its_agent() {
      let session = var("TMGR_E2E_OPENCODE_SESSION");
      let agent = messages(&session).iter().rev().find(|m| m["info"]["role"] == "user").unwrap()["info"]["agent"].clone();
      assert!(agent.is_string());
      let text = format!("wake-up {}", std::process::id());
      assert_eq!(send(&session, &text), Ok(()));
      let msg = wait_for(10, || user_with(&session, &text));
      assert_eq!(msg["info"]["agent"], agent);
    }

    #[test]
    #[ignore]
    fn a_busy_session_queues_the_message_and_answers_it_later() {
      let session = var("TMGR_E2E_OPENCODE_BUSY_SESSION");
      let dir = var("TMGR_E2E_OPENCODE_BUSY_DIR");
      let status = get(&format!("/session/status?directory={dir}"), pass().as_deref());
      assert_eq!(status[&session]["type"], "busy", "the session must be busy: {status}");
      let text = format!("queued {}", std::process::id());
      assert_eq!(send(&session, &text), Ok(()));
      let msg = wait_for(10, || user_with(&session, &text));
      let id = msg["info"]["id"].clone();
      wait_for(300, || {
        messages(&session).into_iter().find(|m| m["info"]["role"] == "assistant" && m["info"]["parentID"] == id)
      });
    }

    #[test]
    #[ignore]
    fn unknown_sessions_wrong_passwords_and_dead_ports_are_gone() {
      let url = var("TMGR_E2E_OPENCODE_URL");
      let session = var("TMGR_E2E_OPENCODE_SESSION");
      assert_eq!(send("ses_000000000000zzzzzzzzzzzzzz", "x"), Err(PushErr::Gone));
      assert_eq!(HttpOpencode.send(&url, Some("wrong-password"), &session, "x"), Err(PushErr::Gone));
      if pass().is_some() {
        assert_eq!(HttpOpencode.send(&url, None, &session, "x"), Err(PushErr::Gone));
      }
      let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
      assert_eq!(HttpOpencode.send(&format!("http://127.0.0.1:{port}"), None, &session, "x"), Err(PushErr::Gone));
    }

    #[test]
    #[ignore]
    fn a_listener_of_another_user_is_not_trusted() {
      let session = var("TMGR_E2E_OPENCODE_SESSION");
      let addr = loopback::parse_url(&var("TMGR_E2E_OPENCODE_URL")).unwrap();
      let other = unsafe { libc::getuid() }.wrapping_add(1);
      assert_eq!(loopback::listener_owned(other, addr), Ok(false));
      assert_eq!(deliver_opencode(&var("TMGR_E2E_OPENCODE_URL"), pass().as_deref(), &session, "x", other, &loopback::listener_owned), Err(PushErr::Gone));
    }
  }

  #[test]
  fn a_reply_appends_the_quote_after_the_text() {
    let e = Event {
      kind: "message".into(),
      text: Some("the first one".into()),
      reply_to: Some(1),
      reply_quote: Some("Agent: which\noption?".into()),
      ..Default::default()
    };
    let t = text_for("hook", "c1", &e).unwrap();
    assert_eq!(t, "the first one (replying to: Agent: which option?)");
    let phone = Event { via: Some("phone".into()), ..e.clone() };
    assert_eq!(
      text_for("hook", "c1", &phone).unwrap(),
      "Owner via phone: the first one (replying to: Agent: which option?)"
    );
    let long = Event { text: Some("x".repeat(DELIVERY_MAX * 2)), ..e };
    assert_eq!(text_for("hook", "c1", &long).unwrap().len(), DELIVERY_MAX);
  }

  #[test]
  fn a_slash_command_reply_stays_a_bare_command() {
    let e = Event {
      kind: "message".into(),
      text: Some("/quit".into()),
      via: Some("phone".into()),
      reply_to: Some(1),
      reply_quote: Some("Agent: done?".into()),
      ..Default::default()
    };
    assert_eq!(text_for("hook", "c1", &e).unwrap(), "Owner via phone: /quit");
    let desktop = Event { via: None, ..e };
    assert_eq!(text_for("hook", "c1", &desktop).unwrap(), "/quit");
  }

  #[test]
  fn a_withdrawn_event_is_never_pushed_to_the_session_or_queued() {
    let hub = hub();
    let q = Queue::default();
    let card = CardIn {
      creator: vec!["pid:1".into()],
      source: Source { runner_session: Some("r1".into()), ..mcp("Q").source },
      ..mcp("Q")
    };
    let id = hub.create_with(card, Some(inbox(SOCK))).unwrap().id;
    hub.withdraw(&id, "wrong card", &["pid:1".to_owned()]).unwrap();
    let e = hub.wait(&id, 0, Duration::ZERO, true).unwrap().1.unwrap();
    assert!(e.withdrawn && e.is_final());
    let s = FakeSocket::default();
    assert_eq!(new_route(&hub, &q, &s, &id, &e), RouteOutcome::Skipped);
    assert!(s.calls().is_empty());
    assert!(q.is_empty());
    assert_eq!(state(&hub, &id), Some(("delivered".into(), "agent".into(), String::new())));
  }

  #[test]
  fn a_card_with_a_queued_owner_message_cannot_be_withdrawn_and_the_message_is_still_typed() {
    let hub = hub();
    let q = Queue::default();
    let card = CardIn {
      creator: vec!["pid:1".into()],
      source: Source { runner_session: Some("r1".into()), ..mcp("Q").source },
      ..mcp("Q")
    };
    let id = hub.create(card).unwrap().id;
    let msg = hub.message(&id, MessageIn { text: "hello".into(), ..Default::default() }).unwrap();
    assert_eq!(new_route(&hub, &q, &FakeSocket::default(), &id, &msg), RouteOutcome::Queued);
    let err = hub.withdraw(&id, "wrong card", &["pid:1".to_owned()]).unwrap_err();
    assert_eq!(err, "the owner wrote on this card; read it first (get_answer, or tmgr ask --replaces <id> --wait)");
    assert!(!q.is_empty());
  }
}
