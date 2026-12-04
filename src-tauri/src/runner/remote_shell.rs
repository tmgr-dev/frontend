use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tmgr_ipc::api::{limits, ServerMsg, ShellState, State};
use zeroize::Zeroizing;

use super::api::{state_from_ipc, Detail};
use super::conn::{valid_session_id, MAX_INPUT};
use super::pump::{run_attach_with, Shared, TermFrame};
use super::sanitize;
use super::shell::{new_handle, ShellAttach, ShellSession, ShellView, MAX_CWD, NAME_MAX, TEXT_MAX};
use super::clamp_size;
use crate::manager::followers::{run_command, CliError, LinkCli};

pub const MAX_ATTACHES: usize = 16;
const MAX_OPS: usize = 8;
const MAX_FRAME: usize = 1 << 20;
const MAX_LINK_INPUT: usize = 4096;
const MAX_SCROLL: u32 = 1_000_000;
const REMOTE_NAME_MAX: usize = 64;
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const CACHE_TTL: Duration = Duration::from_secs(15);
const OP_TIMEOUT: Duration = Duration::from_secs(15);
const CREATE_TIMEOUT: Duration = Duration::from_secs(30);
const ATTACH_TIMEOUT: Duration = Duration::from_secs(20);
pub const OLD_CLI: &str = "Update tmgr on this Mac to use remote shells (needs 1.0.225 or newer).";
const NO_CLI: &str = "The tmgr command line tool was not found on this Mac.";
const NO_ANSWER: &str = "The tmgr command on this Mac gave no answer. Update tmgr and try again.";
const NOT_FOUND: &str = "session not found";
const CLOSED: &str = "terminal closed";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
  m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn valid_link_name(s: &str) -> bool {
  (1..=64).contains(&s.len()) && !s.starts_with('-') && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn unreachable_msg(name: &str) -> String {
  format!("Can't reach {name} right now.")
}

fn unsupported_msg(name: &str) -> String {
  format!("Update tmgr on {name} to use remote shells.")
}

fn disabled_msg(name: &str) -> String {
  format!("Remote shells are off on {name}. On {name}, run: tmgr link scope <leader> --allow-shell")
}

pub fn friendly(name: &str, code: &str, message: &str) -> String {
  match code {
    "pin_required" if message.contains("no PIN is set") => format!("Set a PIN on {name} first (tmgr link pin set)."),
    "pin_required" => format!("Enter the PIN of {name}."),
    "pin_unset" => format!("Set a PIN on {name} first (tmgr link pin set)."),
    "pin_invalid" => format!("Wrong PIN for {name}."),
    "pin_locked" => format!("Too many wrong PINs. {name} has locked remote shells for now."),
    "shell_disabled" => disabled_msg(name),
    "shell_unsupported" => unsupported_msg(name),
    "link_error" => unreachable_msg(name),
    _ => {
      let m = sanitize::text(message, 200);
      if m.is_empty() {
        "The remote shell request failed".to_owned()
      } else {
        m
      }
    }
  }
}

pub trait Killer: Send + Sync {
  fn kill(&self);
}

pub struct Child {
  pub stdin: Box<dyn Write + Send>,
  pub stdout: Box<dyn Read + Send>,
  pub stderr: Option<Box<dyn Read + Send>>,
  pub killer: Arc<dyn Killer>,
}

pub trait Spawn: Send + Sync {
  fn spawn(&self, args: &[String]) -> Result<Child, String>;
}

#[derive(Clone, Default)]
pub struct ProcSpawn {
  cli: Option<PathBuf>,
}

impl ProcSpawn {
  #[cfg(test)]
  pub fn with_cli(cli: PathBuf) -> ProcSpawn {
    ProcSpawn { cli: Some(cli) }
  }

  fn path(&self) -> Option<PathBuf> {
    self.cli.clone().or_else(crate::agent_connect::resolve_tmgr_cli)
  }

  fn command(&self, args: &[String]) -> Option<Command> {
    let mut cmd = Command::new(self.path()?);
    cmd.args(args).env_clear();
    for key in ["HOME", "PATH"] {
      if let Some(v) = std::env::var_os(key) {
        cmd.env(key, v);
      }
    }
    Some(cmd)
  }
}

struct ProcKiller(Mutex<std::process::Child>);

impl Killer for ProcKiller {
  fn kill(&self) {
    let mut c = lock(&self.0);
    let _ = c.kill();
    let _ = c.wait();
  }
}

impl Spawn for ProcSpawn {
  fn spawn(&self, args: &[String]) -> Result<Child, String> {
    let mut cmd = self.command(args).ok_or_else(|| NO_CLI.to_owned())?;
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_| "Could not start the tmgr command".to_owned())?;
    let stdin = child.stdin.take().ok_or("Could not start the tmgr command")?;
    let stdout = child.stdout.take().ok_or("Could not start the tmgr command")?;
    let stderr = child.stderr.take();
    Ok(Child {
      stdin: Box::new(stdin),
      stdout: Box::new(stdout),
      stderr: stderr.map(|e| Box::new(e) as Box<dyn Read + Send>),
      killer: Arc::new(ProcKiller(Mutex::new(child))),
    })
  }
}

#[derive(Clone, Default)]
pub struct ProbeCli {
  spawn: ProcSpawn,
}

impl LinkCli for ProbeCli {
  fn run(&self, args: &[&str], stdin: Option<&str>, timeout: Duration) -> Result<String, CliError> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let cmd = self.spawn.command(&args).ok_or(CliError::NoCli)?;
    run_command(cmd, stdin, timeout)
  }
}

fn read_frame(r: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
  let mut header = [0u8; 4];
  let mut got = 0;
  while got < 4 {
    match r.read(&mut header[got..]) {
      Ok(0) if got == 0 => return Ok(None),
      Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
      Ok(n) => got += n,
      Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
      Err(e) => return Err(e),
    }
  }
  let len = u32::from_be_bytes(header) as usize;
  if len == 0 || len > MAX_FRAME {
    return Err(io::ErrorKind::InvalidData.into());
  }
  let mut body = vec![0u8; len];
  r.read_exact(&mut body)?;
  Ok(Some(body))
}

fn framed(payload: &[u8]) -> Vec<u8> {
  let mut out = Vec::with_capacity(payload.len() + 4);
  out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
  out.extend_from_slice(payload);
  out
}

struct Slots {
  used: AtomicUsize,
  max: usize,
}

struct Permit(Arc<Slots>);

impl Slots {
  fn new(max: usize) -> Arc<Slots> {
    Arc::new(Slots { used: AtomicUsize::new(0), max })
  }

  fn take(self: &Arc<Self>) -> Option<Permit> {
    if self.used.fetch_add(1, Ordering::SeqCst) >= self.max {
      self.used.fetch_sub(1, Ordering::SeqCst);
      return None;
    }
    Some(Permit(self.clone()))
  }
}

impl Drop for Permit {
  fn drop(&mut self) {
    self.0.used.fetch_sub(1, Ordering::SeqCst);
  }
}

enum Msg {
  Frame(Value),
  End,
}

struct Link {
  name: String,
  writer: Mutex<Box<dyn Write + Send>>,
  rx: Mutex<mpsc::Receiver<Msg>>,
  killer: Arc<dyn Killer>,
  stderr: Arc<Mutex<Vec<u8>>>,
  stderr_done: Mutex<mpsc::Receiver<()>>,
  _permit: Permit,
}

impl Link {
  fn open(spawn: &dyn Spawn, slots: &Arc<Slots>, name: &str, args: &[String], full: &str) -> Result<Link, String> {
    let permit = slots.take().ok_or_else(|| full.to_owned())?;
    let child = spawn.spawn(args)?;
    let (tx, rx) = mpsc::sync_channel::<Msg>(256);
    let mut stdout = child.stdout;
    std::thread::spawn(move || {
      while let Ok(Some(bytes)) = read_frame(&mut stdout) {
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { break };
        if tx.send(Msg::Frame(v)).is_err() {
          return;
        }
      }
      let _ = tx.send(Msg::End);
    });
    let stderr = Arc::new(Mutex::new(Vec::new()));
    let (done_tx, done_rx) = mpsc::channel::<()>();
    if let Some(mut e) = child.stderr {
      let sink = stderr.clone();
      std::thread::spawn(move || {
        let mut buf = [0u8; 1024];
        while let Ok(n) = e.read(&mut buf) {
          if n == 0 {
            break;
          }
          let mut s = lock(&sink);
          if s.len() < 4096 {
            s.extend_from_slice(&buf[..n]);
          }
        }
        drop(done_tx);
      });
    } else {
      drop(done_tx);
    }
    Ok(Link { name: name.to_owned(), writer: Mutex::new(child.stdin), rx: Mutex::new(rx), killer: child.killer, stderr, stderr_done: Mutex::new(done_rx), _permit: permit })
  }

  fn kill(&self) {
    self.killer.kill();
  }

  fn ended(&self) -> String {
    let _ = lock(&self.stderr_done).recv_timeout(Duration::from_secs(1));
    let text = String::from_utf8_lossy(&lock(&self.stderr)).to_lowercase();
    if text.contains("unrecognized subcommand") {
      OLD_CLI.to_owned()
    } else {
      NO_ANSWER.to_owned()
    }
  }

  fn write(&self, bytes: &[u8]) -> Result<(), String> {
    let written = {
      let mut w = lock(&self.writer);
      w.write_all(bytes).and_then(|_| w.flush())
    };
    written.map_err(|_| match self.ended() {
      old if old == OLD_CLI => old,
      _ => unreachable_msg(&self.name),
    })
  }

  fn send(&self, v: &Value) -> Result<(), String> {
    self.write(&framed(&serde_json::to_vec(v).map_err(|e| e.to_string())?))
  }

  fn next(&self, timeout: Duration) -> Result<Value, String> {
    match lock(&self.rx).recv_timeout(timeout) {
      Ok(Msg::Frame(v)) => Ok(v),
      Ok(Msg::End) | Err(mpsc::RecvTimeoutError::Disconnected) => Err(self.ended()),
      Err(mpsc::RecvTimeoutError::Timeout) => {
        self.kill();
        Err(unreachable_msg(&self.name))
      }
    }
  }

  fn reply(&self, timeout: Duration) -> Result<Value, String> {
    reply_value(&self.name, self.next(timeout)?)
  }
}

impl Drop for Link {
  fn drop(&mut self) {
    self.kill();
  }
}

fn reply_value(name: &str, v: Value) -> Result<Value, String> {
  if let Some(e) = v.get("err") {
    let text = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
    return Err(friendly(name, &text("code"), &text("message")));
  }
  v.get("ok").cloned().ok_or_else(|| NO_ANSWER.to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShellMachine {
  pub id: String,
  pub name: String,
  pub local: bool,
  pub enabled: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub reason: Option<String>,
}

#[derive(Deserialize)]
struct View {
  id: String,
  name: String,
  cwd: String,
  state: State,
  created_ms: u64,
  #[serde(default)]
  shell: Option<ShellState>,
}

fn session_from_view(v: &Value) -> Option<(String, ShellSession)> {
  let view: View = serde_json::from_value(v.clone()).ok()?;
  if !valid_session_id(&view.id) {
    return None;
  }
  let session = ShellSession {
    id: String::new(),
    name: sanitize::text(&view.name, NAME_MAX),
    cwd: sanitize::text(&view.cwd, TEXT_MAX),
    state: state_from_ipc(&view.state, Detail::ExitOnly),
    created_ms: view.created_ms,
    program: Vec::new(),
    shell: view.shell.as_ref().map(ShellView::from),
  };
  Some((view.id, session))
}

struct Token {
  machine: String,
  sid: String,
  session: ShellSession,
}

struct Attached {
  label: String,
  link: Arc<Link>,
  shared: Arc<Shared>,
}

struct Inner {
  tokens: Mutex<HashMap<String, Token>>,
  attaches: Mutex<HashMap<String, Attached>>,
  attach_slots: Arc<Slots>,
  op_slots: Arc<Slots>,
  closes: AtomicU64,
  names: Mutex<Option<(Instant, Vec<String>)>>,
  machines: Mutex<Option<(Instant, Vec<ShellMachine>)>>,
}

#[derive(Clone)]
pub struct RemoteShells {
  spawn: Arc<dyn Spawn>,
  cli: Arc<dyn LinkCli>,
  inner: Arc<Inner>,
}

#[derive(Serialize)]
struct CreateFrame<'a> {
  op: &'static str,
  cwd: &'a str,
  #[serde(skip_serializing_if = "Option::is_none")]
  command: Option<&'a str>,
  #[serde(skip_serializing_if = "Option::is_none")]
  name: Option<&'a str>,
  cols: u16,
  rows: u16,
  pin: &'a str,
}

pub struct RemoteCreate<'a> {
  pub cwd: &'a str,
  pub command: Option<&'a str>,
  pub name: Option<&'a str>,
  pub size: (u32, u32),
  pub pin: Zeroizing<String>,
}

fn printable(s: &str) -> bool {
  !s.chars().any(char::is_control)
}

fn create_frame(name: &str, p: &RemoteCreate) -> Result<Zeroizing<Vec<u8>>, String> {
  if p.pin.is_empty() || p.pin.len() > 256 {
    return Err(format!("Enter the PIN of {name}."));
  }
  if p.cwd.len() > MAX_CWD {
    return Err("The folder path is too long".to_owned());
  }
  if !p.cwd.starts_with('/') {
    return Err(format!("The folder must be an absolute path on {name}"));
  }
  if !printable(p.cwd) {
    return Err("The folder path has invalid characters".to_owned());
  }
  let command = p.command.filter(|c| !c.is_empty());
  if let Some(c) = command {
    if c.len() > limits::MAX_SHELL_COMMAND {
      return Err(format!("The command is too long (limit {} bytes)", limits::MAX_SHELL_COMMAND));
    }
    if !printable(c) {
      return Err("The command can't contain control characters".to_owned());
    }
  }
  let label = p.name.map(|n| sanitize::text(n, REMOTE_NAME_MAX)).filter(|n| !n.is_empty());
  let (cols, rows) = clamp_size(p.size.0, p.size.1);
  let frame = CreateFrame { op: "create", cwd: p.cwd, command, name: label.as_deref(), cols, rows, pin: &p.pin };
  let bound = 4 + 6 * (p.cwd.len() + command.map_or(0, str::len) + label.as_ref().map_or(0, String::len) + p.pin.len()) + 256;
  let mut buf = Zeroizing::new(Vec::with_capacity(bound));
  buf.extend_from_slice(&[0; 4]);
  serde_json::to_writer(&mut *buf, &frame).map_err(|e| e.to_string())?;
  let len = (buf.len() - 4) as u32;
  buf[..4].copy_from_slice(&len.to_be_bytes());
  Ok(buf)
}

fn parse_names(out: &str) -> Option<Vec<String>> {
  let line = out.lines().rev().find(|l| !l.trim().is_empty())?;
  let v: Value = serde_json::from_str(line.trim()).ok()?;
  if v.get("ok").and_then(Value::as_bool) != Some(true) {
    return None;
  }
  let list = v.pointer("/data/followers")?.as_array()?;
  Some(list.iter().filter_map(|f| f.get("name").and_then(Value::as_str)).filter(|n| valid_link_name(n)).map(str::to_owned).collect())
}

fn parse_test(out: &str) -> Option<Value> {
  let line = out.lines().rev().find(|l| !l.trim().is_empty())?;
  let v: Value = serde_json::from_str(line.trim()).ok()?;
  (v.get("ok").and_then(Value::as_bool) == Some(true)).then(|| v.get("data").cloned().unwrap_or(Value::Null))
}

fn machine_for(name: &str, probe: Option<Value>) -> ShellMachine {
  let reason = match probe {
    None => Some(unreachable_msg(name)),
    Some(d) if d.get("shell_supported").and_then(Value::as_bool) != Some(true) => Some(unsupported_msg(name)),
    Some(d) if d.get("shell_allowed").and_then(Value::as_bool) != Some(true) => Some(disabled_msg(name)),
    Some(_) => None,
  };
  ShellMachine { id: format!("link:{name}"), name: name.to_owned(), local: false, enabled: reason.is_none(), reason }
}

fn local_machine() -> ShellMachine {
  ShellMachine { id: "local".to_owned(), name: "This Mac".to_owned(), local: true, enabled: true, reason: None }
}

impl RemoteShells {
  pub fn system() -> RemoteShells {
    RemoteShells::new(Arc::new(ProcSpawn::default()), Arc::new(ProbeCli::default()))
  }

  pub fn new(spawn: Arc<dyn Spawn>, cli: Arc<dyn LinkCli>) -> RemoteShells {
    RemoteShells {
      spawn,
      cli,
      inner: Arc::new(Inner {
        tokens: Mutex::new(HashMap::new()),
        attaches: Mutex::new(HashMap::new()),
        attach_slots: Slots::new(MAX_ATTACHES),
        op_slots: Slots::new(MAX_OPS),
        closes: AtomicU64::new(0),
        names: Mutex::new(None),
        machines: Mutex::new(None),
      }),
    }
  }

  fn link_args(name: &str) -> Vec<String> {
    ["link", "shell", name, "--stdio"].iter().map(|s| (*s).to_owned()).collect()
  }

  fn op_link(&self, name: &str) -> Result<Link, String> {
    Link::open(&*self.spawn, &self.inner.op_slots, name, &Self::link_args(name), "Too many remote requests are running. Try again in a moment.")
  }

  fn probe_names(&self) -> Option<Vec<String>> {
    let out = self.cli.run(&["link", "list", "--json"], None, PROBE_TIMEOUT).ok()?;
    let names = parse_names(&out)?;
    *lock(&self.inner.names) = Some((Instant::now(), names.clone()));
    Some(names)
  }

  fn known(&self, name: &str) -> bool {
    let cached = lock(&self.inner.names).clone();
    if let Some((at, names)) = cached {
      if at.elapsed() < CACHE_TTL && names.iter().any(|n| n == name) {
        return true;
      }
    }
    self.probe_names().is_some_and(|n| n.iter().any(|x| x == name))
  }

  pub fn link_name(&self, machine: &str) -> Result<String, String> {
    let name = machine.strip_prefix("link:").filter(|n| valid_link_name(n)).ok_or("Unknown machine")?;
    if self.known(name) {
      Ok(name.to_owned())
    } else {
      Err("Unknown machine".to_owned())
    }
  }

  fn cli_supports_shell(&self) -> bool {
    let args: Vec<String> = ["link", "shell", "--help"].iter().map(|s| (*s).to_owned()).collect();
    let Ok(child) = self.spawn.spawn(&args) else { return true };
    let Some(mut err) = child.stderr else {
      child.killer.kill();
      return true;
    };
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
      let mut buf = Vec::new();
      let _ = (&mut err).take(4096).read_to_end(&mut buf);
      let _ = tx.send(buf);
    });
    let seen = rx.recv_timeout(PROBE_TIMEOUT).unwrap_or_default();
    child.killer.kill();
    !String::from_utf8_lossy(&seen).to_lowercase().contains("unrecognized subcommand")
  }

  pub fn machines(&self) -> Vec<ShellMachine> {
    if let Some((at, list)) = lock(&self.inner.machines).as_ref() {
      if at.elapsed() < CACHE_TTL {
        return list.clone();
      }
    }
    let mut out = vec![local_machine()];
    if let Some(names) = self.probe_names() {
      if self.cli_supports_shell() {
        let probed: Vec<ShellMachine> = std::thread::scope(|s| {
          let handles: Vec<_> = names
            .iter()
            .map(|n| {
              s.spawn(move || {
                let data = self.cli.run(&["link", "test", n, "--json"], None, PROBE_TIMEOUT).ok().and_then(|o| parse_test(&o));
                machine_for(n, data)
              })
            })
            .collect();
          handles.into_iter().zip(&names).map(|(h, n)| h.join().unwrap_or_else(|_| machine_for(n, None))).collect()
        });
        out.extend(probed);
      } else {
        out.extend(names.iter().map(|n| ShellMachine { id: format!("link:{n}"), name: n.clone(), local: false, enabled: false, reason: Some(OLD_CLI.to_owned()) }));
      }
    }
    *lock(&self.inner.machines) = Some((Instant::now(), out.clone()));
    out
  }

  fn assign(&self, machine: &str, sid: &str, mut session: ShellSession) -> Result<ShellSession, String> {
    let mut tokens = lock(&self.inner.tokens);
    let token = match tokens.iter().find(|(_, t)| t.machine == machine && t.sid == sid).map(|(k, _)| k.clone()) {
      Some(t) => t,
      None => new_handle()?,
    };
    session.id = token.clone();
    tokens.insert(token, Token { machine: machine.to_owned(), sid: sid.to_owned(), session: session.clone() });
    Ok(session)
  }

  fn resolve(&self, machine: &str, token: &str) -> Result<(String, ShellSession), String> {
    lock(&self.inner.tokens).get(token).filter(|t| t.machine == machine).map(|t| (t.sid.clone(), t.session.clone())).ok_or_else(|| NOT_FOUND.to_owned())
  }

  pub fn list(&self, machine: &str) -> Result<Vec<ShellSession>, String> {
    let name = self.link_name(machine)?;
    let link = self.op_link(&name)?;
    link.send(&json!({"op": "list"}))?;
    let result = link.reply(OP_TIMEOUT)?;
    let shells = result.get("shells").and_then(Value::as_array).ok_or_else(|| NO_ANSWER.to_owned())?;
    let parsed: Vec<(String, ShellSession)> = shells.iter().take(limits::MAX_SHELLS).filter_map(session_from_view).collect();
    lock(&self.inner.tokens).retain(|_, t| t.machine != machine || parsed.iter().any(|(sid, _)| *sid == t.sid));
    let mut out = Vec::new();
    for (sid, session) in parsed {
      out.push(self.assign(machine, &sid, session)?);
    }
    out.sort_by_key(|s| s.created_ms);
    Ok(out)
  }

  pub fn create(&self, machine: &str, p: &RemoteCreate) -> Result<ShellSession, String> {
    let name = self.link_name(machine)?;
    let frame = create_frame(&name, p)?;
    let link = self.op_link(&name)?;
    link.write(&frame)?;
    drop(frame);
    let result = link.reply(CREATE_TIMEOUT)?;
    let (sid, session) = session_from_view(&result).ok_or_else(|| NO_ANSWER.to_owned())?;
    self.assign(machine, &sid, session)
  }

  pub fn kill(&self, machine: &str, token: &str, force: bool) -> Result<(), String> {
    let name = self.link_name(machine)?;
    let (sid, _) = self.resolve(machine, token)?;
    let link = self.op_link(&name)?;
    link.send(&json!({"op": "kill", "session": sid, "force": force}))?;
    link.reply(OP_TIMEOUT).map(drop)
  }

  pub fn attach(&self, label: &str, machine: &str, token: &str, cols: u32, rows: u32, sink: impl Fn(TermFrame) -> bool + Send + Sync + 'static) -> Result<ShellAttach, String> {
    let name = self.link_name(machine)?;
    let (sid, mut session) = self.resolve(machine, token)?;
    session.id = token.to_owned();
    let generation = self.inner.closes.load(Ordering::SeqCst);
    let (cols, rows) = clamp_size(cols, rows);
    let link = Link::open(&*self.spawn, &self.inner.attach_slots, &name, &Self::link_args(&name), &format!("Too many remote terminals are open (limit {MAX_ATTACHES})"))?;
    link.send(&json!({"op": "attach", "session": sid, "cols": cols, "rows": rows}))?;
    let first = link.next(ATTACH_TIMEOUT)?;
    if first.get("err").is_some() {
      return Err(reply_value(&name, first).err().unwrap_or_else(|| NO_ANSWER.to_owned()));
    }
    let link = Arc::new(link);
    let shared = Arc::new(Shared::new_with_viewport(sink, cols, rows));
    let handle = new_handle()?;
    {
      let mut attaches = lock(&self.inner.attaches);
      if self.inner.closes.load(Ordering::SeqCst) != generation {
        drop(attaches);
        link.kill();
        return Err("detached".to_owned());
      }
      attaches.insert(handle.clone(), Attached { label: label.to_owned(), link: link.clone(), shared: shared.clone() });
    }
    let (me, id, pump_link, pump_shared, sid_owned, link_name) = (self.clone(), handle.clone(), link.clone(), shared, sid, name);
    let spawned = std::thread::Builder::new().name("remote-shell".into()).spawn(move || {
      let mut first = Some(first);
      let next = || -> io::Result<Option<ServerMsg>> {
        loop {
          let v = match first.take() {
            Some(v) => v,
            None => match lock(&pump_link.rx).recv() {
              Ok(Msg::Frame(v)) => v,
              _ => return Ok(Some(ServerMsg::Closed { reason: "connection closed".to_owned() })),
            },
          };
          if v.get("err").is_some() {
            let reason = reply_value(&link_name, v).err().unwrap_or_default();
            return Ok(Some(ServerMsg::Closed { reason }));
          }
          if let Ok(msg) = serde_json::from_value::<ServerMsg>(v) {
            return Ok(Some(msg));
          }
        }
      };
      run_attach_with(next, &sid_owned, &pump_shared);
      let mut attaches = lock(&me.inner.attaches);
      if attaches.get(&id).is_some_and(|a| Arc::ptr_eq(&a.link, &pump_link)) {
        attaches.remove(&id);
      }
      drop(attaches);
      pump_link.kill();
    });
    if spawned.is_err() {
      self.detach(label, &handle);
      return Err("could not start terminal".to_owned());
    }
    Ok(ShellAttach { handle, session })
  }

  pub fn owns(&self, handle: &str) -> bool {
    lock(&self.inner.attaches).contains_key(handle)
  }

  fn term(&self, label: &str, handle: &str) -> Result<(Arc<Link>, Arc<Shared>), String> {
    lock(&self.inner.attaches).get(handle).filter(|a| a.label == label).map(|a| (a.link.clone(), a.shared.clone())).ok_or_else(|| CLOSED.to_owned())
  }

  pub fn input(&self, label: &str, handle: &str, data: &str) -> Result<(), String> {
    if data.len() > MAX_INPUT {
      return Err("input too large".to_owned());
    }
    let (link, _) = self.term(label, handle)?;
    let mut rest = data;
    while !rest.is_empty() {
      let mut end = rest.len().min(MAX_LINK_INPUT);
      while !rest.is_char_boundary(end) {
        end -= 1;
      }
      link.send(&json!({"type": "input", "text": &rest[..end]}))?;
      rest = &rest[end..];
    }
    Ok(())
  }

  pub fn resize(&self, label: &str, handle: &str, cols: u32, rows: u32) -> Result<(), String> {
    let (link, shared) = self.term(label, handle)?;
    let (cols, rows) = clamp_size(cols, rows);
    shared.set_viewport(cols, rows);
    link.send(&json!({"type": "resize", "cols": cols, "rows": rows}))
  }

  pub fn scroll(&self, label: &str, handle: &str, offset: u32) -> Result<(), String> {
    let (link, _) = self.term(label, handle)?;
    link.send(&json!({"type": "scroll", "offset": offset.min(MAX_SCROLL)}))
  }

  pub fn ack(&self, label: &str, handle: &str, seq: u64) -> Result<(), String> {
    self.term(label, handle)?.1.ack(seq);
    Ok(())
  }

  pub fn detach(&self, label: &str, handle: &str) {
    let mut attaches = lock(&self.inner.attaches);
    if attaches.get(handle).is_some_and(|a| a.label == label) {
      if let Some(a) = attaches.remove(handle) {
        drop(attaches);
        a.shared.stopped.store(true, Ordering::SeqCst);
        a.link.kill();
      }
    }
  }

  fn drain(&self, keep: impl Fn(&Attached) -> bool) {
    let mut attaches = lock(&self.inner.attaches);
    let ids: Vec<String> = attaches.iter().filter(|(_, a)| !keep(a)).map(|(h, _)| h.clone()).collect();
    let gone: Vec<Attached> = ids.iter().filter_map(|h| attaches.remove(h)).collect();
    drop(attaches);
    for a in gone {
      a.shared.stopped.store(true, Ordering::SeqCst);
      a.link.kill();
    }
  }

  pub fn window_destroyed(&self, label: &str) {
    self.inner.closes.fetch_add(1, Ordering::SeqCst);
    self.drain(|a| a.label != label);
  }

  pub fn shutdown(&self) {
    self.inner.closes.fetch_add(1, Ordering::SeqCst);
    self.drain(|_| false);
  }
}

#[cfg(all(test, unix))]
mod tests {
  use super::*;
  use std::collections::VecDeque;
  use std::os::unix::net::UnixStream;
  use std::sync::atomic::AtomicBool;

  type Handler = Box<dyn FnOnce(UnixStream) + Send>;

  #[derive(Default)]
  struct Fake {
    handlers: Mutex<VecDeque<Handler>>,
    argv: Mutex<Vec<Vec<String>>>,
    killed: Mutex<Vec<Arc<AtomicBool>>>,
    stderr: Mutex<Option<String>>,
  }

  struct FakeKiller(UnixStream, Arc<AtomicBool>);

  impl Killer for FakeKiller {
    fn kill(&self) {
      self.1.store(true, Ordering::SeqCst);
      let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
  }

  impl Fake {
    fn push(&self, h: impl FnOnce(UnixStream) + Send + 'static) {
      self.handlers.lock().unwrap().push_back(Box::new(h));
    }
  }

  impl Spawn for Fake {
    fn spawn(&self, args: &[String]) -> Result<Child, String> {
      self.argv.lock().unwrap().push(args.to_vec());
      let handler = self.handlers.lock().unwrap().pop_front().ok_or("no handler")?;
      let (a, b) = UnixStream::pair().unwrap();
      std::thread::spawn(move || handler(b));
      let flag = Arc::new(AtomicBool::new(false));
      self.killed.lock().unwrap().push(flag.clone());
      let stderr = self.stderr.lock().unwrap().clone().map(|t| Box::new(io::Cursor::new(t.into_bytes())) as Box<dyn Read + Send>);
      Ok(Child { stdin: Box::new(a.try_clone().unwrap()), stdout: Box::new(a.try_clone().unwrap()), stderr, killer: Arc::new(FakeKiller(a, flag)) })
    }
  }

  struct FakeCli {
    names: Vec<&'static str>,
    tests: HashMap<&'static str, Value>,
  }

  impl LinkCli for FakeCli {
    fn run(&self, args: &[&str], _: Option<&str>, _: Duration) -> Result<String, CliError> {
      match args {
        ["link", "list", "--json"] => Ok(json!({"ok": true, "data": {"followers": self.names.iter().map(|n| json!({"name": n})).collect::<Vec<_>>()}}).to_string()),
        ["link", "test", n, "--json"] => match self.tests.get(n) {
          Some(d) => Ok(json!({"ok": true, "data": d}).to_string()),
          None => Ok(json!({"ok": false, "error": {"code": "link", "message": "down"}}).to_string()),
        },
        _ => Err(CliError::Failed("bad args".into())),
      }
    }
  }

  fn cli(names: &[&'static str]) -> Arc<FakeCli> {
    Arc::new(FakeCli { names: names.to_vec(), tests: HashMap::new() })
  }

  fn read(s: &mut UnixStream) -> Value {
    serde_json::from_slice(&read_frame(s).unwrap().unwrap()).unwrap()
  }

  fn put(s: &mut UnixStream, v: Value) {
    let _ = s.write_all(&framed(&serde_json::to_vec(&v).unwrap()));
  }

  const SID: &str = "s_abcdefghij";

  fn view(id: &str, created: u64) -> Value {
    json!({"id": id, "name": "sh", "kind": "shell", "cwd": "/tmp", "state": {"kind": "working", "since_ms": 1, "detail": null, "exit_code": null}, "created_ms": created, "cols": 80, "rows": 24})
  }

  fn screen() -> Value {
    json!({"type": "screen", "session": SID, "full": true,
      "snapshot": {"r": 2, "c": 80, "l": [[{"a": {"f": null, "b": null, "x": 0}, "t": "hello"}], []], "cu": [0, 1], "m": {"ac": false, "bp": false, "alt": false, "hc": false}, "so": 0, "sm": 0},
      "lines": [], "cursor": [0, 1], "modes": {"ac": false, "bp": false, "alt": false, "hc": false}, "scroll_offset": 0, "scroll_max": 0})
  }

  fn remote(fake: &Arc<Fake>, names: &[&'static str]) -> RemoteShells {
    RemoteShells::new(fake.clone(), cli(names))
  }

  fn wait_for(mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !done() {
      assert!(Instant::now() < end, "timed out");
      std::thread::sleep(Duration::from_millis(10));
    }
  }

  fn listed(fake: &Arc<Fake>, ids: &'static [&'static str]) {
    fake.push(move |mut s| {
      read(&mut s);
      put(&mut s, json!({"ok": {"shells": ids.iter().enumerate().map(|(i, id)| view(id, i as u64)).collect::<Vec<_>>()}}));
    });
  }

  #[test]
  fn machine_ids_must_be_known_link_names() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box"]);
    assert_eq!(r.link_name("link:box").unwrap(), "box");
    for bad in ["link:other", "link:", "link:-x", "link:a b", "link:a/b", "box", "local", &format!("link:{}", "a".repeat(65))] {
      assert_eq!(r.link_name(bad).unwrap_err(), "Unknown machine", "{bad}");
    }
    assert!(fake.argv.lock().unwrap().is_empty());
  }

  #[test]
  fn list_assigns_tokens_per_machine_and_rejects_cross_machine_use() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box", "lab"]);
    listed(&fake, &[SID]);
    let sessions = r.list("link:box").unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id.len(), 32);
    assert_ne!(sessions[0].id, SID);
    assert_eq!(fake.argv.lock().unwrap()[0], ["link", "shell", "box", "--stdio"]);
    assert_eq!(r.attach("terminal", "link:lab", &sessions[0].id, 80, 24, |_| true).unwrap_err(), "session not found");
    assert_eq!(r.kill("link:lab", &sessions[0].id, false).unwrap_err(), "session not found");
    assert_eq!(r.attach("terminal", "link:box", SID, 80, 24, |_| true).unwrap_err(), "session not found");
    listed(&fake, &[]);
    r.list("link:box").unwrap();
    assert_eq!(r.resolve("link:box", &sessions[0].id).unwrap_err(), "session not found");
  }

  #[test]
  fn create_sends_the_pin_only_on_stdin_and_maps_errors() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box"]);
    let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    let s2 = seen.clone();
    fake.push(move |mut s| {
      s2.lock().unwrap().push(read(&mut s));
      put(&mut s, view(SID, 5).as_object().map(|_| json!({"ok": view(SID, 5)})).unwrap());
    });
    let p = RemoteCreate { cwd: "/tmp", command: None, name: Some("x"), size: (80, 24), pin: Zeroizing::new("hunter22".into()) };
    let made = r.create("link:box", &p).unwrap();
    assert_eq!(made.id.len(), 32);
    let frame = seen.lock().unwrap()[0].clone();
    assert_eq!(frame["pin"], "hunter22");
    assert_eq!(frame["op"], "create");
    assert!(fake.argv.lock().unwrap().iter().flatten().all(|a| !a.contains("hunter22")));
    assert!(fake.killed.lock().unwrap()[0].load(Ordering::SeqCst));
    for (code, msg, expect) in [
      ("pin_locked", "x", "Too many wrong PINs. box has locked remote shells for now."),
      ("pin_required", "the follower PIN is needed to open a shell", "Enter the PIN of box."),
      ("pin_required", "no PIN is set on this follower", "Set a PIN on box first (tmgr link pin set)."),
      ("pin_invalid", "wrong follower PIN (3 tries left)", "Wrong PIN for box."),
      ("shell_disabled", "x", "Remote shells are off on box. On box, run: tmgr link scope <leader> --allow-shell"),
      ("shell_unsupported", "x", "Update tmgr on box to use remote shells."),
      ("link_error", "x", "Can't reach box right now."),
    ] {
      fake.push(move |mut s| {
        read(&mut s);
        put(&mut s, json!({"err": {"code": code, "message": msg}}));
      });
      let err = r.create("link:box", &p).unwrap_err();
      assert_eq!(err, expect);
      assert!(!err.contains("hunter22"));
    }
    let bad = RemoteCreate { pin: Zeroizing::new(String::new()), ..RemoteCreate { cwd: "/tmp", command: None, name: None, size: (1, 1), pin: Zeroizing::new(String::new()) } };
    assert_eq!(r.create("link:box", &bad).unwrap_err(), "Enter the PIN of box.");
    let rel = RemoteCreate { cwd: "rel", command: None, name: None, size: (1, 1), pin: Zeroizing::new("1234".into()) };
    assert!(r.create("link:box", &rel).unwrap_err().contains("absolute"));
    let ctl = RemoteCreate { cwd: "/tmp", command: Some("a\nb"), name: None, size: (1, 1), pin: Zeroizing::new("1234".into()) };
    assert!(r.create("link:box", &ctl).unwrap_err().contains("control"));
  }

  #[test]
  fn attach_streams_frames_and_detach_kills_the_child() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box"]);
    listed(&fake, &[SID]);
    let token = r.list("link:box").unwrap()[0].id.clone();
    let got = Arc::new(Mutex::new(Vec::<TermFrame>::new()));
    let g2 = got.clone();
    let inputs = Arc::new(Mutex::new(Vec::<Value>::new()));
    let i2 = inputs.clone();
    fake.push(move |mut s| {
      let first = read(&mut s);
      assert_eq!(first["op"], "attach");
      put(&mut s, screen());
      while let Ok(Some(b)) = read_frame(&mut s) {
        i2.lock().unwrap().push(serde_json::from_slice(&b).unwrap());
      }
    });
    let a = r.attach("terminal", "link:box", &token, 80, 24, move |f| {
      g2.lock().unwrap().push(f);
      true
    })
    .unwrap();
    assert_eq!(a.session.id, token);
    assert!(r.owns(&a.handle));
    wait_for(|| got.lock().unwrap().iter().any(|f| matches!(f, TermFrame::Data { .. })));
    r.ack("terminal", &a.handle, 1).unwrap();
    r.input("terminal", &a.handle, "ls\r").unwrap();
    assert_eq!(r.input("main", &a.handle, "x").unwrap_err(), "terminal closed");
    r.resize("terminal", &a.handle, 100, 30).unwrap();
    r.scroll("terminal", &a.handle, 3).unwrap();
    wait_for(|| inputs.lock().unwrap().len() >= 3);
    assert_eq!(inputs.lock().unwrap()[0], json!({"type": "input", "text": "ls\r"}));
    r.detach("main", &a.handle);
    assert!(r.owns(&a.handle));
    r.detach("terminal", &a.handle);
    assert!(!r.owns(&a.handle));
    assert!(fake.killed.lock().unwrap()[1].load(Ordering::SeqCst));
    assert_eq!(r.input("terminal", &a.handle, "x").unwrap_err(), "terminal closed");
  }

  #[test]
  fn destroying_the_window_kills_its_children() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box"]);
    listed(&fake, &[SID]);
    let token = r.list("link:box").unwrap()[0].id.clone();
    fake.push(|mut s| {
      read(&mut s);
      put(&mut s, screen());
      let _ = read_frame(&mut s);
    });
    let a = r.attach("terminal", "link:box", &token, 80, 24, |_| true).unwrap();
    r.window_destroyed("terminal");
    assert!(!r.owns(&a.handle));
    assert!(fake.killed.lock().unwrap()[1].load(Ordering::SeqCst));
  }

  #[test]
  fn an_attach_denied_by_the_follower_returns_the_mapped_error() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box"]);
    listed(&fake, &[SID]);
    let token = r.list("link:box").unwrap()[0].id.clone();
    fake.push(|mut s| {
      read(&mut s);
      put(&mut s, json!({"err": {"code": "shell_disabled", "message": "off"}}));
    });
    let err = r.attach("terminal", "link:box", &token, 80, 24, |_| true).unwrap_err();
    assert!(err.starts_with("Remote shells are off on box."));
  }

  #[test]
  fn slots_cap_concurrent_children() {
    let s = Slots::new(2);
    let a = s.take().unwrap();
    let _b = s.take().unwrap();
    assert!(s.take().is_none());
    drop(a);
    assert!(s.take().is_some());
  }

  #[test]
  fn machines_report_the_reason_each_follower_is_disabled() {
    let fake = Arc::new(Fake::default());
    fake.push(|_| {});
    let mut tests = HashMap::new();
    tests.insert("ok", json!({"shell_allowed": true, "shell_supported": true}));
    tests.insert("old", json!({"shell_allowed": true, "shell_supported": false}));
    tests.insert("off", json!({"shell_allowed": false, "shell_supported": true}));
    let cli = Arc::new(FakeCli { names: vec!["ok", "old", "off", "gone"], tests });
    let r = RemoteShells::new(fake.clone(), cli);
    let list = r.machines();
    assert_eq!(list[0], local_machine());
    let by = |n: &str| list.iter().find(|m| m.name == n).unwrap().clone();
    assert!(by("ok").enabled && by("ok").reason.is_none());
    assert_eq!(by("old").reason.as_deref(), Some("Update tmgr on old to use remote shells."));
    assert_eq!(by("off").reason.as_deref(), Some("Remote shells are off on off. On off, run: tmgr link scope <leader> --allow-shell"));
    assert_eq!(by("gone").reason.as_deref(), Some("Can't reach gone right now."));
    assert!(!by("gone").enabled);
    assert_eq!(r.machines(), list);
  }

  #[test]
  fn an_old_local_cli_disables_every_follower_without_probing_them() {
    let fake = Arc::new(Fake::default());
    fake.push(|_| {});
    *fake.stderr.lock().unwrap() = Some("error: unrecognized subcommand 'shell'\n".into());
    let r = remote(&fake, &["box"]);
    let list = r.machines();
    assert_eq!(list.len(), 2);
    assert!(!list[1].enabled);
    assert_eq!(list[1].reason.as_deref(), Some(OLD_CLI));
  }

  #[test]
  fn shell_calls_on_an_old_cli_return_the_update_message_not_stderr() {
    let fake = Arc::new(Fake::default());
    *fake.stderr.lock().unwrap() = Some("error: unrecognized subcommand 'shell'\n".into());
    let r = remote(&fake, &["box"]);
    fake.push(|_| {});
    assert_eq!(r.list("link:box").unwrap_err(), OLD_CLI);
  }
}

#[cfg(all(test, unix))]
mod stub_tests {
  use super::*;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;

  const SID: &str = "s_abcdefghij";

  fn view() -> Value {
    json!({"id": SID, "name": "sh", "kind": "shell", "cwd": "/tmp", "state": {"kind": "working", "since_ms": 1, "detail": null, "exit_code": null}, "created_ms": 1, "cols": 80, "rows": 24})
  }

  fn screen() -> Value {
    json!({"type": "screen", "session": SID, "full": true,
      "snapshot": {"r": 2, "c": 80, "l": [[{"a": {"f": null, "b": null, "x": 0}, "t": "hello"}], []], "cu": [0, 1], "m": {"ac": false, "bp": false, "alt": false, "hc": false}, "so": 0, "sm": 0},
      "lines": [], "cursor": [0, 1], "modes": {"ac": false, "bp": false, "alt": false, "hc": false}, "scroll_offset": 0, "scroll_max": 0})
  }

  fn out(dir: &Path, n: usize, frames: &[Value], hold: bool) {
    let mut bytes = Vec::new();
    for f in frames {
      bytes.extend(framed(&serde_json::to_vec(f).unwrap()));
    }
    std::fs::write(dir.join(format!("out_{n}.bin")), bytes).unwrap();
    if hold {
      std::fs::write(dir.join(format!("hold_{n}")), "").unwrap();
    }
  }

  fn stub(dir: &Path, old: bool) -> PathBuf {
    let d = dir.display();
    let body = if old {
      format!("if [ \"$2\" = list ]; then cat \"{d}/list.json\"; exit 0; fi\necho \"error: unrecognized subcommand 'shell'\" >&2\nexit 2\n")
    } else {
      format!(
        r#"echo "$@" >> "{d}/argv.txt"
case "$2" in
list) cat "{d}/list.json" ;;
test) cat "{d}/test.json" ;;
shell)
  if [ "$3" = "--help" ]; then echo usage; exit 0; fi
  n=$(( $(cat "{d}/n" 2>/dev/null || echo 0) + 1 ))
  echo $n > "{d}/n"
  echo $$ >> "{d}/pids"
  cat "{d}/out_$n.bin"
  if [ -e "{d}/hold_$n" ]; then cat > /dev/null; fi
  ;;
esac
"#
      )
    };
    let path = dir.join("tmgr");
    std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
  }

  fn real(dir: &Path, old: bool) -> RemoteShells {
    let spawn = ProcSpawn::with_cli(stub(dir, old));
    RemoteShells::new(Arc::new(spawn.clone()), Arc::new(ProbeCli { spawn }))
  }

  fn setup(dir: &Path) {
    std::fs::write(dir.join("list.json"), json!({"ok": true, "data": {"followers": [{"name": "box"}]}}).to_string()).unwrap();
    std::fs::write(dir.join("test.json"), json!({"ok": true, "data": {"shell_allowed": true, "shell_supported": true}}).to_string()).unwrap();
  }

  fn wait_for(mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
      assert!(Instant::now() < end, "timed out");
      std::thread::sleep(Duration::from_millis(20));
    }
  }

  fn argv(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("argv.txt")).unwrap_or_default().lines().map(str::to_owned).collect()
  }

  fn pids(dir: &Path) -> Vec<i32> {
    std::fs::read_to_string(dir.join("pids")).unwrap_or_default().lines().filter_map(|l| l.trim().parse().ok()).collect()
  }

  fn gone(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == -1 }
  }

  #[test]
  fn the_production_spawn_path_runs_list_create_attach_detach_and_kill() {
    let dir = tempfile::tempdir().unwrap();
    setup(dir.path());
    out(dir.path(), 1, &[json!({"ok": {"shells": [view()]}})], false);
    out(dir.path(), 2, &[json!({"ok": view()})], false);
    out(dir.path(), 3, &[screen()], true);
    out(dir.path(), 4, &[json!({"ok": {}})], false);
    let r = real(dir.path(), false);
    let machines = r.machines();
    assert!(machines[1].enabled);
    let sessions = r.list("link:box").unwrap();
    assert_eq!(sessions.len(), 1);
    let p = RemoteCreate { cwd: "/tmp", command: None, name: None, size: (80, 24), pin: Zeroizing::new("hunter22".into()) };
    let made = r.create("link:box", &p).unwrap();
    assert_eq!(made.id, sessions[0].id);
    let frames = Arc::new(Mutex::new(Vec::<TermFrame>::new()));
    let f2 = frames.clone();
    let a = r
      .attach("terminal", "link:box", &made.id, 80, 24, move |f| {
        f2.lock().unwrap().push(f);
        true
      })
      .unwrap();
    wait_for(|| frames.lock().unwrap().iter().any(|f| matches!(f, TermFrame::Data { .. })));
    r.detach("terminal", &a.handle);
    r.kill("link:box", &made.id, true).unwrap();
    let lines = argv(dir.path());
    assert_eq!(
      lines,
      ["link list --json", "link shell --help", "link test box --json", "link shell box --stdio", "link shell box --stdio", "link shell box --stdio", "link shell box --stdio"]
    );
    assert!(lines.iter().all(|l| !l.contains("hunter22")));
    let ids = pids(dir.path());
    assert_eq!(ids.len(), 4);
    wait_for(|| ids.iter().all(|p| gone(*p)));
  }

  #[test]
  fn a_follower_that_denies_shells_returns_the_mapped_error_without_hanging() {
    let dir = tempfile::tempdir().unwrap();
    setup(dir.path());
    out(dir.path(), 1, &[json!({"ok": {"shells": [view()]}})], false);
    out(dir.path(), 2, &[json!({"err": {"code": "shell_disabled", "message": "off"}})], false);
    let r = real(dir.path(), false);
    let token = r.list("link:box").unwrap()[0].id.clone();
    let started = Instant::now();
    let err = r.attach("terminal", "link:box", &token, 80, 24, |_| true).unwrap_err();
    assert_eq!(err, "Remote shells are off on box. On box, run: tmgr link scope <leader> --allow-shell");
    assert!(started.elapsed() < Duration::from_secs(10));
  }

  #[test]
  fn a_stub_that_dies_mid_stream_closes_the_sink_and_leaves_no_zombie() {
    let dir = tempfile::tempdir().unwrap();
    setup(dir.path());
    out(dir.path(), 1, &[json!({"ok": {"shells": [view()]}})], false);
    out(dir.path(), 2, &[screen()], false);
    let r = real(dir.path(), false);
    let token = r.list("link:box").unwrap()[0].id.clone();
    let frames = Arc::new(Mutex::new(Vec::<TermFrame>::new()));
    let f2 = frames.clone();
    let a = r
      .attach("terminal", "link:box", &token, 80, 24, move |f| {
        f2.lock().unwrap().push(f);
        true
      })
      .unwrap();
    wait_for(|| frames.lock().unwrap().iter().any(|f| matches!(f, TermFrame::Closed { .. })));
    assert!(frames.lock().unwrap().iter().any(|f| matches!(f, TermFrame::Data { .. })));
    wait_for(|| !r.owns(&a.handle));
    let ids = pids(dir.path());
    wait_for(|| ids.iter().all(|p| gone(*p)));
  }

  #[test]
  fn an_old_cli_stub_gives_the_update_message_and_disables_followers() {
    let dir = tempfile::tempdir().unwrap();
    setup(dir.path());
    let r = real(dir.path(), true);
    assert_eq!(r.list("link:box").unwrap_err(), OLD_CLI);
    let m = r.machines();
    assert!(!m[1].enabled);
    assert_eq!(m[1].reason.as_deref(), Some(OLD_CLI));
  }
}
