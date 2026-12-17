mod allowed;
mod api;
mod bundle;
pub(crate) mod commands;
mod conn;
mod dir;
mod flag;
mod folder;
#[cfg(all(test, unix))]
mod live;
#[cfg(all(test, unix))]
mod mock;
pub(crate) mod pump;
mod render;
pub(crate) mod remote_shell;
pub(crate) mod sanitize;
pub(crate) mod shell;
mod task_lookup;

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};
use tmgr_ipc::api::{caps, method, AutopilotCommand, AutopilotStatus, ClientMsg, Resize, Scroll, ServerMsg};

pub(crate) use api::check_session_id;
use api::{find_session, list_sessions, session_from_value, state_from_value, Detail, RunnerSession, RunnerState, StartRun, TaskRef};
use conn::{input_frame, read_frame, write_frame, write_json, Conn, Frame, ConnError, Welcome, MAX_INPUT, UPDATE_RUNNER};
use dir::Sock;
use flag::Flag;
use pump::{run_attach, run_watch, Coalescer, Shared, TermFrame, WatchEvent};

pub type Connector = Arc<dyn Fn() -> Result<(Conn, Welcome), ConnError> + Send + Sync>;

const MAX_COLS: u32 = tmgr_ipc::api::limits::MAX_COLS as u32;
const MAX_ROWS: u32 = tmgr_ipc::api::limits::MAX_ROWS as u32;
const LIST_THROTTLE: Duration = Duration::from_millis(500);
const WATCH_FLUSH: Duration = Duration::from_millis(100);
const TERM_WRITE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RunnerStatus {
  pub state: &'static str,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub version: Option<String>,
  pub caps: Vec<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TermInfo {
  pub session: String,
  pub name: String,
  pub task: Option<TaskRef>,
  pub state: RunnerState,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagerTermInfo {
  pub attach_id: u64,
  pub session: String,
  pub name: String,
  pub task: Option<TaskRef>,
  pub state: RunnerState,
}

#[derive(Debug, Clone, Copy)]
pub struct ManagerAttachTicket {
  attach_id: u64,
  manager_gen: u64,
}

struct WatchHandle {
  stop: Arc<AtomicBool>,
  sock: Sock,
}

pub(crate) struct TermHandle {
  shared: Arc<Shared>,
  writer: Mutex<Sock>,
  sock: Sock,
}

struct RemotePtyHandle {
  shared: Arc<Shared>,
  stream_id: String,
  relay: Arc<dyn crate::manager::relay::port::RelayPort>,
  last_remote_seq: AtomicU64,
}

#[derive(Clone)]
enum ManagerTerm {
  Local { sid: String, handle: Arc<TermHandle> },
  Remote(Arc<RemotePtyHandle>),
}

struct ManagerTerms {
  next_attach_id: u64,
  gen: u64,
  handles: HashMap<u64, ManagerTerm>,
}

struct Inner {
  flag: Flag,
  connector: Connector,
  watchers: Mutex<HashMap<u64, WatchHandle>>,
  terms: Mutex<HashMap<String, Arc<TermHandle>>>,
  manager_terms: Mutex<ManagerTerms>,
  shells: Mutex<HashMap<String, shell::ShellEntry>>,
  kinds: Mutex<HashMap<String, bool>>,
  shell_ids: Mutex<HashMap<String, String>>,
  next_watch: AtomicU64,
  disable_gen: AtomicU64,
  closes: Mutex<HashMap<String, u64>>,
  switching: Mutex<std::collections::HashSet<String>>,
}

#[derive(Clone)]
pub struct Runner(Arc<Inner>);

pub struct ChatFeed {
  stream: Sock,
}

pub enum Push {
  Chat(Value),
  Activity(tmgr_ipc::chat::ChatActivity),
}

impl ChatFeed {
  pub fn next_push(&mut self) -> Result<Option<Push>, String> {
    loop {
      match read_frame(&mut self.stream).map_err(|e| sanitize::text(&e.to_string(), 200))? {
        Some(Frame::Json(v)) => match serde_json::from_value::<ServerMsg>(v) {
          Ok(ServerMsg::Chat(push)) => return Ok(Some(Push::Chat(push))),
          Ok(msg @ ServerMsg::ChatActivity(_)) => {
            if let Some(activity) = msg.chat_activity() {
              return Ok(Some(Push::Activity(activity)));
            }
          }
          Ok(ServerMsg::Closed { reason }) => return Err(sanitize::text(&reason, 200)),
          _ => {}
        },
        Some(Frame::Bin(_)) => {}
        None => return Ok(None),
      }
    }
  }
}

pub struct SwitchGuard {
  runner: Runner,
  sid: String,
}

impl Drop for SwitchGuard {
  fn drop(&mut self) {
    lock(&self.runner.0.switching).remove(&self.sid);
  }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
  m.lock().unwrap_or_else(|e| e.into_inner())
}

fn err(e: ConnError) -> String {
  e.message().to_owned()
}

pub fn input_bytes(data: &str, binary: bool) -> Result<Vec<u8>, String> {
  if !binary {
    return Ok(data.as_bytes().to_vec());
  }
  data.chars().map(|c| u8::try_from(u32::from(c)).map_err(|_| "invalid binary input".to_owned())).collect()
}

pub fn clamp_size(cols: u32, rows: u32) -> (u16, u16) {
  (cols.clamp(1, MAX_COLS) as u16, rows.clamp(1, MAX_ROWS) as u16)
}

fn decode_utf8_streaming(tail: &mut Vec<u8>, input: &[u8]) -> String {
  if tail.is_empty() {
    if let Ok(s) = std::str::from_utf8(input) {
      return s.to_owned();
    }
  }
  tail.extend_from_slice(input);
  let mut out = String::with_capacity(tail.len());
  let mut offset = 0usize;
  while offset < tail.len() {
    match std::str::from_utf8(&tail[offset..]) {
      Ok(valid) => {
        out.push_str(valid);
        offset = tail.len();
      }
      Err(e) => {
        let valid_up_to = e.valid_up_to();
        if valid_up_to > 0 {
          if let Ok(valid) = std::str::from_utf8(&tail[offset..offset + valid_up_to]) {
            out.push_str(valid);
          }
          offset += valid_up_to;
        }
        if let Some(err_len) = e.error_len() {
          out.push('\u{FFFD}');
          offset += err_len;
        } else {
          break;
        }
      }
    }
  }
  if offset > 0 {
    tail.drain(..offset);
  }
  out
}

impl Runner {
  pub fn new(flag_path: PathBuf, connector: Connector) -> Runner {
    Runner(Arc::new(Inner {
      flag: Flag::load(flag_path),
      connector,
      watchers: Mutex::new(HashMap::new()),
      terms: Mutex::new(HashMap::new()),
      manager_terms: Mutex::new(ManagerTerms { next_attach_id: 0, gen: 0, handles: HashMap::new() }),
      shells: Mutex::new(HashMap::new()),
      kinds: Mutex::new(HashMap::new()),
      shell_ids: Mutex::new(HashMap::new()),
      next_watch: AtomicU64::new(1),
      disable_gen: AtomicU64::new(0),
      closes: Mutex::new(HashMap::new()),
      switching: Mutex::new(std::collections::HashSet::new()),
    }))
  }

  pub fn with_default_connector(flag_path: PathBuf) -> Runner {
    Runner::new(flag_path, Arc::new(dir::connect))
  }

  pub fn enabled(&self) -> bool {
    self.0.flag.get()
  }

  fn gate(&self) -> Result<(), String> {
    if self.enabled() {
      Ok(())
    } else {
      Err("disabled".to_owned())
    }
  }

  pub fn set_enabled(&self, on: bool) -> Result<(), String> {
    self.0.flag.set(on).map_err(|e| e.to_string())?;
    if !on {
      self.0.disable_gen.fetch_add(1, Ordering::SeqCst);
      self.stop_all();
    }
    Ok(())
  }

  fn generation(&self, sid: Option<&str>) -> (u64, u64) {
    let closes = sid.map_or(0, |s| lock(&self.0.closes).get(s).copied().unwrap_or(0));
    (self.0.disable_gen.load(Ordering::SeqCst), closes)
  }

  fn still_current(&self, sid: Option<&str>, g: (u64, u64)) -> Result<(), String> {
    if !self.enabled() || self.0.disable_gen.load(Ordering::SeqCst) != g.0 {
      return Err("disabled".to_owned());
    }
    if sid.is_some_and(|s| lock(&self.0.closes).get(s).copied().unwrap_or(0) != g.1) {
      return Err("detached".to_owned());
    }
    Ok(())
  }

  pub fn chat_call(&self, method: &str, params: Value) -> Result<Value, String> {
    self.gate()?;
    self.connect()?.0.call(method, params).map_err(err)
  }

  pub fn chat_call_within(&self, method: &str, params: Value, deadline: Duration) -> Result<Value, String> {
    self.gate()?;
    self.connect()?.0.call_within(method, params, deadline).map_err(err)
  }

  pub fn switch_plain(&self, session: &str, to: &str, model: &str, keep_bypass: bool) -> Result<tmgr_ipc::api::SwitchResp, String> {
    self.gate()?;
    api::check_session_id(session)?;
    let (mut conn, welcome) = self.connect()?;
    if !welcome.has(caps::SWITCH_V1) || !welcome.has(caps::SWITCH_MODEL_V1) {
      return Err("Update the tmgr runner to switch an agent with a model".to_owned());
    }
    let req = tmgr_ipc::api::SwitchReq { session: session.to_owned(), to: to.to_owned(), model: Some(model.to_owned()), keep_bypass };
    let value = serde_json::to_value(req).map_err(|e| e.to_string())?;
    let reply = conn.call(method::SESSIONS_SWITCH, value).map_err(err)?;
    let out: tmgr_ipc::api::SwitchResp = serde_json::from_value(reply).map_err(|e| format!("invalid switch reply: {e}"))?;
    if api::check_session_id(&out.new_session.id).is_err()
      || out.new_session.id == session
      || out.new_session.profile.as_deref() != Some(to)
      || out.new_session.handoff_from.as_deref() != Some(session)
      || !confirmed_switch_model(&out.new_session.argv, model)
    {
      return Err(format!("the runner started session {}, but did not confirm the requested handoff, profile, and model; inspect that session", out.new_session.id));
    }
    Ok(out)
  }

  pub fn chat_subscribe(&self) -> Result<ChatFeed, String> {
    self.gate()?;
    let (mut conn, welcome) = self.connect()?;
    let with_activity = welcome.has(caps::CHAT_ACTIVITY_V1) && conn.call("chat.subscribe", json!({"activity": true})).is_ok();
    if !with_activity {
      if welcome.has(caps::CHAT_ACTIVITY_V1) {
        conn = self.connect()?.0;
      }
      conn.call("chat.subscribe", Value::Null).map_err(err)?;
    }
    let _ = conn.stream.set_read_timeout(None);
    Ok(ChatFeed { stream: conn.stream })
  }

  fn connect(&self) -> Result<(Conn, Welcome), String> {
    (self.0.connector)().map_err(err)
  }

  pub fn status(&self) -> RunnerStatus {
    let status = |state, version, caps, message| RunnerStatus { state, version, caps, message };
    if !self.enabled() {
      return status("disabled", None, Vec::new(), None);
    }
    match (self.0.connector)() {
      Ok((_, w)) if !w.can_create_runs() => status("incompatible", Some(w.runner_version), w.caps, Some(UPDATE_RUNNER.to_owned())),
      Ok((_, w)) => status("ready", Some(w.runner_version), w.caps, None),
      Err(ConnError::Incompatible(m)) => status("incompatible", None, Vec::new(), Some(m)),
      Err(e) => status("absent", None, Vec::new(), Some(e.message().to_owned())),
    }
  }

  pub fn caps(&self) -> Result<Vec<String>, String> {
    self.gate()?;
    Ok(self.connect()?.1.caps)
  }

  pub fn profiles(&self) -> Result<Vec<Value>, String> {
    self.gate()?;
    Ok(api::PROFILES.iter().map(|(id, label)| json!({"id": id, "label": label})).collect())
  }

  pub fn sessions(&self) -> Result<Vec<RunnerSession>, String> {
    self.gate()?;
    list_sessions(&mut self.connect()?.0).map_err(err)
  }

  pub fn start_run(&self, r: &StartRun) -> Result<RunnerSession, String> {
    self.gate()?;
    let (mut conn, welcome) = self.connect()?;
    if !welcome.can_create_runs() {
      return Err(UPDATE_RUNNER.to_owned());
    }
    api::create_run(&mut conn, r, &welcome).map_err(err)
  }

  fn autopilot_conn(&self) -> Result<Conn, String> {
    self.gate()?;
    let (conn, welcome) = self.connect()?;
    if welcome.has(caps::AUTOPILOT_V1) {
      Ok(conn)
    } else {
      Err(UPDATE_RUNNER.to_owned())
    }
  }

  pub fn autopilot_status(&self) -> Result<AutopilotStatus, String> {
    api::autopilot_status(&mut self.autopilot_conn()?).map_err(err)
  }

  pub fn autopilot_control(&self, command: AutopilotCommand) -> Result<u64, String> {
    if !matches!(command, AutopilotCommand::Pause | AutopilotCommand::Resume | AutopilotCommand::Stop) {
      return Err("This autopilot command is not available from the desktop app".to_owned());
    }
    api::autopilot_control(&mut self.autopilot_conn()?, command).map_err(err)
  }

  pub fn config_path(&self) -> &std::path::Path {
    self.0.flag.path()
  }

  pub fn kill(&self, sid: &str) -> Result<(), String> {
    self.gate()?;
    api::check_session_id(sid)?;
    api::kill_session(&mut self.connect()?.0, sid).map_err(err)
  }

  pub fn session_infos(&self) -> Result<Vec<tmgr_ipc::api::SessionInfo>, String> {
    self.gate()?;
    api::session_infos(&mut self.connect()?.0).map_err(err)
  }

  pub fn login_problem(&self, profile: &str) -> Result<Option<String>, String> {
    self.gate()?;
    let (mut conn, welcome) = self.connect()?;
    if !welcome.has(caps::PROFILES_LOGIN_CHECK_V1) {
      return Ok(None);
    }
    Ok(api::login_problem(&mut conn, profile).unwrap_or(None))
  }

  pub fn begin_switch(&self, sid: &str) -> Result<SwitchGuard, String> {
    if !lock(&self.0.switching).insert(sid.to_owned()) {
      return Err("This session is already being switched".to_owned());
    }
    Ok(SwitchGuard { runner: self.clone(), sid: sid.to_owned() })
  }

  pub fn stop_for_switch(&self, sid: &str, reason: &str) -> Result<(), String> {
    self.gate()?;
    api::check_session_id(sid)?;
    let (mut conn, _) = self.connect()?;
    let exited = api::session_infos(&mut conn).map_err(err)?.iter().any(|s| s.id == sid && s.state.kind == tmgr_ipc::api::StateKind::Exited);
    if exited {
      return Ok(());
    }
    api::kill_session_with_reason(&mut conn, sid, reason).map_err(err)?;
    let end = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
      let gone = api::session_infos(&mut conn).map_err(err)?.iter().any(|s| s.id == sid && s.state.kind == tmgr_ipc::api::StateKind::Exited);
      if gone {
        return Ok(());
      }
      if std::time::Instant::now() >= end {
        return Err("The agent did not stop in time".to_owned());
      }
      std::thread::sleep(std::time::Duration::from_millis(150));
    }
  }

  pub fn session_exists(&self, sid: &str) -> Result<bool, String> {
    self.gate()?;
    api::check_session_id(sid)?;
    Ok(find_session(&mut self.connect()?.0, sid).map_err(err)?.is_some_and(|v| !api::has_kind(&v)))
  }

  pub fn watch(&self, sink: impl Fn(WatchEvent) -> bool + Send + Sync + 'static) -> Result<u64, String> {
    self.gate()?;
    let generation = self.generation(None);
    let (mut conn, _) = self.connect()?;
    conn.call(method::ATTACH_OPEN, json!({"sessions": []})).map_err(err)?;
    let _ = conn.stream.set_read_timeout(None);
    let sock = conn.stream.try_clone().map_err(|e| e.to_string())?;
    let id = self.0.next_watch.fetch_add(1, Ordering::SeqCst);
    let stop = Arc::new(AtomicBool::new(false));
    let pending = Arc::new(AtomicBool::new(false));
    let co = Arc::new(Coalescer::default());
    let gate = self.clone();
    let sink = Arc::new(move |ev: WatchEvent| match &ev {
      WatchEvent::State { session, .. } if gate.is_shell_event(session) => true,
      _ => sink(ev),
    });
    {
      let mut watchers = lock(&self.0.watchers);
      if let Err(e) = self.still_current(None, generation) {
        drop(watchers);
        stop.store(true, Ordering::SeqCst);
        let _ = sock.shutdown(std::net::Shutdown::Both);
        return Err(e);
      }
      watchers.insert(id, WatchHandle { stop: stop.clone(), sock });
    }

    let (s, p, k, c, me) = (sink.clone(), pending.clone(), stop.clone(), co.clone(), self.clone());
    let mut reader = conn.stream;
    let spawned = std::thread::Builder::new().name("runner-watch".into()).spawn(move || {
      run_watch(&mut reader, &*s, &c, &p, &k);
      k.store(true, Ordering::SeqCst);
      lock(&me.0.watchers).remove(&id);
    });
    if spawned.is_err() {
      self.unwatch(id);
      return Err("could not start watcher".to_owned());
    }

    let me = self.clone();
    let lister = std::thread::Builder::new().name("runner-watch-list".into()).spawn(move || {
      let mut last_list = Instant::now();
      loop {
        std::thread::sleep(WATCH_FLUSH);
        if stop.load(Ordering::SeqCst) || !me.enabled() {
          break;
        }
        for ev in co.drain() {
          if !sink(ev) {
            me.unwatch(id);
            return;
          }
        }
        if last_list.elapsed() >= LIST_THROTTLE && pending.swap(false, Ordering::SeqCst) {
          last_list = Instant::now();
          if let Ok(sessions) = me.sessions() {
            if !sink(WatchEvent::Sessions { sessions }) {
              me.unwatch(id);
              return;
            }
          }
        }
      }
    });
    if lister.is_err() {
      self.unwatch(id);
      return Err("could not start watcher".to_owned());
    }
    Ok(id)
  }

  pub fn unwatch(&self, id: u64) {
    if let Some(w) = lock(&self.0.watchers).remove(&id) {
      w.stop.store(true, Ordering::SeqCst);
      let _ = w.sock.shutdown(std::net::Shutdown::Both);
    }
  }

  pub fn term_attach(
    &self,
    sid: &str,
    cols: u32,
    rows: u32,
    sink: impl Fn(TermFrame) -> bool + Send + Sync + 'static,
  ) -> Result<TermInfo, String> {
    self.gate()?;
    api::check_session_id(sid)?;
    let generation = self.generation(Some(sid));
    let found = find_session(&mut self.connect()?.0, sid).map_err(err)?.ok_or_else(|| "session not found".to_owned())?;
    let session = session_from_value(&found).ok_or_else(|| "session not found".to_owned())?;
    let state = state_from_value(&found["state"], Detail::Text).unwrap_or(session.state.clone());

    let (handle, mut reader) = self.open_attach(sid, cols, rows, sink)?;
    let old = {
      let mut terms = lock(&self.0.terms);
      if let Err(e) = self.still_current(Some(sid), generation) {
        drop(terms);
        Self::close_term(&handle);
        return Err(e);
      }
      terms.insert(sid.to_owned(), handle.clone())
    };
    if let Some(old) = old {
      Self::close_term(&old);
    }

    let (me, h, sid_owned) = (self.clone(), handle.clone(), sid.to_owned());
    let spawned = std::thread::Builder::new().name("runner-term".into()).spawn(move || {
      run_attach(&mut reader, &sid_owned, &h.shared);
      let mut terms = lock(&me.0.terms);
      if terms.get(&sid_owned).is_some_and(|cur| Arc::ptr_eq(cur, &h)) {
        terms.remove(&sid_owned);
      }
    });
    if spawned.is_err() {
      self.term_detach(sid);
      return Err("could not start terminal".to_owned());
    }
    Ok(TermInfo { session: session.id, name: session.name, task: session.task, state })
  }

  fn open_attach(
    &self,
    sid: &str,
    cols: u32,
    rows: u32,
    sink: impl Fn(TermFrame) -> bool + Send + Sync + 'static,
  ) -> Result<(Arc<TermHandle>, Sock), String> {
    let (mut conn, _) = self.connect()?;
    conn.call(method::ATTACH_OPEN, json!({"sessions": [sid]})).map_err(err)?;
    let _ = conn.stream.set_read_timeout(None);
    conn.stream.set_write_timeout(Some(TERM_WRITE_TIMEOUT)).map_err(|e| e.to_string())?;
    let (cols, rows) = clamp_size(cols, rows);
    write_json(&mut conn.stream, &ClientMsg::Resize(Resize { session: sid.to_owned(), cols, rows })).map_err(|e| e.to_string())?;
    let handle = Arc::new(TermHandle {
      shared: Arc::new(Shared::new_with_viewport(sink, cols, rows)),
      writer: Mutex::new(conn.stream.try_clone().map_err(|e| e.to_string())?),
      sock: conn.stream.try_clone().map_err(|e| e.to_string())?,
    });
    Ok((handle, conn.stream))
  }

  fn close_term(t: &TermHandle) {
    t.shared.stopped.store(true, Ordering::SeqCst);
    if let Ok(mut w) = t.writer.try_lock() {
      let _ = write_json(&mut *w, &ClientMsg::Detach);
    }
    let _ = t.sock.shutdown(std::net::Shutdown::Both);
  }

  fn term(&self, sid: &str) -> Result<Arc<TermHandle>, String> {
    self.gate()?;
    lock(&self.0.terms).get(sid).cloned().ok_or_else(|| "not attached".to_owned())
  }

  pub fn term_ack(&self, sid: &str, seq: u64) -> Result<(), String> {
    self.term(sid)?.shared.ack(seq);
    Ok(())
  }

  #[cfg(test)]
  pub fn term_input(&self, sid: &str, data: &str) -> Result<(), String> {
    self.term_input_as(sid, data, false)
  }

  pub fn term_input_as(&self, sid: &str, data: &str, binary: bool) -> Result<(), String> {
    if data.len() > MAX_INPUT {
      return Err("input too large".to_owned());
    }
    let t = self.term(sid)?;
    Self::write_input(&t, sid, &input_bytes(data, binary)?)
  }

  fn write_input(t: &TermHandle, sid: &str, data: &[u8]) -> Result<(), String> {
    let mut w = lock(&t.writer);
    write_frame(&mut *w, &input_frame(sid, data)).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())
  }

  pub fn session_send_at_prompt(&self, sid: &str, text: &str) -> Result<(), String> {
    self.gate()?;
    api::check_session_id(sid)?;
    if text.len() > MAX_INPUT {
      return Err("input too large".to_owned());
    }
    self
      .connect()?
      .0
      .call(method::SESSIONS_SEND, json!({"id": sid, "text": text, "at_prompt": true}))
      .map(drop)
      .map_err(err)
  }

  pub fn term_resize(&self, sid: &str, cols: u32, rows: u32) -> Result<(), String> {
    let t = self.term(sid)?;
    let (cols, rows) = clamp_size(cols, rows);
    t.shared.set_viewport(cols, rows);
    Self::send(&t, &ClientMsg::Resize(Resize { session: sid.to_owned(), cols, rows }))
  }

  fn send(t: &TermHandle, msg: &ClientMsg) -> Result<(), String> {
    let mut w = lock(&t.writer);
    write_json(&mut *w, msg).map_err(|e| e.to_string())
  }

  pub fn term_scroll(&self, sid: &str, offset: u32) -> Result<(), String> {
    let t = self.term(sid)?;
    Self::send(&t, &ClientMsg::Scroll(Scroll { session: sid.to_owned(), offset }))
  }

  pub fn term_detach(&self, sid: &str) {
    *lock(&self.0.closes).entry(sid.to_owned()).or_insert(0) += 1;
    if let Some(t) = lock(&self.0.terms).remove(sid) {
      Self::close_term(&t);
    }
  }

  fn close_manager_term(t: &ManagerTerm) {
    match t {
      ManagerTerm::Local { handle, .. } => Self::close_term(handle),
      ManagerTerm::Remote(r) => {
        r.shared.stopped.store(true, Ordering::SeqCst);
        r.relay.pty_close(&r.stream_id);
      }
    }
  }

  fn runner_state_from_str(s: &str) -> RunnerState {
    let kind = match s {
      "starting" => tmgr_ipc::api::StateKind::Starting,
      "working" => tmgr_ipc::api::StateKind::Working,
      "waiting" => tmgr_ipc::api::StateKind::Waiting,
      "blocked" => tmgr_ipc::api::StateKind::Blocked,
      "exited" => tmgr_ipc::api::StateKind::Exited,
      _ => tmgr_ipc::api::StateKind::Waiting,
    };
    RunnerState { kind, since_ms: 0, detail: None, exit_code: None }
  }

  fn manager_term(&self, attach_id: u64) -> Result<ManagerTerm, String> {
    let entry = lock(&self.0.manager_terms).handles.get(&attach_id).cloned().ok_or_else(|| "not attached".to_owned())?;
    if matches!(entry, ManagerTerm::Local { .. }) {
      self.gate()?;
    }
    Ok(entry)
  }

  pub fn begin_manager_attach(&self) -> ManagerAttachTicket {
    let mut m = lock(&self.0.manager_terms);
    m.next_attach_id += 1;
    ManagerAttachTicket { attach_id: m.next_attach_id, manager_gen: m.gen }
  }

  fn check_manager_ticket_locked(m: &ManagerTerms, ticket: ManagerAttachTicket) -> Result<(), String> {
    if m.gen != ticket.manager_gen {
      return Err("closed".to_owned());
    }
    if m.next_attach_id != ticket.attach_id {
      return Err("superseded".to_owned());
    }
    Ok(())
  }

  #[cfg(test)]
  pub fn manager_term_attach(
    &self,
    sid: &str,
    cols: u32,
    rows: u32,
    sink: impl Fn(TermFrame) -> bool + Send + Sync + 'static,
  ) -> Result<ManagerTermInfo, String> {
    let ticket = self.begin_manager_attach();
    self.manager_term_attach_with_ticket(ticket, sid, cols, rows, sink)
  }

  pub fn manager_term_attach_with_ticket(
    &self,
    ticket: ManagerAttachTicket,
    sid: &str,
    cols: u32,
    rows: u32,
    sink: impl Fn(TermFrame) -> bool + Send + Sync + 'static,
  ) -> Result<ManagerTermInfo, String> {
    self.gate()?;
    api::check_session_id(sid)?;
    let disable_gen = self.0.disable_gen.load(Ordering::SeqCst);
    Self::check_manager_ticket_locked(&lock(&self.0.manager_terms), ticket)?;
    let found = find_session(&mut self.connect()?.0, sid).map_err(err)?.ok_or_else(|| "session not found".to_owned())?;
    let session = session_from_value(&found).ok_or_else(|| "session not found".to_owned())?;
    let state = state_from_value(&found["state"], Detail::Text).unwrap_or(session.state.clone());

    let (handle, mut reader) = self.open_attach(sid, cols, rows, sink)?;
    let old_handles: Vec<ManagerTerm> = {
      let mut m = lock(&self.0.manager_terms);
      if !self.enabled() || self.0.disable_gen.load(Ordering::SeqCst) != disable_gen {
        drop(m);
        Self::close_term(&handle);
        return Err("disabled".to_owned());
      }
      if let Err(e) = Self::check_manager_ticket_locked(&m, ticket) {
        drop(m);
        Self::close_term(&handle);
        return Err(e);
      }
      let prev: Vec<ManagerTerm> = m.handles.drain().map(|(_, t)| t).collect();
      m.handles.insert(ticket.attach_id, ManagerTerm::Local { sid: sid.to_owned(), handle: handle.clone() });
      prev
    };
    for old in old_handles {
      Self::close_manager_term(&old);
    }

    let (me, h, sid_owned, aid) = (self.clone(), handle.clone(), sid.to_owned(), ticket.attach_id);
    let spawned = std::thread::Builder::new().name("manager-pty".into()).spawn(move || {
      run_attach(&mut reader, &sid_owned, &h.shared);
      let mut m = lock(&me.0.manager_terms);
      if matches!(m.handles.get(&aid), Some(ManagerTerm::Local { handle: cur, .. }) if Arc::ptr_eq(cur, &h)) {
        m.handles.remove(&aid);
      }
    });
    if spawned.is_err() {
      self.manager_term_detach(ticket.attach_id);
      return Err("could not start terminal".to_owned());
    }
    Ok(ManagerTermInfo { attach_id: ticket.attach_id, session: session.id, name: session.name, task: session.task, state })
  }

  pub fn manager_term_attach_manager_with_ticket(
    &self,
    ticket: ManagerAttachTicket,
    cols: u32,
    rows: u32,
    sink: impl Fn(TermFrame) -> bool + Send + Sync + 'static,
  ) -> Result<ManagerTermInfo, String> {
    self.gate()?;
    Self::check_manager_ticket_locked(&lock(&self.0.manager_terms), ticket)?;
    let infos = api::list_infos(&mut self.connect()?.0).map_err(err)?;
    let mgr = infos
      .into_iter()
      .find(|s| s.manager && s.state.kind != api::StateKind::Exited)
      .ok_or_else(|| "No running manager session on this machine.".to_owned())?;
    self.manager_term_attach_with_ticket(ticket, &mgr.id, cols, rows, sink)
  }

  pub fn manager_term_attach_remote_with_ticket(
    &self,
    ticket: ManagerAttachTicket,
    relay: Arc<dyn crate::manager::relay::port::RelayPort>,
    room: crate::manager::backend::RoomRef,
    cols: u32,
    rows: u32,
    sink: impl Fn(TermFrame) -> bool + Send + Sync + 'static,
  ) -> Result<ManagerTermInfo, String> {
    Self::check_manager_ticket_locked(&lock(&self.0.manager_terms), ticket)?;
    let (cols, rows) = clamp_size(cols, rows);
    let stream = relay.pty_open(&room, cols, rows)?;
    let shared = Arc::new(Shared::new_with_viewport(sink, cols, rows));
    let handle = Arc::new(RemotePtyHandle {
      shared,
      stream_id: stream.stream_id.clone(),
      relay: relay.clone(),
      last_remote_seq: AtomicU64::new(0),
    });

    let old_handles: Vec<ManagerTerm> = {
      let mut m = lock(&self.0.manager_terms);
      if let Err(e) = Self::check_manager_ticket_locked(&m, ticket) {
        drop(m);
        relay.pty_close(&handle.stream_id);
        return Err(e);
      }
      let prev: Vec<ManagerTerm> = m.handles.drain().map(|(_, t)| t).collect();
      m.handles.insert(ticket.attach_id, ManagerTerm::Remote(handle.clone()));
      prev
    };
    for old in old_handles {
      Self::close_manager_term(&old);
    }

    let info = ManagerTermInfo {
      attach_id: ticket.attach_id,
      session: stream.session,
      name: stream.name,
      task: stream.task.map(TaskRef::from),
      state: Self::runner_state_from_str(&stream.state),
    };
    let rx = stream.rx;
    let direct_active = stream.direct_active;
    let (me, h, aid) = (self.clone(), handle.clone(), ticket.attach_id);
    let spawned = std::thread::Builder::new().name("manager-remote-pty".into()).spawn(move || {
      let mut expected_seq: u64 = 1;
      let mut missed_keepalives: u32 = 0;
      let mut utf8_tail: Vec<u8> = Vec::new();
      let mut last_direct: Option<bool> = None;
      let maybe_emit_transport = |last: &mut Option<bool>| {
        if let Some(ref flag) = direct_active {
          let cur = flag.load(Ordering::Acquire);
          if *last != Some(cur) {
            *last = Some(cur);
            h.shared.emit(TermFrame::Transport { mode: if cur { "direct".to_owned() } else { "ws".to_owned() } });
          }
        }
      };
      maybe_emit_transport(&mut last_direct);
      loop {
        if h.shared.stopped.load(Ordering::SeqCst) {
          break;
        }
        maybe_emit_transport(&mut last_direct);
        match rx.recv_timeout(Duration::from_secs(30)) {
          Ok(tmgr_ipc::pty_relay::PtyRelayRes::Screen { seq, push, .. }) => {
            missed_keepalives = 0;
            maybe_emit_transport(&mut last_direct);
            if seq < expected_seq {
              continue;
            }
            let Ok(screen_push) = serde_json::from_value::<render::ScreenPush>(push) else {
              h.shared.finish("malformed terminal frame".to_owned());
              break;
            };
            if seq > expected_seq && !screen_push.full {
              h.shared.finish("stream out of sync".to_owned());
              break;
            }
            expected_seq = seq + 1;
            h.last_remote_seq.store(seq, Ordering::Relaxed);
            h.shared.push(&screen_push);
          }
          Ok(tmgr_ipc::pty_relay::PtyRelayRes::Raw { seq, codec, data_b64, .. }) => {
            missed_keepalives = 0;
            maybe_emit_transport(&mut last_direct);
            if seq < expected_seq {
              continue;
            }
            if seq > expected_seq {
              h.shared.finish("connection lost: sequence gap".to_owned());
              break;
            }
            let Ok(raw_bytes) = tmgr_ipc::pty_relay::decode_raw_chunk(&codec, &data_b64) else {
              h.shared.finish("malformed terminal frame".to_owned());
              break;
            };
            expected_seq = seq + 1;
            h.last_remote_seq.store(seq, Ordering::Relaxed);
            let data = decode_utf8_streaming(&mut utf8_tail, &raw_bytes);
            if !data.is_empty() {
              h.shared.emit(TermFrame::Data { seq, data });
            }
          }
          Ok(tmgr_ipc::pty_relay::PtyRelayRes::State { state, .. }) => {
            missed_keepalives = 0;
            h.shared.state(Self::runner_state_from_str(&state));
          }
          Ok(tmgr_ipc::pty_relay::PtyRelayRes::Closed { reason, .. }) => {
            let clean = sanitize::text(&reason, 200);
            h.shared.finish(if clean.is_empty() { "closed".to_owned() } else { clean });
            break;
          }
          Ok(tmgr_ipc::pty_relay::PtyRelayRes::Error { error, .. }) => {
            let clean = sanitize::text(&error.message, 200);
            h.shared.finish(if clean.is_empty() { "closed".to_owned() } else { clean });
            break;
          }
          Ok(tmgr_ipc::pty_relay::PtyRelayRes::Attached { .. }) => {}
          Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            if !h.shared.stopped.load(Ordering::SeqCst) {
              missed_keepalives += 1;
              if missed_keepalives > 3 {
                h.shared.finish("remote runner timed out".to_owned());
                break;
              }
              let ack = tmgr_ipc::pty_relay::PtyRelayReq::ack(&h.stream_id, h.last_remote_seq.load(Ordering::Relaxed));
              if h.relay.pty_send(&h.stream_id, &ack).is_err() {
                h.shared.finish("disconnected".to_owned());
                break;
              }
            }
          }
          Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            if !h.shared.stopped.load(Ordering::SeqCst) {
              h.shared.finish("disconnected".to_owned());
            }
            break;
          }
        }
      }
      {
        let mut m = lock(&me.0.manager_terms);
        if matches!(m.handles.get(&aid), Some(ManagerTerm::Remote(cur)) if Arc::ptr_eq(cur, &h)) {
          m.handles.remove(&aid);
        }
      }
      h.relay.pty_close(&h.stream_id);
    });
    if spawned.is_err() {
      self.manager_term_detach(ticket.attach_id);
      return Err("could not start terminal".to_owned());
    }
    Ok(info)
  }

  pub fn manager_term_ack(&self, attach_id: u64, seq: u64) -> Result<(), String> {
    match self.manager_term(attach_id)? {
      ManagerTerm::Local { handle, .. } => {
        handle.shared.ack(seq);
        Ok(())
      }
      ManagerTerm::Remote(r) => {
        r.shared.ack(seq);
        let remote_seq = r.last_remote_seq.load(Ordering::Relaxed);
        let req = tmgr_ipc::pty_relay::PtyRelayReq::ack(&r.stream_id, remote_seq);
        r.relay.pty_send(&r.stream_id, &req)
      }
    }
  }

  pub fn manager_term_input(&self, attach_id: u64, data: &str, binary: bool) -> Result<(), String> {
    if data.len() > MAX_INPUT {
      return Err("input too large".to_owned());
    }
    match self.manager_term(attach_id)? {
      ManagerTerm::Local { sid, handle } => Self::write_input(&handle, &sid, &input_bytes(data, binary)?),
      ManagerTerm::Remote(r) => {
        let bytes = input_bytes(data, binary)?;
        let encoded = tmgr_ipc::pty_relay::encode_input(&bytes)?;
        let req = tmgr_ipc::pty_relay::PtyRelayReq::input(&r.stream_id, encoded);
        r.relay.pty_send(&r.stream_id, &req)
      }
    }
  }

  pub fn manager_term_resize(&self, attach_id: u64, cols: u32, rows: u32) -> Result<(), String> {
    let (cols, rows) = clamp_size(cols, rows);
    match self.manager_term(attach_id)? {
      ManagerTerm::Local { sid, handle } => {
        handle.shared.set_viewport(cols, rows);
        Self::send(&handle, &ClientMsg::Resize(Resize { session: sid, cols, rows }))
      }
      ManagerTerm::Remote(r) => {
        r.shared.set_viewport(cols, rows);
        let req = tmgr_ipc::pty_relay::PtyRelayReq::resize(&r.stream_id, cols, rows);
        r.relay.pty_send(&r.stream_id, &req)
      }
    }
  }

  pub fn manager_term_scroll(&self, attach_id: u64, offset: u32) -> Result<(), String> {
    match self.manager_term(attach_id)? {
      ManagerTerm::Local { sid, handle } => Self::send(&handle, &ClientMsg::Scroll(Scroll { session: sid, offset })),
      ManagerTerm::Remote(r) => {
        let req = tmgr_ipc::pty_relay::PtyRelayReq::scroll(&r.stream_id, offset);
        r.relay.pty_send(&r.stream_id, &req)
      }
    }
  }

  pub fn manager_term_detach(&self, attach_id: u64) {
    let removed = lock(&self.0.manager_terms).handles.remove(&attach_id);
    if let Some(handle) = removed {
      Self::close_manager_term(&handle);
    }
  }

  pub fn manager_window_destroyed(&self) {
    let entries: Vec<ManagerTerm> = {
      let mut m = lock(&self.0.manager_terms);
      m.gen += 1;
      m.handles.drain().map(|(_, h)| h).collect()
    };
    for handle in entries {
      Self::close_manager_term(&handle);
    }
  }

  pub fn window_destroyed(&self, label: &str) {
    if let Ok(sid) = api::session_from_label(label) {
      self.term_detach(&sid);
    }
  }

  fn stop_all(&self) {
    let watchers: Vec<_> = lock(&self.0.watchers).drain().collect();
    for (_, w) in watchers {
      w.stop.store(true, Ordering::SeqCst);
      let _ = w.sock.shutdown(std::net::Shutdown::Both);
    }
    let local_mterms: Vec<Arc<TermHandle>> = {
      let mut m = lock(&self.0.manager_terms);
      let mut local = Vec::new();
      m.handles.retain(|_, term| match term {
        ManagerTerm::Local { handle, .. } => {
          local.push(handle.clone());
          false
        }
        ManagerTerm::Remote(_) => true,
      });
      local
    };
    for t in local_mterms {
      t.shared.emit(TermFrame::Closed { reason: "disabled".to_owned() });
      Self::close_term(&t);
    }
    let terms: Vec<_> = lock(&self.0.terms).drain().collect();
    for (_, t) in terms {
      t.shared.emit(TermFrame::Closed { reason: "disabled".to_owned() });
      Self::close_term(&t);
    }
    for e in self.drain_shells() {
      e.term.shared.emit(TermFrame::Closed { reason: "disabled".to_owned() });
      Self::close_term(&e.term);
    }
  }
}

fn confirmed_switch_model(argv: &[String], model: &str) -> bool {
  let mut found = 0usize;
  let mut matched = false;
  let mut iter = argv.iter().skip(1);
  while let Some(arg) = iter.next() {
    if arg == "--" {
      break;
    }
    if arg == "-m" || arg.starts_with("-m=") || arg.starts_with("--model=") {
      return false;
    }
    if arg == "--model" {
      found += 1;
      if iter.next().map(String::as_str) == Some(model) {
        matched = true;
      }
    }
  }
  if model == "default" {
    found == 0
  } else {
    found == 1 && matched
  }
}

#[cfg(all(test, unix))]
mod tests {
  use super::*;
  use crate::runner::conn::Frame;
  use crate::runner::mock::{self, session, Mock};
  use std::os::unix::net::UnixStream;
  use std::sync::atomic::AtomicUsize;

  const SID: &str = "s_abcdefghij";

  type Servers = Arc<Mutex<Vec<std::thread::JoinHandle<mock::Log>>>>;

  fn mock_runner(on: bool) -> (Runner, Arc<AtomicUsize>, Servers, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let servers: Servers = Arc::default();
    let (c, s) = (calls.clone(), servers.clone());
    let connector: Connector = Arc::new(move || {
      c.fetch_add(1, Ordering::SeqCst);
      let (a, b) = UnixStream::pair().unwrap();
      a.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
      let mut m = Mock::new("secret");
      m.sessions = vec![session(SID, json!({"kind": "working", "since_ms": 1, "detail": null}))];
      s.lock().unwrap().push(mock::spawn(b, m));
      Conn::handshake(a, "secret", "desktop")
    });
    let runner = Runner::new(dir.path().join("runner.json"), connector);
    if on {
      runner.set_enabled(true).unwrap();
    }
    (runner, calls, servers, dir)
  }

  fn subscribe_params(tune: impl Fn(&mut Mock) + Send + Sync + 'static) -> (usize, Vec<Value>) {
    let dir = tempfile::tempdir().unwrap();
    let servers: Servers = Arc::default();
    let s = servers.clone();
    let connector: Connector = Arc::new(move || {
      let (a, b) = UnixStream::pair().unwrap();
      a.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
      let mut m = Mock::new("secret");
      tune(&mut m);
      s.lock().unwrap().push(mock::spawn(b, m));
      Conn::handshake(a, "secret", "desktop")
    });
    let runner = Runner::new(dir.path().join("runner.json"), connector);
    runner.set_enabled(true).unwrap();
    drop(runner.chat_subscribe().unwrap());
    let handles: Vec<_> = servers.lock().unwrap().drain(..).collect();
    let logs: Vec<mock::Log> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    let params = logs.iter().flat_map(|l| l.requests.iter()).filter(|r| r["method"] == "chat.subscribe").map(|r| r["params"].clone()).collect();
    (logs.len(), params)
  }

  fn without_activity(m: &mut Mock) {
    m.caps = Some(caps::ALL.iter().filter(|c| **c != caps::CHAT_ACTIVITY_V1).map(|c| c.to_string()).collect());
  }

  #[test]
  fn switch_plain_sends_the_selected_model_to_the_runner() {
    let (runner, _, servers, _dir) = mock_runner(true);
    let out = runner.switch_plain(SID, "codex", "gpt-6.2-astra", false).unwrap();
    assert_eq!(out.new_session.handoff_from.as_deref(), Some(SID));
    let out_default = runner.switch_plain(SID, "opencode", "default", false).unwrap();
    assert_eq!(out_default.new_session.profile.as_deref(), Some("opencode"));
    let logs: Vec<_> = servers.lock().unwrap().drain(..).map(|h| h.join().unwrap()).collect();
    let call = logs.iter().flat_map(|l| &l.requests).find(|r| r["method"] == method::SESSIONS_SWITCH).unwrap();
    assert_eq!(call["params"], json!({"session": SID, "to": "codex", "model": "gpt-6.2-astra"}));
  }

  #[test]
  fn switch_plain_refuses_an_old_runner_before_sending_any_request() {
    for missing in [caps::SWITCH_V1, caps::SWITCH_MODEL_V1] {
      let dir = tempfile::tempdir().unwrap();
      let server = Arc::new(Mutex::new(None));
      let slot = server.clone();
      let connector: Connector = Arc::new(move || {
        let (a, b) = UnixStream::pair().unwrap();
        let mut mock = Mock::new("secret");
        mock.caps = Some(caps::ALL.iter().filter(|c| **c != missing).map(|c| c.to_string()).collect());
        *slot.lock().unwrap() = Some(mock::spawn(b, mock));
        Conn::handshake(a, "secret", "desktop")
      });
      let runner = Runner::new(dir.path().join("runner.json"), connector);
      runner.set_enabled(true).unwrap();
      let e = runner.switch_plain(SID, "codex", "gpt-6.2-astra", false).unwrap_err();
      assert!(e.contains("Update the tmgr runner"), "{missing}: {e}");
      let log = server.lock().unwrap().take().unwrap().join().unwrap();
      assert!(log.requests.is_empty(), "{missing}");
    }
  }

  #[test]
  fn switch_plain_rejects_unconfirmed_profile_id_or_ambiguous_model_argv() {
    let cases = [
      ("invalid id", "invalid", "codex", json!(["codex", "--model", "gpt-6.2-astra"]), "gpt-6.2-astra"),
      ("whitespace id", "   ", "codex", json!(["codex", "--model", "gpt-6.2-astra"]), "gpt-6.2-astra"),
      ("same id", SID, "codex", json!(["codex", "--model", "gpt-6.2-astra"]), "gpt-6.2-astra"),
      ("wrong profile", "s_newsessio2", "claude-code", json!(["claude", "--model", "gpt-6.2-astra"]), "gpt-6.2-astra"),
      ("overridden model", "s_newsessio2", "codex", json!(["codex", "--model", "gpt-6.2-astra", "--model", "other"]), "gpt-6.2-astra"),
      ("equals model", "s_newsessio2", "codex", json!(["codex", "--model=other", "--model", "gpt-6.2-astra"]), "gpt-6.2-astra"),
      ("short -m override", "s_newsessio2", "codex", json!(["codex", "--model", "gpt-6.2-astra", "-m", "other"]), "gpt-6.2-astra"),
      ("short -m on default", "s_newsessio2", "codex", json!(["codex", "-m", "other"]), "default"),
      ("after double dash", "s_newsessio2", "codex", json!(["codex", "--", "--model", "gpt-6.2-astra"]), "gpt-6.2-astra"),
      ("default with flag", "s_newsessio2", "codex", json!(["codex", "--model", "gpt-6.2-astra"]), "default"),
      ("default with equals", "s_newsessio2", "codex", json!(["codex", "--model=gpt-6.2-astra"]), "default"),
    ];
    for (label, new_id, profile, argv, model) in cases {
      let dir = tempfile::tempdir().unwrap();
      let server = Arc::new(Mutex::new(None));
      let slot = server.clone();
      let mut new_session = mock::session(new_id, json!({"kind": "starting", "since_ms": 2}));
      new_session["profile"] = json!(profile);
      new_session["handoff_from"] = json!(SID);
      new_session["argv"] = argv;
      let reply = json!({"new_session": new_session, "packet_id": "h_test", "warnings": []});
      let connector: Connector = Arc::new(move || {
        let (a, b) = UnixStream::pair().unwrap();
        let mut mock = Mock::new("secret");
        mock.switch_reply = Some(reply.clone());
        *slot.lock().unwrap() = Some(mock::spawn(b, mock));
        Conn::handshake(a, "secret", "desktop")
      });
      let runner = Runner::new(dir.path().join("runner.json"), connector);
      runner.set_enabled(true).unwrap();
      let e = runner.switch_plain(SID, "codex", model, false).unwrap_err();
      assert!(e.contains("did not confirm"), "{label}: {e}");
      let _ = server.lock().unwrap().take().unwrap().join().unwrap();
    }
  }

  #[test]
  fn subscribe_opts_in_to_activity_when_the_runner_has_the_capability() {
    let (_, params) = subscribe_params(|_| {});
    assert_eq!(params, [json!({"activity": true})]);
  }

  #[test]
  fn subscribe_sends_no_activity_param_to_a_runner_without_the_capability() {
    let (_, params) = subscribe_params(without_activity);
    assert_eq!(params, [Value::Null]);
  }

  #[test]
  fn subscribe_retries_plain_on_a_fresh_connection_when_the_opt_in_is_refused() {
    let (connections, params) = subscribe_params(|m| m.reject_activity = true);
    assert_eq!(connections, 2);
    assert_eq!(params, [json!({"activity": true}), Value::Null]);
  }

  #[test]
  fn next_push_surfaces_activity_and_chat_and_skips_malformed_activity() {
    let (a, b) = UnixStream::pair().unwrap();
    a.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let room = json!({"kind": "session", "machine": "mac", "session": SID});
    let server = {
      let room = room.clone();
      mock::spawn_scripted(b, "secret", move |s| {
        let _ = write_json(s, &json!({"type": "chat_activity", "v": 1, "room": room, "state": "bogus"}));
        let _ = write_json(s, &json!({"type": "chat_activity", "v": 1, "room": room, "state": "working", "current": "Read: x.ts", "used": ["Read: x.ts"]}));
        let _ = write_json(s, &json!({"type": "chat", "message": {"id": "m_1"}}));
        let _ = read_frame(s);
      })
    };
    let (conn, _) = Conn::handshake(a, "secret", "desktop").unwrap();
    let mut feed = ChatFeed { stream: conn.stream };
    match feed.next_push().unwrap() {
      Some(Push::Activity(act)) => {
        assert_eq!(act.current.as_deref(), Some("Read: x.ts"));
        assert_eq!(act.used, ["Read: x.ts"]);
      }
      _ => panic!("expected activity"),
    }
    assert!(matches!(feed.next_push().unwrap(), Some(Push::Chat(v)) if v["message"]["id"] == "m_1"));
    drop(feed);
    server.join().unwrap();
  }

  #[test]
  fn disabled_flag_refuses_everything_without_touching_the_socket() {
    let (r, calls, _s, _d) = mock_runner(false);
    assert!(!r.enabled());
    assert_eq!(r.status().state, "disabled");
    assert_eq!(r.profiles().unwrap_err(), "disabled");
    assert_eq!(r.sessions().unwrap_err(), "disabled");
    let run = api::test_start(-1, 1, "codex");
    assert_eq!(r.start_run(&run).unwrap_err(), "disabled");
    assert_eq!(r.kill(SID).unwrap_err(), "disabled");
    assert_eq!(r.session_exists(SID).unwrap_err(), "disabled");
    assert_eq!(r.watch(|_| true).unwrap_err(), "disabled");
    assert_eq!(r.term_attach(SID, 80, 24, |_| true).unwrap_err(), "disabled");
    assert_eq!(r.term_input(SID, "x").unwrap_err(), "disabled");
    assert_eq!(r.term_ack(SID, 1).unwrap_err(), "disabled");
    assert_eq!(r.chat_call("chat.rooms", Value::Null).unwrap_err(), "disabled");
    assert_eq!(r.chat_subscribe().err().unwrap(), "disabled");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
  }

  #[test]
  fn enabled_runner_reports_ready_lists_and_kills() {
    let (r, calls, servers, _d) = mock_runner(true);
    let st = r.status();
    assert_eq!((st.state, st.version.as_deref()), ("ready", Some("0.1.0")));
    assert!(st.caps.iter().any(|c| c == "runs.create.v1"));
    assert_eq!(r.profiles().unwrap().len(), 6);
    assert_eq!(r.sessions().unwrap()[0].id, SID);
    r.kill(SID).unwrap();
    assert_eq!(r.kill("../x").unwrap_err(), "invalid session");
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    let mut logs = Vec::new();
    for h in servers.lock().unwrap().drain(..) {
      logs.push(h.join().unwrap());
    }
    assert!(logs.iter().any(|l| l.requests.iter().any(|q| q["method"] == "sessions.kill")));
  }

  #[test]
  fn a_second_switch_of_the_same_session_is_refused_until_the_first_ends() {
    let (r, _c, _s, _d) = mock_runner(true);
    let first = r.begin_switch(SID).unwrap();
    assert_eq!(r.begin_switch(SID).err().as_deref(), Some("This session is already being switched"));
    assert!(r.begin_switch("other").is_ok());
    drop(first);
    assert!(r.begin_switch(SID).is_ok());
  }

  #[test]
  fn stopping_an_exited_session_for_a_switch_sends_no_kill() {
    let dir = tempfile::tempdir().unwrap();
    let servers: Arc<Mutex<Vec<std::thread::JoinHandle<mock::Log>>>> = Arc::new(Mutex::new(Vec::new()));
    let s = servers.clone();
    let connector: Connector = Arc::new(move || {
      let (a, b) = UnixStream::pair().unwrap();
      let mut m = Mock::new("secret");
      m.sessions = vec![session(SID, json!({"kind": "exited", "since_ms": 1, "detail": null, "exit_code": 0}))];
      s.lock().unwrap().push(mock::spawn(b, m));
      Conn::handshake(a, "secret", "desktop")
    });
    let r = Runner::new(dir.path().join("runner.json"), connector);
    r.set_enabled(true).unwrap();
    r.stop_for_switch(SID, "handed to codex").unwrap();
    for h in servers.lock().unwrap().drain(..) {
      assert!(!h.join().unwrap().requests.iter().any(|q| q["method"] == "sessions.kill"));
    }
  }

  fn runner_with_caps(caps: &[&str]) -> (Runner, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let caps: Vec<String> = caps.iter().map(|c| c.to_string()).collect();
    let connector: Connector = Arc::new(move || {
      let (a, b) = UnixStream::pair().unwrap();
      let mut m = Mock::new("secret");
      m.caps = Some(caps.clone());
      mock::spawn(b, m);
      Conn::handshake(a, "secret", "desktop")
    });
    let r = Runner::new(dir.path().join("runner.json"), connector);
    r.set_enabled(true).unwrap();
    (r, dir)
  }

  #[test]
  fn a_runner_without_runs_create_is_incompatible_and_refuses_runs() {
    let (r, _d) = runner_with_caps(&["sessions.v1", "attach.v1"]);
    let st = r.status();
    assert_eq!((st.state, st.message.as_deref()), ("incompatible", Some("Update the TMGR runner")));
    let run = api::test_start(-1, 1, "codex");
    assert_eq!(r.start_run(&run).unwrap_err(), "Update the TMGR runner");
    assert!(r.sessions().unwrap().is_empty());
    let (old, _d2) = runner_with_caps(&["runs.create.v1"]);
    assert_eq!(old.status().state, "ready");
    assert_eq!(old.start_run(&run).unwrap_err(), "Update the TMGR runner");
    let (ok, _d3) = runner_with_caps(&["runs.create.v1", "cwd_pin.v1", "run_bundle.v1"]);
    assert_eq!(ok.start_run(&run).unwrap().task, Some(TaskRef { workspace_id: -1, task_id: 1 }));
  }

  fn counting_runner(first: Vec<String>, later: Vec<String>) -> (Runner, Arc<Mutex<Vec<std::thread::JoinHandle<mock::Log>>>>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let servers = Arc::new(Mutex::new(Vec::new()));
    let (s, calls) = (servers.clone(), Arc::new(AtomicUsize::new(0)));
    let connector: Connector = Arc::new(move || {
      let (a, b) = UnixStream::pair().unwrap();
      let mut m = Mock::new("secret");
      m.caps = Some(if calls.fetch_add(1, Ordering::SeqCst) == 0 { first.clone() } else { later.clone() });
      m.folder_id = Some((16, 99));
      s.lock().unwrap().push(mock::spawn(b, m));
      Conn::handshake(a, "secret", "desktop")
    });
    let r = Runner::new(dir.path().join("runner.json"), connector);
    r.set_enabled(true).unwrap();
    (r, servers, dir)
  }

  fn created(servers: &Arc<Mutex<Vec<std::thread::JoinHandle<mock::Log>>>>) -> usize {
    let handles: Vec<_> = servers.lock().unwrap().drain(..).collect();
    handles.into_iter().map(|h| h.join().unwrap()).flat_map(|l| l.requests).filter(|q| q["method"] == "runs.create").count()
  }

  fn caps_vec(c: &[&str]) -> Vec<String> {
    c.iter().map(|c| c.to_string()).collect()
  }

  #[test]
  fn caps_present_at_status_but_missing_on_the_create_connection_refuse_the_run() {
    let (r, servers, _d) = counting_runner(caps_vec(&["runs.create.v1", "cwd_pin.v1", "run_bundle.v1"]), caps_vec(&["runs.create.v1", "cwd_pin.v1"]));
    let caps = r.caps().unwrap();
    api::require_caps(&caps).unwrap();
    assert_eq!(r.start_run(&api::test_start(-1, 1, "codex")).unwrap_err(), "Update the TMGR runner");
    drop(r);
    assert_eq!(created(&servers), 0);
  }

  #[test]
  fn a_matching_create_connection_creates_and_a_wrong_pin_is_rejected() {
    let full = caps_vec(&["runs.create.v1", "cwd_pin.v1", "run_bundle.v1"]);
    let (r, servers, _d) = counting_runner(full.clone(), full);
    assert!(r.start_run(&api::test_start(-1, 1, "codex")).is_ok());
    let wrong = StartRun { cwd_pin: (16, 100), ..api::test_start(-1, 1, "codex") };
    assert_eq!(r.start_run(&wrong).unwrap_err(), "invalid_params: approved folder changed");
    drop(r);
    assert_eq!(created(&servers), 2);
  }

  #[test]
  fn caps_surfaces_status_failures_instead_of_empty_caps() {
    let dir = tempfile::tempdir().unwrap();
    let connector: Connector = Arc::new(|| Err(ConnError::Absent("Agent runner is not running".into())));
    let r = Runner::new(dir.path().join("runner.json"), connector);
    assert_eq!(r.caps().unwrap_err(), "disabled");
    r.set_enabled(true).unwrap();
    assert_eq!(r.caps().unwrap_err(), "Agent runner is not running");
    let connector: Connector = Arc::new(|| Err(ConnError::Incompatible("proto".into())));
    let r = Runner::new(dir.path().join("runner.json"), connector);
    assert_eq!(r.caps().unwrap_err(), "proto");
  }

  fn login_runner(caps: Option<Vec<String>>, problem: Option<&str>) -> (Runner, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let problem = problem.map(str::to_owned);
    let connector: Connector = Arc::new(move || {
      let (a, b) = UnixStream::pair().unwrap();
      let mut m = Mock::new("secret");
      m.caps = caps.clone();
      m.login_problem = problem.clone();
      mock::spawn(b, m);
      Conn::handshake(a, "secret", "desktop")
    });
    let r = Runner::new(dir.path().join("runner.json"), connector);
    r.set_enabled(true).unwrap();
    (r, dir)
  }

  #[test]
  fn login_problem_of_the_target_is_returned_as_the_runner_words_it() {
    let msg = "Codex has no login yet: run `codex` once in a normal terminal and log in, then start the session again";
    let (r, _d) = login_runner(None, Some(msg));
    assert_eq!(r.login_problem("codex").unwrap().as_deref(), Some(msg));
  }

  #[test]
  fn a_logged_in_target_has_no_login_problem() {
    let (r, _d) = login_runner(None, None);
    assert_eq!(r.login_problem("codex").unwrap(), None);
  }

  #[test]
  fn a_runner_without_the_login_check_is_not_asked() {
    let (r, _d) = login_runner(Some(caps_vec(&["runs.create.v1", "cwd_pin.v1", "run_bundle.v1"])), Some("never shown"));
    assert_eq!(r.login_problem("codex").unwrap(), None);
  }

  #[test]
  fn login_problem_text_is_sanitized() {
    let (r, _d) = login_runner(None, Some("bad\u{1b}[31m login"));
    assert!(!r.login_problem("codex").unwrap().unwrap().contains('\u{1b}'));
  }

  #[test]
  fn unreachable_runner_is_absent() {
    let dir = tempfile::tempdir().unwrap();
    let connector: Connector = Arc::new(|| Err(ConnError::Absent("Agent runner is not running".into())));
    let r = Runner::new(dir.path().join("runner.json"), connector);
    r.set_enabled(true).unwrap();
    let st = r.status();
    assert_eq!(st.state, "absent");
    assert_eq!(st.message.as_deref(), Some("Agent runner is not running"));
    let connector: Connector = Arc::new(|| Err(ConnError::Incompatible("proto".into())));
    let r = Runner::new(dir.path().join("runner.json"), connector);
    assert_eq!(r.status().state, "incompatible");
  }

  #[test]
  fn terminal_attach_writes_input_resize_scroll_and_detaches() {
    let (r, _calls, servers, _d) = mock_runner(true);
    assert_eq!(r.term_attach("s_zzzzzzzzzz", 80, 24, |_| true).unwrap_err(), "session not found");
    let info = r.term_attach(SID, 9999, 0, |_| true).unwrap();
    assert_eq!(info.session, SID);
    r.term_input(SID, "ls\r").unwrap();
    r.term_input_as(SID, "\x1b[M \u{e0}\u{ff}", true).unwrap();
    assert_eq!(r.term_input_as(SID, "\u{100}", true).unwrap_err(), "invalid binary input");
    assert_eq!(r.term_input(SID, &"a".repeat(MAX_INPUT + 1)).unwrap_err(), "input too large");
    r.term_input(SID, &"a".repeat(MAX_INPUT)).unwrap();
    r.term_resize(SID, 0, 9999).unwrap();
    r.term_scroll(SID, 12).unwrap();
    r.term_ack(SID, 1).unwrap();
    r.term_detach(SID);
    assert_eq!(r.term_input(SID, "x").unwrap_err(), "not attached");
    let mut logs = Vec::new();
    for h in servers.lock().unwrap().drain(..) {
      logs.push(h.join().unwrap());
    }
    let log = logs.into_iter().find(|l| l.requests.iter().any(|q| q["method"] == "attach.open")).unwrap();
    assert_eq!(log.requests[0]["params"], json!({"sessions": [SID]}));
    let jsons: Vec<_> = log.frames.iter().filter_map(|f| if let Frame::Json(v) = f { Some(v.clone()) } else { None }).collect();
    assert_eq!(jsons[0], json!({"type": "resize", "session": SID, "cols": 500, "rows": 1}));
    assert_eq!(jsons[1], json!({"type": "resize", "session": SID, "cols": 1, "rows": 200}));
    assert_eq!(jsons[2], json!({"type": "scroll", "session": SID, "offset": 12}));
    assert_eq!(jsons[3], json!({"type": "detach"}));
    let inputs: Vec<_> = log.frames.iter().filter_map(|f| if let Frame::Bin(b) = f { Some(b) } else { None }).collect();
    assert_eq!((inputs[0].tag, inputs[0].session.as_str(), inputs[0].data.as_slice()), (3, SID, &b"ls\r"[..]));
    assert_eq!(inputs[1].data.as_slice(), &b"\x1b[M \xe0\xff"[..]);
    assert_eq!(inputs[2].data.len(), MAX_INPUT);
  }

  #[test]
  fn turning_the_flag_off_closes_pumps_and_watchers() {
    let (r, _calls, _servers, _d) = mock_runner(true);
    let frames = Arc::new(Mutex::new(Vec::new()));
    let f = frames.clone();
    r.term_attach(SID, 80, 24, move |fr| {
      f.lock().unwrap().push(fr);
      true
    })
    .unwrap();
    let id = r.watch(|_| true).unwrap();
    assert!(id > 0);
    r.set_enabled(false).unwrap();
    assert_eq!(r.term_ack(SID, 1).unwrap_err(), "disabled");
    assert!(lock(&r.0.terms).is_empty() && lock(&r.0.watchers).is_empty());
    assert_eq!(frames.lock().unwrap()[0], TermFrame::Closed { reason: "disabled".into() });
  }

  fn slow_runner() -> (Runner, Arc<AtomicU64>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let delay = Arc::new(AtomicU64::new(0));
    let d = delay.clone();
    let connector: Connector = Arc::new(move || {
      std::thread::sleep(Duration::from_millis(d.load(Ordering::SeqCst)));
      let (a, b) = UnixStream::pair().unwrap();
      a.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
      let mut m = Mock::new("secret");
      m.sessions = vec![session(SID, json!({"kind": "working", "since_ms": 1, "detail": null}))];
      mock::spawn(b, m);
      Conn::handshake(a, "secret", "desktop")
    });
    let runner = Runner::new(dir.path().join("runner.json"), connector);
    runner.set_enabled(true).unwrap();
    (runner, delay, dir)
  }

  #[test]
  fn disabling_during_a_delayed_attach_leaves_no_handle() {
    let (r, delay, _d) = slow_runner();
    delay.store(300, Ordering::SeqCst);
    let me = r.clone();
    let attach = std::thread::spawn(move || me.term_attach(SID, 80, 24, |_| true));
    std::thread::sleep(Duration::from_millis(100));
    r.set_enabled(false).unwrap();
    assert_eq!(attach.join().unwrap().unwrap_err(), "disabled");
    assert!(lock(&r.0.terms).is_empty());
  }

  #[test]
  fn closing_the_window_during_a_delayed_attach_leaves_no_handle() {
    let (r, delay, _d) = slow_runner();
    delay.store(300, Ordering::SeqCst);
    let me = r.clone();
    let attach = std::thread::spawn(move || me.term_attach(SID, 80, 24, |_| true));
    std::thread::sleep(Duration::from_millis(100));
    r.window_destroyed(&format!("runner-{SID}"));
    assert_eq!(attach.join().unwrap().unwrap_err(), "detached");
    assert!(lock(&r.0.terms).is_empty());
    delay.store(0, Ordering::SeqCst);
    r.term_attach(SID, 80, 24, |_| true).unwrap();
    assert_eq!(lock(&r.0.terms).len(), 1);
  }

  #[test]
  fn manager_pty_stale_attach_id_cannot_detach_or_write_newer_handle() {
    let (r, _calls, _servers, _d) = mock_runner(true);
    let first = r.manager_term_attach(SID, 80, 24, |_| true).unwrap();
    let second = r.manager_term_attach(SID, 80, 24, |_| true).unwrap();
    assert_ne!(first.attach_id, second.attach_id);

    assert_eq!(r.manager_term_input(first.attach_id, "x", false).unwrap_err(), "not attached");
    assert_eq!(r.manager_term_ack(first.attach_id, 1).unwrap_err(), "not attached");
    r.manager_term_detach(first.attach_id);
    assert!(r.manager_term_ack(second.attach_id, 2).is_ok());

    // Standalone runner-* attach and Manager PTY are completely isolated.
    r.term_attach(SID, 80, 24, |_| true).unwrap();
    r.term_detach(SID);
    assert!(r.manager_term_ack(second.attach_id, 3).is_ok());

    r.term_attach(SID, 80, 24, |_| true).unwrap();
    r.manager_term_detach(second.attach_id);
    assert!(r.term_ack(SID, 4).is_ok());
    assert_eq!(r.manager_term_input(second.attach_id, "y", false).unwrap_err(), "not attached");
  }

  #[test]
  fn destroying_manager_during_delayed_attach_leaves_no_handle() {
    let (r, delay, _d) = slow_runner();
    delay.store(300, Ordering::SeqCst);
    let me = r.clone();
    let attach = std::thread::spawn(move || me.manager_term_attach(SID, 80, 24, |_| true));
    std::thread::sleep(Duration::from_millis(100));
    r.manager_window_destroyed();
    assert_eq!(attach.join().unwrap().unwrap_err(), "closed");
    assert!(lock(&r.0.terms).is_empty());
    assert!(lock(&r.0.manager_terms).handles.is_empty());
  }

  #[test]
  fn stale_manager_attach_ticket_cannot_overwrite_newer_attach() {
    let (r, _calls, _servers, _d) = mock_runner(true);
    let ticket_a = r.begin_manager_attach();
    let ticket_b = r.begin_manager_attach();
    let info_b = r.manager_term_attach_with_ticket(ticket_b, SID, 80, 24, |_| true).unwrap();
    assert_eq!(
      r.manager_term_attach_with_ticket(ticket_a, SID, 80, 24, |_| true).unwrap_err(),
      "superseded"
    );
    assert!(r.manager_term_ack(info_b.attach_id, 5).is_ok());
  }

  #[test]
  fn manager_attach_ticket_invalidated_before_worker_starts() {
    let (r, _calls, _servers, _d) = mock_runner(true);
    let ticket = r.begin_manager_attach();
    r.manager_window_destroyed();
    assert_eq!(
      r.manager_term_attach_with_ticket(ticket, SID, 80, 24, |_| true).unwrap_err(),
      "closed"
    );
    assert!(lock(&r.0.terms).is_empty());
    assert!(lock(&r.0.manager_terms).handles.is_empty());
  }

  #[test]
  fn remote_pty_closes_on_delta_sequence_gap() {
    use crate::manager::backend::{ChatMessage, HistoryParams, RoomInfo, RoomKind, RoomRef, SearchParams, SendParams};
    use crate::manager::relay::port::{RelayPort, RemotePtyStream, TrustState};

    struct GapRelay {
      rx: Mutex<Option<std::sync::mpsc::Receiver<tmgr_ipc::pty_relay::PtyRelayRes>>>,
      closed: Arc<AtomicBool>,
    }
    impl RelayPort for GapRelay {
      fn rooms(&self) -> Result<Vec<RoomInfo>, String> { Ok(vec![]) }
      fn history(&self, _: &HistoryParams) -> Result<Vec<ChatMessage>, String> { Ok(vec![]) }
      fn search(&self, _: &SearchParams) -> Result<Vec<ChatMessage>, String> { Ok(vec![]) }
      fn send(&self, _: SendParams) -> Result<ChatMessage, String> { Err("no".into()) }
      fn owns(&self, _: &RoomRef) -> bool { true }
      fn trust_state(&self) -> Result<TrustState, String> { Ok(TrustState::default()) }
      fn decide_join(&self, _: &str, _: bool) -> Result<(), String> { Ok(()) }
      fn revoke(&self, _: &str) -> Result<(), String> { Ok(()) }
      fn reset_identity(&self) -> Result<(), String> { Ok(()) }
      fn poll_once(&self) -> Result<Vec<ChatMessage>, String> { Ok(vec![]) }
      fn pty_open(&self, _: &RoomRef, _: u16, _: u16) -> Result<RemotePtyStream, String> {
        Ok(RemotePtyStream {
          stream_id: "pt_00000000000000000000000000000009".into(),
          session: SID.into(),
          name: "AGY".into(),
          state: "working".into(),
          task: None,
          rx: self.rx.lock().unwrap().take().unwrap(),
          direct_active: None,
        })
      }
      fn pty_send(&self, _: &str, _: &tmgr_ipc::pty_relay::PtyRelayReq) -> Result<(), String> { Ok(()) }
      fn pty_close(&self, _: &str) {
        self.closed.store(true, Ordering::SeqCst);
      }
    }

    let (r, _calls, _servers, _d) = mock_runner(true);
    let (tx, rx) = std::sync::mpsc::sync_channel(8);
    let closed_flag = Arc::new(AtomicBool::new(false));
    let relay: Arc<dyn RelayPort> = Arc::new(GapRelay { rx: Mutex::new(Some(rx)), closed: closed_flag.clone() });
    let frames = Arc::new(Mutex::new(Vec::<TermFrame>::new()));
    let frames_sink = frames.clone();
    let room = RoomRef { kind: RoomKind::Session, machine: "mx_remote".into(), session: Some(SID.into()) };
    let ticket = r.begin_manager_attach();
    let _info = r
      .manager_term_attach_remote_with_ticket(ticket, relay, room, 80, 24, move |f| {
        lock(&frames_sink).push(f);
        true
      })
      .unwrap();

    // Send a delta with seq=2 (missing seq=1) -> must close as "stream out of sync".
    tx.send(tmgr_ipc::pty_relay::PtyRelayRes::Screen {
      v: 1,
      stream_id: "pt_00000000000000000000000000000009".into(),
      seq: 2,
      push: json!({"session": SID, "full": false, "lines": [], "cursor": null, "scroll_offset": 0, "scroll_max": 0}),
    })
    .unwrap();

    let started = std::time::Instant::now();
    while !closed_flag.load(Ordering::SeqCst) && started.elapsed() < Duration::from_secs(2) {
      std::thread::sleep(Duration::from_millis(10));
    }
    assert!(closed_flag.load(Ordering::SeqCst));
    assert!(lock(&frames).iter().any(|f| matches!(f, TermFrame::Closed { reason } if reason == "stream out of sync")));
  }

  #[test]
  fn remote_pty_raw_zstd_and_split_utf8_stream_directly_to_terminal() {
    use crate::manager::backend::{ChatMessage, RoomKind, RoomRef};
    use crate::manager::relay::port::{RelayPort, RemotePtyStream, TrustState};

    struct RawRelay {
      rx: Mutex<Option<std::sync::mpsc::Receiver<tmgr_ipc::pty_relay::PtyRelayRes>>>,
      direct: Arc<AtomicBool>,
    }
    impl RelayPort for RawRelay {
      fn rooms(&self) -> Result<Vec<crate::manager::backend::RoomInfo>, String> { Ok(vec![]) }
      fn history(&self, _: &crate::manager::backend::HistoryParams) -> Result<Vec<ChatMessage>, String> { Ok(vec![]) }
      fn send(&self, _: crate::manager::backend::SendParams) -> Result<ChatMessage, String> { Err("n/a".into()) }
      fn search(&self, _: &crate::manager::backend::SearchParams) -> Result<Vec<ChatMessage>, String> { Ok(vec![]) }
      fn owns(&self, _: &RoomRef) -> bool { true }
      fn trust_state(&self) -> Result<TrustState, String> { Ok(TrustState::default()) }
      fn decide_join(&self, _: &str, _: bool) -> Result<(), String> { Ok(()) }
      fn revoke(&self, _: &str) -> Result<(), String> { Ok(()) }
      fn reset_identity(&self) -> Result<(), String> { Ok(()) }
      fn poll_once(&self) -> Result<Vec<ChatMessage>, String> { Ok(vec![]) }
      fn pty_open(&self, _: &RoomRef, _: u16, _: u16) -> Result<RemotePtyStream, String> {
        Ok(RemotePtyStream {
          stream_id: "pt_00000000000000000000000000000010".into(),
          session: SID.into(),
          name: "AGY".into(),
          state: "working".into(),
          task: None,
          rx: self.rx.lock().unwrap().take().unwrap(),
          direct_active: Some(self.direct.clone()),
        })
      }
      fn pty_send(&self, _: &str, _: &tmgr_ipc::pty_relay::PtyRelayReq) -> Result<(), String> { Ok(()) }
      fn pty_close(&self, _: &str) {}
    }

    let (r, _calls, _servers, _d) = mock_runner(true);
    let (tx, rx) = std::sync::mpsc::sync_channel(8);
    let direct_flag = Arc::new(AtomicBool::new(true));
    let relay: Arc<dyn RelayPort> = Arc::new(RawRelay { rx: Mutex::new(Some(rx)), direct: direct_flag });
    let frames = Arc::new(Mutex::new(Vec::<TermFrame>::new()));
    let frames_sink = frames.clone();
    let room = RoomRef { kind: RoomKind::Session, machine: "mx_remote".into(), session: Some(SID.into()) };
    let ticket = r.begin_manager_attach();
    let _info = r
      .manager_term_attach_remote_with_ticket(ticket, relay, room, 80, 24, move |f| {
        lock(&frames_sink).push(f);
        true
      })
      .unwrap();

    // Send a zstd-compressed raw frame ending with the first 2 bytes of a 4-byte emoji (🚀 = F0 9F 9A 80).
    let mut chunk1 = b"\x1b[32mhello\x1b[0m ".repeat(30);
    chunk1.extend_from_slice(&[0xF0, 0x9F]);
    let (codec1, b64_1) = tmgr_ipc::pty_relay::encode_raw_chunk(&chunk1, true);
    assert_eq!(codec1, "zstd");
    tx.send(tmgr_ipc::pty_relay::PtyRelayRes::Raw {
      v: 1,
      stream_id: "pt_00000000000000000000000000000010".into(),
      seq: 1,
      codec: codec1,
      data_b64: b64_1,
    })
    .unwrap();

    // Second frame finishes the split UTF-8 emoji cleanly.
    let (codec2, b64_2) = tmgr_ipc::pty_relay::encode_raw_chunk(&[0x9A, 0x80, b'!'], true);
    assert_eq!(codec2, "raw");
    tx.send(tmgr_ipc::pty_relay::PtyRelayRes::Raw {
      v: 1,
      stream_id: "pt_00000000000000000000000000000010".into(),
      seq: 2,
      codec: codec2,
      data_b64: b64_2,
    })
    .unwrap();
    drop(tx);

    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(2) {
      if lock(&frames).iter().any(|f| matches!(f, TermFrame::Closed { .. })) {
        break;
      }
      std::thread::sleep(Duration::from_millis(10));
    }
    let collected = lock(&frames);
    assert!(collected.iter().any(|f| matches!(f, TermFrame::Transport { mode } if mode == "direct")));
    let combined: String = collected
      .iter()
      .filter_map(|f| match f {
        TermFrame::Data { data, .. } => Some(data.as_str()),
        _ => None,
      })
      .collect();
    assert!(combined.ends_with("🚀!"), "split UTF-8 must reassemble cleanly: {combined:?}");
  }

  #[test]
  fn remote_pty_raw_closes_on_forward_sequence_gap_and_ignores_stale() {
    use crate::manager::backend::{ChatMessage, RoomKind, RoomRef};
    use crate::manager::relay::port::{RelayPort, RemotePtyStream, TrustState};

    struct RawGapRelay {
      rx: Mutex<Option<std::sync::mpsc::Receiver<tmgr_ipc::pty_relay::PtyRelayRes>>>,
      closed: Arc<AtomicBool>,
    }
    impl RelayPort for RawGapRelay {
      fn rooms(&self) -> Result<Vec<crate::manager::backend::RoomInfo>, String> { Ok(vec![]) }
      fn history(&self, _: &crate::manager::backend::HistoryParams) -> Result<Vec<ChatMessage>, String> { Ok(vec![]) }
      fn send(&self, _: crate::manager::backend::SendParams) -> Result<ChatMessage, String> { Err("n/a".into()) }
      fn search(&self, _: &crate::manager::backend::SearchParams) -> Result<Vec<ChatMessage>, String> { Ok(vec![]) }
      fn owns(&self, _: &RoomRef) -> bool { true }
      fn trust_state(&self) -> Result<TrustState, String> { Ok(TrustState::default()) }
      fn decide_join(&self, _: &str, _: bool) -> Result<(), String> { Ok(()) }
      fn revoke(&self, _: &str) -> Result<(), String> { Ok(()) }
      fn reset_identity(&self) -> Result<(), String> { Ok(()) }
      fn poll_once(&self) -> Result<Vec<ChatMessage>, String> { Ok(vec![]) }
      fn pty_open(&self, _: &RoomRef, _: u16, _: u16) -> Result<RemotePtyStream, String> {
        Ok(RemotePtyStream {
          stream_id: "pt_00000000000000000000000000000011".into(),
          session: SID.into(),
          name: "AGY".into(),
          state: "working".into(),
          task: None,
          rx: self.rx.lock().unwrap().take().unwrap(),
          direct_active: None,
        })
      }
      fn pty_send(&self, _: &str, _: &tmgr_ipc::pty_relay::PtyRelayReq) -> Result<(), String> { Ok(()) }
      fn pty_close(&self, _: &str) {
        self.closed.store(true, Ordering::SeqCst);
      }
    }

    let (r, _calls, _servers, _d) = mock_runner(true);
    let (tx, rx) = std::sync::mpsc::sync_channel(8);
    let closed_flag = Arc::new(AtomicBool::new(false));
    let relay: Arc<dyn RelayPort> = Arc::new(RawGapRelay { rx: Mutex::new(Some(rx)), closed: closed_flag.clone() });
    let frames = Arc::new(Mutex::new(Vec::<TermFrame>::new()));
    let frames_sink = frames.clone();
    let room = RoomRef { kind: RoomKind::Session, machine: "mx_remote".into(), session: Some(SID.into()) };
    let ticket = r.begin_manager_attach();
    let _info = r
      .manager_term_attach_remote_with_ticket(ticket, relay, room, 80, 24, move |f| {
        lock(&frames_sink).push(f);
        true
      })
      .unwrap();

    let (c1, b1) = tmgr_ipc::pty_relay::encode_raw_chunk(b"ok", false);
    // seq=1 accepted, duplicate seq=1 ignored, seq=3 (gap skipping seq=2) triggers transient close.
    tx.send(tmgr_ipc::pty_relay::PtyRelayRes::Raw { v: 1, stream_id: "pt_00000000000000000000000000000011".into(), seq: 1, codec: c1.clone(), data_b64: b1.clone() }).unwrap();
    tx.send(tmgr_ipc::pty_relay::PtyRelayRes::Raw { v: 1, stream_id: "pt_00000000000000000000000000000011".into(), seq: 1, codec: c1.clone(), data_b64: b1.clone() }).unwrap();
    tx.send(tmgr_ipc::pty_relay::PtyRelayRes::Raw { v: 1, stream_id: "pt_00000000000000000000000000000011".into(), seq: 3, codec: c1, data_b64: b1 }).unwrap();

    let started = std::time::Instant::now();
    while !closed_flag.load(Ordering::SeqCst) && started.elapsed() < Duration::from_secs(2) {
      std::thread::sleep(Duration::from_millis(10));
    }
    assert!(closed_flag.load(Ordering::SeqCst));
    let collected = lock(&frames);
    let data_count = collected.iter().filter(|f| matches!(f, TermFrame::Data { .. })).count();
    assert_eq!(data_count, 1, "stale seq=1 must be ignored");
    assert!(collected.iter().any(|f| matches!(f, TermFrame::Closed { reason } if reason == "connection lost: sequence gap")));
  }

  #[test]
  fn disabling_during_a_delayed_watch_leaves_no_handle() {
    let (r, delay, _d) = slow_runner();
    delay.store(300, Ordering::SeqCst);
    let me = r.clone();
    let watch = std::thread::spawn(move || me.watch(|_| true));
    std::thread::sleep(Duration::from_millis(100));
    r.set_enabled(false).unwrap();
    assert_eq!(watch.join().unwrap().unwrap_err(), "disabled");
    assert!(lock(&r.0.watchers).is_empty());
  }

  #[test]
  fn detach_does_not_wait_for_a_busy_writer_and_attach_sets_a_write_timeout() {
    let (r, _delay, _d) = slow_runner();
    r.term_attach(SID, 80, 24, |_| true).unwrap();
    let t = r.term(SID).unwrap();
    assert_eq!(t.sock.write_timeout().unwrap(), Some(TERM_WRITE_TIMEOUT));
    let busy = lock(&t.writer);
    let me = r.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
      me.term_detach(SID);
      tx.send(()).unwrap();
    });
    rx.recv_timeout(Duration::from_secs(2)).expect("detach blocked on the writer");
    drop(busy);
    assert!(t.shared.stopped.load(Ordering::SeqCst));
    assert_eq!(r.term_input(SID, "x").unwrap_err(), "not attached");
  }

  fn autopilot_runner(caps: Vec<String>) -> (Runner, Servers, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let servers: Servers = Arc::default();
    let s = servers.clone();
    let connector: Connector = Arc::new(move || {
      let (a, b) = UnixStream::pair().unwrap();
      a.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
      let mut m = Mock::new("secret");
      m.caps = Some(caps.clone());
      s.lock().unwrap().push(mock::spawn(b, m));
      Conn::handshake(a, "secret", "desktop")
    });
    let r = Runner::new(dir.path().join("runner.json"), connector);
    r.set_enabled(true).unwrap();
    (r, servers, dir)
  }

  fn autopilot_requests(servers: &Servers) -> Vec<Value> {
    let handles: Vec<_> = servers.lock().unwrap().drain(..).collect();
    handles.into_iter().flat_map(|h| h.join().unwrap().requests).filter(|q| q["method"].as_str().is_some_and(|m| m.starts_with("autopilot."))).collect()
  }

  #[test]
  fn autopilot_status_returns_the_runner_document() {
    let (r, servers, _d) = autopilot_runner(caps_vec(&["autopilot.v1"]));
    let st = r.autopilot_status().unwrap();
    assert_eq!((st.running, st.pid), (true, Some(4242)));
    assert_eq!(st.status["rule"], "all");
    drop(r);
    assert_eq!(autopilot_requests(&servers).len(), 1);
  }

  #[test]
  fn autopilot_pause_resume_stop_each_send_one_request() {
    let (r, servers, _d) = autopilot_runner(caps_vec(&["autopilot.v1"]));
    for cmd in [AutopilotCommand::Pause, AutopilotCommand::Resume, AutopilotCommand::Stop] {
      assert_eq!(r.autopilot_control(cmd).unwrap(), 7);
    }
    drop(r);
    let sent: Vec<_> = autopilot_requests(&servers).iter().map(|q| (q["method"].clone(), q["params"]["command"].clone())).collect();
    assert_eq!(sent, vec![(json!("autopilot.control"), json!("pause")), (json!("autopilot.control"), json!("resume")), (json!("autopilot.control"), json!("stop"))]);
  }

  #[test]
  fn autopilot_suspend_is_never_sent() {
    let (r, servers, _d) = autopilot_runner(caps_vec(&["autopilot.v1"]));
    assert!(r.autopilot_control(AutopilotCommand::Suspend).is_err());
    drop(r);
    assert!(servers.lock().unwrap().is_empty());
  }

  #[test]
  fn autopilot_without_the_capability_sends_nothing() {
    let (r, servers, _d) = autopilot_runner(caps_vec(&["runs.create.v1"]));
    assert_eq!(r.autopilot_status().unwrap_err(), "Update the TMGR runner");
    assert_eq!(r.autopilot_control(AutopilotCommand::Pause).unwrap_err(), "Update the TMGR runner");
    drop(r);
    assert!(autopilot_requests(&servers).is_empty());
  }

  #[test]
  fn autopilot_is_refused_when_disabled_without_touching_the_socket() {
    let (r, calls, _s, _d) = mock_runner(false);
    assert_eq!(r.autopilot_status().unwrap_err(), "disabled");
    assert_eq!(r.autopilot_control(AutopilotCommand::Pause).unwrap_err(), "disabled");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
  }

  #[test]
  fn size_clamping() {
    assert_eq!(clamp_size(0, 0), (1, 1));
    assert_eq!(clamp_size(100000, 100000), (500, 200));
    assert_eq!(clamp_size(120, 32), (120, 32));
  }
}
