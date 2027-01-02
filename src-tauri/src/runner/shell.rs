use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tmgr_ipc::api::{caps, limits, method, BlockKind, ClientMsg, ProgramRecord, ProgramState, Resize, Scroll, SessionInfo, SessionKind, ShellCommand, ShellCreateParams, ShellState, ShellSuggest, SuggestSource};

use super::api::{self, state_from_ipc, Detail, RunnerState, StateKind};
use super::conn::{valid_session_id, ConnError, MAX_INPUT};
use super::pump::{run_attach, TermFrame};
use super::sanitize;
use super::{clamp_size, err, lock, Runner, TermHandle};

pub(super) const NAME_MAX: usize = 120;
const TITLE_MAX: usize = 200;
pub(super) const TEXT_MAX: usize = 4096;
const MAX_RECORDS: usize = 32;
pub(super) const MAX_CWD: usize = 4096;
pub const UPDATE_SHELL: &str = "Update the tmgr runner to open terminals";
pub const NOT_RUNNING: &str = "The tmgr runner is not running";
pub const TURNED_OFF: &str = "Agent runner is turned off";
pub const TERMINAL_CLOSED: &str = "terminal closed";

const REMOVE_WAIT: Duration = Duration::from_millis(1500);
const REMOVE_POLL: Duration = Duration::from_millis(50);

fn is_code(e: &ConnError, code: &str) -> bool {
  matches!(e, ConnError::Failed(m) if m == code || m.strip_prefix(code).is_some_and(|r| r.starts_with(':')))
}

fn clean(s: &Option<String>, max: usize) -> Option<String> {
  s.as_deref().map(|s| sanitize::text(s, max)).filter(|s| !s.is_empty())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramView {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub id: Option<String>,
  pub state: ProgramState,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub kind: Option<BlockKind>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub progress: Option<u8>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub app: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub title: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub msg: Option<String>,
  pub updated_ms: u64,
}

impl From<&ProgramRecord> for ProgramView {
  fn from(r: &ProgramRecord) -> Self {
    ProgramView {
      id: clean(&r.id, TITLE_MAX),
      state: r.state,
      kind: r.kind,
      progress: r.progress.map(|p| p.min(100)),
      app: clean(&r.app, TITLE_MAX),
      title: clean(&r.title, TITLE_MAX),
      msg: clean(&r.msg, TITLE_MAX),
      updated_ms: r.updated_ms,
    }
  }
}

pub fn program_views(records: &[ProgramRecord]) -> Vec<ProgramView> {
  records.iter().take(MAX_RECORDS).map(ProgramView::from).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandView {
  pub command: String,
  pub cwd: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub exit: Option<i32>,
  pub started_ms: u64,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub duration_ms: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub output: Option<String>,
  #[serde(skip_serializing_if = "is_false")]
  pub output_truncated: bool,
  #[serde(skip_serializing_if = "is_false")]
  pub interactive: bool,
}

impl From<&ShellCommand> for CommandView {
  fn from(c: &ShellCommand) -> Self {
    CommandView {
      command: sanitize::text(&c.command, TEXT_MAX),
      cwd: sanitize::text(&c.cwd, TEXT_MAX),
      exit: c.exit,
      started_ms: c.started_ms,
      duration_ms: c.duration_ms,
      output: c.output.as_deref().map(|o| sanitize::multiline(o, limits::MAX_BLOCK_OUTPUT_BYTES)),
      output_truncated: c.output_truncated,
      interactive: c.interactive,
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellView {
  pub integration: bool,
  pub at_prompt: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub cwd: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub input_line: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub running: Option<CommandView>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub last: Option<CommandView>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub suggest: Option<SuggestView>,
  #[serde(skip_serializing_if = "is_false")]
  pub native_suggest: bool,
}

fn is_false(v: &bool) -> bool {
  !*v
}

const SUGGEST_MAX: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestView {
  pub line: String,
  pub completion: String,
  pub source: SuggestSource,
  pub row: u16,
  pub col: u16,
}

impl SuggestView {
  fn from_wire(s: &ShellSuggest) -> Option<SuggestView> {
    let safe = !s.completion.is_empty() && s.completion.len() <= SUGGEST_MAX && s.completion.chars().all(|c| !sanitize::unsafe_char(c));
    safe.then(|| SuggestView { line: sanitize::text(&s.line, TEXT_MAX), completion: s.completion.clone(), source: s.source, row: s.row, col: s.col })
  }
}

impl From<&ShellState> for ShellView {
  fn from(s: &ShellState) -> Self {
    ShellView {
      integration: s.integration,
      at_prompt: s.at_prompt,
      cwd: clean(&s.cwd, TEXT_MAX),
      input_line: clean(&s.input_line, TEXT_MAX),
      running: s.running.as_ref().map(CommandView::from),
      last: s.last.as_ref().map(CommandView::from),
      suggest: s.suggest.as_ref().and_then(SuggestView::from_wire),
      native_suggest: s.native_suggest,
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellSession {
  pub id: String,
  pub name: String,
  pub cwd: String,
  pub state: RunnerState,
  pub created_ms: u64,
  pub program: Vec<ProgramView>,
  pub shell: Option<ShellView>,
}

impl ShellSession {
  pub fn from_info(w: SessionInfo) -> Option<ShellSession> {
    if w.kind != Some(SessionKind::Shell) || !valid_session_id(&w.id) {
      return None;
    }
    Some(ShellSession {
      name: sanitize::text(&w.name, NAME_MAX),
      cwd: sanitize::text(&w.cwd, TEXT_MAX),
      state: state_from_ipc(&w.state, Detail::ExitOnly),
      created_ms: w.created_ms,
      program: program_views(w.program_status.as_deref().unwrap_or_default()),
      shell: w.shell.as_ref().map(ShellView::from),
      id: w.id,
    })
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellCaps {
  pub shell: bool,
  pub program_status: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub remote_allowed: Option<bool>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShellAttach {
  pub handle: String,
  pub session: ShellSession,
}

pub struct ShellEntry {
  pub sid: String,
  pub label: String,
  pub term: Arc<TermHandle>,
}

fn expand_home(raw: &str, home: Option<&Path>) -> Result<PathBuf, String> {
  let rest = if raw == "~" { Some("") } else { raw.strip_prefix("~/") };
  match rest {
    Some(rest) => Ok(home.ok_or_else(|| "The home folder is unknown".to_owned())?.join(rest)),
    None => Ok(PathBuf::from(raw)),
  }
}

pub fn create_params(cwd: &str, command: Option<&str>, name: Option<&str>, (cols, rows): (u32, u32), home: Option<&Path>) -> Result<ShellCreateParams, String> {
  if cwd.len() > MAX_CWD {
    return Err("The folder path is too long".to_owned());
  }
  let cwd = expand_home(cwd.trim(), home)?;
  if !cwd.is_absolute() {
    return Err("The folder must be an absolute path".to_owned());
  }
  if !cwd.is_dir() {
    return Err("The folder does not exist".to_owned());
  }
  let command = command.filter(|c| !c.is_empty());
  if command.is_some_and(|c| c.len() > limits::MAX_SHELL_COMMAND) {
    return Err(format!("The command is too long (limit {} bytes)", limits::MAX_SHELL_COMMAND));
  }
  let (cols, rows) = clamp_size(cols, rows);
  let name = name.map(|n| sanitize::text(n, NAME_MAX)).filter(|n| !n.is_empty());
  Ok(ShellCreateParams { cwd, command: command.map(str::to_owned), name, cols, rows, origin: None })
}

fn create_error(e: ConnError) -> String {
  let m = e.message();
  if m.starts_with("limit:") {
    format!("Too many terminals are open (limit {})", limits::MAX_SHELLS)
  } else {
    m.to_owned()
  }
}

pub(super) fn new_handle() -> Result<String, String> {
  let mut b = [0u8; 16];
  getrandom::fill(&mut b).map_err(|e| e.to_string())?;
  Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

fn view_key(label: &str) -> String {
  format!("shellview-{label}")
}

impl Runner {
  pub(super) fn note_kinds(&self, infos: &[SessionInfo]) {
    *lock(&self.0.kinds) = infos.iter().map(|s| (s.id.clone(), s.kind.is_some())).collect();
  }

  pub(super) fn is_shell_event(&self, sid: &str) -> bool {
    let known = lock(&self.0.kinds).get(sid).copied();
    if let Some(shell) = known {
      return shell;
    }
    let Some(infos) = self.connect().ok().and_then(|(mut c, _)| api::list_infos(&mut c).ok()) else {
      return true;
    };
    self.note_kinds(&infos);
    *lock(&self.0.kinds).entry(sid.to_owned()).or_insert(true)
  }

  pub fn shell_caps(&self) -> ShellCaps {
    let caps_of = |shell, program_status, reason: Option<&str>| ShellCaps { shell, program_status, remote_allowed: None, reason: reason.map(str::to_owned) };
    if !self.enabled() {
      return caps_of(false, false, Some(TURNED_OFF));
    }
    match (self.0.connector)() {
      Ok((_, w)) if w.has(caps::SHELL_V1) => caps_of(true, w.has(caps::PROGRAM_STATUS_V1), None),
      Ok((_, w)) => caps_of(false, w.has(caps::PROGRAM_STATUS_V1), Some(UPDATE_SHELL)),
      Err(ConnError::Absent(_)) => caps_of(false, false, Some(NOT_RUNNING)),
      Err(e) => caps_of(false, false, Some(&sanitize::text(e.message(), TITLE_MAX))),
    }
  }

  fn token_for(ids: &mut HashMap<String, String>, sid: &str) -> Result<String, String> {
    if let Some(token) = ids.iter().find(|(_, s)| *s == sid).map(|(t, _)| t.clone()) {
      return Ok(token);
    }
    let token = new_handle()?;
    ids.insert(token.clone(), sid.to_owned());
    Ok(token)
  }

  fn resolve_shell(&self, token: &str) -> Result<String, String> {
    lock(&self.0.shell_ids).get(token).cloned().ok_or_else(|| "session not found".to_owned())
  }

  pub fn shell_list(&self) -> Result<Vec<ShellSession>, String> {
    self.gate()?;
    let mut conn = self.connect()?.0;
    let infos = api::list_infos(&mut conn).map_err(err)?;
    self.note_kinds(&infos);
    let mut out = Vec::new();
    let mut exited = Vec::new();
    for info in infos {
      let Some(session) = ShellSession::from_info(info) else {
        continue;
      };
      if session.state.kind == StateKind::Exited {
        exited.push(session.id);
      } else {
        out.push(session);
      }
    }
    if !exited.is_empty() {
      let attached: HashSet<String> = lock(&self.0.shells).values().map(|e| e.sid.clone()).collect();
      for sid in exited {
        if !attached.contains(&sid) {
          let _ = api::remove_session(&mut conn, &sid);
        }
      }
    }
    let mut ids = lock(&self.0.shell_ids);
    ids.retain(|_, sid| out.iter().any(|s| s.id == *sid));
    for s in &mut out {
      s.id = Self::token_for(&mut ids, &s.id)?;
    }
    out.sort_by_key(|s| s.created_ms);
    Ok(out)
  }

  pub fn shell_create(&self, params: &ShellCreateParams) -> Result<ShellSession, String> {
    self.gate()?;
    let (mut conn, welcome) = self.connect()?;
    if !welcome.has(caps::SHELL_V1) {
      return Err(UPDATE_SHELL.to_owned());
    }
    let value = serde_json::to_value(params).map_err(|e| e.to_string())?;
    let reply = conn.call(method::SHELL_CREATE, value).map_err(create_error)?;
    let info: SessionInfo = serde_json::from_value(reply).map_err(|_| "unexpected reply from runner".to_owned())?;
    let mut session = ShellSession::from_info(info).ok_or_else(|| "unexpected reply from runner".to_owned())?;
    lock(&self.0.kinds).insert(session.id.clone(), true);
    session.id = Self::token_for(&mut lock(&self.0.shell_ids), &session.id)?;
    Ok(session)
  }

  pub fn shell_attach(
    &self,
    label: &str,
    token: &str,
    cols: u32,
    rows: u32,
    sink: impl Fn(TermFrame) -> bool + Send + Sync + 'static,
  ) -> Result<ShellAttach, String> {
    self.gate()?;
    let sid = self.resolve_shell(token)?;
    let sid = sid.as_str();
    let key = view_key(label);
    let generation = self.generation(Some(&key));
    let infos = api::list_infos(&mut self.connect()?.0).map_err(err)?;
    self.note_kinds(&infos);
    let info = infos.into_iter().find(|s| s.id == sid).ok_or_else(|| "session not found".to_owned())?;
    let mut session = ShellSession::from_info(info).ok_or_else(|| "not a terminal session".to_owned())?;
    session.id = token.to_owned();

    let (term, mut reader) = self.open_attach(sid, cols, rows, sink)?;
    let handle = new_handle()?;
    {
      let mut shells = lock(&self.0.shells);
      if let Err(e) = self.still_current(Some(&key), generation) {
        drop(shells);
        Self::close_term(&term);
        return Err(e);
      }
      shells.insert(handle.clone(), ShellEntry { sid: sid.to_owned(), label: label.to_owned(), term: term.clone() });
    }
    let (me, h, id, sid_owned) = (self.clone(), term.clone(), handle.clone(), sid.to_owned());
    let spawned = std::thread::Builder::new().name("runner-shell".into()).spawn(move || {
      run_attach(&mut reader, &sid_owned, &h.shared);
      let mut shells = lock(&me.0.shells);
      if shells.get(&id).is_some_and(|e| Arc::ptr_eq(&e.term, &h)) {
        shells.remove(&id);
      }
    });
    if spawned.is_err() {
      self.shell_detach(label, &handle);
      return Err("could not start terminal".to_owned());
    }
    Ok(ShellAttach { handle, session })
  }

  fn shell_term(&self, label: &str, handle: &str) -> Result<(String, Arc<TermHandle>), String> {
    self.gate()?;
    lock(&self.0.shells)
      .get(handle)
      .filter(|e| e.label == label)
      .map(|e| (e.sid.clone(), e.term.clone()))
      .ok_or_else(|| TERMINAL_CLOSED.to_owned())
  }

  #[cfg(test)]
  pub fn shell_input(&self, label: &str, handle: &str, data: &str) -> Result<(), String> {
    self.shell_input_as(label, handle, data, false)
  }

  pub fn shell_input_as(&self, label: &str, handle: &str, data: &str, binary: bool) -> Result<(), String> {
    if data.len() > MAX_INPUT {
      return Err("input too large".to_owned());
    }
    let (sid, t) = self.shell_term(label, handle)?;
    Self::write_input(&t, &sid, &super::input_bytes(data, binary)?)
  }

  pub fn shell_resize(&self, label: &str, handle: &str, cols: u32, rows: u32) -> Result<(), String> {
    let (sid, t) = self.shell_term(label, handle)?;
    let (cols, rows) = clamp_size(cols, rows);
    t.shared.set_viewport(cols, rows);
    Self::send(&t, &ClientMsg::Resize(Resize { session: sid, cols, rows }))
  }

  pub fn shell_scroll(&self, label: &str, handle: &str, offset: u32) -> Result<(), String> {
    let (sid, t) = self.shell_term(label, handle)?;
    Self::send(&t, &ClientMsg::Scroll(Scroll { session: sid, offset }))
  }

  pub fn shell_ack(&self, label: &str, handle: &str, seq: u64) -> Result<(), String> {
    self.shell_term(label, handle)?.1.shared.ack(seq);
    Ok(())
  }

  pub fn shell_detach(&self, label: &str, handle: &str) {
    let mut shells = lock(&self.0.shells);
    if shells.get(handle).is_some_and(|e| e.label == label) {
      if let Some(e) = shells.remove(handle) {
        drop(shells);
        Self::close_term(&e.term);
      }
    }
  }

  pub fn shell_window_destroyed(&self, label: &str) {
    *lock(&self.0.closes).entry(view_key(label)).or_insert(0) += 1;
    let mut shells = lock(&self.0.shells);
    let owned: Vec<String> = shells.iter().filter(|(_, e)| e.label == label).map(|(h, _)| h.clone()).collect();
    let entries: Vec<ShellEntry> = owned.iter().filter_map(|h| shells.remove(h)).collect();
    drop(shells);
    for e in entries {
      Self::close_term(&e.term);
    }
  }

  pub fn shell_kill(&self, token: &str, force: bool) -> Result<(), String> {
    self.gate()?;
    let sid = self.resolve_shell(token)?;
    let sid = sid.as_str();
    let mut conn = self.connect()?.0;
    let infos = api::list_infos(&mut conn).map_err(err)?;
    let info = infos.iter().find(|s| s.id == sid).ok_or_else(|| "session not found".to_owned())?;
    if info.kind != Some(SessionKind::Shell) {
      return Err("not a terminal session".to_owned());
    }
    if info.state.kind == StateKind::Exited {
      return match api::remove_session(&mut conn, sid) {
        Ok(()) => Ok(()),
        Err(ref e) if is_code(e, "not_found") => Ok(()),
        Err(e) => Err(err(e)),
      };
    }
    match api::kill_shell(&mut conn, sid, force) {
      Ok(()) => {}
      Err(ref e) if is_code(e, "not_running") => {}
      Err(e) => return Err(err(e)),
    }
    let deadline = Instant::now() + REMOVE_WAIT;
    loop {
      match api::remove_session(&mut conn, sid) {
        Ok(()) => return Ok(()),
        Err(ref e) if is_code(e, "not_found") => return Ok(()),
        Err(ref e) if is_code(e, "busy") && Instant::now() < deadline => {
          std::thread::sleep(REMOVE_POLL);
        }
        Err(_) => return Ok(()),
      }
    }
  }

  pub(super) fn drain_shells(&self) -> Vec<ShellEntry> {
    lock(&self.0.shells).drain().map(|(_, e)| e).collect()
  }
}

#[cfg(all(test, unix))]
mod tests {
  use super::*;
  use crate::runner::conn::{Conn, Frame};
  use crate::runner::mock::{self, session, Mock};
  use crate::runner::pump::WatchEvent;
  use crate::runner::Connector;
  use serde_json::{json, Value};
  use std::os::unix::net::UnixStream;
  use std::time::{Duration, Instant};

  const NORMAL: &str = "s_abcdefghij";
  const SHELL: &str = "s_bcdfghjkmn";
  const OTHER: &str = "s_pqrstvwxyz";
  const FUTURE: &str = "s_cdfghjkmnp";
  const LABEL: &str = "terminal";

  type Servers = Arc<std::sync::Mutex<Vec<std::thread::JoinHandle<mock::Log>>>>;

  fn shell_session(id: &str, created: u64) -> Value {
    let mut s = session(id, json!({"kind": "working", "since_ms": 1, "detail": null}));
    s["kind"] = json!("shell");
    s["created_ms"] = json!(created);
    s["task"] = Value::Null;
    s
  }

  fn shell_runner(tune: impl Fn(&mut Mock) + Send + Sync + 'static) -> (Runner, Servers, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let servers: Servers = Arc::default();
    let s = servers.clone();
    let connector: Connector = Arc::new(move || {
      let (a, b) = UnixStream::pair().unwrap();
      a.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
      let mut m = Mock::new("secret");
      let mut future = session(FUTURE, json!({"kind": "working", "since_ms": 1, "detail": null}));
      future["kind"] = json!("other");
      m.sessions = vec![session(NORMAL, json!({"kind": "working", "since_ms": 1, "detail": null})), shell_session(OTHER, 30), shell_session(SHELL, 20), future];
      tune(&mut m);
      s.lock().unwrap().push(mock::spawn(b, m));
      Conn::handshake(a, "secret", "desktop")
    });
    let runner = Runner::new(dir.path().join("runner.json"), connector);
    runner.set_enabled(true).unwrap();
    (runner, servers, dir)
  }

  fn token(r: &Runner, sid: &str) -> String {
    r.shell_list().unwrap();
    let ids = lock(&r.0.shell_ids);
    ids.iter().find(|(_, s)| *s == sid).map(|(t, _)| t.clone()).unwrap()
  }

  fn requests(servers: &Servers) -> Vec<Value> {
    let handles: Vec<_> = servers.lock().unwrap().drain(..).collect();
    handles.into_iter().flat_map(|h| h.join().unwrap().requests).collect()
  }

  fn wait_for(mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !done() {
      assert!(Instant::now() < end, "timed out");
      std::thread::sleep(Duration::from_millis(20));
    }
  }

  #[test]
  fn sessions_exclude_shells_and_unknown_kinds_but_keep_missing_kinds() {
    let (r, _s, _d) = shell_runner(|_| {});
    let ids: Vec<String> = r.sessions().unwrap().into_iter().map(|s| s.id).collect();
    assert_eq!(ids, [NORMAL]);
    let infos: Vec<String> = r.session_infos().unwrap().into_iter().map(|s| s.id).collect();
    assert_eq!(infos, [NORMAL]);
    assert!(!r.session_exists(FUTURE).unwrap());
  }

  #[test]
  fn the_watch_stream_drops_shell_events() {
    let event = |sid: &str| json!({"type": "event", "session": sid, "state": {"kind": "working", "since_ms": 2, "detail": null, "exit_code": null}});
    let (r, _s, _d) = shell_runner(move |m| m.pushes = vec![event(SHELL), event(OTHER), event(FUTURE), event(NORMAL)]);
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = seen.clone();
    r.watch(move |ev| {
      if let WatchEvent::State { session, .. } = ev {
        sink.lock().unwrap().push(session);
      }
      true
    })
    .unwrap();
    wait_for(|| seen.lock().unwrap().iter().any(|s| s == NORMAL));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(*seen.lock().unwrap(), [NORMAL]);
  }

  #[test]
  fn a_failed_kind_lookup_hides_the_event_without_caching_the_id() {
    let dir = tempfile::tempdir().unwrap();
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let n = calls.clone();
    let servers: Servers = Arc::default();
    let s = servers.clone();
    let connector: Connector = Arc::new(move || {
      if n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
        return Err(crate::runner::conn::ConnError::Absent("down".to_owned()));
      }
      let (a, b) = UnixStream::pair().unwrap();
      a.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
      let mut m = Mock::new("secret");
      m.sessions = vec![session(NORMAL, json!({"kind": "working", "since_ms": 1, "detail": null}))];
      s.lock().unwrap().push(mock::spawn(b, m));
      Conn::handshake(a, "secret", "desktop")
    });
    let r = Runner::new(dir.path().join("runner.json"), connector);
    assert!(r.is_shell_event(NORMAL));
    assert!(!r.is_shell_event(NORMAL));
  }

  #[test]
  fn main_facing_paths_reject_a_shell_session() {
    let (r, _s, _d) = shell_runner(|_| {});
    assert!(!r.sessions().unwrap().iter().any(|s| s.id == SHELL));
    assert!(!r.session_exists(SHELL).unwrap());
    assert!(r.session_exists(NORMAL).unwrap());
    assert_eq!(r.term_attach(SHELL, 80, 24, |_| true).unwrap_err(), "session not found");
    assert!(!r.session_infos().unwrap().iter().any(|s| s.id == SHELL));
    assert_eq!(r.shell_attach(LABEL, NORMAL, 80, 24, |_| true).unwrap_err(), "session not found");
    assert_eq!(r.shell_kill(NORMAL, false).unwrap_err(), "session not found");
    assert_eq!(r.shell_attach(LABEL, FUTURE, 80, 24, |_| true).unwrap_err(), "session not found");
    assert_eq!(r.term_attach(FUTURE, 80, 24, |_| true).unwrap_err(), "session not found");
  }

  #[test]
  fn shell_tokens_are_stable_opaque_and_reject_unknown_values() {
    let (r, _s, _d) = shell_runner(|_| {});
    let first = r.shell_list().unwrap();
    let second = r.shell_list().unwrap();
    assert_eq!(first, second);
    let ids: Vec<&str> = first.iter().map(|s| s.id.as_str()).collect();
    assert_ne!(ids[0], ids[1]);
    for id in &ids {
      assert_eq!(id.len(), 32);
      assert!(id.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)));
      assert!(![NORMAL, SHELL, OTHER, FUTURE].contains(id));
    }
    let attached = r.shell_attach(LABEL, ids[0], 80, 24, |_| true).unwrap();
    assert_eq!(attached.session.id, ids[0]);
    for bad in [SHELL, NORMAL, FUTURE, "", "0".repeat(32).as_str()] {
      assert_eq!(r.shell_attach(LABEL, bad, 80, 24, |_| true).unwrap_err(), "session not found", "{bad}");
      assert_eq!(r.shell_kill(bad, false).unwrap_err(), "session not found", "{bad}");
    }
  }

  #[test]
  fn tokens_are_dropped_when_the_session_leaves_the_list() {
    let (r, _s, _d) = shell_runner(|_| {});
    r.shell_list().unwrap();
    lock(&r.0.shell_ids).insert("f".repeat(32), "s_gonegonego".to_owned());
    r.shell_list().unwrap();
    assert_eq!(lock(&r.0.shell_ids).len(), 2);
    assert_eq!(r.shell_kill(&"f".repeat(32), false).unwrap_err(), "session not found");
  }

  #[test]
  fn shell_list_is_shells_only_oldest_first() {
    let (r, _s, _d) = shell_runner(|_| {});
    let ids: Vec<String> = r.shell_list().unwrap().into_iter().map(|s| s.id).collect();
    assert_eq!(ids, [token(&r, SHELL), token(&r, OTHER)]);
  }

  #[test]
  fn attach_hands_out_distinct_opaque_handles() {
    let (r, _s, _d) = shell_runner(|_| {});
    let id = token(&r, SHELL);
    let a = r.shell_attach(LABEL, &id, 80, 24, |_| true).unwrap();
    let b = r.shell_attach(LABEL, &id, 80, 24, |_| true).unwrap();
    for h in [&a.handle, &b.handle] {
      assert_eq!(h.len(), 32);
      assert!(h.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)));
      assert_ne!(h, SHELL);
    }
    assert_ne!(a.handle, b.handle);
    assert_eq!(a.session.id, id);
    r.shell_input(LABEL, &a.handle, "ls\r").unwrap();
    assert_eq!(r.shell_input(LABEL, "0".repeat(32).as_str(), "x").unwrap_err(), "terminal closed");
    assert_eq!(r.shell_input("main", &a.handle, "x").unwrap_err(), "terminal closed");
    r.shell_detach("main", &a.handle);
    r.shell_input(LABEL, &a.handle, "x").unwrap();
    r.shell_detach(LABEL, &a.handle);
    assert_eq!(r.shell_input(LABEL, &a.handle, "x").unwrap_err(), "terminal closed");
    r.shell_input(LABEL, &b.handle, "x").unwrap();
  }

  #[test]
  fn program_and_shell_pushes_for_the_attached_session_become_frames() {
    let program = |sid: &str| json!({"type": "program_status", "session": sid, "records": [{"state": "blocked", "kind": "auth", "title": "Log\u{1b}in", "updated_ms": 5}]});
    let state = |sid: &str| json!({"type": "shell_state", "session": sid, "integration": true, "at_prompt": false, "input_line": "ls", "running": {"command": "sleep 1", "cwd": "/tmp", "started_ms": 9}});
    let (r, _s, _d) = shell_runner(move |m| m.pushes = vec![program(OTHER), state(OTHER), program(SHELL), state(SHELL)]);
    let frames = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = frames.clone();
    let id = token(&r, SHELL);
    r.shell_attach(LABEL, &id, 80, 24, move |f| {
      sink.lock().unwrap().push(serde_json::to_value(f).unwrap());
      true
    })
    .unwrap();
    wait_for(|| frames.lock().unwrap().len() >= 2);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
      *frames.lock().unwrap(),
      [
        json!({"type": "program", "records": [{"state": "blocked", "kind": "auth", "title": "Login", "updatedMs": 5}]}),
        json!({"type": "shell", "state": {"integration": true, "atPrompt": false, "inputLine": "ls", "running": {"command": "sleep 1", "cwd": "/tmp", "startedMs": 9}}}),
      ]
    );
  }

  fn wire_state(suggest: Option<ShellSuggest>, native: bool) -> ShellState {
    ShellState { integration: true, at_prompt: true, cwd: None, input_line: Some("gi".into()), running: None, last: None, suggest, native_suggest: native }
  }

  fn wire_suggest(completion: &str) -> ShellSuggest {
    ShellSuggest { line: "gi".into(), completion: completion.into(), source: SuggestSource::History, row: 3, col: 5 }
  }

  #[test]
  fn suggest_is_forwarded_in_camel_case() {
    let view = ShellView::from(&wire_state(Some(wire_suggest("t status")), true));
    assert_eq!(
      serde_json::to_value(&view).unwrap(),
      json!({"integration": true, "atPrompt": true, "inputLine": "gi", "suggest": {"line": "gi", "completion": "t status", "source": "history", "row": 3, "col": 5}, "nativeSuggest": true})
    );
    let plain = serde_json::to_value(ShellView::from(&wire_state(None, false))).unwrap();
    assert!(plain.get("suggest").is_none() && plain.get("nativeSuggest").is_none());
  }

  #[test]
  fn unsafe_or_oversized_completions_are_dropped() {
    for bad in ["t\r", "t\n", "t\u{1b}[31m", "t\tx", "t\u{7f}", "t\u{85}", "t\u{200b}", "t\u{202e}", ""] {
      assert!(ShellView::from(&wire_state(Some(wire_suggest(bad)), false)).suggest.is_none(), "{bad:?}");
    }
    assert!(ShellView::from(&wire_state(Some(wire_suggest(&"a".repeat(257))), false)).suggest.is_none());
    assert!(ShellView::from(&wire_state(Some(wire_suggest(&"a".repeat(256))), false)).suggest.is_some());
  }

  #[test]
  fn command_output_and_flags_are_forwarded_in_camel_case() {
    let cmd = ShellCommand {
      command: "ls -la".into(),
      cwd: "/tmp".into(),
      exit: Some(0),
      started_ms: 10,
      duration_ms: Some(15),
      output: Some("line1\nline2\u{202e}".into()),
      output_truncated: true,
      interactive: false,
    };
    let v = serde_json::to_value(CommandView::from(&cmd)).unwrap();
    assert_eq!(v["output"], "line1\nline2");
    assert_eq!(v["outputTruncated"], true);
    assert!(v.get("interactive").is_none());

    let silent = ShellCommand { output: Some(String::new()), output_truncated: false, ..cmd.clone() };
    let sv = serde_json::to_value(CommandView::from(&silent)).unwrap();
    assert_eq!(sv["output"], "");
    assert!(sv.get("outputTruncated").is_none());

    let tui = ShellCommand { output: None, output_truncated: false, interactive: true, ..cmd };
    let tv = serde_json::to_value(CommandView::from(&tui)).unwrap();
    assert!(tv.get("output").is_none());
    assert_eq!(tv["interactive"], true);
  }

  #[test]
  fn destroying_the_window_detaches_its_handles_and_never_kills() {
    let (r, servers, _d) = shell_runner(|_| {});
    let a = r.shell_attach(LABEL, &token(&r, SHELL), 80, 24, |_| true).unwrap();
    r.shell_attach(LABEL, &token(&r, OTHER), 80, 24, |_| true).unwrap();
    r.shell_window_destroyed(LABEL);
    assert!(lock(&r.0.shells).is_empty());
    assert_eq!(r.shell_input(LABEL, &a.handle, "x").unwrap_err(), "terminal closed");
    let handles: Vec<_> = servers.lock().unwrap().drain(..).collect();
    let logs: Vec<mock::Log> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert!(!logs.iter().flat_map(|l| &l.requests).any(|q| q["method"] == "sessions.kill"));
    let detaches = logs.iter().flat_map(|l| &l.frames).filter(|f| matches!(f, Frame::Json(v) if v["type"] == "detach")).count();
    assert_eq!(detaches, 2);
  }

  #[test]
  fn an_attach_racing_the_window_close_leaves_no_handle() {
    let (r, _s, _d) = shell_runner(|_| {});
    let key = view_key(LABEL);
    let g = r.generation(Some(&key));
    r.shell_window_destroyed(LABEL);
    assert_eq!(r.still_current(Some(&key), g).unwrap_err(), "detached");
  }

  #[test]
  fn kill_sends_hup_or_kill_for_shells_only() {
    let (r, servers, _d) = shell_runner(|_| {});
    let id = token(&r, SHELL);
    r.shell_kill(&id, false).unwrap();
    r.shell_kill(&id, true).unwrap();
    drop(r);
    let reqs = requests(&servers);
    let signals: Vec<Value> = reqs.iter().filter(|q| q["method"] == "sessions.kill").map(|q| q["params"].clone()).collect();
    assert_eq!(signals, [json!({"id": SHELL, "signal": "hup"}), json!({"id": SHELL, "signal": "kill"})]);
    let removes: Vec<Value> = reqs.iter().filter(|q| q["method"] == "sessions.remove").map(|q| q["params"].clone()).collect();
    assert_eq!(removes, [json!({"id": SHELL}), json!({"id": SHELL})]);
  }

  #[test]
  fn kill_on_exited_shell_removes_without_sending_kill() {
    const EXITED: &str = "s_exitedshll";
    let (r, servers, _d) = shell_runner(|m| {
      let mut s = shell_session(EXITED, 40);
      s["state"] = json!({"kind": "exited", "since_ms": 2, "detail": "done", "exit_code": 0});
      m.sessions.push(s);
    });
    let tok = "a".repeat(32);
    lock(&r.0.shell_ids).insert(tok.clone(), EXITED.to_owned());
    r.shell_kill(&tok, false).unwrap();
    drop(r);
    let reqs = requests(&servers);
    assert!(!reqs.iter().any(|q| q["method"] == "sessions.kill"), "should not call sessions.kill on exited shell");
    let removes: Vec<Value> = reqs.iter().filter(|q| q["method"] == "sessions.remove").map(|q| q["params"].clone()).collect();
    assert_eq!(removes, [json!({"id": EXITED})]);
  }

  #[test]
  fn shell_list_excludes_and_reaps_exited_shells() {
    const EXITED: &str = "s_exitedshll";
    let (r, servers, _d) = shell_runner(|m| {
      let mut s = shell_session(EXITED, 40);
      s["state"] = json!({"kind": "exited", "since_ms": 2, "detail": "done", "exit_code": 0});
      m.sessions.push(s);
    });
    let listed = r.shell_list().unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|s| s.state.kind != StateKind::Exited));
    drop(r);
    let removes: Vec<Value> = requests(&servers).into_iter().filter(|q| q["method"] == "sessions.remove").map(|q| q["params"].clone()).collect();
    assert_eq!(removes, [json!({"id": EXITED})]);
  }

  #[test]
  fn create_maps_the_shell_limit_and_old_runners() {
    let (r, servers, _d) = shell_runner(|m| m.shell_limit = true);
    let params = create_params("/", None, None, (80, 24), None).unwrap();
    assert_eq!(r.shell_create(&params).unwrap_err(), "Too many terminals are open (limit 32)");
    let (r2, _s2, _d2) = shell_runner(|m| m.caps = Some(vec!["runs.create.v1".into()]));
    assert_eq!(r2.shell_create(&params).unwrap_err(), UPDATE_SHELL);
    let (r3, _s3, _d3) = shell_runner(|_| {});
    let made = r3.shell_create(&params).unwrap();
    assert_ne!(made.id, "s_newsessio2");
    assert_eq!(made.id.len(), 32);
    assert_eq!(*lock(&r3.0.shell_ids).get(&made.id).unwrap(), "s_newsessio2");
    drop((r, r3));
    assert!(requests(&servers).iter().any(|q| q["method"] == "shell.create" && q["params"]["cols"] == 80));
  }

  #[test]
  fn caps_report_the_reason_the_terminal_is_unavailable() {
    let (r, _s, _d) = shell_runner(|_| {});
    assert_eq!(r.shell_caps(), ShellCaps { shell: true, program_status: true, remote_allowed: None, reason: None });
    let (old, _s2, _d2) = shell_runner(|m| m.caps = Some(vec!["runs.create.v1".into()]));
    let c = old.shell_caps();
    assert!(!c.shell && c.reason.as_deref() == Some(UPDATE_SHELL));
    r.set_enabled(false).unwrap();
    assert_eq!(r.shell_caps().reason.as_deref(), Some(TURNED_OFF));
    let dir = tempfile::tempdir().unwrap();
    let down: Connector = Arc::new(|| Err(ConnError::Absent("x".into())));
    let gone = Runner::new(dir.path().join("runner.json"), down);
    gone.set_enabled(true).unwrap();
    assert_eq!(gone.shell_caps().reason.as_deref(), Some(NOT_RUNNING));
  }

  #[test]
  fn create_params_validate_the_folder_command_and_name() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join("work")).unwrap();
    let h = Some(home.path());
    assert_eq!(create_params("~", None, None, (80, 24), h).unwrap().cwd, home.path());
    assert_eq!(create_params("~/work", None, None, (80, 24), h).unwrap().cwd, home.path().join("work"));
    assert_eq!(create_params("relative/dir", None, None, (80, 24), h).unwrap_err(), "The folder must be an absolute path");
    assert_eq!(create_params("~other", None, None, (80, 24), h).unwrap_err(), "The folder must be an absolute path");
    assert_eq!(create_params("~/missing", None, None, (80, 24), h).unwrap_err(), "The folder does not exist");
    assert_eq!(create_params("/definitely/not/here", None, None, (80, 24), None).unwrap_err(), "The folder does not exist");
    assert!(create_params("~/work", None, None, (80, 24), None).is_err());
    let long = "x".repeat(limits::MAX_SHELL_COMMAND + 1);
    assert!(create_params("~", Some(&long), None, (80, 24), h).unwrap_err().contains("too long"));
    let ok = "x".repeat(limits::MAX_SHELL_COMMAND);
    assert_eq!(create_params("~", Some(&ok), None, (80, 24), h).unwrap().command.as_deref(), Some(ok.as_str()));
    let too_long = format!("/{}", "x".repeat(MAX_CWD));
    assert_eq!(create_params(&too_long, None, None, (80, 24), h).unwrap_err(), "The folder path is too long");
    let p = create_params("~", Some(""), Some("  my\u{1b} term "), (9999, 0), h).unwrap();
    assert_eq!((p.command, p.name, p.cols, p.rows), (None, Some("my term".to_owned()), 500, 1));
  }
}
