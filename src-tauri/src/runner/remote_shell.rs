use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tmgr_ipc::api::{limits, ServerMsg, ShellState, State};
use zeroize::Zeroizing;

use super::api::{state_from_ipc, Detail, StateKind};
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
const TEST_TIMEOUT: Duration = Duration::from_secs(25);
const OP_WAIT: Duration = Duration::from_secs(10);
const ATTACH_WAIT: Duration = Duration::from_secs(2);
const CACHE_TTL: Duration = Duration::from_secs(15);
const OP_TIMEOUT: Duration = Duration::from_secs(30);
const CREATE_TIMEOUT: Duration = Duration::from_secs(45);
const ATTACH_TIMEOUT: Duration = Duration::from_secs(40);
const EXIT_GRACE: Duration = Duration::from_millis(1500);
const REAP_TOTAL: Duration = Duration::from_millis(2500);
const REPROBE_EVERY: Duration = Duration::from_secs(5);
const WRITE_QUEUE: usize = 256;
pub const MAX_ATTACHES_PER_FOLLOWER: usize = 3;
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

fn busy_now_msg(name: &str) -> String {
  format!("{name} is busy right now. Try again in a moment.")
}

fn busy_msg(name: &str) -> String {
  format!("{name} is busy. Close a terminal on it and try again.")
}

fn too_many_msg(name: &str) -> String {
  format!("Too many terminals open on {name}. Close one and try again.")
}

fn is_busy(text: &str) -> bool {
  text.to_lowercase().contains("refused: busy")
}

fn tries_left(message: &str) -> Option<u32> {
  let end = message.find(" tries left)").or_else(|| message.find(" try left)"))?;
  let head = &message[..end];
  let digits: String = head.chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
  if digits.is_empty() || digits.len() > 3 || !head[..head.len() - digits.len()].ends_with('(') {
    return None;
  }
  digits.parse().ok()
}

fn disabled_command(leader: Option<&str>) -> Option<String> {
  let who = leader.filter(|s| valid_link_name(s))?;
  Some(format!("tmgr link scope {who} --allow-shell"))
}

fn disabled_msg(name: &str, leader: Option<&str>) -> String {
  let cmd = disabled_command(leader).unwrap_or_else(|| "tmgr link scope <leader> --allow-shell".to_owned());
  format!("Remote shells are off on {name}. On {name}, run: {cmd}")
}

fn leader_from_disabled_message(message: &str) -> Option<&str> {
  let (_, rest) = message.split_once("tmgr link scope ")?;
  let (candidate, _) = rest.split_once(" --allow-shell")?;
  valid_link_name(candidate).then_some(candidate)
}

pub fn friendly(name: &str, code: &str, message: &str) -> String {
  match code {
    "pin_required" if message.contains("no PIN is set") => format!("Set a PIN on {name} first (tmgr link pin set)."),
    "pin_required" => format!("Enter the PIN of {name}."),
    "pin_unset" => format!("Set a PIN on {name} first (tmgr link pin set)."),
    "pin_invalid" => match tries_left(message) {
      Some(1) => format!("Wrong PIN for {name} (1 try left)."),
      Some(n) => format!("Wrong PIN for {name} ({n} tries left)."),
      None => format!("Wrong PIN for {name}."),
    },
    "pin_locked" => format!("Too many wrong PINs. {name} has locked remote shells for now."),
    "shell_disabled" => disabled_msg(name, leader_from_disabled_message(message)),
    "shell_unsupported" => unsupported_msg(name),
    "link_error" if is_busy(message) => busy_msg(name),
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
  fn wait(&self, timeout: Duration) -> bool;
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
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    for key in ["HOME", "PATH"] {
      if let Some(v) = std::env::var_os(key) {
        cmd.env(key, v);
      }
    }
    Some(cmd)
  }
}

struct ProcKiller(Mutex<std::process::Child>, AtomicBool);

#[cfg(unix)]
fn exited_unreaped(pid: u32) -> bool {
  let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
  let r = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) };
  #[cfg(any(target_os = "linux", target_os = "android"))]
  let who = unsafe { info.si_pid() };
  #[cfg(not(any(target_os = "linux", target_os = "android")))]
  let who = info.si_pid;
  r == 0 && who != 0
}

impl ProcKiller {
  fn new(child: std::process::Child) -> ProcKiller {
    ProcKiller(Mutex::new(child), AtomicBool::new(false))
  }

  #[cfg_attr(not(unix), allow(unused_variables))]
  fn kill_group(&self, c: &std::process::Child) {
    #[cfg(unix)]
    if !self.1.load(Ordering::SeqCst) {
      if let Ok(pgid) = i32::try_from(c.id()) {
        unsafe {
          libc::kill(-pgid, libc::SIGKILL);
        }
      }
    }
  }
}

impl Killer for ProcKiller {
  fn kill(&self) {
    let mut c = lock(&self.0);
    self.kill_group(&c);
    let _ = c.kill();
    let _ = c.wait();
    self.1.store(true, Ordering::SeqCst);
  }

  fn wait(&self, timeout: Duration) -> bool {
    let end = Instant::now() + timeout;
    loop {
      {
        let mut c = lock(&self.0);
        if self.1.load(Ordering::SeqCst) {
          return true;
        }
        #[cfg(unix)]
        let exited = exited_unreaped(c.id()) && {
          self.kill_group(&c);
          !matches!(c.try_wait(), Ok(None))
        };
        #[cfg(not(unix))]
        let exited = !matches!(c.try_wait(), Ok(None));
        if exited {
          self.1.store(true, Ordering::SeqCst);
          return true;
        }
      }
      if Instant::now() >= end {
        return false;
      }
      std::thread::sleep(Duration::from_millis(10));
    }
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
      killer: Arc::new(ProcKiller::new(child)),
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

  fn take_within(self: &Arc<Self>, wait: Duration) -> Option<Permit> {
    let end = Instant::now() + wait;
    loop {
      if let Some(p) = self.take() {
        return Some(p);
      }
      if Instant::now() >= end {
        return None;
      }
      std::thread::sleep(Duration::from_millis(10));
    }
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
  tx: Mutex<Option<mpsc::SyncSender<Zeroizing<Vec<u8>>>>>,
  rx: Mutex<mpsc::Receiver<Msg>>,
  killer: Arc<dyn Killer>,
  stderr: Arc<Mutex<Vec<u8>>>,
  stderr_done: Mutex<mpsc::Receiver<()>>,
  _permits: Vec<Permit>,
}

impl Link {
  fn open(spawn: &dyn Spawn, limits: &[(&Arc<Slots>, Duration, String)], name: &str, args: &[String]) -> Result<Link, String> {
    let mut permits = Vec::with_capacity(limits.len());
    for (slots, wait, full) in limits {
      permits.push(slots.take_within(*wait).ok_or_else(|| full.clone())?);
    }
    let child = spawn.spawn(args)?;
    let (wtx, wrx) = mpsc::sync_channel::<Zeroizing<Vec<u8>>>(WRITE_QUEUE);
    let mut stdin = child.stdin;
    std::thread::spawn(move || {
      while let Ok(buf) = wrx.recv() {
        if stdin.write_all(&buf).and_then(|_| stdin.flush()).is_err() {
          return;
        }
      }
    });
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
    Ok(Link { name: name.to_owned(), tx: Mutex::new(Some(wtx)), rx: Mutex::new(rx), killer: child.killer, stderr, stderr_done: Mutex::new(done_rx), _permits: permits })
  }

  fn shut(&self) {
    drop(lock(&self.tx).take());
    if !self.killer.wait(EXIT_GRACE) {
      self.killer.kill();
    }
  }

  fn ended(&self) -> String {
    let _ = lock(&self.stderr_done).recv_timeout(Duration::from_secs(1));
    let text = String::from_utf8_lossy(&lock(&self.stderr)).to_lowercase();
    if text.contains("unrecognized subcommand") {
      OLD_CLI.to_owned()
    } else if is_busy(&text) {
      busy_msg(&self.name)
    } else {
      NO_ANSWER.to_owned()
    }
  }

  fn write(&self, bytes: Zeroizing<Vec<u8>>) -> Result<(), String> {
    let sent = match lock(&self.tx).as_ref() {
      Some(tx) => tx.try_send(bytes),
      None => return Err(CLOSED.to_owned()),
    };
    sent.map_err(|e| match e {
      mpsc::TrySendError::Full(_) => format!("{} is not keeping up; input dropped.", self.name),
      mpsc::TrySendError::Disconnected(_) => match self.ended() {
        end if end == OLD_CLI || end.ends_with("Close a terminal on it and try again.") => end,
        _ => unreachable_msg(&self.name),
      },
    })
  }

  fn send(&self, v: &Value) -> Result<(), String> {
    self.write(Zeroizing::new(framed(&serde_json::to_vec(v).map_err(|e| e.to_string())?)))
  }

  fn next(&self, timeout: Duration) -> Result<Value, String> {
    let got = lock(&self.rx).recv_timeout(timeout);
    match got {
      Ok(Msg::Frame(v)) => Ok(v),
      Ok(Msg::End) | Err(mpsc::RecvTimeoutError::Disconnected) => Err(self.ended()),
      Err(mpsc::RecvTimeoutError::Timeout) => {
        self.shut();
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
    self.shut();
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
  #[serde(skip_serializing_if = "Option::is_none")]
  pub command: Option<String>,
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

struct PerFollower {
  attach: Arc<Slots>,
  op: Arc<Slots>,
}

struct Inner {
  followers: Mutex<HashMap<String, Arc<PerFollower>>>,
  probing: Mutex<()>,
  reprobed: Mutex<Option<Instant>>,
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
  op_wait: Duration,
  attach_wait: Duration,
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
  let (reason, command) = match probe {
    None => (Some(unreachable_msg(name)), None),
    Some(d) if d.get("shell_supported").and_then(Value::as_bool) != Some(true) => (Some(unsupported_msg(name)), None),
    Some(d) if d.get("shell_allowed").and_then(Value::as_bool) != Some(true) => {
      let leader = d.get("leader_name").and_then(Value::as_str);
      (Some(disabled_msg(name, leader)), disabled_command(leader))
    }
    Some(_) => (None, None),
  };
  ShellMachine { id: format!("link:{name}"), name: name.to_owned(), local: false, enabled: reason.is_none(), reason, command }
}

fn local_machine() -> ShellMachine {
  ShellMachine { id: "local".to_owned(), name: "This Mac".to_owned(), local: true, enabled: true, reason: None, command: None }
}

impl RemoteShells {
  pub fn system() -> RemoteShells {
    RemoteShells::new(Arc::new(ProcSpawn::default()), Arc::new(ProbeCli::default()))
  }

  pub fn new(spawn: Arc<dyn Spawn>, cli: Arc<dyn LinkCli>) -> RemoteShells {
    RemoteShells {
      spawn,
      cli,
      op_wait: OP_WAIT,
      attach_wait: ATTACH_WAIT,
      inner: Arc::new(Inner {
        followers: Mutex::new(HashMap::new()),
        probing: Mutex::new(()),
        reprobed: Mutex::new(None),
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

  #[cfg(test)]
  fn with_waits(mut self, op: Duration, attach: Duration) -> RemoteShells {
    self.op_wait = op;
    self.attach_wait = attach;
    self
  }

  fn link_args(name: &str) -> Vec<String> {
    ["link", "shell", name, "--stdio"].iter().map(|s| (*s).to_owned()).collect()
  }

  fn follower(&self, name: &str) -> Arc<PerFollower> {
    lock(&self.inner.followers)
      .entry(name.to_owned())
      .or_insert_with(|| Arc::new(PerFollower { attach: Slots::new(MAX_ATTACHES_PER_FOLLOWER), op: Slots::new(1) }))
      .clone()
  }

  fn op_link(&self, name: &str) -> Result<Link, String> {
    let pf = self.follower(name);
    let limits = [
      (&pf.op, self.op_wait, busy_now_msg(name)),
      (&self.inner.op_slots, Duration::ZERO, "Too many remote requests are running. Try again in a moment.".to_owned()),
    ];
    Link::open(&*self.spawn, &limits, name, &Self::link_args(name))
  }

  fn probe_names(&self) -> Option<Vec<String>> {
    *lock(&self.inner.reprobed) = Some(Instant::now());
    let out = self.cli.run(&["link", "list", "--json"], None, PROBE_TIMEOUT).ok()?;
    let names = parse_names(&out)?;
    *lock(&self.inner.names) = Some((Instant::now(), names.clone()));
    Some(names)
  }

  fn known(&self, name: &str) -> bool {
    let cached = lock(&self.inner.names).clone();
    let listed = cached.as_ref().is_some_and(|(_, names)| names.iter().any(|n| n == name));
    if listed && cached.as_ref().is_some_and(|(at, _)| at.elapsed() < CACHE_TTL) {
      return true;
    }
    {
      let mut last = lock(&self.inner.reprobed);
      if last.is_some_and(|at| at.elapsed() < REPROBE_EVERY) {
        return listed;
      }
      *last = Some(Instant::now());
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
    let fresh = |inner: &Inner| lock(&inner.machines).as_ref().filter(|(at, _)| at.elapsed() < CACHE_TTL).map(|(_, l)| l.clone());
    if let Some(list) = fresh(&self.inner) {
      return list;
    }
    let _round = lock(&self.inner.probing);
    if let Some(list) = fresh(&self.inner) {
      return list;
    }
    let previous = lock(&self.inner.machines).as_ref().map(|(_, l)| l.clone()).unwrap_or_default();
    let mut out = vec![local_machine()];
    match self.probe_names() {
      None => {
        out.extend(previous.iter().filter(|m| !m.local).cloned());
      }
      Some(names) => {
      if self.cli_supports_shell() {
        let probed: Vec<ShellMachine> = std::thread::scope(|s| {
          let handles: Vec<_> = names
            .iter()
            .map(|n| {
              let previous = &previous;
              s.spawn(move || self.probe_machine(n, previous))
            })
            .collect();
          handles.into_iter().zip(&names).map(|(h, n)| h.join().unwrap_or_else(|_| machine_for(n, None))).collect()
        });
        out.extend(probed);
      } else {
        out.extend(names.iter().map(|n| ShellMachine { id: format!("link:{n}"), name: n.clone(), local: false, enabled: false, reason: Some(OLD_CLI.to_owned()), command: None }));
      }
      }
    }
    *lock(&self.inner.machines) = Some((Instant::now(), out.clone()));
    out
  }

  fn probe_machine(&self, name: &str, previous: &[ShellMachine]) -> ShellMachine {
    let kept = || previous.iter().find(|m| m.name == name).cloned().unwrap_or_else(|| machine_for(name, Some(json!({"shell_supported": true, "shell_allowed": true}))));
    let pf = self.follower(name);
    let Some(_permit) = pf.op.take() else { return kept() };
    let out = self.cli.run(&["link", "test", name, "--json"], None, TEST_TIMEOUT).ok();
    match out.as_deref().and_then(parse_test) {
      Some(data) => machine_for(name, Some(data)),
      None if out.as_deref().is_some_and(is_busy) => kept(),
      None => machine_for(name, None),
    }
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
    let parsed: Vec<(String, ShellSession)> = shells
      .iter()
      .take(limits::MAX_SHELLS)
      .filter_map(session_from_view)
      .filter(|(_, s)| s.state.kind != StateKind::Exited)
      .collect();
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
    link.write(frame)?;
    let result = link.reply(CREATE_TIMEOUT);
    drop(link);
    let result = result?;
    let (sid, session) = session_from_view(&result).ok_or_else(|| NO_ANSWER.to_owned())?;
    self.assign(machine, &sid, session)
  }

  pub fn kill(&self, machine: &str, token: &str, force: bool) -> Result<(), String> {
    let name = self.link_name(machine)?;
    let (sid, _) = self.resolve(machine, token)?;
    let link = self.op_link(&name)?;
    link.send(&json!({"op": "kill", "session": sid, "force": force}))?;
    match link.reply(OP_TIMEOUT) {
      Ok(_) => Ok(()),
      Err(e) if e.contains("not_running") || e.contains("session is not running") => Ok(()),
      Err(e) => Err(e),
    }
  }

  pub fn attach(&self, label: &str, machine: &str, token: &str, cols: u32, rows: u32, sink: impl Fn(TermFrame) -> bool + Send + Sync + 'static) -> Result<ShellAttach, String> {
    let name = self.link_name(machine)?;
    let (sid, mut session) = self.resolve(machine, token)?;
    session.id = token.to_owned();
    let generation = self.inner.closes.load(Ordering::SeqCst);
    let (cols, rows) = clamp_size(cols, rows);
    let pf = self.follower(&name);
    let limits = [
      (&pf.attach, self.attach_wait, too_many_msg(&name)),
      (&self.inner.attach_slots, Duration::ZERO, format!("Too many remote terminals are open (limit {MAX_ATTACHES})")),
    ];
    let link = Link::open(&*self.spawn, &limits, &name, &Self::link_args(&name))?;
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
        link.shut();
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
      pump_link.shut();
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
        a.link.shut();
      }
    }
  }

  fn drain(&self, keep: impl Fn(&Attached) -> bool, wait: Option<Duration>) {
    let mut attaches = lock(&self.inner.attaches);
    let ids: Vec<String> = attaches.iter().filter(|(_, a)| !keep(a)).map(|(h, _)| h.clone()).collect();
    let gone: Vec<Attached> = ids.iter().filter_map(|h| attaches.remove(h)).collect();
    drop(attaches);
    let (done, finished) = mpsc::channel();
    let count = gone.len();
    for a in gone {
      a.shared.stopped.store(true, Ordering::SeqCst);
      let done = done.clone();
      std::thread::spawn(move || {
        a.link.shut();
        let _ = done.send(());
      });
    }
    if let Some(total) = wait {
      let end = Instant::now() + total;
      for _ in 0..count {
        if finished.recv_timeout(end.saturating_duration_since(Instant::now())).is_err() {
          break;
        }
      }
    }
  }

  pub fn window_destroyed(&self, label: &str) {
    self.inner.closes.fetch_add(1, Ordering::SeqCst);
    self.drain(|a| a.label != label, None);
  }

  pub fn shutdown(&self) {
    self.inner.closes.fetch_add(1, Ordering::SeqCst);
    self.drain(|_| false, Some(REAP_TOTAL));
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
    exited: Mutex<Vec<Arc<AtomicBool>>>,
    stderr: Mutex<Option<String>>,
  }

  struct FakeKiller(UnixStream, Arc<AtomicBool>, Arc<AtomicBool>);

  impl Killer for FakeKiller {
    fn kill(&self) {
      self.1.store(true, Ordering::SeqCst);
      let _ = self.0.shutdown(std::net::Shutdown::Both);
      self.2.store(true, Ordering::SeqCst);
    }

    fn wait(&self, timeout: Duration) -> bool {
      let end = Instant::now() + timeout;
      while !self.2.load(Ordering::SeqCst) {
        if Instant::now() >= end {
          return false;
        }
        std::thread::sleep(Duration::from_millis(5));
      }
      true
    }
  }

  struct FakeStdin(UnixStream);

  impl Write for FakeStdin {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
      self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
      self.0.flush()
    }
  }

  impl Drop for FakeStdin {
    fn drop(&mut self) {
      let _ = self.0.shutdown(std::net::Shutdown::Write);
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
      let exited = Arc::new(AtomicBool::new(false));
      let done = exited.clone();
      std::thread::spawn(move || {
        handler(b);
        done.store(true, Ordering::SeqCst);
      });
      let flag = Arc::new(AtomicBool::new(false));
      self.killed.lock().unwrap().push(flag.clone());
      self.exited.lock().unwrap().push(exited.clone());
      let stderr = self.stderr.lock().unwrap().clone().map(|t| Box::new(io::Cursor::new(t.into_bytes())) as Box<dyn Read + Send>);
      Ok(Child { stdin: Box::new(FakeStdin(a.try_clone().unwrap())), stdout: Box::new(a.try_clone().unwrap()), stderr, killer: Arc::new(FakeKiller(a, flag, exited)) })
    }
  }

  #[derive(Default)]
  struct FakeCli {
    names: Vec<&'static str>,
    tests: HashMap<&'static str, Value>,
    calls: Mutex<Vec<String>>,
    list_delay: Duration,
    busy: AtomicBool,
    fail_list: AtomicBool,
    timeouts: Mutex<Vec<(String, Duration)>>,
  }

  impl LinkCli for FakeCli {
    fn run(&self, args: &[&str], _: Option<&str>, timeout: Duration) -> Result<String, CliError> {
      self.calls.lock().unwrap().push(args.join(" "));
      self.timeouts.lock().unwrap().push((args[..2].join(" "), timeout));
      match args {
        ["link", "list", "--json"] if self.fail_list.load(Ordering::SeqCst) => Err(CliError::Failed("down".into())),
        ["link", "list", "--json"] => {
          std::thread::sleep(self.list_delay);
          Ok(json!({"ok": true, "data": {"followers": self.names.iter().map(|n| json!({"name": n})).collect::<Vec<_>>()}}).to_string())
        }
        ["link", "test", _, "--json"] if self.busy.load(Ordering::SeqCst) => Ok(json!({"ok": false, "error": {"code": "link", "message": "ssh failed: tmgr worker: refused: busy"}}).to_string()),
        ["link", "test", n, "--json"] => match self.tests.get(n) {
          Some(d) => Ok(json!({"ok": true, "data": d}).to_string()),
          None => Ok(json!({"ok": false, "error": {"code": "link", "message": "down"}}).to_string()),
        },
        _ => Err(CliError::Failed("bad args".into())),
      }
    }
  }

  fn cli(names: &[&'static str]) -> Arc<FakeCli> {
    Arc::new(FakeCli { names: names.to_vec(), ..FakeCli::default() })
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
    assert!(fake.exited.lock().unwrap()[0].load(Ordering::SeqCst));
    assert!(!fake.killed.lock().unwrap()[0].load(Ordering::SeqCst));
    for (code, msg, expect) in [
      ("pin_locked", "x", "Too many wrong PINs. box has locked remote shells for now."),
      ("pin_required", "the follower PIN is needed to open a shell", "Enter the PIN of box."),
      ("pin_required", "no PIN is set on this follower", "Set a PIN on box first (tmgr link pin set)."),
      ("pin_invalid", "wrong follower PIN (3 tries left)", "Wrong PIN for box (3 tries left)."),
      ("pin_invalid", "wrong follower PIN (1 try left)\u{1b}[2J", "Wrong PIN for box (1 try left)."),
      ("pin_invalid", "wrong PIN: hunter22 (x tries left)", "Wrong PIN for box."),
      ("link_error", "ssh failed: tmgr worker: refused: busy", "box is busy. Close a terminal on it and try again."),
      ("shell_disabled", "x", "Remote shells are off on box. On box, run: tmgr link scope <leader> --allow-shell"),
      ("shell_disabled", "remote shells are off for this link; on this machine run: tmgr link scope macbook-pro --allow-shell", "Remote shells are off on box. On box, run: tmgr link scope macbook-pro --allow-shell"),
      ("shell_disabled", "remote shells are off for this link; on this machine run: tmgr link scope evil;rm --allow-shell", "Remote shells are off on box. On box, run: tmgr link scope <leader> --allow-shell"),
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
    assert!(fake.exited.lock().unwrap()[1].load(Ordering::SeqCst));
    assert!(!fake.killed.lock().unwrap()[1].load(Ordering::SeqCst));
    assert_eq!(r.input("terminal", &a.handle, "x").unwrap_err(), "terminal closed");
  }

  #[test]
  fn a_remote_shell_state_frame_reaches_the_ui_with_its_suggestion() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box"]);
    listed(&fake, &[SID]);
    let token = r.list("link:box").unwrap()[0].id.clone();
    let got = Arc::new(Mutex::new(Vec::<TermFrame>::new()));
    let g2 = got.clone();
    fake.push(move |mut s| {
      read(&mut s);
      put(&mut s, screen());
      put(
        &mut s,
        json!({"type": "shell_state", "session": SID, "integration": true, "at_prompt": true, "input_line": "git ch",
          "suggest": {"line": "git ch", "completion": "eckout", "source": "history", "row": 2, "col": 6}}),
      );
      let _ = read_frame(&mut s);
    });
    r.attach("terminal", "link:box", &token, 80, 24, move |f| {
      g2.lock().unwrap().push(f);
      true
    })
    .unwrap();
    wait_for(|| got.lock().unwrap().iter().any(|f| matches!(f, TermFrame::Shell { .. })));
    let frames = got.lock().unwrap();
    let Some(TermFrame::Shell { state }) = frames.iter().find(|f| matches!(f, TermFrame::Shell { .. })) else { unreachable!() };
    let sug = state.suggest.as_ref().unwrap();
    assert_eq!((sug.completion.as_str(), sug.line.as_str(), sug.row, sug.col), ("eckout", "git ch", 2, 6));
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
    wait_for(|| fake.exited.lock().unwrap()[1].load(Ordering::SeqCst));
    assert!(!fake.killed.lock().unwrap()[1].load(Ordering::SeqCst));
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


  fn holding(fake: &Arc<Fake>, hold: Duration) {
    fake.push(move |mut s| {
      read(&mut s);
      put(&mut s, screen());
      std::thread::sleep(hold);
    });
  }

  fn quiet_attach(r: &RemoteShells, token: &str) -> Result<ShellAttach, String> {
    r.attach("terminal", "link:box", token, 80, 24, |_| true)
  }

  #[test]
  fn a_follower_gets_at_most_three_attach_children() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box", "lab"]).with_waits(Duration::from_millis(50), Duration::from_millis(50));
    listed(&fake, &[SID]);
    let token = r.list("link:box").unwrap()[0].id.clone();
    let mut held = Vec::new();
    for _ in 0..MAX_ATTACHES_PER_FOLLOWER {
      holding(&fake, Duration::from_millis(400));
      held.push(quiet_attach(&r, &token).unwrap());
    }
    let spawned = fake.argv.lock().unwrap().len();
    assert_eq!(quiet_attach(&r, &token).unwrap_err(), "Too many terminals open on box. Close one and try again.");
    assert_eq!(fake.argv.lock().unwrap().len(), spawned);
    r.detach("terminal", &held[0].handle);
    holding(&fake, Duration::from_millis(400));
    quiet_attach(&r, &token).unwrap();
  }

  #[test]
  fn a_follower_runs_one_short_op_at_a_time() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box", "lab"]).with_waits(Duration::from_millis(50), Duration::from_millis(50));
    holding(&fake, Duration::from_millis(300));
    let first = r.op_link("box").unwrap();
    assert_eq!(r.list("link:box").unwrap_err(), "box is busy right now. Try again in a moment.");
    holding(&fake, Duration::from_millis(10));
    r.op_link("lab").unwrap();
    drop(first);
    listed(&fake, &[SID]);
    r.list("link:box").unwrap();
  }

  #[test]
  fn an_op_waits_for_the_slot_instead_of_refusing() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box"]).with_waits(Duration::from_secs(3), Duration::from_millis(50));
    holding(&fake, Duration::from_millis(300));
    let first = r.op_link("box").unwrap();
    std::thread::spawn(move || {
      std::thread::sleep(Duration::from_millis(300));
      drop(first);
    });
    listed(&fake, &[SID]);
    let started = Instant::now();
    assert_eq!(r.list("link:box").unwrap().len(), 1);
    assert!(started.elapsed() >= Duration::from_millis(250));
  }

  #[test]
  fn an_attach_waits_briefly_for_a_permit_still_in_its_grace_period() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box"]).with_waits(Duration::from_millis(50), Duration::from_secs(3));
    listed(&fake, &[SID]);
    let token = r.list("link:box").unwrap()[0].id.clone();
    let mut held = Vec::new();
    for _ in 0..MAX_ATTACHES_PER_FOLLOWER {
      holding(&fake, Duration::from_millis(300));
      held.push(quiet_attach(&r, &token).unwrap());
    }
    holding(&fake, Duration::from_millis(50));
    quiet_attach(&r, &token).unwrap();
  }

  #[test]
  fn link_test_gets_the_long_probe_timeout_and_list_the_short_one() {
    let fake = Arc::new(Fake::default());
    fake.push(|_| {});
    let mut tests = HashMap::new();
    tests.insert("box", json!({"shell_allowed": true, "shell_supported": true}));
    let cli = Arc::new(FakeCli { names: vec!["box"], tests, ..FakeCli::default() });
    let r = RemoteShells::new(fake, cli.clone());
    r.machines();
    let seen = cli.timeouts.lock().unwrap().clone();
    let of = |k: &str| seen.iter().find(|(c, _)| c == k).unwrap().1;
    assert_eq!(of("link test"), Duration::from_secs(25));
    assert_eq!(of("link list"), Duration::from_secs(5));
  }

  #[test]
  fn a_failed_list_keeps_the_previous_followers_but_zero_followers_clears_them() {
    let fake = Arc::new(Fake::default());
    fake.push(|_| {});
    let mut tests = HashMap::new();
    tests.insert("box", json!({"shell_allowed": true, "shell_supported": true}));
    let cli = Arc::new(FakeCli { names: vec!["box"], tests, ..FakeCli::default() });
    let r = RemoteShells::new(fake, cli.clone());
    let first = r.machines();
    assert_eq!(first.len(), 2);
    cli.fail_list.store(true, Ordering::SeqCst);
    lock(&r.inner.machines).as_mut().unwrap().0 -= Duration::from_secs(60);
    let second = r.machines();
    assert_eq!(second[1..], first[1..]);
    let empty = RemoteShells::new(Arc::new(Fake::default()), cli_empty());
    assert_eq!(empty.machines().len(), 1);
  }

  #[cfg(unix)]
  #[test]
  fn shut_kills_a_grandchild_left_behind_by_a_leader_that_exited() {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "sleep 30 >/dev/null 2>&1 & echo $!"]).stdout(Stdio::piped()).process_group(0);
    let mut child = cmd.spawn().unwrap();
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    let grandchild: i32 = out.trim().parse().unwrap();
    let killer = ProcKiller::new(child);
    assert!(killer.wait(Duration::from_secs(5)));
    let gone_after = (0..100).any(|_| {
      std::thread::sleep(Duration::from_millis(20));
      (unsafe { libc::kill(grandchild, 0) }) == -1
    });
    if !gone_after {
      unsafe {
        libc::kill(grandchild, libc::SIGKILL);
      }
    }
    assert!(gone_after);
  }

  #[cfg(unix)]
  #[test]
  fn kill_takes_a_grandchild_of_an_unreaped_exited_leader() {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "sleep 30 >/dev/null 2>&1 & echo $!"]).stdout(Stdio::piped()).process_group(0);
    let mut child = cmd.spawn().unwrap();
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    let grandchild: i32 = out.trim().parse().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    ProcKiller::new(child).kill();
    let gone_after = (0..100).any(|_| {
      std::thread::sleep(Duration::from_millis(20));
      (unsafe { libc::kill(grandchild, 0) }) == -1
    });
    if !gone_after {
      unsafe {
        libc::kill(grandchild, libc::SIGKILL);
      }
    }
    assert!(gone_after);
  }

  fn cli_empty() -> Arc<FakeCli> {
    cli(&[])
  }

  #[test]
  fn a_busy_refusal_is_reported_as_busy_not_unreachable() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box"]);
    listed(&fake, &[SID]);
    let token = r.list("link:box").unwrap()[0].id.clone();
    fake.push(|mut s| {
      read(&mut s);
      put(&mut s, json!({"err": {"code": "link_error", "message": "ssh failed: tmgr worker: refused: busy"}}));
    });
    assert_eq!(quiet_attach(&r, &token).unwrap_err(), "box is busy. Close a terminal on it and try again.");
  }

  #[test]
  fn a_busy_probe_keeps_the_previous_status() {
    let fake = Arc::new(Fake::default());
    fake.push(|_| {});
    fake.push(|_| {});
    let mut tests = HashMap::new();
    tests.insert("ok", json!({"shell_allowed": true, "shell_supported": true}));
    tests.insert("off", json!({"shell_allowed": false, "shell_supported": true}));
    let cli = Arc::new(FakeCli { names: vec!["ok", "off", "new"], tests, ..FakeCli::default() });
    let r = RemoteShells::new(fake.clone(), cli.clone());
    let first = r.machines();
    assert!(first.iter().find(|m| m.name == "ok").unwrap().enabled);
    cli.busy.store(true, Ordering::SeqCst);
    lock(&r.inner.machines).as_mut().unwrap().0 -= Duration::from_secs(60);
    let second = r.machines();
    let by = |n: &str| second.iter().find(|m| m.name == n).unwrap().clone();
    assert!(by("ok").enabled && by("ok").reason.is_none());
    assert_eq!(by("off"), first.iter().find(|m| m.name == "off").unwrap().clone());
    assert_eq!(by("new"), first.iter().find(|m| m.name == "new").unwrap().clone());
  }

  #[test]
  fn a_child_that_ignores_stdin_close_is_killed_after_the_grace_period() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box"]);
    listed(&fake, &[SID]);
    let token = r.list("link:box").unwrap()[0].id.clone();
    holding(&fake, Duration::from_secs(4));
    let a = quiet_attach(&r, &token).unwrap();
    let started = Instant::now();
    r.detach("terminal", &a.handle);
    assert!(started.elapsed() >= Duration::from_millis(1400));
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    assert!(fake.killed.lock().unwrap()[1].load(Ordering::SeqCst));
  }

  #[test]
  fn create_returns_only_after_the_child_has_exited() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box"]);
    fake.push(|mut s| {
      read(&mut s);
      put(&mut s, json!({"ok": view(SID, 5)}));
      while let Ok(Some(_)) = read_frame(&mut s) {}
      std::thread::sleep(Duration::from_millis(300));
    });
    let p = RemoteCreate { cwd: "/tmp", command: None, name: None, size: (80, 24), pin: Zeroizing::new("1234".into()) };
    r.create("link:box", &p).unwrap();
    assert!(fake.exited.lock().unwrap()[0].load(Ordering::SeqCst));
    assert_eq!(r.inner.followers.lock().unwrap()["box"].op.used.load(Ordering::SeqCst), 0);
  }

  #[test]
  fn concurrent_machine_calls_share_one_probe_round() {
    let fake = Arc::new(Fake::default());
    fake.push(|_| {});
    let cli = Arc::new(FakeCli { names: vec!["box"], list_delay: Duration::from_millis(200), ..FakeCli::default() });
    let r = RemoteShells::new(fake.clone(), cli.clone());
    let handles: Vec<_> = (0..6).map(|_| {
      let r = r.clone();
      std::thread::spawn(move || r.machines())
    }).collect();
    for h in handles {
      h.join().unwrap();
    }
    r.machines();
    let lists = cli.calls.lock().unwrap().iter().filter(|c| c.starts_with("link list")).count();
    assert_eq!(lists, 1);
  }

  #[test]
  fn an_unknown_name_cannot_trigger_a_probe_per_call() {
    let fake = Arc::new(Fake::default());
    let cli = Arc::new(FakeCli { names: vec!["box"], ..FakeCli::default() });
    let r = RemoteShells::new(fake, cli.clone());
    for _ in 0..30 {
      assert_eq!(r.link_name("link:nope").unwrap_err(), "Unknown machine");
    }
    assert!(cli.calls.lock().unwrap().len() <= 1);
  }

  #[test]
  fn input_never_blocks_when_the_child_stops_reading() {
    let fake = Arc::new(Fake::default());
    let r = remote(&fake, &["box"]);
    listed(&fake, &[SID]);
    let token = r.list("link:box").unwrap()[0].id.clone();
    holding(&fake, Duration::from_secs(4));
    let a = quiet_attach(&r, &token).unwrap();
    let chunk = "x".repeat(4000);
    let started = Instant::now();
    let mut err = None;
    for _ in 0..4000 {
      if let Err(e) = r.input("terminal", &a.handle, &chunk) {
        err = Some(e);
        break;
      }
    }
    assert_eq!(err.as_deref(), Some("box is not keeping up; input dropped."));
    assert!(started.elapsed() < Duration::from_secs(2));
    r.detach("terminal", &a.handle);
  }

  #[test]
  fn tries_left_keeps_only_the_count() {
    assert_eq!(tries_left("wrong PIN (3 tries left)"), Some(3));
    assert_eq!(tries_left("wrong PIN (1 try left)"), Some(1));
    assert_eq!(tries_left("wrong PIN (x tries left)"), None);
    assert_eq!(tries_left("wrong PIN 3 tries left)"), None);
    assert_eq!(tries_left("wrong PIN (12345 tries left)"), None);
    assert_eq!(tries_left("nothing"), None);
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
    tests.insert("named", json!({"shell_allowed": false, "shell_supported": true, "leader_name": "macbook-pro"}));
    tests.insert("unsafe", json!({"shell_allowed": false, "shell_supported": true, "leader_name": "evil;rm -rf /"}));
    let cli = Arc::new(FakeCli { names: vec!["ok", "old", "off", "named", "unsafe", "gone"], tests, ..FakeCli::default() });
    let r = RemoteShells::new(fake.clone(), cli);
    let list = r.machines();
    assert_eq!(list[0], local_machine());
    let by = |n: &str| list.iter().find(|m| m.name == n).unwrap().clone();
    assert!(by("ok").enabled && by("ok").reason.is_none() && by("ok").command.is_none());
    assert_eq!(by("old").reason.as_deref(), Some("Update tmgr on old to use remote shells."));
    assert_eq!(by("old").command, None);
    assert_eq!(by("off").reason.as_deref(), Some("Remote shells are off on off. On off, run: tmgr link scope <leader> --allow-shell"));
    assert_eq!(by("off").command, None);
    assert_eq!(by("named").reason.as_deref(), Some("Remote shells are off on named. On named, run: tmgr link scope macbook-pro --allow-shell"));
    assert_eq!(by("named").command.as_deref(), Some("tmgr link scope macbook-pro --allow-shell"));
    assert_eq!(by("unsafe").reason.as_deref(), Some("Remote shells are off on unsafe. On unsafe, run: tmgr link scope <leader> --allow-shell"));
    assert_eq!(by("unsafe").command, None);
    assert_eq!(by("gone").reason.as_deref(), Some("Can't reach gone right now."));
    assert_eq!(by("gone").command, None);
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
  if [ -e "{d}/grand_$n" ]; then sleep 30 & echo $! >> "{d}/gpids"; wait; fi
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

  #[test]
  fn a_forced_kill_takes_the_whole_process_group_with_it() {
    let dir = tempfile::tempdir().unwrap();
    setup(dir.path());
    out(dir.path(), 1, &[json!({"ok": {"shells": [view()]}})], false);
    out(dir.path(), 2, &[screen()], false);
    std::fs::write(dir.path().join("grand_2"), "").unwrap();
    let r = real(dir.path(), false);
    let token = r.list("link:box").unwrap()[0].id.clone();
    let a = r.attach("terminal", "link:box", &token, 80, 24, |_| true).unwrap();
    wait_for(|| dir.path().join("gpids").exists() && !std::fs::read_to_string(dir.path().join("gpids")).unwrap().trim().is_empty());
    let grand: i32 = std::fs::read_to_string(dir.path().join("gpids")).unwrap().trim().parse().unwrap();
    assert!(!gone(grand));
    r.detach("terminal", &a.handle);
    wait_for(|| gone(grand));
  }
}
