use crate::agentwork;
use crate::autopilot;
use crate::bundle;
use crate::chat;
use crate::client::Client;
use crate::clone;
use crate::exe::{resolve_exe, verify_pin};
use crate::folders;
use crate::humantime;
use crate::limit;
use crate::login;
use crate::objectmodes;
use crate::objects_exempt;
use crate::orchestrator;
use crate::osc::{self, OscEvent};
use crate::permit::{self, spool, Eval};
use crate::permit_hook;
use crate::profile::{self, Matcher, MidTurnSubmit, Profile, ProfileSet};
use crate::restore;
use crate::resume;
use crate::sandbox::{self, SandboxSpec};
use crate::screen::ScreenModel;
use crate::seedguard;
use crate::t0::{self, Detector};
use crate::trust;
use crate::wire::{
    clamp_size, now_ms, screen_pushes, write_atomic, LaunchFile, Slot, MAX_INPUT, SCROLLBACK,
    SHIM_CWD_FD,
};
use crate::worklog;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::thread;
use std::time::{Duration, Instant};
use tmgr_ipc::api::{
    limits, method, AutopilotCommand, AutopilotControlParams, AutopilotControlled, AutopilotLog,
    AutopilotLogParams, AutopilotStartParams, AutopilotStarted, CreateReq, CwdPin, ErrorCode,
    EventMsg, ExePin, ExemptFolder, ForkParams, LoginCheck, LoginCheckParams, LookupParams,
    ObjectsAllowParams, ObjectsDenied, OrchestratorCreateReq, Origin, OriginRevokeParams,
    OriginRevoked, PathParams, PermissionAnswer, PermissionCard, PermissionChoice, RestoredRun,
    ResumeParams, RunCreateReq, RunStatus, SessionInfo, SessionKind, SessionText, Snapshot, State,
    StateKind, StatusInfo, TaskRef, TeamLink, TeamRole, TextParams, TrustRemoved, CLIENT_CLI,
    CLIENT_DESKTOP, CLIENT_WORKER,
};
use tmgr_ipc::dirs::{self, ensure_private_dir, ensure_private_leaf};
use tmgr_ipc::endpoint::{self, Endpoint};
use tmgr_ipc::frame::{
    read_frame, write_frame, write_json, BinFrame, Frame, TAG_INPUT, TAG_REPLAY,
};
use tmgr_ipc::proto::{
    new_session_id, valid_session_id, ClientMsg, ErrorBody, ExitInfo, FromShim, InputCredit,
    Request, Response, ServerMsg, ShimHello, ToShim, PROTO_VERSION,
};
use tmgr_ipc::{auth, secret, server};

mod artifactrelay;
mod artifactsock;
mod autorestore;
mod chat_api;
use tmgr_spawn_auth::{
    verify_dialog_presence, DesktopPolicy, DialogPresenceRecord, PermitSenderKind, PinnedKey,
    TrustStatus, TrustView,
};
mod checkpoints;
mod dialogrelay;
mod draft;
mod effort;
mod folderrelay;
mod fsrelay;
mod handoff;
mod lifecycle;
mod manager;
mod mention;
mod permit_policy;
mod permitrelay;
mod pollrelay;
mod pty_direct;
mod ptyrelay;
mod remote_policy;
mod sessionctrlrelay;
mod shell;
mod shell_layout;
mod spawnauth;
mod spawnkeys;
mod switch;
mod switchrelay;
mod unrestricted;

use self::shell::{
    apply_osc, origin_param, program_record, refresh_suggest, shell_state, spawn_suggest_worker,
    Aux, SuggestSlot,
};

pub(crate) fn argv_model(argv: &[String]) -> Option<&str> {
    let mut iter = argv.iter().skip(1);
    while let Some(arg) = iter.next() {
        if arg == "--" {
            break;
        }
        if arg == "--model" {
            return iter.next().map(String::as_str);
        }
    }
    None
}

const MAX_CONNS: usize = 64;
const SHIM_WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const SHIM_QUEUE: usize = 1024;
const SHIM_INPUT_CAP: usize = 1 << 20;
const SHIM_INPUT_FRAMES: usize = 512;
const SHIM_CREDIT_FRAMES: u64 = 1024;
const LIMIT_CONFIRM: Duration = Duration::from_secs(3);
const SHIM_LINK_SILENT: Duration = Duration::from_secs(5);
const ATTACH_INPUT_WAIT: Duration = Duration::from_secs(2);
const SUBMIT_DELAY: Duration = Duration::from_millis(250);
const MULTILINE_SUBMIT_DELAY: Duration = Duration::from_millis(500);
const SUBMIT_QUIET_WINDOW: Duration = Duration::from_millis(100);
const SUBMIT_QUIET_CAP: Duration = Duration::from_millis(300);
const SUBMIT_VERIFY_DELAY: Duration = Duration::from_millis(900);
const SUBMIT_VERIFY_POLL: Duration = Duration::from_millis(50);
const SUBMIT_PENDING_CAP: Duration = Duration::from_secs(3);
const LARGE_PASTE_BYTES: usize = 200;
const MAX_REPLIES_PER_SEC: u32 = 32;
const MAX_PENDING: usize = 16;
const REJECT_LOG_EVERY: Duration = Duration::from_secs(10);
const PUSH_INTERVAL: Duration = Duration::from_millis(33);
const SHELL_START_COMMAND_WAIT: Duration = Duration::from_millis(500);
const AUX_PUSH_INTERVAL: Duration = Duration::from_millis(250);
const MID_FRAME_POLL: Duration = Duration::from_millis(8);
const SYNC_MAX_HOLD: Duration = Duration::from_millis(100);
const HIDE_CURSOR_MAX_HOLD: Duration = Duration::from_millis(50);
const MAX_LAYOUT: usize = 64 << 10;
const MAX_WATCHED: usize = 64;
const LOG_TAIL: u64 = 2 << 20;
const PRIOR_CAP: usize = 1 << 20;
const PRIOR_FILE: &str = "prior.txt";
const PROTECTED_IN_HOME: [&str; 10] = [
    ".ssh",
    ".gnupg",
    ".aws",
    ".config/tmgr",
    ".tmgr.dev",
    ".mozilla",
    ".config/google-chrome",
    "Library/Keychains",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Firefox",
];

const MAX_CLIENT_CONFIG_DIRS: usize = 16;

fn client_config_dir(raw: &str, forbidden: &[PathBuf]) -> Result<PathBuf, &'static str> {
    use std::path::Component;
    if raw.chars().any(char::is_control) {
        return Err("contains a control character");
    }
    let dir = PathBuf::from(raw);
    if !dir.is_absolute() {
        return Err("is not absolute");
    }
    if raw.split('/').any(|s| s == "." || s == "..")
        || !dir
            .components()
            .all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
    {
        return Err("contains . or .. components");
    }
    if dir.file_name() != Some(std::ffi::OsStr::new("tmgr")) {
        return Err("is not named tmgr");
    }
    let mut forms = sandbox::protected_forms(&dir);
    forms.extend(login::path_chain(&dir).map_err(|_| "cannot be resolved")?);
    if forbidden
        .iter()
        .any(|f| forms.iter().any(|d| f.starts_with(d)))
    {
        return Err("contains the home, runner or session directories");
    }
    Ok(dir)
}

const CLIENT_CONFIG_DIRS_FILE: &str = "client-config-dirs.json";

fn add_client_config_dir(dirs: &mut Vec<PathBuf>, d: PathBuf) -> Result<bool, &'static str> {
    if dirs.contains(&d) {
        return Ok(false);
    }
    if dirs.len() >= MAX_CLIENT_CONFIG_DIRS {
        return Err("exceeds the limit of reported directories");
    }
    dirs.push(d);
    Ok(true)
}

fn config_dir_forbidden(cfg: &RunnerConfig) -> Vec<PathBuf> {
    let canon = |p: &Path| sandbox::canon_lossy(p);
    let mut forbidden = vec![
        cfg.dir.clone(),
        canon(&cfg.dir),
        cfg.homes.clone(),
        canon(&cfg.homes),
    ];
    if let Some(h) = std::env::var_os("HOME").map(PathBuf::from) {
        forbidden.push(canon(&h));
        forbidden.push(h);
    }
    forbidden
}

fn client_deny_paths(dirs: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for d in dirs {
        let chain = login::path_chain(d).map_err(|e| format!("{}: {e}", d.display()))?;
        for p in chain.into_iter().chain(sandbox::protected_forms(d)) {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    Ok(out)
}

fn load_client_config_dirs(dir: &Path, forbidden: &[PathBuf]) -> Vec<PathBuf> {
    let path = dir.join(CLIENT_CONFIG_DIRS_FILE);
    let bytes = match fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            log(&format!(
                "client config dirs: cannot read {CLIENT_CONFIG_DIRS_FILE}: {e}"
            ));
            return Vec::new();
        }
    };
    let Ok(raw) = serde_json::from_slice::<Vec<String>>(&bytes) else {
        log(&format!(
            "client config dirs: {CLIENT_CONFIG_DIRS_FILE} is damaged, starting empty"
        ));
        return Vec::new();
    };
    let mut dirs = Vec::new();
    for r in raw {
        let verdict =
            client_config_dir(&r, forbidden).and_then(|d| add_client_config_dir(&mut dirs, d));
        if let Err(why) = verdict {
            log(&format!(
                "client config dirs: skipped a saved entry: it {why}"
            ));
        }
    }
    dirs
}

fn save_client_config_dirs(dir: &Path, dirs: &[PathBuf]) -> io::Result<()> {
    let names: Vec<&str> = dirs.iter().filter_map(|d| d.to_str()).collect();
    let mut tmp = tempfile::Builder::new()
        .prefix(".client-config-dirs")
        .tempfile_in(dir)?;
    io::Write::write_all(
        &mut tmp,
        &serde_json::to_vec(&names).map_err(io::Error::other)?,
    )?;
    tmp.persist(dir.join(CLIENT_CONFIG_DIRS_FILE))
        .map_err(|e| e.error)?;
    Ok(())
}

fn profile_protected_paths() -> Result<Vec<PathBuf>, ApiErr> {
    let dir = profile::user_dir();
    let decls = profile::secrets_declarations(dir.as_deref()).map_err(|e| {
        api(
            ErrorCode::Sandbox,
            format!("cannot establish the protected paths of the agent profiles, no session starts: {e}"),
        )
    })?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let mut out = login::profile_protected(dir.as_deref(), &decls, &home).map_err(|e| {
        api(
            ErrorCode::Sandbox,
            format!("cannot establish the protected paths of the agent profiles, no session starts: {e}"),
        )
    })?;
    if let Ok(store) = trust::store_dir() {
        let chain = login::path_chain(&store).map_err(|e| {
            api(
                ErrorCode::Sandbox,
                format!("cannot establish the protected trust store path, no session starts: {e}"),
            )
        })?;
        for p in chain {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinVerdict {
    Ok,
    Wrong { left: u32 },
    Locked,
    Unset,
    TooShort,
}

pub type PinCheck = Arc<dyn Fn(&str) -> Result<PinVerdict, String> + Send + Sync>;

#[derive(Clone)]
pub struct RunnerConfig {
    pub dir: PathBuf,
    pub homes: PathBuf,
    pub self_exe: PathBuf,
    pub quiet_ms: u64,
    pub version: String,
    pub max_sessions: usize,
    pub relay: Option<chat::relay::pump::TransportFactory>,
    pub pin_check: Option<PinCheck>,
}

impl RunnerConfig {
    pub fn from_env(self_exe: PathBuf, version: String) -> io::Result<RunnerConfig> {
        Ok(RunnerConfig {
            dir: dirs::runner_dir()?,
            homes: dirs::homes_dir()?,
            self_exe,
            quiet_ms: t0::quiet_ms_from_env(),
            version,
            max_sessions: 64,
            relay: None,
            pin_check: None,
        })
    }
}

#[cfg(target_os = "linux")]
pub fn landlock_abi() -> i32 {
    const SYS_LANDLOCK_CREATE_RULESET: libc::c_long = 444;
    const CREATE_RULESET_VERSION: libc::c_ulong = 1;
    let v = unsafe {
        libc::syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            std::ptr::null::<libc::c_void>(),
            0 as libc::size_t,
            CREATE_RULESET_VERSION,
        )
    };
    i32::try_from(v).unwrap_or(0).max(0)
}

#[cfg(not(target_os = "linux"))]
pub fn landlock_abi() -> i32 {
    i32::MAX
}

fn hold_before_spawn() {
    hold_at("TMGR_TEST_HOLD_BEFORE_SPAWN")
}

#[cfg(debug_assertions)]
fn hold_at(var: &str) {
    let Some(go) = std::env::var_os(var).map(PathBuf::from) else {
        return;
    };
    let _ = fs::write(go.with_extension("reached"), "");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !go.exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(not(debug_assertions))]
fn hold_at(_var: &str) {}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn format_log_ts(ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|dt| dt.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_else(|| (ms / 1000).to_string())
}

pub(crate) fn format_log_line(ms: u64, msg: &str) -> String {
    format!("{} {msg}", format_log_ts(ms))
}

pub(crate) fn sanitize_audit_field(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| {
            c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_' | '.' | '(' | ')' | '=')
        })
        .take(64)
        .collect();
    if cleaned.is_empty() {
        fallback.to_owned()
    } else {
        cleaned
    }
}

pub(crate) fn runner_stop_audit(
    client: &str,
    params: &tmgr_ipc::api::RunnerStopParams,
) -> (String, &'static str) {
    let actor = if client == CLIENT_CLI {
        match params.actor.as_deref() {
            Some("cli:self-update") => "cli:self-update".to_owned(),
            Some("cli:runner-stop") => "cli:runner-stop".to_owned(),
            Some("cli:runner-restart") => "cli:runner-restart".to_owned(),
            _ => CLIENT_CLI.to_owned(),
        }
    } else {
        sanitize_audit_field(client, "unknown")
    };
    let reason = match params.reason.as_deref() {
        Some("self-update") if client == CLIENT_CLI => "self-update",
        Some("manual-stop") => "manual-stop",
        Some("restart") => "restart",
        _ => "ipc-stop",
    };
    (actor, reason)
}

pub(crate) fn format_audit(actor: &str, reason: &str) -> String {
    format!(
        "actor={} reason={}",
        sanitize_audit_field(actor, "unknown"),
        sanitize_audit_field(reason, "unspecified"),
    )
}

pub(crate) fn remote_actor(kind: Option<PermitSenderKind>, device: &str) -> String {
    let prefix = match kind {
        Some(PermitSenderKind::Desktop) => "desktop",
        Some(PermitSenderKind::Mobile) => "mobile",
        None => "remote",
    };
    let short: String = device
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(8)
        .collect();
    if short.is_empty() {
        prefix.to_owned()
    } else {
        format!("{prefix}:{short}")
    }
}

pub(crate) fn signal_name(sig: i32) -> &'static str {
    match sig {
        libc::SIGINT => "SIGINT",
        libc::SIGTERM => "SIGTERM",
        libc::SIGKILL => "SIGKILL",
        libc::SIGHUP => "SIGHUP",
        _ => "SIGNAL",
    }
}

pub(crate) fn exit_reason(code: Option<i32>, signal: Option<i32>) -> String {
    match (code, signal) {
        (Some(c), _) => format!("exited(code={c})"),
        (None, Some(s)) => format!("exited(signal={s})"),
        (None, None) => "exited(unknown)".to_owned(),
    }
}

pub(crate) fn log(msg: &str) {
    eprintln!("{}", format_log_line(now_ms(), msg));
}

#[derive(Debug)]
struct ApiErr {
    code: ErrorCode,
    msg: String,
}

fn api(code: ErrorCode, msg: impl Into<String>) -> ApiErr {
    ApiErr {
        code,
        msg: msg.into(),
    }
}

fn params<T: DeserializeOwned>(v: &Value) -> Result<T, ApiErr> {
    serde_json::from_value(v.clone()).map_err(|e| api(ErrorCode::InvalidParams, e.to_string()))
}

fn to_json<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

const CLIENT_QUEUE: usize = 256;

#[derive(Default)]
struct Hub {
    subs: Mutex<Vec<SyncSender<Value>>>,
}

impl Hub {
    fn subscribe(&self) -> Receiver<Value> {
        let (tx, rx) = mpsc::sync_channel(CLIENT_QUEUE);
        lock(&self.subs).push(tx);
        rx
    }

    fn broadcast(&self, v: Value) {
        lock(&self.subs).retain(|s| s.try_send(v.clone()).is_ok());
    }
}

fn write_timeout() -> Duration {
    std::env::var("TMGR_RUNNER_WRITE_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(Duration::from_secs(10), Duration::from_millis)
}

type OriginArg<'a> = (&'a Origin, Option<&'a str>);

#[derive(Serialize, Deserialize, Clone, Default)]
struct Meta {
    id: String,
    name: String,
    argv: Vec<String>,
    cwd: String,
    profile: Option<String>,
    created_ms: u64,
    cols: u16,
    rows: u16,
    shim_pid: u32,
    child_pid: u32,
    #[serde(default)]
    last_state: Option<State>,
    #[serde(default)]
    task: Option<TaskRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bundle_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin: Option<Origin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cwd_id: Option<(u64, u64)>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    bundled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    permission_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    clone_of: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    exit_signal: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trust_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    learn_trust: Option<LearnTrust>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    multi: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resumed_from: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    env_pass: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    boot: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    no_sandbox: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checkpoints: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    permission_cards: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    team: Option<TeamLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    limit: Option<tmgr_ipc::api::LimitHit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    handoff_from: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    manager: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    spawn_card: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    spawned_by: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    name_auto: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    name_user: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unrestricted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<SessionKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shell_nonce: Option<String>,
}

fn name_flags(explicit: bool, kept: Option<(bool, bool)>) -> (bool, bool) {
    kept.unwrap_or((!explicit, explicit))
}

impl Meta {
    fn name_kept(&self) -> (bool, bool) {
        (self.name_auto, self.name_user)
    }

    fn at_default_name(&self) -> bool {
        crate::sanitize::name_key(&self.name) == default_name(self.argv.first().map_or("", |a| a))
    }

    fn carried_switch_name(&self) -> Option<String> {
        if !self.name_user && self.at_default_name() {
            return None;
        }
        crate::sanitize::session_name(&self.name, 64)
    }

    fn follows_agent(&self) -> bool {
        !self.name_user && (self.name_auto || self.at_default_name())
    }
}

#[derive(Serialize, Deserialize, Clone)]
struct LearnTrust {
    home: String,
    file: String,
    path: Vec<String>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct LinkWants {
    bypass: bool,
    no_sandbox: bool,
    permission_cards: bool,
}

fn link_wants(req: &RunCreateReq) -> LinkWants {
    LinkWants {
        bypass: req.permission_mode.as_deref() == Some("bypass"),
        no_sandbox: req.no_sandbox.is_some(),
        permission_cards: req.permission_cards,
    }
}

fn check_link_privileges(scope: &trust::LinkScope, want: LinkWants) -> Result<(), ApiErr> {
    let denied = |m: &str| Err(api(ErrorCode::Forbidden, m));
    if want.bypass && !(scope.remote_control && scope.allow_bypass) {
        return denied(
            "bypass from a link needs `tmgr link scope <leader> --allow-bypass on` on this machine",
        );
    }
    if want.no_sandbox && !(scope.remote_control && scope.allow_no_sandbox) {
        return denied(
            "no-sandbox from a link needs `tmgr link scope <leader> --allow-no-sandbox on` on this machine",
        );
    }
    if want.permission_cards && !scope.remote_control {
        return denied(
            "permission cards from a link need `tmgr link scope <leader> --remote-control on` on this machine",
        );
    }
    Ok(())
}

fn check_no_sandbox_admission(req: &RunCreateReq, manual: bool) -> Result<(), ApiErr> {
    let Some(ns) = &req.no_sandbox else {
        return Ok(());
    };
    if req.origin.is_some() {
        return if ns.env.is_empty() {
            Ok(())
        } else {
            Err(api(
                ErrorCode::Forbidden,
                "a link run cannot pass its own environment",
            ))
        };
    }
    if manual || req.spawn_card.is_some() {
        return Ok(());
    }
    Err(api(
        ErrorCode::Forbidden,
        "no_sandbox is accepted only for a manual run from the tmgr CLI, or from the desktop app when Desktop may answer is All",
    ))
}

#[derive(Clone)]
pub(super) struct StagedHandoff {
    pub(super) packet_json: Vec<u8>,
    pub(super) handoff_md: String,
    pub(super) masked_exports: Vec<(tmgr_session::Agent, std::ffi::OsString, Vec<u8>)>,
    pub(super) exports: Vec<(tmgr_session::Agent, PathBuf)>,
}

#[derive(Clone, Default)]
struct RunExtra {
    link_wants: LinkWants,
    permission_mode: Option<String>,
    clone_of: Option<String>,
    objects: Vec<clone::Objects>,
    multi: bool,
    start: Option<(String, String)>,
    trust: Option<profile::TrustDecl>,
    trust_note: Option<&'static str>,
    learn_trust: bool,
    prompt_at: Option<usize>,
    egress: Option<Vec<crate::egress::HostPattern>>,
    mode_note: Option<String>,
    run_id_env: bool,
    handoff_from: Option<String>,
    resume_of: Option<ResumeSeed>,
    name_kept: Option<(bool, bool)>,
    fork: Option<ForkSeed>,
    no_sandbox: Option<std::collections::BTreeMap<String, String>>,
    permission_cards: bool,
    checkpoints: bool,
    team: Option<TeamLink>,
    agent_session_id: Option<String>,
    manager: bool,
    spawn_card: Option<String>,
    unrestricted: bool,
    staged_handoff: Option<StagedHandoff>,
    handoff_md_from_prompt: Option<String>,
    audit_actor: Option<String>,
    audit_reason: Option<String>,
}

#[derive(Clone)]
struct ResumeSeed {
    from: String,
    text: String,
}

struct ResumeCtx {
    id: Option<String>,
    text: String,
    fork: Option<ForkSeed>,
    name_kept: Option<(bool, bool)>,
}

#[derive(Clone)]
struct ForkSeed {
    from_home: PathBuf,
    rel: PathBuf,
    codex: bool,
}

struct Resuming<'a>(&'a AtomicBool);

impl Drop for Resuming<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn shown_argv(argv: &[String], prompt_at: Option<usize>) -> Vec<String> {
    let mut out = argv.to_vec();
    if let Some(a) = prompt_at.and_then(|i| out.get_mut(i)) {
        *a = format!("<task prompt, {} bytes>", a.len());
    }
    out
}

struct Inner {
    meta: Meta,
    screen: ScreenModel,
    det: Detector,
    matcher: Option<Matcher>,
    fixed: Option<State>,
    size_owner: Option<u64>,
    submit_pending: Option<Instant>,
    limit_first: Option<Instant>,
    last_busy: Option<&'static str>,
    sync_since: Option<Instant>,
    hidden_since: Option<Instant>,
    dialog_state: crate::dialog::DialogOccurrenceState,
    raw_ring: pty_direct::RawVtRing,
    dialog_input_pending: bool,
    feedback_survey_state: crate::dialog::FeedbackSurveyState,
    last_live_output: Option<Instant>,
    prog: osc::ProgramStatus,
    shell: Option<ShellRt>,
}

struct ShellRt {
    tracker: osc::ShellTracker,
    start_cmd: Option<String>,
    created: Instant,
    suggest_key: Option<shell::SuggestKey>,
    suggest: Option<tmgr_ipc::api::ShellSuggest>,
}

#[derive(Default)]
struct OscFx {
    finished: Vec<osc::FinishedCmd>,
    start_cmd: Option<String>,
}

#[derive(Default)]
struct InputBook {
    sent_bytes: u64,
    sent_frames: u64,
    last: InputCredit,
    stalled: bool,
    heard: Option<Instant>,
}

impl InputBook {
    // A shim that failed a write stops reporting but keeps delivering input.
    fn link_silent(&self) -> bool {
        self.heard.is_some_and(|h| h.elapsed() > SHIM_LINK_SILENT)
    }

    fn outstanding(&self) -> (u64, u64) {
        (
            self.sent_bytes.saturating_sub(self.last.received_bytes) + self.last.queued_bytes,
            self.sent_frames.saturating_sub(self.last.received_frames) + self.last.queued_frames,
        )
    }

    fn has_room(&self, len: usize) -> bool {
        let (bytes, frames) = self.outstanding();
        bytes + len as u64 <= SHIM_INPUT_CAP as u64 && frames < SHIM_CREDIT_FRAMES
    }
}

type Book = Arc<(Mutex<InputBook>, Condvar)>;

fn input_room(
    queued_bytes: &AtomicUsize,
    queued_frames: &AtomicUsize,
    book: Option<&InputBook>,
    len: usize,
) -> bool {
    let frames = queued_frames.load(Ordering::SeqCst);
    match book {
        Some(b) if !b.link_silent() => b.has_room(len) && frames < SHIM_INPUT_FRAMES,
        _ => {
            queued_bytes.load(Ordering::SeqCst) + len <= SHIM_INPUT_CAP
                && frames < SHIM_INPUT_FRAMES
        }
    }
}

fn input_left_link(
    queued_bytes: &AtomicUsize,
    queued_frames: &AtomicUsize,
    credit: Option<&Book>,
    len: usize,
) {
    queued_bytes.fetch_sub(len, Ordering::SeqCst);
    queued_frames.fetch_sub(1, Ordering::SeqCst);
    if let Some(book) = credit {
        let _held = lock(&book.0);
        book.1.notify_all();
    }
}

struct ShimLink {
    tx: SyncSender<Frame>,
    queued_bytes: Arc<AtomicUsize>,
    queued_frames: Arc<AtomicUsize>,
    credit: Option<Book>,
}

impl ShimLink {
    fn spawn(stream: &UnixStream, credit: Option<Book>) -> io::Result<ShimLink> {
        let mut out = stream.try_clone()?;
        out.set_write_timeout(Some(SHIM_WRITE_TIMEOUT))?;
        let (tx, rx) = mpsc::sync_channel::<Frame>(SHIM_QUEUE);
        let queued_bytes = Arc::new(AtomicUsize::new(0));
        let queued_frames = Arc::new(AtomicUsize::new(0));
        let (b, f, book) = (queued_bytes.clone(), queued_frames.clone(), credit.clone());
        thread::spawn(move || {
            while let Ok(frame) = rx.recv() {
                let input_len = match &frame {
                    Frame::Bin(bin) if bin.tag == TAG_INPUT => Some(bin.data.len()),
                    _ => None,
                };
                let res = write_frame(&mut out, &frame);
                if let Some(n) = input_len {
                    input_left_link(&b, &f, book.as_ref(), n);
                }
                if res.is_err() {
                    let _ = out.shutdown(std::net::Shutdown::Both);
                    break;
                }
            }
        });
        Ok(ShimLink {
            tx,
            queued_bytes,
            queued_frames,
            credit,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ResolveDialogErr {
    Expired,
    Stale(String),
    Busy(String),
    Invalid(String),
    Forbidden(String),
}

pub(super) struct PresenceCheck {
    pub proof: tmgr_ipc::chat::DialogPresenceProof,
    pub key: Option<PinnedKey>,
    pub trust: TrustStatus,
    pub ids: crate::permit::remote::RunnerIds,
    pub sender_fp: Option<String>,
    pub now_ms: Option<u64>,
}

struct FixedTrust(TrustStatus);

impl TrustView for FixedTrust {
    fn status(&self, _: &str, _: &str) -> TrustStatus {
        self.0
    }
}

pub(super) struct PresenceCtx {
    pub runner_id: String,
    pub runner_fp: String,
    pub fps: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DialogSender {
    LocalCli,
    LocalDesktop,
    RemoteDesktop,
    RemoteMobile { ack: bool },
}

impl DialogSender {
    fn remote(kind: Option<PermitSenderKind>, ack: bool) -> Self {
        match kind {
            Some(PermitSenderKind::Mobile) => DialogSender::RemoteMobile { ack },
            _ => DialogSender::RemoteDesktop,
        }
    }

    fn client(self) -> &'static str {
        match self {
            DialogSender::LocalCli => CLIENT_CLI,
            DialogSender::LocalDesktop => "desktop",
            DialogSender::RemoteDesktop | DialogSender::RemoteMobile { .. } => {
                chat_api::REMOTE_CLIENT
            }
        }
    }

    fn dangerous_refusal(self, policy: DesktopPolicy) -> Option<&'static str> {
        match self {
            DialogSender::LocalCli | DialogSender::RemoteMobile { ack: true } => None,
            DialogSender::RemoteMobile { ack: false } => {
                Some("this prompt is marked dangerous; confirm it again")
            }
            DialogSender::LocalDesktop | DialogSender::RemoteDesktop => match policy {
                DesktopPolicy::All => None,
                DesktopPolicy::Presence => Some(
                    "this prompt is marked dangerous; confirm it with Touch ID in the Manager, set up desktop approvals in Manager chat settings, or answer it on the phone or in the terminal",
                ),
                _ => Some(
                    "this prompt is marked dangerous; answer it on the phone or in the terminal, or set Desktop may answer to All in Manager chat settings",
                ),
            },
        }
    }
}

#[derive(Default)]
struct Cards {
    first_seen: Option<(String, Instant)>,
    answered: Option<String>,
    consumed: Option<(u64, u64)>,
    last_hook: Option<permit::HookEvent>,
}

const CARD_ARM: Duration = Duration::from_millis(300);
const CARD_ARM_MAX: Duration = Duration::from_secs(60);

/// `TMGR_CARD_ARM_MS` can only lengthen the arming window, never shorten it.
fn card_arm() -> Duration {
    static ARM: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
    *ARM.get_or_init(|| parse_card_arm(std::env::var("TMGR_CARD_ARM_MS").ok().as_deref()))
}

fn parse_card_arm(raw: Option<&str>) -> Duration {
    raw.and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(CARD_ARM, |ms| {
            Duration::from_millis(ms).clamp(CARD_ARM, CARD_ARM_MAX)
        })
}
const STAT_FRESH: Duration = Duration::from_secs(1);

struct ReplyBudget {
    window: Instant,
    used: u32,
}

struct Session {
    id: String,
    dir: PathBuf,
    hub: Arc<Hub>,
    inner: Mutex<Inner>,
    worklog: worklog::Log,
    version: AtomicU64,
    shim: Mutex<Option<ShimLink>>,
    replies: Mutex<ReplyBudget>,
    drop_logged: AtomicBool,
    input_dropped: AtomicBool,
    meta_lock: Mutex<()>,
    sig_seq: AtomicU64,
    sig_acks: Mutex<HashMap<u64, bool>>,
    revoking: AtomicBool,
    retrying: AtomicBool,
    helper: PathBuf,
    aw_next: AtomicU64,
    aw_busy: Arc<AtomicBool>,
    aw_pending: Mutex<Option<agentwork::Intent>>,
    proxy: Mutex<Option<crate::egress::Proxy>>,
    artifact_sock: Mutex<Option<artifactsock::ArtifactSocket>>,
    artifact_gate: Mutex<()>,
    halted: AtomicBool,
    foreign_input: AtomicBool,
    resuming: AtomicBool,
    cp: checkpoints::Cp,
    home: PathBuf,
    fg: Mutex<Option<(i32, Instant)>>,
    leader: crate::agentid::LeaderCache,
    cards: Mutex<Cards>,
    team_stop: Mutex<Option<(Instant, Instant)>>,
    foreign_gen: AtomicU64,
    working_seen: AtomicU64,
    effort_busy: AtomicBool,
    history: crate::shell_history::ShellHistory,
    suggest_slot: Arc<SuggestSlot>,
}

fn write_meta(dir: &Path, meta: &Meta) {
    if let Ok(bytes) = serde_json::to_vec(meta) {
        let _ = write_atomic(&dir.join("meta.json"), &bytes);
    }
}

const REVOKING_MARK: &str = "revoking";
const REVOKE_WAIT: Duration = Duration::from_secs(2);

fn finish_seeds(sdir: &Path, id: &str) {
    let (sdir, id) = (sdir.to_path_buf(), id.to_string());
    thread::spawn(move || {
        for line in finish_guards(&sdir) {
            log(&format!("session {id}: {line}"));
        }
    });
}

fn finish_guards(sdir: &Path) -> Vec<String> {
    let mut lines = seedguard::finish(sdir);
    lines.extend(objectmodes::finish(sdir));
    lines
}

fn terminate(s: &Session) -> bool {
    s.mark_revoking();
    let confirmed = s.kill_via_shim(Instant::now() + REVOKE_WAIT);
    if confirmed {
        s.mark_revoked();
    } else {
        log(&format!(
            "session {} revocation pending: the shim did not confirm the exit",
            s.id
        ));
    }
    confirmed
}

fn is_interrupted(s: &State) -> bool {
    s.kind == StateKind::Exited && s.detail.as_deref() == Some("interrupted")
}

fn interrupted_state() -> State {
    State {
        kind: StateKind::Exited,
        since_ms: now_ms(),
        detail: Some("interrupted".into()),
        exit_code: None,
    }
}

impl Session {
    fn effective(&self, i: &Inner) -> State {
        let s = i.fixed.clone().unwrap_or_else(|| i.det.state().clone());
        if !self.revoking.load(Ordering::SeqCst) {
            return s;
        }
        let s = if is_interrupted(&s) {
            i.det.state().clone()
        } else {
            s
        };
        if s.kind != StateKind::Exited {
            State {
                detail: Some("revoking".into()),
                ..s
            }
        } else {
            s
        }
    }

    fn team(&self) -> Option<TeamLink> {
        lock(&self.inner).meta.team.clone()
    }

    fn state(&self) -> State {
        let i = lock(&self.inner);
        self.effective(&i)
    }

    fn info(&self) -> SessionInfo {
        let i = lock(&self.inner);
        let m = &i.meta;
        SessionInfo {
            kind: m.kind,
            program_status: Some(i.prog.records())
                .filter(|r| !r.is_empty())
                .map(|r| r.iter().map(program_record).collect()),
            shell: i.shell.as_ref().map(|sh| shell_state(sh, &i.screen, false)),
            manager: m.manager,
            team: m.team.clone(),
            agent_session_id: m.agent_session_id.clone(),
            limit: m.limit.clone(),
            handoff_from: m.handoff_from.clone(),
            managed: m.start_key.is_some() || m.multi,
            id: m.id.clone(),
            name: m.name.clone(),
            argv: m.argv.clone(),
            cwd: m.cwd.clone(),
            profile: m.profile.clone(),
            state: self.effective(&i),
            created_ms: m.created_ms,
            cols: m.cols,
            rows: m.rows,
            shim_pid: m.shim_pid,
            child_pid: m.child_pid,
            task: m.task,
            bundle_sha256: m.bundle_sha256.clone(),
            origin: m.origin.clone(),
            permission_mode: m.permission_mode.clone(),
            resumed_from: m.resumed_from.clone(),
            human_s: None,
            no_sandbox: m.no_sandbox,
            checkpoints: self.cp_info(&i),
            permission_cards: m.permission_cards,
        }
    }

    fn start_key(&self) -> Option<(String, String)> {
        let i = lock(&self.inner);
        Some((i.meta.start_key.clone()?, i.meta.start_hash.clone()?))
    }

    fn run_status(&self) -> RunStatus {
        let alive = self.has_shim();
        let i = lock(&self.inner);
        let state = self.effective(&i);
        let exited = state.kind == StateKind::Exited;
        RunStatus {
            id: i.meta.id.clone(),
            alive: alive && !exited,
            state: state.kind,
            exit_code: state.exit_code.filter(|_| exited),
            signal: i.meta.exit_signal,
            started_ms: i.meta.created_ms,
            ended_ms: exited.then_some(state.since_ms),
        }
    }

    fn text(&self, lines: Option<u32>) -> SessionText {
        let mut i = lock(&self.inner);
        let (rows, cols, scroll_max, mut lines, mut wrapped) =
            i.screen.text_lines(lines.map(|n| n as usize));
        cap_text(&mut lines, &mut wrapped, MAX_TEXT_BYTES);
        SessionText {
            id: i.meta.id.clone(),
            rows,
            cols,
            lines,
            wrapped,
            scroll_max,
        }
    }

    fn holds_cwd(&self, id: (u64, u64), path: &Path) -> Option<bool> {
        let i = lock(&self.inner);
        if i.meta.kind == Some(SessionKind::Shell) {
            return None;
        }
        let same = match i.meta.cwd_id {
            Some(h) => h == id,
            None => Path::new(&i.meta.cwd) == path,
        };
        same.then_some(i.meta.bundled)
    }

    fn recover_old_meta(&self) {
        {
            let mut i = lock(&self.inner);
            if i.meta.bundle_sha256.is_some() {
                i.meta.bundled = true;
            }
        }
        self.persist();
    }

    fn identity_unknown(&self) -> bool {
        !self.is_exited() && {
            let i = lock(&self.inner);
            i.meta.cwd_id.is_none() && i.meta.kind != Some(SessionKind::Shell)
        }
    }

    fn is_shell(&self) -> bool {
        lock(&self.inner).meta.kind == Some(SessionKind::Shell)
    }

    fn adopt_cwd_id(&self, hello: &ShimHello) {
        if let (Some(dev), Some(ino)) = (hello.cwd_dev, hello.cwd_ino) {
            lock(&self.inner).meta.cwd_id = Some((dev, ino));
            self.persist();
        }
    }

    fn awaiting_exit(&self) -> bool {
        let i = lock(&self.inner);
        let s = i.fixed.clone().unwrap_or_else(|| i.det.state().clone());
        s.kind != StateKind::Exited || is_interrupted(&s)
    }

    fn is_exited(&self) -> bool {
        self.state().kind == StateKind::Exited
    }

    fn install_artifact_sock(&self, sock: artifactsock::ArtifactSocket) {
        *lock(&self.artifact_sock) = Some(sock);
        if self.is_exited() {
            let dropped = lock(&self.artifact_sock).take();
            drop(dropped);
        }
    }

    fn persist(&self) {
        let _g = lock(&self.meta_lock);
        let meta = lock(&self.inner).meta.clone();
        write_meta(&self.dir, &meta);
    }

    fn publish(&self, states: Vec<State>) {
        let Some(last) = states.last().cloned() else {
            return;
        };
        let (task, origin) = {
            let mut i = lock(&self.inner);
            i.meta.last_state = Some(last);
            (i.meta.task, i.meta.origin.clone())
        };
        self.persist();
        self.cp_note(&states);
        if states.iter().any(|s| s.kind == StateKind::Working) {
            self.working_seen.fetch_add(1, Ordering::SeqCst);
        }
        if states.iter().any(|s| s.kind == StateKind::Exited) {
            let _gate = lock(&self.artifact_gate);
            drop(_gate);
            let sock = lock(&self.artifact_sock).take();
            drop(sock);
        }
        for state in states {
            self.hub.broadcast(to_json(&EventMsg {
                session: self.id.clone(),
                state: state.clone(),
                task,
                origin: origin.clone(),
            }));
            self.worklog.record(&state);
        }
    }

    fn change(&self, f: impl FnOnce(&mut Inner, u64, &mut Vec<State>)) {
        let mut out = Vec::new();
        {
            let mut i = lock(&self.inner);
            if i.fixed.is_none() {
                f(&mut i, now_ms(), &mut out);
            }
        }
        self.publish(out);
    }

    fn shim_tx(&self) -> Option<SyncSender<Frame>> {
        lock(&self.shim).as_ref().map(|l| l.tx.clone())
    }

    fn shim_msg(&self, msg: &ToShim) {
        let Some(tx) = self.shim_tx() else { return };
        let Ok(v) = serde_json::to_value(msg) else {
            return;
        };
        let frame = Frame::Json(v);
        match msg {
            ToShim::Resize { .. } | ToShim::Signal { .. } => {
                let _ = tx.try_send(frame);
            }
            _ => {
                let _ = tx.send(frame);
            }
        }
    }

    fn shim_input(&self, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return true;
        }
        let g = lock(&self.shim);
        let Some(link) = g.as_ref() else { return false };
        let mut book = link.credit.as_ref().map(|c| lock(&c.0));
        if !input_room(
            &link.queued_bytes,
            &link.queued_frames,
            book.as_deref(),
            bytes.len(),
        ) {
            return false;
        }
        link.queued_bytes.fetch_add(bytes.len(), Ordering::SeqCst);
        link.queued_frames.fetch_add(1, Ordering::SeqCst);
        let frame = Frame::Bin(BinFrame {
            tag: TAG_INPUT,
            session: self.id.clone(),
            data: bytes.to_vec(),
        });
        if link.tx.try_send(frame).is_err() {
            link.queued_bytes.fetch_sub(bytes.len(), Ordering::SeqCst);
            link.queued_frames.fetch_sub(1, Ordering::SeqCst);
            return false;
        }
        if let Some(b) = &mut book {
            b.sent_bytes += bytes.len() as u64;
            b.sent_frames += 1;
        }
        true
    }

    fn wait_input_room(&self, len: usize) {
        let Some((book, queued_bytes, queued_frames)) = lock(&self.shim).as_ref().and_then(|l| {
            l.credit
                .clone()
                .map(|c| (c, l.queued_bytes.clone(), l.queued_frames.clone()))
        }) else {
            return;
        };
        let deadline = Instant::now() + ATTACH_INPUT_WAIT;
        let mut b = lock(&book.0);
        while !b.stalled && !input_room(&queued_bytes, &queued_frames, Some(&b), len) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                b.stalled = !b.link_silent() && !b.has_room(len);
                log(&format!(
                    "session {} input is stalled; dropping attach input",
                    self.id
                ));
                return;
            }
            b = book
                .1
                .wait_timeout(b, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    fn reply_allowed(&self) -> bool {
        let mut b = lock(&self.replies);
        if b.window.elapsed() >= Duration::from_secs(1) {
            b.window = Instant::now();
            b.used = 0;
        }
        b.used += 1;
        b.used <= MAX_REPLIES_PER_SEC
    }

    fn has_shim(&self) -> bool {
        lock(&self.shim).is_some()
    }

    fn raw_vt_resync_snapshot(&self) -> (Vec<u8>, u64) {
        let (head, raw_snap) = {
            let mut i = lock(&self.inner);
            (
                i.raw_ring.safe_head(),
                i.screen.raw_resync_snapshot(
                    crate::screen::RAW_RESYNC_SCROLLBACK_LINES,
                    crate::screen::RAW_RESYNC_SCROLLBACK_MAX_BYTES,
                ),
            )
        };
        let mut sanitizer = tmgr_ipc::pty_relay::VtSanitizer::new();
        (sanitizer.push(&raw_snap), head)
    }

    fn raw_vt_since(&self, cursor: u64) -> pty_direct::RawRead {
        lock(&self.inner).raw_ring.read_since(cursor)
    }

    fn feed(&self, bytes: &[u8], live: bool) {
        let mut replies = Vec::new();
        let mut fx = OscFx::default();
        let mut job = None;
        self.change(|i, now, out| {
            if !bytes.is_empty() {
                i.raw_ring.push(bytes);
            }
            let mut r = i.screen.feed(bytes);
            let events = std::mem::take(&mut r.osc);
            if !events.is_empty() {
                apply_osc(i, events, (now, live), &mut fx, out);
            }
            job = refresh_suggest(i);
            if !r.sync_active {
                i.sync_since = None;
            } else if r.sync_opened {
                i.sync_since = Some(Instant::now());
            }
            if !r.cursor_hidden {
                i.hidden_since = None;
            } else if r.cursor_hidden_opened {
                i.hidden_since = Some(Instant::now());
            }
            if live {
                if !bytes.is_empty() {
                    i.last_live_output = Some(Instant::now());
                }
                replies = r.replies;
                if !Self::is_mid_frame(i, Instant::now()) {
                    i.dialog_input_pending = false;
                    let detected = crate::dialog::detect_dialog_screen(
                        self.effective_profile(i).as_deref(),
                        i.screen.vt_screen(),
                        &i.meta.cwd,
                    );
                    i.dialog_state.observe(&self.id, detected);
                }
                out.extend(i.det.on_output(now));
                if r.bell || r.notify {
                    out.extend(i.det.on_bell(now));
                }
            } else if !bytes.is_empty() {
                i.last_live_output = None;
                i.feedback_survey_state.mark_replayed();
                out.extend(i.det.on_output(now));
            }
            if let Some(m) = &i.matcher {
                let blocked = m
                    .check(&i.screen.bottom_text(10))
                    .filter(|(rule, _)| rule.starts_with("blocked"));
                match blocked.or_else(|| m.check(&i.screen.bottom_text_without_ghosts(10))) {
                    Some((rule, line)) if rule.starts_with("blocked") => {
                        out.extend(i.det.on_idle(now, false));
                        out.extend(i.det.on_blocked(now, &rule, &line))
                    }
                    found => {
                        out.extend(i.det.on_idle(now, found.is_some()));
                        out.extend(i.det.on_unblocked(now))
                    }
                }
            }
        });
        self.version.fetch_add(1, Ordering::SeqCst);
        if let Some(key) = job {
            self.suggest_slot.enqueue(key);
        }
        for f in fx.finished {
            let entry = crate::shell_history::Entry {
                command: f.command,
                cwd: f.cwd,
                exit: f.exit,
                started_ms: f.started_ms,
                duration_ms: f.duration_ms,
                session: self.id.clone(),
            };
            if let Err(e) = self.history.append(entry) {
                log(&format!(
                    "session {}: shell history not saved: {e}",
                    self.id
                ));
            }
        }
        if let Some(cmd) = fx.start_cmd {
            self.type_start_command(&cmd);
        }
        if live {
            self.watch_limit(None);
            self.maybe_auto_skip_feedback_survey();
        }
        for reply in replies {
            if self.reply_allowed() {
                let _ = self.shim_input(&reply);
            }
        }
    }

    fn shim_input_if_idle(&self, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return true;
        }
        let g = lock(&self.shim);
        let Some(link) = g.as_ref() else {
            return false;
        };
        let mut book = link.credit.as_ref().map(|c| lock(&c.0));
        let idle = match &book {
            Some(b) if !b.link_silent() => b.outstanding().1 == 0,
            _ => link.queued_frames.load(Ordering::SeqCst) == 0,
        };
        if !idle
            || !input_room(
                &link.queued_bytes,
                &link.queued_frames,
                book.as_deref(),
                bytes.len(),
            )
        {
            return false;
        }
        link.queued_bytes.fetch_add(bytes.len(), Ordering::SeqCst);
        link.queued_frames.fetch_add(1, Ordering::SeqCst);
        let frame = Frame::Bin(BinFrame {
            tag: TAG_INPUT,
            session: self.id.clone(),
            data: bytes.to_vec(),
        });
        if link.tx.try_send(frame).is_err() {
            link.queued_bytes.fetch_sub(bytes.len(), Ordering::SeqCst);
            link.queued_frames.fetch_sub(1, Ordering::SeqCst);
            return false;
        }
        if let Some(b) = &mut book {
            b.sent_bytes += bytes.len() as u64;
            b.sent_frames += 1;
        }
        true
    }

    fn maybe_auto_skip_feedback_survey(&self) {
        let now = Instant::now();
        let cards = lock(&self.cards);
        let mut i = lock(&self.inner);
        let state_kind = self.effective(&i).kind;
        if state_kind == StateKind::Exited || !self.has_shim() {
            return;
        }
        if Self::is_mid_frame(&i, now) {
            i.feedback_survey_state.cancel_absence();
            return;
        }
        let Some(last_live_output) = i.last_live_output else {
            return;
        };
        // Hold fg across profile resolution, detection, and enqueue so foreground cannot switch
        // between inspecting the screen and sending '0' (lock order: cards -> inner -> fg -> shim).
        let fg_guard = lock(&self.fg);
        let Some((pg, at)) = *fg_guard else {
            return;
        };
        if at.elapsed() > STAT_FRESH {
            return;
        }
        let profile: String = if let Some(p) = &i.meta.profile {
            if !u32::try_from(pg).is_ok_and(|pid| pid == i.meta.child_pid) {
                return;
            }
            p.clone()
        } else {
            let Some(p) = self.leader.profile(pg) else {
                return;
            };
            p.to_string()
        };
        let detected =
            crate::dialog::detect_feedback_survey_screen(Some(&profile), i.screen.vt_screen());
        let Some(survey) = detected else {
            let normal_prompt = state_kind == StateKind::Waiting
                && crate::dialog::screen_shows_normal_prompt(Some(&profile), i.screen.vt_screen());
            i.feedback_survey_state.observe_absent(normal_prompt, now);
            return;
        };
        i.feedback_survey_state.cancel_absence();
        let (_, _, _, history_lines, _) = i.screen.text_lines(Some(usize::MAX));
        if crate::dialog::has_disqualifying_history_before_survey(&history_lines) {
            i.feedback_survey_state.observe_absent(false, now);
            return;
        }
        let visible_rows = usize::from(i.meta.rows).max(10);
        let has_draft = i
            .matcher
            .as_ref()
            .is_some_and(|m| m.draft_in(&i.screen.bottom_text_without_ghosts(visible_rows)));
        if !matches!(state_kind, StateKind::Waiting | StateKind::Blocked)
            || has_draft
            || self.has_answerable_permit_locked(&cards, &mut i)
            || i.submit_pending.is_some()
            || i.dialog_input_pending
            || i.dialog_state.has_open_dialog()
            || crate::dialog::detect_dialog_screen(
                Some(&profile),
                i.screen.vt_screen(),
                &i.meta.cwd,
            )
            .is_some()
        {
            return;
        }
        let input_gen = self.foreign_gen.load(Ordering::SeqCst);
        if !i
            .feedback_survey_state
            .ready_to_skip(&survey, last_live_output, input_gen, now)
        {
            return;
        }
        if !self.reply_allowed() {
            return;
        }
        if self.shim_input_if_idle(survey.skip_keys) {
            self.foreign_gen.fetch_add(1, Ordering::SeqCst);
            i.feedback_survey_state.mark_sent(survey.kind, now);
            log(&format!(
                "session {}: auto-skipped {} feedback survey",
                self.id, survey.kind
            ));
        }
        drop(fg_guard);
    }

    fn type_start_command(&self, cmd: &str) {
        let mut bytes = cmd.as_bytes().to_vec();
        bytes.push(b'\r');
        self.shim_input(&bytes);
    }

    fn start_command_due(&self) -> Option<String> {
        let mut i = lock(&self.inner);
        let sh = i.shell.as_mut()?;
        if sh.created.elapsed() >= SHELL_START_COMMAND_WAIT {
            sh.start_cmd.take()
        } else {
            None
        }
    }

    fn watch_limit(&self, exit: Option<Option<i32>>) {
        let mut hit = None;
        let mut hit_at = 0;
        {
            let mut i = lock(&self.inner);
            if i.meta.limit.is_some() {
                return;
            }
            let Some(profile) = i.meta.profile.clone() else {
                return;
            };
            let found = limit::detect(&profile, &i.screen.bottom_text(12));
            match (found, exit) {
                (Some(line), Some(code)) if code != Some(0) => hit = Some(line),
                (Some(line), None) => {
                    let first = *i.limit_first.get_or_insert_with(Instant::now);
                    if first.elapsed() >= LIMIT_CONFIRM {
                        hit = Some(line);
                    }
                }
                (None, _) | (Some(_), Some(_)) => i.limit_first = None,
            }
            if let Some(line) = &hit {
                hit_at = now_ms();
                i.meta.limit = Some(tmgr_ipc::api::LimitHit {
                    line: line.clone(),
                    at_ms: hit_at,
                });
            }
        }
        if let Some(line) = &hit {
            let profile = lock(&self.inner).meta.profile.clone().unwrap_or_default();
            crate::usage_sync::spawn(
                &self.helper,
                Some(&crate::usage_sync::Hit {
                    profile: &profile,
                    line,
                    at_ms: hit_at,
                }),
            );
        }
        if hit.is_some() {
            self.persist();
            self.version.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn card_agent(&self) -> Option<permit::Agent> {
        let i = lock(&self.inner);
        i.meta
            .profile
            .as_deref()
            .and_then(permit::agent_of)
            .filter(|_| i.meta.permission_cards)
    }

    fn newest_hook(&self, consumed: Option<(u64, u64)>) -> Option<permit::HookEvent> {
        let ev = spool::newest(&self.home, &self.id)?;
        let key = spool::order(&ev.id)?;
        consumed.is_none_or(|c| key > c).then_some(ev)
    }

    fn fresh_foreground_is_agent(&self, i: &Inner) -> Option<bool> {
        let (pg, at) = (*lock(&self.fg))?;
        (at.elapsed() <= STAT_FRESH).then(|| {
            if i.meta.profile.is_some() {
                u32::try_from(pg).is_ok_and(|p| p == i.meta.child_pid)
            } else {
                self.leader.profile(pg).is_some()
            }
        })
    }

    fn effective_profile(&self, i: &Inner) -> Option<String> {
        if let Some(p) = &i.meta.profile {
            return Some(p.clone());
        }
        match *lock(&self.fg) {
            Some((pg, at)) if at.elapsed() <= STAT_FRESH => self.leader.profile(pg),
            Some(_) => None,
            None => {
                let argv0 = i.meta.argv.first().map_or("", String::as_str);
                crate::agentid::profile_of(argv0, &i.meta.argv)
            }
        }
        .map(str::to_string)
    }

    fn foreground_is_agent(&self) -> bool {
        let i = lock(&self.inner);
        self.fresh_foreground_is_agent(&i) == Some(true)
    }

    fn card(&self) -> Option<PermissionCard> {
        let agent = self.card_agent()?;
        let mut c = lock(&self.cards);
        let hook = self
            .newest_hook(c.consumed)
            .or_else(|| c.answered.is_some().then(|| c.last_hook.clone()).flatten());
        let (rows, cwd) = {
            let mut i = lock(&self.inner);
            (i.screen.text_lines(None).3, i.meta.cwd.clone())
        };
        let fg = self.foreground_is_agent();
        let base = PermissionCard {
            session: self.id.clone(),
            agent: agent.name().into(),
            ..PermissionCard::default()
        };
        let Some(ev) = Eval::new(&self.id, &cwd, agent, &rows, hook) else {
            c.first_seen = None;
            c.answered = None;
            let state = self.state();
            let detail = state.detail.filter(|d| {
                state.kind == StateKind::Blocked && !d.to_lowercase().contains("trust this folder")
            })?;
            return Some(PermissionCard {
                id: permit::digest(&[&self.id, &detail]),
                text: permit::clean_text(&detail),
                why_not: Some("open the pane to answer".into()),
                ..base
            });
        };
        if c.first_seen.as_ref().is_none_or(|(id, _)| *id != ev.id) {
            c.first_seen = Some((ev.id.clone(), Instant::now()));
        }
        let waited = c
            .first_seen
            .as_ref()
            .map_or(Duration::ZERO, |(_, t)| t.elapsed());
        let why_not = if c.answered.as_deref() == Some(&ev.id) {
            Some("answered".to_string())
        } else if let permit::Verdict::ViewOnly(why) = ev.verdict {
            Some(why.to_string())
        } else if !fg {
            Some("another process is in the foreground".to_string())
        } else {
            None
        };
        Some(PermissionCard {
            id: ev.id.clone(),
            tool: ev.tool(),
            text: ev.text(),
            path: ev.path(),
            reason: ev.reason(),
            from: ev.from(),
            warning: ev.warning(),
            danger: ev.danger.iter().map(|d| d.to_string()).collect(),
            can_answer: why_not.is_none(),
            why_not,
            always_label: ev.always_label(),
            armed_in_ms: card_arm().saturating_sub(waited).as_millis() as u64,
            ..base
        })
    }

    fn answer_card(&self, client: &str, a: &PermissionAnswer) -> Result<(), ApiErr> {
        let agent = self
            .card_agent()
            .ok_or_else(|| refused("permission cards are off for this session"))?;
        let mut c = lock(&self.cards);
        if c.answered.as_deref() == Some(&a.card) {
            return Err(refused("this prompt was already answered"));
        }
        let hook = self.newest_hook(c.consumed);
        let (rows, cwd) = {
            let mut i = lock(&self.inner);
            (i.screen.text_lines(None).3, i.meta.cwd.clone())
        };
        let ev = Eval::new(&self.id, &cwd, agent, &rows, hook)
            .ok_or_else(|| refused("the prompt is no longer on screen"))?;
        if ev.id != a.card {
            return Err(refused("the prompt changed since the card was shown"));
        }
        if let permit::Verdict::ViewOnly(why) = ev.verdict {
            return Err(refused(why));
        }
        if !self.foreground_is_agent() {
            return Err(refused(REFUSED_FOREGROUND));
        }
        let first = match &c.first_seen {
            Some((id, t)) if *id == ev.id => *t,
            _ => {
                c.first_seen = Some((ev.id.clone(), Instant::now()));
                return Err(refused(REFUSED_JUST_SHOWN));
            }
        };
        if first.elapsed() < card_arm() {
            return Err(refused(REFUSED_JUST_SHOWN));
        }
        let choice = match a.choice {
            PermissionChoice::Yes => permit::Choice::Yes,
            PermissionChoice::Always => permit::Choice::Always,
            PermissionChoice::No => permit::Choice::No,
        };
        let key = ev.key(choice, a.confirmed).map_err(refused)?;
        self.note_input_from(client);
        if !self.input(&key) {
            return Err(api(
                ErrorCode::Busy,
                "input queue full; the agent is not reading its input",
            ));
        }
        c.answered = Some(ev.id.clone());
        if let Some(h) = &ev.hook {
            c.consumed = spool::order(&h.id);
            c.last_hook = Some(h.clone());
            spool::remove(&self.home, &self.id, &h.id);
        }
        Ok(())
    }

    fn has_answerable_permit_locked(&self, cards: &Cards, i: &mut Inner) -> bool {
        if !i.meta.permission_cards {
            return false;
        }
        let Some(agent) = i.meta.profile.as_deref().and_then(permit::agent_of) else {
            return false;
        };
        let fg = lock(&self.fg).is_some_and(|(pg, at)| {
            at.elapsed() <= STAT_FRESH && u32::try_from(pg).is_ok_and(|p| p == i.meta.child_pid)
        });
        if !fg {
            return false;
        }
        let hook = self.newest_hook(cards.consumed).or_else(|| {
            cards
                .answered
                .is_some()
                .then(|| cards.last_hook.clone())
                .flatten()
        });
        let rows = i.screen.text_lines(None).3;
        let cwd = i.meta.cwd.clone();
        let Some(ev) = Eval::new(&self.id, &cwd, agent, &rows, hook) else {
            return false;
        };
        ev.verdict == permit::Verdict::Approvable
    }

    pub(super) fn active_dialog(&self) -> Option<tmgr_ipc::chat::InteractiveDialog> {
        self.active_dialog_with(None, 0)
    }

    pub(super) fn active_dialog_with(
        &self,
        ctx: Option<&PresenceCtx>,
        now_ms: u64,
    ) -> Option<tmgr_ipc::chat::InteractiveDialog> {
        let cards = lock(&self.cards);
        let mut i = lock(&self.inner);
        if self.effective(&i).kind == StateKind::Exited
            || !self.has_shim()
            || Self::is_mid_frame(&i, Instant::now())
            || self.fresh_foreground_is_agent(&i) == Some(false)
        {
            return None;
        }
        if self.has_answerable_permit_locked(&cards, &mut i) {
            return None;
        }
        let detected = crate::dialog::detect_dialog_screen(
            self.effective_profile(&i).as_deref(),
            i.screen.vt_screen(),
            &i.meta.cwd,
        );
        let live = i.dialog_state.observe(&self.id, detected)?;
        let mut dialog = live.dialog;
        if let (true, Some(ctx)) = (dialog.dangerous, ctx) {
            if let Some((nonce, exp_ms)) = i.dialog_state.presence_nonce(live.generation, now_ms) {
                dialog.presence = Some(tmgr_ipc::chat::DialogPresence {
                    runner_id: ctx.runner_id.clone(),
                    runner_fp: ctx.runner_fp.clone(),
                    nonce,
                    exp_ms,
                    fps: ctx.fps.clone(),
                });
            }
        }
        Some(dialog)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_dialog(
        &self,
        dialog_id: &str,
        option_index: Option<u8>,
        cancel: Option<bool>,
        exp_ms: Option<u64>,
        sender: DialogSender,
        desktop_policy: DesktopPolicy,
        presence: Option<&PresenceCheck>,
    ) -> Result<(), ResolveDialogErr> {
        tmgr_ipc::chat::validate_resolve_dialog(dialog_id, option_index, cancel)
            .map_err(ResolveDialogErr::Invalid)?;
        let resolved_gen = {
            let cards = lock(&self.cards);
            let mut i = lock(&self.inner);
            if exp_ms.is_some_and(|e| now_ms() > e) {
                return Err(ResolveDialogErr::Expired);
            }
            if self.effective(&i).kind == StateKind::Exited || !self.has_shim() {
                return Err(ResolveDialogErr::Stale(
                    "session is no longer running".into(),
                ));
            }
            if self.fresh_foreground_is_agent(&i) == Some(false) {
                return Err(ResolveDialogErr::Stale(
                    "the interactive prompt is no longer open or was already resolved".into(),
                ));
            }
            if Self::is_mid_frame(&i, Instant::now()) {
                return Err(ResolveDialogErr::Busy(
                    "terminal frame is updating; try again in a moment".into(),
                ));
            }
            if self.has_answerable_permit_locked(&cards, &mut i) {
                return Err(ResolveDialogErr::Stale(
                    "a signed permission card is active for this prompt".into(),
                ));
            }
            let detected = crate::dialog::detect_dialog_screen(
                self.effective_profile(&i).as_deref(),
                i.screen.vt_screen(),
                &i.meta.cwd,
            );
            let Some(live) = i.dialog_state.observe(&self.id, detected) else {
                return Err(ResolveDialogErr::Stale(
                    "the interactive prompt is no longer open or was already resolved".into(),
                ));
            };
            if live.dialog.dialog_id != dialog_id {
                return Err(ResolveDialogErr::Stale(
                    "the interactive prompt changed since it was shown".into(),
                ));
            }
            let mut presence_used = false;
            if live.dialog.dangerous && cancel != Some(true) {
                if let Some(msg) = sender.dangerous_refusal(desktop_policy) {
                    let desktop = matches!(
                        sender,
                        DialogSender::LocalDesktop | DialogSender::RemoteDesktop
                    );
                    let (true, Some(check), Some(option)) = (
                        desktop && desktop_policy == DesktopPolicy::Presence,
                        presence,
                        option_index,
                    ) else {
                        return Err(ResolveDialogErr::Forbidden(msg.into()));
                    };
                    let Some((nonce, exp_ms)) =
                        i.dialog_state.current_presence_nonce(live.generation)
                    else {
                        return Err(ResolveDialogErr::Forbidden(msg.into()));
                    };
                    let record = DialogPresenceRecord {
                        user_id: check.ids.user_id.clone(),
                        runner_id: check.ids.runner_id.clone(),
                        runner_fp: check.ids.runner_fp.clone(),
                        session: self.id.clone(),
                        dialog_id: live.dialog.dialog_id.clone(),
                        option,
                        nonce,
                        exp_ms,
                    };
                    verify_dialog_presence(
                        &record,
                        &check.proof.device_fp,
                        &check.proof.sig,
                        check.key.as_ref(),
                        check.sender_fp.as_deref(),
                        &FixedTrust(check.trust),
                        check.now_ms.unwrap_or_else(now_ms),
                    )
                    .map_err(|e| {
                        ResolveDialogErr::Forbidden(format!(
                            "this prompt is marked dangerous; Touch ID was not accepted: {e}"
                        ))
                    })?;
                    presence_used = true;
                }
            }
            if !self.shim_queue_idle() || i.dialog_input_pending {
                return Err(ResolveDialogErr::Busy(
                    "terminal input is pending; wait for screen update".into(),
                ));
            }
            let keys = if cancel == Some(true) {
                live.cancel_keys.ok_or_else(|| {
                    ResolveDialogErr::Invalid("this prompt does not support cancel".into())
                })?
            } else {
                let idx = option_index
                    .ok_or_else(|| ResolveDialogErr::Invalid("missing option_index".into()))?
                    as usize;
                live.options
                    .get(idx)
                    .map(|o| o.resolve_keys.clone())
                    .ok_or_else(|| {
                        ResolveDialogErr::Invalid(
                            "option_index out of range for live prompt".into(),
                        )
                    })?
            };
            if !self.shim_input(&keys) {
                return Err(ResolveDialogErr::Busy(
                    "input queue full; the agent is not reading its input".into(),
                ));
            }
            self.foreign_gen.fetch_add(1, Ordering::SeqCst);
            i.dialog_input_pending = true;
            i.dialog_state.mark_resolved(live.generation);
            if presence_used {
                i.dialog_state.burn_presence();
            }
            live.generation
        };
        self.note_input_from(sender.client());
        self.change(|i, now, out| out.extend(i.det.on_input(now)));
        let deadline = Instant::now() + Duration::from_millis(350);
        while Instant::now() < deadline {
            if exp_ms.is_some_and(|e| now_ms() > e) {
                break;
            }
            if lock(&self.inner)
                .dialog_state
                .is_screen_cleared_or_changed(resolved_gen)
            {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    pub(super) fn interrupt_turn(&self, client: &str) -> Result<(), ApiErr> {
        let keys = {
            let i = lock(&self.inner);
            if self.effective(&i).kind == StateKind::Exited || !self.has_shim() {
                return Err(api(
                    ErrorCode::Other("conflict".into()),
                    "session is no longer running",
                ));
            }
            if self.effective(&i).kind != StateKind::Working {
                return Err(api(
                    ErrorCode::Other("conflict".into()),
                    "the agent is not working",
                ));
            }
            i.matcher
                .as_ref()
                .and_then(|m| m.interrupt_bytes())
                .ok_or_else(|| {
                    api(
                        ErrorCode::InvalidParams,
                        "this agent has no interrupt key; use stop",
                    )
                })?
        };
        if !self.shim_input(keys) {
            return Err(api(
                ErrorCode::Busy,
                "input queue full; the agent is not reading its input",
            ));
        }
        self.note_input_from(client);
        Ok(())
    }

    fn input_at_prompt(self: &Arc<Self>, bytes: &[u8], now: Instant) -> Result<(), ApiErr> {
        self.input_at_prompt_with_verify(
            bytes,
            now,
            submit_delay_for(bytes),
            SUBMIT_VERIFY_DELAY,
            |_| {},
        )
    }

    #[cfg(test)]
    fn input_at_prompt_after(
        self: &Arc<Self>,
        bytes: &[u8],
        now: Instant,
        delay: Duration,
    ) -> Result<(), ApiErr> {
        self.input_at_prompt_with_verify(bytes, now, delay, Duration::ZERO, |_| {})
    }

    fn input_at_prompt_noted(
        self: &Arc<Self>,
        bytes: &[u8],
        now: Instant,
        delay: Duration,
        done: impl FnOnce(u64) + Send + 'static,
    ) -> Result<(), ApiErr> {
        self.input_at_prompt_with_verify(bytes, now, delay, SUBMIT_VERIFY_DELAY, done)
    }

    fn input_at_prompt_with_verify(
        self: &Arc<Self>,
        bytes: &[u8],
        now: Instant,
        delay: Duration,
        verify_delay: Duration,
        done: impl FnOnce(u64) + Send + 'static,
    ) -> Result<(), ApiErr> {
        let (text, submit) = match bytes.strip_suffix(b"\r") {
            Some(text) => (text, true),
            None => (bytes, false),
        };
        let key = {
            let i = lock(&self.inner);
            let mid_turn = i
                .matcher
                .as_ref()
                .map_or(MidTurnSubmit::Enter, Matcher::mid_turn_submit);
            submit_key(mid_turn, self.effective(&i).kind)
        };
        let gate = self.write_gated(text, now, submit)?;
        if submit {
            let s = Arc::clone(self);
            let typed = typed_text(text);
            let wait_quiet = delay > SUBMIT_DELAY;
            thread::spawn(move || {
                thread::sleep(delay);
                if wait_quiet {
                    s.wait_for_screen_quiet(gate.foreign_gen);
                }
                match s.try_submit_key(
                    key,
                    &typed,
                    &gate.pre_generic_footer,
                    None,
                    gate.foreign_gen,
                ) {
                    SubmitOutcome::Sent(ver_at_submit) => {
                        if !verify_delay.is_zero() && !typed.is_empty() {
                            s.retry_submit_if_stuck(
                                key,
                                &typed,
                                &gate.pre_generic_footer,
                                gate.foreign_gen,
                                ver_at_submit,
                                verify_delay,
                            );
                        }
                    }
                    SubmitOutcome::DialogHeld => {
                        log(&format!(
                            "session {}: submit key held: a dialog opened after the text was typed",
                            s.id
                        ));
                    }
                    SubmitOutcome::Aborted => {
                        log(&format!(
                            "session {}: submit key skipped: session exited or user typed",
                            s.id
                        ));
                    }
                    SubmitOutcome::Failed | SubmitOutcome::Cleared => {
                        log(&format!("session {}: submit key not delivered", s.id));
                    }
                }
                s.clear_submit_pending(gate.token);
                done(s.foreign_gen());
            });
        } else {
            done(self.foreign_gen());
        }
        Ok(())
    }

    fn wait_for_screen_quiet(&self, expected_foreign_gen: u64) {
        let mut last_ver = self.version.load(Ordering::SeqCst);
        let mut quiet_since = Instant::now();
        let deadline = Instant::now() + SUBMIT_QUIET_CAP;
        while quiet_since.elapsed() < SUBMIT_QUIET_WINDOW {
            if self.is_exited() || self.foreign_gen() != expected_foreign_gen {
                return;
            }
            let now = Instant::now();
            if now >= deadline {
                return;
            }
            thread::sleep(SUBMIT_VERIFY_POLL.min(deadline - now));
            let ver = self.version.load(Ordering::SeqCst);
            if ver != last_ver {
                last_ver = ver;
                quiet_since = Instant::now();
            }
        }
    }

    fn retry_submit_if_stuck(
        &self,
        key: &[u8],
        typed: &str,
        pre_generic_footer: &[(usize, String)],
        expected_foreign_gen: u64,
        ver_at_submit: u64,
        verify_delay: Duration,
    ) {
        let deadline = Instant::now() + verify_delay;
        loop {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            thread::sleep(SUBMIT_VERIFY_POLL.min(deadline - now));
            if self.is_exited() || self.foreign_gen() != expected_foreign_gen {
                return;
            }
            let stuck = {
                let i = lock(&self.inner);
                self.draft_still_in_prompt_locked(&i, typed)
            };
            if !stuck {
                return;
            }
        }
        match self.try_submit_key(
            key,
            typed,
            pre_generic_footer,
            Some(ver_at_submit),
            expected_foreign_gen,
        ) {
            SubmitOutcome::Sent(_) => {
                log(&format!(
                    "session {}: pasted draft remained in prompt after submit; retried submit key once",
                    self.id
                ));
            }
            SubmitOutcome::DialogHeld => {
                log(&format!(
                    "session {}: submit retry held: a dialog opened",
                    self.id
                ));
            }
            SubmitOutcome::Cleared | SubmitOutcome::Aborted | SubmitOutcome::Failed => {}
        }
    }

    fn try_submit_key(
        &self,
        key: &[u8],
        typed: &str,
        pre_generic_footer: &[(usize, String)],
        retry_after_ver: Option<u64>,
        expected_foreign_gen: u64,
    ) -> SubmitOutcome {
        let outcome = {
            let mut i = lock(&self.inner);
            let cur_ver = self.version.load(Ordering::SeqCst);
            if self.effective(&i).kind == StateKind::Exited
                || self.foreign_gen() != expected_foreign_gen
            {
                SubmitOutcome::Aborted
            } else if self.dialog_open_after_locked(&mut i, typed, pre_generic_footer) {
                SubmitOutcome::DialogHeld
            } else if retry_after_ver.is_some() && !self.draft_still_in_prompt_locked(&i, typed) {
                SubmitOutcome::Cleared
            } else if retry_after_ver.is_some_and(|v| cur_ver <= v)
                || (retry_after_ver.is_some() && !self.shim_input_idle())
            {
                SubmitOutcome::Aborted
            } else if self.shim_input(key) {
                SubmitOutcome::Sent(cur_ver)
            } else {
                SubmitOutcome::Failed
            }
        };
        if matches!(outcome, SubmitOutcome::Sent(_)) && !key.is_empty() {
            self.change(|i, now, out| out.extend(i.det.on_input(now)));
        }
        outcome
    }

    fn shim_input_idle(&self) -> bool {
        lock(&self.shim).as_ref().is_some_and(|l| {
            let book = l.credit.as_ref().map(|c| lock(&c.0));
            match &book {
                Some(b) if !b.link_silent() => b.outstanding().1 == 0,
                _ => l.queued_frames.load(Ordering::SeqCst) == 0,
            }
        })
    }

    pub(crate) fn busy_code(&self) -> Option<&'static str> {
        lock(&self.inner).last_busy.map(chat::busy_code)
    }

    #[cfg(test)]
    fn dialog_open_after(&self, typed: &str) -> bool {
        let mut i = lock(&self.inner);
        self.dialog_open_after_locked(&mut i, typed, &[])
    }

    fn dialog_open_after_locked(
        &self,
        i: &mut Inner,
        typed: &str,
        pre_generic_footer: &[(usize, String)],
    ) -> bool {
        let mut lines = i.screen.bottom_text_without_ghosts(usize::MAX);
        let mut rows = i.screen.text_lines(None).3;
        let agent = i.meta.profile.as_deref().and_then(permit::agent_of);
        let mut kind = self.effective(i).kind;
        let parsed_dialog = agent.is_some_and(|a| permit::parse_dialog(a, &rows).is_some());
        let matched = exact_echo_range(&lines, typed, i.matcher.as_ref()).or_else(|| {
            if parsed_dialog {
                None
            } else {
                scrolled_echo_range_for(&lines, typed, i.matcher.as_ref())
            }
        });
        if let Some(range) = matched {
            if kind == StateKind::Blocked {
                kind = StateKind::Waiting;
            }
            for r in range {
                lines[r].clear();
                if r < rows.len() {
                    rows[r].clear();
                }
            }
        }
        screen_refusal_with_ignored(
            i.matcher.as_ref(),
            agent,
            kind,
            &lines,
            &rows,
            pre_generic_footer,
        ) == Some("blocked on a dialog")
    }

    fn draft_still_in_prompt_locked(&self, i: &Inner, typed: &str) -> bool {
        let Some(m) = i.matcher.as_ref() else {
            return false;
        };
        if typed.is_empty() {
            return false;
        }
        let lines = i.screen.bottom_text_without_ghosts(usize::MAX);
        let collapsed = |slice: &[String]| {
            typed.len() >= MIN_COLLAPSED_PASTE_CHARS
                && slice.iter().any(|l| collapsed_paste_marker().is_match(l))
        };
        let footer_only_below = |below: &[String], forbid_idle: bool| {
            let non_empty: Vec<&String> = below.iter().filter(|l| !l.trim().is_empty()).collect();
            non_empty.len() <= MAX_FOOTER_ROWS
                && (!forbid_idle || !m.idle_in(below))
                && non_empty
                    .iter()
                    .all(|l| is_composer_footer_row(l) && !m.draft_in(std::slice::from_ref(*l)))
        };
        if let Some(box_r) = prompt_box_range(&lines) {
            let below = &lines[*box_r.end() + 1..];
            if !footer_only_below(below, false) {
                return false;
            }
            let pbox = &lines[box_r];
            return !m.idle_in(pbox)
                && m.draft_in(pbox)
                && (echo_range(pbox, typed, Some(m)).is_some() || collapsed(pbox));
        }
        let range = echo_range(&lines, typed, Some(m)).or_else(|| {
            if typed.len() < MIN_COLLAPSED_PASTE_CHARS {
                return None;
            }
            lines
                .iter()
                .enumerate()
                .rev()
                .find(|&(idx, l)| {
                    collapsed_paste_marker().is_match(l) && m.draft_in(&lines[idx..=idx])
                })
                .map(|(idx, _)| idx..=idx)
        });
        let Some(range) = range else {
            return false;
        };
        if i.screen.row_leading_cell_dim(*range.start()) {
            return false;
        }
        footer_only_below(&lines[*range.end() + 1..], true)
    }

    pub(crate) fn foreign_gen(&self) -> u64 {
        self.foreign_gen.load(Ordering::SeqCst)
    }

    fn clear_submit_pending(&self, token: Option<Instant>) {
        let mut i = lock(&self.inner);
        if token.is_some() && i.submit_pending == token {
            i.submit_pending = None;
        }
    }

    #[cfg(test)]
    fn write_at_prompt(&self, bytes: &[u8], now: Instant) -> Result<(), ApiErr> {
        self.write_gated(bytes, now, false).map(|_| ())
    }

    fn write_gated(&self, bytes: &[u8], now: Instant, submit: bool) -> Result<WriteGate, ApiErr> {
        let mut token = None;
        let foreign_gen;
        let pre_generic_footer;
        {
            let mut i = lock(&self.inner);
            let lines = i.screen.bottom_text_without_ghosts(usize::MAX);
            let rows = i.screen.text_lines(None).3;
            let agent = i.meta.profile.as_deref().and_then(permit::agent_of);
            let idle_queue = self.shim_input_idle();
            let kind = self.effective(&i).kind;
            let busy = if i
                .submit_pending
                .is_some_and(|at| now.saturating_duration_since(at) < SUBMIT_PENDING_CAP)
            {
                Some("previous input settling")
            } else if let Some(why) = screen_refusal(i.matcher.as_ref(), agent, kind, &lines, &rows)
            {
                Some(why)
            } else if !idle_queue {
                Some("input still queued")
            } else {
                None
            };
            if busy != i.last_busy {
                if let Some(why) = busy {
                    log(&format!("session {}: not at its prompt: {why}", self.id));
                }
                i.last_busy = busy;
            }
            if busy.is_some() {
                return Err(api(ErrorCode::Busy, "the agent is not at its prompt"));
            }
            if self.input_dropped.swap(false, Ordering::SeqCst) || !self.shim_input(bytes) {
                i.last_busy = Some("input queue full");
                return Err(api(
                    ErrorCode::Busy,
                    "input queue full; the agent is not reading its input",
                ));
            }
            if submit {
                i.submit_pending = Some(now);
                token = i.submit_pending;
                pre_generic_footer = generic_footer_markers(&lines);
            } else {
                pre_generic_footer = Vec::new();
            }
            foreign_gen = self.foreign_gen.load(Ordering::SeqCst);
        }
        if !bytes.is_empty() {
            self.change(|i, now, out| out.extend(i.det.on_input(now)));
        }
        Ok(WriteGate {
            token,
            foreign_gen,
            pre_generic_footer,
        })
    }

    fn input(&self, bytes: &[u8]) -> bool {
        let accepted = {
            let mut i = lock(&self.inner);
            let ok = self.shim_input(bytes);
            if ok && !bytes.is_empty() {
                self.foreign_gen.fetch_add(1, Ordering::SeqCst);
                let profile = self.effective_profile(&i);
                let at_stable_prompt = self.effective(&i).kind == StateKind::Waiting
                    && !Self::is_mid_frame(&i, Instant::now())
                    && crate::dialog::screen_shows_normal_prompt(
                        profile.as_deref(),
                        i.screen.vt_screen(),
                    );
                if !at_stable_prompt {
                    i.feedback_survey_state.mark_user_input_tainted();
                } else {
                    i.feedback_survey_state.on_user_input();
                }
                if i.dialog_state.has_open_dialog() {
                    i.dialog_input_pending = true;
                }
            }
            ok
        };
        if accepted && !bytes.is_empty() {
            self.change(|i, now, out| out.extend(i.det.on_input(now)));
        }
        accepted
    }

    fn resize(&self, cols: u16, rows: u16, owner: Option<u64>) {
        let (cols, rows) = clamp_size(cols, rows);
        {
            let mut i = lock(&self.inner);
            i.screen.resize(rows, cols);
            i.meta.cols = cols;
            i.meta.rows = rows;
            i.size_owner = owner;
        }
        self.persist();
        self.version.fetch_add(1, Ordering::SeqCst);
        self.shim_msg(&ToShim::Resize { cols, rows });
    }

    fn is_mid_frame(i: &Inner, now: Instant) -> bool {
        i.sync_since
            .is_some_and(|t| now.saturating_duration_since(t) < SYNC_MAX_HOLD)
            || i.hidden_since
                .is_some_and(|t| now.saturating_duration_since(t) < HIDE_CURSOR_MAX_HOLD)
    }

    #[cfg(test)]
    fn mid_frame(&self, now: Instant) -> bool {
        Self::is_mid_frame(&lock(&self.inner), now)
    }

    fn snapshot_if_ready(&self, offset: usize, now: Instant) -> Option<(u64, Snapshot)> {
        let mut i = lock(&self.inner);
        if offset == 0 && Self::is_mid_frame(&i, now) {
            return None;
        }
        let version = self.version.load(Ordering::SeqCst);
        Some((version, i.screen.snapshot(offset)))
    }

    fn on_stat(&self, cpu: Option<u64>, waiting: Option<bool>) {
        self.change(|i, now, out| out.extend(i.det.on_stat(now, cpu, waiting)));
    }

    fn on_exited(&self, e: &ExitInfo) {
        let at = now_ms();
        lock(&self.inner).prog.on_exit();
        self.change(|i, now, out| {
            let changed = i.det.on_exit(now, e.code, e.signal);
            if changed.is_some() {
                i.meta.exit_signal = e.signal;
                log(&format!(
                    "session {} exited code={:?} signal={:?} {}",
                    self.id,
                    e.code,
                    e.signal,
                    format_audit("shim", &exit_reason(e.code, e.signal))
                ));
            }
            out.extend(changed)
        });
        self.version.fetch_add(1, Ordering::SeqCst);
        self.watch_limit(Some(e.code));
        self.worklog.exited(at, e.code, e.signal);
        self.learn_trust();
        finish_seeds(&self.dir, &self.id);
        self.aw_next.store(0, Ordering::SeqCst);
    }

    fn note_input_from(&self, client: &str) {
        if client != CLIENT_CLI
            && client != "desktop"
            && !self.foreign_input.swap(true, Ordering::SeqCst)
            && lock(&self.inner).meta.learn_trust.take().is_some()
        {
            self.persist();
        }
    }

    fn learn_trust(&self) {
        let (learn, cwd, cwd_id) = {
            let mut i = lock(&self.inner);
            (i.meta.learn_trust.take(), i.meta.cwd.clone(), i.meta.cwd_id)
        };
        if learn.is_none() {
            return;
        }
        self.persist();
        if self.foreign_input.load(Ordering::SeqCst) {
            log(&format!(
                "session {}: input came from a link or another client, so a folder-trust answer is not remembered",
                self.id
            ));
            return;
        }
        let (Some(l), Some(id)) = (learn, cwd_id) else {
            return;
        };
        let home = PathBuf::from(&l.home);
        let Some(homes) = home.parent().map(Path::to_path_buf) else {
            return;
        };
        if !folders::answered(&home, &l.file, &l.path, &cwd) {
            return;
        }
        match folders::learn(&homes, &cwd, id, now_ms()) {
            Ok(()) => log(&format!(
                "session {}: the folder-trust answer was remembered for {cwd}",
                self.id
            )),
            Err(e) => log(&format!(
                "session {}: the folder-trust answer was not remembered: {e}",
                self.id
            )),
        }
    }

    fn on_exit_report(&self, e: &ExitInfo) {
        if self.revoking.load(Ordering::SeqCst) {
            self.mark_revoked_with(e.code.or(e.signal.map(|sig| 128 + sig)));
        }
        self.on_exited(e);
    }

    fn tick(self: &Arc<Self>) {
        self.change(|i, now, out| out.extend(i.det.tick(now)));
        if let Some(cmd) = self.start_command_due() {
            self.type_start_command(&cmd);
        }
        if !self.is_exited() {
            self.watch_limit(None);
            self.maybe_auto_skip_feedback_survey();
        }
        self.cp_tick();
        self.agent_work();
    }

    fn prepare_agent_work(&self) {
        let mut pending = lock(&self.aw_pending);
        let Some(intent) = pending.as_ref() else {
            return;
        };
        match agentwork::begin_as(
            &self.dir,
            intent.task,
            &intent.agent,
            intent.model.as_deref(),
            &self.id,
            (intent.hold_success, intent.audit.clone()),
            (intent.role.clone(), intent.parent.clone()),
        ) {
            Ok(()) => *pending = None,
            Err(e) => {
                self.aw_next
                    .store(now_ms() + agentwork::retry_ms(), Ordering::SeqCst);
                log(&format!(
                    "session {}: agent work not prepared: {e}",
                    self.id
                ));
            }
        }
    }

    fn halt(&self, reason: Option<&str>) {
        self.halted.store(true, Ordering::SeqCst);
        agentwork::mark_halted(&self.dir, reason);
    }

    fn exit_for_agent_work(&self) -> Option<agentwork::Exit> {
        let state = self.state();
        (state.kind == StateKind::Exited).then(|| agentwork::Exit {
            code: state.exit_code,
            interrupted: is_interrupted(&state),
        })
    }

    fn settle_agent_work(&self) {
        if !agentwork::wanted(&self.dir) {
            return;
        }
        let deadline = Instant::now() + Duration::from_secs(35);
        while self.aw_busy.swap(true, Ordering::SeqCst) {
            if Instant::now() >= deadline {
                log(&format!(
                    "session {}: agent work still busy at removal",
                    self.id
                ));
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        if self.halted.load(Ordering::SeqCst) {
            agentwork::mark_halted(&self.dir, None);
        }
        if let Err(e) = agentwork::step(
            &self.helper,
            &self.dir,
            now_ms(),
            self.exit_for_agent_work(),
        ) {
            log(&format!(
                "session {}: agent work not finished before removal: {e}",
                self.id
            ));
        }
    }

    fn agent_work(self: &Arc<Self>) {
        if self.is_exited() {
            lock(&self.proxy).take();
            let sock = lock(&self.artifact_sock).take();
            drop(sock);
        }
        let now = now_ms();
        if now < self.aw_next.load(Ordering::SeqCst) {
            return;
        }
        self.prepare_agent_work();
        if now < self.aw_next.load(Ordering::SeqCst) || !agentwork::wanted(&self.dir) {
            return;
        }
        if self.aw_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        self.aw_next
            .store(now + agentwork::retry_ms(), Ordering::SeqCst);
        if self.halted.load(Ordering::SeqCst) {
            agentwork::mark_halted(&self.dir, None);
        }
        let exit = self.exit_for_agent_work();
        let s = self.clone();
        thread::spawn(move || {
            match agentwork::step(&s.helper, &s.dir, now, exit) {
                Ok(Some("start")) => {
                    log(&format!("session {}: agent work run opened", s.id));
                    s.aw_next.store(0, Ordering::SeqCst);
                }
                Ok(Some(done)) => log(&format!("session {}: agent work {done}", s.id)),
                Ok(None) => {}
                Err(e) => log(&format!("session {}: agent work not recorded: {e}", s.id)),
            }
            s.aw_busy.store(false, Ordering::SeqCst);
        });
    }

    fn interrupt(&self) {
        let state = {
            let mut i = lock(&self.inner);
            if i.fixed.is_some() || i.det.state().kind == StateKind::Exited {
                return;
            }
            let s = interrupted_state();
            i.fixed = Some(s.clone());
            s
        };
        self.publish(vec![state]);
    }

    fn attach_shim(self: &Arc<Self>, stream: UnixStream, hello: ShimHello, fresh: bool) {
        let book: Option<Book> = hello.input.map(|last| {
            Arc::new((
                Mutex::new(InputBook {
                    last,
                    heard: Some(Instant::now()),
                    ..InputBook::default()
                }),
                Condvar::new(),
            ))
        });
        if let Ok(link) = ShimLink::spawn(&stream, book.clone()) {
            *lock(&self.shim) = Some(link);
        }
        if let Some(e) = &hello.exit {
            self.on_exit_report(e);
        }
        let me = self.clone();
        thread::spawn(move || {
            me.read_shim(&stream, fresh, book);
            *lock(&me.shim) = None;
            if !me.revoking.load(Ordering::SeqCst) {
                me.interrupt();
            }
        });
    }

    fn read_shim(&self, stream: &UnixStream, answer_replay: bool, book: Option<Book>) {
        while let Ok(Some(frame)) = read_frame(&mut &*stream) {
            if let Some(book) = &book {
                lock(&book.0).heard = Some(Instant::now());
            }
            match frame {
                Frame::Bin(b) => self.feed(&b.data, answer_replay || b.tag != TAG_REPLAY),
                Frame::Json(v) => match serde_json::from_value::<FromShim>(v) {
                    Ok(FromShim::Stat(s)) => {
                        *lock(&self.fg) = s.fg_pgid.map(|p| (p, Instant::now()));
                        self.on_stat(s.fg_cpu_ns, s.fg_waiting_tty);
                        if let Some(pg) = s.fg_pgid.filter(|_| self.is_shell()) {
                            let child = lock(&self.inner).meta.child_pid;
                            let is_shell = u32::try_from(pg).is_ok_and(|p| p == child);
                            self.change(|i, now, out| out.extend(i.det.on_shell_fg(now, is_shell)));
                        }
                    }
                    Ok(FromShim::Exited(e)) => self.on_exit_report(&e),
                    Ok(FromShim::SignalAck { id, delivered, .. }) => {
                        let mut acks = lock(&self.sig_acks);
                        if acks.len() >= 64 {
                            acks.clear();
                        }
                        acks.insert(id, delivered);
                    }
                    Ok(FromShim::InputCredit(c)) => {
                        if let Some(book) = &book {
                            let mut b = lock(&book.0);
                            b.last = c;
                            b.stalled = false;
                            book.1.notify_all();
                        }
                    }
                    Ok(FromShim::InputDropped { bytes }) => {
                        if book.is_none() {
                            self.input_dropped.store(true, Ordering::SeqCst);
                        }
                        if !self.drop_logged.swap(true, Ordering::SeqCst) {
                            log(&format!(
                                "session {} dropped {bytes} bytes of input",
                                self.id
                            ));
                        }
                    }
                    _ => {}
                },
            }
        }
    }

    fn send_kill(&self) -> Option<u64> {
        if !self.has_shim() {
            return None;
        }
        let id = self.sig_seq.fetch_add(1, Ordering::SeqCst) + 1;
        self.shim_msg(&ToShim::Signal {
            sig: libc::SIGKILL,
            id,
        });
        Some(id)
    }

    fn kill_via_shim(&self, deadline: Instant) -> bool {
        if self.is_exited() {
            return true;
        }
        let Some(id) = self.send_kill() else {
            return false;
        };
        while Instant::now() < deadline {
            if self.is_exited() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let ack = lock(&self.sig_acks).remove(&id);
        if ack == Some(false) {
            log(&format!(
                "session {} signal {id} was not delivered",
                self.id
            ));
        }
        self.is_exited()
    }

    fn mark_revoked(&self) {
        self.mark_revoked_with(None)
    }

    fn mark_revoked_with(&self, code: Option<i32>) {
        let state = {
            let mut i = lock(&self.inner);
            if i.fixed
                .as_ref()
                .is_some_and(|f| f.kind == StateKind::Exited && !is_interrupted(f))
            {
                return;
            }
            let s = State {
                kind: StateKind::Exited,
                since_ms: now_ms(),
                detail: Some("revoked".into()),
                exit_code: code.or(i.det.state().exit_code),
            };
            i.fixed = Some(s.clone());
            s
        };
        self.publish(vec![state]);
        let _ = fs::remove_file(self.dir.join(REVOKING_MARK));
    }

    fn mark_revoking(&self) {
        self.revoking.store(true, Ordering::SeqCst);
        self.halt(None);
        if let Err(e) = write_atomic(&self.dir.join(REVOKING_MARK), b"1") {
            log(&format!(
                "session {} revocation not persisted: {e}",
                self.id
            ));
        }
    }

    fn settle_without_shim(&self) {
        let pid = lock(&self.inner).meta.child_pid as i32;
        let gone = pid > 0
            && unsafe { libc::kill(-pid, 0) } != 0
            && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        if gone {
            self.mark_revoked();
        }
    }

    fn nudge(&self) {
        let (cols, rows) = {
            let i = lock(&self.inner);
            (i.meta.cols, i.meta.rows)
        };
        let alt = if cols > 2 { cols - 1 } else { cols + 1 };
        self.shim_msg(&ToShim::Resize { cols: alt, rows });
        thread::sleep(Duration::from_millis(50));
        self.shim_msg(&ToShim::Resize { cols, rows });
    }

    fn prior_text(&self) -> String {
        let mut i = lock(&self.inner);
        let (_, _, _, lines, _) = i.screen.text_lines(Some(SCROLLBACK + 1000));
        let end = lines
            .iter()
            .rposition(|l| !l.is_empty())
            .map_or(0, |n| n + 1);
        let mut text = lines[..end].join("\n");
        if text.len() > PRIOR_CAP {
            let mut cut = text.len() - PRIOR_CAP;
            while !text.is_char_boundary(cut) {
                cut += 1;
            }
            text = text[cut..]
                .trim_start_matches(|c| c != '\n')
                .trim_start_matches('\n')
                .to_string();
        }
        text
    }

    fn seed_prior(&self, text: &str) {
        lock(&self.inner).screen.seed_scrollback(text);
    }

    fn load_prior(&self) {
        let path = self.dir.join(PRIOR_FILE);
        if let Ok(buf) = resume::read_capped(&path, PRIOR_CAP as u64) {
            self.seed_prior(&String::from_utf8_lossy(&buf));
        }
    }

    fn load_dead(&self) {
        self.load_prior();
        let mut i = lock(&self.inner);
        if let Ok(mut f) = File::open(self.dir.join("output.log")) {
            let len = f.metadata().map_or(0, |m| m.len());
            let _ = f.seek(SeekFrom::Start(len.saturating_sub(LOG_TAIL)));
            let mut buf = Vec::new();
            if f.take(LOG_TAIL).read_to_end(&mut buf).is_ok() {
                i.screen.feed(&buf);
            }
        }
        let known = i
            .meta
            .last_state
            .clone()
            .filter(|s| s.kind == StateKind::Exited);
        i.fixed = Some(known.unwrap_or_else(interrupted_state));
    }
}

fn adopt_shim(
    dir: &Path,
    id: &str,
    adopt_secret: &str,
    expect_pid: Option<u32>,
) -> io::Result<(UnixStream, ShimHello)> {
    let stream =
        endpoint::connect_within(&Endpoint::load_session(dir, id)?, server::HANDSHAKE_TIMEOUT)?;
    let cred = server::accept_check(&stream)?;
    if let Some(p) = expect_pid {
        if cred.pid != Some(p as i32) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "shim pid does not match the recorded pid",
            ));
        }
    }
    let deadline = Instant::now() + server::HANDSHAKE_TIMEOUT;
    stream.set_write_timeout(Some(server::HANDSHAKE_TIMEOUT))?;
    let nonce_r = auth::nonce();
    write_json(
        &mut &stream,
        &ToShim::Adopt {
            nonce_r: nonce_r.clone(),
        },
    )?;
    let next = || match server::read_frame_by(&stream, deadline)? {
        Some(Frame::Json(v)) => serde_json::from_value::<FromShim>(v)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad shim message")),
        _ => Err(io::ErrorKind::UnexpectedEof.into()),
    };
    let FromShim::AdoptChallenge { nonce_sh, proof_sh } = next()? else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bad shim challenge",
        ));
    };
    if !auth::verify(adopt_secret, auth::SHIM, &nonce_r, &nonce_sh, &proof_sh) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "shim identity check failed",
        ));
    }
    let proof_r = auth::proof(adopt_secret, auth::RUNNER_ADOPT, &nonce_sh, &nonce_r);
    write_json(&mut &stream, &ToShim::AdoptAuth { proof_r })?;
    let FromShim::Hello(hello) = next()? else {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "bad shim hello"));
    };
    let _ = stream.set_write_timeout(None);
    Ok((stream, hello))
}

fn retry_revocation(dir: &Path, sdir: &Path, s: &Arc<Session>) {
    let pid = fs::read_to_string(sdir.join("shim.pid"))
        .ok()
        .and_then(|p| p.trim().parse::<u32>().ok());
    let Some(pid) = pid else {
        s.settle_without_shim();
        return;
    };
    let Ok(sec) = secret::read(&sdir.join("adopt.secret")) else {
        return;
    };
    match adopt_shim(dir, &s.id, &sec, Some(pid)) {
        Ok((stream, hello)) => {
            s.attach_shim(stream, hello, false);
            s.send_kill();
        }
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            s.settle_without_shim()
        }
        Err(_) => {}
    }
}

fn log_objects(method: &str, path: &str, result: Result<&str, &String>) {
    let canonical = std::fs::canonicalize(path)
        .ok()
        .and_then(|p| p.to_str().map(str::to_string))
        .unwrap_or_else(|| path.to_string());
    let result = match result {
        Ok(r) => r.to_string(),
        Err(e) => format!("failed: {e}"),
    };
    log(&format!("{method} {canonical:?}: {result}"));
}

fn exempt_folder(f: objects_exempt::ExemptFolder, stale: bool) -> ExemptFolder {
    ExemptFolder {
        path: f.path,
        dev: f.dev,
        ino: f.ino,
        birth_ns: f.birth_ns,
        fsid: f.fsid,
        added_ms: f.added_ms,
        measured_ms: f.measured_ms,
        stale,
    }
}

struct Conn {
    id: u64,
    w: Mutex<UnixStream>,
    watched: Mutex<Vec<String>>,
    scroll: Mutex<HashMap<String, usize>>,
    sizes: Mutex<HashMap<String, (u16, u16)>>,
    closed: AtomicBool,
    attached: AtomicBool,
    client: String,
    peer_pid: Option<i32>,
    pending_rx: Mutex<Option<Receiver<Value>>>,
    chat_rx: Mutex<Option<chat::ChatSub>>,
    chat_subscribed: AtomicBool,
    shell_origins: Mutex<HashMap<String, Origin>>,
}

impl Conn {
    fn write(&self, msg: &ServerMsg) -> io::Result<()> {
        write_json(&mut *lock(&self.w), msg)
    }
}

#[derive(Default)]
struct Rejects {
    last: Option<Instant>,
    suppressed: u64,
}

struct Runner {
    chat: Arc<chat::Chat>,
    artifacts: Arc<chat::artifacts::ArtifactStore>,
    rename_lock: Mutex<()>,
    switch_lock: Mutex<HashSet<String>>,
    switch_relay: Mutex<()>,
    cfg: RunnerConfig,
    secret: String,
    started: Instant,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    hub: Arc<Hub>,
    create_lock: Mutex<()>,
    key_lock: Mutex<()>,
    external_lock: Mutex<()>,
    layout_lock: Mutex<()>,
    stop: AtomicBool,
    stop_audit: Mutex<Option<String>>,
    conns: Arc<AtomicUsize>,
    pending: Arc<AtomicUsize>,
    lifecycle_workers: Arc<AtomicUsize>,
    rejects: Mutex<Rejects>,
    client_config_dirs: Mutex<Vec<PathBuf>>,
    config_dir_warned: AtomicBool,
    next_conn: AtomicU64,
    autopilot: autopilot::Host,
    clock: Mutex<humantime::Clock>,
    mgr: Arc<crate::manager::State>,
    spawn_gate: spawnauth::SpawnGate,
    permit_relay: permitrelay::PermitRelay,
    poll_relay: pollrelay::PollRelay,
    dialog_relay: dialogrelay::DialogRelay,
    capture_fast_until: Mutex<Option<Instant>>,
    dialog_seen: Mutex<HashMap<String, Option<String>>>,
}

fn default_name(argv0: &str) -> String {
    let base = Path::new(argv0)
        .file_name()
        .map_or_else(|| argv0.to_string(), |n| n.to_string_lossy().into_owned());
    let name: String = crate::sanitize::sanitize_text(&base)
        .chars()
        .filter(|c| !crate::sanitize::is_hidden(*c))
        .take(64)
        .collect();
    if crate::sanitize::session_name(&name, 64).is_none() {
        "session".into()
    } else {
        name
    }
}

fn valid_env_name(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && !b[0].is_ascii_digit()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

fn base_env() -> Vec<(String, String)> {
    std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .filter(|(k, _)| {
            matches!(
                k.as_str(),
                "PATH" | "USER" | "LOGNAME" | "LANG" | "SHELL" | "TMPDIR" | "COLORTERM"
            ) || k.starts_with("LC_")
        })
        .collect()
}

type Member<'a> = (&'a str, Option<&'a TeamLink>, bool);

fn orphaned_workers<'a>(sessions: &[Member<'a>], lead_of: &str) -> Vec<&'a str> {
    sessions
        .iter()
        .filter(|(_, team, alive)| *alive && team.is_some_and(|t| t.is_worker() && t.of == lead_of))
        .map(|(id, _, _)| *id)
        .collect()
}

fn leadless_groups(sessions: &[Member<'_>], absent_lead_counts: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, team, alive) in sessions {
        let Some(t) = team.filter(|t| t.is_worker() && *alive) else {
            continue;
        };
        if out.contains(&t.of) {
            continue;
        }
        let leads = || {
            sessions.iter().filter_map(|(_, l, a)| {
                l.filter(|l| l.role == TeamRole::Lead && l.of == t.of)
                    .map(|_| *a)
            })
        };
        if leads().any(|a| a) || (!absent_lead_counts && leads().next().is_none()) {
            continue;
        }
        out.push(t.of.clone());
    }
    out
}

/// Workers to stop: the live workers of every team without a live lead, and any live worker already being
/// stopped, so a stop is seen through even once its lead's session is gone.
fn stop_targets(
    members: &[Member<'_>],
    stopping: &[bool],
    absent_lead_counts: bool,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for of in leadless_groups(members, absent_lead_counts) {
        for id in orphaned_workers(members, &of) {
            out.push((id.to_string(), of.clone()));
        }
    }
    for ((id, team, alive), stopping) in members.iter().zip(stopping) {
        let Some(t) = team.filter(|t| *stopping && *alive && t.is_worker()) else {
            continue;
        };
        if !out.iter().any(|(i, _)| i == id) {
            out.push((id.to_string(), t.of.clone()));
        }
    }
    out
}

const TEAM_STOP_RESEND: Duration = Duration::from_secs(5);
const TEAM_STOP_GRACE: Duration = Duration::from_secs(10);

fn team_stop_signal(sent: Option<(Instant, Instant)>, now: Instant) -> Option<i32> {
    let Some((first, last)) = sent else {
        return Some(libc::SIGTERM);
    };
    if now.duration_since(last) < TEAM_STOP_RESEND {
        return None;
    }
    if now.duration_since(first) >= TEAM_STOP_GRACE {
        Some(libc::SIGKILL)
    } else {
        Some(libc::SIGTERM)
    }
}

fn signal_number(name: &str) -> Option<i32> {
    match name {
        "term" => Some(libc::SIGTERM),
        "kill" => Some(libc::SIGKILL),
        "int" => Some(libc::SIGINT),
        "hup" => Some(libc::SIGHUP),
        _ => None,
    }
}

fn known_profile<'a>(set: &'a ProfileSet, id: &str) -> Result<&'a Profile, ApiErr> {
    set.get(id).ok_or_else(|| {
        let known: Vec<&str> = set.list().iter().map(|p| p.id.as_str()).collect();
        let what = profile::removed(id).unwrap_or_else(|| format!("unknown agent profile {id:?}"));
        api(
            ErrorCode::UnknownProfile,
            format!("{what}; known profiles: {}", known.join(", ")),
        )
    })
}

fn intent_from_meta(meta: &Meta, profile: &str) -> Result<restore::Intent, ApiErr> {
    let again = |why: &str| {
        api(
            ErrorCode::NotFound,
            format!("this session cannot be resumed: {why}; start it again with tmgr run"),
        )
    };
    if meta.bundled || meta.multi || meta.start_key.is_some() {
        return Err(again(
            "it was started by an automated run and has no launch record",
        ));
    }
    let (dev, ino) = meta
        .cwd_id
        .ok_or_else(|| again("it has no launch record and its folder was not recorded"))?;
    Ok(restore::Intent {
        v: 1,
        session: meta.id.clone(),
        profile: profile.to_string(),
        model: None,
        name: meta.name.clone(),
        cwd: meta.cwd.clone(),
        cwd_pin: CwdPin { dev, ino },
        task: meta.task,
        bundle_sha256: None,
        origin: meta.origin.clone(),
        permission_mode: meta.permission_mode.clone(),
        clone_of: meta.clone_of.clone(),
        agent_work: false,
        keyed: None,
        exe_pin: None,
        argv_sha256: None,
        resume_decl: None,
        bypass: meta.permission_mode.as_deref() == Some("bypass"),
        no_sandbox: meta.no_sandbox,
        permission_cards: meta.permission_cards,
        boot: None,
        pids: Vec::new(),
        created_ms: meta.created_ms,
        cols: meta.cols,
        rows: meta.rows,
    })
}

fn same_folder(cwd_text: &str, recorded: Option<(u64, u64)>) -> Result<bundle::Dir, ApiErr> {
    let cwd = fs::canonicalize(cwd_text).map_err(|_| {
        api(
            ErrorCode::InvalidParams,
            "cwd must be an existing directory",
        )
    })?;
    let dir = bundle::open_path(cwd.clone()).map_err(|(code, m)| api(code, m))?;
    let id = dir.id();
    if !bundle::folder_matches(
        cwd_text,
        &cwd,
        recorded,
        id,
        bundle::is_mount_root(&cwd, id.0),
    ) {
        return Err(api(
            ErrorCode::Forbidden,
            "the folder of this session changed since it started",
        ));
    }
    Ok(dir)
}

fn shim_log_tail(path: &Path) -> String {
    let Ok(mut f) = File::open(path) else {
        return String::new();
    };
    let len = f.metadata().map_or(0, |m| m.len());
    let mut buf = Vec::new();
    if f.seek(SeekFrom::Start(len.saturating_sub(4096))).is_err()
        || f.take(4096).read_to_end(&mut buf).is_err()
    {
        return String::new();
    }
    let text: String = String::from_utf8_lossy(&buf)
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect();
    let last: Vec<&str> = text
        .lines()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .take(3)
        .collect();
    if last.is_empty() {
        return String::new();
    }
    let joined = last.into_iter().rev().collect::<Vec<_>>().join(" | ");
    let hint = if joined.contains("openpty") {
        "; no free terminal (pty) available: too many open sessions, close idle ones and try again"
    } else {
        ""
    };
    format!(": {joined}{hint}")
}

fn valid_start_key(k: &str) -> bool {
    (1..=64).contains(&k.len())
        && k.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b':' | b'-'))
}

type ExeCheck = (String, Result<PathBuf, ApiErr>);

fn check_pin_fields(pin: &ExePin) -> Result<(), ApiErr> {
    if !Path::new(&pin.path).is_absolute() {
        return Err(api(
            ErrorCode::InvalidParams,
            "exe_pin.path must be absolute",
        ));
    }
    if pin.sha256.len() != 64
        || !pin
            .sha256
            .bytes()
            .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(api(
            ErrorCode::InvalidParams,
            "exe_pin.sha256 must be 64 lowercase hex characters",
        ));
    }
    Ok(())
}

fn resume_rec(r: &crate::profile::ResumeDecl) -> restore::ResumeRec {
    restore::ResumeRec {
        args: r.args.clone(),
        at: match r.at {
            crate::profile::ResumeAt::End => "end",
            crate::profile::ResumeAt::AfterCommand => "after_command",
        }
        .into(),
        by_id: r.by_id.clone(),
        fork_by_id: r.fork_by_id.clone(),
    }
}

fn fork_approved(pinned: Option<&Option<restore::ResumeRec>>) -> bool {
    pinned.is_none_or(|w| w.as_ref().is_some_and(|w| w.fork_by_id.is_some()))
}

fn check_resume_pin(
    declared: Option<restore::ResumeRec>,
    pinned: Option<&Option<restore::ResumeRec>>,
) -> Result<bool, ApiErr> {
    let Some(want) = pinned else {
        return Ok(true);
    };
    let approved = want.as_ref().is_some_and(|w| w.by_id.is_some());
    let comparable = match declared {
        Some(d) => Some(restore::ResumeRec {
            by_id: d.by_id.filter(|_| approved),
            fork_by_id: d.fork_by_id.filter(|_| fork_approved(pinned)),
            ..d
        }),
        None => None,
    };
    if comparable == *want {
        Ok(approved)
    } else {
        Err(api(
            ErrorCode::Forbidden,
            "the agent's resume arguments changed since the run was approved",
        ))
    }
}

fn check_argv_sha256(req: &RunCreateReq) -> Result<(), ApiErr> {
    let Some(d) = &req.argv_sha256 else {
        return Ok(());
    };
    if req.exe_pin.is_none() {
        return Err(api(ErrorCode::InvalidParams, "argv_sha256 needs exe_pin"));
    }
    if d.len() != 64 || !d.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(api(
            ErrorCode::InvalidParams,
            "argv_sha256 must be 64 lowercase hex characters",
        ));
    }
    Ok(())
}

fn check_pin(command: &str, path: &std::ffi::OsStr, pin: &ExePin) -> Result<PathBuf, ApiErr> {
    let exe = resolve_exe(command, path, None).map_err(|e| api(ErrorCode::Forbidden, e))?;
    verify_pin(&exe, &pin.path, &pin.sha256).map_err(|e| api(ErrorCode::Forbidden, e))
}

fn params_hash(req: &RunCreateReq) -> String {
    let mut v = serde_json::to_value(req).unwrap_or(Value::Null);
    if let Some(m) = v.as_object_mut() {
        for k in ["cols", "rows", "start_key"] {
            m.remove(k);
        }
    }
    tmgr_ipc::api::sha256_hex(tmgr_ipc::api::canonical_json(&v).as_bytes())
}

fn resolve_mode(
    prof: &Profile,
    requested: Option<&str>,
) -> Result<(Option<String>, Vec<String>), ApiErr> {
    if requested.is_some_and(|m| !tmgr_ipc::api::valid_permission_mode(m)) {
        return Err(api(
            ErrorCode::InvalidParams,
            "permission_mode must be ask, accept-edits or plan",
        ));
    }
    let effective = requested.or(prof.has_permission_modes().then_some("ask"));
    match effective {
        None => Ok((None, Vec::new())),
        Some(m) => prof
            .permission_args(m)
            .map(|a| (Some(m.to_string()), a.to_vec()))
            .map_err(|e| api(ErrorCode::InvalidParams, e)),
    }
}

struct ModePlan {
    requested: Option<String>,
    mode: Option<String>,
    args: Vec<String>,
    pin_args: Vec<String>,
    restricted: bool,
    bypass: bool,
    note: Option<String>,
}

fn not_this_link() -> ApiErr {
    api(
        ErrorCode::Forbidden,
        "this session was not started over this link",
    )
}

fn check_link_caller(client: &str, origin: Option<&Origin>, method: &str) -> Result<(), ApiErr> {
    match (client, origin) {
        (CLIENT_CLI, None) | (CLIENT_WORKER, Some(_)) => Ok(()),
        (CLIENT_CLI, Some(_)) => Err(api(
            ErrorCode::InvalidParams,
            "origin is set by the link worker only",
        )),
        _ => Err(api(
            ErrorCode::Forbidden,
            format!("{method} is accepted only from the tmgr CLI"),
        )),
    }
}

fn check_link_session(owner: Option<&Origin>, want: &Origin) -> Result<(), ApiErr> {
    match owner {
        Some(o) if o.link == want.link => Ok(()),
        _ => Err(not_this_link()),
    }
}

fn link_restore_gate(intent: &restore::Intent, want: &Origin, now_ms: u64) -> Result<(), ApiErr> {
    check_link_session(intent.origin.as_ref(), want)?;
    if intent.bypass || intent.no_sandbox || intent.permission_mode.as_deref() == Some("bypass") {
        return Err(api(
            ErrorCode::Forbidden,
            "a bypass or no-sandbox session started over a link can be resumed only on this machine",
        ));
    }
    if now_ms.saturating_sub(intent.created_ms) > restore::TTL_MS {
        return Err(api(
            ErrorCode::Forbidden,
            "this session expired; start it again",
        ));
    }
    Ok(())
}

fn cloud_verdict(req: &RunCreateReq) -> Option<Result<(), String>> {
    match req.task {
        Some(t) if req.agent_work && req.origin.is_none() && t.workspace_id >= 0 => {
            Some(crate::cloud::check(req, t))
        }
        _ => None,
    }
}

fn plan_mode(
    prof: &Profile,
    req: &RunCreateReq,
    cloud: &Option<Result<(), String>>,
    manual: bool,
    sandbox: bool,
    net_enforced: bool,
) -> Result<ModePlan, ApiErr> {
    use tmgr_ipc::api::policy::{decide_mode, Mode, NetworkPolicy, Origin as Orig};
    // A link run's bypass is gated under the trust fence in check_origin, before any spawn.
    let manual = manual || req.origin.is_some() || req.spawn_card.is_some();
    let verified = matches!(cloud, Some(Ok(())));
    let restricted = verified && net_enforced;
    if req.permission_mode.as_deref() != Some("bypass") {
        let (mode, args) = resolve_mode(prof, req.permission_mode.as_deref())?;
        return Ok(ModePlan {
            requested: mode.clone(),
            mode,
            pin_args: args.clone(),
            args,
            restricted,
            bypass: false,
            note: None,
        });
    }
    match cloud {
        None if !manual => return Err(api(
            ErrorCode::Forbidden,
            "bypass without a cloud approval is accepted only for a manual run from the tmgr CLI, or from the desktop app when Desktop may answer is All",
        )),
        Some(Err(m)) => return Err(api(ErrorCode::Forbidden, m.clone())),
        None | Some(Ok(())) => {}
    }
    let bypass_args = prof
        .bypass_args()
        .ok_or_else(|| {
            api(
                ErrorCode::InvalidParams,
                format!("profile {} cannot run in mode bypass", prof.id),
            )
        })?
        .to_vec();
    let origin = if req.unattended && req.origin.is_none() {
        Orig::Auto
    } else {
        Orig::Manual
    };
    let d = decide_mode(origin, Mode::Bypass, verified, sandbox, net_enforced)
        .map_err(|r| api(ErrorCode::Forbidden, r.0))?;
    if d.mode == Mode::Bypass {
        return Ok(ModePlan {
            requested: Some("bypass".into()),
            mode: Some("bypass".into()),
            args: bypass_args.clone(),
            pin_args: bypass_args,
            restricted: verified && d.network == NetworkPolicy::Restricted,
            bypass: true,
            note: None,
        });
    }
    let args = prof
        .permission_args("accept-edits")
        .map_err(|e| api(ErrorCode::InvalidParams, e))?
        .to_vec();
    Ok(ModePlan {
        requested: Some("bypass".into()),
        mode: Some("accept-edits".into()),
        args,
        pin_args: bypass_args,
        restricted: false,
        bypass: false,
        note: d.downgraded_reason,
    })
}

fn holds_success(cloud_run: bool, team: Option<&TeamLink>) -> bool {
    cloud_run && !team.is_some_and(TeamLink::is_worker)
}

fn missing_conversation_id(profile: &str) -> ApiErr {
    api(
        ErrorCode::NotFound,
        resume::missing_conversation_reason(profile),
    )
}

fn needs_no_sandbox() -> ApiErr {
    api(
        ErrorCode::Forbidden,
        "this session ran without the sandbox, so its conversation is in the real home; resume it with --no-sandbox",
    )
}

fn needs_bypass_flag() -> ApiErr {
    api(
        ErrorCode::Forbidden,
        "this session ran in bypass mode; repeat with --mode bypass to resume it",
    )
}

fn is_manual_run(client: &str, req: &RunCreateReq) -> bool {
    client == CLIENT_CLI && permit_policy::local_interactive(req)
}

fn check_external_resume(
    req: &RunCreateReq,
    manual: bool,
    restore_from: Option<&str>,
    ctx: Option<&ResumeCtx>,
) -> Result<(), ApiErr> {
    let Some(e) = &req.external_resume else {
        return Ok(());
    };
    if !resume::valid_resume_id_for(&req.profile, &e.id) {
        return Err(api(ErrorCode::InvalidParams, "invalid agent session id"));
    }
    let refuse = |m: &str| Err(api(ErrorCode::Forbidden, m));
    if !manual {
        return refuse("external_resume is accepted only for a manual run from the tmgr CLI");
    }
    if req.no_sandbox.is_none() {
        return refuse("external_resume needs no_sandbox: the conversation lives in the real home");
    }
    if req.unattended
        || req.origin.is_some()
        || req.start_key.is_some()
        || !req.clones.is_empty()
        || req.team.is_some()
        || req.agent_work
        || req.cloud.is_some()
        || req.clone_of.is_some()
        || req.trust_cwd.is_some()
        || req.trust_via_repo.is_some()
        || req.bundle.is_some()
        || req.bundle_sha256.is_some()
        || (restore_from.is_none()
            && (req.task.is_some() || req.exe_pin.is_some() || req.argv_sha256.is_some()))
    {
        return refuse(
            "external_resume is not accepted for link, queue, cloud, team, agent work or task runs",
        );
    }
    let seeded = ctx.is_some_and(|c| c.id.is_some() || c.fork.is_some());
    if seeded || restore_from.is_some() != ctx.is_some() {
        return refuse("external_resume cannot be combined with a restore or a fork");
    }
    Ok(())
}

fn external_argv(
    prof: &Profile,
    (model, perm_args): (Option<&str>, &[String]),
    e: &tmgr_ipc::api::ExternalResume,
    id_approved: bool,
    (sent, opened): (&str, &Path),
) -> Result<(Vec<String>, &'static str), ApiErr> {
    if !id_approved {
        return Err(api(
            ErrorCode::Forbidden,
            "the approved launch of this session does not allow resume by id",
        ));
    }
    if opened != Path::new(sent) {
        return Err(api(
            ErrorCode::InvalidParams,
            format!(
                "cwd must be given as its resolved path ({}); the agent finds its conversations by folder",
                opened.display()
            ),
        ));
    }
    let (argv, via) = if e.fork {
        (prof.fork_argv_by_id(model, perm_args, &e.id), "fork")
    } else {
        (prof.resume_argv_by_id(model, perm_args, &e.id), "id")
    };
    match argv.map_err(|m| api(ErrorCode::InvalidParams, m))? {
        Some(argv) => Ok((argv, via)),
        None => Err(api(
            ErrorCode::Forbidden,
            format!(
                "the {} agent cannot {} a conversation by id",
                prof.id,
                if e.fork { "fork" } else { "resume" }
            ),
        )),
    }
}

fn check_multi_request(req: &RunCreateReq) -> Result<(), ApiErr> {
    if !req.agent_work {
        return Err(api(
            ErrorCode::Forbidden,
            "clones are accepted only for agent work runs",
        ));
    }
    if req.origin.is_some() || req.clone_of.is_some() || req.trust_cwd.is_some() {
        return Err(api(
            ErrorCode::InvalidParams,
            "clones cannot be combined with origin, clone_of or trust_cwd",
        ));
    }
    if req.clones.len() > tmgr_approval::MAX_REPOS
        || req.cloud.as_ref().is_none_or(|c| c.repos_sha256.is_none())
    {
        return Err(api(
            ErrorCode::InvalidParams,
            "clones need an approval of a repository set and are limited to five repositories",
        ));
    }
    Ok(())
}

fn check_agent_work(req: &RunCreateReq, mode: Option<&str>) -> Result<(), ApiErr> {
    if req.origin.is_some() {
        return Err(api(
            ErrorCode::Forbidden,
            "agent_work is not accepted for link runs",
        ));
    }
    match req.task {
        None => return Err(api(ErrorCode::InvalidParams, "agent_work needs a task")),
        Some(t) if t.workspace_id >= 0 => {
            crate::cloud::check(req, t).map_err(|m| api(ErrorCode::Forbidden, m))?
        }
        Some(_) if req.cloud.is_some() => {
            return Err(api(
                ErrorCode::Forbidden,
                "agent_work: a cloud approval does not belong to a task of a local workspace",
            ))
        }
        Some(_) => {}
    }
    if mode.is_none() {
        return Err(api(
            ErrorCode::InvalidParams,
            format!(
                "profile {:?} has no [permission_modes] table; task runs need its ask entry",
                req.profile
            ),
        ));
    }
    Ok(())
}

fn parent_verdict_with(
    parent: &str,
    known: Option<(bool, Option<TaskRef>)>,
    task: Option<TaskRef>,
    require_exited: bool,
) -> Result<(), &'static str> {
    if !valid_parent(parent) {
        return Err("parent_session is not a session id");
    }
    let (exited, parent_task) = known.ok_or("parent_session is not a known session")?;
    if require_exited && !exited {
        return Err("parent_session is still running");
    }
    if parent_task != task {
        return Err("parent_session belongs to another task");
    }
    Ok(())
}

fn parent_verdict(
    parent: &str,
    known: Option<(bool, Option<TaskRef>)>,
    task: Option<TaskRef>,
) -> Result<(), &'static str> {
    parent_verdict_with(parent, known, task, true)
}

fn prompt_verdict_for(
    req: &RunCreateReq,
    from_cli: bool,
    allow_task: bool,
) -> Result<(), &'static str> {
    let Some(prompt) = req.prompt.as_deref() else {
        return Ok(());
    };
    if !from_cli {
        return Err("prompt is accepted only from the tmgr CLI and the desktop");
    }
    if prompt.trim().is_empty()
        || crate::bundle::clean(prompt).trim().is_empty()
        || prompt.len() > tmgr_ipc::api::limits::MAX_RUN_PROMPT
    {
        return Err("prompt must be 1 to 100000 bytes of text");
    }
    if prompt.starts_with('-') || crate::bundle::clean(prompt).starts_with('-') {
        return Err("prompt must not start with -");
    }
    if req.bundle.is_some()
        || req.bundle_sha256.is_some()
        || (!allow_task && req.task.is_some())
        || req.origin.is_some()
        || req.team.is_some()
        || req.cloud.is_some()
        || req.external_resume.is_some()
        || req.unattended
        || req.agent_work
        || req.start_key.is_some()
        || !req.clones.is_empty()
    {
        return Err(
            "prompt is only for a plain run without a task, bundle, link, team or cloud approval",
        );
    }
    Ok(())
}

fn prompt_verdict(req: &RunCreateReq, from_cli: bool) -> Result<(), &'static str> {
    prompt_verdict_for(req, from_cli, false)
}

fn valid_parent(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 191
        && p.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
}

fn kill_reason(p: &Value) -> Result<Option<String>, ApiErr> {
    let Some(raw) = p.get("reason").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let raw = raw
        .as_str()
        .ok_or_else(|| api(ErrorCode::InvalidParams, "reason must be a string"))?;
    if raw.chars().count() > limits::MAX_KILL_REASON {
        return Err(api(
            ErrorCode::InvalidParams,
            format!("reason is at most {} characters", limits::MAX_KILL_REASON),
        ));
    }
    let clean = crate::sanitize::sanitize_text(raw).trim().to_string();
    Ok((!clean.is_empty()).then_some(clean))
}

const REFUSED_FOREGROUND: &str = "another process is in the foreground";
const REFUSED_JUST_SHOWN: &str = "the card was just shown; try again";

fn answer_retryable(e: &ApiErr) -> bool {
    e.code == ErrorCode::Busy
        || e.msg.ends_with(REFUSED_FOREGROUND)
        || e.msg.ends_with(REFUSED_JUST_SHOWN)
}

fn refused(why: &str) -> ApiErr {
    api(
        ErrorCode::Forbidden,
        format!("permission answer refused: {why}"),
    )
}

fn session_id_param(v: &Value) -> Result<String, ApiErr> {
    let id = v
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| api(ErrorCode::InvalidParams, "id is required"))?;
    if valid_session_id(id) {
        Ok(id.to_string())
    } else {
        Err(api(ErrorCode::InvalidParams, "invalid session id"))
    }
}

pub(crate) const MAX_ARGV_ENTRY: usize = 4096;

impl Runner {
    fn session(&self, id: &str) -> Option<Arc<Session>> {
        lock(&self.sessions).get(id).cloned()
    }

    pub(super) fn dialog_tick(&self) {
        let mut current: HashMap<String, Option<String>> = HashMap::new();
        for s in self.all() {
            if s.is_exited() || !s.has_shim() {
                continue;
            }
            let did = s.active_dialog().map(|d| d.dialog_id);
            current.insert(s.id.clone(), did);
        }
        let changed = {
            let mut prev = lock(&self.dialog_seen);
            if *prev == current {
                false
            } else {
                *prev = current;
                true
            }
        };
        if changed {
            self.chat.wake_rooms_sync();
        }
    }

    fn all(&self) -> Vec<Arc<Session>> {
        lock(&self.sessions).values().cloned().collect()
    }

    fn sdir(&self, id: &str) -> PathBuf {
        self.cfg.dir.join("sessions").join(id)
    }

    fn respond(self: &Arc<Self>, conn: &Arc<Conn>, req: Request) -> Response {
        match self.dispatch(conn, &req) {
            Ok(v) => Response {
                id: req.id,
                ok: Some(v),
                err: None,
            },
            Err(e) => Response {
                id: req.id,
                ok: None,
                err: Some(ErrorBody {
                    code: e.code,
                    message: e.msg,
                }),
            },
        }
    }

    fn dispatch(self: &Arc<Self>, conn: &Arc<Conn>, req: &Request) -> Result<Value, ApiErr> {
        let p = &req.params;
        match req.method.as_str() {
            method::RUNNER_STATUS => Ok(to_json(&StatusInfo {
                pid: std::process::id(),
                version: self.cfg.version.clone(),
                proto: PROTO_VERSION,
                uptime_s: self.started.elapsed().as_secs(),
                sessions: lock(&self.sessions).len(),
            })),
            method::RUNNER_STOP => Ok(Value::Null),
            method::CANDIDATES_LIST => Ok(to_json(&seedguard::pending(&self.cfg.dir))),
            method::PROFILES_LOGIN_CHECK => {
                if conn.client == CLIENT_WORKER {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "login state is never available to link workers",
                    ));
                }
                let q: LoginCheckParams = params(p)?;
                let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
                let prof = known_profile(&set, &q.profile)?;
                let bin = self
                    .cfg
                    .self_exe
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("tmgr");
                let problem = std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .and_then(|home| login::login_problem(prof, &home, bin));
                Ok(to_json(&LoginCheck { problem }))
            }
            method::SESSIONS_LIST => {
                let origin = origin_param(p)?;
                let mut list: Vec<SessionInfo> = self
                    .all()
                    .iter()
                    .filter(|s| !s.is_shell() || self.shell_allowed(conn, s, origin.as_ref()))
                    .map(|s| s.info())
                    .collect();
                {
                    let clock = lock(&self.clock);
                    for i in &mut list {
                        i.human_s = Some(clock.human_s(&i.id)).filter(|n| *n > 0);
                    }
                }
                list.sort_by(|a, b| (a.created_ms, &a.id).cmp(&(b.created_ms, &b.id)));
                Ok(to_json(&list))
            }
            method::SESSIONS_CREATE => {
                if conn.client != CLIENT_CLI {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "raw commands are accepted only from the tmgr CLI; use runs.create with a profile",
                    ));
                }
                self.create(params(p)?).map(|i| to_json(&i))
            }
            method::RUNS_CREATE => {
                let req: RunCreateReq = params(p)?;
                if req.spawn_card.is_some() {
                    return Err(api(
                        ErrorCode::InvalidParams,
                        "spawn_card is set by the runner only",
                    ));
                }
                if req.origin.is_some() != (conn.client == CLIENT_WORKER) {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "runs for a link come only from the worker and must name their origin",
                    ));
                }
                if let Some(parent) = req.parent_session.as_deref() {
                    if conn.client != CLIENT_CLI && conn.client != CLIENT_DESKTOP {
                        return Err(api(
                            ErrorCode::Forbidden,
                            "parent_session is accepted only from the tmgr CLI and the desktop",
                        ));
                    }
                    self.check_parent(parent, req.task)?;
                }
                prompt_verdict(
                    &req,
                    conn.client == CLIENT_CLI || conn.client == CLIENT_DESKTOP,
                )
                .map_err(|m| api(ErrorCode::InvalidParams, m))?;
                if req.trust_cwd.is_some() {
                    if conn.client != CLIENT_CLI {
                        return Err(api(
                            ErrorCode::Forbidden,
                            "trust_cwd is accepted only from the tmgr CLI",
                        ));
                    }
                    if req.start_key.is_some()
                        || req.clone_of.is_some()
                        || req.origin.is_some()
                        || !req.clones.is_empty()
                    {
                        return Err(api(
                            ErrorCode::InvalidParams,
                            "trust_cwd cannot be combined with start_key, clone_of, clones or origin",
                        ));
                    }
                }
                if req.trust_via_repo.is_some() {
                    if conn.client != CLIENT_CLI {
                        return Err(api(
                            ErrorCode::Forbidden,
                            "trust_via_repo is accepted only from the tmgr CLI",
                        ));
                    }
                    if req.clone_of.is_none() == req.clones.is_empty()
                        || req.start_key.is_some()
                        || req.origin.is_some()
                        || req.trust_cwd.is_some()
                    {
                        return Err(api(
                            ErrorCode::InvalidParams,
                            "trust_via_repo needs clone_of or clones (not both) and cannot be combined with start_key, origin or trust_cwd",
                        ));
                    }
                }
                self.check_manager_create(&conn.client, &req)?;
                let manual = is_manual_run(&conn.client, &req)
                    || self.desktop_privileged_run(&conn.client, conn.peer_pid, &req);
                let link_cards = conn.client == CLIENT_WORKER
                    && req.origin.is_some()
                    && req.permission_mode.as_deref() != Some("bypass");
                let desktop_cards = self.desktop_cards_run(&conn.client, conn.peer_pid, &req);
                if req.external_resume.is_some() && !is_manual_run(&conn.client, &req) {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "external_resume is accepted only for a manual run from the tmgr CLI",
                    ));
                }
                let cli_cards = is_manual_run(&conn.client, &req);
                permit_policy::admit_cards(&req, cli_cards, link_cards, desktop_cards)?;
                self.create_run(req, manual).map(|i| to_json(&i))
            }
            method::MANAGER_UNRESTRICTED => self
                .manager_unrestricted(&conn.client, p)
                .map(|i| to_json(&i)),
            method::MANAGER_REMOTE_POLICY => self.remote_policy(&conn.client),
            method::PERMIT_POLICY => self.permit_policy(&conn.client),
            method::PERMIT_POLICY_SET => self.permit_policy_set(&conn.client, conn.peer_pid, p),
            method::MANAGER_REMOTE_POLICY_SET => {
                self.remote_policy_set(&conn.client, conn.peer_pid, p)
            }
            method::ORCHESTRATOR_CREATE => {
                if conn.client != CLIENT_CLI {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "orchestrator.create is accepted only from the tmgr CLI",
                    ));
                }
                self.create_orchestrator(params(p)?).map(|i| to_json(&i))
            }
            method::TRUST_LIST => {
                if conn.client == CLIENT_WORKER {
                    return Err(api(ErrorCode::Forbidden, "trusted folders are local only"));
                }
                Ok(to_json(&folders::list(&self.cfg.homes)))
            }
            method::FOLDERS_PROJECTS
            | method::FOLDERS_BROWSE
            | method::FOLDERS_WORKTREES
            | method::FOLDERS_PIN
            | method::FOLDERS_UNPIN
            | method::FOLDERS_MKDIR
            | method::FOLDERS_CREATE_WORKTREE => self.handle_folder_ipc(conn, &req.method, p),
            method::FS_LIST | method::FS_READ | method::FS_WRITE => {
                self.handle_fs_ipc(conn, &req.method, p)
            }
            method::TRUST_ADD | method::TRUST_REMOVE => {
                if conn.client != CLIENT_CLI {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "folders are trusted only from the tmgr CLI",
                    ));
                }
                let q = params::<PathParams>(p)?;
                let path = q.path;
                if req.method == method::TRUST_ADD {
                    let expect = q.dev.zip(q.ino);
                    folders::add_with_tree(
                        &self.cfg.homes,
                        Path::new(&path),
                        expect,
                        q.tree,
                        now_ms(),
                    )
                    .map(|f| to_json(&f))
                    .map_err(|e| api(ErrorCode::InvalidParams, e))
                } else {
                    folders::remove(&self.cfg.homes, &path)
                        .map(|removed| to_json(&TrustRemoved { removed }))
                        .map_err(|e| api(ErrorCode::Internal, e))
                }
            }
            method::OBJECTS_ALLOW | method::OBJECTS_DENY | method::OBJECTS_LIST => {
                if conn.client != CLIENT_CLI {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "exempt folders are managed only from the tmgr CLI",
                    ));
                }
                let homes = &self.cfg.homes;
                if req.method == method::OBJECTS_LIST {
                    let all: Vec<ExemptFolder> = objects_exempt::list(homes)
                        .into_iter()
                        .map(|f| {
                            let stale = objects_exempt::is_stale(&f);
                            exempt_folder(f, stale)
                        })
                        .collect();
                    Ok(to_json(&all))
                } else if req.method == method::OBJECTS_ALLOW {
                    let q = params::<ObjectsAllowParams>(p)?;
                    let r = objects_exempt::add(
                        homes,
                        Path::new(&q.path),
                        &objects_exempt::Ident {
                            dev: q.dev,
                            ino: q.ino,
                            birth_ns: q.birth_ns,
                            fsid: q.fsid,
                        },
                        q.measured_ms,
                        now_ms(),
                    );
                    log_objects(method::OBJECTS_ALLOW, &q.path, r.as_ref().map(|_| "ok"));
                    r.map(|f| to_json(&exempt_folder(f, false)))
                        .map_err(|e| api(ErrorCode::InvalidParams, e))
                } else {
                    let q = params::<PathParams>(p)?;
                    let r = objects_exempt::remove(homes, &q.path, q.dev.zip(q.ino));
                    log_objects(
                        method::OBJECTS_DENY,
                        &q.path,
                        r.as_ref()
                            .map(|removed| if *removed { "removed" } else { "not listed" }),
                    );
                    r.map(|removed| to_json(&ObjectsDenied { removed }))
                        .map_err(|e| api(ErrorCode::Internal, e))
                }
            }
            method::RUNS_LOOKUP => {
                let key = params::<LookupParams>(p)?.start_key;
                self.by_key(&key)
                    .map(|s| to_json(&s.info()))
                    .ok_or_else(|| api(ErrorCode::NotFound, "no run with this start key"))
            }
            method::RUNS_STATUS => {
                let s = self
                    .session(&session_id_param(p)?)
                    .ok_or_else(|| api(ErrorCode::NotFound, "no such session"))?;
                Ok(to_json(&s.run_status()))
            }
            method::RUNS_RESTORE => {
                if conn.client != CLIENT_CLI {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "runs.restore is accepted only from the tmgr CLI",
                    ));
                }
                self.restore_run(&session_id_param(p)?).map(|r| to_json(&r))
            }
            method::SESSIONS_RESUME => {
                let q: ResumeParams = params(p)?;
                check_link_caller(&conn.client, q.origin.as_ref(), "sessions.resume")?;
                if !valid_session_id(&q.id) {
                    return Err(api(ErrorCode::InvalidParams, "invalid session id"));
                }
                self.resume_session_as(&q, None, &conn.client, "session-resume")
                    .map(|r| to_json(&r))
            }
            method::SESSIONS_FORK => {
                let q: ForkParams = params(p)?;
                check_link_caller(&conn.client, q.origin.as_ref(), "sessions.fork")?;
                self.fork_session_as(q, &conn.client, "session-fork")
                    .map(|r| to_json(&r))
            }
            method::ORIGIN_REVOKE => {
                if conn.client != CLIENT_CLI {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "origin.revoke is accepted only from the tmgr CLI",
                    ));
                }
                self.origin_revoke(params(p)?).map(|r| to_json(&r))
            }
            method::SESSIONS_KILL => {
                let sid = session_id_param(p)?;
                if let Some(s) = self.session(&sid) {
                    self.guard_shell(conn, &s, p)?;
                    if s.is_shell() && s.is_exited() {
                        return Err(api(ErrorCode::NotRunning, "session is not running"));
                    }
                }
                if let Some(s) = self.session(&sid).filter(|s| s.is_exited()) {
                    return self.kill_leftovers(conn, &s, p);
                }
                let s = self.live(&sid)?;
                let default_signal = if s.is_shell() { "hup" } else { "" };
                let name = p
                    .get("signal")
                    .and_then(Value::as_str)
                    .unwrap_or(default_signal);
                let sig = signal_number(name).ok_or_else(|| {
                    api(
                        ErrorCode::InvalidParams,
                        "signal must be term, kill, int or hup",
                    )
                })?;
                let reason = kill_reason(p)?;
                self.signal_session_as(&s, sig, &conn.client, "user-stop", reason.as_deref());
                Ok(Value::Null)
            }
            method::AUTOPILOT_START => {
                if conn.client != CLIENT_CLI {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "autopilot.start is accepted only from the tmgr CLI",
                    ));
                }
                let q: AutopilotStartParams = params(p)?;
                self.autopilot
                    .start(&self.cfg.self_exe, &q.settings_id)
                    .map(|pid| to_json(&AutopilotStarted { pid }))
                    .map_err(|(code, msg)| api(code, msg))
            }
            method::AUTOPILOT_STATUS | method::AUTOPILOT_CONTROL | method::AUTOPILOT_LOG => {
                if conn.client != CLIENT_CLI && conn.client != CLIENT_DESKTOP {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "autopilot is available only to the tmgr CLI and the desktop app",
                    ));
                }
                let out = match req.method.as_str() {
                    method::AUTOPILOT_STATUS => self
                        .autopilot
                        .status(&self.cfg.self_exe)
                        .map(|v| to_json(&v)),
                    method::AUTOPILOT_CONTROL => {
                        let q: AutopilotControlParams = params(p)?;
                        if q.command == AutopilotCommand::Suspend && conn.client != CLIENT_CLI {
                            return Err(api(
                                ErrorCode::Forbidden,
                                "autopilot suspend is accepted only from the tmgr CLI",
                            ));
                        }
                        self.autopilot
                            .control(&self.cfg.self_exe, q.command)
                            .map(|seq| to_json(&AutopilotControlled { seq }))
                    }
                    _ => {
                        let q: AutopilotLogParams = params(p)?;
                        self.autopilot
                            .log(q.tail)
                            .map(|lines| to_json(&AutopilotLog { lines }))
                    }
                };
                out.map_err(|(code, msg)| api(code, msg))
            }
            method::SESSIONS_SEND => {
                let s = self.live(&session_id_param(p)?)?;
                if s.is_shell() {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "input to a shell goes through the attach stream",
                    ));
                }
                let text = p
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| api(ErrorCode::InvalidParams, "text is required"))?;
                if text.len() > MAX_INPUT {
                    return Err(api(ErrorCode::InvalidParams, "text is too large"));
                }
                let at_prompt = p.get("at_prompt").and_then(Value::as_bool).unwrap_or(false);
                if at_prompt {
                    s.input_at_prompt(text.as_bytes(), Instant::now())?;
                    s.note_input_from(&conn.client);
                    return Ok(Value::Null);
                }
                s.note_input_from(&conn.client);
                if s.input_dropped.swap(false, Ordering::SeqCst) || !s.input(text.as_bytes()) {
                    return Err(api(
                        ErrorCode::Busy,
                        "input queue full; the agent is not reading its input",
                    ));
                }
                Ok(Value::Null)
            }
            method::PERMISSIONS_LIST => {
                if conn.client != CLIENT_CLI {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "permission cards are only available to the tmgr CLI",
                    ));
                }
                let mut cards: Vec<PermissionCard> = self
                    .all()
                    .iter()
                    .filter(|s| !s.is_exited() && s.has_shim())
                    .filter_map(|s| s.card())
                    .collect();
                cards.sort_by(|a, b| a.session.cmp(&b.session));
                Ok(to_json(&cards))
            }
            method::PERMISSIONS_ANSWER => {
                if conn.client != CLIENT_CLI {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "permission cards are only available to the tmgr CLI",
                    ));
                }
                let a: PermissionAnswer = params(p)?;
                let s = self
                    .session(&a.session)
                    .ok_or_else(|| api(ErrorCode::NotFound, "no such session"))?;
                if s.is_exited() || !s.has_shim() {
                    return Err(refused("the session is not running"));
                }
                s.answer_card(&conn.client, &a)?;
                self.permit_answered_locally(&a.card);
                Ok(Value::Null)
            }
            method::SESSIONS_TEXT => {
                if conn.client == CLIENT_WORKER
                    && !p
                        .get("id")
                        .and_then(Value::as_str)
                        .and_then(|id| self.session(id))
                        .is_some_and(|s| s.is_shell())
                {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "screen text is never available to link workers",
                    ));
                }
                let q: TextParams = params(p)?;
                if !valid_session_id(&q.id) {
                    return Err(api(ErrorCode::InvalidParams, "invalid session id"));
                }
                if q.lines
                    .is_some_and(|n| !(1..=limits::MAX_TEXT_LINES).contains(&n))
                {
                    return Err(api(ErrorCode::InvalidParams, "lines must be 1 to 10000"));
                }
                let s = self
                    .session(&q.id)
                    .ok_or_else(|| api(ErrorCode::NotFound, "no such session"))?;
                self.guard_shell(conn, &s, p)?;
                Ok(to_json(&s.text(q.lines)))
            }
            method::CHECKPOINTS_ENABLE
            | method::CHECKPOINTS_LIST
            | method::CHECKPOINTS_DIFF
            | method::CHECKPOINTS_RESTORE => {
                if conn.client != CLIENT_CLI {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "checkpoints are accepted only from the tmgr CLI",
                    ));
                }
                self.checkpoints_call(req.method.as_str(), p)
            }
            method::SPAWN_CHALLENGE => self.spawn_challenge_call(conn, p),
            method::SPAWN_CARD => self.spawn_card_call(conn, p),
            method::SPAWN_DECIDE => self.spawn_decide_call(conn, p),
            method::SPAWN_KEYS_LIST
            | method::SPAWN_KEYS_APPROVE
            | method::SPAWN_KEYS_REVOKE
            | method::PRESENCE_KEYS_LIST
            | method::PRESENCE_KEYS_APPROVE
            | method::PRESENCE_KEYS_REVOKE => self.spawn_keys_call(conn, req.method.as_str(), p),
            method::SESSIONS_WORKLOG => {
                let s = self
                    .session(&session_id_param(p)?)
                    .ok_or_else(|| api(ErrorCode::NotFound, "no such session"))?;
                Ok(to_json(&worklog::summary(&s.dir)))
            }
            method::SESSIONS_REMOVE => {
                let id = session_id_param(p)?;
                if let Some(s) = self.session(&id) {
                    self.guard_shell(conn, &s, p)?;
                }
                self.remove_as(&id, &conn.client, "user-remove")?;
                restore::forget(&self.intents(), &id);
                Ok(Value::Null)
            }
            method::SESSIONS_RENAME => {
                let q: tmgr_ipc::api::RenameParams = params(p)?;
                if !valid_session_id(&q.id) {
                    return Err(api(ErrorCode::InvalidParams, "invalid session id"));
                }
                if let Some(s) = self.session(&q.id) {
                    self.guard_shell(conn, &s, p)?;
                }
                self.rename(&q.id, &q.name)?;
                Ok(Value::Null)
            }
            method::LAYOUT_GET => Ok(self.layout_get()),
            method::LAYOUT_SET => self.layout_set(p).map(|_| Value::Null),
            method::SHELL_CREATE => self.shell_create(conn, p).map(|i| to_json(&i)),
            method::SHELL_HISTORY => self.shell_history_call(conn, p),
            method::SHELL_HISTORY_CLEAR => self.shell_history_clear_call(conn),
            method::SHELL_REVOKE => self.shell_revoke_call(conn, p),
            method::SHELL_LAYOUT_GET => self.shell_layout_get(conn),
            method::SHELL_LAYOUT_SET => self.shell_layout_set(conn, p),
            method::ATTACH_OPEN => self.attach_open(conn, p),
            method::ATTACH_SET => self.attach_set(conn, p),
            m @ (method::HANDOFF_PREPARE | method::HANDOFF_FINISH) => {
                self.handoff_dispatch(conn, m, p)
            }
            method::SESSIONS_SWITCH => self.switch_dispatch(conn, p),
            m if m.starts_with("chat.") => self.chat_dispatch(conn, m, p),
            m => Err(api(ErrorCode::UnknownMethod, format!("unknown method {m}"))),
        }
    }

    fn kill_leftovers(&self, conn: &Conn, s: &Arc<Session>, p: &Value) -> Result<Value, ApiErr> {
        let not_running = || api(ErrorCode::NotRunning, "session is not running");
        let asked = p.get("leftovers").and_then(Value::as_bool) == Some(true)
            && p.get("signal").and_then(Value::as_str) == Some("kill");
        if conn.client != CLIENT_CLI || !asked {
            return Err(not_running());
        }
        kill_reason(p)?;
        let none_left = || api(ErrorCode::NotRunning, "no background processes are left");
        let meta = lock(&s.inner).meta.clone();
        let boot = restore::boot_marker();
        if !restore::group_may_run(meta.child_pid, meta.boot.as_deref(), boot.as_deref()) {
            return Err(none_left());
        }
        if !s.has_shim() {
            return Err(api(
                ErrorCode::Busy,
                "the session no longer controls its background processes; stop them by hand",
            ));
        }
        let id = s.sig_seq.fetch_add(1, Ordering::SeqCst) + 1;
        s.shim_msg(&ToShim::Signal {
            sig: libc::SIGKILL,
            id,
        });
        let deadline = Instant::now() + Duration::from_secs(1);
        let ack = loop {
            let ack = lock(&s.sig_acks).remove(&id);
            if ack.is_some() || Instant::now() >= deadline {
                break ack;
            }
            thread::sleep(Duration::from_millis(10));
        };
        if ack == Some(false) {
            if !restore::group_may_run(meta.child_pid, meta.boot.as_deref(), boot.as_deref()) {
                return Err(none_left());
            }
            return Err(api(
                ErrorCode::Busy,
                "the session cannot signal its background processes; it may predate a runner update. Stop them by hand",
            ));
        }
        Ok(Value::Null)
    }

    fn signal_session(&self, s: &Session, sig: i32, reason: Option<&str>) {
        let audit_reason = match reason {
            Some("team lead exited") => "team-lead-exited",
            Some("link shell access revoked") => "link-shell-revoked",
            Some(r) if r.starts_with("switched to ") => "switch-agent",
            _ => "signal",
        };
        self.signal_session_as(s, sig, "daemon", audit_reason, reason);
    }

    pub(super) fn signal_session_as(
        &self,
        s: &Session,
        sig: i32,
        actor: &str,
        audit_reason: &str,
        halt_reason: Option<&str>,
    ) {
        let id = s.sig_seq.fetch_add(1, Ordering::SeqCst) + 1;
        log(&format!(
            "session {} signal {} {}",
            s.id,
            signal_name(sig),
            format_audit(actor, audit_reason)
        ));
        s.halt(halt_reason);
        autorestore::mark_stopped(&self.sdir(&s.id));
        s.shim_msg(&ToShim::Signal { sig, id });
        restore::forget(&self.intents(), &s.id);
    }

    fn stop_orphaned_workers(&self, absent_lead_counts: bool) {
        let all = self.all();
        let teams: Vec<Option<TeamLink>> = all.iter().map(|s| s.team()).collect();
        let members: Vec<Member> = all
            .iter()
            .zip(&teams)
            .map(|(s, t)| {
                let lead = t.as_ref().is_some_and(|t| t.role == TeamRole::Lead);
                let alive = !s.is_exited() && !(lead && s.halted.load(Ordering::SeqCst));
                (s.id.as_str(), t.as_ref(), alive)
            })
            .collect();
        let stopping: Vec<bool> = all.iter().map(|s| lock(&s.team_stop).is_some()).collect();
        let targets = stop_targets(&members, &stopping, absent_lead_counts);
        let now = Instant::now();
        for (id, of) in targets {
            let Some(s) = all.iter().find(|s| s.id == id).filter(|s| s.has_shim()) else {
                continue;
            };
            let mut sent = lock(&s.team_stop);
            let Some(sig) = team_stop_signal(*sent, now) else {
                continue;
            };
            *sent = Some((sent.map_or(now, |(first, _)| first), now));
            drop(sent);
            let how = if sig == libc::SIGKILL {
                "killed"
            } else {
                "stopped"
            };
            log(&format!(
                "session {id}: {how}, the lead of team {of} is gone"
            ));
            self.signal_session(s, sig, Some("team lead exited"));
        }
    }

    fn live(&self, id: &str) -> Result<Arc<Session>, ApiErr> {
        let s = self
            .session(id)
            .ok_or_else(|| api(ErrorCode::NotFound, "no such session"))?;
        if s.is_exited() || !s.has_shim() {
            return Err(api(ErrorCode::NotRunning, "session is not running"));
        }
        Ok(s)
    }

    fn layout_path(&self) -> PathBuf {
        self.cfg.dir.join("layout.json")
    }

    fn layout_get(&self) -> Value {
        let _g = lock(&self.layout_lock);
        fs::read(self.layout_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or(Value::Null)
    }

    fn layout_set(&self, p: &Value) -> Result<(), ApiErr> {
        let layout = p
            .get("layout")
            .ok_or_else(|| api(ErrorCode::InvalidParams, "layout is required"))?;
        let bytes =
            serde_json::to_vec(layout).map_err(|e| api(ErrorCode::InvalidParams, e.to_string()))?;
        if bytes.len() > MAX_LAYOUT {
            return Err(api(ErrorCode::InvalidParams, "layout is too large"));
        }
        let _g = lock(&self.layout_lock);
        write_atomic(&self.layout_path(), &bytes)
            .map_err(|e| api(ErrorCode::Internal, e.to_string()))
    }

    fn validate(&self, r: &CreateReq, prompt_at: Option<usize>) -> Result<PathBuf, ApiErr> {
        let bad = |m: &str| Err(api(ErrorCode::InvalidParams, m));
        if r.argv.is_empty() || r.argv.len() > 64 {
            return bad("argv must have 1 to 64 entries");
        }
        if r.argv.iter().enumerate().any(|(i, a)| {
            let max = if Some(i) == prompt_at {
                tmgr_ipc::api::limits::MAX_RUN_PROMPT
            } else {
                MAX_ARGV_ENTRY
            };
            a.len() > max || a.contains('\0')
        }) {
            return bad("argv entries must be at most 4096 bytes without NUL");
        }
        if r.argv[0].is_empty() {
            return bad("argv[0] must not be empty");
        }
        if !Path::new(&r.argv[0]).is_absolute() {
            return bad("argv[0] must be an absolute path");
        }
        if let Some(n) = &r.name {
            if n.chars().count() > 64
                || n.chars().any(char::is_control)
                || crate::sanitize::session_name(n, 64).is_none()
            {
                return bad("name must be 1 to 64 printable characters");
            }
        }
        if r.env_pass.len() > 64 || !r.env_pass.iter().all(|n| valid_env_name(n)) {
            return bad("invalid env_pass");
        }
        let cwd = Path::new(&r.cwd);
        if !cwd.is_absolute() || r.cwd.contains('\0') {
            return bad("cwd must be an absolute path");
        }
        let cwd = fs::canonicalize(cwd)
            .ok()
            .filter(|p| p.is_dir())
            .ok_or_else(|| {
                api(
                    ErrorCode::InvalidParams,
                    "cwd must be an existing directory",
                )
            })?;
        if cwd == Path::new("/") || self.protected_overlap(&cwd)? {
            return bad("cwd must not be /, the home directory or overlap protected paths (including the agent profile directory and secrets files)");
        }
        Ok(cwd)
    }

    fn note_client_config_dir(&self, raw: Option<&str>) {
        let Some(raw) = raw else { return };
        let forbidden = config_dir_forbidden(&self.cfg);
        let verdict = client_config_dir(raw, &forbidden).and_then(|d| {
            let mut dirs = lock(&self.client_config_dirs);
            let added = add_client_config_dir(&mut dirs, d)?;
            if added {
                if let Err(e) = save_client_config_dirs(&self.cfg.dir, &dirs) {
                    log(&format!("client config dirs: cannot save: {e}"));
                }
            }
            Ok(())
        });
        if let Err(why) = verdict {
            let over_cap = why.starts_with("exceeds");
            if over_cap || !self.config_dir_warned.swap(true, Ordering::SeqCst) {
                log(&format!("ignored a client config dir ({raw:?}): it {why}"));
            }
        }
    }

    fn client_deny_paths(&self) -> Result<Vec<PathBuf>, ApiErr> {
        let dirs = lock(&self.client_config_dirs).clone();
        client_deny_paths(&dirs).map_err(|e| {
            api(
                ErrorCode::Sandbox,
                format!("cannot establish the protected CLI config paths, no session starts: {e}"),
            )
        })
    }

    fn protected_overlap(&self, cwd: &Path) -> Result<bool, ApiErr> {
        let canon = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let mut denied = vec![canon(&self.cfg.dir), canon(&self.cfg.homes)];
        denied.extend(profile_protected_paths()?);
        denied.extend(self.client_deny_paths()?);
        let mut home = None;
        if let Some(h) = std::env::var_os("HOME").map(PathBuf::from) {
            let h = canon(&h);
            denied.extend(PROTECTED_IN_HOME.iter().map(|sub| h.join(sub)));
            home = Some(h);
        }
        Ok(home.is_some_and(|h| h.starts_with(cwd))
            || denied
                .iter()
                .any(|p| cwd.starts_with(p) || p.starts_with(cwd)))
    }

    fn revoked_path(&self) -> PathBuf {
        self.cfg.dir.join("revoked.json")
    }

    fn revoked(&self) -> Result<BTreeMap<String, u64>, ApiErr> {
        match fs::read(self.revoked_path()) {
            Ok(b) => serde_json::from_slice(&b)
                .map_err(|_| api(ErrorCode::Internal, "revoked.json is damaged")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(api(ErrorCode::Internal, e.to_string())),
        }
    }

    fn origin_is_revoked(&self, s: &Session) -> bool {
        let Some(o) = s.info().origin else {
            return false;
        };
        self.revoked()
            .map_or(true, |r| r.get(&o.link).is_some_and(|g| o.generation <= *g))
    }

    fn check_origin(
        &self,
        origin: &Origin,
        model: Option<&str>,
        req: &CreateReq,
        dir: Option<&bundle::Dir>,
        want: LinkWants,
    ) -> Result<(), ApiErr> {
        let denied = |m: &str| api(ErrorCode::Forbidden, m);
        let trust = self.link_trust(origin)?;
        let scope = &trust.scope;
        check_link_privileges(scope, want)?;
        let profile = req.profile.as_deref().unwrap_or("");
        if !scope.agents.iter().any(|a| a == profile) {
            return Err(denied("agent profile is outside the link's scope"));
        }
        if !scope.models.is_empty() && !model.is_some_and(|m| scope.models.iter().any(|a| a == m)) {
            return Err(denied("model is outside the link's scope"));
        }
        let dir = dir.ok_or_else(|| api(ErrorCode::Internal, "cwd was not opened"))?;
        if !dir.is_beneath_any(&scope.repos) {
            return Err(denied("folder is outside the link's repositories"));
        }
        let live = lock(&self.sessions)
            .values()
            .filter(|s| !s.is_exited() && s.info().origin.is_some_and(|o| o.link == origin.link))
            .count();
        if live >= scope.max as usize {
            return Err(api(
                ErrorCode::Limit,
                "the link's concurrent run limit is reached",
            ));
        }
        Ok(())
    }

    fn origin_revoke(&self, p: OriginRevokeParams) -> Result<OriginRevoked, ApiErr> {
        let _g = lock(&self.create_lock);
        let mut revoked = self.revoked()?;
        let at = revoked.entry(p.link.clone()).or_insert(0);
        *at = (*at).max(p.generation);
        let bytes =
            serde_json::to_vec(&revoked).map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
        write_atomic(&self.revoked_path(), &bytes)
            .map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
        let victims: Vec<Arc<Session>> = self
            .all()
            .into_iter()
            .filter(|s| {
                s.awaiting_exit()
                    && s.info()
                        .origin
                        .is_some_and(|o| o.link == p.link && o.generation <= p.generation)
            })
            .collect();
        let confirmed: Vec<bool> = thread::scope(|scope| {
            let jobs: Vec<_> = victims
                .iter()
                .map(|s| scope.spawn(|| terminate(s)))
                .collect();
            jobs.into_iter()
                .map(|j| j.join().unwrap_or(false))
                .collect()
        });
        let unconfirmed: Vec<String> = victims
            .iter()
            .zip(&confirmed)
            .filter(|(_, ok)| !**ok)
            .map(|(s, _)| s.info().id)
            .collect();
        Ok(OriginRevoked {
            killed: (victims.len() - unconfirmed.len()) as u32,
            unconfirmed,
        })
    }

    fn intents(&self) -> PathBuf {
        restore::store(&self.cfg.homes)
    }

    fn seed_destinations(prof: Option<&Profile>) -> Vec<String> {
        prof.map_or_else(Vec::new, |p| {
            p.sandbox
                .seed
                .iter()
                .map(|s| s.to.clone())
                .chain(p.secrets.files.iter().map(|f| f.to.clone()))
                .collect()
        })
    }

    fn trust_file_of(&self, id: &str) -> Option<String> {
        let bytes = fs::read(self.sdir(id).join("meta.json")).ok()?;
        serde_json::from_slice::<Meta>(&bytes).ok()?.trust_file
    }

    fn refuse_held(&self, agent_id: &str) -> Result<(), ApiErr> {
        let held = self.all().into_iter().any(|s| {
            s.state().kind != StateKind::Exited
                && lock(&s.inner).meta.agent_session_id.as_deref() == Some(agent_id)
        });
        if held {
            return Err(api(
                ErrorCode::Busy,
                "this conversation is already running in another tmgr session; fork it instead",
            ));
        }
        Ok(())
    }

    fn by_key(&self, key: &str) -> Option<Arc<Session>> {
        self.all()
            .into_iter()
            .find(|s| s.start_key().is_some_and(|(k, _)| k == key))
    }

    fn kept_name(
        &self,
        ctx: Option<&ResumeCtx>,
        restore_from: Option<&str>,
    ) -> Option<(bool, bool)> {
        ctx.and_then(|c| c.name_kept).or_else(|| {
            restore_from.map(|old| {
                self.session(old)
                    .map_or((false, false), |s| lock(&s.inner).meta.name_kept())
            })
        })
    }

    fn restore_run(self: &Arc<Self>, old: &str) -> Result<RestoredRun, ApiErr> {
        let store = self.intents();
        let claim = restore::claim(&store, old).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => api(ErrorCode::NotFound, e.to_string()),
            io::ErrorKind::AlreadyExists => api(ErrorCode::Busy, e.to_string()),
            _ => api(ErrorCode::InvalidParams, e.to_string()),
        })?;
        let running = self.session(old).is_some_and(|s| !s.is_exited());
        if self
            .session(old)
            .is_some_and(|s| s.resuming.load(Ordering::SeqCst))
        {
            claim.release();
            return Err(api(
                ErrorCode::Busy,
                "a resume of this session is in progress",
            ));
        }
        let result = match restore::status(&claim.intent, now_ms(), running) {
            restore::Status::Restorable if claim.intent.needs_queue_pin() => Err(api(
                ErrorCode::Forbidden,
                "this queue run was recorded without an approved executable; queue the task again",
            )),
            restore::Status::Restorable => restore::read_bundle(&store, &claim.intent)
                .map_err(|e| api(ErrorCode::InvalidParams, e.to_string()))
                .and_then(|bundle| {
                    let pinned_resume = claim
                        .intent
                        .argv_sha256
                        .is_some()
                        .then_some(&claim.intent.resume_decl);
                    self.create_run_as(
                        restore::request(&claim.intent, bundle),
                        false,
                        Some(old),
                        pinned_resume,
                        None,
                        None,
                    )
                }),
            restore::Status::Running => Err(api(ErrorCode::Busy, "the session is still running")),
            st => Err(api(ErrorCode::Forbidden, st.reason())),
        };
        match result {
            Ok((session, resumed, recorded, _)) => {
                if recorded {
                    claim.finish();
                } else {
                    log(&format!(
                        "session {old}: its restore record stays claimed because the new one was not written"
                    ));
                    claim.keep();
                }
                self.carry_checkpoints(old, &session.id);
                if self.session(old).is_some_and(|s| s.is_exited()) {
                    let _ = self.remove_as(old, "daemon", "replaced-by-restore");
                }
                log(&format!(
                    "session {old} restored as {} {}",
                    session.id,
                    format_audit("cli", "run-restore")
                ));
                Ok(RestoredRun {
                    session,
                    resumed,
                    via: None,
                })
            }
            Err(e) => {
                claim.release();
                Err(e)
            }
        }
    }

    fn resume_session(self: &Arc<Self>, q: &ResumeParams) -> Result<RestoredRun, ApiErr> {
        self.resume_session_as(q, None, "daemon", "session-resume")
    }

    fn resume_session_noted(
        self: &Arc<Self>,
        q: &ResumeParams,
        note: Option<&str>,
    ) -> Result<RestoredRun, ApiErr> {
        self.resume_session_as(q, note, "auto-restore", "runner-restart")
    }

    pub(super) fn resume_session_as(
        self: &Arc<Self>,
        q: &ResumeParams,
        note: Option<&str>,
        actor: &str,
        reason: &str,
    ) -> Result<RestoredRun, ApiErr> {
        let (old, cols, rows) = (q.id.as_str(), q.cols, q.rows);
        let s = self.session(old).ok_or_else(|| self.no_such_session(old))?;
        let profile_of_old = lock(&s.inner).meta.profile.clone();
        if let Some(o) = &q.origin {
            if q.permission_mode.is_some()
                || q.no_sandbox.is_some()
                || q.agent_session_id.is_some()
                || profile_of_old.is_none()
            {
                return Err(api(
                    ErrorCode::Forbidden,
                    "a link may resume only an agent session, without a mode, no-sandbox or conversation id override",
                ));
            }
            check_link_session(s.info().origin.as_ref(), o)?;
        }
        if q.agent_session_id.as_deref().is_some_and(|i| {
            !resume::valid_resume_id_for(profile_of_old.as_deref().unwrap_or_default(), i)
        }) {
            return Err(api(ErrorCode::InvalidParams, "invalid agent session id"));
        }
        if !s.is_exited() {
            return Err(api(ErrorCode::Busy, "the session is still running"));
        }
        if s.resuming.swap(true, Ordering::SeqCst) {
            return Err(api(
                ErrorCode::Busy,
                "a resume of this session is already in progress",
            ));
        }
        let _guard = Resuming(&s.resuming);
        if restore::is_claimed(&self.intents(), old) {
            return Err(api(
                ErrorCode::Busy,
                "a restore of this session is in progress",
            ));
        }
        if !self.session(old).is_some_and(|cur| Arc::ptr_eq(&cur, &s)) {
            return Err(api(ErrorCode::NotFound, "no such session"));
        }
        let (cols, rows) = clamp_size(cols, rows);
        let meta = lock(&s.inner).meta.clone();
        let interrupted = is_interrupted(&s.state());
        if interrupted
            && restore::pids_may_run(
                &[meta.shim_pid, meta.child_pid],
                meta.boot.as_deref(),
                restore::boot_marker().as_deref(),
            )
        {
            return Err(api(ErrorCode::Busy, "the session may still be running"));
        }
        if restore::group_may_run(
            meta.child_pid,
            meta.boot.as_deref(),
            restore::boot_marker().as_deref(),
        ) {
            return Err(api(
                ErrorCode::Busy,
                "background processes of the old session are still running; wait a moment and try again, or stop them with halt --kill",
            ));
        }
        let mut prior = s.prior_text();
        if let Some(n) = note {
            if !prior.is_empty() {
                prior.push('\n');
            }
            prior.push_str(&format!("[tmgr] {n}"));
        }
        let (info, resumed, via) = match &meta.profile {
            Some(profile) => {
                let resume_id = resume::pick_resume_id(
                    profile,
                    meta.agent_session_id.clone(),
                    || resume::id_from_log(&self.sdir(old).join("output.log"), profile),
                    note.is_some(),
                )
                .or_else(|| {
                    q.agent_session_id
                        .clone()
                        .filter(|_| q.no_sandbox.is_some())
                });
                self.resume_agent(
                    (&meta, profile.as_str()),
                    (cols, rows),
                    interrupted,
                    resume_id,
                    prior,
                    q,
                )?
            }
            None if q.permission_mode.is_some() || q.no_sandbox.is_some() => return Err(api(
                ErrorCode::Forbidden,
                "a session without an agent profile cannot be resumed with --mode or --no-sandbox",
            )),
            None => self.resume_raw(&meta, old, (cols, rows), prior)?,
        };
        restore::forget(&self.intents(), old);
        self.carry_checkpoints(old, &info.id);
        let _ = self.remove_session_as(old, actor, "replaced-by-resume");
        if note.is_none() {
            log(&format!(
                "session {old} resumed as {} ({via}) {}",
                info.id,
                format_audit(actor, reason)
            ));
        }
        Ok(RestoredRun {
            session: info,
            resumed,
            via: Some(via.into()),
        })
    }

    fn load_launch(
        &self,
        meta: &Meta,
        profile: &str,
    ) -> Result<(restore::Intent, Option<tmgr_ipc::api::RunBundle>), ApiErr> {
        let old = meta.id.as_str();
        let store = self.intents();
        match restore::load_relaunch(&self.sdir(old), old) {
            Ok(found) => Ok(found),
            Err(e) if e.kind() == io::ErrorKind::NotFound => match restore::load(&store, old) {
                Ok(intent) => {
                    let bundle = restore::read_bundle(&store, &intent)
                        .map_err(|e| api(ErrorCode::InvalidParams, e.to_string()))?;
                    Ok((intent, bundle))
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    Ok((intent_from_meta(meta, profile)?, None))
                }
                Err(e) => Err(api(ErrorCode::InvalidParams, e.to_string())),
            },
            Err(e) => Err(api(ErrorCode::InvalidParams, e.to_string())),
        }
    }

    fn session_home(&self, meta: &Meta) -> Result<PathBuf, ApiErr> {
        let env_home = std::env::var_os("HOME").map(PathBuf::from);
        self.session_home_with(meta, env_home.as_deref())
    }

    fn session_home_with(&self, meta: &Meta, real_home: Option<&Path>) -> Result<PathBuf, ApiErr> {
        if meta.no_sandbox {
            real_home
                .filter(|h| h.is_absolute())
                .map(Path::to_path_buf)
                .ok_or_else(|| {
                    api(
                        ErrorCode::Sandbox,
                        "a run without the sandbox needs an absolute HOME",
                    )
                })
        } else {
            Ok(self.cfg.homes.join(&meta.id))
        }
    }

    fn live_fork_id(&self, s: &Session, meta: &Meta, profile: &str) -> Option<String> {
        let codex = profile == "codex";
        if fork_consent(codex).is_err() {
            return None;
        }
        let env_home = std::env::var_os("HOME").map(PathBuf::from);
        self.live_fork_id_in(s, meta, profile, env_home.as_deref())
    }

    fn live_fork_id_in(
        &self,
        s: &Session,
        meta: &Meta,
        profile: &str,
        real_home: Option<&Path>,
    ) -> Option<String> {
        let codex = profile == "codex";
        let home = self.session_home_with(meta, real_home).ok()?;
        let found = if meta.no_sandbox {
            let info = s.info();
            if codex {
                let sessions: Vec<SessionInfo> = self.all().iter().map(|x| x.info()).collect();
                crate::chat::tail::codex_conversation_id(&home, &info, &sessions)
            } else {
                crate::chat::tail::claude_conversation_id(&home, &info)
            }
        } else if codex {
            #[cfg(target_os = "macos")]
            let open = crate::questions::tail::locate_codex_rollout_for_pid(
                &home,
                meta.child_pid,
                &meta.cwd,
            );
            #[cfg(not(target_os = "macos"))]
            let open: Option<PathBuf> = None;
            let path = open
                .or_else(|| crate::questions::tail::locate_codex_rollout(&home, None, &meta.cwd))?;
            crate::chat::tail::codex_rollout_id(&path)
        } else {
            let (path, id) = crate::attach::locate(&crate::attach::Source {
                home: &home,
                format: crate::attach::Format::Claude,
                cwd: &meta.cwd,
                pid: meta.child_pid,
                log_id: None,
            })?;
            id.or_else(|| {
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .map(str::to_string)
            })
        };
        found.filter(|id| resume::valid_resume_id_for(profile, id))
    }

    fn pick_fork_id(&self, s: &Session, meta: &Meta, profile: &str) -> Result<String, ApiErr> {
        resume::pick_resume_id(
            profile,
            meta.agent_session_id.clone(),
            || resume::id_from_log(&self.sdir(&meta.id).join("output.log"), profile),
            false,
        )
        .or_else(|| self.live_fork_id(s, meta, profile))
        .ok_or_else(|| {
            api(
                ErrorCode::NotFound,
                "the conversation id of this session is unknown",
            )
        })
    }

    pub(super) fn fork_session_as(
        self: &Arc<Self>,
        mut q: ForkParams,
        actor: &str,
        reason: &str,
    ) -> Result<RestoredRun, ApiErr> {
        if !valid_session_id(&q.id) {
            return Err(api(ErrorCode::InvalidParams, "invalid session id"));
        }
        if q.origin.is_none() && !resume::valid_resume_id(&q.agent_id) {
            return Err(api(ErrorCode::InvalidParams, "invalid agent session id"));
        }
        let s = self
            .session(&q.id)
            .ok_or_else(|| api(ErrorCode::NotFound, "no such session"))?;
        if let Some(o) = &q.origin {
            check_link_session(s.info().origin.as_ref(), o)?;
        }
        if s.resuming.swap(true, Ordering::SeqCst) {
            return Err(api(
                ErrorCode::Busy,
                "a resume of this session is in progress",
            ));
        }
        let _guard = Resuming(&s.resuming);
        if restore::is_claimed(&self.intents(), &q.id) {
            return Err(api(
                ErrorCode::Busy,
                "a restore of this session is in progress",
            ));
        }
        let meta = lock(&s.inner).meta.clone();
        let (profile, codex) = fork_profile(&meta)?;
        fork_consent(codex)?;
        if q.origin.is_some() {
            if q.agent_id.is_empty() {
                q.agent_id = self.pick_fork_id(&s, &meta, &profile)?;
            }
            if !resume::valid_resume_id_for(&profile, &q.agent_id) {
                return Err(api(ErrorCode::InvalidParams, "invalid agent session id"));
            }
        }
        let from_home = self.session_home(&meta)?;
        let found = if codex {
            let (path, cwd) =
                crate::questions::tail::locate_codex_rollout_of(&from_home, &q.agent_id)
                    .ok_or_else(|| {
                        api(ErrorCode::NotFound, "the conversation file was not found")
                    })?;
            if !cwd.is_some_and(|c| same_path(&c, &meta.cwd)) {
                return Err(api(
                    ErrorCode::Forbidden,
                    "the conversation was recorded in another folder than this session's",
                ));
            }
            Some(path)
        } else if meta.no_sandbox {
            crate::attach::title::locate_claude_in_cwd(&from_home, &meta.cwd, &q.agent_id)
        } else {
            crate::attach::locate(&crate::attach::Source {
                home: &from_home,
                format: crate::attach::Format::Claude,
                cwd: &meta.cwd,
                pid: 0,
                log_id: Some(&q.agent_id),
            })
            .map(|(path, _)| path)
        };
        let rel = found
            .and_then(|path| path.strip_prefix(&from_home).ok().map(Path::to_path_buf))
            .ok_or_else(|| api(ErrorCode::NotFound, "the conversation file was not found"))?;
        let (mut intent, bundle) = self.load_launch(&meta, &profile)?;
        let CwdPin { dev, ino } = intent.cwd_pin;
        same_folder(&intent.cwd, Some((dev, ino)))?;
        intent.pids.clear();
        if intent.profile != profile {
            return Err(api(
                ErrorCode::Forbidden,
                "the launch record is for another agent",
            ));
        }
        if intent.no_sandbox != meta.no_sandbox {
            return Err(api(
                ErrorCode::Forbidden,
                "the launch record does not match the session sandbox mode",
            ));
        }
        match (&q.origin, restore::status(&intent, now_ms(), false)) {
            (None, restore::Status::Restorable) => {}
            (None, restore::Status::NoSandbox) => {
                if intent.bypass {
                    return Err(api(ErrorCode::Forbidden, restore::Status::Bypass.reason()));
                }
                if now_ms().saturating_sub(intent.created_ms) > restore::TTL_MS {
                    return Err(api(ErrorCode::Forbidden, restore::Status::Expired.reason()));
                }
                if intent.agent_work
                    || intent.keyed == Some(true)
                    || intent.clone_of.is_some()
                    || meta.start_key.is_some()
                    || meta.clone_of.is_some()
                    || meta.multi
                    || meta.team.is_some()
                    || bundle.is_some()
                {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "a session started by the queue, a cloud approval, a team or agent work cannot be forked without the sandbox",
                    ));
                }
            }
            (None, st) => return Err(api(ErrorCode::Forbidden, st.reason())),
            (Some(o), restore::Status::Link) => link_restore_gate(&intent, o, now_ms())?,
            (Some(_), _) => return Err(not_this_link()),
        }
        if intent.needs_queue_pin() {
            return Err(api(
                ErrorCode::Forbidden,
                "this queue run was recorded without an approved executable; queue the task again",
            ));
        }
        let mut req = restore::request(&intent, bundle);
        if intent.no_sandbox {
            req.no_sandbox = Some(tmgr_ipc::api::NoSandbox::default());
        }
        req.origin = q.origin.clone();
        let (cols, rows) = clamp_size(q.cols, q.rows);
        req.cols = cols;
        req.rows = rows;
        if req.cloud.is_some() {
            return Err(api(ErrorCode::Forbidden, "cloud runs cannot be forked"));
        }
        req.agent_work = false;
        let name_kept = q.name.is_none().then(|| meta.name_kept());
        req.name = q
            .name
            .map(|n| n.chars().take(64).collect())
            .or(Some(meta.name.clone()));
        let pinned_resume = intent.argv_sha256.is_some().then_some(&intent.resume_decl);
        let (info, resumed, _, via) = self.create_run_as(
            req,
            intent.no_sandbox,
            None,
            pinned_resume,
            Some(ResumeCtx {
                id: Some(q.agent_id),
                text: String::new(),
                fork: Some(ForkSeed {
                    from_home,
                    rel,
                    codex,
                }),
                name_kept,
            }),
            None,
        )?;
        log(&format!(
            "session {} forked from {} ({via}) {}",
            info.id,
            q.id,
            format_audit(actor, reason)
        ));
        Ok(RestoredRun {
            session: info,
            resumed,
            via: Some(via.into()),
        })
    }

    fn check_resume_allowed(
        &self,
        meta: &Meta,
        profile: &str,
        interrupted: bool,
        flags: &ResumeParams,
    ) -> Result<
        (
            restore::Intent,
            Option<tmgr_ipc::api::RunBundle>,
            restore::Status,
        ),
        ApiErr,
    > {
        let old = meta.id.as_str();
        let (mut intent, bundle) = self.load_launch(meta, profile)?;
        let CwdPin { dev, ino } = intent.cwd_pin;
        same_folder(&intent.cwd, Some((dev, ino)))?;
        if !interrupted {
            intent.pids.clear();
        }
        let status = restore::status(&intent, now_ms(), false);
        let flagged = flags.permission_mode.is_some() || flags.no_sandbox.is_some();
        let relaxed = flagged || status == restore::Status::Expired;
        if flags.origin.is_some()
            && !matches!(
                status,
                restore::Status::Link | restore::Status::Running | restore::Status::Restoring
            )
        {
            return Err(not_this_link());
        }
        match status {
            restore::Status::Restorable if intent.needs_queue_pin() => return Err(api(
                ErrorCode::Forbidden,
                "this queue run was recorded without an approved executable; queue the task again",
            )),
            restore::Status::Restorable => {}
            restore::Status::Running | restore::Status::Restoring => {
                return Err(api(ErrorCode::Busy, "the session may still be running"))
            }
            restore::Status::NoSandbox if !relaxed => return Err(needs_no_sandbox()),
            restore::Status::Bypass if !relaxed => return Err(needs_bypass_flag()),
            restore::Status::Link => match &flags.origin {
                Some(o) => link_restore_gate(&intent, o, now_ms())?,
                None => return Err(api(ErrorCode::Forbidden, status.reason())),
            },
            _ => {}
        }
        if relaxed {
            if intent.needs_queue_pin()
                || intent.agent_work
                || intent.keyed == Some(true)
                || intent.clone_of.is_some()
                || meta.start_key.is_some()
                || meta.clone_of.is_some()
                || meta.multi
                || meta.team.is_some()
                || bundle.is_some()
            {
                return Err(api(
                    ErrorCode::Forbidden,
                    "a session started by the queue, a cloud approval, a team or agent work cannot be resumed with --mode or --no-sandbox, or after it expired",
                ));
            }
            let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
            let prof = known_profile(&set, profile)?;
            let want_bypass = flags.permission_mode.as_deref() == Some("bypass");
            if let Some(m) = flags.permission_mode.as_deref().filter(|_| !want_bypass) {
                resolve_mode(prof, Some(m))?;
            }
            let old_bypass = intent.bypass;
            if intent.no_sandbox && flags.no_sandbox.is_none() {
                return Err(needs_no_sandbox());
            }
            if !intent.no_sandbox && flags.no_sandbox.is_some() {
                return Err(api(
                    ErrorCode::Forbidden,
                    "this session was recorded inside the sandbox home and cannot be moved out; start from it with fork or a new session",
                ));
            }
            if old_bypass && !want_bypass {
                return Err(needs_bypass_flag());
            }
            if status == restore::Status::Expired && !self.cfg.homes.join(old).is_dir() {
                return Err(api(
                    ErrorCode::NotFound,
                    "the run home of this expired session is gone, so its conversation cannot be resumed; start it again with tmgr run",
                ));
            }
        }
        Ok((intent, bundle, status))
    }

    fn resume_agent(
        self: &Arc<Self>,
        (meta, profile): (&Meta, &str),
        (cols, rows): (u16, u16),
        interrupted: bool,
        mut id: Option<String>,
        prior: String,
        flags: &ResumeParams,
    ) -> Result<(SessionInfo, bool, &'static str), ApiErr> {
        let (old, name) = (meta.id.as_str(), meta.name.clone());
        let (intent, bundle, status) =
            self.check_resume_allowed(meta, profile, interrupted, flags)?;
        let relaxed = flags.permission_mode.is_some()
            || flags.no_sandbox.is_some()
            || status == restore::Status::Expired;
        let mut req = restore::request(&intent, bundle);
        req.origin = flags.origin.clone();
        req.cols = cols;
        req.rows = rows;
        req.name = Some(name);
        let mut manual = false;
        if relaxed {
            if let Some(m) = &flags.permission_mode {
                req.permission_mode = Some(m.clone());
            }
            manual = true;
            if let Some(ns) = &flags.no_sandbox {
                let agent_id = id.take().ok_or_else(|| missing_conversation_id(profile))?;
                req.no_sandbox = Some(ns.clone());
                req.external_resume = Some(tmgr_ipc::api::ExternalResume {
                    id: agent_id,
                    fork: false,
                });
            }
        }
        let pinned_resume = intent.argv_sha256.is_some().then_some(&intent.resume_decl);
        let (info, resumed, _, via) = self.create_run_as(
            req,
            manual,
            Some(old),
            pinned_resume,
            Some(ResumeCtx {
                id,
                text: prior,
                fork: None,
                name_kept: Some(meta.name_kept()),
            }),
            None,
        )?;
        Ok((info, resumed, via))
    }

    fn resume_raw(
        self: &Arc<Self>,
        meta: &Meta,
        old: &str,
        (cols, rows): (u16, u16),
        prior: String,
    ) -> Result<(SessionInfo, bool, &'static str), ApiErr> {
        let dir = same_folder(&meta.cwd, meta.cwd_id)?;
        let extra = RunExtra {
            resume_of: Some(ResumeSeed {
                from: old.to_string(),
                text: prior,
            }),
            name_kept: Some(meta.name_kept()),
            ..RunExtra::default()
        };
        let info = self.create_with(
            CreateReq {
                argv: meta.argv.clone(),
                cwd: dir.path.display().to_string(),
                name: Some(meta.name.clone()),
                profile: None,
                cols,
                rows,
                env_pass: meta.env_pass.clone(),
                task: meta.task,
            },
            (None, Some(&dir), None),
            (None, &extra),
            Some(old),
        )?;
        Ok((info, false, "rerun"))
    }

    fn check_parent(&self, parent: &str, task: Option<TaskRef>) -> Result<(), ApiErr> {
        let known = self
            .session(parent)
            .map(|s| (s.is_exited(), lock(&s.inner).meta.task));
        parent_verdict(parent, known, task).map_err(|m| api(ErrorCode::InvalidParams, m))
    }

    fn check_parent_preflight(&self, parent: &str, task: Option<TaskRef>) -> Result<(), ApiErr> {
        let known = self
            .session(parent)
            .map(|s| (s.is_exited(), lock(&s.inner).meta.task));
        parent_verdict_with(parent, known, task, false)
            .map_err(|m| api(ErrorCode::InvalidParams, m))
    }

    fn create_run(
        self: &Arc<Self>,
        req: RunCreateReq,
        manual: bool,
    ) -> Result<SessionInfo, ApiErr> {
        self.create_run_as(req, manual, None, None, None, None)
            .map(|(info, _, _, _)| info)
    }

    pub(super) fn create_manager_run(
        self: &Arc<Self>,
        req: RunCreateReq,
        top: Option<bool>,
    ) -> Result<SessionInfo, ApiErr> {
        self.create_run_staged(req, true, None, None, None, None, None, top)
            .map(|(info, _, _, _)| info)
    }

    fn create_orchestrator(
        self: &Arc<Self>,
        req: OrchestratorCreateReq,
    ) -> Result<SessionInfo, ApiErr> {
        if !valid_start_key(&req.start_key) {
            return Err(api(
                ErrorCode::InvalidParams,
                "start_key must be 1 to 64 characters of A-Za-z0-9._:-",
            ));
        }
        let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
        let prof = known_profile(&set, &req.profile)?;
        let mut argv = orchestrator::argv(prof).map_err(|(code, m)| api(code, m))?;
        let enforced = sandbox::network_restriction_enforced();
        if !enforced && !orchestrator::tools_pinned(&argv) {
            return Err(api(
                ErrorCode::Forbidden,
                "the orchestrator needs network restriction or an agent limited to reading and writing files",
            ));
        }
        let run = req.as_run();
        let hash =
            tmgr_ipc::api::sha256_hex(format!("orchestrator.v1\0{}", params_hash(&run)).as_bytes());
        let _keyed = lock(&self.key_lock);
        if let Some(existing) = self.by_key(&req.start_key) {
            return if existing.start_key().is_some_and(|(_, h)| h == hash) {
                Ok(existing.info())
            } else {
                Err(api(
                    ErrorCode::Busy,
                    "start key already used for a different request",
                ))
            };
        }
        let dir = bundle::open_dir(&run).map_err(|(code, m)| api(code, m))?;
        orchestrator::check_cwd(&dir.path, unsafe { libc::getuid() })
            .map_err(|(code, m)| api(code, m))?;
        let path = std::env::var_os("PATH").unwrap_or_default();
        argv[0] = match &req.exe_pin {
            None => {
                resolve_exe(&argv[0], &path, None).map_err(|e| api(ErrorCode::InvalidParams, e))?
            }
            Some(pin) => {
                check_pin_fields(pin)?;
                check_pin(&argv[0], &path, pin)?
            }
        }
        .display()
        .to_string();
        let extra = RunExtra {
            start: Some((req.start_key.clone(), hash)),
            egress: if enforced {
                Some(
                    prof.egress_allow()
                        .map_err(|e| api(ErrorCode::InvalidParams, e))?,
                )
            } else {
                None
            },
            run_id_env: true,
            ..RunExtra::default()
        };
        self.create_with(
            CreateReq {
                argv,
                cwd: dir.path.display().to_string(),
                name: req.name,
                profile: Some(req.profile),
                cols: run.cols,
                rows: run.rows,
                env_pass: Vec::new(),
                task: None,
            },
            (None, Some(&dir), None),
            (Some(prof), &extra),
            None,
        )
    }

    fn precheck_pin(&self, req: &RunCreateReq) -> Result<Option<ExeCheck>, ApiErr> {
        check_argv_sha256(req)?;
        let Some(pin) = &req.exe_pin else {
            return Ok(None);
        };
        check_pin_fields(pin)?;
        let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
        let Some(cmd) = set
            .get(&req.profile)
            .and_then(|p| p.command.first().cloned())
        else {
            return Ok(None);
        };
        let path = std::env::var_os("PATH").unwrap_or_default();
        let done = check_pin(&cmd, &path, pin);
        Ok(Some((cmd, done)))
    }

    fn create_run_as(
        self: &Arc<Self>,
        req: RunCreateReq,
        manual: bool,
        restore_from: Option<&str>,
        pinned_resume: Option<&Option<restore::ResumeRec>>,
        resume_ctx: Option<ResumeCtx>,
        grant: Option<&unrestricted::PinGrant>,
    ) -> Result<(SessionInfo, bool, bool, &'static str), ApiErr> {
        self.create_run_staged(
            req,
            manual,
            restore_from,
            pinned_resume,
            resume_ctx,
            grant,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn create_run_staged(
        self: &Arc<Self>,
        req: RunCreateReq,
        manual: bool,
        restore_from: Option<&str>,
        pinned_resume: Option<&Option<restore::ResumeRec>>,
        resume_ctx: Option<ResumeCtx>,
        grant: Option<&unrestricted::PinGrant>,
        staged_handoff: Option<StagedHandoff>,
        manager_top: Option<bool>,
    ) -> Result<(SessionInfo, bool, bool, &'static str), ApiErr> {
        check_external_resume(&req, manual, restore_from, resume_ctx.as_ref())?;
        if grant.is_some() && !req.manager {
            return Err(api(
                ErrorCode::Internal,
                "an unrestricted start is only for a manager",
            ));
        }
        let _only_manager = req.manager.then(|| lock(&self.mgr.create));
        if req.manager {
            crate::manager::check_create(
                &req,
                true,
                self.live_manager().is_some(),
                grant.is_some(),
            )
            .map_err(|(c, m)| api(c, m))?;
            if let Some(top) = manager_top {
                crate::mgr_rpc::top::apply_top(&self.cfg.dir, Some(top)).map_err(|e| {
                    api(
                        ErrorCode::Internal,
                        format!("cannot update the top manager flag: {e}"),
                    )
                })?;
            }
        }
        check_no_sandbox_admission(&req, manual)?;
        let external = req.external_resume.clone();
        let _external = external
            .as_ref()
            .filter(|e| !e.fork)
            .map(|e| {
                let guard = lock(&self.external_lock);
                self.refuse_held(&e.id).map(|()| guard)
            })
            .transpose()?;
        let start = match &req.start_key {
            Some(k) if !valid_start_key(k) => {
                return Err(api(
                    ErrorCode::InvalidParams,
                    "start_key must be 1 to 64 characters of A-Za-z0-9._:-",
                ))
            }
            Some(k) => Some((k.clone(), params_hash(&req))),
            None => None,
        };
        let keyed = start.is_some();
        let multi = !req.clones.is_empty();
        if multi {
            check_multi_request(&req)?;
        }
        let prechecked = self.precheck_pin(&req)?;
        let _keyed = start.as_ref().map(|_| lock(&self.key_lock));
        if let Some((key, hash)) = &start {
            if let Some(existing) = self.by_key(key) {
                return if existing.start_key().is_some_and(|(_, h)| h == *hash) {
                    Ok((existing.info(), false, true, "fresh"))
                } else {
                    Err(api(
                        ErrorCode::Busy,
                        "start key already used for a different request",
                    ))
                };
            }
        }
        if let Some(t) = &req.team {
            t.validate().map_err(|m| api(ErrorCode::InvalidParams, m))?;
            if req.origin.is_some() {
                return Err(api(
                    ErrorCode::InvalidParams,
                    "a team label cannot be combined with origin",
                ));
            }
        }
        let checked = bundle::check(&req, tmgr_ipc::api::limits::MAX_BUNDLE)
            .map_err(|(code, m)| api(code, m))?;
        let pinned = match &checked {
            None => Some(bundle::open_dir(&req).map_err(|(code, m)| api(code, m))?),
            Some(_) => None,
        };
        let dir = checked.as_ref().map(|c| &c.dir).or(pinned.as_ref());
        let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
        let prof = known_profile(&set, &req.profile)?;
        if req.manager && prof.source != profile::Source::Builtin {
            return Err(api(
                ErrorCode::InvalidParams,
                "manager supports only the built-in claude-code, codex and agy profiles",
            ));
        }
        hold_at("TMGR_TEST_HOLD_AFTER_PROFILE");
        let id_approved = check_resume_pin(prof.resume.as_ref().map(resume_rec), pinned_resume)?;
        let cloud = cloud_verdict(&req);
        let no_sandbox = req.no_sandbox.is_some();
        let mut plan = plan_mode(
            prof,
            &req,
            &cloud,
            manual,
            !no_sandbox,
            sandbox::network_restriction_enforced(),
        )?;
        if no_sandbox {
            plan.restricted = false;
        }
        let (mode, perm_args) = (plan.mode.clone(), plan.args.clone());
        let exempt = (!no_sandbox && dir.is_some_and(|d| self.is_exempt_dir(d)))
            .then_some(req.origin.is_some());
        let audit = agentwork::audit_note(mode.as_deref(), no_sandbox, exempt);
        if req.agent_work {
            check_agent_work(&req, mode.as_deref())?;
        } else if req.cloud.is_some() {
            return Err(api(
                ErrorCode::Forbidden,
                "a cloud approval is only accepted for agent work runs",
            ));
        }
        if let Some(b) = &req.bundle {
            match (
                b.launch.permission_mode.as_deref(),
                plan.requested.as_deref(),
            ) {
                (Some(x), Some(y)) if x == y => {}
                (None, None | Some("ask")) => {}
                _ => {
                    return Err(api(
                        ErrorCode::InvalidParams,
                        "bundle permission_mode differs from the effective mode",
                    ))
                }
            }
        }
        let objects = match (&req.clone_of, dir) {
            (Some(_), _) if req.origin.is_some() => {
                return Err(api(
                    ErrorCode::Forbidden,
                    "clone_of is not accepted for link runs",
                ))
            }
            (Some(repo), Some(d)) => {
                vec![clone::check(d, repo, &self.cfg.homes).map_err(|(code, m)| api(code, m))?]
            }
            _ if multi => {
                let task = req
                    .task
                    .ok_or_else(|| api(ErrorCode::InvalidParams, "agent_work needs a task"))?;
                let primary = crate::cloud::check_primary(&req, task)
                    .map_err(|m| api(ErrorCode::Forbidden, m))?
                    .ok_or_else(|| {
                        api(
                            ErrorCode::Forbidden,
                            "clones need an approval of a repository set",
                        )
                    })?;
                let dir = dir.ok_or_else(|| {
                    api(
                        ErrorCode::InvalidParams,
                        "cwd must be an existing directory",
                    )
                })?;
                let specs: Vec<(String, String)> = req
                    .clones
                    .iter()
                    .map(|c| (c.name.clone(), c.clone_of.clone()))
                    .collect();
                clone::check_multi(dir, &primary, &specs, req.team.as_ref(), &self.cfg.homes)
                    .map_err(|(code, m)| api(code, m))?
            }
            _ => Vec::new(),
        };
        let fork = resume_ctx.as_ref().and_then(|c| c.fork.clone());
        let home_kept = restore_from.is_some_and(|old| self.cfg.homes.join(old).is_dir());
        let by_id = match resume_ctx.as_ref().and_then(|c| c.id.as_deref()) {
            Some(id) if fork.as_ref().is_some_and(|f| f.codex) => {
                if id_approved && fork_approved(pinned_resume) {
                    prof.fork_argv_by_id(req.model.as_deref(), &perm_args, id)
                } else {
                    Ok(None)
                }
            }
            Some(id) if (home_kept || fork.is_some()) && id_approved => {
                prof.resume_argv_by_id(req.model.as_deref(), &perm_args, id)
            }
            _ => Ok(None),
        }
        .map_err(|e| api(ErrorCode::InvalidParams, e))?;
        if fork.is_some() && by_id.is_none() {
            return Err(api(
                ErrorCode::Forbidden,
                "this agent cannot be forked: its profile has no resume by id",
            ));
        }
        let external_argv = match (&external, dir) {
            (Some(e), Some(d)) => Some(external_argv(
                prof,
                (req.model.as_deref(), &perm_args),
                e,
                id_approved,
                (&req.cwd, &d.path),
            )?),
            _ => None,
        };
        let (resume, via) = match (external_argv, by_id) {
            (Some((argv, via)), _) => (Some(argv), via),
            (None, Some(argv)) => (Some(argv), "id"),
            (None, None) if home_kept => (
                prof.resume_argv_with(req.model.as_deref(), &perm_args)
                    .map_err(|e| api(ErrorCode::InvalidParams, e))?,
                "continue",
            ),
            (None, None) => (None, "fresh"),
        };
        let resumed = resume.is_some();
        let via = match (resumed, fork.is_some()) {
            (true, true) => "fork",
            (true, false) => via,
            _ => "fresh",
        };
        let mut argv = match resume {
            Some(mut argv) => {
                if fork.as_ref().is_some_and(|f| !f.codex) {
                    argv.push("--fork-session".to_string());
                }
                argv
            }
            None => prof
                .argv_with(req.model.as_deref(), &perm_args)
                .map_err(|e| api(ErrorCode::InvalidParams, e))?,
        };
        let explicit = match (req.trust_cwd == Some(true) && !no_sandbox, &prof.trust) {
            (false, _) => None,
            (true, Some(t)) => Some(t.clone()),
            (true, None) => {
                return Err(api(
                    ErrorCode::InvalidParams,
                    format!(
                        "profile {} has no folder-trust entry to pre-accept",
                        prof.id
                    ),
                ))
            }
        };
        let unattended =
            req.start_key.is_some() || req.clone_of.is_some() || req.origin.is_some() || multi;
        let remembered = explicit.is_none()
            && !no_sandbox
            && !unattended
            && dir.is_some_and(|d| folders::is_trusted(&self.cfg.homes, &d.path, d.id()));
        let via_repo = explicit.is_none()
            && !no_sandbox
            && req.trust_via_repo == Some(true)
            && req.start_key.is_none()
            && req.origin.is_none()
            && match (&req.clone_of, multi) {
                (Some(r), false) => objects.first().is_some_and(|o| {
                    o.task_clone && folders::is_trusted(&self.cfg.homes, Path::new(r), o.repo_id)
                }),
                (None, true) => {
                    objects.len() == req.clones.len()
                        && objects.iter().zip(&req.clones).all(|(o, c)| {
                            o.task_clone
                                && folders::is_trusted(
                                    &self.cfg.homes,
                                    Path::new(&c.clone_of),
                                    o.repo_id,
                                )
                        })
                }
                _ => false,
            };
        let (trust, trust_note) = match (explicit, &prof.trust) {
            (Some(t), _) => (Some(t), Some(worklog::TRUST_PRE_ACCEPTED)),
            (None, Some(t)) if remembered => (Some(t.clone()), Some(worklog::TRUST_REMEMBERED)),
            (None, Some(t)) if via_repo => (Some(t.clone()), Some(worklog::TRUST_REPO)),
            _ => (None, None),
        };
        let learn_trust = trust.is_none()
            && !no_sandbox
            && !unattended
            && restore_from.is_none()
            && dir.is_some()
            && prof.id == "claude-code"
            && prof.source == profile::Source::Builtin
            && prof.trust.is_some();
        let permission_cards = req.permission_cards
            && prof.source == profile::Source::Builtin
            && permit_hook::supported_profile(&prof.id);
        let forking = fork.is_some() || external.as_ref().is_some_and(|e| e.fork);
        let handoff_from = req.parent_session.clone().filter(|p| valid_parent(p));
        let run_name = req
            .name
            .as_deref()
            .and_then(|n| crate::sanitize::session_name(n, 64))
            .or_else(|| {
                handoff_from
                    .as_deref()
                    .and_then(|parent| self.session(parent))
                    .and_then(|s| lock(&s.inner).meta.carried_switch_name())
            });
        let mut extra = RunExtra {
            link_wants: link_wants(&req),
            trust,
            trust_note,
            learn_trust,
            permission_mode: mode.clone(),
            clone_of: req.clone_of.clone(),
            objects,
            multi,
            start,
            prompt_at: None,
            egress: None,
            mode_note: plan.note.clone(),
            run_id_env: false,
            name_kept: self.kept_name(resume_ctx.as_ref(), restore_from),
            resume_of: match (restore_from, resume_ctx) {
                (Some(old), Some(c)) => Some(ResumeSeed {
                    from: old.to_string(),
                    text: c.text,
                }),
                _ => None,
            },
            fork,
            no_sandbox: req.no_sandbox.as_ref().map(|n| n.env.clone()),
            permission_cards,
            checkpoints: req.checkpoints,
            team: req.team.clone(),
            agent_session_id: external.as_ref().filter(|e| !e.fork).map(|e| e.id.clone()),
            handoff_from,
            manager: req.manager,
            spawn_card: req.spawn_card.clone(),
            unrestricted: grant.is_some(),
            staged_handoff,
            handoff_md_from_prompt: None,
            audit_actor: None,
            audit_reason: restore_from.map(|_| "run-restore".to_owned()),
        };
        if plan.restricted {
            extra.egress = Some(
                prof.egress_allow()
                    .map_err(|e| api(ErrorCode::InvalidParams, e))?,
            );
        }
        if argv.is_empty() {
            return Err(api(ErrorCode::InvalidParams, "profile has no command"));
        }
        let path = std::env::var_os("PATH").unwrap_or_default();
        argv[0] = match (&req.exe_pin, prechecked) {
            (None, _) => resolve_exe(&argv[0], &path, None)
                .map_err(|e| api(ErrorCode::InvalidParams, e))?
                .display()
                .to_string(),
            (Some(_), Some((cmd, done))) if cmd == argv[0] => done?.display().to_string(),
            (Some(p), _) => check_pin(&argv[0], &path, p)?.display().to_string(),
        };
        if let Some(want) = &req.argv_sha256 {
            let mut basis = prof
                .approved_argv(req.model.as_deref(), &plan.pin_args)
                .map_err(|e| api(ErrorCode::InvalidParams, e))?;
            basis[0].clone_from(&argv[0]);
            if tmgr_ipc::api::argv_sha256(&basis) != *want {
                return Err(api(
                    ErrorCode::Forbidden,
                    "the agent command line differs from the approved one",
                ));
            }
        }
        if forking && prof.id == "codex" {
            let mut probe = prof.command.clone();
            probe[0].clone_from(&argv[0]);
            crate::exe::codex_fork_supported(&crate::exe::version_output(&probe))
                .map_err(|m| api(ErrorCode::Forbidden, m))?;
        }
        if permission_cards && prof.id == "claude-code" {
            argv.push("--settings".to_string());
            argv.push(permit_hook::claude_settings(&self.cfg.self_exe));
        }
        if req.manager {
            self.mgr.clear_owner_only_events();
        }
        if req.manager && prof.id == "claude-code" {
            if grant.is_some() {
                argv.push("--strict-mcp-config".to_string());
            }
            argv.push("--mcp-config".to_string());
            argv.push(crate::manager::claude_mcp_config(&self.cfg.self_exe));
            argv.push("--allowedTools".to_string());
            argv.push(crate::manager::claude_allowed_tools());
        }
        argv.extend(crate::artifact_hint::session_args(
            prof.source == profile::Source::Builtin,
            &prof.id,
            crate::artifact_hint::config_dir().as_deref(),
        ));
        if let (false, Some(_), Some(b)) = (resumed, &checked, &req.bundle) {
            let args = prof.prompt_args(&bundle::prompt_with(
                b,
                req.team.as_ref(),
                req.finish_marker && req.team.is_none(),
            ));
            extra.prompt_at = prof
                .prompt
                .args
                .iter()
                .position(|a| a == "{prompt}")
                .filter(|_| !args.is_empty())
                .map(|i| argv.len() + i);
            argv.extend(args);
        } else if let (false, Some(p)) = (resumed, req.prompt.as_deref()) {
            let cleaned = crate::bundle::clean(p);
            let args = prof.prompt_args(&cleaned);
            extra.prompt_at = prof
                .prompt
                .args
                .iter()
                .position(|a| a == "{prompt}")
                .filter(|_| !args.is_empty())
                .map(|i| argv.len() + i);
            argv.extend(args);
            if prof.prompt.mode == profile::PromptMode::None && extra.staged_handoff.is_none() {
                extra.handoff_md_from_prompt = Some(cleaned);
            }
        }
        let pin = dir.map(|d| {
            let (dev, ino) = d.id();
            CwdPin { dev, ino }
        });
        let info = self.create_with(
            CreateReq {
                argv,
                cwd: dir
                    .as_ref()
                    .map_or(req.cwd.clone(), |d| d.path.display().to_string()),
                name: run_name,
                profile: Some(req.profile.clone()),
                cols: req.cols,
                rows: req.rows,
                env_pass: Vec::new(),
                task: req.task,
            },
            (
                checked.as_ref(),
                dir,
                req.origin.as_ref().map(|o| (o, req.model.as_deref())),
            ),
            (Some(prof), &extra),
            restore_from,
        )?;
        let mut recorded = false;
        let cloud_run = matches!(cloud, Some(Ok(())));
        let info_model = req.model.clone();
        if multi {
            log(&format!(
                "session {}: a multi-repository run is not restored after a restart",
                info.id
            ));
        }
        if let Some(cwd_pin) = pin.filter(|_| !multi && !req.manager) {
            let intent = restore::Intent {
                v: 1,
                session: info.id.clone(),
                profile: req.profile,
                model: req.model,
                name: info.name.clone(),
                cwd: info.cwd.clone(),
                cwd_pin,
                task: req.task,
                bundle_sha256: checked.as_ref().map(|c| c.sha256.clone()),
                origin: req.origin,
                permission_mode: mode,
                clone_of: req.clone_of,
                agent_work: req.agent_work,
                keyed: Some(keyed),
                resume_decl: match pinned_resume {
                    Some(pinned) => pinned.clone(),
                    None => req
                        .argv_sha256
                        .as_ref()
                        .and_then(|_| prof.resume.as_ref().map(resume_rec)),
                },
                exe_pin: req.exe_pin,
                argv_sha256: req.argv_sha256,
                bypass: plan.bypass,
                no_sandbox,
                permission_cards,
                boot: restore::boot_marker(),
                pids: vec![info.shim_pid, info.child_pid],
                created_ms: info.created_ms,
                cols: info.cols,
                rows: info.rows,
            };
            let canonical = checked.as_ref().map(|c| c.canonical.as_str());
            if let Err(e) = restore::save_relaunch(&self.sdir(&info.id), &intent, canonical) {
                log(&format!(
                    "session {}: relaunch record not written: {e}",
                    info.id
                ));
            }
            recorded = restore::record(&self.intents(), &intent, canonical)
                .map_err(|e| {
                    log(&format!(
                        "session {}: restore record not written: {e}",
                        info.id
                    ));
                })
                .is_ok();
            if let Some(s) = self.session(&info.id) {
                restore::on_state(&self.intents(), &info.id, &s.state());
            }
        }
        if let (true, Some(task), Some(s)) = (req.agent_work, req.task, self.session(&info.id)) {
            *lock(&s.aw_pending) = Some(agentwork::Intent {
                task,
                parent: req.parent_session.clone().filter(|p| valid_parent(p)),
                agent: info.profile.clone().unwrap_or_default(),
                model: info_model,
                hold_success: holds_success(cloud_run, req.team.as_ref()),
                audit,
                role: req.team.as_ref().map(|t| match t.role {
                    TeamRole::Lead => "lead".to_string(),
                    TeamRole::Worker(k) => format!("worker-{k}"),
                }),
            });
            s.prepare_agent_work();
        }
        Ok((info, resumed, recorded, via))
    }

    fn create(self: &Arc<Self>, req: CreateReq) -> Result<SessionInfo, ApiErr> {
        let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
        let prof = match &req.profile {
            None => None,
            Some(pid) => Some(set.get(pid).ok_or_else(|| {
                let what =
                    profile::removed(pid).unwrap_or_else(|| format!("unknown profile {pid}"));
                api(ErrorCode::UnknownProfile, what)
            })?),
        };
        let extra = RunExtra {
            audit_actor: Some(CLIENT_CLI.to_owned()),
            audit_reason: Some("session-create".to_owned()),
            ..RunExtra::default()
        };
        self.create_with(req, (None, None, None), (prof, &extra), None)
    }

    fn is_exempt_dir(&self, dir: &bundle::Dir) -> bool {
        objects_exempt::ident_fd(dir.raw_fd())
            .is_ok_and(|id| objects_exempt::is_exempt(&self.cfg.homes, &dir.path, &id))
    }

    fn create_with(
        self: &Arc<Self>,
        req: CreateReq,
        (bundle, dir, origin): (
            Option<&bundle::Checked>,
            Option<&bundle::Dir>,
            Option<OriginArg<'_>>,
        ),
        (prof, extra): (Option<&Profile>, &RunExtra),
        restore_from: Option<&str>,
    ) -> Result<SessionInfo, ApiErr> {
        let cwd = self.validate(&req, extra.prompt_at)?;
        if extra.no_sandbox.is_none() {
            sandbox::landlock_tier(landlock_abi()).map_err(|e| api(ErrorCode::Sandbox, e))?;
        }
        let matcher = match prof {
            None => None,
            Some(p) => Some(Matcher::new(p).map_err(|e| api(ErrorCode::UnknownProfile, e))?),
        };
        if dir.is_some_and(|d| d.path != cwd) {
            return Err(api(
                ErrorCode::InvalidParams,
                "cwd changed after the bundle was checked",
            ));
        }
        let opened;
        let dir = match dir {
            Some(d) => d,
            None => {
                opened = bundle::open_path(cwd.clone()).map_err(|(code, m)| api(code, m))?;
                &opened
            }
        };
        let exempt = extra.no_sandbox.is_none() && self.is_exempt_dir(dir);
        if extra.no_sandbox.is_none() && !exempt {
            let checked = if extra.manager {
                clone::check_stores_for_manager(dir)
            } else {
                clone::check_stores(dir)
            };
            checked.map_err(|(code, m)| api(code, m))?;
        }
        let _g = lock(&self.create_lock);
        let mut repo_trust_dropped = false;
        let _fence = match origin {
            Some(_) => Some(trust::fence_shared().map_err(|e| api(ErrorCode::Busy, e))?),
            None => None,
        };
        if let Some((o, model)) = origin {
            self.check_origin(o, model, &req, Some(dir), extra.link_wants)?;
        }
        if exempt {
            log(&format!(
                "object_exempt.used: shared-object check skipped for {} (start from {})",
                dir.path.display(),
                if origin.is_some() {
                    "a link"
                } else {
                    "this machine"
                }
            ));
        }
        {
            let sessions = lock(&self.sessions);
            let active_agents = sessions
                .values()
                .filter(|s| !s.is_shell() && !s.is_exited())
                .count();
            if active_agents >= self.cfg.max_sessions {
                return Err(api(
                    ErrorCode::Limit,
                    format!("too many active sessions (limit {})", self.cfg.max_sessions),
                ));
            }
            if bundle.is_some() && sessions.values().any(|s| s.identity_unknown()) {
                return Err(api(
                    ErrorCode::Busy,
                    "a session from an older runner has an unknown directory identity; \
                     bundled runs are refused until it exits",
                ));
            }
            if extra.trust_note == Some(worklog::TRUST_REPO)
                && sessions
                    .values()
                    .any(|s| s.awaiting_exit() && dir.path.starts_with(s.info().cwd))
            {
                repo_trust_dropped = true;
            }
            let id = dir.id();
            if sessions.values().any(|s| {
                !s.is_exited()
                    && s.holds_cwd(id, &dir.path)
                        .is_some_and(|their_bundle| bundle.is_some() || their_bundle)
            }) {
                return Err(api(
                    ErrorCode::Busy,
                    "another session is running in this directory",
                ));
            }
        }
        let id = new_session_id();
        let sdir = self.sdir(&id);
        let home = self.cfg.homes.join(&id);
        let mut moved_home = false;
        let is_codex = prof.is_some_and(|p| p.id == "codex");
        if let Some(old) = restore_from {
            for line in finish_guards(&self.sdir(old)) {
                log(&format!("session {old}: {line}"));
            }
            if !restore::staging_complete(&self.sdir(old)) {
                return Err(api(
                    ErrorCode::Internal,
                    "the refreshed logins of the old session could not be staged for tmgr agents sync; nothing was restored",
                ));
            }
            let moved = restore::adopt_home(&self.cfg.homes, old, &id, is_codex).map_err(|e| {
                api(
                    ErrorCode::Internal,
                    format!("cannot reuse the run home: {e}"),
                )
            })?;
            moved_home = moved;
            if moved {
                let mut tos = Self::seed_destinations(prof);
                tos.extend(self.trust_file_of(old));
                match restore::clear_seed_destinations(&home, &tos) {
                    Ok(removed) => {
                        for r in removed {
                            log(&format!("session {id}: removed the old copy at {r}"));
                        }
                    }
                    Err(e) => {
                        if !restore::return_home(&self.cfg.homes, &id, old, is_codex) {
                            log(&format!(
                                "session {old}: its home stays at {} after a failed restore",
                                home.display()
                            ));
                        }
                        return Err(api(
                            ErrorCode::Sandbox,
                            format!("cannot clear the old logins in the run home: {e}"),
                        ));
                    }
                }
            }
        }
        let without_trust;
        let extra = if repo_trust_dropped {
            without_trust = RunExtra {
                trust: None,
                trust_note: None,
                ..extra.clone()
            };
            &without_trust
        } else {
            extra
        };
        let mut installed = None;
        let result = self.spawn_session(
            &req,
            &cwd,
            &id,
            (&sdir, &home),
            (bundle, dir, origin.map(|(o, _)| o), &mut installed),
            (matcher, prof, extra),
        );
        if result.is_err() {
            if let Some(prior) = &installed {
                bundle::restore(prior);
            }
            let home_kept = match restore_from {
                Some(old) if moved_home => {
                    !restore::return_home(&self.cfg.homes, &id, old, is_codex)
                }
                _ => false,
            };
            let _ = fs::remove_dir_all(&sdir);
            if home_kept {
                log(&format!(
                    "session {id}: kept the restored home after a failed start"
                ));
            } else {
                let _ = fs::remove_dir_all(&home);
            }
        }
        result
    }

    fn start_shim(
        &self,
        id: &str,
        sdir: &Path,
        dir: &bundle::Dir,
        adopt_secret: &str,
        before_spawn: impl FnOnce() -> Result<(), ApiErr>,
    ) -> Result<(UnixStream, ShimHello, u32), ApiErr> {
        let internal = |e: io::Error| api(ErrorCode::Internal, e.to_string());
        let log_file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(sdir.join("shim.log"))
            .map_err(internal)?;
        let handover = unsafe { libc::fcntl(dir.raw_fd(), libc::F_DUPFD_CLOEXEC, 10) };
        if handover < 0 {
            return Err(internal(io::Error::last_os_error()));
        }
        let handover = unsafe { File::from_raw_fd(handover) };
        let src = handover.as_raw_fd();
        let mut shim_cmd = Command::new(&self.cfg.self_exe);
        shim_cmd
            .env_clear()
            .envs(daemon_env())
            .arg("__shim")
            .arg(&self.cfg.dir)
            .arg(id)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log_file);
        let fd_limit = crate::wire::inherited_fd_limit();
        unsafe {
            shim_cmd.pre_exec(move || {
                if libc::dup2(src, SHIM_CWD_FD) < 0 {
                    return Err(io::Error::last_os_error());
                }
                crate::wire::cloexec_from(SHIM_CWD_FD + 1, fd_limit);
                Ok(())
            })
        };
        before_spawn()?;
        let spawned = shim_cmd.spawn();
        drop(handover);
        let mut child = spawned.map_err(internal)?;
        let shim_pid = child.id();
        let deadline = Instant::now() + Duration::from_secs(3);
        let adopted = loop {
            match adopt_shim(&self.cfg.dir, id, adopt_secret, Some(shim_pid)) {
                Ok(r) => break Ok(r),
                Err(e) => {
                    if let Ok(Some(st)) = child.try_wait() {
                        let tail = shim_log_tail(&sdir.join("shim.log"));
                        break Err(api(
                            ErrorCode::Internal,
                            format!("shim exited early ({st}){tail}"),
                        ));
                    }
                    if Instant::now() >= deadline {
                        unsafe { libc::kill(shim_pid as i32, libc::SIGKILL) };
                        let _ = child.wait();
                        break Err(api(ErrorCode::Internal, format!("shim did not start: {e}")));
                    }
                    thread::sleep(Duration::from_millis(30));
                }
            }
        };
        thread::spawn(move || {
            let _ = child.wait();
        });
        adopted.map(|(stream, hello)| (stream, hello, shim_pid))
    }

    fn spawn_session(
        self: &Arc<Self>,
        req: &CreateReq,
        cwd: &Path,
        id: &str,
        (sdir, home): (&Path, &Path),
        (bundle, dir, origin, installed): (
            Option<&bundle::Checked>,
            &bundle::Dir,
            Option<&Origin>,
            &mut Option<bundle::Prior>,
        ),
        (matcher, prof, extra): (Option<Matcher>, Option<&Profile>, &RunExtra),
    ) -> Result<SessionInfo, ApiErr> {
        let internal = |e: io::Error| api(ErrorCode::Internal, e.to_string());
        ensure_private_dir(sdir).map_err(internal)?;
        ensure_private_leaf(home).map_err(internal)?;
        let mut run_argv = req.argv.clone();
        let mut staged_md_path: Option<PathBuf> = None;
        if let Some(staged) = &extra.staged_handoff {
            write_atomic(&home.join("handoff.json"), &staged.packet_json).map_err(|e| {
                api(
                    ErrorCode::Internal,
                    format!("cannot stage handoff.json before start: {e}"),
                )
            })?;
            let md_path = home.join("handoff.md");
            write_atomic(&md_path, staged.handoff_md.as_bytes()).map_err(|e| {
                api(
                    ErrorCode::Internal,
                    format!("cannot stage handoff.md before start: {e}"),
                )
            })?;
            staged_md_path = Some(md_path);
            for (agent, name, data) in &staged.masked_exports {
                if let Err(e) = tmgr_session::locate::write_masked_export(*agent, name, data, home)
                {
                    log(&format!("session {id}: pinned handoff export warning: {e}"));
                }
            }
            if let Some(warn) = crate::switch::export_all_at(home, &staged.exports) {
                log(&format!("session {id}: handoff export warning: {warn}"));
            }
        } else if let Some(md) = &extra.handoff_md_from_prompt {
            let md_path = home.join("handoff.md");
            write_atomic(&md_path, md.as_bytes()).map_err(|e| {
                api(
                    ErrorCode::Internal,
                    format!("cannot stage handoff.md before start: {e}"),
                )
            })?;
            staged_md_path = Some(md_path);
        }
        if prof.is_some_and(|p| p.id == "aider") {
            if let Some(md_path) = &staged_md_path {
                run_argv.push("--read".to_string());
                run_argv.push(md_path.display().to_string());
            }
        }
        let spool = if extra.unrestricted {
            let root = crate::manager::prepare_spool(home).map_err(internal)?;
            let at = run_argv
                .iter()
                .position(|a| a == "--mcp-config")
                .map(|i| i + 1)
                .filter(|i| *i < run_argv.len())
                .ok_or_else(|| api(ErrorCode::Internal, "the manager has no MCP config"))?;
            run_argv[at] = crate::manager::with_spool_env(&run_argv[at], &root, id)
                .ok_or_else(|| api(ErrorCode::Internal, "the manager MCP config is unreadable"))?;
            Some(root)
        } else {
            None
        };
        if let Some(f) = &extra.fork {
            fork_consent(f.codex)?;
            if extra.no_sandbox.is_none() {
                copy_transcript(&f.from_home, &f.rel, home).map_err(|e| {
                    api(
                        ErrorCode::Internal,
                        format!("cannot copy the conversation: {e}"),
                    )
                })?;
            }
        }
        let real_home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let unsandboxed = extra.no_sandbox.as_ref();
        if unsandboxed.is_some() && !real_home.is_absolute() {
            return Err(api(
                ErrorCode::Sandbox,
                "a run without the sandbox needs an absolute HOME",
            ));
        }
        let mut base = base_env();
        let profile_protected = profile_protected_paths()?;
        let client_dirs = self.client_deny_paths()?;
        let mut grants = sandbox::Grants::default();
        let mut seeds = Vec::new();
        let mut secret_files = Vec::new();
        if let (Some(p), None) = (prof, unsandboxed) {
            let pid = &p.id;
            {
                let mut protected = vec![
                    self.cfg.dir.clone(),
                    home.parent().unwrap_or(home).to_path_buf(),
                ];
                protected.extend(profile_protected.iter().cloned());
                protected.extend(client_dirs.iter().cloned());
                let prep = login::prepare(p, &real_home, &protected, |_| None)
                    .map_err(|e| api(ErrorCode::Sandbox, e))?;
                for w in &prep.warnings {
                    log(&format!("profile {pid}: {w}"));
                }
                for n in &p.env_pass {
                    if !prep.pass_values.iter().any(|(k, _)| k == n) {
                        log(&format!(
                            "profile {pid}: {n} has no value in the profile's secrets file; the agent starts without it"
                        ));
                    }
                }
                base.retain(|(k, _)| !prep.pass_values.iter().any(|(n, _)| n == k));
                base.extend(prep.pass_values);
                grants = prep.grants;
                seeds = prep.seeds;
                secret_files = prep.secret_files;
            }
        }
        grants.deny = profile_protected;
        grants.deny.extend(client_dirs);
        grants.run_id = extra.run_id_env;
        for o in extra.objects.iter().filter(|o| o.borrows) {
            o.reverify().map_err(|e| api(ErrorCode::Sandbox, e))?;
            grants.objects_ro.push((o.path.clone(), o.id));
        }
        if extra.multi {
            let above = cwd.parent().unwrap_or(cwd);
            grants.env.push((
                "GIT_CEILING_DIRECTORIES".into(),
                format!("{}:{}", cwd.display(), above.display()),
            ));
        }
        let proxy = match extra.egress.as_ref().filter(|_| unsandboxed.is_none()) {
            Some(allow) => Some(
                crate::egress::Proxy::start(allow.clone())
                    .map_err(|e| api(ErrorCode::Sandbox, format!("egress proxy: {e}")))?,
            ),
            None => None,
        };
        let bound_artifact_sock = artifactsock::BoundArtifactSocket::bind(&self.cfg.dir, id, false)
            .map_err(|e| api(ErrorCode::Internal, format!("artifact socket: {e}")))?;
        let spec = SandboxSpec {
            session_id: id.to_string(),
            argv: run_argv,
            cwd: cwd.to_path_buf(),
            home: home.to_path_buf(),
            real_home,
            runner_dir: self.cfg.dir.clone(),
            self_exe: self.cfg.self_exe.clone(),
            env_pass: req.env_pass.clone(),
            base_env: base,
            grants,
            cwd_id: Some(dir.id()),
            network: proxy.as_ref().map_or(sandbox::Network::Open, |p| {
                sandbox::Network::Restricted { proxy_port: p.port }
            }),
            spool,
            artifact_sock: Some(bound_artifact_sock.sock_path().to_path_buf()),
        };
        let launch = match unsandboxed {
            Some(caller) => sandbox::unsandboxed_env(
                caller,
                &spec.base_env,
                &spec.real_home,
                id,
                extra.run_id_env,
                spec.artifact_sock.as_deref(),
            )
            .and_then(|env| sandbox::prepare_unsandboxed(&spec, env)),
            None => sandbox::prepare(&spec),
        }
        .map_err(|e| api(ErrorCode::Sandbox, e))?;
        if let Some(note) = &extra.mode_note {
            log(&format!(
                "session {id}: bypass downgraded to accept-edits: {note}"
            ));
        }
        for n in &launch.notes {
            log(&format!("session {id}: {n}"));
        }
        if unsandboxed.is_none() {
            #[cfg(target_os = "linux")]
            {
                let roots: Vec<PathBuf> = spec
                    .grants
                    .objects_ro
                    .iter()
                    .map(|(p, _)| p.clone())
                    .collect();
                objectmodes::save(sdir, &roots).map_err(|e| {
                    api(
                        ErrorCode::Sandbox,
                        format!("cannot record the modes of the granted object stores: {e}"),
                    )
                })?;
            }
            let records =
                login::apply_seeds(&seeds, home).map_err(|e| api(ErrorCode::Sandbox, e))?;
            seedguard::save(sdir, &records).map_err(internal)?;
            if let Some(t) = &extra.trust {
                login::apply_trust(home, t, cwd).map_err(|e| api(ErrorCode::Sandbox, e))?;
            }
            if extra.permission_cards && prof.is_some_and(|p| p.id == "codex") {
                let command = permit_hook::hook_command(&self.cfg.self_exe, "codex");
                let config = fs::canonicalize(home)
                    .map_err(|e| api(ErrorCode::Sandbox, e.to_string()))?
                    .join(".codex/config.toml");
                login::edit_in_home(home, Path::new(".codex/config.toml"), |existing| {
                    permit_hook::codex_config(existing, &command, &config)
                })
                .map_err(|e| api(ErrorCode::Sandbox, e))?;
            }
            if extra.manager && prof.is_some_and(|p| p.id == "codex") {
                login::edit_in_home(home, Path::new(".codex/config.toml"), |existing| {
                    crate::manager::codex_mcp_config(existing, &self.cfg.self_exe)
                })
                .map_err(|e| api(ErrorCode::Sandbox, e))?;
            }
            if extra.manager && prof.is_some_and(|p| p.id == "agy") {
                login::edit_in_home(
                    home,
                    Path::new(".gemini/config/mcp_config.json"),
                    |existing| crate::manager::agy_mcp_config(existing, &self.cfg.self_exe),
                )
                .map_err(|e| api(ErrorCode::Sandbox, e))?;
                let top = crate::mgr_rpc::top::is_top(&self.cfg.dir);
                login::edit_in_home(home, Path::new(".gemini/GEMINI.md"), |existing| {
                    crate::manager::agy_manager_instructions(existing, top)
                })
                .map_err(|e| api(ErrorCode::Sandbox, e))?;
            }
            for note in login::apply_secret_files(&secret_files, home)
                .map_err(|e| api(ErrorCode::Sandbox, e))?
            {
                log(&format!("session {id}: {note}"));
            }
        }
        let (cols, rows) = clamp_size(req.cols, req.rows);
        let lf = LaunchFile {
            argv: launch.argv,
            env: launch.env,
            cwd: launch.cwd.display().to_string(),
            cols,
            rows,
        };
        let bytes = serde_json::to_vec(&lf).map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
        write_atomic(&sdir.join("launch.json"), &bytes).map_err(internal)?;
        let adopt_secret = secret::write_new(&sdir.join("adopt.secret")).map_err(internal)?;
        bundle::verify_cwd(dir).map_err(|(code, m)| api(code, m))?;
        if let Some(b) = bundle {
            *installed = Some(bundle::install(sdir, b).map_err(|(code, m)| api(code, m))?);
        }
        hold_before_spawn();
        for o in extra.objects.iter().filter(|o| o.borrows) {
            o.reverify().map_err(|e| api(ErrorCode::Sandbox, e))?;
        }
        let (stream, hello, shim_pid) = self.start_shim(id, sdir, dir, &adopt_secret, || {
            if extra.checkpoints {
                let store = crate::checkpoint::Store {
                    session: id.to_string(),
                    sdir: sdir.to_path_buf(),
                    cwd: cwd.to_path_buf(),
                    keep: crate::checkpoint::DEFAULT_KEEP,
                };
                store.snapshot().map_err(|e| match e {
                    crate::checkpoint::CpError::NotGit(m)
                    | crate::checkpoint::CpError::Refused(m) => api(ErrorCode::InvalidParams, m),
                    crate::checkpoint::CpError::Failed(m) => api(ErrorCode::Internal, m),
                })?;
            }
            Ok(())
        })?;
        let chosen = req
            .name
            .as_deref()
            .and_then(|n| crate::sanitize::session_name(n, 64));
        let (name_auto, name_user) = name_flags(chosen.is_some(), extra.name_kept);
        let meta = Meta {
            id: id.to_string(),
            name: chosen.unwrap_or_else(|| default_name(&req.argv[0])),
            argv: shown_argv(&req.argv, extra.prompt_at),
            cwd: cwd.display().to_string(),
            profile: req.profile.clone(),
            created_ms: now_ms(),
            cols,
            rows,
            shim_pid,
            child_pid: hello.child_pid,
            last_state: None,
            task: req.task,
            bundle_sha256: bundle.map(|b| b.sha256.clone()),
            origin: origin.cloned(),
            cwd_id: Some(dir.id()),
            bundled: bundle.is_some(),
            permission_mode: extra.permission_mode.clone(),
            clone_of: extra.clone_of.clone(),
            start_key: extra.start.as_ref().map(|(k, _)| k.clone()),
            start_hash: extra.start.as_ref().map(|(_, h)| h.clone()),
            exit_signal: None,
            trust_file: extra.trust.as_ref().map(|t| t.file.clone()),
            learn_trust: match (&prof.and_then(|p| p.trust.clone()), extra.learn_trust) {
                (Some(t), true) if unsandboxed.is_none() => Some(LearnTrust {
                    home: home.display().to_string(),
                    file: t.file.clone(),
                    path: t.path.clone(),
                }),
                _ => None,
            },
            multi: extra.multi,
            resumed_from: extra.resume_of.as_ref().map(|r| r.from.clone()),
            env_pass: req.env_pass.clone(),
            boot: restore::boot_marker(),
            no_sandbox: unsandboxed.is_some(),
            checkpoints: extra.checkpoints.then_some(crate::checkpoint::DEFAULT_KEEP),
            permission_cards: extra.permission_cards,
            team: extra.team.clone(),
            agent_session_id: extra.agent_session_id.clone(),
            limit: None,
            handoff_from: extra.handoff_from.clone(),
            manager: extra.manager,
            spawn_card: extra.spawn_card.clone(),
            spawned_by: None,
            name_auto,
            name_user,
            unrestricted: extra.unrestricted,
            kind: None,
            shell_nonce: None,
        };
        write_meta(sdir, &meta);
        let session = self.new_session(meta, matcher, sdir);
        if extra.checkpoints {
            session.cp_refresh();
        }
        if let Some(r) = &extra.resume_of {
            let text = r.text.as_bytes();
            if let Err(e) = write_atomic(&sdir.join(PRIOR_FILE), &text[..text.len().min(PRIOR_CAP)])
            {
                log(&format!(
                    "session {id}: scrollback of the old session not saved: {e}"
                ));
            }
            session.seed_prior(&r.text);
        }
        *lock(&session.proxy) = proxy;
        session.worklog.created(
            &session.info(),
            extra.trust_note,
            (extra.permission_mode.as_deref(), unsandboxed.is_some()),
        );
        session.attach_shim(stream, hello, true);
        lock(&self.sessions).insert(id.to_string(), session.clone());
        let art_sock = bound_artifact_sock.start(
            Arc::downgrade(self),
            id.to_string(),
            self.cfg.version.clone(),
        );
        session.install_artifact_sock(art_sock);
        let default_actor = if extra.spawn_card.is_some() {
            "manager-rpc"
        } else if origin.is_some() {
            CLIENT_WORKER
        } else {
            "daemon"
        };
        let default_reason = if extra.fork.is_some() {
            "session-fork"
        } else if extra.resume_of.is_some() {
            "session-resume"
        } else if extra.handoff_from.is_some() {
            "switch-agent"
        } else if extra.spawn_card.is_some() {
            "manager-spawn"
        } else if extra.manager {
            "manager-create"
        } else {
            "session-create"
        };
        let audit = format_audit(
            extra.audit_actor.as_deref().unwrap_or(default_actor),
            extra.audit_reason.as_deref().unwrap_or(default_reason),
        );
        log(&format!("session {id} created: {} {audit}", req.argv[0]));
        Ok(session.info())
    }

    fn new_session(&self, mut meta: Meta, matcher: Option<Matcher>, sdir: &Path) -> Arc<Session> {
        (meta.cols, meta.rows) = clamp_size(meta.cols, meta.rows);
        let mut screen = ScreenModel::new(meta.rows, meta.cols, SCROLLBACK);
        let mut det = Detector::new(self.cfg.quiet_ms, now_ms());
        let shell = (meta.kind == Some(SessionKind::Shell)).then(|| {
            screen.set_shell_nonce(meta.shell_nonce.clone());
            screen.set_osc_status_reply(true);
            det.set_shell();
            ShellRt {
                tracker: osc::ShellTracker::new(Some(meta.cwd.clone())),
                start_cmd: None,
                created: Instant::now(),
                suggest_key: None,
                suggest: None,
            }
        });
        let home = if meta.no_sandbox || meta.kind == Some(SessionKind::Shell) {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
        } else {
            self.cfg.homes.join(&meta.id)
        };
        let session = Arc::new(Session {
            id: meta.id.clone(),
            dir: sdir.to_path_buf(),
            hub: self.hub.clone(),
            worklog: worklog::Log::open(sdir, PathBuf::from(&meta.cwd), !meta.multi),
            inner: Mutex::new(Inner {
                meta,
                screen,
                det,
                matcher,
                fixed: None,
                size_owner: None,
                submit_pending: None,
                limit_first: None,
                last_busy: None,
                sync_since: None,
                hidden_since: None,
                dialog_state: crate::dialog::DialogOccurrenceState::default(),
                raw_ring: pty_direct::RawVtRing::new(),
                dialog_input_pending: false,
                feedback_survey_state: crate::dialog::FeedbackSurveyState::default(),
                last_live_output: None,
                prog: osc::ProgramStatus::default(),
                shell,
            }),
            version: AtomicU64::new(0),
            shim: Mutex::new(None),
            replies: Mutex::new(ReplyBudget {
                window: Instant::now(),
                used: 0,
            }),
            drop_logged: AtomicBool::new(false),
            input_dropped: AtomicBool::new(false),
            meta_lock: Mutex::new(()),
            sig_seq: AtomicU64::new(0),
            sig_acks: Mutex::new(HashMap::new()),
            revoking: AtomicBool::new(false),
            retrying: AtomicBool::new(false),
            helper: self.cfg.self_exe.clone(),
            aw_next: AtomicU64::new(0),
            aw_busy: Arc::new(AtomicBool::new(false)),
            aw_pending: Mutex::new(None),
            proxy: Mutex::new(None),
            artifact_sock: Mutex::new(None),
            artifact_gate: Mutex::new(()),
            halted: AtomicBool::new(false),
            foreign_input: AtomicBool::new(false),
            resuming: AtomicBool::new(false),
            cp: checkpoints::Cp::new(self.cfg.homes.clone()),
            home,
            fg: Mutex::new(None),
            leader: crate::agentid::LeaderCache::default(),
            cards: Mutex::new(Cards::default()),
            team_stop: Mutex::new(None),
            foreign_gen: AtomicU64::new(0),
            working_seen: AtomicU64::new(0),
            effort_busy: AtomicBool::new(false),
            history: crate::shell_history::ShellHistory::new(&self.cfg.dir),
            suggest_slot: SuggestSlot::new(),
        });
        if lock(&session.inner).shell.is_some() {
            spawn_suggest_worker(&session);
        }
        session.cp_refresh();
        session
    }

    fn rename(&self, id: &str, name: &str) -> Result<(), ApiErr> {
        let name = crate::sanitize::session_name(name, 65)
            .filter(|n| n.chars().count() <= 64)
            .ok_or_else(|| api(ErrorCode::InvalidParams, "name must be 1 to 64 characters"))?;
        let s = self
            .session(id)
            .ok_or_else(|| api(ErrorCode::NotFound, "no such session"))?;
        let _guard = lock(&self.rename_lock);
        let taken = self
            .all()
            .iter()
            .any(|o| o.info().id != id && crate::sanitize::name_key(&o.info().name) == name);
        if taken {
            return Err(api(
                ErrorCode::Busy,
                format!("a session is already named {name:?}"),
            ));
        }
        {
            let mut i = lock(&s.inner);
            i.meta.name = name;
            i.meta.name_auto = false;
            i.meta.name_user = true;
        }
        s.persist();
        Ok(())
    }

    pub(super) fn remove_as(&self, id: &str, actor: &str, reason: &str) -> Result<(), ApiErr> {
        if self
            .session(id)
            .is_some_and(|s| s.resuming.load(Ordering::SeqCst))
        {
            return Err(api(
                ErrorCode::Busy,
                "a resume of this session is in progress",
            ));
        }
        self.remove_session_as(id, actor, reason)
    }

    fn remove_session_as(&self, id: &str, actor: &str, reason: &str) -> Result<(), ApiErr> {
        let s = self
            .session(id)
            .ok_or_else(|| api(ErrorCode::NotFound, "no such session"))?;
        if !s.is_exited() {
            return Err(api(ErrorCode::Busy, "only exited sessions can be removed"));
        }
        s.settle_agent_work();
        s.shim_msg(&ToShim::Reap);
        for line in finish_guards(&self.sdir(id)) {
            log(&format!("session {id}: {line}"));
        }
        lock(&self.sessions).remove(id);
        if let Err(e) = self
            .artifacts
            .remove_room(&tmgr_ipc::chat::RoomRef::session(self.chat.machine(), id))
        {
            log(&format!(
                "session {id}: failed to remove artifacts: {}",
                e.message()
            ));
        }
        s.cp_forget();
        let _ = fs::remove_dir_all(self.sdir(id));
        let _ = fs::remove_dir_all(self.cfg.homes.join(id));
        let _ = fs::remove_dir_all(tmgr_ipc::dirs::paste_dir(&self.cfg.dir).join(id));
        let art_sock = lock(&s.artifact_sock).take();
        drop(art_sock);
        artifactsock::remove_session_dir(&self.cfg.dir, id);
        let s_dir = self.cfg.dir.join("s");
        let _ = fs::remove_file(s_dir.join(format!("{id}.sock")));
        let _ = fs::remove_file(s_dir.join(format!("{id}.addr")));
        log(&format!(
            "session {id} removed {}",
            format_audit(actor, reason)
        ));
        Ok(())
    }

    fn adopt_all(self: &Arc<Self>) {
        let Ok(rd) = fs::read_dir(self.cfg.dir.join("sessions")) else {
            return;
        };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !valid_session_id(&name) {
                log("skipping session directory with an invalid name");
                continue;
            }
            match self.load_session(&name) {
                Ok(()) => {}
                Err(e) => log(&format!("session {name} not loaded: {e}")),
            }
        }
    }

    fn load_session(self: &Arc<Self>, id: &str) -> io::Result<()> {
        let sdir = self.sdir(id);
        let meta: Meta = serde_json::from_slice(&fs::read(sdir.join("meta.json"))?)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if meta.id != id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "meta id mismatch",
            ));
        }
        let matcher = meta.profile.as_deref().and_then(|pid| {
            let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
            set.get(pid).and_then(|p| Matcher::new(p).ok())
        });
        let confirmed = meta
            .last_state
            .as_ref()
            .is_some_and(|s| s.kind == StateKind::Exited && !is_interrupted(s));
        let session = self.new_session(meta, matcher, &sdir);
        if sdir.join(REVOKING_MARK).exists() || (!confirmed && self.origin_is_revoked(&session)) {
            session.mark_revoking();
        }
        session.recover_old_meta();
        let shim_pid = fs::read_to_string(sdir.join("shim.pid"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok());
        let adopt_secret = secret::read(&sdir.join("adopt.secret"));
        let adopted = match (shim_pid, adopt_secret) {
            (Some(pid), Ok(sec)) => adopt_shim(&self.cfg.dir, id, &sec, Some(pid)),
            _ => Err(io::Error::new(
                io::ErrorKind::NotFound,
                "shim record missing",
            )),
        };
        match adopted {
            Ok((stream, hello)) => {
                session.adopt_cwd_id(&hello);
                session.load_prior();
                session.attach_shim(stream, hello, false);
                if session.revoking.load(Ordering::SeqCst) {
                    let done = terminate(&session);
                    log(&format!(
                        "session {id} adopted and revoked ({})",
                        if done { "terminated" } else { "pending" }
                    ));
                }
                if !session.is_shell() {
                    let s = session.clone();
                    thread::spawn(move || {
                        thread::sleep(Duration::from_millis(150));
                        s.nudge();
                    });
                }
                log(&format!(
                    "session {id} adopted {}",
                    format_audit("daemon", "startup-adopt")
                ));
            }
            Err(e) => {
                session.load_dead();
                session.worklog.record(&session.state());
                log(&format!("session {id} has no live shim ({:?})", e.kind()));
            }
        }
        if session.is_exited() {
            finish_seeds(&sdir, id);
            artifactsock::remove_session_dir(&self.cfg.dir, id);
        }
        let exited = session.is_exited();
        lock(&self.sessions).insert(id.to_string(), session.clone());
        if !exited && !session.is_shell() {
            match artifactsock::BoundArtifactSocket::bind(&self.cfg.dir, id, true) {
                Ok(bound) => {
                    let art_sock = bound.start(
                        Arc::downgrade(self),
                        id.to_string(),
                        self.cfg.version.clone(),
                    );
                    session.install_artifact_sock(art_sock);
                }
                Err(e) => {
                    log(&format!(
                        "session {id}: artifact socket not rebound on adoption: {e}"
                    ));
                }
            }
        }
        Ok(())
    }

    fn retry_revocations(&self) {
        for s in self.all() {
            if !s.revoking.load(Ordering::SeqCst) || s.is_exited() {
                continue;
            }
            if s.has_shim() {
                s.send_kill();
                continue;
            }
            if s.retrying.swap(true, Ordering::SeqCst) {
                continue;
            }
            let (dir, sdir) = (self.cfg.dir.clone(), self.sdir(&s.id));
            thread::spawn(move || {
                retry_revocation(&dir, &sdir, &s);
                s.retrying.store(false, Ordering::SeqCst);
            });
        }
    }

    fn watch_list(&self, p: &Value) -> Result<Vec<String>, ApiErr> {
        let ids: Vec<String> = match p.get("sessions") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|_| api(ErrorCode::InvalidParams, "sessions must be a list of ids"))?,
            None => Vec::new(),
        };
        if ids.len() > MAX_WATCHED {
            return Err(api(ErrorCode::InvalidParams, "too many sessions"));
        }
        for id in &ids {
            if !valid_session_id(id) {
                return Err(api(ErrorCode::InvalidParams, "invalid session id"));
            }
            if self.session(id).is_none() {
                return Err(api(ErrorCode::NotFound, format!("no such session {id}")));
            }
        }
        Ok(ids)
    }

    fn attach_set(&self, conn: &Arc<Conn>, p: &Value) -> Result<Value, ApiErr> {
        let ids = self.watch_list(p)?;
        let origin = origin_param(p)?;
        let mut shell_origins = HashMap::new();
        for id in &ids {
            let Some(s) = self.session(id).filter(|s| s.is_shell()) else {
                continue;
            };
            if !self.shell_allowed(conn, &s, origin.as_ref()) {
                return Err(api(ErrorCode::Forbidden, "this client may not use shells"));
            }
            if let Some(o) = &origin {
                shell_origins.insert(id.clone(), o.clone());
            }
        }
        *lock(&conn.shell_origins) = shell_origins;
        if let Some(sizes) = p.get("sizes").and_then(Value::as_object) {
            for (id, v) in sizes {
                if let (true, Ok((cols, rows))) = (
                    ids.contains(id),
                    serde_json::from_value::<(u16, u16)>(v.clone()),
                ) {
                    lock(&conn.sizes).insert(id.clone(), (cols, rows));
                    if let Some(s) = self.session(id) {
                        s.resize(cols, rows, Some(conn.id));
                    }
                }
            }
        }
        lock(&conn.scroll).retain(|id, _| ids.contains(id));
        lock(&conn.sizes).retain(|id, _| ids.contains(id));
        *lock(&conn.watched) = ids;
        Ok(Value::Null)
    }

    fn attach_open(&self, conn: &Arc<Conn>, p: &Value) -> Result<Value, ApiErr> {
        self.attach_set(conn, p)?;
        if !conn.attached.swap(true, Ordering::SeqCst) {
            *lock(&conn.pending_rx) = Some(self.hub.subscribe());
        }
        Ok(Value::Null)
    }

    fn pusher(&self, conn: &Arc<Conn>, rx: Receiver<Value>) {
        struct Sent {
            version: u64,
            offset: usize,
            snap: Snapshot,
            at: Instant,
        }
        let mut sent: HashMap<String, Sent> = HashMap::new();
        let mut aux: HashMap<String, Aux> = HashMap::new();
        let mut wait = PUSH_INTERVAL;
        let fail = |conn: &Conn| {
            let _ = lock(&conn.w).shutdown(std::net::Shutdown::Both);
        };
        while !conn.closed.load(Ordering::SeqCst) {
            let mut events = Vec::new();
            match rx.recv_timeout(wait) {
                Ok(ev) => events.push(ev),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    let _ = conn.write(&ServerMsg::Closed {
                        reason: "client too slow".into(),
                    });
                    return fail(conn);
                }
            }
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
            let watched = lock(&conn.watched).clone();
            if !watched.iter().all(|id| self.watch_still_allowed(conn, id)) {
                let _ = conn.write(&ServerMsg::Closed {
                    reason: "forbidden".into(),
                });
                return fail(conn);
            }
            for ev in events {
                if conn.write(&ServerMsg::Event(ev)).is_err() {
                    return fail(conn);
                }
            }
            sent.retain(|id, _| watched.contains(id));
            aux.retain(|id, _| watched.contains(id));
            for id in &watched {
                let Some(s) = self.session(id) else { continue };
                if self.aux_push(conn, &s, &mut aux).is_err() {
                    return fail(conn);
                }
            }
            let mut deferred = false;
            for id in watched {
                let Some(s) = self.session(&id) else { continue };
                let offset = lock(&conn.scroll).get(&id).copied().unwrap_or(0);
                let version = s.version.load(Ordering::SeqCst);
                if let Some(e) = sent.get(&id) {
                    if (e.version == version && e.offset == offset)
                        || e.at.elapsed() < PUSH_INTERVAL
                    {
                        continue;
                    }
                }
                let Some((snap_version, snap)) = s.snapshot_if_ready(offset, Instant::now()) else {
                    deferred = true;
                    continue;
                };
                if !sent.contains_key(&id) {
                    let state = s.state();
                    let (task, origin) = {
                        let i = lock(&s.inner);
                        (i.meta.task, i.meta.origin.clone())
                    };
                    let ev = EventMsg {
                        session: id.clone(),
                        state,
                        task,
                        origin,
                    };
                    if conn.write(&ServerMsg::Event(to_json(&ev))).is_err() {
                        return fail(conn);
                    }
                }
                for push in screen_pushes(&id, sent.get(&id).map(|p| &p.snap), &snap) {
                    if conn.write(&ServerMsg::Screen(to_json(&push))).is_err() {
                        return fail(conn);
                    }
                }
                sent.insert(
                    id,
                    Sent {
                        version: snap_version,
                        offset,
                        snap,
                        at: Instant::now(),
                    },
                );
            }
            wait = if deferred {
                MID_FRAME_POLL
            } else {
                PUSH_INTERVAL
            };
        }
    }

    fn with_clock(&self, f: impl FnOnce(&mut humantime::Clock)) {
        let mono = self.started.elapsed().as_millis() as u64;
        let closed = {
            let mut c = lock(&self.clock);
            c.observe(now_ms(), mono);
            f(&mut c);
            c.drain_closed()
        };
        if let Err(e) = humantime::append_records(&self.cfg.dir, &closed) {
            log(&format!("human time: write failed: {e}"));
            lock(&self.clock).requeue(closed);
        }
    }

    fn clock_meta(&self, id: &str) -> Option<humantime::Meta> {
        let s = self.session(id)?;
        let i = lock(&s.inner);
        Some(humantime::Meta {
            name: i.meta.name.clone(),
            cwd: i.meta.cwd.clone(),
            task: i.meta.task,
        })
    }

    fn client_input(&self, conn: &Conn, id: &str, data: &[u8]) -> bool {
        let Some(s) = self.session(id) else {
            return true;
        };
        if s.is_shell()
            && !(lock(&conn.watched).iter().any(|w| w == id) && self.shell_allowed(conn, &s, None))
        {
            return false;
        }
        let owner_matches = lock(&s.inner).size_owner == Some(conn.id);
        if !owner_matches {
            let size = lock(&conn.sizes).get(id).copied();
            if let Some((cols, rows)) = size {
                s.resize(cols, rows, Some(conn.id));
            }
        }
        s.note_input_from(&conn.client);
        s.wait_input_room(data.len());
        let _ = s.input(data);
        true
    }

    fn client_resize(&self, conn: &Conn, id: &str, cols: u16, rows: u16) {
        let Some(s) = self.session(id) else { return };
        let (cols, rows) = clamp_size(cols, rows);
        lock(&conn.sizes).insert(id.to_string(), (cols, rows));
        s.resize(cols, rows, Some(conn.id));
    }

    fn log_reject(&self, why: &str) {
        let mut r = lock(&self.rejects);
        if r.last.is_some_and(|t| t.elapsed() < REJECT_LOG_EVERY) {
            r.suppressed += 1;
            return;
        }
        let n = std::mem::take(&mut r.suppressed);
        r.last = Some(Instant::now());
        drop(r);
        if n > 0 {
            log(&format!("rejected connection: {why} ({n} more suppressed)"));
        } else {
            log(&format!("rejected connection: {why}"));
        }
    }

    fn serve_conn(
        self: &Arc<Self>,
        stream: UnixStream,
        peer_pid: Option<i32>,
        conn_slot: Slot,
        pending: Slot,
    ) {
        let _slot = conn_slot;
        let hello = match server::handshake_server(&stream, &self.secret, &self.cfg.version) {
            Ok(h) => h,
            Err(e) => {
                self.log_reject(&e.to_string());
                return;
            }
        };
        drop(pending);
        self.note_client_config_dir(hello.config_dir.as_deref());
        let _ = stream.set_write_timeout(Some(write_timeout()));
        let Ok(w) = stream.try_clone() else { return };
        let conn = Arc::new(Conn {
            id: self.next_conn.fetch_add(1, Ordering::SeqCst),
            w: Mutex::new(w),
            watched: Mutex::new(Vec::new()),
            scroll: Mutex::new(HashMap::new()),
            sizes: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
            attached: AtomicBool::new(false),
            client: hello.client,
            peer_pid,
            pending_rx: Mutex::new(None),
            chat_rx: Mutex::new(None),
            chat_subscribed: AtomicBool::new(false),
            shell_origins: Mutex::new(HashMap::new()),
        });
        let closed = |reason: &str| {
            let _ = conn.write(&ServerMsg::Closed {
                reason: reason.into(),
            });
        };
        while let Ok(Some(frame)) = read_frame(&mut &stream) {
            match frame {
                Frame::Bin(b) if b.tag == TAG_INPUT => {
                    if b.data.len() > MAX_INPUT {
                        closed("input frame too large");
                        break;
                    }
                    if !self.client_input(&conn, &b.session, &b.data) {
                        closed("forbidden");
                        break;
                    }
                    if conn.client == CLIENT_CLI {
                        self.with_clock(|c| c.input(conn.id, now_ms(), &b.session));
                    }
                }
                Frame::Json(v) => match serde_json::from_value::<ClientMsg>(v) {
                    Ok(ClientMsg::Request(req)) => {
                        let stop_audit = if req.method == method::RUNNER_STOP {
                            let p: tmgr_ipc::api::RunnerStopParams =
                                serde_json::from_value(req.params.clone()).unwrap_or_default();
                            Some(runner_stop_audit(&conn.client, &p))
                        } else {
                            None
                        };
                        let resp = self.respond(&conn, req);
                        if conn.write(&ServerMsg::Response(resp)).is_err() {
                            break;
                        }
                        let pending = lock(&conn.pending_rx).take();
                        if let Some(rx) = pending {
                            let (rt, conn) = (self.clone(), conn.clone());
                            thread::spawn(move || rt.pusher(&conn, rx));
                        }
                        let chat_rx = lock(&conn.chat_rx).take();
                        if let Some(rx) = chat_rx {
                            let (rt, conn) = (self.clone(), conn.clone());
                            thread::spawn(move || rt.chat_pusher(&conn, rx));
                        }
                        if let Some((actor, reason)) = stop_audit {
                            let audit = format_audit(&actor, reason);
                            let mut slot = lock(&self.stop_audit);
                            if slot.is_none() {
                                *slot = Some(audit.clone());
                                self.stop.store(true, Ordering::SeqCst);
                                drop(slot);
                                log(&format!("stop requested {audit}"));
                            }
                        }
                    }
                    Ok(ClientMsg::Resize(r)) => {
                        if lock(&conn.watched).contains(&r.session) {
                            if !self.watch_still_allowed(&conn, &r.session) {
                                closed("forbidden");
                                break;
                            }
                            self.client_resize(&conn, &r.session, r.cols, r.rows);
                        }
                    }
                    Ok(ClientMsg::Scroll(s)) => {
                        if lock(&conn.watched).contains(&s.session) {
                            if !self.watch_still_allowed(&conn, &s.session) {
                                closed("forbidden");
                                break;
                            }
                            if conn.client == CLIENT_CLI {
                                self.with_clock(|c| c.scroll(conn.id, now_ms(), &s.session));
                            }
                            lock(&conn.scroll).insert(s.session, s.offset as usize);
                        }
                    }
                    Ok(ClientMsg::Focus(_)) => {}
                    Ok(ClientMsg::Attention(a)) => {
                        if conn.client == CLIENT_CLI {
                            let meta = a
                                .session
                                .as_deref()
                                .and_then(|id| Some((id, self.clock_meta(id)?)));
                            self.with_clock(|c| {
                                let session = meta.as_ref().map(|(id, _)| *id);
                                if let Some((id, m)) = &meta {
                                    c.set_meta(id, m.clone());
                                }
                                c.attend(conn.id, now_ms(), session, a.window);
                            });
                        }
                    }
                    Ok(ClientMsg::Detach) => break,
                    Err(_) => {
                        closed("bad message");
                        break;
                    }
                },
                Frame::Bin(_) => {
                    closed("unexpected binary frame");
                    break;
                }
            }
        }
        conn.closed.store(true, Ordering::SeqCst);
        self.with_clock(|c| c.drop_conn(conn.id, now_ms()));
        let _ = stream.shutdown(std::net::Shutdown::Both);
    }
}

const LOG_CAP: u64 = 5 << 20;

#[allow(clippy::unnecessary_cast)]
fn rotate_log(dir: &Path, fds: &[RawFd], cap: u64) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let path = dir.join("runner.log");
    let meta = fs::symlink_metadata(&path)?;
    if meta.len() <= cap {
        return Ok(false);
    }
    let mut old = path.clone().into_os_string();
    old.push(".1");
    fs::rename(&path, PathBuf::from(old))?;
    let fresh = OpenOptions::new()
        .create(true)
        .append(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(&path)?;
    for &fd in fds {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd, &mut st) } == 0
            && st.st_ino as u64 == meta.ino()
            && st.st_dev as u64 == meta.dev()
        {
            unsafe { libc::dup2(fresh.as_raw_fd(), fd) };
        }
    }
    Ok(true)
}

fn take_lock(dir: &Path) -> io::Result<File> {
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(dir.join("runner.lock"))?;
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "runner already running",
        ));
    }
    Ok(f)
}

fn load_client_secret(dir: &Path) -> io::Result<String> {
    let path = dir.join("client.secret");
    match secret::read(&path) {
        Ok(s) if s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()) => Ok(s),
        Ok(_) => {
            fs::remove_file(&path)?;
            secret::write_new(&path)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => secret::write_new(&path),
        Err(e) => Err(e),
    }
}

pub fn serve(cfg: RunnerConfig) -> io::Result<()> {
    ensure_private_dir(&cfg.dir)?;
    ensure_private_dir(&cfg.dir.join("sessions"))?;
    ensure_private_leaf(&cfg.homes)?;
    let _lock = take_lock(&cfg.dir)?;
    write_atomic(
        &cfg.dir.join("runner.pid"),
        std::process::id().to_string().as_bytes(),
    )?;
    let secret = load_client_secret(&cfg.dir)?;
    if let Err(e) = humantime::prune_records(&cfg.dir, now_ms() / 1000) {
        log(&format!("human time: prune failed: {e}"));
    }
    match crate::handoff_store::HandoffStore::open(&cfg.dir) {
        Ok(store) => {
            store.prune(now_ms(), crate::handoff_store::RETENTION_MS);
        }
        Err(e) => log(&format!("handoff: prune skipped: {e}")),
    }
    let mut clock = humantime::Clock::new(humantime::Settings::load(&cfg.dir).idle_s);
    clock.load_totals(&humantime::read_records(&cfg.dir));
    let saved_config_dirs = load_client_config_dirs(&cfg.dir, &config_dir_forbidden(&cfg));
    let chat_store = Arc::new(chat::Chat::open(&cfg.dir));
    let artifact_store = Arc::new(chat::artifacts::ArtifactStore::open(&cfg.dir)?);
    let rt = Arc::new(Runner {
        chat: chat_store.clone(),
        artifacts: artifact_store,
        rename_lock: Mutex::new(()),
        switch_lock: Mutex::new(HashSet::new()),
        switch_relay: Mutex::new(()),
        cfg: cfg.clone(),
        secret,
        started: Instant::now(),
        sessions: Mutex::new(HashMap::new()),
        hub: Arc::new(Hub::default()),
        create_lock: Mutex::new(()),
        key_lock: Mutex::new(()),
        external_lock: Mutex::new(()),
        layout_lock: Mutex::new(()),
        stop: AtomicBool::new(false),
        stop_audit: Mutex::new(None),
        conns: Arc::new(AtomicUsize::new(0)),
        pending: Arc::new(AtomicUsize::new(0)),
        lifecycle_workers: Arc::new(AtomicUsize::new(0)),
        rejects: Mutex::new(Rejects::default()),
        client_config_dirs: Mutex::new(saved_config_dirs),
        config_dir_warned: AtomicBool::new(false),
        next_conn: AtomicU64::new(1),
        autopilot: autopilot::Host::default(),
        clock: Mutex::new(clock),
        mgr: Arc::new(crate::manager::State::new(Box::new(chat_store))),
        spawn_gate: spawnauth::SpawnGate::default(),
        permit_relay: permitrelay::PermitRelay::default(),
        poll_relay: pollrelay::PollRelay::default(),
        dialog_relay: dialogrelay::DialogRelay::default(),
        capture_fast_until: Mutex::new(None),
        dialog_seen: Mutex::new(HashMap::new()),
    });
    log(&format!(
        "runner {} starting {}",
        cfg.version,
        format_audit("daemon", "startup")
    ));
    let intents = rt.intents();
    restore::recover_claims(&intents);
    let exits = rt.hub.subscribe();
    let delay = restore::forget_delay();
    thread::spawn(move || {
        while let Ok(v) = exits.recv() {
            if let Ok(ev) = serde_json::from_value::<EventMsg>(v) {
                restore::on_event(&intents, &ev, delay);
            }
        }
    });
    rt.adopt_all();
    artifactsock::prune_stale(&cfg.dir, |id| {
        rt.session(id).is_some_and(|s| !s.is_exited())
    });
    rt.stop_orphaned_workers(true);
    let ep = Endpoint::new_runner(&cfg.dir)?;
    let listener: UnixListener = endpoint::bind(&ep)?;
    listener.set_nonblocking(true)?;

    rt.autopilot.resume(&cfg.self_exe);

    let prev_beat = autorestore::read_beat(&cfg.dir);
    autorestore::freeze_beat_on_term();
    let beat_ready = Arc::new(AtomicBool::new(false));
    let beat_gate = beat_ready.clone();
    let ticker = rt.clone();
    thread::spawn(move || {
        let mut last_beat: Option<Vec<String>> = None;
        let mut settings_at: Option<Instant> = None;
        let mut machine_sync_at = Instant::now();
        while !ticker.stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(250));
            let idle = if settings_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(5)) {
                settings_at = Some(Instant::now());
                Some(humantime::Settings::load(&ticker.cfg.dir).idle_s)
            } else {
                None
            };
            let mono = ticker.started.elapsed().as_millis() as u64;
            ticker.with_clock(|c| {
                if let Some(idle) = idle {
                    c.set_idle_s(now_ms(), idle);
                }
                c.tick(now_ms(), mono);
            });
            let _ = rotate_log(&ticker.cfg.dir, &[1, 2], LOG_CAP);
            for s in ticker.all() {
                s.tick();
            }
            ticker.stop_orphaned_workers(false);
            if beat_gate.load(Ordering::SeqCst) {
                ticker.beat(&mut last_beat);
            }
            ticker.autopilot.tick(&ticker.cfg.self_exe);
            if machine_sync_at.elapsed() >= crate::usage_sync::EVERY {
                machine_sync_at = Instant::now();
                crate::usage_sync::spawn(&ticker.cfg.self_exe, None);
            }
        }
    });

    rt.wire_chat_attach();
    rt.auto_restore_all(prev_beat);
    beat_ready.store(true, Ordering::SeqCst);
    rt.start_relay_pump();
    let capturer = rt.clone();
    thread::spawn(move || capturer.chat_capture_loop());
    let drainer = rt.clone();
    thread::spawn(move || drainer.chat_queue_loop());
    let follower_poller = rt.clone();
    thread::spawn(move || follower_poller.follower_poll_loop());
    let card_ticker = rt.clone();
    thread::spawn(move || card_ticker.spawn_card_loop());
    let managers = rt.clone();
    thread::spawn(move || {
        while !managers.stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(200));
            managers.manager_pass();
        }
    });

    let revoker = rt.clone();
    thread::spawn(move || {
        while !revoker.stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_secs(1));
            revoker.retry_revocations();
        }
    });

    while !rt.stop.load(Ordering::SeqCst) {
        let term_sig = autorestore::received_term_signal();
        if term_sig != 0 {
            let audit = format_audit(&format!("signal:{}", signal_name(term_sig)), "signal");
            let mut slot = lock(&rt.stop_audit);
            if slot.is_none() {
                *slot = Some(audit.clone());
                rt.stop.store(true, Ordering::SeqCst);
                drop(slot);
                log(&format!("stop requested {audit}"));
            }
            break;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                if stream.set_nonblocking(false).is_err() {
                    continue;
                }
                let Ok(cred) = server::accept_check(&stream) else {
                    rt.log_reject("other user");
                    continue;
                };
                let Some(pending) = Slot::take(&rt.pending, MAX_PENDING) else {
                    rt.log_reject("too many pending connections");
                    continue;
                };
                let Some(conn_slot) = Slot::take(&rt.conns, MAX_CONNS) else {
                    rt.log_reject("too many connections");
                    continue;
                };
                let rt = rt.clone();
                thread::spawn(move || rt.serve_conn(stream, cred.pid, conn_slot, pending));
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(30));
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => {
                log(&format!("accept failed: {e}"));
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
    rt.with_clock(|c| c.shutdown(now_ms()));
    rt.autopilot.shutdown(&cfg.self_exe);
    for s in rt.all() {
        let art_sock = lock(&s.artifact_sock).take();
        drop(art_sock);
    }
    thread::sleep(Duration::from_millis(100));
    match &ep {
        Endpoint::Path(p) => {
            let _ = fs::remove_file(p);
        }
        Endpoint::Abstract(_) => {
            let _ = fs::remove_file(cfg.dir.join("runner.addr"));
        }
    }
    let _ = fs::remove_file(cfg.dir.join("runner.pid"));
    let stop_audit = lock(&rt.stop_audit)
        .clone()
        .unwrap_or_else(|| format_audit("daemon", "shutdown"));
    log(&format!("runner stopped {stop_audit}"));
    Ok(())
}

// Same-user processes can read each other's initial environment on macOS, so the runner and shims start from an allowlist.
pub const ENV_CLEAN: &str = "TMGR_RUNNER_ENV_CLEAN";

#[cfg(debug_assertions)]
fn test_passthrough(key: &str) -> bool {
    key.starts_with("TMGR_TEST_AUTOPILOT_")
}

#[cfg(not(debug_assertions))]
fn test_passthrough(_: &str) -> bool {
    false
}

fn same_path(a: &str, b: &str) -> bool {
    a == b || matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

fn fork_profile(meta: &Meta) -> Result<(String, bool), ApiErr> {
    match meta.profile.as_deref() {
        Some(p @ "claude-code") => Ok((p.to_string(), false)),
        Some(p @ "codex") => Ok((p.to_string(), true)),
        _ => Err(api(
            ErrorCode::Forbidden,
            "only a Claude Code or Codex session can be forked",
        )),
    }
}

fn fork_consent(codex: bool) -> Result<(), ApiErr> {
    let env = tmgr_usage::paths::Env::from_process();
    let (tool, name) = if codex {
        (tmgr_usage::Tool::Codex, "Codex")
    } else {
        (tmgr_usage::Tool::Claude, "Claude Code")
    };
    if tmgr_usage::consent::granted_read_only(&env, tool) {
        return Ok(());
    }
    Err(api(
        ErrorCode::Forbidden,
        format!("reading {name} transcripts is off on this device, so this session cannot be forked: run tmgr usage consent allow, or turn it on in TMGR desktop (AI Usage)"),
    ))
}

pub fn daemon_env() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    const KEEP: &[&str] = &[
        "HOME",
        "PATH",
        "USER",
        "LOGNAME",
        "SHELL",
        "LANG",
        "TMPDIR",
        "COLORTERM",
        "TERM_PROGRAM",
        "XDG_CONFIG_HOME",
        "XDG_STATE_HOME",
        "XDG_DATA_HOME",
        "TMGR_USAGE_DIR",
        "XDG_CACHE_HOME",
        "XDG_RUNTIME_DIR",
        "TMGR_RUNNER_DIR",
        "TMGR_RUNNER_HOMES",
        "TMGR_T0_QUIET_MS",
        "TMGR_AGENTS_DIR",
        "TMGR_LOCAL_ROOT",
        "TMGR_RUNNER_WRITE_TIMEOUT_MS",
        "TMGR_TEST_HOLD_BEFORE_SPAWN",
        "TMGR_TEST_SHIM_NO_CWD_ID",
        "TMGR_TEST_SHIM_NO_INPUT_CREDIT",
        ENV_CLEAN,
    ];
    std::env::vars_os()
        .filter(|(k, _)| {
            k.to_str()
                .is_some_and(|k| KEEP.contains(&k) || k.starts_with("LC_") || test_passthrough(k))
        })
        .collect()
}

pub fn start_background(cfg: &RunnerConfig) -> io::Result<u32> {
    if let Ok(mut c) = Client::connect(&cfg.dir) {
        return Ok(c.status()?.pid);
    }
    ensure_private_dir(&cfg.dir)?;
    let log_file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(cfg.dir.join("runner.log"))?;
    let mut cmd = Command::new(&cfg.self_exe);
    cmd.args(["runner", "serve"])
        .env_clear()
        .envs(daemon_env())
        .env(ENV_CLEAN, "1")
        .env("TMGR_RUNNER_DIR", &cfg.dir)
        .env("TMGR_RUNNER_HOMES", &cfg.homes)
        .env("TMGR_T0_QUIET_MS", cfg.quiet_ms.to_string())
        .stdin(Stdio::null())
        .stdout(log_file.try_clone()?)
        .stderr(log_file);
    let fd_limit = crate::wire::inherited_fd_limit();
    unsafe {
        cmd.pre_exec(move || {
            crate::wire::cloexec_from(3, fd_limit);
            match libc::fork() {
                -1 => return Err(io::Error::last_os_error()),
                0 => {}
                _ => libc::_exit(0),
            }
            libc::setsid();
            Ok(())
        });
    }
    let status = cmd.spawn()?.wait()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "runner launcher failed ({status})"
        )));
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(mut c) = Client::connect(&cfg.dir) {
            if let Ok(st) = c.status() {
                return Ok(st.pid);
            }
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "runner did not start within 5 s; see runner.log",
            ));
        }
        thread::sleep(Duration::from_millis(50));
    }
}

const MAX_TEXT_BYTES: usize = 512 << 10;

fn cap_text(lines: &mut Vec<String>, wrapped: &mut Vec<bool>, max: usize) {
    let mut total: usize = lines.iter().map(|l| l.len() + 8).sum();
    let mut drop = 0;
    while total > max && drop < lines.len() {
        total -= lines[drop].len() + 8;
        drop += 1;
    }
    lines.drain(..drop);
    wrapped.drain(..drop);
}

const FORK_COPY_CAP: u64 = 512 * 1024 * 1024;

fn copy_transcript(from_home: &Path, rel: &Path, to_home: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
    let bad = |m: &'static str| io::Error::new(io::ErrorKind::InvalidInput, m);
    let parts: Vec<_> = rel
        .components()
        .map(|c| match c {
            std::path::Component::Normal(n) => Ok(n),
            _ => Err(bad("bad path")),
        })
        .collect::<io::Result<_>>()?;
    let Some((name, dirs)) = parts.split_last() else {
        return Err(bad("bad path"));
    };
    let openat = |dir: Option<&OwnedFd>, part: &std::ffi::OsStr, flags: libc::c_int| {
        let c = CString::new(part.as_bytes()).map_err(|_| bad("bad path"))?;
        let base = dir.map_or(libc::AT_FDCWD, |d| d.as_raw_fd());
        let fd =
            unsafe { libc::openat(base, c.as_ptr(), flags | libc::O_CLOEXEC | libc::O_NOFOLLOW) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    };
    let root = CString::new(from_home.as_os_str().as_bytes()).map_err(|_| bad("bad path"))?;
    let root_fd = unsafe {
        libc::open(
            root.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if root_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut dir = unsafe { OwnedFd::from_raw_fd(root_fd) };
    let mut dst = to_home.to_path_buf();
    for part in dirs {
        dir = openat(Some(&dir), part, libc::O_RDONLY | libc::O_DIRECTORY)?;
        dst.push(part);
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&dst)
            .or_else(|e| {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    Ok(())
                } else {
                    Err(e)
                }
            })?;
    }
    dst.push(name);
    let input = openat(Some(&dir), name, libc::O_RDONLY | libc::O_NONBLOCK)?;
    let mut input = fs::File::from(input);
    let meta = input.metadata()?;
    if !meta.is_file() || meta.nlink() > 1 || meta.len() > FORK_COPY_CAP {
        return Err(bad("not a plain file or too large"));
    }
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&dst)?;
    io::copy(&mut io::Read::take(&mut input, FORK_COPY_CAP), &mut out)?;
    Ok(())
}

struct WriteGate {
    token: Option<Instant>,
    foreign_gen: u64,
    pre_generic_footer: Vec<(usize, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SubmitOutcome {
    Sent(u64),
    DialogHeld,
    Cleared,
    Aborted,
    Failed,
}

fn submit_delay_for(bytes: &[u8]) -> Duration {
    let text = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    let text = text.strip_prefix(b"\x1b[200~").unwrap_or(text);
    let text = text.strip_suffix(b"\x1b[201~").unwrap_or(text);
    if text.len() > LARGE_PASTE_BYTES || text.contains(&b'\n') {
        MULTILINE_SUBMIT_DELAY
    } else {
        SUBMIT_DELAY
    }
}

const PROMPT_ROWS: usize = 10;
const MAX_PROMPT_BOX_ROWS: usize = 40;
const MAX_FOOTER_ROWS: usize = 4;
const MIN_SCROLLED_ECHO_CHARS: usize = 24;
const MIN_COLLAPSED_PASTE_CHARS: usize = 80;

fn bottom_rows(lines: &[String]) -> &[String] {
    &lines[lines.len().saturating_sub(PROMPT_ROWS)..]
}

fn is_box_rule(l: &str) -> bool {
    let t = l.trim();
    t.chars().count() >= 20 && t.chars().all(|c| matches!(c, '─' | '━' | '═' | '╌'))
}

fn prompt_box_range(lines: &[String]) -> Option<std::ops::RangeInclusive<usize>> {
    (1..lines.len()).rev().find_map(|close| {
        if !is_box_rule(&lines[close]) {
            return None;
        }
        let lo = close.saturating_sub(MAX_PROMPT_BOX_ROWS);
        let open = (lo..close).rev().find(|&o| is_box_rule(&lines[o]))?;
        Some(open..=close)
    })
}

fn prompt_box(lines: &[String]) -> &[String] {
    prompt_box_range(lines).map_or(&[], |r| &lines[r])
}

fn typed_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let text = text.strip_prefix("\x1b[200~").unwrap_or(&text);
    let text = text.strip_suffix("\x1b[201~").unwrap_or(text);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_paired_box(line: &str) -> Option<&str> {
    let s = line.trim();
    ['│', '┃']
        .into_iter()
        .find_map(|b| s.strip_prefix(b)?.strip_suffix(b).map(str::trim))
}

fn strip_prompt_prefix(line: &str) -> &str {
    const PROMPT: &[char] = &['❯', '›', '>'];
    let s = line.trim();
    s.strip_prefix(PROMPT).map_or(s, str::trim_start)
}

fn is_empty_prompt_row(line: &str) -> bool {
    let s = line.trim();
    matches!(s, "❯" | "›" | ">")
}

fn is_turn_output_row(line: &str) -> bool {
    let s = line.trim_start();
    s.starts_with("• ")
        || s.starts_with("○ ")
        || s.starts_with("▸ ")
        || s.starts_with("✔ ")
        || s.starts_with('⢿')
        || s.starts_with('⠋')
        || s.starts_with('⠙')
        || s.starts_with('⠹')
        || s.starts_with('⠸')
        || s.starts_with('⠼')
        || s.starts_with('⠴')
        || s.starts_with('⠦')
        || s.starts_with('⠧')
        || s.starts_with('⠇')
        || s.starts_with('⠏')
}

fn composer_footer_re() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(concat!(
            r"(?i)^(",
            r"(← for agents · )?\? for shortcuts(\s.*)?",
            r"|tab to queue message(\s.*)?",
            r"|esc to (cancel|interrupt)(\s+.*·.*)?",
            r"|press up to edit queued messages(\s.*)?",
            r"|.*\(shift\+tab to cycle\)",
            r"|.*(auto|accept-edits|plan|best-of-n)\s*·\s*.*·.*",
            r"|gpt-\S+.*·\s*(/|~/)[^\s]*",
            r"|context\s+\d+%(\s*·\s*.*)?",
            r"|~/[^\s]+(\s+\([^\s)]+\))?",
            r")$",
        ))
        .unwrap()
    })
}

fn is_composer_footer_row(line: &str) -> bool {
    let s = line.trim();
    if s.is_empty() || is_empty_prompt_row(s) || is_turn_output_row(s) {
        return false;
    }
    composer_footer_re().is_match(s)
}

fn collapsed_paste_marker() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"(?i)\[pasted (content|text)\b").unwrap())
}

fn exact_echo_range(
    lines: &[String],
    typed: &str,
    matcher: Option<&Matcher>,
) -> Option<std::ops::RangeInclusive<usize>> {
    let matcher = matcher?;
    let squeeze = |s: &str| -> String { s.chars().filter(|c| !c.is_whitespace()).collect() };
    let want = squeeze(typed);
    if want.is_empty() {
        return None;
    }
    let find = |boxed: bool| -> Option<std::ops::RangeInclusive<usize>> {
        let mut first = Vec::with_capacity(lines.len());
        let mut cont = Vec::with_capacity(lines.len());
        let mut ok = Vec::with_capacity(lines.len());
        for l in lines {
            if boxed {
                if let Some(inner) = strip_paired_box(l) {
                    first.push(squeeze(strip_prompt_prefix(inner)));
                    cont.push(squeeze(inner));
                    ok.push(true);
                } else {
                    first.push(String::new());
                    cont.push(String::new());
                    ok.push(false);
                }
            } else {
                first.push(squeeze(strip_prompt_prefix(l)));
                cont.push(squeeze(l));
                ok.push(true);
            }
        }
        for end in (0..lines.len()).rev() {
            let mut tail = String::new();
            for start in (0..=end).rev() {
                if !ok[start] {
                    break;
                }
                if first[start].len() + tail.len() == want.len()
                    && !first[start].is_empty()
                    && (start == end || !cont[end].is_empty())
                    && matcher.draft_in(&lines[start..=start])
                    && want.starts_with(&first[start])
                    && want[first[start].len()..] == tail
                {
                    return Some(start..=end);
                }
                tail.insert_str(0, &cont[start]);
                if tail.len() > want.len() {
                    break;
                }
            }
        }
        None
    };
    [find(false), find(true)]
        .into_iter()
        .flatten()
        .max_by_key(|r| (*r.end(), *r.start()))
}

fn scrolled_echo_range_for(
    lines: &[String],
    typed: &str,
    matcher: Option<&Matcher>,
) -> Option<std::ops::RangeInclusive<usize>> {
    let matcher = matcher?;
    let want: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
    scrolled_echo_range(lines, &want, matcher)
}

fn echo_range(
    lines: &[String],
    typed: &str,
    matcher: Option<&Matcher>,
) -> Option<std::ops::RangeInclusive<usize>> {
    exact_echo_range(lines, typed, matcher)
        .or_else(|| scrolled_echo_range_for(lines, typed, matcher))
}

fn scrolled_echo_range(
    lines: &[String],
    want: &str,
    matcher: &Matcher,
) -> Option<std::ops::RangeInclusive<usize>> {
    if want.chars().count() < MIN_SCROLLED_ECHO_CHARS {
        return None;
    }
    let squeeze = |s: &str| -> String { s.chars().filter(|c| !c.is_whitespace()).collect() };
    let matches_want = |s: &str| {
        s.chars().count() >= MIN_SCROLLED_ECHO_CHARS && (want.ends_with(s) || want.starts_with(s))
    };

    if let Some(box_r) = prompt_box_range(lines) {
        let below = &lines[*box_r.end() + 1..];
        let non_empty_below: Vec<&String> = below.iter().filter(|l| !l.trim().is_empty()).collect();
        if non_empty_below.len() > MAX_FOOTER_ROWS
            || !non_empty_below
                .iter()
                .all(|l| is_composer_footer_row(l) && !matcher.draft_in(std::slice::from_ref(*l)))
        {
            return None;
        }
        let pbox = &lines[box_r.clone()];
        if matcher.idle_in(pbox) || !matcher.draft_in(pbox) {
            return None;
        }
        let inner_start = box_r.start() + 1;
        let inner_end = *box_r.end();
        if inner_start >= inner_end {
            return None;
        }
        let lo = (inner_start..inner_end).find(|&idx| !lines[idx].trim().is_empty())?;
        let hi = (inner_start..inner_end)
            .rev()
            .find(|&idx| !lines[idx].trim().is_empty())?;
        let non_empty = (lo..=hi)
            .filter(|&idx| !lines[idx].trim().is_empty())
            .count();
        if non_empty < 2 || (lo..=hi).any(|idx| is_box_rule(&lines[idx])) {
            return None;
        }
        for boxed in [false, true] {
            let mut plain = String::new();
            let mut stripped = String::new();
            let mut valid = true;
            for (idx, row) in lines.iter().enumerate().take(hi + 1).skip(lo) {
                let raw = row.as_str();
                if raw.trim().is_empty() {
                    continue;
                }
                let text = if boxed {
                    let Some(inner) = strip_paired_box(raw) else {
                        valid = false;
                        break;
                    };
                    inner
                } else {
                    raw
                };
                if idx == lo {
                    plain.push_str(&squeeze(text));
                    stripped.push_str(&squeeze(strip_prompt_prefix(text)));
                } else {
                    let seg = squeeze(text);
                    plain.push_str(&seg);
                    stripped.push_str(&seg);
                }
            }
            if valid && (matches_want(&plain) || matches_want(&stripped)) {
                return Some(lo..=hi);
            }
        }
        return None;
    }

    let mut non_empty_below = 0usize;
    for end in (0..lines.len()).rev() {
        let row = lines[end].as_str();
        if row.trim().is_empty() {
            continue;
        }
        if is_empty_prompt_row(row) || is_turn_output_row(row) {
            break;
        }
        if non_empty_below > MAX_FOOTER_ROWS {
            break;
        }
        let floor = end.saturating_sub(MAX_PROMPT_BOX_ROWS);
        let mut tail = String::new();
        let mut non_empty_in_block = 0usize;
        for start in (floor..=end).rev() {
            let cur = lines[start].as_str();
            if is_box_rule(cur) || is_empty_prompt_row(cur) {
                break;
            }
            if !cur.trim().is_empty() {
                non_empty_in_block += 1;
            }
            if non_empty_in_block >= 2 && matcher.draft_in(&lines[start..=start]) {
                let mut candidate = squeeze(strip_prompt_prefix(cur));
                candidate.push_str(&tail);
                if matches_want(&candidate) {
                    return Some(start..=end);
                }
            }
            tail.insert_str(0, &squeeze(cur));
            if tail.len() > want.len() {
                break;
            }
        }
        non_empty_below += 1;
    }
    None
}

fn dialog_marker() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r"(?i)esc to cancel|enter to (confirm|select|submit)|\[y/n\]|\(y/n\)|\(y\)es/\(n\)o|yes/no|\ballow\b|\bapprove\b|do you want|password|passphrase",
        )
        .unwrap()
    })
}

fn option_line() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"^\s*[\u{276f}\u{203a}>]?\s*(\d+|[A-Za-z])[.)]\s+\S").unwrap()
    })
}

fn option_cursor() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"^\s*[\u{276f}\u{203a}>]\s*(\d+|[A-Za-z])[.)]\s+\S").unwrap()
    })
}

fn generic_footer_markers(lines: &[String]) -> Vec<(usize, String)> {
    let bottom = bottom_rows(lines);
    bottom
        .iter()
        .enumerate()
        .filter_map(|(idx, l)| {
            let trimmed = l.trim();
            (!trimmed.is_empty() && dialog_marker().is_match(l))
                .then(|| (bottom.len() - 1 - idx, trimmed.to_owned()))
        })
        .collect()
}

fn generic_dialog_excluding(bottom: &[String], ignored_footer: &[(usize, String)]) -> bool {
    let mut remaining: Vec<(usize, &str)> = ignored_footer
        .iter()
        .map(|(offset, text)| (*offset, text.as_str()))
        .collect();
    let has_marker = bottom.iter().enumerate().any(|(idx, l)| {
        if !dialog_marker().is_match(l) {
            return false;
        }
        let offset = bottom.len() - 1 - idx;
        let trimmed = l.trim();
        if let Some(pos) = remaining
            .iter()
            .position(|&(o, t)| o == offset && t == trimmed)
        {
            remaining.swap_remove(pos);
            false
        } else {
            true
        }
    });
    has_marker
        || (bottom.iter().filter(|l| option_line().is_match(l)).count() >= 2
            && bottom.iter().any(|l| option_cursor().is_match(l)))
}

fn generic_dialog(bottom: &[String]) -> bool {
    generic_dialog_excluding(bottom, &[])
}

fn screen_refusal(
    matcher: Option<&Matcher>,
    agent: Option<permit::Agent>,
    kind: StateKind,
    lines: &[String],
    rows: &[String],
) -> Option<&'static str> {
    screen_refusal_with_ignored(matcher, agent, kind, lines, rows, &[])
}

fn screen_refusal_with_ignored(
    matcher: Option<&Matcher>,
    agent: Option<permit::Agent>,
    kind: StateKind,
    lines: &[String],
    rows: &[String],
    ignored_footer: &[(usize, String)],
) -> Option<&'static str> {
    let bottom = bottom_rows(lines);
    let blocked_rule = matcher.is_some_and(|m| {
        m.check(bottom)
            .is_some_and(|(rule, _)| rule.starts_with("blocked"))
    });
    if kind == StateKind::Blocked
        || blocked_rule
        || agent.is_some_and(|a| permit::parse_dialog(a, rows).is_some())
        || (!matcher
            .is_some_and(|m| m.has_draft() && (m.idle_in(bottom) || m.idle_in(prompt_box(lines))))
            && generic_dialog_excluding(bottom, ignored_footer))
    {
        return Some("blocked on a dialog");
    }
    if matcher.is_some_and(|m| prompt_draft(m, lines)) {
        return Some("input box has unsent text");
    }
    if kind == StateKind::Working && !matcher.is_some_and(Matcher::mid_turn) {
        return Some("agent takes no input mid-turn");
    }
    None
}

fn submit_key(mid_turn: MidTurnSubmit, kind: StateKind) -> &'static [u8] {
    match mid_turn {
        MidTurnSubmit::Enter => b"\r",
        MidTurnSubmit::Tab if kind == StateKind::Working => mid_turn.bytes(),
        MidTurnSubmit::AltM if matches!(kind, StateKind::Working | StateKind::Waiting) => {
            mid_turn.bytes()
        }
        MidTurnSubmit::Tab | MidTurnSubmit::AltM => b"\r",
    }
}

fn prompt_draft(m: &Matcher, lines: &[String]) -> bool {
    m.draft_in(bottom_rows(lines)) || m.draft_in(prompt_box(lines))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::{folder_matches, is_mount_root};
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    use std::thread::JoinHandle;

    fn fork_dirs() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let (from, to) = (t.path().join("from"), t.path().join("to"));
        fs::create_dir_all(from.join(".claude/projects/p")).unwrap();
        fs::create_dir_all(&to).unwrap();
        (t, from, to)
    }

    #[test]
    fn a_changed_device_number_is_tolerated_only_for_the_same_inode_and_path() {
        let canon = Path::new("/work/proj");
        assert!(folder_matches(
            "/work/proj",
            canon,
            Some((1, 7)),
            (2, 7),
            false
        ));
        assert!(folder_matches(
            "/work/proj",
            canon,
            Some((1, 7)),
            (1, 7),
            false
        ));
        assert!(!folder_matches(
            "/work/proj",
            canon,
            Some((1, 7)),
            (2, 8),
            false
        ));
        assert!(!folder_matches(
            "/work/proj",
            canon,
            Some((1, 8)),
            (1, 7),
            false
        ));
        assert!(!folder_matches(
            "/work/link",
            canon,
            Some((1, 7)),
            (2, 7),
            false
        ));
        assert!(!folder_matches("/work/proj", canon, None, (1, 7), false));
    }

    #[test]
    fn a_mount_root_with_a_changed_device_is_refused() {
        let canon = Path::new("/Volumes/Disk");
        assert!(!folder_matches(
            "/Volumes/Disk",
            canon,
            Some((1, 2)),
            (2, 2),
            true
        ));
        assert!(folder_matches(
            "/Volumes/Disk",
            canon,
            Some((1, 2)),
            (1, 2),
            true
        ));
        assert!(is_mount_root(Path::new("/Volumes/Disk"), 1));
        assert!(is_mount_root(Path::new("/"), 1));
        let t = tempfile::tempdir().unwrap();
        let md = fs::metadata(t.path()).unwrap();
        assert!(!is_mount_root(
            t.path(),
            std::os::unix::fs::MetadataExt::dev(&md)
        ));
        assert!(is_mount_root(
            t.path(),
            std::os::unix::fs::MetadataExt::dev(&md) + 1
        ));
    }

    #[test]
    fn the_card_arming_window_can_only_grow_up_to_a_minute() {
        let ms = |raw| parse_card_arm(raw).as_millis();
        assert_eq!(ms(None), 300);
        assert_eq!(ms(Some("junk")), 300);
        assert_eq!(ms(Some("0")), 300);
        assert_eq!(ms(Some("100")), 300);
        assert_eq!(ms(Some(" 5000 ")), 5000);
        assert_eq!(ms(Some("999999999")), 60_000);
    }

    #[test]
    fn copy_transcript_copies_one_plain_file_and_nothing_else() {
        let (_t, from, to) = fork_dirs();
        let rel = Path::new(".claude/projects/p/a.jsonl");
        fs::write(from.join(rel), b"line\n").unwrap();
        fs::write(from.join(".claude/projects/p/other.jsonl"), b"x").unwrap();
        copy_transcript(&from, rel, &to).unwrap();
        assert_eq!(fs::read(to.join(rel)).unwrap(), b"line\n");
        assert!(!to.join(".claude/projects/p/other.jsonl").exists());
        assert!(copy_transcript(&from, rel, &to).is_err());
    }

    #[test]
    fn copy_transcript_keeps_a_codex_rollout_at_its_relative_path() {
        let (_t, from, to) = fork_dirs();
        let rel = Path::new(".codex/sessions/2026/11/05/rollout-2026-11-05T10-00-00-a.jsonl");
        fs::create_dir_all(from.join(rel).parent().unwrap()).unwrap();
        fs::write(from.join(rel), b"{\"type\":\"session_meta\"}\n").unwrap();
        fs::create_dir_all(to.join(".codex")).unwrap();
        copy_transcript(&from, rel, &to).unwrap();
        assert_eq!(
            fs::read(to.join(rel)).unwrap(),
            b"{\"type\":\"session_meta\"}\n"
        );
        assert_eq!(
            fs::read(from.join(rel)).unwrap(),
            b"{\"type\":\"session_meta\"}\n"
        );
    }

    #[test]
    fn copy_transcript_refuses_symlinks_links_pipes_and_odd_paths() {
        use std::os::unix::fs::symlink;
        let (_t, from, to) = fork_dirs();
        let proj = from.join(".claude/projects/p");
        fs::write(from.join("secret"), b"s").unwrap();
        symlink(from.join("secret"), proj.join("l.jsonl")).unwrap();
        let rel = Path::new(".claude/projects/p/l.jsonl");
        assert!(copy_transcript(&from, rel, &to).is_err());

        fs::hard_link(from.join("secret"), proj.join("h.jsonl")).unwrap();
        let rel = Path::new(".claude/projects/p/h.jsonl");
        assert!(copy_transcript(&from, rel, &to).is_err());

        let fifo = std::ffi::CString::new(proj.join("f.jsonl").to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let rel = Path::new(".claude/projects/p/f.jsonl");
        assert!(copy_transcript(&from, rel, &to).is_err());

        let real = from.join("real");
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join("a.jsonl"), b"x").unwrap();
        symlink(&real, from.join("linked")).unwrap();
        assert!(copy_transcript(&from, Path::new("linked/a.jsonl"), &to).is_err());

        for bad in ["../x", "/etc/passwd", "", "a/../b"] {
            assert!(
                copy_transcript(&from, Path::new(bad), &to).is_err(),
                "{bad}"
            );
        }
    }

    fn screen_of(text: &str) -> ScreenModel {
        let mut s = ScreenModel::new(24, 100, 100);
        s.feed(text.replace('\n', "\r\n").as_bytes());
        s
    }

    fn ready(profile: &str, text: &str) -> bool {
        let (set, _) = ProfileSet::load(None);
        let matcher = Matcher::new(set.get(profile).unwrap()).unwrap();
        let mut screen = screen_of(text);
        let lines = screen.bottom_text_without_ghosts(usize::MAX);
        let rows = screen.text_lines(None).3;
        screen_refusal(
            Some(&matcher),
            permit::agent_of(profile),
            StateKind::Waiting,
            &lines,
            &rows,
        )
        .is_none()
    }

    fn forbidden() -> Vec<PathBuf> {
        vec![
            PathBuf::from("/home/u"),
            PathBuf::from("/run/tmgr-runner"),
            PathBuf::from("/run/tmgr-runner/homes"),
        ]
    }

    #[test]
    fn a_client_config_dir_must_be_a_plain_absolute_tmgr_path() {
        let f = forbidden();
        assert_eq!(
            client_config_dir("/tmp/x/tmgr", &f),
            Ok(PathBuf::from("/tmp/x/tmgr"))
        );
        for bad in [
            "tmgr",
            "x/tmgr",
            "/tmp/../etc/tmgr",
            "/tmp/./x/tmgr",
            "/tmp/x/other",
            "/tmp/x/tmgr/sub",
            "/tmp/x\n/tmgr",
            "/tmp/x\0/tmgr",
            "/tmp/x\r/tmgr",
            "",
            "/",
        ] {
            assert!(client_config_dir(bad, &f).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_client_config_dir_cannot_cover_home_the_runner_dir_or_the_session_homes() {
        let f = forbidden();
        assert!(client_config_dir("/home/u/tmgr", &f).is_ok());
        assert!(client_config_dir("/run/tmgr-runner/tmgr", &f).is_ok());
        let f = vec![
            PathBuf::from("/tmgr"),
            PathBuf::from("/run/tmgr"),
            PathBuf::from("/run/tmgr/homes"),
        ];
        assert!(client_config_dir("/tmgr", &f).is_err());
        assert!(client_config_dir("/run/tmgr", &f).is_err());
        assert!(client_config_dir("/run/tmgr/homes/tmgr", &f).is_ok());
        let f = vec![PathBuf::from("/a/tmgr/b")];
        assert!(client_config_dir("/a/tmgr", &f).is_err());
    }

    fn linked_config_dir() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let target = fs::canonicalize(t.path()).unwrap().join("elsewhere");
        fs::create_dir(&target).unwrap();
        let link = t.path().join("tmgr");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        (t, link, target)
    }

    #[test]
    fn a_client_config_dir_linking_to_home_or_the_runner_dir_is_ignored() {
        let (t, link, target) = linked_config_dir();
        assert!(client_config_dir(link.to_str().unwrap(), std::slice::from_ref(&target)).is_err());
        assert!(client_config_dir(link.to_str().unwrap(), &[target.join("run")]).is_err());
        assert!(client_config_dir(link.to_str().unwrap(), &[t.path().join("other")]).is_ok());
        let (_t2, link2, _) = linked_config_dir();
        std::fs::remove_file(&link2).unwrap();
        std::os::unix::fs::symlink("/", &link2).unwrap();
        assert!(client_config_dir(link2.to_str().unwrap(), &[PathBuf::from("/home/u")]).is_err());
    }

    #[test]
    fn a_symlinked_client_config_dir_denies_its_target_too() {
        let (_t, link, target) = linked_config_dir();
        let deny = client_deny_paths(std::slice::from_ref(&link)).unwrap();
        assert!(deny.contains(&link));
        assert!(deny.contains(&target));
        assert!(deny.contains(&fs::canonicalize(&target).unwrap()));
    }

    #[test]
    fn every_spelling_of_a_client_config_dir_keeps_its_own_entry() {
        let (_t, link, target) = linked_config_dir();
        let mut dirs = Vec::new();
        assert_eq!(add_client_config_dir(&mut dirs, link.clone()), Ok(true));
        assert_eq!(add_client_config_dir(&mut dirs, target.clone()), Ok(true));
        assert_eq!(add_client_config_dir(&mut dirs, link), Ok(false));
        assert_eq!(dirs.len(), 2);
        fs::remove_file(&dirs[0]).unwrap();
        assert!(client_deny_paths(&dirs).unwrap().contains(&target));
    }

    #[test]
    fn saved_client_config_dirs_round_trip_and_invalid_entries_are_skipped() {
        let t = tempfile::tempdir().unwrap();
        let good = t.path().join("x").join("tmgr");
        save_client_config_dirs(t.path(), std::slice::from_ref(&good)).unwrap();
        assert_eq!(load_client_config_dirs(t.path(), &[]), vec![good.clone()]);
        let text = serde_json::to_string(&[
            good.to_str().unwrap(),
            "relative/tmgr",
            "/a/../b/tmgr",
            "/a/other",
        ])
        .unwrap();
        fs::write(t.path().join(CLIENT_CONFIG_DIRS_FILE), text).unwrap();
        assert_eq!(load_client_config_dirs(t.path(), &[]), vec![good]);
        fs::write(t.path().join(CLIENT_CONFIG_DIRS_FILE), "not json").unwrap();
        assert!(load_client_config_dirs(t.path(), &[]).is_empty());
        let empty = tempfile::tempdir().unwrap();
        assert!(load_client_config_dirs(empty.path(), &[]).is_empty());
    }

    #[test]
    fn the_set_of_client_config_dirs_dedupes_and_stops_at_the_cap() {
        let mut dirs = Vec::new();
        for i in 0..MAX_CLIENT_CONFIG_DIRS {
            add_client_config_dir(&mut dirs, PathBuf::from(format!("/t/{i}/tmgr"))).unwrap();
        }
        add_client_config_dir(&mut dirs, PathBuf::from("/t/0/tmgr")).unwrap();
        assert_eq!(dirs.len(), MAX_CLIENT_CONFIG_DIRS);
        assert!(add_client_config_dir(&mut dirs, PathBuf::from("/t/new/tmgr")).is_err());
        assert_eq!(dirs.len(), MAX_CLIENT_CONFIG_DIRS);
    }

    #[test]
    fn at_prompt_refuses_a_screen_with_an_approval_dialog() {
        let dialog = include_str!("../profiles/screens/claude-bash-approval.txt");
        assert!(!ready("claude-code", dialog));
        assert!(!ready("claude-code", "Do you want to proceed?\n"));
        assert!(!ready(
            "claude-code",
            "Allow this?\n  1. Yes\n  2. No\nesc to cancel\n"
        ));
    }

    #[test]
    fn at_prompt_accepts_the_idle_prompt_alone_on_the_bottom_line() {
        assert!(ready("claude-code", "done\n\n❯\n"));
    }

    fn claude_box(prompt: &str, footer: usize) -> String {
        let rule = "─".repeat(80);
        let mut s = format!("● Done.\n\n{rule}\n{prompt}\n{rule}\n");
        s.push_str("  ⏵⏵ bypass permissions on (shift+tab to cycle) · 6 background tasks\n");
        for n in 1..footer {
            s.push_str(&format!("  ◼ agent-{n} · running tests\n"));
        }
        s
    }

    #[test]
    fn at_prompt_finds_the_input_box_above_a_tall_footer() {
        assert!(ready("claude-code", &claude_box("❯ ", 10)));
    }

    #[test]
    fn at_prompt_refuses_a_draft_above_a_tall_footer() {
        assert!(!ready("claude-code", &claude_box("❯ fix the build", 10)));
    }

    #[test]
    fn at_prompt_ignores_a_blocked_phrase_above_a_tall_footer_box() {
        let screen = claude_box("❯ ", 10).replace("● Done.", "● Do you want to proceed?");
        assert!(ready("claude-code", &screen));
    }

    fn ready_ansi(profile: &str, bytes: &[u8]) -> bool {
        let (set, _) = ProfileSet::load(None);
        let matcher = Matcher::new(set.get(profile).unwrap()).unwrap();
        let mut screen = ScreenModel::new(40, 120, 100);
        screen.feed(bytes);
        let lines = screen.bottom_text_without_ghosts(usize::MAX);
        let rows = screen.text_lines(None).3;
        screen_refusal(
            Some(&matcher),
            permit::agent_of(profile),
            StateKind::Waiting,
            &lines,
            &rows,
        )
        .is_none()
    }

    #[test]
    fn at_prompt_ignores_dialog_words_in_the_answer_above_an_empty_claude_box() {
        assert!(ready(
            "claude-code",
            "Do you want me to push?\n> 1. Push now\n  2. Wait for CI\n\u{276f}\n"
        ));
        assert!(!ready_unmatched(
            "Do you want me to push?\n> 1. Push now\n  2. Wait for CI\n"
        ));
    }

    fn ready_unmatched(text: &str) -> bool {
        let mut screen = screen_of(text);
        let lines = screen.bottom_text_without_ghosts(usize::MAX);
        let rows = screen.text_lines(None).3;
        screen_refusal(None, None, StateKind::Waiting, &lines, &rows).is_none()
    }

    #[test]
    fn at_prompt_accepts_a_dim_prompt_suggestion_above_the_status_line() {
        let screen = include_bytes!("../profiles/screens/claude-suggestion.ansi");
        assert!(ready_ansi("claude-code", screen));
    }

    #[test]
    fn at_prompt_refuses_a_typed_draft() {
        let screen = include_bytes!("../profiles/screens/claude-draft.ansi");
        assert!(!ready_ansi("claude-code", screen));
    }

    #[test]
    fn at_prompt_accepts_the_codex_placeholder_with_footer_notices() {
        let screen = include_bytes!("../profiles/screens/codex-placeholder.ansi");
        assert!(ready_ansi("codex", screen));
    }

    fn screen_ready(profile: &str, screen: &[u8]) -> (bool, bool) {
        let (set, _) = ProfileSet::load(None);
        let matcher = Matcher::new(set.get(profile).unwrap()).unwrap();
        let mut model = ScreenModel::new(40, 120, 100);
        model.feed(screen);
        let lines = model.bottom_text_without_ghosts(usize::MAX);
        let rows = model.text_lines(None).3;
        let ready = screen_refusal(
            Some(&matcher),
            permit::agent_of(profile),
            StateKind::Waiting,
            &lines,
            &rows,
        )
        .is_none();
        (ready, prompt_draft(&matcher, &lines))
    }

    #[test]
    fn at_prompt_accepts_a_busy_claude_with_an_empty_box() {
        let screen = include_bytes!("../profiles/screens/claude-working.ansi");
        assert!(ready_ansi("claude-code", screen));
    }

    #[test]
    fn at_prompt_accepts_a_busy_claude_with_a_queued_message() {
        let screen = include_bytes!("../profiles/screens/claude-working-queued.ansi");
        assert!(ready_ansi("claude-code", screen));
    }

    #[test]
    fn at_prompt_refuses_a_busy_claude_with_a_typed_draft() {
        let screen = include_bytes!("../profiles/screens/claude-working-draft.ansi");
        assert_eq!(screen_ready("claude-code", screen), (false, true));
    }

    #[test]
    fn at_prompt_accepts_a_busy_codex_with_an_empty_box() {
        let screen = include_bytes!("../profiles/screens/codex-working.ansi");
        assert!(ready_ansi("codex", screen));
    }

    #[test]
    fn at_prompt_accepts_a_busy_codex_after_a_steer() {
        let screen = include_bytes!("../profiles/screens/codex-working-steered.ansi");
        assert!(ready_ansi("codex", screen));
    }

    #[test]
    fn at_prompt_refuses_a_busy_codex_with_a_typed_draft() {
        let screen = include_bytes!("../profiles/screens/codex-working-draft.ansi");
        assert_eq!(screen_ready("codex", screen), (false, true));
    }

    #[test]
    fn submit_key_respects_profile_mid_turn_submit_and_state() {
        assert_eq!(submit_key(MidTurnSubmit::Enter, StateKind::Working), b"\r");
        assert_eq!(submit_key(MidTurnSubmit::Enter, StateKind::Waiting), b"\r");
        assert_eq!(submit_key(MidTurnSubmit::Tab, StateKind::Working), b"\t");
        assert_eq!(submit_key(MidTurnSubmit::Tab, StateKind::Waiting), b"\r");
        assert_eq!(
            submit_key(MidTurnSubmit::AltM, StateKind::Working),
            b"\x1bm"
        );
        assert_eq!(
            submit_key(MidTurnSubmit::AltM, StateKind::Waiting),
            b"\x1bm"
        );
        assert_eq!(submit_key(MidTurnSubmit::AltM, StateKind::Starting), b"\r");
    }

    fn codex_screen(footer: &str) -> Vec<u8> {
        format!(
            "\x1b[1m\u{203a}\x1b[22m \x1b[2mAsk Codex to do anything\x1b[22m\r\n\r\n  GPT-6-Sol medium \u{b7} /tmp/proj\r\n{footer}"
        )
        .into_bytes()
    }

    #[test]
    fn at_prompt_accepts_a_codex_footer_that_lists_agents_before_shortcuts() {
        let screen = codex_screen("  \u{2190} for agents \u{b7} ? for shortcuts");
        assert!(ready_ansi("codex", &screen));
    }

    #[test]
    fn at_prompt_accepts_a_codex_footer_with_a_one_space_gap_before_the_mode() {
        let screen = codex_screen("  ? for shortcuts Plan mode (shift+tab to cycle)");
        assert!(ready_ansi("codex", &screen));
    }

    #[test]
    fn at_prompt_accepts_a_codex_footer_that_dropped_the_shortcuts_hint() {
        let screen = codex_screen("  Plan mode \u{b7} 3 warnings \u{b7} f2 to view");
        assert!(ready_ansi("codex", &screen));
    }

    #[test]
    fn at_prompt_refuses_a_codex_draft_whose_footer_dropped_the_shortcuts_hint() {
        let screen = codex_screen("  Plan mode");
        let draft = String::from_utf8(screen)
            .unwrap()
            .replace("\x1b[2mAsk Codex to do anything\x1b[22m", "fix the build");
        assert!(!ready_ansi("codex", draft.as_bytes()));
    }

    #[test]
    fn at_prompt_refuses_a_codex_draft() {
        let screen = include_bytes!("../profiles/screens/codex-draft.ansi");
        assert!(!ready_ansi("codex", screen));
    }

    fn lone_session() -> (tempfile::TempDir, Arc<Session>, mpsc::Receiver<Frame>) {
        lone_session_sized(100, 24)
    }

    fn lone_session_sized(
        cols: u16,
        rows: u16,
    ) -> (tempfile::TempDir, Arc<Session>, mpsc::Receiver<Frame>) {
        lone_session_for("claude-code", cols, rows)
    }

    pub(super) fn lone_session_for(
        profile: &str,
        cols: u16,
        rows: u16,
    ) -> (tempfile::TempDir, Arc<Session>, mpsc::Receiver<Frame>) {
        let t = tempfile::tempdir().unwrap();
        let cfg = RunnerConfig {
            dir: t.path().join("run"),
            homes: t.path().join("homes"),
            self_exe: PathBuf::from("tmgr"),
            quiet_ms: 1000,
            version: "test".into(),
            max_sessions: 4,
            relay: None,
            pin_check: None,
        };
        let chat_store = Arc::new(chat::Chat::open(&cfg.dir));
        let artifact_store = Arc::new(chat::artifacts::ArtifactStore::open(&cfg.dir).unwrap());
        let rt = Runner {
            chat: chat_store.clone(),
            artifacts: artifact_store,
            rename_lock: Mutex::new(()),
            switch_lock: Mutex::new(HashSet::new()),
            switch_relay: Mutex::new(()),
            cfg,
            secret: String::new(),
            started: Instant::now(),
            sessions: Mutex::new(HashMap::new()),
            hub: Arc::new(Hub::default()),
            create_lock: Mutex::new(()),
            key_lock: Mutex::new(()),
            external_lock: Mutex::new(()),
            layout_lock: Mutex::new(()),
            stop: AtomicBool::new(false),
            stop_audit: Mutex::new(None),
            conns: Arc::new(AtomicUsize::new(0)),
            pending: Arc::new(AtomicUsize::new(0)),
            lifecycle_workers: Arc::new(AtomicUsize::new(0)),
            rejects: Mutex::new(Rejects::default()),
            client_config_dirs: Mutex::new(Vec::new()),
            config_dir_warned: AtomicBool::new(false),
            next_conn: AtomicU64::new(1),
            autopilot: autopilot::Host::default(),
            clock: Mutex::new(humantime::Clock::new(0)),
            mgr: Arc::new(crate::manager::State::new(Box::new(chat_store))),
            spawn_gate: spawnauth::SpawnGate::default(),
            permit_relay: permitrelay::PermitRelay::default(),
            poll_relay: pollrelay::PollRelay::default(),
            dialog_relay: dialogrelay::DialogRelay::default(),
            capture_fast_until: Mutex::new(None),
            dialog_seen: Mutex::new(HashMap::new()),
        };
        let meta: Meta = serde_json::from_value(serde_json::json!({
            "id": "s_aaaaaaaaaa", "name": "n", "argv": ["claude"], "cwd": t.path(),
            "profile": profile, "created_ms": 0, "cols": cols, "rows": rows,
            "shim_pid": 1, "child_pid": 2,
        }))
        .unwrap();
        let (set, _) = ProfileSet::load(None);
        let matcher = Matcher::new(set.get(profile).unwrap()).ok();
        let sdir = t.path().join("s1");
        fs::create_dir_all(&sdir).unwrap();
        let s = rt.new_session(meta, matcher, &sdir);
        let (tx, rx) = mpsc::sync_channel::<Frame>(SHIM_QUEUE);
        *lock(&s.shim) = Some(ShimLink {
            tx,
            queued_bytes: Arc::new(AtomicUsize::new(0)),
            queued_frames: Arc::new(AtomicUsize::new(0)),
            credit: None,
        });
        (t, s, rx)
    }

    #[test]
    fn a_persisted_session_with_a_zero_size_is_adopted_and_fed() {
        let (_t, s, _rx) = lone_session_sized(0, 0);
        s.feed("世界\u{1f600}\r\n".repeat(50).as_bytes(), true);
    }

    fn drain(s: &Session, rx: &mpsc::Receiver<Frame>) {
        let g = lock(&s.shim);
        let link = g.as_ref().unwrap();
        while let Ok(Frame::Bin(b)) = rx.try_recv() {
            input_left_link(
                &link.queued_bytes,
                &link.queued_frames,
                link.credit.as_ref(),
                b.data.len(),
            );
        }
    }

    fn send_at_prompt(s: &Session, bytes: &[u8], now: Instant) -> bool {
        s.write_at_prompt(bytes, now).is_ok()
    }

    const IDLE: &[u8] = "done\r\n\r\n\u{276f}\r\n".as_bytes();

    fn settled() -> Instant {
        Instant::now() + SUBMIT_PENDING_CAP
    }

    fn plain_req() -> RunCreateReq {
        RunCreateReq {
            prompt: Some("note".into()),
            ..tmgr_ipc::api::OrchestratorCreateReq {
                profile: "codex".into(),
                cwd: "/w".into(),
                start_key: "k".into(),
                name: None,
                exe_pin: None,
            }
            .as_run()
        }
    }

    #[test]
    fn a_prompt_is_for_plain_runs_from_the_cli_or_desktop_only() {
        let mut r = plain_req();
        r.start_key = None;
        r.unattended = false;
        assert!(prompt_verdict(&r, true).is_ok());
        assert!(prompt_verdict(&r, false).is_err());
        let mut none = r.clone();
        none.prompt = None;
        assert!(prompt_verdict(&none, false).is_ok());
        let mut big = r.clone();
        big.prompt = Some("x".repeat(tmgr_ipc::api::limits::MAX_RUN_PROMPT + 1));
        assert!(prompt_verdict(&big, true).is_err());
        let mut blank = r.clone();
        blank.prompt = Some("  \n".into());
        assert!(prompt_verdict(&blank, true).is_err());
        let mut flag = r.clone();
        flag.prompt = Some("--dangerously-skip-permissions".into());
        assert!(prompt_verdict(&flag, true).is_err());
        let mut invisible = r.clone();
        invisible.prompt = Some("\u{200e}".into());
        assert!(prompt_verdict(&invisible, true).is_err());
        for hidden in [
            "\u{200e}--yolo",
            "\u{202e}--auto",
            "\u{7}--auto",
            "\u{2066}-x",
        ] {
            let mut sneaky = r.clone();
            sneaky.prompt = Some(hidden.into());
            assert!(prompt_verdict(&sneaky, true).is_err(), "{hidden:?}");
        }
        let mut task = r.clone();
        task.task = Some(TaskRef {
            workspace_id: -1,
            task_id: 1,
        });
        assert!(prompt_verdict(&task, true).is_err());
        let mut unattended = r.clone();
        unattended.unattended = true;
        assert!(prompt_verdict(&unattended, true).is_err());
    }

    #[test]
    fn a_parent_must_be_a_known_exited_session_of_the_same_task_or_both_without_one() {
        let t = |n| {
            Some(TaskRef {
                workspace_id: -1,
                task_id: n,
            })
        };
        assert!(parent_verdict("s_a", Some((true, t(1))), t(1)).is_ok());
        assert!(parent_verdict("s_a", None, t(1)).is_err());
        assert!(parent_verdict("s_a", Some((false, t(1))), t(1)).is_err());
        assert!(parent_verdict("s_a", Some((true, t(2))), t(1)).is_err());
        assert!(parent_verdict("s_a", Some((true, None)), None).is_ok());
        assert!(parent_verdict("s_a", Some((true, None)), t(1)).is_err());
        assert!(parent_verdict("s_a", Some((true, t(1))), None).is_err());
        assert!(parent_verdict("s_a", Some((false, None)), None).is_err());
        assert!(parent_verdict("s_a", None, None).is_err());
        assert!(parent_verdict("../x", Some((true, t(1))), t(1)).is_err());
    }

    const LIMIT_SCREEN: &[u8] = "\r\n5-hour limit reached \u{2219} resets 3pm\r\n".as_bytes();

    fn backdate_limit(s: &Session) {
        lock(&s.inner).limit_first = Some(Instant::now() - LIMIT_CONFIRM - Duration::from_secs(1));
    }

    #[test]
    fn a_limit_message_counts_only_after_it_stayed_on_screen() {
        let (_t, s, _rx) = lone_session();
        s.feed(LIMIT_SCREEN, true);
        assert!(s.info().limit.is_none());
        backdate_limit(&s);
        s.watch_limit(None);
        let hit = s.info().limit.expect("limit hit");
        assert!(hit.line.starts_with("5-hour limit reached"));
        assert!(lock(&s.inner).meta.limit.is_some());
    }

    #[test]
    fn a_limit_message_that_goes_away_resets_the_wait() {
        let (_t, s, _rx) = lone_session();
        s.feed(LIMIT_SCREEN, true);
        s.feed(b"\x1b[2J\x1b[Hworking again\r\n", true);
        backdate_limit(&s);
        s.watch_limit(None);
        assert!(s.info().limit.is_none());
    }

    #[test]
    fn prose_that_mentions_a_limit_is_not_a_hit() {
        let (_t, s, _rx) = lone_session();
        s.feed(
            b"\r\nI added a check for 5-hour limit reached in limit.rs\r\n",
            true,
        );
        backdate_limit(&s);
        s.watch_limit(None);
        assert!(s.info().limit.is_none());
    }

    #[test]
    fn a_failed_exit_with_the_message_on_screen_counts_at_once() {
        let (_t, s, _rx) = lone_session();
        s.feed(LIMIT_SCREEN, true);
        s.watch_limit(Some(Some(1)));
        assert!(s.info().limit.is_some());
    }

    #[test]
    fn a_clean_exit_never_counts() {
        let (_t, s, _rx) = lone_session();
        s.feed(LIMIT_SCREEN, true);
        s.watch_limit(Some(Some(0)));
        assert!(s.info().limit.is_none());
    }

    pub(super) fn queued(rx: &mpsc::Receiver<Frame>) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while let Ok(Frame::Bin(b)) = rx.try_recv() {
            out.push(b.data.to_vec());
        }
        out
    }

    fn queued_by(rx: &mpsc::Receiver<Frame>, frames: usize) -> Vec<Vec<u8>> {
        let end = Instant::now() + Duration::from_secs(5);
        let mut out = queued(rx);
        while out.len() < frames && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
            out.extend(queued(rx));
        }
        out
    }

    #[test]
    fn the_submit_key_is_written_apart_from_the_text_after_a_pause() {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        s.input_at_prompt(b"\x1b[200~a\nb\x1b[201~\r", Instant::now())
            .unwrap();
        assert_eq!(queued(&rx), vec![b"\x1b[200~a\nb\x1b[201~".to_vec()]);
        assert_eq!(queued_by(&rx, 1), vec![b"\r".to_vec()]);
    }

    #[test]
    fn a_chat_message_is_typed_over_a_ghost_placeholder_and_never_accepts_it() {
        for (profile, screen, submit) in [
            (
                "claude-code",
                &include_bytes!("../profiles/screens/claude-suggestion.ansi")[..],
                b"\r",
            ),
            (
                "codex",
                &include_bytes!("../profiles/screens/codex-placeholder.ansi")[..],
                b"\r",
            ),
        ] {
            let (_t, s, rx) = lone_session_for(profile, 120, 40);
            s.feed(screen, true);
            s.input_at_prompt(b"hello from the phone\r", Instant::now())
                .unwrap();
            assert_eq!(queued(&rx), vec![b"hello from the phone".to_vec()]);
            assert_eq!(queued_by(&rx, 1), vec![submit.to_vec()]);
        }
    }

    #[test]
    fn a_chat_message_waits_while_a_typed_draft_is_on_the_prompt() {
        for (profile, screen) in [
            (
                "claude-code",
                &include_bytes!("../profiles/screens/claude-draft.ansi")[..],
            ),
            (
                "codex",
                &include_bytes!("../profiles/screens/codex-draft.ansi")[..],
            ),
        ] {
            let (_t, s, rx) = lone_session_for(profile, 120, 40);
            s.feed(screen, true);
            let err = s
                .input_at_prompt(b"hello from the phone\r", Instant::now())
                .unwrap_err();
            assert_eq!(err.code, ErrorCode::Busy);
            assert!(queued(&rx).is_empty());
        }
    }

    fn gate_send(
        profile: &str,
        screen: &[u8],
        idle: bool,
    ) -> (Option<Vec<u8>>, Option<&'static str>) {
        let (_t, s, rx) = lone_session_for(profile, 120, 40);
        s.feed(screen, true);
        let mut now = Instant::now();
        if idle {
            s.change(|i, _, out| out.extend(i.det.tick(now_ms() + 2_000)));
            now += Duration::from_secs(2);
        }
        match s.input_at_prompt(b"hello from the phone\r", now) {
            Ok(()) => {
                assert_eq!(queued(&rx), vec![b"hello from the phone".to_vec()]);
                (queued_by(&rx, 1).pop(), None)
            }
            Err(_) => {
                assert!(queued(&rx).is_empty());
                (None, s.busy_code())
            }
        }
    }

    #[test]
    fn a_busy_codex_with_a_queued_message_gets_the_next_one_as_a_steer() {
        let screen = include_bytes!("../profiles/screens/codex-working-queued.ansi");
        assert_eq!(
            gate_send("codex", screen, false),
            (Some(b"\r".to_vec()), None)
        );
    }

    #[test]
    fn a_codex_right_after_its_turn_gets_enter_in_the_quiet_window_and_once_idle() {
        let screen = include_bytes!("../profiles/screens/codex-idle-after-turn.ansi");
        assert_eq!(
            gate_send("codex", screen, false),
            (Some(b"\r".to_vec()), None)
        );
        assert_eq!(
            gate_send("codex", screen, true),
            (Some(b"\r".to_vec()), None)
        );
    }

    #[test]
    fn a_codex_command_approval_mid_turn_refuses_with_dialog() {
        let screen = include_bytes!("../profiles/screens/codex-working-approval.ansi");
        assert_eq!(gate_send("codex", screen, false), (None, Some("dialog")));
    }

    #[test]
    fn a_codex_interrupt_that_puts_the_queued_message_back_refuses_with_draft() {
        let screen = include_bytes!("../profiles/screens/codex-interrupted-requeued.ansi");
        assert_eq!(gate_send("codex", screen, true), (None, Some("draft")));
    }

    #[test]
    fn a_claude_create_file_dialog_refuses_with_dialog() {
        let screen =
            include_str!("../profiles/screens/claude-write-approval.txt").replace('\n', "\r\n");
        assert_eq!(
            gate_send("claude-code", screen.as_bytes(), true),
            (None, Some("dialog"))
        );
    }

    #[test]
    fn a_dialog_with_a_dim_tail_still_blocks_a_chat_message() {
        let (_t, s, rx) = lone_session_for("claude-code", 120, 40);
        s.feed(
            b"Allow \x1b[2mBash(ls)?\x1b[22m\r\n\r\n\xe2\x9d\xaf\r\n",
            true,
        );
        let err = s
            .input_at_prompt(b"hello from the phone\r", Instant::now())
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Busy);
        assert!(queued(&rx).is_empty());
    }

    #[test]
    fn a_single_line_is_written_before_its_submit_key_not_with_it() {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        s.input_at_prompt(b"poll\r", Instant::now()).unwrap();
        assert_eq!(queued(&rx), vec![b"poll".to_vec()]);
        assert_eq!(queued_by(&rx, 1), vec![b"\r".to_vec()]);
    }

    #[test]
    fn the_noted_input_generation_ignores_the_routers_own_writes_and_counts_later_input() {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        let (tx, got) = std::sync::mpsc::channel();
        s.input_at_prompt_noted(
            b"ask\r",
            Instant::now(),
            Duration::from_millis(20),
            move |g| {
                let _ = tx.send(g);
            },
        )
        .unwrap();
        let noted = got.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(noted, 0);
        drain(&s, &rx);
        assert!(s.input(b"x"));
        assert!(s.foreign_gen() > noted);
    }

    #[test]
    fn a_working_phase_is_counted_even_when_the_state_has_moved_on_before_anyone_polls() {
        let (_t, s, _rx) = lone_session();
        s.feed(b"some output\r\n", true);
        waiting_since(&s, 20_000);
        assert_eq!(s.state().kind, StateKind::Waiting);
        let before = s.working_seen.load(Ordering::SeqCst);
        s.feed(b"more output\r\n", true);
        waiting_since(&s, 20_000);
        assert_eq!(s.state().kind, StateKind::Waiting);
        assert!(s.working_seen.load(Ordering::SeqCst) > before);
    }

    #[test]
    fn a_refused_send_does_not_submit_anything_later() {
        let (_t, s, rx) = lone_session();
        s.feed(b"\r\nDo you want to proceed?\r\n", true);
        assert!(s
            .input_at_prompt_after(b"x\r", Instant::now(), Duration::from_millis(50))
            .is_err());
        thread::sleep(Duration::from_millis(400));
        assert!(queued(&rx).is_empty());
    }

    #[test]
    fn attach_keys_reach_a_session_right_after_a_chat_send() {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        assert!(send_at_prompt(&s, b"one\r", Instant::now()));
        drain(&s, &rx);
        assert!(s.input(b"x"));
        assert!(!queued(&rx).is_empty());
    }

    fn tall_footer_session(
        prompt: &str,
    ) -> (tempfile::TempDir, Arc<Session>, mpsc::Receiver<Frame>) {
        let (t, s, rx) = lone_session_sized(100, 30);
        s.feed(
            claude_box(prompt, 12).replace('\n', "\r\n").as_bytes(),
            true,
        );
        (t, s, rx)
    }

    #[test]
    fn an_idle_session_whose_box_sits_above_a_tall_footer_takes_chat_input() {
        let (_t, s, rx) = tall_footer_session("❯ ");
        assert!(send_at_prompt(&s, b"hi", settled()));
        assert_eq!(s.busy_code(), None);
        assert!(!queued(&rx).is_empty());
    }

    #[test]
    fn a_draft_in_the_box_is_never_typed_over_and_says_so() {
        let (_t, s, rx) = tall_footer_session("❯ half a sentence");
        assert!(!send_at_prompt(&s, b"hi", settled()));
        assert_eq!(s.busy_code(), Some("draft"));
        assert!(queued(&rx).is_empty());
    }

    #[test]
    fn attach_keys_reach_a_session_whose_box_holds_a_draft() {
        let (_t, s, rx) = tall_footer_session("❯ half a sentence");
        assert!(!send_at_prompt(&s, b"hi", settled()));
        assert!(s.input(b"x"));
        assert!(!queued(&rx).is_empty());
    }

    #[test]
    fn a_send_at_the_prompt_waits_while_input_is_still_queued_for_the_shim() {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        assert!(s.input(b"1"));
        assert!(!send_at_prompt(&s, b"note\r", settled()));
        drain(&s, &rx);
        assert!(send_at_prompt(&s, b"note\r", settled()));
    }

    #[test]
    fn a_send_refused_for_queued_input_reports_the_input_code() {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        assert!(s.input(b"1"));
        assert!(!send_at_prompt(&s, b"note\r", settled()));
        assert_eq!(s.busy_code(), Some("input"));
        drain(&s, &rx);
    }

    #[test]
    fn a_send_refused_for_a_dropped_input_reports_the_input_code() {
        let (_t, s, _rx) = lone_session();
        s.feed(IDLE, true);
        s.input_dropped.store(true, Ordering::SeqCst);
        assert!(!send_at_prompt(&s, b"note\r", settled()));
        assert_eq!(s.busy_code(), Some("input"));
    }

    const CLAUDE_WORKING: &[u8] = b"\xe2\x9c\xb6 Thinking\xe2\x80\xa6 (12s \xc2\xb7 esc to interrupt)\r\n\r\n\xe2\x9d\xaf\r\n";

    fn sent_key(profile: &str, screen: &[u8], working: bool) -> Result<Vec<u8>, &'static str> {
        let (_t, s, rx) = lone_session_for(profile, 120, 40);
        s.feed(screen, true);
        if !working {
            waiting_since(&s, 20_000);
        }
        assert_eq!(
            s.state().kind,
            if working {
                StateKind::Working
            } else {
                StateKind::Waiting
            }
        );
        match s.input_at_prompt_after(b"hi there\r", Instant::now(), Duration::from_millis(20)) {
            Ok(()) => {
                assert_eq!(queued(&rx), vec![b"hi there".to_vec()]);
                Ok(queued_by(&rx, 1).pop().unwrap())
            }
            Err(_) => {
                assert!(queued(&rx).is_empty());
                Err(s.busy_code().unwrap())
            }
        }
    }

    #[test]
    fn a_working_claude_takes_a_send_with_enter() {
        assert_eq!(
            sent_key("claude-code", CLAUDE_WORKING, true),
            Ok(b"\r".to_vec())
        );
    }

    #[test]
    fn a_working_codex_takes_a_send_with_enter() {
        let screen = include_bytes!("../profiles/screens/codex-working.ansi");
        assert_eq!(sent_key("codex", screen, true), Ok(b"\r".to_vec()));
    }

    #[test]
    fn interrupt_writes_the_profile_key_to_a_working_session() {
        let (_t, s, rx) = lone_session_for("claude-code", 120, 40);
        s.feed(CLAUDE_WORKING, true);
        assert_eq!(s.state().kind, StateKind::Working);
        s.interrupt_turn("desktop").unwrap();
        assert_eq!(queued(&rx), vec![b"\x1b".to_vec()]);

        let (_t, s, rx) = lone_session_for("codex", 120, 40);
        s.feed(
            include_bytes!("../profiles/screens/codex-working.ansi"),
            true,
        );
        s.interrupt_turn("desktop").unwrap();
        assert_eq!(queued(&rx), vec![b"\x1b".to_vec()]);

        let (_t, s, rx) = lone_session_for("aider", 120, 40);
        s.feed(b"Thinking...\r\n", true);
        assert_eq!(s.state().kind, StateKind::Working);
        s.interrupt_turn("desktop").unwrap();
        assert_eq!(queued(&rx), vec![b"\x03".to_vec()]);
    }

    #[test]
    fn interrupt_refuses_an_idle_session_and_an_agent_without_a_key() {
        let (_t, s, rx) = lone_session_for("claude-code", 120, 40);
        s.feed(IDLE, true);
        waiting_since(&s, 20_000);
        assert_eq!(s.state().kind, StateKind::Waiting);
        let e = s.interrupt_turn("desktop").unwrap_err();
        assert_eq!(e.code, ErrorCode::Other("conflict".into()));
        assert!(queued(&rx).is_empty());

        let (_t, s, rx) = lone_session_for("cursor-agent", 120, 40);
        s.feed(b"Thinking...\r\n", true);
        assert_eq!(s.state().kind, StateKind::Working);
        let e = s.interrupt_turn("desktop").unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidParams);
        assert!(queued(&rx).is_empty());
    }

    pub(super) fn agy_screen(above: &str, prompt: &str, footer: &str) -> Vec<u8> {
        let rule = "─".repeat(80);
        format!("{above}\r\n{rule}\r\n{prompt}\r\n{rule}\r\n{footer}\r\n").into_bytes()
    }

    #[test]
    fn a_working_agy_takes_a_send_with_alt_m() {
        let screen = agy_screen(
            "○ Running (sleep 10) (ctrl+o to expand)\r\n⢿  Running command...",
            "\x1b[38;2;138;180;248m>\x1b[m",
            "esc to cancel                                auto · Gemini 4 Hydrogen · medium",
        );
        assert_eq!(sent_key("agy", &screen, true), Ok(b"\x1bm".to_vec()));
    }

    #[test]
    fn a_working_agy_with_a_queued_message_steers_with_alt_m() {
        let screen = agy_screen(
            "⢿  Running command...\r\n▸ queued_by_enter (alt+m to send immediately)",
            "\x1b[38;2;138;180;248m>\x1b[m",
            "  Press up to edit queued messages           auto · Gemini 4 Hydrogen · medium",
        );
        assert_eq!(sent_key("agy", &screen, true), Ok(b"\x1bm".to_vec()));
    }

    #[test]
    fn an_idle_or_quiet_agy_takes_a_send_with_alt_m_over_placeholders() {
        for prompt in [
            "\x1b[38;2;138;180;248m>\x1b[m",
            "\x1b[38;2;138;180;248m>\x1b[m \x1b[38;2;154;160;166mAuto mode: edits & safe commands auto-approved (shift+tab to cycle)\x1b[m",
            "\x1b[38;2;138;180;248m>\x1b[m \x1b[38;2;154;160;166mAccept-edits mode: file edits auto-approved (shift+tab to cycle)\x1b[m",
            "\x1b[38;2;138;180;248m>\x1b[m \x1b[38;2;154;160;166mPlan mode: research & plan only (shift+tab to cycle)\x1b[m",
            "\x1b[38;2;138;180;248m>\x1b[m \x1b[38;2;154;160;166mBest-of-N mode: parallel arms, /model to pick models (shift+tab to cycle)\x1b[m",
        ] {
            let screen = agy_screen(
                "  Hi!",
                prompt,
                "? for shortcuts                              auto · Gemini 4 Hydrogen · medium",
            );
            assert_eq!(sent_key("agy", &screen, false), Ok(b"\x1bm".to_vec()), "{prompt}");
        }
    }

    #[test]
    fn an_agy_session_with_a_typed_draft_refuses_without_writing_bytes() {
        let idle_draft = agy_screen(
            "  Hi!",
            "\x1b[38;2;138;180;248m>\x1b[m my partial draft",
            "? for shortcuts                              auto · Gemini 4 Hydrogen · medium",
        );
        assert_eq!(sent_key("agy", &idle_draft, false), Err("draft"));

        let working_draft = agy_screen(
            "⢿  Running command...\r\n▸ queued_by_enter (alt+m to send immediately)",
            "\x1b[38;2;138;180;248m>\x1b[m still typing",
            "  Press up to edit queued messages           auto · Gemini 4 Hydrogen · medium",
        );
        assert_eq!(sent_key("agy", &working_draft, true), Err("draft"));

        let working_draft_with_esc = agy_screen(
            "⢿  Running command...",
            "\x1b[38;2;138;180;248m>\x1b[m still typing",
            "esc to cancel                                auto · Gemini 4 Hydrogen · medium",
        );
        assert_eq!(
            sent_key("agy", &working_draft_with_esc, true),
            Err("dialog")
        );

        let collision_draft = agy_screen(
            "  Hi!",
            "\x1b[38;2;138;180;248m>\x1b[m please fix (shift+tab to cycle)",
            "? for shortcuts                              auto · Gemini 4 Hydrogen · medium",
        );
        assert_eq!(sent_key("agy", &collision_draft, false), Err("draft"));
    }

    #[test]
    fn an_agy_dialog_refuses_with_dialog_without_writing_bytes() {
        let trust = b"Do you trust the contents of this project?\r\n> Yes, I trust this folder\r\n  No, exit\r\n";
        assert_eq!(gate_send("agy", trust, false), (None, Some("dialog")));
        let confirm = b"Requesting permission for: run_command\r\nDo you want to proceed?\r\n";
        assert_eq!(gate_send("agy", confirm, false), (None, Some("dialog")));
    }

    #[test]
    fn an_unrecognised_idle_screen_takes_a_send() {
        let screen = b"some unknown layout\r\nno prompt in sight\r\n";
        assert_eq!(sent_key("claude-code", screen, false), Ok(b"\r".to_vec()));
    }

    #[test]
    fn an_unknown_dialog_refuses_with_the_dialog_code() {
        let screen = b"Pick one\r\n 1. Yes\r\n 2. No\r\nesc to cancel\r\n";
        for profile in ["claude-code", "codex", "aider", "agy"] {
            assert_eq!(sent_key(profile, screen, false), Err("dialog"), "{profile}");
        }
    }

    #[test]
    fn a_draft_in_the_claude_composer_refuses_with_the_draft_code() {
        let screen = "done\r\n\r\n\u{276f} hello\r\n".as_bytes();
        assert_eq!(sent_key("claude-code", screen, false), Err("draft"));
    }

    #[test]
    fn the_model_picker_style_screen_without_markers_takes_a_send() {
        let screen = b"/model picker\r\n  Opus\r\n";
        assert_eq!(sent_key("claude-code", screen, false), Ok(b"\r".to_vec()));
    }

    #[test]
    fn two_rapid_sends_are_serialized_so_their_keys_never_interleave() {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        let mut seen = Vec::new();
        let mut pull = |s: &Session| -> usize {
            let g = lock(&s.shim);
            let link = g.as_ref().unwrap();
            while let Ok(Frame::Bin(b)) = rx.try_recv() {
                input_left_link(
                    &link.queued_bytes,
                    &link.queued_frames,
                    link.credit.as_ref(),
                    b.data.len(),
                );
                seen.push(b.data.to_vec());
            }
            seen.len()
        };
        s.input_at_prompt_after(b"one\r", Instant::now(), Duration::from_millis(300))
            .unwrap();
        let err = s
            .input_at_prompt_after(b"two\r", Instant::now(), Duration::from_millis(300))
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Busy);
        assert_eq!(s.busy_code(), Some("settling"));
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if pull(&s) >= 2 && lock(&s.inner).submit_pending.is_none() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        pull(&s);
        s.input_at_prompt_after(b"two\r", Instant::now(), Duration::from_millis(20))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if pull(&s) >= 4 {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        pull(&s);
        assert_eq!(
            seen,
            vec![
                b"one".to_vec(),
                b"\r".to_vec(),
                b"two".to_vec(),
                b"\r".to_vec()
            ]
        );
    }

    #[test]
    fn the_submit_key_is_held_when_a_dialog_opens_after_the_text() {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        s.input_at_prompt_after(b"one\r", Instant::now(), Duration::from_millis(200))
            .unwrap();
        s.feed(
            b"\r\nDo you want to proceed?\r\n > 1. Yes\r\n   2. No\r\n",
            true,
        );
        thread::sleep(Duration::from_millis(500));
        let mut seen = Vec::new();
        while let Ok(Frame::Bin(b)) = rx.try_recv() {
            seen.push(b.data.to_vec());
        }
        assert_eq!(seen, vec![b"one".to_vec()]);
        assert!(lock(&s.inner).submit_pending.is_none());
    }

    #[test]
    fn the_submit_key_is_held_when_a_generic_dialog_opens_with_an_echoed_draft_in_the_prompt_box() {
        let (_t, s, rx) = lone_session_for("agy", 120, 40);
        let idle = agy_screen(
            "  Hi!",
            "\x1b[38;2;138;180;248m>\x1b[m",
            "? for shortcuts                              auto · Gemini 4 Hydrogen · medium",
        );
        s.feed(&idle, true);
        s.input_at_prompt_after(b"one\r", Instant::now(), Duration::from_millis(200))
            .unwrap();
        let dialog_with_echoed_draft = agy_screen(
            "Pick one\r\n 1. Yes\r\n 2. No",
            "\x1b[38;2;138;180;248m>\x1b[m one",
            "esc to cancel",
        );
        s.feed(b"\x1b[2J\x1b[H", true);
        s.feed(&dialog_with_echoed_draft, true);
        thread::sleep(Duration::from_millis(500));
        let mut seen = Vec::new();
        while let Ok(Frame::Bin(b)) = rx.try_recv() {
            seen.push(b.data.to_vec());
        }
        assert_eq!(seen, vec![b"one".to_vec()]);
        assert!(lock(&s.inner).submit_pending.is_none());
    }

    fn submitted_after_echo(body: &str) -> Vec<Vec<u8>> {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        s.input_at_prompt_after(
            format!("{body}\r").as_bytes(),
            Instant::now(),
            Duration::from_millis(200),
        )
        .unwrap();
        s.feed(b"\x1b[2J\x1b[H", true);
        s.feed(format!("done\r\n\r\n\u{276f} {body}\r\n").as_bytes(), true);
        thread::sleep(Duration::from_millis(500));
        let mut seen = Vec::new();
        while let Ok(Frame::Bin(b)) = rx.try_recv() {
            seen.push(b.data.to_vec());
        }
        seen
    }

    #[test]
    fn the_submit_key_is_sent_when_the_typed_text_itself_contains_a_dialog_word() {
        for body in [
            "please approve the PR",
            "allow it to merge",
            "do you want to continue with the rollout",
            "reset the password flow",
            "yes/no?",
            "can you allow it to merge?",
            "do you want to proceed?",
        ] {
            assert_eq!(
                submitted_after_echo(body),
                vec![body.as_bytes().to_vec(), b"\r".to_vec()],
                "{body}"
            );
        }
    }

    #[test]
    fn the_submit_key_is_still_held_for_a_real_dialog_when_the_typed_text_has_dialog_words() {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        s.input_at_prompt_after(
            b"please approve the PR\r",
            Instant::now(),
            Duration::from_millis(200),
        )
        .unwrap();
        s.feed(b"\x1b[2J\x1b[H", true);
        s.feed(
            "Do you want to proceed?\r\n \u{276f} 1. Yes\r\n   2. No\r\n\u{276f} please approve the PR\r\n".as_bytes(),
            true,
        );
        thread::sleep(Duration::from_millis(500));
        let mut seen = Vec::new();
        while let Ok(Frame::Bin(b)) = rx.try_recv() {
            seen.push(b.data.to_vec());
        }
        assert_eq!(seen, vec![b"please approve the PR".to_vec()]);
    }

    #[test]
    fn typed_text_drops_the_paste_markers_and_collapses_whitespace() {
        assert_eq!(typed_text(b"\x1b[200~a\n  b\x1b[201~"), "a b");
        assert_eq!(typed_text(b"poll"), "poll");
    }

    fn claude_matcher() -> Matcher {
        let (set, _) = ProfileSet::load(None);
        Matcher::new(set.get("claude-code").unwrap()).unwrap()
    }

    fn rows(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|l| l.to_string()).collect()
    }

    #[test]
    fn the_echo_is_the_nearest_block_of_rows_that_spells_out_the_typed_text() {
        let m = claude_matcher();
        let lines = rows(&[
            "Allow this edit?",
            "\u{276f} please approve the",
            "",
            "  PR and allow the merge",
            "? for shortcuts",
        ]);
        assert_eq!(
            echo_range(
                &lines,
                "please approve the\n\nPR and allow the merge",
                Some(&m)
            ),
            Some(1..=3)
        );
    }

    #[test]
    fn typed_text_preserves_frame_glyphs_without_conflating_different_drafts() {
        let m = claude_matcher();
        let quoted = rows(&["\u{276f} > please approve the PR"]);
        let plain = rows(&["\u{276f} please approve the PR"]);
        assert_eq!(
            echo_range(&quoted, "> please approve the PR", Some(&m)),
            Some(0..=0)
        );
        assert_eq!(echo_range(&quoted, "please approve the PR", Some(&m)), None);
        assert_eq!(
            echo_range(&plain, "> please approve the PR", Some(&m)),
            None
        );

        let with_bar = rows(&["\u{276f} please approve \u{2502}"]);
        assert_eq!(
            echo_range(&with_bar, "please approve \u{2502}", Some(&m)),
            Some(0..=0)
        );
        assert_eq!(echo_range(&with_bar, "please approve", Some(&m)), None);
        assert_eq!(
            echo_range(&plain, "please approve \u{2502}", Some(&m)),
            None
        );

        let mut boxed_prof = ProfileSet::load(None).0.get("claude-code").unwrap().clone();
        boxed_prof
            .status
            .draft
            .push(r"^\s*\u{2502}\s*\u{276f}\s+\S".into());
        let bm = Matcher::new(&boxed_prof).unwrap();
        let boxed = rows(&[
            "\u{2502} \u{276f} please approve \u{2502}",
            "\u{2502} the PR \u{2502}",
        ]);
        assert_eq!(
            echo_range(&boxed, "please approve\nthe PR", Some(&bm)),
            Some(0..=1)
        );
        let boxed_with_bar = rows(&["\u{2502} \u{276f} please approve \u{2502} \u{2502}"]);
        assert_eq!(
            echo_range(&boxed_with_bar, "please approve \u{2502}", Some(&bm)),
            Some(0..=0)
        );
        let mixed = rows(&[
            "\u{276f} please approve",
            "\u{2502} \u{276f} please approve \u{2502}",
        ]);
        assert_eq!(echo_range(&mixed, "please approve", Some(&bm)), Some(1..=1));
    }

    #[test]
    fn rows_that_are_not_a_draft_block_spelling_the_typed_text_are_not_an_echo() {
        let m = claude_matcher();
        let lines = rows(&["Allow this edit?", "ok", "1. Yes"]);
        assert_eq!(
            echo_range(&lines, "ok token 1. Yes allow this edit?", Some(&m)),
            None
        );
        assert_eq!(echo_range(&lines, "", Some(&m)), None);
        let modal = rows(&["Do you want to proceed?", "\u{276f} 1. Yes", "  2. No"]);
        assert_eq!(
            echo_range(&modal, "Do you want to proceed?", Some(&m)),
            None
        );
        assert_eq!(echo_range(&rows(&["\u{276f} hi"]), "hi", None), None);
    }

    #[test]
    fn the_submit_key_is_sent_even_when_the_echo_row_has_dim_ghost_completion_text() {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        s.input_at_prompt_after(
            b"please approve\r",
            Instant::now(),
            Duration::from_millis(200),
        )
        .unwrap();
        s.feed(b"\x1b[2J\x1b[H", true);
        s.feed(
            "done\r\n\r\n\u{276f} please approve\x1b[2m Do you want to proceed?\x1b[22m\r\n"
                .as_bytes(),
            true,
        );
        thread::sleep(Duration::from_millis(500));
        let mut seen = Vec::new();
        while let Ok(Frame::Bin(b)) = rx.try_recv() {
            seen.push(b.data.to_vec());
        }
        assert_eq!(seen, vec![b"please approve".to_vec(), b"\r".to_vec()]);
    }

    #[test]
    fn the_submit_key_is_held_for_a_dialog_whose_text_repeats_the_typed_text() {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        s.input_at_prompt_after(
            b"Do you want to proceed?\r",
            Instant::now(),
            Duration::from_millis(200),
        )
        .unwrap();
        s.feed(b"\x1b[2J\x1b[H", true);
        s.feed(
            "Do you want to proceed?\r\n \u{276f} 1. Yes\r\n   2. No\r\n\u{276f} Do you want to proceed?\r\n"
                .as_bytes(),
            true,
        );
        thread::sleep(Duration::from_millis(500));
        let mut seen = Vec::new();
        while let Ok(Frame::Bin(b)) = rx.try_recv() {
            seen.push(b.data.to_vec());
        }
        assert_eq!(seen, vec![b"Do you want to proceed?".to_vec()]);
    }

    #[test]
    fn a_multi_line_paste_that_mentions_dialog_words_is_still_submitted() {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        s.input_at_prompt_after(
            b"\x1b[200~line one\nplease approve it\x1b[201~\r",
            Instant::now(),
            Duration::from_millis(200),
        )
        .unwrap();
        s.feed(b"\x1b[2J\x1b[H", true);
        s.feed(
            "done\r\n\r\n\u{276f} line one\r\n  please approve it\r\n".as_bytes(),
            true,
        );
        thread::sleep(Duration::from_millis(500));
        let mut seen = Vec::new();
        while let Ok(Frame::Bin(b)) = rx.try_recv() {
            seen.push(b.data.to_vec());
        }
        assert_eq!(seen.last(), Some(&b"\r".to_vec()));
    }

    #[test]
    fn working_agy_submits_multiline_reply_even_with_esc_to_cancel_footer() {
        let (_t, s, rx) = lone_session_for("agy", 80, 40);
        let footer =
            "esc to cancel                                auto · Gemini 4 Hydrogen · medium\r\n  context 42% · 2 tasks\r\n  ~/repo (main)";
        let working = agy_screen(
            "○ Running (cargo test)\r\n⢿  Running command...",
            "\x1b[38;2;138;180;248m>\x1b[m",
            footer,
        );
        s.feed(&working, true);
        let reply = concat!(
            "Replying to an earlier Agent message:\n",
            "> Checked the rollout across all nodes and confirmed the CLI binary\n",
            "> version matches everywhere, including the staging runner host.\n",
            "> 1. Verify the new runner build starts cleanly\n",
            "> 2. Confirm multi-line replies are submitted without sitting in the box\n",
            "> 3. Check whether we should approve the release tag now\n",
            "> 4. Allow the deploy workflow to finish on all hosts\n",
            "> 5. Report back once the CLI update is complete\n",
            "> 6. Keep an eye on any stuck drafts in Codex or agy\n",
            "> 7. Let me know if anything still needs manual intervention\n",
            "\n",
            "obnovil vezde cli"
        );
        let payload = crate::chat::prompt_bytes(reply);
        s.input_at_prompt_after(&payload, Instant::now(), Duration::from_millis(120))
            .unwrap();
        let echoed_prompt = concat!(
            "\x1b[38;2;138;180;248m>\x1b[m Replying to an earlier Agent message:\r\n",
            "  > Checked the rollout across all nodes and confirmed the CLI binary\r\n",
            "  > version matches everywhere, including the staging runner host.\r\n",
            "  > 1. Verify the new runner build starts cleanly\r\n",
            "  > 2. Confirm multi-line replies are submitted without sitting in the box\r\n",
            "  > 3. Check whether we should approve the release tag now\r\n",
            "  > 4. Allow the deploy workflow to finish on all hosts\r\n",
            "  > 5. Report back once the CLI update is complete\r\n",
            "  > 6. Keep an eye on any stuck drafts in Codex or agy\r\n",
            "  > 7. Let me know if anything still needs manual intervention\r\n",
            "\r\n",
            "  obnovil vezde cli"
        );
        let after_echo = agy_screen(
            "○ Running (cargo test)\r\n⢿  Running command...",
            echoed_prompt,
            footer,
        );
        s.feed(b"\x1b[2J\x1b[H", true);
        s.feed(&after_echo, true);
        thread::sleep(Duration::from_millis(300));
        let mut seen = Vec::new();
        while let Ok(Frame::Bin(b)) = rx.try_recv() {
            seen.push(b.data.to_vec());
        }
        assert_eq!(seen.last(), Some(&b"\x1bm".to_vec()));
    }

    #[test]
    fn tall_multiline_reply_in_agy_prompt_box_is_detected_as_draft_and_scrolled_echo_submits() {
        let (set, _) = ProfileSet::load(None);
        let m = Matcher::new(set.get("agy").unwrap()).unwrap();
        let rule = "─".repeat(80);
        let tall_lines = rows(&[
            "  Previous agent reply",
            &rule,
            "> Replying to an earlier Agent message:",
            "  > line 1 of a long quoted message that wraps across multiple terminal",
            "  rows inside the agy composer box",
            "  > line 2 of the quote",
            "  > line 3 of the quote",
            "  > line 4 of the quote",
            "  > line 5 of the quote",
            "  > line 6 of the quote",
            "  > line 7 of the quote",
            "  > line 8 of the quote",
            "  > line 9 of the quote",
            "  > line 10 of the quote",
            "",
            "  obnovil vezde cli",
            &rule,
            "? for shortcuts                              auto · Gemini 4 Hydrogen · medium",
            "  context 42%",
        ]);
        assert!(!prompt_box(&tall_lines).is_empty());
        assert!(prompt_draft(&m, &tall_lines));

        let (_t, s, rx) = lone_session_for("agy", 80, 40);
        let footer = "? for shortcuts                              auto · Gemini 4 Hydrogen · medium\r\n  context 42%";
        let idle = agy_screen("  Hi!", "\x1b[38;2;138;180;248m>\x1b[m", footer);
        s.feed(&idle, true);
        let reply = concat!(
            "Replying to an earlier Agent message:\n",
            "> First quoted line that scrolled above the visible input viewport\n",
            "> Second quoted line that also scrolled out of view\n",
            "> 1. Should we approve this change right now?\n",
            "> 2. Allow the deploy workflow to proceed?\n",
            "\n",
            "obnovil vezde cli"
        );
        let payload = crate::chat::prompt_bytes(reply);
        s.input_at_prompt_after(&payload, Instant::now(), Duration::from_millis(120))
            .unwrap();
        let scrolled_echo = agy_screen(
            "  Hi!",
            "  > 1. Should we approve this change right now?\r\n  > 2. Allow the deploy workflow to proceed?\r\n\r\n  obnovil vezde cli",
            "  context 42%",
        );
        s.feed(b"\x1b[2J\x1b[H", true);
        s.feed(&scrolled_echo, true);
        thread::sleep(Duration::from_millis(300));
        let mut seen = Vec::new();
        while let Ok(Frame::Bin(b)) = rx.try_recv() {
            seen.push(b.data.to_vec());
        }
        assert_eq!(seen.last(), Some(&b"\x1bm".to_vec()));
    }

    #[test]
    fn codex_scrolled_multiline_reply_with_quotes_and_wrapped_lines_submits() {
        let (_t, s, rx) = lone_session_for("codex", 80, 40);
        s.feed(
            include_bytes!("../profiles/screens/codex-idle-after-turn.ansi"),
            true,
        );
        waiting_since(&s, 20_000);
        let reply = concat!(
            "Replying to an earlier Agent message:\n",
            "> 1. Should we approve this change and allow the release workflow?\n",
            "> 2. Confirm the multi-line reply wraps cleanly across terminal rows\n",
            "> 3. Trailing line clipped below the visible Codex input window\n",
            "\n",
            "obnovil vezde cli"
        );
        let payload = crate::chat::prompt_bytes(reply);
        s.input_at_prompt_after(&payload, Instant::now(), Duration::from_millis(120))
            .unwrap();
        let truncated_codex = concat!(
            "\x1b[2J\x1b[H",
            "• Previous reply\r\n\r\n",
            "\u{203a} Replying to an earlier Agent message:\r\n",
            "  > 1. Should we approve this change and allow the release workflow?\r\n",
            "  > 2. Confirm the multi-line reply wraps cleanly across terminal rows\r\n",
            "\r\n",
            "  GPT-6-Luna medium · /tmp/proj\r\n",
            "  tab to queue message\r\n"
        );
        s.feed(truncated_codex.as_bytes(), true);
        thread::sleep(Duration::from_millis(300));
        let mut seen = Vec::new();
        while let Ok(Frame::Bin(b)) = rx.try_recv() {
            seen.push(b.data.to_vec());
        }
        assert_eq!(seen.last(), Some(&b"\r".to_vec()));
    }

    #[test]
    fn submit_delay_scales_for_multiline_and_large_pastes() {
        assert_eq!(submit_delay_for(b"hi\r"), SUBMIT_DELAY);
        assert_eq!(submit_delay_for(b"\x1b[200~short\x1b[201~\r"), SUBMIT_DELAY);
        assert_eq!(
            submit_delay_for(b"\x1b[200~line1\nline2\x1b[201~\r"),
            MULTILINE_SUBMIT_DELAY
        );
        let long = format!("\x1b[200~{}\x1b[201~\r", "a".repeat(LARGE_PASTE_BYTES + 1));
        assert_eq!(submit_delay_for(long.as_bytes()), MULTILINE_SUBMIT_DELAY);
    }

    #[test]
    fn swallowed_submit_key_is_retried_once_when_draft_remains_in_agy_and_codex() {
        let reply = concat!(
            "Replying to an earlier Agent message:\n",
            "> Checked the rollout across all nodes\n",
            "\n",
            "obnovil vezde cli"
        );
        let payload = crate::chat::prompt_bytes(reply);

        // agy: draft stays in prompt box after first Alt+M is drained -> retried exactly once.
        let (_t1, s1, rx1) = lone_session_for("agy", 80, 40);
        let footer =
            "? for shortcuts                              auto · Gemini 4 Hydrogen · medium";
        s1.feed(
            &agy_screen("  Hi!", "\x1b[38;2;138;180;248m>\x1b[m", footer),
            true,
        );
        s1.input_at_prompt_with_verify(
            &payload,
            Instant::now(),
            Duration::from_millis(60),
            Duration::from_millis(200),
            |_| {},
        )
        .unwrap();
        let agy_stuck = agy_screen(
            "  Hi!",
            "\x1b[38;2;138;180;248m>\x1b[m Replying to an earlier Agent message:\r\n  > Checked the rollout across all nodes\r\n\r\n  obnovil vezde cli",
            footer,
        );
        s1.feed(b"\x1b[2J\x1b[H", true);
        s1.feed(&agy_stuck, true);
        thread::sleep(Duration::from_millis(120));
        let mut seen1 = Vec::new();
        {
            let g = lock(&s1.shim);
            let link = g.as_ref().unwrap();
            while let Ok(Frame::Bin(b)) = rx1.try_recv() {
                input_left_link(
                    &link.queued_bytes,
                    &link.queued_frames,
                    link.credit.as_ref(),
                    b.data.len(),
                );
                seen1.push(b.data.to_vec());
            }
        }
        assert_eq!(seen1.iter().filter(|b| b.as_slice() == b"\x1bm").count(), 1);
        // Simulate the live TUI finishing its paste render / cursor redraw while still stuck.
        s1.feed(b"\x1b[2J\x1b[H", true);
        s1.feed(&agy_stuck, true);
        thread::sleep(Duration::from_millis(260));
        while let Ok(Frame::Bin(b)) = rx1.try_recv() {
            seen1.push(b.data.to_vec());
        }
        assert_eq!(seen1.iter().filter(|b| b.as_slice() == b"\x1bm").count(), 2);

        // Codex: draft stays in prompt box after first Enter is drained -> retried exactly once.
        let (_t2, s2, rx2) = lone_session_for("codex", 80, 40);
        s2.feed(
            include_bytes!("../profiles/screens/codex-idle-after-turn.ansi"),
            true,
        );
        waiting_since(&s2, 20_000);
        s2.input_at_prompt_with_verify(
            &payload,
            Instant::now(),
            Duration::from_millis(60),
            Duration::from_millis(200),
            |_| {},
        )
        .unwrap();
        let codex_stuck = concat!(
            "\x1b[2J\x1b[H",
            "\u{203a} Replying to an earlier Agent message:\r\n",
            "  > Checked the rollout across all nodes\r\n",
            "\r\n",
            "  obnovil vezde cli\r\n",
            "\r\n",
            "  GPT-6-Luna medium · /tmp/proj\r\n",
            "  tab to queue message\r\n"
        );
        s2.feed(codex_stuck.as_bytes(), true);
        thread::sleep(Duration::from_millis(120));
        let mut seen2 = Vec::new();
        {
            let g = lock(&s2.shim);
            let link = g.as_ref().unwrap();
            while let Ok(Frame::Bin(b)) = rx2.try_recv() {
                input_left_link(
                    &link.queued_bytes,
                    &link.queued_frames,
                    link.credit.as_ref(),
                    b.data.len(),
                );
                seen2.push(b.data.to_vec());
            }
        }
        assert_eq!(seen2.iter().filter(|b| b.as_slice() == b"\r").count(), 1);
        // Simulate live Codex post-submit frame while draft remains unsent in composer.
        s2.feed(codex_stuck.as_bytes(), true);
        thread::sleep(Duration::from_millis(260));
        while let Ok(Frame::Bin(b)) = rx2.try_recv() {
            seen2.push(b.data.to_vec());
        }
        assert_eq!(seen2.iter().filter(|b| b.as_slice() == b"\r").count(), 2);
    }

    #[test]
    fn post_submit_retry_never_double_sends_after_clear_scrollback_or_human_input() {
        let reply = "Replying to an earlier Agent message:\n> Prior line\n\nobnovil vezde cli";
        let payload = crate::chat::prompt_bytes(reply);

        // 1. Codex: submitted message moves to scrollback above empty prompt -> NO retry.
        let (_t1, s1, rx1) = lone_session_for("codex", 80, 40);
        s1.feed(
            include_bytes!("../profiles/screens/codex-idle-after-turn.ansi"),
            true,
        );
        waiting_since(&s1, 20_000);
        s1.input_at_prompt_with_verify(
            &payload,
            Instant::now(),
            Duration::from_millis(60),
            Duration::from_millis(200),
            |_| {},
        )
        .unwrap();
        let codex_submitted = concat!(
            "\x1b[2J\x1b[H",
            "\u{203a} Replying to an earlier Agent message:\r\n",
            "  > Prior line\r\n",
            "\r\n",
            "  obnovil vezde cli\r\n",
            "\r\n",
            "• Working (1s • esc to interrupt)\r\n",
            "\r\n",
            "\u{203a}\r\n",
            "  GPT-6-Luna medium · /tmp/proj\r\n",
            "  ? for shortcuts\r\n"
        );
        s1.feed(codex_submitted.as_bytes(), true);
        thread::sleep(Duration::from_millis(400));
        let mut seen1 = Vec::new();
        while let Ok(Frame::Bin(b)) = rx1.try_recv() {
            seen1.push(b.data.to_vec());
        }
        assert_eq!(seen1.iter().filter(|b| b.as_slice() == b"\r").count(), 1);

        // 2. Human types during verify window -> NO retry.
        let (_t2, s2, rx2) = lone_session_for("agy", 80, 40);
        let footer =
            "? for shortcuts                              auto · Gemini 4 Hydrogen · medium";
        s2.feed(
            &agy_screen("  Hi!", "\x1b[38;2;138;180;248m>\x1b[m", footer),
            true,
        );
        s2.input_at_prompt_with_verify(
            &payload,
            Instant::now(),
            Duration::from_millis(50),
            Duration::from_millis(220),
            |_| {},
        )
        .unwrap();
        let agy_stuck = agy_screen(
            "  Hi!",
            "\x1b[38;2;138;180;248m>\x1b[m Replying to an earlier Agent message:\r\n  > Prior line\r\n\r\n  obnovil vezde cli",
            footer,
        );
        s2.feed(b"\x1b[2J\x1b[H", true);
        s2.feed(&agy_stuck, true);
        thread::sleep(Duration::from_millis(120));
        assert!(s2.input(b"x"));
        thread::sleep(Duration::from_millis(280));
        let mut seen2 = Vec::new();
        while let Ok(Frame::Bin(b)) = rx2.try_recv() {
            seen2.push(b.data.to_vec());
        }
        assert_eq!(seen2.iter().filter(|b| b.as_slice() == b"\x1bm").count(), 1);

        // 3. New dialog with esc to cancel replacing working status bar -> held, never submitted.
        let (_t3, s3, rx3) = lone_session_for("agy", 80, 40);
        let working_footer =
            "esc to cancel                                auto · Gemini 4 Hydrogen · medium";
        s3.feed(
            &agy_screen(
                "⢿  Running command...",
                "\x1b[38;2;138;180;248m>\x1b[m",
                working_footer,
            ),
            true,
        );
        s3.input_at_prompt_after(b"one\r", Instant::now(), Duration::from_millis(100))
            .unwrap();
        s3.feed(b"\x1b[2J\x1b[H", true);
        s3.feed(
            &agy_screen(
                "Pick one\r\n 1. Yes\r\n 2. No",
                "\x1b[38;2;138;180;248m>\x1b[m one",
                "esc to cancel",
            ),
            true,
        );
        thread::sleep(Duration::from_millis(260));
        let mut seen3 = Vec::new();
        while let Ok(Frame::Bin(b)) = rx3.try_recv() {
            seen3.push(b.data.to_vec());
        }
        assert_eq!(seen3, vec![b"one".to_vec()]);

        // 4. Codex dim scrollback prompt (submitted, before empty prompt/spinner renders) -> NO retry.
        let (_t4, s4, rx4) = lone_session_for("codex", 80, 40);
        s4.feed(
            include_bytes!("../profiles/screens/codex-idle-after-turn.ansi"),
            true,
        );
        waiting_since(&s4, 20_000);
        s4.input_at_prompt_with_verify(
            &payload,
            Instant::now(),
            Duration::from_millis(50),
            Duration::from_millis(200),
            |_| {},
        )
        .unwrap();
        let codex_dim_scrollback = concat!(
            "\x1b[2J\x1b[H",
            "\x1b[1;2m\u{203a} \x1b[0mReplying to an earlier Agent message:\r\n",
            "  > Prior line\r\n",
            "\r\n",
            "  obnovil vezde cli\r\n",
            "\r\n",
            "  GPT-6-Luna medium · /tmp/proj\r\n"
        );
        s4.feed(codex_dim_scrollback.as_bytes(), true);
        thread::sleep(Duration::from_millis(100));
        let mut seen4 = Vec::new();
        {
            let g = lock(&s4.shim);
            let link = g.as_ref().unwrap();
            while let Ok(Frame::Bin(b)) = rx4.try_recv() {
                input_left_link(
                    &link.queued_bytes,
                    &link.queued_frames,
                    link.credit.as_ref(),
                    b.data.len(),
                );
                seen4.push(b.data.to_vec());
            }
        }
        thread::sleep(Duration::from_millis(260));
        while let Ok(Frame::Bin(b)) = rx4.try_recv() {
            seen4.push(b.data.to_vec());
        }
        assert_eq!(seen4.iter().filter(|b| b.as_slice() == b"\r").count(), 1);

        // 5. Boxed prompt with turn output below it -> NOT treated as active composer, NO retry.
        let (_t5, s5, rx5) = lone_session_for("agy", 80, 40);
        s5.feed(
            &agy_screen("  Hi!", "\x1b[38;2;138;180;248m>\x1b[m", footer),
            true,
        );
        s5.input_at_prompt_with_verify(
            &payload,
            Instant::now(),
            Duration::from_millis(50),
            Duration::from_millis(200),
            |_| {},
        )
        .unwrap();
        let agy_box_with_output_below = agy_screen(
            "  Hi!",
            "\x1b[38;2;138;180;248m>\x1b[m Replying to an earlier Agent message:\r\n  > Prior line\r\n\r\n  obnovil vezde cli",
            "⢿  Running command...\r\n? for shortcuts",
        );
        s5.feed(b"\x1b[2J\x1b[H", true);
        s5.feed(&agy_box_with_output_below, true);
        thread::sleep(Duration::from_millis(100));
        let mut seen5 = Vec::new();
        {
            let g = lock(&s5.shim);
            let link = g.as_ref().unwrap();
            while let Ok(Frame::Bin(b)) = rx5.try_recv() {
                input_left_link(
                    &link.queued_bytes,
                    &link.queued_frames,
                    link.credit.as_ref(),
                    b.data.len(),
                );
                seen5.push(b.data.to_vec());
            }
        }
        thread::sleep(Duration::from_millis(260));
        while let Ok(Frame::Bin(b)) = rx5.try_recv() {
            seen5.push(b.data.to_vec());
        }
        assert_eq!(seen5.iter().filter(|b| b.as_slice() == b"\x1bm").count(), 1);

        // 6. Frozen TUI (no post-submit screen frame) -> NO retry.
        let (_t6, s6, rx6) = lone_session_for("agy", 80, 40);
        s6.feed(
            &agy_screen("  Hi!", "\x1b[38;2;138;180;248m>\x1b[m", footer),
            true,
        );
        s6.input_at_prompt_with_verify(
            &payload,
            Instant::now(),
            Duration::from_millis(50),
            Duration::from_millis(200),
            |_| {},
        )
        .unwrap();
        s6.feed(b"\x1b[2J\x1b[H", true);
        s6.feed(&agy_stuck, true);
        thread::sleep(Duration::from_millis(100));
        let mut seen6 = Vec::new();
        {
            let g = lock(&s6.shim);
            let link = g.as_ref().unwrap();
            while let Ok(Frame::Bin(b)) = rx6.try_recv() {
                input_left_link(
                    &link.queued_bytes,
                    &link.queued_frames,
                    link.credit.as_ref(),
                    b.data.len(),
                );
                seen6.push(b.data.to_vec());
            }
        }
        thread::sleep(Duration::from_millis(260));
        while let Ok(Frame::Bin(b)) = rx6.try_recv() {
            seen6.push(b.data.to_vec());
        }
        assert_eq!(seen6.iter().filter(|b| b.as_slice() == b"\x1bm").count(), 1);

        // 7. Unrecognized prose below boxed draft (e.g. Error: ...) -> NOT a footer, NO retry.
        let (_t7, s7, rx7) = lone_session_for("agy", 80, 40);
        s7.feed(
            &agy_screen("  Hi!", "\x1b[38;2;138;180;248m>\x1b[m", footer),
            true,
        );
        s7.input_at_prompt_with_verify(
            &payload,
            Instant::now(),
            Duration::from_millis(50),
            Duration::from_millis(200),
            |_| {},
        )
        .unwrap();
        let agy_unrecognized_below = agy_screen(
            "  Hi!",
            "\x1b[38;2;138;180;248m>\x1b[m Replying to an earlier Agent message:\r\n  > Prior line\r\n\r\n  obnovil vezde cli",
            "Error: failed to execute command",
        );
        s7.feed(b"\x1b[2J\x1b[H", true);
        s7.feed(&agy_unrecognized_below, true);
        thread::sleep(Duration::from_millis(100));
        let mut seen7 = Vec::new();
        {
            let g = lock(&s7.shim);
            let link = g.as_ref().unwrap();
            while let Ok(Frame::Bin(b)) = rx7.try_recv() {
                input_left_link(
                    &link.queued_bytes,
                    &link.queued_frames,
                    link.credit.as_ref(),
                    b.data.len(),
                );
                seen7.push(b.data.to_vec());
            }
        }
        s7.feed(&agy_unrecognized_below, true);
        thread::sleep(Duration::from_millis(260));
        while let Ok(Frame::Bin(b)) = rx7.try_recv() {
            seen7.push(b.data.to_vec());
        }
        assert_eq!(seen7.iter().filter(|b| b.as_slice() == b"\x1bm").count(), 1);

        // 8. Broad prose lines that resemble footer tokens must NOT pass is_composer_footer_row.
        for prose in [
            "Press Ctrl+C to stop",
            "context deadline exceeded",
            "~/script.sh failed with exit code 1",
            "Error: failed to execute command",
            "Running command...",
        ] {
            assert!(!is_composer_footer_row(prose), "{prose:?}");
        }
        for valid in [
            "? for shortcuts                              auto · Gemini 4 Hydrogen · medium",
            "tab to queue message",
            "esc to cancel                                auto · Gemini 4 Hydrogen · medium",
            "GPT-6-Luna medium · /tmp/proj",
            "context 42% · 2 tasks",
            "~/repo (main)",
        ] {
            assert!(is_composer_footer_row(valid), "{valid:?}");
        }
    }

    #[test]
    fn a_pending_submit_key_never_wedges_the_gate() {
        let (_t, s, _rx) = lone_session();
        s.feed(IDLE, true);
        lock(&s.inner).submit_pending = Some(Instant::now());
        assert!(!send_at_prompt(&s, b"x", Instant::now()));
        assert_eq!(s.busy_code(), Some("settling"));
        assert!(send_at_prompt(&s, b"x", settled()));
    }

    #[test]
    fn a_failed_submit_key_still_clears_the_pending_marker() {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        s.input_at_prompt_after(b"one\r", Instant::now(), Duration::from_millis(100))
            .unwrap();
        *lock(&s.shim) = None;
        drop(rx);
        thread::sleep(Duration::from_millis(400));
        assert!(lock(&s.inner).submit_pending.is_none());
    }

    #[test]
    fn aider_waits_while_working_and_takes_a_send_once_waiting() {
        assert_eq!(sent_key("aider", b"some output\r\n", true), Err("midturn"));
        assert_eq!(
            sent_key("aider", b"some output\r\n", false),
            Ok(b"\r".to_vec())
        );
    }

    #[test]
    fn a_session_without_a_matcher_waits_only_while_working() {
        for (working, want) in [(true, Err("midturn")), (false, Ok(b"\r".to_vec()))] {
            let (_t, s, rx) = lone_session();
            lock(&s.inner).matcher = None;
            s.feed(b"plain output\r\n", true);
            if !working {
                waiting_since(&s, 20_000);
            }
            let got =
                match s.input_at_prompt_after(b"x\r", Instant::now(), Duration::from_millis(20)) {
                    Ok(()) => {
                        queued(&rx);
                        Ok(queued_by(&rx, 1).pop().unwrap())
                    }
                    Err(_) => Err(s.busy_code().unwrap()),
                };
            assert_eq!(got, want);
        }
    }

    #[test]
    fn the_routers_own_writes_never_look_like_foreign_input() {
        let (_t, s, rx) = lone_session();
        s.feed(IDLE, true);
        s.input_at_prompt_after(b"one\r", Instant::now(), Duration::from_millis(20))
            .unwrap();
        thread::sleep(Duration::from_millis(300));
        drain(&s, &rx);
        s.input_at_prompt_after(b"two\r", Instant::now(), Duration::from_millis(20))
            .unwrap();
        thread::sleep(Duration::from_millis(300));
        assert_eq!(s.foreign_gen(), 0);
        assert!(s.input(b"x"));
        assert_eq!(s.foreign_gen(), 1);
    }

    fn bottom_of(profile: &str, bytes: &[u8]) -> Vec<String> {
        let _ = profile;
        let mut screen = ScreenModel::new(40, 120, 100);
        screen.feed(bytes);
        screen.bottom_text_without_ghosts(usize::MAX)
    }

    #[test]
    fn generic_dialog_markers_match_in_the_bottom_rows() {
        for text in [
            "pick one\r\n > 1. Yes\r\n   2. No\r\n",
            "pick one\r\n \u{276f} 1) Yes\r\n   2) No\r\n",
            "choose\r\n a) first\r\n \u{203a} b) second\r\n",
            "Press esc to cancel\r\n",
            "Enter to confirm\r\n",
            "Enter to select\r\n",
            "Enter to submit\r\n",
            "Continue? [y/n]\r\n",
            "Continue? (Y/n)\r\n",
            "Overwrite? (Y)es/(N)o\r\n",
            "Proceed, yes/no\r\n",
            "Allow Bash(ls)?\r\n",
            "Please APPROVE this\r\n",
            "Do you want to continue\r\n",
            "Enter your password:\r\n",
            "Enter passphrase for key:\r\n",
        ] {
            assert!(
                generic_dialog(bottom_rows(&bottom_of("x", text.as_bytes()))),
                "{text:?}"
            );
        }
    }

    #[test]
    fn generic_dialog_markers_ignore_idle_and_working_screens() {
        for (profile, screen) in [
            (
                "claude",
                &include_bytes!("../profiles/screens/claude-working.ansi")[..],
            ),
            (
                "claude",
                &include_bytes!("../profiles/screens/claude-suggestion.ansi")[..],
            ),
            ("claude", CLAUDE_WORKING),
            ("claude", IDLE),
            (
                "codex",
                &include_bytes!("../profiles/screens/codex-working.ansi")[..],
            ),
            (
                "codex",
                &include_bytes!("../profiles/screens/codex-placeholder.ansi")[..],
            ),
            (
                "codex",
                &include_bytes!("../profiles/screens/codex-idle-after-turn.ansi")[..],
            ),
        ] {
            let lines = bottom_of(profile, screen);
            assert!(!generic_dialog(bottom_rows(&lines)), "{lines:?}");
        }
        assert!(!generic_dialog(&["only 1. one numbered line".into()]));
        assert!(!generic_dialog(&[
            "Next steps:".into(),
            "1. Run the tests".into(),
            "2. Push the branch".into(),
        ]));
    }

    #[test]
    fn the_stuck_queue_line_names_the_message_gate_rule_and_scrubbed_bottom_rows() {
        let (_t, s, _rx) = lone_session();
        s.feed(
            b"\r\n\r\nrunning in /home/u/proj and /opt/h/work\r\n> \r\n",
            true,
        );
        waiting_since(&s, 20_000);
        lock(&s.inner).last_busy = Some("input still queued");
        let line = s
            .stuck_queue_line("m1", 31_500, Some("prompt"), now_ms(), Some("/opt/h"))
            .unwrap();
        assert!(line.starts_with("chat queue: message m1 waited 31s at the front on session s_aaaaaaaaaa: why=prompt, gate=input still queued, detector=Waiting quiet=1000ms"));
        assert!(line.contains("idle rule="));
        assert!(line.contains("bottom rows: [\"running in ~/proj and ~/work\", \">\"]"));
        assert!(!line.contains("/home/u") && !line.contains("/opt/h"));
    }

    #[test]
    fn the_stuck_queue_line_is_logged_while_the_session_is_working_but_not_while_blocked() {
        let (_t, s, _rx) = lone_session();
        s.feed(b"busy output\r\n", true);
        assert_eq!(s.state().kind, StateKind::Working);
        let line = s
            .stuck_queue_line("m1", 31_000, None, now_ms(), None)
            .unwrap();
        assert!(line.contains("on session s_aaaaaaaaaa") && line.contains("detector=Working"));
        lock(&s.inner).fixed = Some(State {
            kind: StateKind::Blocked,
            since_ms: now_ms(),
            detail: None,
            exit_code: None,
        });
        assert!(s
            .stuck_queue_line("m1", 31_000, None, now_ms(), None)
            .is_none());
    }

    #[test]
    fn home_prefixes_are_scrubbed_to_a_tilde() {
        let s = |t, h| chat_api::scrub_home(t, h);
        assert_eq!(
            s("at /Users/alice/x and /home/bob/y", None),
            "at ~/x and ~/y"
        );
        assert_eq!(s("at /srv/me/x", Some("/srv/me")), "at ~/x");
        assert_eq!(s("at /x", Some("")), "at /x");
        assert_eq!(s("at /x", Some("/")), "at /x");
    }

    fn waiting_since(s: &Session, ago_ms: u64) {
        let t = now_ms() - ago_ms;
        let mut i = lock(&s.inner);
        i.det.on_output(t);
        i.det.tick(t + 2000);
    }

    #[test]
    fn an_idle_prompt_session_accepts_the_first_send_straight_away() {
        let (_t, s, _rx) = lone_session();
        s.feed(IDLE, true);
        assert!(send_at_prompt(&s, b"hello\r", Instant::now()));
    }

    fn credit(rb: u64, rf: u64, qb: u64, qf: u64) -> InputCredit {
        InputCredit {
            received_bytes: rb,
            received_frames: rf,
            queued_bytes: qb,
            queued_frames: qf,
        }
    }

    fn credit_session() -> (tempfile::TempDir, Arc<Session>, mpsc::Receiver<Frame>, Book) {
        let (t, s, rx) = lone_session();
        let book: Book = Arc::new((Mutex::new(InputBook::default()), Condvar::new()));
        lock(&s.shim).as_mut().unwrap().credit = Some(book.clone());
        (t, s, rx, book)
    }

    fn from_shim(s: &Session, book: Option<&Book>, msg: &FromShim) {
        let (mut shim, daemon) = UnixStream::pair().unwrap();
        write_json(&mut shim, msg).unwrap();
        drop(shim);
        s.read_shim(&daemon, false, book.cloned());
    }

    fn report(s: &Session, book: &Book, c: InputCredit) {
        from_shim(s, Some(book), &FromShim::InputCredit(c));
    }

    #[test]
    fn the_book_counts_absolute_state_and_never_underflows() {
        let mut b = InputBook::default();
        assert_eq!(b.outstanding(), (0, 0));
        b.sent_bytes = 10;
        b.sent_frames = 2;
        assert_eq!(b.outstanding(), (10, 2));
        b.last = credit(4, 1, 6, 1);
        assert_eq!(b.outstanding(), (12, 2));
        b.last = credit(10, 2, 0, 0);
        assert_eq!(b.outstanding(), (0, 0));
        b.last = credit(99, 9, 0, 0);
        assert_eq!(b.outstanding(), (0, 0));
        b.last = credit(0, 0, 7, 3);
        assert_eq!(b.outstanding(), (17, 5));
    }

    #[test]
    fn the_book_has_room_up_to_the_byte_and_frame_caps() {
        let mut b = InputBook::default();
        assert!(b.has_room(SHIM_INPUT_CAP));
        assert!(!b.has_room(SHIM_INPUT_CAP + 1));
        b.last = credit(0, 0, SHIM_INPUT_CAP as u64 - 1, 1);
        assert!(b.has_room(1));
        assert!(!b.has_room(2));
        b.last = credit(0, 0, 0, SHIM_CREDIT_FRAMES - 1);
        assert!(b.has_room(1));
        b.last = credit(0, 0, 0, SHIM_CREDIT_FRAMES);
        assert!(!b.has_room(1));
    }

    #[test]
    fn a_credit_link_refuses_when_the_shim_queue_is_full_even_if_the_socket_drained() {
        let (_t, s, rx, book) = credit_session();
        let chunk = vec![0u8; SHIM_INPUT_CAP / 4];
        for _ in 0..4 {
            assert!(s.shim_input(&chunk));
        }
        drain(&s, &rx);
        assert!(!s.shim_input(b"x"));
        assert_eq!(lock(&book.0).outstanding().0, SHIM_INPUT_CAP as u64);
        report(&s, &book, credit(SHIM_INPUT_CAP as u64, 4, 0, 0));
        assert!(s.shim_input(b"x"));
    }

    #[test]
    fn a_credit_link_allows_more_small_frames_than_the_legacy_cap() {
        let (_t, s, rx, book) = credit_session();
        for _ in 0..SHIM_CREDIT_FRAMES {
            assert!(s.shim_input(b"k"));
            drain(&s, &rx);
        }
        assert!(!s.shim_input(b"k"));
        report(
            &s,
            &book,
            credit(SHIM_CREDIT_FRAMES, SHIM_CREDIT_FRAMES, 0, 0),
        );
        assert!(s.shim_input(b"k"));
    }

    #[test]
    fn a_credit_link_idle_check_follows_the_shim_queue_not_the_socket() {
        let (_t, s, rx, book) = credit_session();
        s.feed(IDLE, true);
        assert!(s.shim_input(b"1"));
        drain(&s, &rx);
        assert!(!send_at_prompt(&s, b"note\r", settled()));
        report(&s, &book, credit(1, 1, 0, 0));
        assert!(send_at_prompt(&s, b"note\r", settled()));
    }

    #[test]
    fn a_dropped_report_does_not_poison_a_credit_link() {
        let (_t, s, _rx, book) = credit_session();
        from_shim(&s, Some(&book), &FromShim::InputDropped { bytes: 1 });
        assert!(!s.input_dropped.load(Ordering::SeqCst));
        assert!(s.input(b"a"));
    }

    #[test]
    fn a_dropped_report_still_sets_the_flag_on_a_legacy_link() {
        let (_t, s, _rx) = lone_session();
        from_shim(&s, None, &FromShim::InputDropped { bytes: 1 });
        assert!(s.input_dropped.load(Ordering::SeqCst));
    }

    #[test]
    fn a_silent_credit_link_falls_back_to_the_socket_counters_until_the_shim_is_heard() {
        let (_t, s, rx, book) = credit_session();
        s.feed(IDLE, true);
        report(&s, &book, credit(0, 0, SHIM_INPUT_CAP as u64, 1));
        assert!(!s.shim_input(b"x"));
        lock(&book.0).heard = Some(Instant::now() - SHIM_LINK_SILENT - Duration::from_secs(1));
        assert!(s.shim_input(b"x"));
        drain(&s, &rx);
        assert!(send_at_prompt(&s, b"note\r", settled()));
        report(&s, &book, credit(0, 0, SHIM_INPUT_CAP as u64, 1));
        assert!(!s.shim_input(b"x"));
    }

    #[test]
    fn a_credit_link_keeps_channel_room_for_control_frames() {
        let (_t, s, _rx, _book) = credit_session();
        lock(&s.shim)
            .as_ref()
            .unwrap()
            .queued_frames
            .store(SHIM_INPUT_FRAMES, Ordering::SeqCst);
        assert!(!s.shim_input(b"x"));
    }

    #[test]
    fn the_attach_wait_holds_input_until_the_link_channel_has_room() {
        let (_t, s, rx, book) = credit_session();
        for _ in 0..SHIM_INPUT_FRAMES {
            assert!(s.shim_input(b"k"));
        }
        assert!(lock(&book.0).has_room(1));
        let s2 = s.clone();
        let h = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            drain(&s2, &rx);
            rx
        });
        let t0 = Instant::now();
        s.wait_input_room(1);
        let waited = t0.elapsed();
        let _rx = h.join().unwrap();
        assert!(s.input(b"x"));
        assert!(waited >= Duration::from_millis(100), "{waited:?}");
        assert!(waited < ATTACH_INPUT_WAIT, "{waited:?}");
        assert!(!lock(&book.0).stalled);
    }

    #[test]
    fn a_lagging_link_channel_does_not_latch_a_stall() {
        let (_t, s, _rx, book) = credit_session();
        for _ in 0..SHIM_INPUT_FRAMES {
            assert!(s.shim_input(b"k"));
        }
        let t0 = Instant::now();
        s.wait_input_room(1);
        assert!(t0.elapsed() >= ATTACH_INPUT_WAIT);
        assert!(!lock(&book.0).stalled);
    }

    #[test]
    fn the_attach_wait_returns_at_once_with_room_and_marks_a_stall_on_timeout() {
        let (_t, s, _rx, book) = credit_session();
        let t0 = Instant::now();
        s.wait_input_room(1);
        assert!(t0.elapsed() < Duration::from_millis(500));
        report(&s, &book, credit(0, 0, SHIM_INPUT_CAP as u64, 1));
        let t0 = Instant::now();
        s.wait_input_room(1);
        assert!(t0.elapsed() >= ATTACH_INPUT_WAIT);
        assert!(lock(&book.0).stalled);
        let t0 = Instant::now();
        s.wait_input_room(1);
        assert!(t0.elapsed() < Duration::from_millis(500));
        report(&s, &book, credit(0, 0, 0, 0));
        assert!(!lock(&book.0).stalled);
    }

    #[test]
    fn the_attach_wait_wakes_when_a_credit_makes_room() {
        let (_t, s, _rx, book) = credit_session();
        report(&s, &book, credit(0, 0, SHIM_INPUT_CAP as u64, 1));
        let (s2, b2) = (s.clone(), book.clone());
        let h = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            report(&s2, &b2, credit(0, 0, 0, 0));
        });
        let t0 = Instant::now();
        s.wait_input_room(1);
        h.join().unwrap();
        assert!(t0.elapsed() < ATTACH_INPUT_WAIT);
        assert!(!lock(&book.0).stalled);
    }

    #[test]
    fn a_legacy_link_never_waits() {
        let (_t, s, _rx) = lone_session();
        let t0 = Instant::now();
        s.wait_input_room(1);
        assert!(t0.elapsed() < Duration::from_millis(100));
    }

    #[test]
    fn a_queued_frame_alone_blocks_a_send_with_no_recent_input() {
        let (_t, s, _rx) = lone_session();
        s.feed(IDLE, true);
        lock(&s.shim)
            .as_ref()
            .unwrap()
            .queued_frames
            .fetch_add(1, Ordering::SeqCst);
        assert!(!send_at_prompt(&s, b"note\r", settled()));
    }

    #[test]
    fn a_send_at_the_prompt_is_refused_while_a_permission_dialog_is_showing() {
        let (_t, s, _rx) = lone_session();
        s.feed(
            "Do you want to proceed?\r\n\u{276f} 1. Yes\r\n  2. No\r\n".as_bytes(),
            true,
        );
        assert!(!send_at_prompt(&s, b"one\r", settled()));
    }

    #[test]
    fn session_text_drops_the_oldest_lines_to_fit_one_frame() {
        let mut lines: Vec<String> = (0..10).map(|i| format!("{i}{}", "x".repeat(99))).collect();
        let mut wrapped = vec![false; 10];
        cap_text(&mut lines, &mut wrapped, 5 * 108);
        assert_eq!(lines.len(), 5);
        assert_eq!(wrapped.len(), 5);
        assert!(lines[0].starts_with('5') && lines[4].starts_with('9'));
        let mut small = vec!["a".to_string()];
        let mut small_wrapped = vec![true];
        cap_text(&mut small, &mut small_wrapped, 100);
        assert_eq!(small_wrapped, [true]);
        assert_eq!(small, ["a"]);
    }

    fn member<'a>(
        id: &'a str,
        role: Option<TeamRole>,
        of: &'a str,
        alive: bool,
    ) -> (&'a str, Option<TeamLink>, bool) {
        (
            id,
            role.map(|role| TeamLink {
                role,
                of: of.into(),
            }),
            alive,
        )
    }

    fn orphans(m: &[(&str, Option<TeamLink>, bool)], lead_of: &str) -> Vec<String> {
        let v: Vec<_> = m.iter().map(|(i, t, a)| (*i, t.as_ref(), *a)).collect();
        orphaned_workers(&v, lead_of)
            .into_iter()
            .map(String::from)
            .collect()
    }

    fn groups(m: &[(&str, Option<TeamLink>, bool)], absent: bool) -> Vec<String> {
        let v: Vec<_> = m.iter().map(|(i, t, a)| (*i, t.as_ref(), *a)).collect();
        leadless_groups(&v, absent)
    }

    #[test]
    fn orphaned_workers_are_only_the_live_workers_of_that_team() {
        let m = [
            member("lead", Some(TeamRole::Lead), "q1", false),
            member("w1", Some(TeamRole::Worker(1)), "q1", true),
            member("w2", Some(TeamRole::Worker(2)), "q1", true),
            member("w3", Some(TeamRole::Worker(3)), "q1", false),
            member("o1", Some(TeamRole::Worker(1)), "q2", true),
            member("o2", Some(TeamRole::Lead), "q2", true),
            member("plain", None, "", true),
        ];
        assert_eq!(orphans(&m, "q1"), ["w1", "w2"]);
        assert!(orphans(&m, "q2").iter().all(|i| i != "o2"));
        assert_eq!(orphans(&m, "q2"), ["o1"]);
        assert!(orphans(&m, "nope").is_empty());
    }

    #[test]
    fn an_orphaned_worker_is_signalled_again_and_then_killed() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        assert_eq!(team_stop_signal(None, t0), Some(libc::SIGTERM));
        assert_eq!(team_stop_signal(Some((t0, t0)), at(1)), None);
        assert_eq!(team_stop_signal(Some((t0, t0)), at(5)), Some(libc::SIGTERM));
        assert_eq!(team_stop_signal(Some((t0, at(5))), at(8)), None);
        assert_eq!(
            team_stop_signal(Some((t0, at(5))), at(10)),
            Some(libc::SIGKILL)
        );
        assert_eq!(
            team_stop_signal(Some((t0, at(10))), at(15)),
            Some(libc::SIGKILL)
        );
    }

    #[test]
    fn a_worker_being_stopped_stays_a_target_after_its_lead_is_removed() {
        let m = [
            member("w1", Some(TeamRole::Worker(1)), "q1", true),
            member("w2", Some(TeamRole::Worker(2)), "q1", false),
            member("w3", Some(TeamRole::Worker(1)), "q2", true),
            member("lead3", Some(TeamRole::Lead), "q2", true),
        ];
        let v: Vec<_> = m.iter().map(|(i, t, a)| (*i, t.as_ref(), *a)).collect();
        assert!(stop_targets(&v, &[false, false, false, false], false).is_empty());
        let ids = |s: &[bool]| -> Vec<String> {
            stop_targets(&v, s, false)
                .into_iter()
                .map(|(i, _)| i)
                .collect()
        };
        assert_eq!(ids(&[true, true, false, false]), ["w1"]);
        assert_eq!(
            stop_targets(&v, &[false; 4], true),
            [("w1".to_string(), "q1".to_string())]
        );
    }

    #[test]
    fn leadless_groups_need_a_live_worker_and_no_live_lead() {
        let m = [
            member("lead", Some(TeamRole::Lead), "q1", false),
            member("w1", Some(TeamRole::Worker(1)), "q1", true),
            member("lead2", Some(TeamRole::Lead), "q2", true),
            member("w2", Some(TeamRole::Worker(1)), "q2", true),
            member("w3", Some(TeamRole::Worker(1)), "q3", true),
            member("w4", Some(TeamRole::Worker(1)), "q4", false),
            member("lead4", Some(TeamRole::Lead), "q4", false),
            member("plain", None, "", true),
        ];
        assert_eq!(groups(&m, false), ["q1"]);
        assert_eq!(groups(&m, true), ["q1", "q3"]);
    }

    #[test]
    fn only_a_worker_run_closes_its_agent_work_on_a_clean_exit() {
        let team = |role| TeamLink {
            role,
            of: "q_team".into(),
        };
        assert!(holds_success(true, None));
        assert!(holds_success(true, Some(&team(TeamRole::Lead))));
        assert!(!holds_success(true, Some(&team(TeamRole::Worker(1)))));
        assert!(!holds_success(false, None));
        assert!(!holds_success(false, Some(&team(TeamRole::Lead))));
    }

    fn plan_req(mode: &str, unattended: bool) -> RunCreateReq {
        serde_json::from_value(serde_json::json!({
            "profile": "claude-code", "task": {"workspace_id": 56, "task_id": 1},
            "cwd": "/x", "cols": 80, "rows": 24, "permission_mode": mode,
            "agent_work": true, "unattended": unattended
        }))
        .unwrap()
    }

    fn plan(
        mode: &str,
        unattended: bool,
        cloud: Option<Result<(), String>>,
        sandbox: bool,
        net: bool,
    ) -> Result<ModePlan, ApiErr> {
        plan_as(mode, unattended, cloud, !unattended, sandbox, net)
    }

    fn plan_as(
        mode: &str,
        unattended: bool,
        cloud: Option<Result<(), String>>,
        manual: bool,
        sandbox: bool,
        net: bool,
    ) -> Result<ModePlan, ApiErr> {
        let (set, _) = ProfileSet::load(None);
        plan_mode(
            set.get("claude-code").unwrap(),
            &plan_req(mode, unattended),
            &cloud,
            manual,
            sandbox,
            net,
        )
    }

    #[test]
    fn a_spawn_card_unlocks_bypass_like_a_manual_run_but_only_with_the_tag() {
        let (set, _) = ProfileSet::load(None);
        let prof = set.get("claude-code").unwrap();
        let mut req = plan_req("bypass", false);
        assert!(plan_mode(prof, &req, &None, false, true, true).is_err());
        req.spawn_card = Some("card_1".into());
        let p = plan_mode(prof, &req, &None, false, true, true).unwrap();
        assert!(p.bypass);
    }

    #[test]
    fn bypass_needs_a_verified_cloud_approval_unless_the_run_is_manual() {
        let none = plan_as("bypass", false, None, false, true, true)
            .err()
            .unwrap();
        assert!(matches!(none.code, ErrorCode::Forbidden), "{}", none.msg);
        let unattended = plan_as("bypass", true, None, false, true, true)
            .err()
            .unwrap();
        assert!(matches!(unattended.code, ErrorCode::Forbidden));
        let manual = plan_as("bypass", false, None, true, true, true).unwrap();
        assert!(manual.bypass && manual.mode.as_deref() == Some("bypass"));
        assert!(!manual.restricted);
        assert_eq!(manual.args, ["--permission-mode", "bypassPermissions"]);
        let bare = plan_as("bypass", false, None, true, false, true).unwrap();
        assert!(bare.bypass && !bare.restricted);
        let forged_manual = plan_as(
            "bypass",
            false,
            Some(Err("forged".into())),
            true,
            true,
            true,
        )
        .err()
        .unwrap();
        assert!(matches!(forged_manual.code, ErrorCode::Forbidden));
        let forged = plan("bypass", false, Some(Err("forged".into())), true, true)
            .err()
            .unwrap();
        assert!(
            matches!(forged.code, ErrorCode::Forbidden),
            "{}",
            forged.msg
        );
        let ok = plan("bypass", false, Some(Ok(())), true, true).unwrap();
        assert!(ok.bypass && ok.restricted && ok.mode.as_deref() == Some("bypass"));
        assert_eq!(ok.args, ["--permission-mode", "bypassPermissions"]);
    }

    fn link_req(mode: Option<&str>, no_sandbox: Option<&[(&str, &str)]>) -> RunCreateReq {
        let mut req = plan_req(mode.unwrap_or("ask"), false);
        req.agent_work = false;
        req.origin = Some(Origin {
            link: "laptop".into(),
            generation: 1,
        });
        req.no_sandbox = no_sandbox.map(|env| tmgr_ipc::api::NoSandbox {
            env: env
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        });
        req
    }

    fn scope(rc: bool, bypass: bool, no_sandbox: bool) -> trust::LinkScope {
        trust::LinkScope {
            remote_control: rc,
            allow_bypass: bypass,
            allow_no_sandbox: no_sandbox,
            ..trust::LinkScope::default()
        }
    }

    const WANT_BYPASS: LinkWants = LinkWants {
        bypass: true,
        no_sandbox: false,
        permission_cards: false,
    };
    const WANT_NO_SANDBOX: LinkWants = LinkWants {
        bypass: false,
        no_sandbox: true,
        permission_cards: false,
    };

    fn link_intent() -> restore::Intent {
        restore::Intent {
            v: 1,
            session: "s_aaaaaaaaaa".into(),
            profile: "fake".into(),
            model: None,
            name: "n".into(),
            cwd: "/w".into(),
            cwd_pin: CwdPin { dev: 1, ino: 2 },
            task: None,
            bundle_sha256: None,
            origin: Some(Origin {
                link: "laptop".into(),
                generation: 1,
            }),
            permission_mode: None,
            clone_of: None,
            agent_work: false,
            keyed: None,
            exe_pin: None,
            argv_sha256: None,
            resume_decl: None,
            bypass: false,
            no_sandbox: false,
            permission_cards: false,
            boot: None,
            pids: Vec::new(),
            created_ms: 1_000,
            cols: 80,
            rows: 24,
        }
    }

    fn laptop(generation: u64) -> Origin {
        Origin {
            link: "laptop".into(),
            generation,
        }
    }

    #[test]
    fn only_the_cli_without_an_origin_and_the_worker_with_one_may_resume_or_fork() {
        assert!(check_link_caller(CLIENT_CLI, None, "m").is_ok());
        assert!(check_link_caller(CLIENT_WORKER, Some(&laptop(1)), "m").is_ok());
        let e = check_link_caller(CLIENT_CLI, Some(&laptop(1)), "m").unwrap_err();
        assert!(matches!(e.code, ErrorCode::InvalidParams));
        for (client, origin) in [
            (CLIENT_WORKER, None),
            (CLIENT_DESKTOP, None),
            (CLIENT_DESKTOP, Some(laptop(1))),
        ] {
            let e = check_link_caller(client, origin.as_ref(), "sessions.fork").unwrap_err();
            assert!(matches!(e.code, ErrorCode::Forbidden), "{client}");
            assert_eq!(e.msg, "sessions.fork is accepted only from the tmgr CLI");
        }
    }

    #[test]
    fn a_link_may_touch_only_a_session_it_started() {
        assert!(check_link_session(Some(&laptop(9)), &laptop(1)).is_ok());
        let other = Origin {
            link: "other".into(),
            generation: 1,
        };
        for owner in [None, Some(&other)] {
            let e = check_link_session(owner, &laptop(1)).unwrap_err();
            assert!(matches!(e.code, ErrorCode::Forbidden));
            assert_eq!(e.msg, "this session was not started over this link");
        }
    }

    #[test]
    fn a_link_restore_gate_refuses_bypass_no_sandbox_expired_and_foreign_records() {
        let now = 2_000;
        assert!(link_restore_gate(&link_intent(), &laptop(1), now).is_ok());
        let mut i = link_intent();
        i.bypass = true;
        let mut j = link_intent();
        j.no_sandbox = true;
        let mut k = link_intent();
        k.permission_mode = Some("bypass".into());
        for i in [i, j, k] {
            let e = link_restore_gate(&i, &laptop(1), now).unwrap_err();
            assert!(matches!(e.code, ErrorCode::Forbidden));
            assert_eq!(
                e.msg,
                "a bypass or no-sandbox session started over a link can be resumed only on this machine"
            );
        }
        let e =
            link_restore_gate(&link_intent(), &laptop(1), 1_000 + restore::TTL_MS + 1).unwrap_err();
        assert_eq!(e.msg, "this session expired; start it again");
        assert!(link_restore_gate(&link_intent(), &laptop(1), 1_000 + restore::TTL_MS).is_ok());
        let mut local = link_intent();
        local.origin = None;
        assert!(link_restore_gate(&local, &laptop(1), now).is_err());
        let foreign = Origin {
            link: "other".into(),
            generation: 1,
        };
        assert!(link_restore_gate(&link_intent(), &foreign, now).is_err());
    }

    #[test]
    fn a_link_bypass_needs_remote_control_and_the_bypass_opt_in() {
        for s in [
            scope(false, false, false),
            scope(true, false, true),
            scope(false, true, false),
        ] {
            let e = check_link_privileges(&s, WANT_BYPASS).err().unwrap();
            assert!(matches!(e.code, ErrorCode::Forbidden));
            assert!(e.msg.contains("--allow-bypass on"), "{}", e.msg);
        }
        assert!(check_link_privileges(&scope(true, true, false), WANT_BYPASS).is_ok());
    }

    #[test]
    fn a_link_no_sandbox_needs_remote_control_and_the_no_sandbox_opt_in() {
        for s in [
            scope(false, false, false),
            scope(true, true, false),
            scope(false, false, true),
        ] {
            let e = check_link_privileges(&s, WANT_NO_SANDBOX).err().unwrap();
            assert!(matches!(e.code, ErrorCode::Forbidden));
            assert!(e.msg.contains("--allow-no-sandbox on"), "{}", e.msg);
        }
        assert!(check_link_privileges(&scope(true, false, true), WANT_NO_SANDBOX).is_ok());
    }

    #[test]
    fn an_unprivileged_link_run_needs_no_opt_in() {
        assert!(check_link_privileges(&scope(false, false, false), LinkWants::default()).is_ok());
    }

    #[test]
    fn the_bypass_opt_in_does_not_grant_no_sandbox_and_back() {
        let both = LinkWants {
            bypass: true,
            no_sandbox: true,
            permission_cards: false,
        };
        assert!(check_link_privileges(&scope(true, true, false), both).is_err());
        assert!(check_link_privileges(&scope(true, false, true), both).is_err());
        assert!(check_link_privileges(&scope(true, true, true), both).is_ok());
    }

    #[test]
    fn link_wants_follow_the_requested_mode_and_no_sandbox() {
        assert_eq!(link_wants(&link_req(None, None)), LinkWants::default());
        assert_eq!(link_wants(&link_req(Some("bypass"), None)), WANT_BYPASS);
        assert_eq!(link_wants(&link_req(None, Some(&[]))), WANT_NO_SANDBOX);
    }

    #[test]
    fn a_link_run_may_ask_for_no_sandbox_only_with_an_empty_env() {
        assert!(check_no_sandbox_admission(&link_req(None, Some(&[])), false).is_ok());
        let e = check_no_sandbox_admission(&link_req(None, Some(&[("PATH", "/x")])), false)
            .err()
            .unwrap();
        assert!(matches!(e.code, ErrorCode::Forbidden));
        assert!(
            e.msg.contains("cannot pass its own environment"),
            "{}",
            e.msg
        );
    }

    #[test]
    fn no_sandbox_without_an_origin_stays_manual_only() {
        let mut req = link_req(None, Some(&[]));
        req.origin = None;
        let e = check_no_sandbox_admission(&req, false).err().unwrap();
        assert!(e.msg.contains("only for a manual run"), "{}", e.msg);
        assert!(check_no_sandbox_admission(&req, true).is_ok());
        assert!(check_no_sandbox_admission(&link_req(None, None), false).is_ok());
    }

    #[test]
    fn a_spawn_card_admits_no_sandbox_and_the_audit_note_says_so() {
        let mut req = plan_req("bypass", false);
        req.agent_work = false;
        req.no_sandbox = Some(Default::default());
        let e = check_no_sandbox_admission(&req, false).err().unwrap();
        assert!(matches!(e.code, ErrorCode::Forbidden));
        req.spawn_card = Some("card_1".into());
        assert!(check_no_sandbox_admission(&req, false).is_ok());
        let (set, _) = ProfileSet::load(None);
        let prof = set.get("claude-code").unwrap();
        let plan = plan_mode(prof, &req, &None, false, false, true).unwrap();
        assert_eq!(
            agentwork::audit_note(plan.mode.as_deref(), req.no_sandbox.is_some(), None).as_deref(),
            Some("mode: bypass, sandbox: off")
        );
    }

    #[test]
    fn a_link_run_plans_bypass_like_a_manual_one_and_other_clients_still_cannot() {
        let (set, _) = ProfileSet::load(None);
        let prof = set.get("claude-code").unwrap();
        let link = link_req(Some("bypass"), None);
        let p = plan_mode(prof, &link, &None, false, true, true).unwrap();
        assert!(p.bypass && p.mode.as_deref() == Some("bypass"));
        let mut unattended = link.clone();
        unattended.unattended = true;
        let p = plan_mode(prof, &unattended, &None, false, true, false).unwrap();
        assert!(p.bypass && !p.restricted);
        let mut plain = link;
        plain.origin = None;
        let e = plan_mode(prof, &plain, &None, false, true, true)
            .err()
            .unwrap();
        assert!(matches!(e.code, ErrorCode::Forbidden), "{}", e.msg);
    }

    #[test]
    fn an_empty_caller_env_gives_a_link_no_sandbox_run_the_runners_base_env() {
        let base = vec![("PATH".to_string(), "/usr/bin".to_string())];
        let env = sandbox::unsandboxed_env(
            &std::collections::BTreeMap::new(),
            &base,
            Path::new("/home/u"),
            "s_abcdefghij",
            false,
            None,
        )
        .unwrap();
        let env: BTreeMap<_, _> = env.into_iter().collect();
        assert_eq!(env["PATH"], "/usr/bin");
        assert_eq!(env["HOME"], "/home/u");
        assert_eq!(env["TMGR_SESSION_ID"], "s_abcdefghij");
    }

    #[test]
    fn manual_bypass_uses_each_profiles_bypass_args() {
        let (set, _) = ProfileSet::load(None);
        for (id, arg) in [
            ("claude-code", "bypassPermissions"),
            ("codex", "--dangerously-bypass-approvals-and-sandbox"),
            ("agy", "--dangerously-skip-permissions"),
            ("opencode", "--auto"),
        ] {
            let mut req = plan_req("bypass", false);
            req.profile = id.into();
            let p = plan_mode(set.get(id).unwrap(), &req, &None, true, true, true).unwrap();
            assert!(
                p.bypass && p.args.iter().any(|a| a == arg),
                "{id}: {:?}",
                p.args
            );
        }
    }

    #[test]
    fn unattended_bypass_without_enforced_network_is_downgraded() {
        let p = plan("bypass", true, Some(Ok(())), true, false).unwrap();
        assert!(!p.bypass && !p.restricted);
        assert_eq!(p.mode.as_deref(), Some("accept-edits"));
        assert_eq!(p.requested.as_deref(), Some("bypass"));
        assert!(p.note.is_some());
        let m = plan("bypass", false, Some(Ok(())), true, false).unwrap();
        assert!(m.bypass && !m.restricted);
        let a = plan("bypass", true, Some(Ok(())), true, true).unwrap();
        assert!(a.bypass && a.restricted);
    }

    #[test]
    fn cloud_runs_are_restricted_whenever_enforced_and_others_never() {
        for mode in ["ask", "accept-edits", "plan"] {
            assert!(
                plan(mode, false, Some(Ok(())), true, true)
                    .unwrap()
                    .restricted
            );
            assert!(
                !plan(mode, false, Some(Ok(())), true, false)
                    .unwrap()
                    .restricted
            );
            assert!(!plan(mode, false, None, true, true).unwrap().restricted);
            assert!(
                !plan(mode, false, Some(Err("x".into())), true, true)
                    .unwrap()
                    .restricted
            );
        }
    }

    #[test]
    fn default_names_are_sanitized_and_bounded() {
        assert_eq!(default_name("/usr/bin/claude"), "claude");
        assert_eq!(default_name("/tmp/a\u{1b}]0;x\u{7}b"), "a?]0;x?b");
        assert_eq!(default_name(&format!("/tmp/{}", "n".repeat(200))).len(), 64);
        assert_eq!(default_name("/"), "/");
        assert_eq!(default_name(""), "session");
        assert_eq!(default_name("/tmp/\u{3164}"), "session");
        assert_eq!(default_name("/tmp/claude\u{fe0f}"), "claude");
    }

    fn rec(by_id: Option<&[&str]>) -> restore::ResumeRec {
        restore::ResumeRec {
            args: vec!["--continue".into()],
            at: "end".into(),
            by_id: by_id.map(|b| b.iter().map(|s| s.to_string()).collect()),
            fork_by_id: None,
        }
    }

    #[test]
    fn pinned_resume_records_without_by_id_stay_valid_and_never_gain_an_id() {
        let now = rec(Some(&["--resume", "{resume_id}"]));
        assert!(check_resume_pin(Some(now.clone()), None).unwrap());
        assert!(!check_resume_pin(Some(now.clone()), Some(&Some(rec(None)))).unwrap());
        assert!(check_resume_pin(Some(now.clone()), Some(&Some(now.clone()))).unwrap());
        assert!(check_resume_pin(None, Some(&None)).is_ok());
    }

    #[test]
    fn pinned_resume_records_catch_changes() {
        let now = rec(Some(&["--resume", "{resume_id}"]));
        let other = rec(Some(&["--other", "{resume_id}"]));
        assert!(check_resume_pin(Some(other), Some(&Some(now.clone()))).is_err());
        assert!(check_resume_pin(None, Some(&Some(now.clone()))).is_err());
        assert!(check_resume_pin(Some(now.clone()), Some(&None)).is_err());
        let mut changed = rec(None);
        changed.args = vec!["--elsewhere".into()];
        assert!(check_resume_pin(Some(changed), Some(&Some(rec(None)))).is_err());
        let mut at = now.clone();
        at.at = "after_command".into();
        assert!(check_resume_pin(Some(at), Some(&Some(now))).is_err());
    }

    fn fork_rec(by_id: bool, fork: Option<&[&str]>) -> restore::ResumeRec {
        restore::ResumeRec {
            fork_by_id: fork.map(|f| f.iter().map(|s| s.to_string()).collect()),
            ..rec(by_id.then_some(&["resume", "{resume_id}"]))
        }
    }

    #[test]
    fn a_pinned_fork_template_is_part_of_the_approval_and_never_gained() {
        let fork = ["fork", "{resume_id}"];
        let now = fork_rec(true, Some(&fork));
        assert!(fork_approved(None));
        assert!(fork_approved(Some(&Some(now.clone()))));
        assert!(!fork_approved(Some(&Some(fork_rec(true, None)))));
        assert!(!fork_approved(Some(&None)));
        assert!(check_resume_pin(Some(now.clone()), Some(&Some(now.clone()))).unwrap());
        assert!(check_resume_pin(Some(now.clone()), Some(&Some(fork_rec(true, None)))).unwrap());
        let other = fork_rec(true, Some(&["fork", "--other", "{resume_id}"]));
        assert!(check_resume_pin(Some(other), Some(&Some(now.clone()))).is_err());
        assert!(check_resume_pin(Some(fork_rec(true, None)), Some(&Some(now))).is_err());
    }

    #[test]
    fn live_fork_id_discovers_no_sandbox_and_sandboxed_sessions_without_exit_log() {
        let t = tempfile::tempdir().unwrap();
        let rt = crate::daemon::manager::tests::runner(t.path());
        let real_home = t.path().join("real_home");
        let work = t.path().join("work");
        fs::create_dir_all(&real_home).unwrap();
        fs::create_dir_all(&work).unwrap();
        let cwd = work.display().to_string();
        let u1 = "2f0e1c3a-5b7d-4e8f-9a1b-3c4d5e6f7a8b";
        let u2 = "0199a213-81c0-7800-8aa1-bbab2a035a53";

        // 1. Live no_sandbox Claude session: discovers ID via PID file + cwd-scoped transcript in real_home.
        let (_d1, s_ns, _rx1) = lone_session_for("claude-code", 80, 24);
        {
            let mut g = lock(&s_ns.inner);
            g.meta.id = "s_nosandbox1".into();
            g.meta.cwd = cwd.clone();
            g.meta.no_sandbox = true;
            g.meta.child_pid = 42424;
            g.meta.created_ms = now_ms();
            g.meta.agent_session_id = None;
        }
        let meta_ns = lock(&s_ns.inner).meta.clone();
        assert_eq!(
            rt.live_fork_id_in(&s_ns, &meta_ns, "claude-code", Some(&real_home)),
            None
        );

        let sessions_dir = real_home.join(".claude/sessions");
        fs::create_dir_all(&sessions_dir).unwrap();
        fs::write(
            sessions_dir.join("42424.json"),
            format!("{{\"pid\":42424,\"sessionId\":\"{u1}\"}}"),
        )
        .unwrap();
        // Transcript in an unrelated folder must NOT be accepted.
        let other_proj = real_home.join(".claude/projects/-unrelated");
        fs::create_dir_all(&other_proj).unwrap();
        fs::write(other_proj.join(format!("{u1}.jsonl")), b"{}\n").unwrap();
        assert_eq!(
            rt.live_fork_id_in(&s_ns, &meta_ns, "claude-code", Some(&real_home)),
            None
        );
        // Transcript in the session's own cwd project dir IS discovered.
        let proj = real_home
            .join(".claude/projects")
            .join(crate::attach::title::encode_cwd(&cwd));
        fs::create_dir_all(&proj).unwrap();
        fs::write(
            proj.join(format!("{u1}.jsonl")),
            format!(
                "{{\"type\":\"user\",\"cwd\":{}}}\n",
                serde_json::json!(&cwd)
            ),
        )
        .unwrap();
        assert_eq!(
            rt.live_fork_id_in(&s_ns, &meta_ns, "claude-code", Some(&real_home))
                .as_deref(),
            Some(u1)
        );
        assert_eq!(
            crate::attach::title::locate_claude_in_cwd(&real_home, &cwd, u1),
            Some(proj.join(format!("{u1}.jsonl")))
        );
        assert_eq!(
            crate::attach::title::locate_claude_in_cwd(&real_home, &cwd, u2),
            None
        );

        // Lossy encoded-cwd collision (/work/a-b vs /work/a/b) must be rejected when embedded cwd differs.
        let dir_slash = t.path().join("col/a/b");
        let dir_dash = t.path().join("col/a-b");
        fs::create_dir_all(&dir_slash).unwrap();
        fs::create_dir_all(&dir_dash).unwrap();
        let cwd_slash = dir_slash.display().to_string();
        let cwd_dash = dir_dash.display().to_string();
        assert_eq!(
            crate::attach::title::encode_cwd(&cwd_slash),
            crate::attach::title::encode_cwd(&cwd_dash)
        );
        let col_proj = real_home
            .join(".claude/projects")
            .join(crate::attach::title::encode_cwd(&cwd_slash));
        fs::create_dir_all(&col_proj).unwrap();
        fs::write(
            col_proj.join(format!("{u1}.jsonl")),
            format!(
                "{{\"type\":\"user\",\"cwd\":{}}}\n",
                serde_json::json!(&cwd_slash)
            ),
        )
        .unwrap();
        assert_eq!(
            crate::attach::title::locate_claude_in_cwd(&real_home, &cwd_slash, u1),
            Some(col_proj.join(format!("{u1}.jsonl")))
        );
        assert_eq!(
            crate::attach::title::locate_claude_in_cwd(&real_home, &cwd_dash, u1),
            None
        );

        // Symlinked parent project directory must be rejected (no symlink traversal).
        let sym_work = t.path().join("symwork");
        let sym_target = t.path().join("symtarget");
        fs::create_dir_all(&sym_work).unwrap();
        fs::create_dir_all(&sym_target).unwrap();
        let sym_cwd = sym_work.display().to_string();
        fs::write(
            sym_target.join(format!("{u1}.jsonl")),
            format!(
                "{{\"type\":\"user\",\"cwd\":{}}}\n",
                serde_json::json!(&sym_cwd)
            ),
        )
        .unwrap();
        let sym_proj = real_home
            .join(".claude/projects")
            .join(crate::attach::title::encode_cwd(&sym_cwd));
        std::os::unix::fs::symlink(&sym_target, &sym_proj).unwrap();
        assert_eq!(
            crate::attach::title::locate_claude_in_cwd(&real_home, &sym_cwd, u1),
            None
        );

        // 2. Live sandboxed Claude session: discovers ID from isolated session home without exit log.
        let (_d2, s_sb, _rx2) = lone_session_for("claude-code", 80, 24);
        {
            let mut g = lock(&s_sb.inner);
            g.meta.id = "s_sandboxed1".into();
            g.meta.cwd = cwd.clone();
            g.meta.no_sandbox = false;
            g.meta.agent_session_id = None;
        }
        let meta_sb = lock(&s_sb.inner).meta.clone();
        let sb_proj = rt
            .cfg
            .homes
            .join(&meta_sb.id)
            .join(".claude/projects")
            .join(crate::attach::title::encode_cwd(&cwd));
        fs::create_dir_all(&sb_proj).unwrap();
        fs::write(sb_proj.join(format!("{u2}.jsonl")), b"{}\n").unwrap();
        assert_eq!(
            rt.live_fork_id_in(&s_sb, &meta_sb, "claude-code", Some(&real_home))
                .as_deref(),
            Some(u2)
        );

        // 3. Live sandboxed Codex session: discovers rollout UUID from isolated session home.
        let (_d3, s_cx, _rx3) = lone_session_for("codex", 80, 24);
        {
            let mut g = lock(&s_cx.inner);
            g.meta.id = "s_codexsand1".into();
            g.meta.cwd = cwd.clone();
            g.meta.no_sandbox = false;
            g.meta.agent_session_id = None;
        }
        let meta_cx = lock(&s_cx.inner).meta.clone();
        let rollout_dir = rt
            .cfg
            .homes
            .join(&meta_cx.id)
            .join(".codex/sessions/2026/12/20");
        fs::create_dir_all(&rollout_dir).unwrap();
        fs::write(
            rollout_dir.join(format!("rollout-2026-12-20T10-00-00-{u2}.jsonl")),
            format!(
                "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{u2}\",\"cwd\":\"{cwd}\"}}}}\n"
            ),
        )
        .unwrap();
        assert_eq!(
            rt.live_fork_id_in(&s_cx, &meta_cx, "codex", Some(&real_home))
                .as_deref(),
            Some(u2)
        );
    }

    #[test]
    fn old_resume_records_load_without_by_id() {
        let old: restore::ResumeRec =
            serde_json::from_str(r#"{"args":["--continue"],"at":"end"}"#).unwrap();
        assert_eq!(old, rec(None));
        assert!(!serde_json::to_string(&old).unwrap().contains("by_id"));
    }

    const ID: &str = "s_abcdefghij";
    const REAL: &str = "feedfacefeedfacefeedfacefeedfacefeedfacefeedfacefeedfacefeedface";

    fn fake_shim(dir: &Path, secret: &'static str) -> (JoinHandle<Vec<u8>>, UnixListener) {
        let ep = Endpoint::new_session(dir, ID).unwrap();
        let l = endpoint::bind(&ep).unwrap();
        let l2 = l.try_clone().unwrap();
        let h = thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let Some(Frame::Json(v)) = read_frame(&mut s).unwrap() else {
                return Vec::new();
            };
            let ToShim::Adopt { nonce_r } = serde_json::from_value(v).unwrap() else {
                return Vec::new();
            };
            let nonce_sh = auth::nonce();
            let challenge = FromShim::AdoptChallenge {
                proof_sh: auth::proof(secret, auth::SHIM, &nonce_r, &nonce_sh),
                nonce_sh: nonce_sh.clone(),
            };
            write_json(&mut s, &challenge).unwrap();
            let mut rest = Vec::new();
            let Ok(Some(Frame::Json(v))) = read_frame(&mut s) else {
                return rest;
            };
            if let Ok(ToShim::AdoptAuth { proof_r }) = serde_json::from_value(v.clone()) {
                if auth::verify(secret, auth::RUNNER_ADOPT, &nonce_sh, &nonce_r, &proof_r) {
                    let hello = FromShim::Hello(ShimHello {
                        pid: 1,
                        child_pid: 2,
                        started_at_ms: 3,
                        exit: None,
                        cwd_dev: None,
                        cwd_ino: None,
                        input: None,
                    });
                    write_json(&mut s, &hello).unwrap();
                    return b"ok".to_vec();
                }
            }
            s.read_to_end(&mut rest).unwrap();
            rest
        });
        (h, l2)
    }

    fn short_dir() -> tempfile::TempDir {
        let t = tempfile::Builder::new()
            .prefix("td")
            .tempdir_in("/tmp")
            .unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(t.path(), fs::Permissions::from_mode(0o700)).unwrap();
        t
    }

    #[test]
    fn adoption_succeeds_with_the_shared_secret() {
        let t = short_dir();
        let dir = t.path().join("r");
        let (h, _l) = fake_shim(&dir, REAL);
        let (_, hello) = adopt_shim(&dir, ID, REAL, None).unwrap();
        assert_eq!(hello.child_pid, 2);
        assert_eq!(h.join().unwrap(), b"ok");
    }

    #[test]
    fn fake_shim_is_rejected_and_learns_nothing() {
        let t = short_dir();
        let dir = t.path().join("r");
        let (h, _l) = fake_shim(&dir, "some-other-secret");
        let e = adopt_shim(&dir, ID, REAL, None).err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        assert!(e.to_string().contains("identity check failed"), "{e}");
        assert!(h.join().unwrap().is_empty());
    }

    #[test]
    fn log_over_the_cap_is_rotated_once_and_the_fd_follows() {
        use std::io::Write;
        let t = short_dir();
        let log_path = t.path().join("runner.log");
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .unwrap();
        f.write_all(&[b'x'; 2000]).unwrap();
        assert!(!rotate_log(t.path(), &[f.as_raw_fd()], 5000).unwrap());
        let fd = unsafe { libc::dup(f.as_raw_fd()) };
        assert!(rotate_log(t.path(), &[fd], 1000).unwrap());
        assert_eq!(
            fs::metadata(t.path().join("runner.log.1")).unwrap().len(),
            2000
        );
        assert_eq!(fs::metadata(&log_path).unwrap().len(), 0);
        let mut moved = unsafe { <File as std::os::fd::FromRawFd>::from_raw_fd(fd) };
        moved.write_all(b"after\n").unwrap();
        assert_eq!(fs::metadata(&log_path).unwrap().len(), 6);
        assert!(!rotate_log(t.path(), &[fd], 1000).unwrap());
    }

    #[test]
    fn shim_log_tail_keeps_the_last_lines_and_explains_a_pty_shortage() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("shim.log");
        assert_eq!(shim_log_tail(&p), "");
        fs::write(&p, "a\nb\n\nshim: failed to openpty: Os { code: 6 }\n").unwrap();
        let t = shim_log_tail(&p);
        assert!(t.starts_with(": a | b | shim: failed to openpty"), "{t}");
        assert!(t.contains("no free terminal (pty) available"), "{t}");
        fs::write(&p, "boom\n").unwrap();
        assert_eq!(shim_log_tail(&p), ": boom");
    }

    #[test]
    fn a_stalled_subscriber_is_dropped_at_the_queue_cap_while_others_keep_receiving() {
        let hub = Hub::default();
        let stalled = hub.subscribe();
        let live = hub.subscribe();
        let mut seen = 0;
        for i in 0..1000 {
            hub.broadcast(serde_json::json!({"n": i}));
            while live.try_recv().is_ok() {
                seen += 1;
            }
        }
        assert_eq!(seen, 1000);
        assert_eq!(stalled.try_iter().count(), CLIENT_QUEUE);
        assert!(stalled.try_recv().is_err());
        assert_eq!(lock(&hub.subs).len(), 1);
    }

    #[test]
    fn mid_frame_holds_split_hide_cursor_and_sync_update_without_starving_hidden_apps() {
        let (_t, s, _rx) = lone_session_for("agy", 80, 24);
        assert!(!s.mid_frame(Instant::now()));

        // Split agy frame: chunk 1 hides cursor and redraws top half.
        s.feed(b"\x1b[?25l\x1b[Hpartial top", true);
        let t0 = Instant::now();
        assert!(s.mid_frame(t0));
        // Permanently hidden cursor ages out after HIDE_CURSOR_MAX_HOLD (no starvation).
        assert!(!s.mid_frame(t0 + HIDE_CURSOR_MAX_HOLD + Duration::from_millis(1)));
        // Subsequent plain output without re-toggling ?25l does NOT re-arm hidden_since.
        s.feed(b"streaming output", true);
        assert!(!s.mid_frame(t0 + HIDE_CURSOR_MAX_HOLD + Duration::from_millis(1)));

        // Chunk 2 finishes and restores cursor -> immediately clears mid_frame.
        s.feed(b"finished\x1b[?25h", true);
        assert!(!s.mid_frame(Instant::now()));

        // DEC 2026 synchronized update holds up to SYNC_MAX_HOLD and releases on ?2026l.
        s.feed(b"\x1b[?2026hframe body", true);
        let ts = Instant::now();
        assert!(s.mid_frame(ts));
        assert!(!s.mid_frame(ts + SYNC_MAX_HOLD + Duration::from_millis(1)));
        s.feed(b"\x1b[?2026l", true);
        assert!(!s.mid_frame(Instant::now()));

        // Same-chunk open+close leaves neither sync_since nor hidden_since armed.
        s.feed(b"\x1b[?25la\x1b[?25h", true);
        assert!(!s.mid_frame(Instant::now()));
        s.feed(b"\x1b[?2026ha\x1b[?2026l", true);
        assert!(!s.mid_frame(Instant::now()));
    }

    #[test]
    fn pusher_defers_mid_frame_without_duplicate_events_and_pushes_on_cursor_show() {
        let t = tempfile::tempdir().unwrap();
        let cfg = RunnerConfig {
            dir: t.path().join("run"),
            homes: t.path().join("homes"),
            self_exe: PathBuf::from("tmgr"),
            quiet_ms: 1000,
            version: "test".into(),
            max_sessions: 4,
            relay: None,
            pin_check: None,
        };
        let chat_store = Arc::new(chat::Chat::open(&cfg.dir));
        let artifact_store = Arc::new(chat::artifacts::ArtifactStore::open(&cfg.dir).unwrap());
        let rt = Arc::new(Runner {
            chat: chat_store.clone(),
            artifacts: artifact_store,
            rename_lock: Mutex::new(()),
            switch_lock: Mutex::new(HashSet::new()),
            switch_relay: Mutex::new(()),
            cfg,
            secret: String::new(),
            started: Instant::now(),
            sessions: Mutex::new(HashMap::new()),
            hub: Arc::new(Hub::default()),
            create_lock: Mutex::new(()),
            key_lock: Mutex::new(()),
            external_lock: Mutex::new(()),
            layout_lock: Mutex::new(()),
            stop: AtomicBool::new(false),
            stop_audit: Mutex::new(None),
            conns: Arc::new(AtomicUsize::new(0)),
            pending: Arc::new(AtomicUsize::new(0)),
            lifecycle_workers: Arc::new(AtomicUsize::new(0)),
            rejects: Mutex::new(Rejects::default()),
            client_config_dirs: Mutex::new(Vec::new()),
            config_dir_warned: AtomicBool::new(false),
            next_conn: AtomicU64::new(1),
            autopilot: autopilot::Host::default(),
            clock: Mutex::new(humantime::Clock::new(0)),
            mgr: Arc::new(crate::manager::State::new(Box::new(chat_store))),
            spawn_gate: spawnauth::SpawnGate::default(),
            permit_relay: permitrelay::PermitRelay::default(),
            poll_relay: pollrelay::PollRelay::default(),
            dialog_relay: dialogrelay::DialogRelay::default(),
            capture_fast_until: Mutex::new(None),
            dialog_seen: Mutex::new(HashMap::new()),
        });
        let meta: Meta = serde_json::from_value(serde_json::json!({
            "id": "s_midframe01", "name": "agy", "argv": ["agy"], "cwd": t.path(),
            "profile": "agy", "created_ms": 0, "cols": 80, "rows": 24,
            "shim_pid": 1, "child_pid": 2,
        }))
        .unwrap();
        let sdir = t.path().join("s_midframe01");
        fs::create_dir_all(&sdir).unwrap();
        let s = rt.new_session(meta, None, &sdir);
        lock(&rt.sessions).insert(s.id.clone(), s.clone());

        // Start a split redraw: cursor hidden, only half drawn.
        s.feed(b"\x1b[?25l\x1b[Hhalf-drawn", true);

        let (mut client_sock, server_sock) = UnixStream::pair().unwrap();
        client_sock
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let conn = Arc::new(Conn {
            id: 1,
            client: "cli".into(),
            peer_pid: None,
            w: Mutex::new(server_sock),
            watched: Mutex::new(vec![s.id.clone()]),
            scroll: Mutex::new(HashMap::new()),
            sizes: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
            attached: AtomicBool::new(true),
            pending_rx: Mutex::new(None),
            chat_rx: Mutex::new(None),
            chat_subscribed: AtomicBool::new(false),
            shell_origins: Mutex::new(HashMap::new()),
        });
        let (ev_tx, ev_rx) = mpsc::channel();
        let rt_p = rt.clone();
        let conn_p = conn.clone();
        let handle = thread::spawn(move || rt_p.pusher(&conn_p, ev_rx));

        // Wake the pusher immediately while the frame is still mid-redraw.
        ev_tx.send(serde_json::json!({"wake": 1})).unwrap();
        let wake = tmgr_ipc::frame::read_frame(&mut client_sock)
            .unwrap()
            .unwrap();
        assert!(matches!(wake, Frame::Json(ref v) if v["type"] == "event" && v["wake"] == 1));
        // While cursor stays hidden (< HIDE_CURSOR_MAX_HOLD), no screen or initial session event is pushed.
        assert!(
            tmgr_ipc::frame::read_frame(&mut client_sock).is_err(),
            "mid-frame snapshot must be deferred while cursor is hidden"
        );

        // Now finish the frame; pusher should wake within MID_FRAME_POLL and push once.
        s.feed(b"\x1b[Hcomplete-frame\x1b[?25h", true);
        client_sock
            .set_read_timeout(Some(Duration::from_millis(200)))
            .unwrap();

        let mut events = 0usize;
        let mut screens = Vec::new();
        let deadline = Instant::now() + Duration::from_millis(200);
        while Instant::now() < deadline && screens.is_empty() {
            match tmgr_ipc::frame::read_frame(&mut client_sock) {
                Ok(Some(Frame::Json(v))) => match v.get("type").and_then(Value::as_str) {
                    Some("event") => events += 1,
                    Some("screen") => screens.push(v),
                    _ => {}
                },
                _ => break,
            }
        }
        // Keep reading through a quiet window (> PUSH_INTERVAL) to catch any duplicate event/screen.
        client_sock
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        while let Ok(Some(Frame::Json(v))) = tmgr_ipc::frame::read_frame(&mut client_sock) {
            match v.get("type").and_then(Value::as_str) {
                Some("event") => events += 1,
                Some("screen") => screens.push(v),
                _ => {}
            }
        }
        conn.closed.store(true, Ordering::SeqCst);
        handle.join().unwrap();

        assert_eq!(events, 1, "initial event must be sent exactly once");
        assert_eq!(screens.len(), 1, "must push only the completed frame");
        let rendered = screens[0].to_string();
        assert!(rendered.contains("complete-frame"), "{rendered}");
        assert!(!rendered.contains("half-drawn"), "{rendered}");
    }

    fn env_lock() -> std::sync::MutexGuard<'static, ()> {
        static L: Mutex<()> = Mutex::new(());
        lock(&L)
    }

    fn shell_runner(t: &Path, max_sessions: usize) -> Arc<Runner> {
        let cfg = RunnerConfig {
            dir: t.join("run"),
            homes: t.join("homes"),
            self_exe: PathBuf::from("tmgr"),
            quiet_ms: 1000,
            version: "test".into(),
            max_sessions,
            relay: None,
            pin_check: None,
        };
        let chat_store = Arc::new(chat::Chat::open(&cfg.dir));
        let artifact_store = Arc::new(chat::artifacts::ArtifactStore::open(&cfg.dir).unwrap());
        Arc::new(Runner {
            chat: chat_store.clone(),
            artifacts: artifact_store,
            rename_lock: Mutex::new(()),
            switch_lock: Mutex::new(HashSet::new()),
            switch_relay: Mutex::new(()),
            cfg,
            secret: String::new(),
            started: Instant::now(),
            sessions: Mutex::new(HashMap::new()),
            hub: Arc::new(Hub::default()),
            create_lock: Mutex::new(()),
            key_lock: Mutex::new(()),
            external_lock: Mutex::new(()),
            layout_lock: Mutex::new(()),
            stop: AtomicBool::new(false),
            stop_audit: Mutex::new(None),
            conns: Arc::new(AtomicUsize::new(0)),
            pending: Arc::new(AtomicUsize::new(0)),
            lifecycle_workers: Arc::new(AtomicUsize::new(0)),
            rejects: Mutex::new(Rejects::default()),
            client_config_dirs: Mutex::new(Vec::new()),
            config_dir_warned: AtomicBool::new(false),
            next_conn: AtomicU64::new(1),
            autopilot: autopilot::Host::default(),
            clock: Mutex::new(humantime::Clock::new(0)),
            mgr: Arc::new(crate::manager::State::new(Box::new(chat_store))),
            spawn_gate: spawnauth::SpawnGate::default(),
            permit_relay: permitrelay::PermitRelay::default(),
            poll_relay: pollrelay::PollRelay::default(),
            dialog_relay: dialogrelay::DialogRelay::default(),
            capture_fast_until: Mutex::new(None),
            dialog_seen: Mutex::new(HashMap::new()),
        })
    }

    fn add_session(
        rt: &Arc<Runner>,
        t: &Path,
        id: &str,
        shell: bool,
        origin: Option<&str>,
    ) -> (Arc<Session>, mpsc::Receiver<Frame>) {
        let mut meta: Meta = serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "argv": ["sh"], "cwd": t, "profile": null,
            "created_ms": 0, "cols": 80, "rows": 24, "shim_pid": 1, "child_pid": 2,
        }))
        .unwrap();
        if shell {
            meta.kind = Some(SessionKind::Shell);
            meta.shell_nonce = Some("n0nce".into());
        }
        meta.origin = origin.map(|l| Origin {
            link: l.into(),
            generation: 1,
        });
        let sdir = t.join(id);
        fs::create_dir_all(&sdir).unwrap();
        let s = rt.new_session(meta, None, &sdir);
        let (tx, rx) = mpsc::sync_channel::<Frame>(SHIM_QUEUE);
        *lock(&s.shim) = Some(ShimLink {
            tx,
            queued_bytes: Arc::new(AtomicUsize::new(0)),
            queued_frames: Arc::new(AtomicUsize::new(0)),
            credit: None,
        });
        lock(&rt.sessions).insert(id.to_string(), s.clone());
        (s, rx)
    }

    fn test_conn(client: &str, watched: &[&str]) -> Arc<Conn> {
        let (_c, server_sock) = UnixStream::pair().unwrap();
        Arc::new(Conn {
            id: 1,
            client: client.into(),
            peer_pid: None,
            w: Mutex::new(server_sock),
            watched: Mutex::new(watched.iter().map(|w| w.to_string()).collect()),
            scroll: Mutex::new(HashMap::new()),
            sizes: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
            attached: AtomicBool::new(false),
            pending_rx: Mutex::new(None),
            chat_rx: Mutex::new(None),
            chat_subscribed: AtomicBool::new(false),
            shell_origins: Mutex::new(HashMap::new()),
        })
    }

    fn call(rt: &Arc<Runner>, conn: &Arc<Conn>, m: &str, p: Value) -> Result<Value, ApiErr> {
        rt.dispatch(
            conn,
            &Request {
                id: 1,
                method: m.into(),
                params: p,
            },
        )
    }

    fn code(r: Result<Value, ApiErr>) -> ErrorCode {
        r.unwrap_err().code
    }

    #[test]
    fn the_shell_client_gate_follows_the_contract() {
        let o = |l: &str| Origin {
            link: l.into(),
            generation: 1,
        };
        let ok = |c, owner: Option<&Origin>, given: Option<&Origin>, trusted| {
            shell::shell_client_ok(c, owner, given, |_| trusted)
        };
        assert!(ok("cli", None, None, false));
        assert!(ok("desktop", None, None, false));
        assert!(!ok("hook", None, None, true));
        assert!(!ok("worker", Some(&o("a")), None, true));
        assert!(!ok("worker", None, Some(&o("a")), true));
        assert!(!ok("worker", Some(&o("a")), Some(&o("b")), true));
        assert!(!ok("worker", Some(&o("a")), Some(&o("a")), false));
        assert!(ok("worker", Some(&o("a")), Some(&o("a")), true));
        let newer = Origin {
            link: "a".into(),
            generation: 2,
        };
        assert!(!ok("worker", Some(&o("a")), Some(&newer), true));
        assert!(!ok("worker", Some(&newer), Some(&o("a")), true));
    }

    fn exit_state() -> State {
        State {
            kind: StateKind::Exited,
            since_ms: 0,
            detail: None,
            exit_code: None,
        }
    }

    fn die_on(s: &Arc<Session>, rx: mpsc::Receiver<Frame>, sigs: &'static [i32]) {
        let s = s.clone();
        thread::spawn(move || {
            while let Ok(Frame::Json(v)) = rx.recv() {
                if let Ok(ToShim::Signal { sig, .. }) = serde_json::from_value::<ToShim>(v) {
                    if sigs.contains(&sig) {
                        lock(&s.inner).fixed = Some(exit_state());
                        return;
                    }
                }
            }
        });
    }

    #[test]
    fn shell_revoke_hups_then_kills_and_names_the_survivors() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        let (a, rx_a) = add_session(&rt, t.path(), "s_shell22222", true, Some("link"));
        let (b, rx_b) = add_session(&rt, t.path(), "s_shell33333", true, Some("link"));
        let (_c, _rx_c) = add_session(&rt, t.path(), "s_shell44444", true, Some("link"));
        let (_d, rx_d) = add_session(&rt, t.path(), "s_shell55555", true, Some("other"));
        die_on(&a, rx_a, &[libc::SIGHUP]);
        die_on(&b, rx_b, &[libc::SIGKILL]);
        let started = Instant::now();
        let v = call(
            &rt,
            &test_conn("cli", &[]),
            "shell.revoke",
            serde_json::json!({"link": "link"}),
        )
        .unwrap();
        assert_eq!(v["hupped"], 3);
        assert_eq!(v["killed"], 1);
        assert_eq!(v["surviving"], serde_json::json!(["s_shell44444"]));
        assert!(started.elapsed() >= shell::SHELL_REVOKE_GRACE);
        assert!(rx_d.try_recv().is_err());
    }

    #[test]
    fn shell_revoke_with_nothing_to_close_replies_zeroes() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        add_session(&rt, t.path(), "s_shell22222", true, Some("other"));
        let v = call(
            &rt,
            &test_conn("cli", &[]),
            "shell.revoke",
            serde_json::json!({"link": "link"}),
        )
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"hupped": 0, "killed": 0, "surviving": []})
        );
    }

    #[test]
    fn workers_and_hooks_do_not_see_shells_in_the_list() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        add_session(&rt, t.path(), "s_agent22222", false, None);
        add_session(&rt, t.path(), "s_shell22222", true, None);
        let ids = |client: &str| {
            let v = call(&rt, &test_conn(client, &[]), "sessions.list", Value::Null).unwrap();
            v.as_array()
                .unwrap()
                .iter()
                .map(|s| s["id"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids("cli").len(), 2);
        assert_eq!(ids("desktop").len(), 2);
        assert_eq!(ids("worker"), ["s_agent22222"]);
        assert_eq!(ids("hook"), ["s_agent22222"]);
        let v = call(&rt, &test_conn("cli", &[]), "sessions.list", Value::Null).unwrap();
        let shell = v
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == "s_shell22222")
            .unwrap();
        assert_eq!(shell["kind"], "shell");
    }

    #[test]
    fn shell_methods_refuse_workers_and_hooks() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        add_session(&rt, t.path(), "s_shell22222", true, Some("link"));
        for client in ["worker", "hook"] {
            let c = test_conn(client, &[]);
            let sid = serde_json::json!({"id": "s_shell22222", "session": "s_shell22222"});
            for m in [
                "sessions.kill",
                "sessions.remove",
                "sessions.text",
                "sessions.rename",
                "sessions.send",
            ] {
                let mut p = sid.clone();
                p["name"] = "x".into();
                p["text"] = "x".into();
                assert_eq!(
                    code(call(&rt, &c, m, p)),
                    ErrorCode::Forbidden,
                    "{client} {m}"
                );
            }
            let attach = serde_json::json!({"sessions": ["s_shell22222"]});
            assert_eq!(
                code(call(&rt, &c, "attach.open", attach)),
                ErrorCode::Forbidden
            );
            assert_eq!(
                code(call(
                    &rt,
                    &c,
                    "shell.create",
                    serde_json::json!({"cwd": t.path(), "cols": 80, "rows": 24})
                )),
                ErrorCode::Forbidden
            );
            assert_eq!(
                code(call(&rt, &c, "shell.history", serde_json::json!({}))),
                ErrorCode::Forbidden
            );
        }
        let c = test_conn("desktop", &[]);
        assert_eq!(
            code(call(
                &rt,
                &c,
                "shell.revoke",
                serde_json::json!({"link": "link"})
            )),
            ErrorCode::Forbidden
        );
    }

    #[test]
    fn sessions_send_to_a_shell_is_forbidden_even_for_the_cli() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        add_session(&rt, t.path(), "s_shell22222", true, None);
        let c = test_conn("cli", &[]);
        assert_eq!(
            code(call(
                &rt,
                &c,
                "sessions.send",
                serde_json::json!({"id": "s_shell22222", "text": "ls"})
            )),
            ErrorCode::Forbidden
        );
    }

    #[test]
    fn shell_input_needs_a_watch_and_the_gate_but_agent_input_is_unchanged() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        let (_s, _rx) = add_session(&rt, t.path(), "s_shell22222", true, Some("link"));
        add_session(&rt, t.path(), "s_agent22222", false, None);
        assert!(!rt.client_input(&test_conn("cli", &[]), "s_shell22222", b"x"));
        assert!(rt.client_input(&test_conn("cli", &["s_shell22222"]), "s_shell22222", b"x"));
        assert!(!rt.client_input(&test_conn("hook", &["s_shell22222"]), "s_shell22222", b"x"));
        assert!(!rt.client_input(
            &test_conn("worker", &["s_shell22222"]),
            "s_shell22222",
            b"x"
        ));
        assert!(rt.client_input(&test_conn("hook", &[]), "s_agent22222", b"x"));
    }

    fn write_link_store(dir: &Path, allow_shell: bool) {
        write_link_store_at(dir, allow_shell, 1);
    }

    fn write_link_store_at(dir: &Path, allow_shell: bool, generation: u64) {
        let path = dir.join("tmgr/links.toml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = format!(
            "generation_seq = 9\n\n[generations]\nlink = {generation}\n\n[leaders.link]\nkey = \"AAAA\"\nfingerprint = \"SHA256:x\"\nadded = \"2026-10-13T00:00:00Z\"\nenrollment = \"ab\"\n\n[leaders.link.scope]\nrepos = []\nagents = []\nmodels = []\nmax = 1\nallow_shell = {allow_shell}\n"
        );
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }

    #[test]
    fn a_worker_watching_a_shell_without_a_recorded_origin_is_refused() {
        let _env = env_lock();
        let t = tempfile::tempdir().unwrap();
        std::env::set_var("XDG_CONFIG_HOME", t.path());
        write_link_store(t.path(), true);
        let rt = shell_runner(t.path(), 4);
        let (_s, _rx) = add_session(&rt, t.path(), "s_shell33333", true, Some("link"));
        let worker = test_conn("worker", &["s_shell33333"]);
        assert!(!rt.watch_still_allowed(&worker, "s_shell33333"));
        let hook = test_conn("hook", &["s_shell33333"]);
        assert!(!rt.watch_still_allowed(&hook, "s_shell33333"));
        let desktop = test_conn("desktop", &["s_shell33333"]);
        assert!(rt.watch_still_allowed(&desktop, "s_shell33333"));
    }

    #[test]
    fn a_worker_attached_to_its_shell_loses_output_and_scroll_when_trust_is_revoked() {
        let _env = env_lock();
        let t = tempfile::tempdir().unwrap();
        std::env::set_var("XDG_CONFIG_HOME", t.path());
        write_link_store(t.path(), true);
        let rt = shell_runner(t.path(), 4);
        let (s, _rx) = add_session(&rt, t.path(), "s_shell22222", true, Some("link"));
        let conn = test_conn("worker", &["s_shell22222"]);
        lock(&conn.shell_origins).insert(
            "s_shell22222".into(),
            Origin {
                link: "link".into(),
                generation: 1,
            },
        );
        assert!(rt.watch_still_allowed(&conn, "s_shell22222"));
        let cli = test_conn("cli", &["s_shell22222"]);
        assert!(rt.watch_still_allowed(&cli, "s_shell22222"));

        let (mut client_sock, server_sock) = UnixStream::pair().unwrap();
        client_sock
            .set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        *lock(&conn.w) = server_sock;
        let (ev_tx, ev_rx) = mpsc::channel();
        let (rt_p, conn_p) = (rt.clone(), conn.clone());
        let handle = thread::spawn(move || rt_p.pusher(&conn_p, ev_rx));
        s.feed(b"secret output", true);
        ev_tx.send(serde_json::json!({"wake": 1})).unwrap();
        let mut got_screen = false;
        while let Ok(Some(f)) = tmgr_ipc::frame::read_frame(&mut client_sock) {
            if matches!(&f, Frame::Json(v) if v["type"] == "screen") {
                got_screen = true;
                break;
            }
        }
        assert!(got_screen);

        write_link_store(t.path(), false);
        assert!(!rt.watch_still_allowed(&conn, "s_shell22222"));
        assert!(rt.watch_still_allowed(&cli, "s_shell22222"));
        s.feed(b" more secret", true);
        ev_tx.send(serde_json::json!({"wake": 2})).unwrap();
        let mut closed = false;
        let mut leaked = false;
        while let Ok(Some(f)) = tmgr_ipc::frame::read_frame(&mut client_sock) {
            if let Frame::Json(v) = &f {
                if v["type"] == "closed" && v["reason"] == "forbidden" {
                    closed = true;
                    break;
                }
                if v["type"] == "screen" || v["type"] == "shell_state" {
                    leaked = true;
                }
            }
        }
        assert!(closed && !leaked);
        handle.join().unwrap();
        std::env::remove_var("XDG_CONFIG_HOME");
    }

    fn suggest_of(text: &str) -> tmgr_ipc::api::ShellSuggest {
        tmgr_ipc::api::ShellSuggest {
            line: "git ch".into(),
            completion: text.into(),
            source: tmgr_ipc::api::SuggestSource::History,
            row: 0,
            col: 6,
        }
    }

    fn pushed_suggest(sock: &mut UnixStream) -> Vec<Option<String>> {
        sock.set_nonblocking(true).unwrap();
        let mut out = Vec::new();
        while let Ok(Some(Frame::Json(v))) = tmgr_ipc::frame::read_frame(sock) {
            if v["type"] == "shell_state" {
                out.push(v["suggest"]["completion"].as_str().map(str::to_string));
            }
        }
        out
    }

    fn wired(client: &str, id: &str, with_origin: bool) -> (Arc<Conn>, UnixStream) {
        let conn = test_conn(client, &[id]);
        let (peer, server_sock) = UnixStream::pair().unwrap();
        *lock(&conn.w) = server_sock;
        if with_origin {
            lock(&conn.shell_origins).insert(
                id.into(),
                Origin {
                    link: "link".into(),
                    generation: 1,
                },
            );
        }
        (conn, peer)
    }

    fn set_suggest(s: &Session, text: Option<&str>) {
        lock(&s.inner).shell.as_mut().unwrap().suggest = text.map(suggest_of);
        s.version.fetch_add(1, Ordering::SeqCst);
    }

    fn suggest_session(rt: &Arc<Runner>, t: &Path, id: &str) -> Arc<Session> {
        let (s, _rx) = add_session(rt, t, id, true, None);
        s.feed(
            b"\x1b]133;A;tmgr=n0nce;cwd=%2Ftmp\x07$ \x1b]133;B;tmgr=n0nce\x07",
            true,
        );
        s
    }

    fn current_suggest(s: &Session) -> Option<(String, String)> {
        lock(&s.inner)
            .shell
            .as_ref()
            .unwrap()
            .suggest
            .as_ref()
            .map(|g| (g.line.clone(), g.completion.clone()))
    }

    fn wait_until(what: &str, f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !f() {
            assert!(Instant::now() < end, "timed out: {what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_blocked_suggestion_source_never_stalls_feed_and_stale_results_are_discarded() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        let s = suggest_session(&rt, t.path(), "s_shell66666");
        let (release, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let entered = Arc::new(AtomicUsize::new(0));
        let seen = entered.clone();
        s.suggest_slot.set_source(Arc::new(move |line, _, _| {
            seen.fetch_add(1, Ordering::SeqCst);
            let _ = lock(&gate).recv();
            Some(crate::suggest::Suggestion {
                completion: format!("<{line}>"),
                source: tmgr_ipc::api::SuggestSource::History,
            })
        }));

        let started = Instant::now();
        s.feed(b"git st", true);
        assert!(started.elapsed() < Duration::from_millis(500));
        wait_until("first computation starts", || {
            entered.load(Ordering::SeqCst) == 1
        });

        let started = Instant::now();
        s.feed(b"a", true);
        s.feed(b"t", true);
        assert!(started.elapsed() < Duration::from_millis(500));
        assert_eq!(current_suggest(&s), None);

        release.send(()).unwrap();
        wait_until("latest job starts", || entered.load(Ordering::SeqCst) == 2);
        assert_eq!(current_suggest(&s), None);

        release.send(()).unwrap();
        wait_until("latest result stored", || current_suggest(&s).is_some());
        assert_eq!(
            current_suggest(&s),
            Some(("git stat".into(), "<git stat>".into()))
        );
        assert_eq!(entered.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn suggestions_reach_only_local_clients_and_link_workers_attached_to_a_shell() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        let (s, _rx) = add_session(&rt, t.path(), "s_shell44444", true, Some("link"));
        set_suggest(&s, Some("eckout"));
        let mut seen = Vec::new();
        for (client, origin) in [
            ("cli", false),
            ("desktop", false),
            ("worker", true),
            ("worker", false),
            ("hook", false),
        ] {
            let (conn, mut peer) = wired(client, "s_shell44444", origin);
            rt.aux_push(&conn, &s, &mut HashMap::new()).unwrap();
            drop(conn);
            seen.push(pushed_suggest(&mut peer));
        }
        let some = Some("eckout".to_string());
        assert_eq!(seen[0], vec![some.clone()]);
        assert_eq!(seen[1], vec![some.clone()]);
        assert_eq!(seen[2], vec![some]);
        assert_eq!(seen[3], vec![None]);
        assert_eq!(seen[4], vec![None]);
    }

    #[test]
    fn a_changed_suggestion_skips_the_aux_throttle_but_other_changes_do_not() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        let (s, _rx) = add_session(&rt, t.path(), "s_shell55555", true, None);
        let (conn, mut peer) = wired("desktop", "s_shell55555", false);
        let mut aux = HashMap::new();
        rt.aux_push(&conn, &s, &mut aux).unwrap();
        assert_eq!(pushed_suggest(&mut peer), vec![None]);

        set_suggest(&s, Some("eckout"));
        rt.aux_push(&conn, &s, &mut aux).unwrap();
        assert!(pushed_suggest(&mut peer).is_empty());

        thread::sleep(Duration::from_millis(35));
        rt.aux_push(&conn, &s, &mut aux).unwrap();
        assert_eq!(pushed_suggest(&mut peer), vec![Some("eckout".to_string())]);

        lock(&s.inner).shell.as_mut().unwrap().tracker.cwd = Some("/elsewhere".into());
        s.version.fetch_add(1, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(35));
        rt.aux_push(&conn, &s, &mut aux).unwrap();
        assert!(pushed_suggest(&mut peer).is_empty());

        set_suggest(&s, None);
        thread::sleep(Duration::from_millis(35));
        rt.aux_push(&conn, &s, &mut aux).unwrap();
        assert_eq!(pushed_suggest(&mut peer), vec![None]);
    }

    #[test]
    fn a_generation_bump_with_allow_shell_still_on_ends_the_shell_for_the_old_owner() {
        let _env = env_lock();
        let t = tempfile::tempdir().unwrap();
        std::env::set_var("XDG_CONFIG_HOME", t.path());
        write_link_store_at(t.path(), true, 2);
        let rt = shell_runner(t.path(), 4);
        let (s, _rx) = add_session(&rt, t.path(), "s_shell22222", true, Some("link"));
        let conn = test_conn("worker", &["s_shell22222"]);
        let origin = |generation| Origin {
            link: "link".into(),
            generation,
        };
        assert!(!rt.shell_allowed(&conn, &s, Some(&origin(2))));
        assert!(!rt.shell_allowed(&conn, &s, Some(&origin(1))));
        lock(&conn.shell_origins).insert("s_shell22222".into(), origin(2));
        assert!(!rt.watch_still_allowed(&conn, "s_shell22222"));
        write_link_store_at(t.path(), true, 1);
        lock(&conn.shell_origins).insert("s_shell22222".into(), origin(1));
        assert!(rt.watch_still_allowed(&conn, "s_shell22222"));
        write_link_store_at(t.path(), true, 3);
        assert!(!rt.watch_still_allowed(&conn, "s_shell22222"));
        std::env::remove_var("XDG_CONFIG_HOME");
    }

    #[test]
    fn killing_a_shell_defaults_to_hup_and_an_agent_still_needs_a_signal() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        let (_s, rx) = add_session(&rt, t.path(), "s_shell22222", true, None);
        add_session(&rt, t.path(), "s_agent22222", false, None);
        let c = test_conn("cli", &[]);
        call(
            &rt,
            &c,
            "sessions.kill",
            serde_json::json!({"id": "s_shell22222"}),
        )
        .unwrap();
        let Frame::Json(v) = rx.try_recv().unwrap() else {
            panic!("not json")
        };
        match serde_json::from_value::<ToShim>(v).unwrap() {
            ToShim::Signal { sig, .. } => assert_eq!(sig, libc::SIGHUP),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            code(call(
                &rt,
                &c,
                "sessions.kill",
                serde_json::json!({"id": "s_agent22222"})
            )),
            ErrorCode::InvalidParams
        );
    }

    #[test]
    fn shells_have_their_own_cap_and_do_not_use_the_agent_one() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 2);
        for n in 0..limits::MAX_SHELLS {
            add_session(
                &rt,
                t.path(),
                &format!(
                    "s_shell{}",
                    char::from(b"abcdefghijklmnopqrstuvwxyz234567"[n])
                        .to_string()
                        .repeat(5)
                ),
                true,
                None,
            );
        }
        let work = tempfile::tempdir().unwrap();
        let c = test_conn("cli", &[]);
        let create = serde_json::json!({"cwd": work.path(), "cols": 80, "rows": 24});
        assert_eq!(
            code(call(&rt, &c, "shell.create", create)),
            ErrorCode::Limit
        );
        let req = CreateReq {
            argv: vec!["/bin/sh".into()],
            cwd: work.path().display().to_string(),
            name: None,
            profile: None,
            cols: 80,
            rows: 24,
            env_pass: Vec::new(),
            task: None,
        };
        if let Err(e) = rt.create(req) {
            assert_ne!(e.code, ErrorCode::Limit);
            assert_ne!(e.msg, "too many active sessions (limit 2)");
        }
        lock(&rt.sessions).retain(|_, s| s.is_shell());
        for n in 0..2 {
            add_session(
                &rt,
                t.path(),
                &format!(
                    "s_agent{}",
                    char::from(b"abcdefghijklmnopqrstuvwxyz234567"[n])
                        .to_string()
                        .repeat(5)
                ),
                false,
                None,
            );
        }
        let req = CreateReq {
            argv: vec!["/bin/sh".into()],
            cwd: work.path().display().to_string(),
            name: None,
            profile: None,
            cols: 80,
            rows: 24,
            env_pass: Vec::new(),
            task: None,
        };
        let err = rt.create(req).unwrap_err();
        assert_eq!(err.code, ErrorCode::Limit);
        assert_eq!(err.msg, "too many active sessions (limit 2)");
    }

    #[test]
    fn exited_sessions_do_not_count_toward_max_sessions() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 2);
        let work = tempfile::tempdir().unwrap();
        let make_req = || CreateReq {
            argv: vec!["/bin/sh".into()],
            cwd: work.path().display().to_string(),
            name: None,
            profile: None,
            cols: 80,
            rows: 24,
            env_pass: Vec::new(),
            task: None,
        };

        for n in 0..5 {
            let id = format!(
                "s_exit{}",
                char::from(b"abcdefghijklmnopqrstuvwxyz234567"[n])
                    .to_string()
                    .repeat(6)
            );
            let (s, _rx) = add_session(&rt, t.path(), &id, false, None);
            lock(&s.inner).fixed = Some(exit_state());
        }

        if let Err(e) = rt.create(make_req()) {
            assert_ne!(e.code, ErrorCode::Limit);
        }
        lock(&rt.sessions).retain(|_, s| s.is_exited());

        let extra = RunExtra::default();
        if let Err(e) = rt.create_with(
            make_req(),
            (None, None, None),
            (None, &extra),
            Some("s_exitaaaaaa"),
        ) {
            assert_ne!(e.code, ErrorCode::Limit);
        }
        lock(&rt.sessions).retain(|_, s| s.is_exited());

        add_session(&rt, t.path(), "s_liveaaaaaa", false, None);
        if let Err(e) = rt.create(make_req()) {
            assert_ne!(e.code, ErrorCode::Limit);
        }
        lock(&rt.sessions).retain(|id, s| s.is_exited() || id == "s_liveaaaaaa");

        add_session(&rt, t.path(), "s_livebbbbbb", false, None);
        let err = rt.create(make_req()).unwrap_err();
        assert_eq!(err.code, ErrorCode::Limit);
        assert_eq!(err.msg, "too many active sessions (limit 2)");
    }

    #[test]
    fn shell_osc_marks_drive_history_state_and_program_status() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        let (s, _rx) = add_session(&rt, t.path(), "s_shell22222", true, None);
        s.feed(
            b"\x1b]133;A;tmgr=n0nce;cwd=%2Ftmp\x07$ \x1b]133;B;tmgr=n0nce\x07",
            true,
        );
        s.feed(
            b"\x1b]133;C;tmgr=n0nce;cmdline_url=echo%20hi\x07hi\r\n",
            true,
        );
        s.feed(b"\x1b]7501;state=working:app=npm\x07", true);
        let info = s.info();
        assert_eq!(
            info.shell
                .as_ref()
                .unwrap()
                .running
                .as_ref()
                .unwrap()
                .command,
            "echo hi"
        );
        assert_eq!(info.program_status.as_ref().unwrap().len(), 1);
        s.feed(
            b"\x1b]133;D;0;tmgr=n0nce\x07\x1b]133;A;tmgr=n0nce\x07",
            true,
        );
        let info = s.info();
        assert_eq!(
            info.shell.as_ref().unwrap().last.as_ref().unwrap().exit,
            Some(0)
        );
        assert!(info.program_status.is_none());
        let hist = s.history.query(None, None, None, None, None);
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].command, "echo hi");
        s.feed(b"\x1b]133;C;tmgr=forged;cmdline_url=rm\x07", true);
        assert_eq!(s.history.query(None, None, None, None, None).len(), 1);
    }

    #[test]
    fn a_blocked_program_record_blocks_the_shell_until_it_clears() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        let (s, _rx) = add_session(&rt, t.path(), "s_shell22222", true, None);
        s.feed(b"\x1b]133;A;tmgr=n0nce\x07", true);
        s.feed(b"\x1b]7501;state=blocked:kind=permission\x07", true);
        assert_eq!(s.state().kind, StateKind::Blocked);
        s.feed(b"\x1b]7501;state=working\x07", true);
        assert_ne!(s.state().kind, StateKind::Blocked);
        s.feed(b"\x1b]7501;state=blocked:kind=question\x07", true);
        assert_eq!(s.state().kind, StateKind::Blocked);
        s.feed(b"\x1b]133;A;tmgr=n0nce\x07", true);
        assert_ne!(s.state().kind, StateKind::Blocked);
    }

    #[test]
    fn process_exit_clears_working_and_blocked_program_records_and_bumps_the_version() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        let (s, _rx) = add_session(&rt, t.path(), "s_shell22222", true, None);
        s.feed(
            b"\x1b]7501;id=a:state=working\x07\x1b]7501;id=b:state=done\x07",
            true,
        );
        s.feed(b"\x1b]7501;id=c:state=blocked\x07", true);
        assert_eq!(s.info().program_status.unwrap().len(), 3);
        let before = s.version.load(Ordering::SeqCst);
        s.on_exited(&ExitInfo {
            code: Some(0),
            signal: None,
        });
        let left = s.info().program_status.unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id.as_deref(), Some("b"));
        assert!(s.version.load(Ordering::SeqCst) > before);
        assert_eq!(s.state().kind, StateKind::Exited);
    }

    #[test]
    fn an_owning_authorized_worker_reads_its_shell_text_but_never_an_agent_screen() {
        let _env = env_lock();
        let t = tempfile::tempdir().unwrap();
        std::env::set_var("XDG_CONFIG_HOME", t.path());
        write_link_store(t.path(), true);
        let rt = shell_runner(t.path(), 4);
        add_session(&rt, t.path(), "s_shell22222", true, Some("link"));
        add_session(&rt, t.path(), "s_other22222", true, Some("other"));
        add_session(&rt, t.path(), "s_agent22222", false, None);
        let c = test_conn("worker", &[]);
        let ask = |id: &str, link: &str| {
            call(
                &rt,
                &c,
                "sessions.text",
                serde_json::json!({"id": id, "origin": {"link": link, "generation": 1}}),
            )
        };
        assert!(ask("s_shell22222", "link").is_ok());
        assert_eq!(code(ask("s_shell22222", "other")), ErrorCode::Forbidden);
        assert_eq!(code(ask("s_other22222", "link")), ErrorCode::Forbidden);
        assert_eq!(code(ask("s_agent22222", "link")), ErrorCode::Forbidden);
        write_link_store(t.path(), false);
        assert_eq!(code(ask("s_shell22222", "link")), ErrorCode::Forbidden);
        std::env::remove_var("XDG_CONFIG_HOME");
    }

    #[test]
    fn shell_layout_roundtrips_and_survives_a_restart() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        let c = test_conn("desktop", &[]);
        let got = call(&rt, &c, "shell.layout.get", Value::Null).unwrap();
        assert_eq!(got, serde_json::json!({"layout": null}));
        let layout = serde_json::json!({"tabs": [{"id": "t1", "cwd": "/x", "name": "a", "splits": []}], "active": "t1"});
        call(
            &rt,
            &test_conn("cli", &[]),
            "shell.layout.set",
            serde_json::json!({"layout": layout}),
        )
        .unwrap();
        assert_eq!(
            call(&rt, &c, "shell.layout.get", Value::Null).unwrap()["layout"],
            layout
        );
        let rt2 = shell_runner(t.path(), 4);
        assert_eq!(
            call(&rt2, &c, "shell.layout.get", Value::Null).unwrap()["layout"],
            layout
        );
        let mode = std::os::unix::fs::PermissionsExt::mode(
            &fs::metadata(t.path().join("run").join("shell_layout.json"))
                .unwrap()
                .permissions(),
        );
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(
            call(&rt, &c, "layout.get", Value::Null).unwrap(),
            Value::Null
        );
    }

    #[test]
    fn shell_layout_rejects_oversize_and_non_objects() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        let c = test_conn("cli", &[]);
        let big = serde_json::json!({"layout": {"pad": "x".repeat(MAX_LAYOUT)}});
        assert_eq!(
            code(call(&rt, &c, "shell.layout.set", big)),
            ErrorCode::InvalidParams
        );
        for bad in [
            serde_json::json!({"layout": [1]}),
            serde_json::json!({"layout": "s"}),
            serde_json::json!({"layout": null}),
            serde_json::json!({}),
        ] {
            assert_eq!(
                code(call(&rt, &c, "shell.layout.set", bad)),
                ErrorCode::InvalidParams
            );
        }
        assert_eq!(
            call(&rt, &c, "shell.layout.get", Value::Null).unwrap()["layout"],
            Value::Null
        );
    }

    #[test]
    fn shell_layout_get_refuses_unsafe_or_corrupt_files() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        let c = test_conn("cli", &[]);
        let path = t.path().join("run").join("shell_layout.json");
        let target = t.path().join("target.json");
        fs::write(&target, b"{}").unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert_eq!(
            code(call(&rt, &c, "shell.layout.get", Value::Null)),
            ErrorCode::Internal
        );
        fs::remove_file(&path).unwrap();
        for bad in [
            b"[1]".to_vec(),
            b"{".to_vec(),
            format!("{{\"pad\":\"{}\"}}", "x".repeat(MAX_LAYOUT)).into_bytes(),
        ] {
            fs::write(&path, bad).unwrap();
            assert_eq!(
                code(call(&rt, &c, "shell.layout.get", Value::Null)),
                ErrorCode::Internal
            );
        }
        call(
            &rt,
            &c,
            "shell.layout.set",
            serde_json::json!({"layout": {"a": 1}}),
        )
        .unwrap();
        assert_eq!(
            call(&rt, &c, "shell.layout.get", Value::Null).unwrap()["layout"],
            serde_json::json!({"a": 1})
        );
    }

    #[test]
    fn shell_layout_refuses_workers_and_hooks() {
        let t = tempfile::tempdir().unwrap();
        let rt = shell_runner(t.path(), 4);
        for client in ["worker", "hook"] {
            let c = test_conn(client, &[]);
            assert_eq!(
                code(call(&rt, &c, "shell.layout.get", Value::Null)),
                ErrorCode::Forbidden
            );
            assert_eq!(
                code(call(
                    &rt,
                    &c,
                    "shell.layout.set",
                    serde_json::json!({"layout": {}})
                )),
                ErrorCode::Forbidden
            );
        }
    }

    fn drain_shim_inputs(rx: &mpsc::Receiver<Frame>) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while let Ok(frame) = rx.try_recv() {
            if let Frame::Bin(b) = frame {
                if b.tag == TAG_INPUT {
                    out.push(b.data);
                }
            }
        }
        out
    }

    fn mark_agent_foreground(s: &Session) {
        let pid = lock(&s.inner).meta.child_pid as i32;
        *lock(&s.fg) = Some((pid, Instant::now()));
    }

    #[test]
    fn agy_feedback_survey_settles_auto_skips_once_and_debounces_redraws() {
        let (_t, s, rx) = lone_session_for("agy", 80, 24);
        mark_agent_foreground(&s);
        let survey = b"Done.\r\n\r\nHow's the CLI experience so far? Help us improve:\r\n[1] Good  [2] Fine  [3] Bad  [0] Skip\r\n  ? for shortcuts";

        // While Working (before quiet_ms = 1000ms elapses), must not inject even after 520ms.
        s.feed(survey, true);
        assert!(drain_shim_inputs(&rx).is_empty());
        thread::sleep(Duration::from_millis(520));
        s.tick();
        assert!(drain_shim_inputs(&rx).is_empty());

        // Once quiet_ms elapses, Detector transitions to Waiting, first tick arms settle,
        // and once settled, tick() sends '0' once.
        thread::sleep(Duration::from_millis(550));
        mark_agent_foreground(&s);
        s.tick();
        assert!(drain_shim_inputs(&rx).is_empty());
        thread::sleep(Duration::from_millis(520));
        mark_agent_foreground(&s);
        s.tick();
        assert_eq!(drain_shim_inputs(&rx), vec![b"0".to_vec()]);

        // Blank-screen clear + redraw of the same survey never sends a second '0'.
        s.feed(b"\x1b[2J\x1b[H", true);
        s.feed(survey, true);
        thread::sleep(Duration::from_millis(1100));
        mark_agent_foreground(&s);
        s.tick();
        assert!(drain_shim_inputs(&rx).is_empty());
    }

    #[test]
    fn agy_feedback_survey_split_feed_followed_by_prose_or_prompt_never_injects() {
        let (_t, s, rx) = lone_session_for("agy", 80, 24);
        mark_agent_foreground(&s);

        // Chunk 1 ends right after the survey + footer; even after >500ms while Working, must not inject.
        s.feed(
            b"How's the CLI experience so far? Help us improve:\r\n[1] Good  [2] Fine  [3] Bad  [0] Skip\r\n  ? for shortcuts",
            true,
        );
        thread::sleep(Duration::from_millis(550));
        mark_agent_foreground(&s);
        s.tick();
        assert!(drain_shim_inputs(&rx).is_empty());

        // Chunk 2 arrives with the rest of the reply and the idle prompt.
        s.feed(b"\r\nThat prompt appears occasionally.\r\n> ", true);
        thread::sleep(Duration::from_millis(1100));
        mark_agent_foreground(&s);
        s.tick();
        assert!(drain_shim_inputs(&rx).is_empty());
    }

    #[test]
    fn agy_feedback_survey_skips_after_hidden_cursor_settles_on_tick() {
        let (_t, s, rx) = lone_session_for("agy", 80, 24);
        mark_agent_foreground(&s);
        // Hide cursor while drawing survey (mid-frame).
        s.feed(
            b"\x1b[?25lHow's the CLI experience so far? Help us improve:\r\n[1] Good  [2] Fine  [3] Bad  [0] Skip\r\n  ? for shortcuts",
            true,
        );
        assert!(drain_shim_inputs(&rx).is_empty());

        // Once hidden cursor ages out and Detector transitions to Waiting, first tick arms settle timer.
        thread::sleep(Duration::from_millis(1050));
        mark_agent_foreground(&s);
        s.tick();
        assert!(drain_shim_inputs(&rx).is_empty());

        // After settle window elapses, tick() auto-skips once.
        thread::sleep(Duration::from_millis(520));
        mark_agent_foreground(&s);
        s.tick();
        assert_eq!(drain_shim_inputs(&rx), vec![b"0".to_vec()]);

        // Further ticks do not re-send.
        mark_agent_foreground(&s);
        s.tick();
        assert!(drain_shim_inputs(&rx).is_empty());
    }

    #[test]
    fn agy_feedback_survey_fails_closed_when_foreground_unknown_or_non_agent() {
        let (_t, s, rx) = lone_session_for("agy", 80, 24);
        let survey = b"How's the CLI experience so far? Help us improve:\r\n[1] Good  [2] Fine  [3] Bad  [0] Skip\r\n  ? for shortcuts";

        // Unknown foreground (fg = None) must not send '0'.
        s.feed(survey, true);
        thread::sleep(Duration::from_millis(1050));
        s.tick();
        thread::sleep(Duration::from_millis(520));
        s.tick();
        assert!(drain_shim_inputs(&rx).is_empty());

        // Non-agent foreground process must not send '0'.
        let other_pid = lock(&s.inner).meta.child_pid as i32 + 999;
        *lock(&s.fg) = Some((other_pid, Instant::now()));
        s.tick();
        assert!(drain_shim_inputs(&rx).is_empty());
    }

    #[test]
    fn agy_feedback_survey_never_triggers_on_replay_scrolled_fence_non_agy_or_pending_submit() {
        let survey = b"How's the CLI experience so far? Help us improve:\r\n[1] Good  [2] Fine  [3] Bad  [0] Skip\r\n  ? for shortcuts";

        // Non-live replay must never inject input, even if followed by a live control sequence
        // and delayed ticks.
        let (_t1, s_replay, rx_replay) = lone_session_for("agy", 80, 24);
        mark_agent_foreground(&s_replay);
        s_replay.feed(survey, false);
        s_replay.feed(b"\x1b[?25h", true);
        thread::sleep(Duration::from_millis(1050));
        mark_agent_foreground(&s_replay);
        s_replay.tick();
        thread::sleep(Duration::from_millis(520));
        mark_agent_foreground(&s_replay);
        s_replay.tick();
        assert!(drain_shim_inputs(&rx_replay).is_empty());

        // Long fenced code block whose opening ``` scrolled far off-screen (>260 lines) must not trigger.
        let (_t2, s_code, rx_code) = lone_session_for("agy", 80, 24);
        mark_agent_foreground(&s_code);
        let mut long_fence = String::from("```text\r\n");
        for idx in 0..270 {
            long_fence.push_str(&format!("line {idx}\r\n"));
        }
        long_fence.push_str(
            "How's the CLI experience so far? Help us improve:\r\n[1] Good  [2] Fine  [3] Bad  [0] Skip\r\n  ? for shortcuts",
        );
        s_code.feed(long_fence.as_bytes(), true);
        thread::sleep(Duration::from_millis(1050));
        mark_agent_foreground(&s_code);
        s_code.tick();
        thread::sleep(Duration::from_millis(520));
        mark_agent_foreground(&s_code);
        s_code.tick();
        assert!(drain_shim_inputs(&rx_code).is_empty());

        // Non-agy profile (codex) must not trigger on agy survey text.
        let (_t3, s_codex, rx_codex) = lone_session_for("codex", 80, 24);
        mark_agent_foreground(&s_codex);
        s_codex.feed(survey, true);
        thread::sleep(Duration::from_millis(1050));
        mark_agent_foreground(&s_codex);
        s_codex.tick();
        thread::sleep(Duration::from_millis(520));
        mark_agent_foreground(&s_codex);
        s_codex.tick();
        assert!(drain_shim_inputs(&rx_codex).is_empty());

        // Pending chat submission must suppress auto-skip.
        let (_t4, s_busy, rx_busy) = lone_session_for("agy", 80, 24);
        mark_agent_foreground(&s_busy);
        lock(&s_busy.inner).submit_pending = Some(Instant::now());
        s_busy.feed(survey, true);
        thread::sleep(Duration::from_millis(1050));
        mark_agent_foreground(&s_busy);
        s_busy.tick();
        thread::sleep(Duration::from_millis(520));
        mark_agent_foreground(&s_busy);
        s_busy.tick();
        assert!(drain_shim_inputs(&rx_busy).is_empty());

        // Manual user input answering the survey—even while still Working before settling arms—
        // must permanently suppress auto-skip for that occurrence even before screen redraw.
        let (_t5, s_user, rx_user) = lone_session_for("agy", 80, 24);
        mark_agent_foreground(&s_user);
        s_user.feed(survey, true);
        assert!(s_user.input(b"1"));
        assert_eq!(drain_shim_inputs(&rx_user), vec![b"1".to_vec()]);
        thread::sleep(Duration::from_millis(1050));
        mark_agent_foreground(&s_user);
        s_user.tick();
        thread::sleep(Duration::from_millis(520));
        mark_agent_foreground(&s_user);
        s_user.tick();
        assert!(drain_shim_inputs(&rx_user).is_empty());

        // Manual user input during a split survey render (question arrived, user pressed '1',
        // then options/footer arrived) must suppress auto-skip for that occurrence.
        let (_t5b, s_split_user, rx_split_user) = lone_session_for("agy", 80, 24);
        mark_agent_foreground(&s_split_user);
        s_split_user.feed(
            b"How's the CLI experience so far? Help us improve:\r\n",
            true,
        );
        assert!(s_split_user.input(b"1"));
        assert_eq!(drain_shim_inputs(&rx_split_user), vec![b"1".to_vec()]);
        s_split_user.feed(
            b"[1] Good  [2] Fine  [3] Bad  [0] Skip\r\n  ? for shortcuts",
            true,
        );
        thread::sleep(Duration::from_millis(1050));
        mark_agent_foreground(&s_split_user);
        s_split_user.tick();
        thread::sleep(Duration::from_millis(520));
        mark_agent_foreground(&s_split_user);
        s_split_user.tick();
        assert!(drain_shim_inputs(&rx_split_user).is_empty());

        // Scrolled-off multiline composer draft (>24 rows above a pasted boxed survey) must not trigger.
        let (_t6, s_draft, rx_draft) = lone_session_for("agy", 80, 24);
        mark_agent_foreground(&s_draft);
        let mut long_draft = String::from("> multiline draft start\r\n");
        for idx in 0..30 {
            long_draft.push_str(&format!("draft body line {idx}\r\n"));
        }
        long_draft.push_str(
            "╭────────────────────────────────────────────────────╮\r\n│ How's the CLI experience so far? Help us improve:  │\r\n│ [1] Good  [2] Fine  [3] Bad  [0] Skip              │\r\n╰────────────────────────────────────────────────────╯\r\n  ? for shortcuts",
        );
        s_draft.feed(long_draft.as_bytes(), true);
        thread::sleep(Duration::from_millis(1050));
        mark_agent_foreground(&s_draft);
        s_draft.tick();
        thread::sleep(Duration::from_millis(520));
        mark_agent_foreground(&s_draft);
        s_draft.tick();
        assert!(drain_shim_inputs(&rx_draft).is_empty());
    }

    #[test]
    fn lifecycle_audit_timestamp_and_fields_format_cleanly() {
        assert_eq!(format_log_ts(1_797_671_728_000), "2026-12-19T09:15:28Z");
        assert_eq!(
            format_log_line(
                1_797_671_728_000,
                "stop requested actor=cli:self-update reason=self-update"
            ),
            "2026-12-19T09:15:28Z stop requested actor=cli:self-update reason=self-update"
        );
        assert_eq!(
            format_audit("cli:self-update", "self-update"),
            "actor=cli:self-update reason=self-update"
        );
        assert_eq!(
            format_audit("bad\n\u{202E}actor name", "   "),
            "actor=badactorname reason=unspecified"
        );
        assert_eq!(
            runner_stop_audit(
                CLIENT_DESKTOP,
                &tmgr_ipc::api::RunnerStopParams {
                    actor: Some("cli:self-update".into()),
                    reason: Some("self-update".into()),
                }
            ),
            ("desktop".to_owned(), "ipc-stop")
        );
        assert_eq!(
            runner_stop_audit(
                CLIENT_CLI,
                &tmgr_ipc::api::RunnerStopParams {
                    actor: Some("cli:self-update".into()),
                    reason: Some("self-update".into()),
                }
            ),
            ("cli:self-update".to_owned(), "self-update")
        );
        assert_eq!(
            remote_actor(Some(PermitSenderKind::Desktop), "dev_1234567890"),
            "desktop:dev_1234"
        );
        assert_eq!(
            remote_actor(Some(PermitSenderKind::Mobile), "mob-abcdef99"),
            "mobile:mob-abcd"
        );
        assert_eq!(remote_actor(None, ""), "remote");
        assert_eq!(exit_reason(Some(0), None), "exited(code=0)");
        assert_eq!(exit_reason(None, Some(15)), "exited(signal=15)");
        assert_eq!(exit_reason(None, None), "exited(unknown)");

        let empty: tmgr_ipc::api::RunnerStopParams =
            serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(empty.actor, None);
        assert_eq!(empty.reason, None);
        let full: tmgr_ipc::api::RunnerStopParams = serde_json::from_value(serde_json::json!({
            "actor": "cli:self-update",
            "reason": "self-update"
        }))
        .unwrap();
        assert_eq!(full.actor.as_deref(), Some("cli:self-update"));
        assert_eq!(full.reason.as_deref(), Some("self-update"));
    }
}
