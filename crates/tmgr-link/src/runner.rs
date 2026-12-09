use crate::paste;
use serde_json::Value;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use tmgr_ipc::api::{
    caps, limits, method, AttachParams, ErrorCode, ForkParams, IdParams, KillParams, Origin,
    OriginRevokeParams, RenameParams, RestoredRun, ResumeParams, RunCreateReq, SendParams,
    SessionInfo, ShellCreateParams, ShellRevokeParams,
};
use tmgr_ipc::frame::{read_frame, write_frame, write_json, BinFrame, Frame, TAG_INPUT};
use tmgr_ipc::proto::{valid_session_id, ClientMsg, Request, Resize, Scroll, ServerMsg};
use tmgr_ipc::{dirs, endpoint, secret, server};

pub const CLIENT_NAME: &str = "worker";
const IO_TIMEOUT: Duration = Duration::from_secs(15);
const ATTACH_QUEUE: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendError {
    Unavailable(String),
    NotFound,
    NotRunning,
    Busy,
    Refused { code: String, message: String },
    Protocol(String),
}

impl std::fmt::Display for BackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BackendError::Unavailable(why) => write!(f, "runner unavailable: {why}"),
            BackendError::NotFound => f.write_str("no such run"),
            BackendError::NotRunning => f.write_str("the run is not running"),
            BackendError::Busy => f.write_str("the agent is not reading its input"),
            BackendError::Refused { code, message } => {
                write!(f, "runner refused ({code}): {message}")
            }
            BackendError::Protocol(why) => write!(f, "runner protocol error: {why}"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShellRevoked {
    pub hupped: u32,
    pub killed: u32,
    pub surviving: Vec<String>,
    pub unconfirmed: bool,
}

pub fn runner_absent() -> bool {
    let Ok(dir) = dirs::runner_dir() else {
        return false;
    };
    match endpoint::Endpoint::load_runner(&dir) {
        Err(e) => e.kind() == io::ErrorKind::NotFound,
        Ok(ep) => matches!(
            endpoint::connect(&ep),
            Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused)
        ),
    }
}

fn unavailable(e: io::Error) -> BackendError {
    BackendError::Unavailable(tmgr_core::text::sanitize_line(&e.to_string()))
}

fn from_code(code: ErrorCode, message: String) -> BackendError {
    match code {
        ErrorCode::NotFound => BackendError::NotFound,
        ErrorCode::NotRunning => BackendError::NotRunning,
        ErrorCode::Busy => BackendError::Busy,
        other => BackendError::Refused {
            code: other.as_str().to_string(),
            message: tmgr_core::text::sanitize_line(&message),
        },
    }
}

pub enum AttachRecv {
    Msg(Box<ServerMsg>),
    Idle,
    Closed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OriginKilled {
    pub killed: u32,
    pub unconfirmed: Vec<String>,
}

pub trait AttachSession: Send {
    fn recv(&mut self, wait: Duration) -> AttachRecv;
    fn resize(&mut self, cols: u16, rows: u16) -> Result<(), BackendError>;
    fn scroll(&mut self, offset: u32) -> Result<(), BackendError>;
    fn input(&mut self, _bytes: &[u8]) -> Result<(), BackendError> {
        Err(shell_unsupported())
    }
    fn detach(&mut self);
}

fn shell_unsupported() -> BackendError {
    BackendError::Refused {
        code: "shell_unsupported".into(),
        message: "this runner has no shell support".into(),
    }
}

fn resume_unsupported() -> BackendError {
    BackendError::Refused {
        code: "unsupported".into(),
        message: "the tmgr runner on this machine is older than its tmgr; restart it (tmgr runner restart) to use this".into(),
    }
}

pub trait Backend: Send {
    fn set_deadline(&mut self, _deadline: Option<Instant>) {}
    fn reports_modes(&self) -> bool {
        false
    }
    fn list(&mut self) -> Result<Vec<SessionInfo>, BackendError>;
    fn create_run(&mut self, req: &RunCreateReq) -> Result<SessionInfo, BackendError>;
    fn kill(&mut self, id: &str, signal: &str) -> Result<(), BackendError>;
    fn send(&mut self, id: &str, text: &str) -> Result<(), BackendError>;
    fn remove(&mut self, id: &str) -> Result<(), BackendError>;
    fn rename(&mut self, id: &str, name: &str) -> Result<(), BackendError>;
    fn paste_image(
        &mut self,
        id: &str,
        image: &[u8],
        ext: &str,
        bracketed: bool,
    ) -> Result<(), BackendError>;
    fn origin_revoke(&mut self, link: &str, generation: u64) -> Result<OriginKilled, BackendError>;
    fn resume(
        &mut self,
        _id: &str,
        _origin: &Origin,
        _cols: u16,
        _rows: u16,
    ) -> Result<RestoredRun, BackendError> {
        Err(resume_unsupported())
    }
    fn fork(
        &mut self,
        _id: &str,
        _origin: &Origin,
        _name: Option<&str>,
        _cols: u16,
        _rows: u16,
    ) -> Result<RestoredRun, BackendError> {
        Err(resume_unsupported())
    }
    fn shell_supported(&self) -> bool {
        false
    }
    fn shell_revoke(&mut self, _link: &str) -> Result<ShellRevoked, BackendError> {
        Ok(ShellRevoked::default())
    }
    fn shell_create(&mut self, _req: &ShellCreateParams) -> Result<SessionInfo, BackendError> {
        Err(shell_unsupported())
    }
    fn shell_list(&mut self, _origin: &Origin) -> Result<Vec<SessionInfo>, BackendError> {
        Err(shell_unsupported())
    }
    fn shell_kill(
        &mut self,
        _id: &str,
        _signal: &str,
        _origin: &Origin,
    ) -> Result<(), BackendError> {
        Err(shell_unsupported())
    }
    fn shell_attach(
        &mut self,
        _id: &str,
        _size: Option<(u16, u16)>,
        _origin: &Origin,
    ) -> Result<Box<dyn AttachSession>, BackendError> {
        Err(shell_unsupported())
    }
    fn attach(
        &mut self,
        id: &str,
        size: Option<(u16, u16)>,
    ) -> Result<Box<dyn AttachSession>, BackendError>;
}

pub struct RunnerClient {
    dir: PathBuf,
    stream: UnixStream,
    next_id: u64,
    deadline: Option<Instant>,
    modes: bool,
    shell: bool,
    resume: bool,
}

const HANDSHAKE_CAP: Duration = Duration::from_secs(5);

fn arm(stream: &UnixStream, deadline: Option<Instant>) -> Result<(), BackendError> {
    let mut limit = IO_TIMEOUT;
    if let Some(d) = deadline {
        let left = d.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(BackendError::Unavailable("deadline reached".into()));
        }
        limit = limit.min(left);
    }
    stream.set_read_timeout(Some(limit)).map_err(unavailable)?;
    stream.set_write_timeout(Some(limit)).map_err(unavailable)
}

struct Deadlined<'a> {
    stream: &'a UnixStream,
    deadline: Instant,
}

impl io::Read for Deadlined<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "deadline reached"));
        }
        self.stream.set_read_timeout(Some(left.min(IO_TIMEOUT)))?;
        io::Read::read(&mut self.stream, buf)
    }
}

fn open(
    dir: &Path,
    client: &str,
    required: &[&str],
    deadline: Option<Instant>,
) -> Result<(UnixStream, bool, bool, bool), BackendError> {
    dirs::check_private_dir(dir).map_err(unavailable)?;
    let secret = secret::read(&dir.join("client.secret")).map_err(unavailable)?;
    let ep = endpoint::Endpoint::load_runner(dir).map_err(unavailable)?;
    let stream = endpoint::connect(&ep).map_err(unavailable)?;
    let wait = deadline.map_or(HANDSHAKE_CAP, |d| {
        d.saturating_duration_since(Instant::now())
            .min(HANDSHAKE_CAP)
    });
    if wait.is_zero() {
        return Err(BackendError::Unavailable("deadline reached".into()));
    }
    let shaking = stream.try_clone().map_err(unavailable)?;
    let (tx, rx) = mpsc::channel();
    let name = client.to_string();
    std::thread::spawn(move || {
        let _ = tx.send(server::handshake_client(&shaking, &name, &secret));
    });
    let welcome = match rx.recv_timeout(wait) {
        Ok(r) => r.map_err(unavailable)?,
        Err(_) => {
            let _ = stream.shutdown(std::net::Shutdown::Both);
            return Err(BackendError::Unavailable("handshake timed out".into()));
        }
    };
    for cap in required {
        if !welcome.caps.iter().any(|c| c == cap) {
            return Err(BackendError::Unavailable(format!(
                "the runner lacks the {cap} capability"
            )));
        }
    }
    arm(&stream, deadline)?;
    let modes = [caps::NO_SANDBOX_V1, caps::PERMISSION_MODE_V1]
        .iter()
        .all(|cap| welcome.caps.iter().any(|c| c == cap));
    let shell = welcome.caps.iter().any(|c| c == caps::SHELL_V1);
    let resume = welcome.caps.iter().any(|c| c == caps::LINK_RESUME_V1);
    Ok((stream, modes, shell, resume))
}

impl RunnerClient {
    pub fn connect(dir: &Path) -> Result<RunnerClient, BackendError> {
        RunnerClient::connect_as(dir, CLIENT_NAME)
    }

    pub fn connect_as(dir: &Path, client: &str) -> Result<RunnerClient, BackendError> {
        RunnerClient::connect_until(dir, client, None)
    }

    pub fn connect_until(
        dir: &Path,
        client: &str,
        deadline: Option<Instant>,
    ) -> Result<RunnerClient, BackendError> {
        let (stream, modes, shell, resume) = open(
            dir,
            client,
            &[
                caps::SESSIONS_V1,
                caps::RUNS_CREATE_V1,
                caps::TASK_REF_V1,
                caps::LINK_ORIGIN_V1,
            ],
            deadline,
        )?;
        Ok(RunnerClient {
            dir: dir.to_path_buf(),
            stream,
            next_id: 1,
            deadline,
            modes,
            shell,
            resume,
        })
    }

    pub fn connect_default() -> Result<RunnerClient, BackendError> {
        let dir = dirs::runner_dir().map_err(unavailable)?;
        RunnerClient::connect(&dir)
    }

    pub fn connect_default_until(deadline: Option<Instant>) -> Result<RunnerClient, BackendError> {
        let dir = dirs::runner_dir().map_err(unavailable)?;
        RunnerClient::connect_until(&dir, CLIENT_NAME, deadline)
    }

    pub fn connect_default_as(client: &str) -> Result<RunnerClient, BackendError> {
        let dir = dirs::runner_dir().map_err(unavailable)?;
        RunnerClient::connect_as(&dir, client)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, BackendError> {
        call_on(
            &mut self.stream,
            &mut self.next_id,
            method,
            params,
            self.deadline,
        )
    }
}

fn call_on(
    stream: &mut UnixStream,
    next_id: &mut u64,
    method: &str,
    params: Value,
    deadline: Option<Instant>,
) -> Result<Value, BackendError> {
    let id = *next_id;
    *next_id += 1;
    let msg = ClientMsg::Request(Request {
        id,
        method: method.into(),
        params,
    });
    arm(stream, deadline)?;
    write_json(stream, &msg).map_err(unavailable)?;
    loop {
        arm(stream, deadline)?;
        let frame = match deadline {
            Some(deadline) => read_frame(&mut Deadlined {
                stream: &*stream,
                deadline,
            }),
            None => read_frame(stream),
        }
        .map_err(unavailable)?
        .ok_or_else(|| BackendError::Unavailable("the runner closed the connection".into()))?;
        let Frame::Json(v) = frame else {
            return Err(BackendError::Protocol("unexpected binary frame".into()));
        };
        match serde_json::from_value::<ServerMsg>(v)
            .map_err(|e| BackendError::Protocol(e.to_string()))?
        {
            ServerMsg::Response(r) if r.id == id => {
                return match (r.ok, r.err) {
                    (_, Some(e)) => Err(from_code(e.code, e.message)),
                    (Some(v), None) => Ok(v),
                    (None, None) => Ok(Value::Null),
                };
            }
            ServerMsg::Closed { reason } => {
                return Err(BackendError::Unavailable(tmgr_core::text::sanitize_line(
                    &reason,
                )))
            }
            _ => {}
        }
    }
}

fn shell_revoked(v: &Value) -> ShellRevoked {
    let count = |k: &str| {
        v.get(k)
            .and_then(Value::as_u64)
            .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
    };
    let hupped = revoked_count(v);
    let listed = v.get("surviving").and_then(Value::as_array);
    let surviving: Vec<String> = listed
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|id| valid_session_id(id))
        .map(str::to_string)
        .collect();
    let malformed = listed.is_some_and(|a| a.len() != surviving.len());
    ShellRevoked {
        hupped,
        unconfirmed: malformed || listed.is_none(),
        killed: count("killed"),
        surviving,
    }
}

fn revoked_count(v: &Value) -> u32 {
    let n = v.as_u64().or_else(|| {
        ["hupped", "count"]
            .iter()
            .find_map(|k| v.get(k).and_then(Value::as_u64))
    });
    n.map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
}

fn attach_clean(s: &str) -> String {
    crate::attach::clean_text(&tmgr_core::text::truncate_chars(s, 40).0)
}

fn typed<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, BackendError> {
    serde_json::from_value(v).map_err(|e| BackendError::Protocol(e.to_string()))
}

fn params<T: serde::Serialize>(v: &T) -> Result<Value, BackendError> {
    serde_json::to_value(v).map_err(|e| BackendError::Protocol(e.to_string()))
}

impl Backend for RunnerClient {
    fn reports_modes(&self) -> bool {
        self.modes
    }

    fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.deadline = deadline;
    }

    fn shell_supported(&self) -> bool {
        self.shell
    }

    fn resume(
        &mut self,
        id: &str,
        origin: &Origin,
        cols: u16,
        rows: u16,
    ) -> Result<RestoredRun, BackendError> {
        if !self.resume {
            return Err(resume_unsupported());
        }
        let p = ResumeParams {
            id: id.into(),
            cols,
            rows,
            permission_mode: None,
            no_sandbox: None,
            agent_session_id: None,
            origin: Some(origin.clone()),
        };
        typed(self.call(method::SESSIONS_RESUME, params(&p)?)?)
    }

    fn fork(
        &mut self,
        id: &str,
        origin: &Origin,
        name: Option<&str>,
        cols: u16,
        rows: u16,
    ) -> Result<RestoredRun, BackendError> {
        if !self.resume {
            return Err(resume_unsupported());
        }
        let p = ForkParams {
            id: id.into(),
            agent_id: String::new(),
            name: name.map(str::to_string),
            cols,
            rows,
            origin: Some(origin.clone()),
        };
        typed(self.call(method::SESSIONS_FORK, params(&p)?)?)
    }

    fn shell_revoke(&mut self, link: &str) -> Result<ShellRevoked, BackendError> {
        if !self.shell {
            return Ok(ShellRevoked {
                unconfirmed: true,
                ..ShellRevoked::default()
            });
        }
        let p = ShellRevokeParams { link: link.into() };
        let v = self.call(method::SHELL_REVOKE, params(&p)?)?;
        Ok(shell_revoked(&v))
    }

    fn shell_create(&mut self, req: &ShellCreateParams) -> Result<SessionInfo, BackendError> {
        if !self.shell {
            return Err(shell_unsupported());
        }
        typed(self.call(method::SHELL_CREATE, params(req)?)?)
    }

    fn shell_list(&mut self, origin: &Origin) -> Result<Vec<SessionInfo>, BackendError> {
        if !self.shell {
            return Err(shell_unsupported());
        }
        typed(self.call(
            method::SESSIONS_LIST,
            serde_json::json!({ "origin": origin }),
        )?)
    }

    fn shell_kill(&mut self, id: &str, signal: &str, origin: &Origin) -> Result<(), BackendError> {
        if !self.shell {
            return Err(shell_unsupported());
        }
        let p = KillParams {
            id: id.into(),
            signal: signal.into(),
            reason: None,
        };
        let mut v = params(&p)?;
        v["origin"] = params(origin)?;
        self.call(method::SESSIONS_KILL, v).map(drop)
    }

    fn shell_attach(
        &mut self,
        id: &str,
        size: Option<(u16, u16)>,
        origin: &Origin,
    ) -> Result<Box<dyn AttachSession>, BackendError> {
        if !self.shell {
            return Err(shell_unsupported());
        }
        self.attach_with(id, size, Some(origin))
    }

    fn list(&mut self) -> Result<Vec<SessionInfo>, BackendError> {
        typed(self.call(method::SESSIONS_LIST, Value::Null)?)
    }

    fn create_run(&mut self, req: &RunCreateReq) -> Result<SessionInfo, BackendError> {
        typed(self.call(method::RUNS_CREATE, params(req)?)?)
    }

    fn kill(&mut self, id: &str, signal: &str) -> Result<(), BackendError> {
        let p = KillParams {
            id: id.into(),
            signal: signal.into(),
            reason: None,
        };
        self.call(method::SESSIONS_KILL, params(&p)?).map(drop)
    }

    fn send(&mut self, id: &str, text: &str) -> Result<(), BackendError> {
        let p = SendParams {
            id: id.into(),
            text: text.into(),
            at_prompt: false,
        };
        self.call(method::SESSIONS_SEND, params(&p)?).map(drop)
    }

    fn origin_revoke(&mut self, link: &str, generation: u64) -> Result<OriginKilled, BackendError> {
        let p = OriginRevokeParams {
            link: link.into(),
            generation,
        };
        let v: tmgr_ipc::api::OriginRevoked =
            typed(self.call(method::ORIGIN_REVOKE, params(&p)?)?)?;
        Ok(OriginKilled {
            killed: v.killed,
            unconfirmed: v
                .unconfirmed
                .iter()
                .take(64)
                .map(|id| attach_clean(id))
                .collect(),
        })
    }

    fn rename(&mut self, id: &str, name: &str) -> Result<(), BackendError> {
        let p = RenameParams {
            id: id.into(),
            name: name.into(),
        };
        self.call(method::SESSIONS_RENAME, params(&p)?)
            .map(drop)
            .map_err(|e| match e {
                BackendError::Busy => BackendError::Refused {
                    code: "conflict".into(),
                    message: "another session already has that name".into(),
                },
                other => other,
            })
    }

    fn paste_image(
        &mut self,
        id: &str,
        image: &[u8],
        ext: &str,
        bracketed: bool,
    ) -> Result<(), BackendError> {
        let refuse = |message: &str| BackendError::Refused {
            code: "unsupported".into(),
            message: message.into(),
        };
        if !valid_session_id(id) {
            return Err(refuse("invalid session id"));
        }
        let home = dirs::homes_dir().map_err(unavailable)?.join(id);
        let path = match paste::store(&home, image, ext) {
            Ok(path) => path,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let unsandboxed = self.list()?.iter().any(|s| s.id == id && s.no_sandbox);
                if !unsandboxed {
                    return Err(refuse("image paste needs a sandboxed session"));
                }
                paste::store_private(&dirs::paste_dir(&self.dir), id, image, ext)
                    .map_err(|_| refuse("cannot store the image for the session"))?
            }
            Err(_) => return Err(refuse("cannot store the image in the session home")),
        };
        let sent = self.send(id, &paste::paste_text(&path, bracketed));
        if sent.is_err() {
            paste::remove(&path);
        }
        sent
    }

    fn remove(&mut self, id: &str) -> Result<(), BackendError> {
        let p = IdParams { id: id.into() };
        self.call(method::SESSIONS_REMOVE, params(&p)?).map(drop)
    }

    fn attach(
        &mut self,
        id: &str,
        size: Option<(u16, u16)>,
    ) -> Result<Box<dyn AttachSession>, BackendError> {
        self.attach_with(id, size, None)
    }
}

impl RunnerClient {
    fn attach_with(
        &mut self,
        id: &str,
        size: Option<(u16, u16)>,
        origin: Option<&Origin>,
    ) -> Result<Box<dyn AttachSession>, BackendError> {
        let required: &[&str] = if origin.is_some() {
            &[caps::ATTACH_V1, caps::SESSIONS_V1, caps::SHELL_V1]
        } else {
            &[caps::ATTACH_V1, caps::SESSIONS_V1]
        };
        let (mut stream, ..) = open(&self.dir, CLIENT_NAME, required, None)?;
        let mut next = 1u64;
        let mut p = AttachParams {
            sessions: vec![id.to_string()],
            ..AttachParams::default()
        };
        if let Some(size) = size {
            p.sizes.insert(id.to_string(), size);
        }
        let mut raw = params(&p)?;
        if let Some(origin) = origin {
            raw["origin"] = params(origin)?;
        }
        call_on(&mut stream, &mut next, method::ATTACH_OPEN, raw, None)?;
        stream.set_read_timeout(None).map_err(unavailable)?;
        let writer = stream.try_clone().map_err(unavailable)?;
        let (tx, rx) = mpsc::sync_channel(ATTACH_QUEUE);
        std::thread::spawn(move || {
            let mut reader = stream;
            loop {
                let msg = match read_frame(&mut reader) {
                    Ok(Some(Frame::Json(v))) => serde_json::from_value::<ServerMsg>(v)
                        .map(Some)
                        .unwrap_or(Some(ServerMsg::Unknown)),
                    Ok(Some(Frame::Bin(_))) | Ok(None) | Err(_) => None,
                };
                let last = msg.is_none();
                if tx.send(msg).is_err() || last {
                    break;
                }
            }
        });
        Ok(Box::new(RunnerAttach {
            session: id.to_string(),
            rx,
            writer,
            closed: false,
        }))
    }
}

struct RunnerAttach {
    session: String,
    rx: Receiver<Option<ServerMsg>>,
    writer: UnixStream,
    closed: bool,
}

impl RunnerAttach {
    fn write(&mut self, msg: &ClientMsg) -> Result<(), BackendError> {
        write_json(&mut self.writer, msg).map_err(unavailable)
    }
}

impl AttachSession for RunnerAttach {
    fn recv(&mut self, wait: Duration) -> AttachRecv {
        if self.closed {
            return AttachRecv::Closed;
        }
        match self.rx.recv_timeout(wait) {
            Ok(Some(msg)) => AttachRecv::Msg(Box::new(msg)),
            Ok(None) | Err(RecvTimeoutError::Disconnected) => {
                self.closed = true;
                AttachRecv::Closed
            }
            Err(RecvTimeoutError::Timeout) => AttachRecv::Idle,
        }
    }

    fn resize(&mut self, cols: u16, rows: u16) -> Result<(), BackendError> {
        let msg = ClientMsg::Resize(Resize {
            session: self.session.clone(),
            cols: cols.clamp(1, limits::MAX_COLS),
            rows: rows.clamp(1, limits::MAX_ROWS),
        });
        self.write(&msg)
    }

    fn scroll(&mut self, offset: u32) -> Result<(), BackendError> {
        let msg = ClientMsg::Scroll(Scroll {
            session: self.session.clone(),
            offset,
        });
        self.write(&msg)
    }

    fn input(&mut self, bytes: &[u8]) -> Result<(), BackendError> {
        for chunk in bytes.chunks(limits::MAX_INPUT) {
            let frame = Frame::Bin(BinFrame {
                tag: TAG_INPUT,
                session: self.session.clone(),
                data: chunk.to_vec(),
            });
            write_frame(&mut self.writer, &frame).map_err(unavailable)?;
        }
        Ok(())
    }

    fn detach(&mut self) {
        let _ = self.write(&ClientMsg::Detach);
        let _ = self.writer.shutdown(std::net::Shutdown::Both);
    }
}

impl Drop for RunnerAttach {
    fn drop(&mut self) {
        let _ = self.writer.shutdown(std::net::Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_revoke_reply_count_is_read_leniently() {
        assert_eq!(revoked_count(&Value::Null), 0);
        assert_eq!(revoked_count(&json!(3)), 3);
        assert_eq!(revoked_count(&json!({"hupped": 2})), 2);
        assert_eq!(revoked_count(&json!({"count": 1})), 1);
        assert_eq!(revoked_count(&json!({"x": 1})), 0);
        assert_eq!(revoked_count(&json!(u64::MAX)), u32::MAX);
    }

    struct Bare;
    impl Backend for Bare {
        fn list(&mut self) -> Result<Vec<SessionInfo>, BackendError> {
            Ok(vec![])
        }
        fn create_run(&mut self, _: &RunCreateReq) -> Result<SessionInfo, BackendError> {
            Err(BackendError::Unavailable("x".into()))
        }
        fn kill(&mut self, _: &str, _: &str) -> Result<(), BackendError> {
            Ok(())
        }
        fn send(&mut self, _: &str, _: &str) -> Result<(), BackendError> {
            Ok(())
        }
        fn remove(&mut self, _: &str) -> Result<(), BackendError> {
            Ok(())
        }
        fn rename(&mut self, _: &str, _: &str) -> Result<(), BackendError> {
            Ok(())
        }
        fn paste_image(&mut self, _: &str, _: &[u8], _: &str, _: bool) -> Result<(), BackendError> {
            Ok(())
        }
        fn origin_revoke(&mut self, _: &str, _: u64) -> Result<OriginKilled, BackendError> {
            Err(BackendError::Unavailable("x".into()))
        }
        fn attach(
            &mut self,
            _: &str,
            _: Option<(u16, u16)>,
        ) -> Result<Box<dyn AttachSession>, BackendError> {
            Err(BackendError::Unavailable("x".into()))
        }
    }

    #[test]
    fn a_trickling_reply_cannot_outlive_the_deadline() {
        let (reader, mut writer) = UnixStream::pair().unwrap();
        std::thread::spawn(move || {
            let frame = [&[0, 0, 0, 64, 0][..], &[b' '; 63]].concat();
            for b in frame {
                if io::Write::write_all(&mut writer, &[b]).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let start = Instant::now();
        let r = read_frame(&mut Deadlined {
            stream: &reader,
            deadline: start + Duration::from_millis(300),
        });
        assert!(matches!(
            r.unwrap_err().kind(),
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
        ));
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_backend_without_shell_support_reports_none_and_revokes_nothing() {
        let mut b = Bare;
        assert!(!b.shell_supported());
        assert_eq!(b.shell_revoke("laptop").unwrap(), ShellRevoked::default());
    }

    #[test]
    fn the_shell_revoke_reply_carries_killed_and_surviving_and_old_runners_still_parse() {
        let v = serde_json::json!({"hupped": 3, "killed": 1, "surviving": ["s_abcdefghij"]});
        assert_eq!(
            shell_revoked(&v),
            ShellRevoked {
                hupped: 3,
                killed: 1,
                surviving: vec!["s_abcdefghij".into()],
                unconfirmed: false,
            }
        );
        let old = serde_json::json!({"hupped": 2});
        assert_eq!(
            shell_revoked(&old),
            ShellRevoked {
                hupped: 2,
                killed: 0,
                surviving: Vec::new(),
                unconfirmed: true,
            }
        );
        let bad = serde_json::json!({"hupped": 1, "surviving": ["../x", 7]});
        let r = shell_revoked(&bad);
        assert!(r.unconfirmed && r.surviving.is_empty());
        for none in [
            serde_json::json!({"hupped": 0}),
            serde_json::json!({}),
            serde_json::json!(0),
            Value::Null,
        ] {
            assert!(shell_revoked(&none).unconfirmed);
        }
        let empty = serde_json::json!({"hupped": 0, "surviving": []});
        assert!(!shell_revoked(&empty).unconfirmed);
    }
}
