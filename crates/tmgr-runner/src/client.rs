use serde_json::Value;
use std::collections::HashMap;
use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tmgr_ipc::api::limits::MAX_INPUT;
use tmgr_ipc::api::{
    method, AttachParams, AutopilotCommand, AutopilotControlParams, AutopilotControlled,
    AutopilotLog, AutopilotLogParams, AutopilotStartParams, AutopilotStarted, AutopilotStatus,
    CandidateInfo, CheckpointDiff, CheckpointDiffParams, CheckpointEnableParams, CheckpointList,
    CheckpointRestoreParams, CheckpointRestored, CreateReq, DiffAgainst, EventMsg, ForkParams,
    HandoffFinishReq, HandoffFinishResp, HandoffPrepareReq, HandoffPrepareResp, IdParams,
    KillParams, LayoutSetParams, Line, LookupParams, ManagerUnrestrictedReq, OrchestratorCreateReq,
    PermissionAnswer, PermissionCard, RemotePolicyInfo, RemotePolicySetReq, RenameParams,
    RestoredRun, ResumeParams, RunCreateReq, RunStatus, ScreenPush, SendParams, SessionInfo,
    SessionText, Snapshot, StatusInfo, TextParams, Welcome, WorkSummary, CLIENT_CLI,
};
use tmgr_ipc::chat as wire_chat;
use tmgr_ipc::endpoint::{self, Endpoint};
use tmgr_ipc::frame::{read_frame, write_frame, write_json, BinFrame, Frame, TAG_INPUT};
use tmgr_ipc::proto::{Attention, ClientMsg, Focus, Request, Resize, Scroll, ServerMsg};
use tmgr_ipc::{secret, server};

fn bad(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

fn from_value<T: serde::de::DeserializeOwned>(v: Value) -> io::Result<T> {
    serde_json::from_value(v).map_err(|e| bad(format!("bad reply: {e}")))
}

fn to_params<T: serde::Serialize>(v: &T) -> io::Result<Value> {
    serde_json::to_value(v).map_err(io::Error::other)
}

fn attach_params(ids: &[String]) -> AttachParams {
    AttachParams {
        sessions: ids.to_vec(),
        ..AttachParams::default()
    }
}

fn env_config_dir() -> Option<std::path::PathBuf> {
    let abs = |k: &str| {
        std::env::var_os(k)
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    match abs("XDG_CONFIG_HOME") {
        Some(x) => Some(x.join("tmgr")),
        None => abs("HOME").map(|h| h.join(".config").join("tmgr")),
    }
}

pub struct Client {
    stream: UnixStream,
    next_id: u64,
    welcome: Welcome,
}

impl Client {
    pub fn connect(dir: &Path) -> io::Result<Client> {
        Client::connect_as(dir, CLIENT_CLI)
    }

    pub fn connect_as(dir: &Path, client: &str) -> io::Result<Client> {
        let secret = secret::read(&dir.join("client.secret"))?;
        Client::connect_with_as(dir, &secret, client)
    }

    pub fn connect_with(dir: &Path, secret: &str) -> io::Result<Client> {
        Client::connect_with_as(dir, secret, CLIENT_CLI)
    }

    pub fn connect_with_as(dir: &Path, secret: &str, client: &str) -> io::Result<Client> {
        Client::connect_handshaking(dir, secret, client, env_config_dir().as_deref())
    }

    pub fn connect_with_config_dir(
        dir: &Path,
        client: &str,
        config_dir: Option<&Path>,
    ) -> io::Result<Client> {
        let secret = secret::read(&dir.join("client.secret"))?;
        Client::connect_handshaking(dir, &secret, client, config_dir)
    }

    fn connect_handshaking(
        dir: &Path,
        secret: &str,
        client: &str,
        config_dir: Option<&Path>,
    ) -> io::Result<Client> {
        let ep = Endpoint::load_runner(dir)?;
        let stream = endpoint::connect(&ep)?;
        let config_dir = config_dir.and_then(Path::to_str);
        let welcome = server::handshake_client_with(&stream, client, secret, config_dir)?;
        Ok(Client {
            stream,
            next_id: 1,
            welcome,
        })
    }

    pub fn connect_artifact_socket(sock_path: &Path) -> io::Result<Client> {
        if !sock_path.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "artifact socket path must be absolute",
            ));
        }
        if sock_path.as_os_str().len() > endpoint::MAX_SUN_PATH {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "artifact socket path exceeds {} bytes: {}",
                    endpoint::MAX_SUN_PATH,
                    sock_path.display()
                ),
            ));
        }
        let parent = sock_path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "artifact socket path has no parent directory",
            )
        })?;
        let secret = secret::read_secret(&parent.join("t"))?;
        let stream = UnixStream::connect(sock_path)?;
        server::accept_check(&stream)?;
        let welcome = server::handshake_client(&stream, CLIENT_CLI, &secret)?;
        let timeout = std::time::Duration::from_secs(30);
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        Ok(Client {
            stream,
            next_id: 1,
            welcome,
        })
    }

    pub fn set_timeouts(&self, d: std::time::Duration) -> io::Result<()> {
        self.stream.set_read_timeout(Some(d))?;
        self.stream.set_write_timeout(Some(d))
    }

    pub fn welcome(&self) -> &Welcome {
        &self.welcome
    }

    pub fn call(&mut self, method: &str, params: Value) -> io::Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let msg = ClientMsg::Request(Request {
            id,
            method: method.into(),
            params,
        });
        write_json(&mut &self.stream, &msg)?;
        self.read_response(id)
    }

    pub fn call_sensitive(
        &mut self,
        method: &str,
        mut params: tmgr_ipc::chat::ZeroizingJson,
    ) -> io::Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let mut msg = ClientMsg::Request(Request {
            id,
            method: method.into(),
            params: std::mem::take(&mut params.0),
        });
        let write_res = write_json(&mut &self.stream, &msg);
        if let ClientMsg::Request(ref mut req) = msg {
            tmgr_ipc::chat::zeroize_json_value(&mut req.params);
        }
        write_res?;
        self.read_response(id)
    }

    fn read_response(&mut self, id: u64) -> io::Result<Value> {
        loop {
            let Some(frame) = read_frame(&mut &self.stream)? else {
                return Err(io::ErrorKind::UnexpectedEof.into());
            };
            let Frame::Json(v) = frame else {
                return Err(bad("unexpected binary frame"));
            };
            match from_value::<ServerMsg>(v)? {
                ServerMsg::Response(r) if r.id == id => {
                    return match (r.ok, r.err) {
                        (_, Some(e)) => Err(io::Error::other(format!("{}: {}", e.code, e.message))),
                        (Some(v), None) => Ok(v),
                        (None, None) => Ok(Value::Null),
                    };
                }
                ServerMsg::Closed { reason } => {
                    return Err(io::Error::new(io::ErrorKind::ConnectionAborted, reason))
                }
                _ => {}
            }
        }
    }

    pub fn status(&mut self) -> io::Result<StatusInfo> {
        from_value(self.call(method::RUNNER_STATUS, Value::Null)?)
    }

    pub fn list(&mut self) -> io::Result<Vec<SessionInfo>> {
        from_value(self.call(method::SESSIONS_LIST, Value::Null)?)
    }

    pub fn candidates(&mut self) -> io::Result<Vec<CandidateInfo>> {
        from_value(self.call(method::CANDIDATES_LIST, Value::Null)?)
    }

    pub fn create(&mut self, req: CreateReq) -> io::Result<SessionInfo> {
        let params = serde_json::to_value(req).map_err(io::Error::other)?;
        from_value(self.call(method::SESSIONS_CREATE, params)?)
    }

    pub fn create_run(&mut self, req: RunCreateReq) -> io::Result<SessionInfo> {
        let params = serde_json::to_value(req).map_err(io::Error::other)?;
        from_value(self.call(method::RUNS_CREATE, params)?)
    }

    pub fn remote_policy(&mut self) -> io::Result<RemotePolicyInfo> {
        from_value(self.call(method::MANAGER_REMOTE_POLICY, serde_json::json!({}))?)
    }

    pub fn remote_policy_set(
        &mut self,
        leader: &str,
        ask: bool,
        pin: Option<String>,
    ) -> io::Result<RemotePolicyInfo> {
        let req = RemotePolicySetReq {
            leader: leader.into(),
            ask,
            pin,
        };
        from_value(self.call(method::MANAGER_REMOTE_POLICY_SET, to_params(&req)?)?)
    }

    pub fn create_unrestricted_manager(
        &mut self,
        req: ManagerUnrestrictedReq,
    ) -> io::Result<SessionInfo> {
        from_value(self.call(method::MANAGER_UNRESTRICTED, to_params(&req)?)?)
    }

    pub fn create_orchestrator(&mut self, req: OrchestratorCreateReq) -> io::Result<SessionInfo> {
        from_value(self.call(method::ORCHESTRATOR_CREATE, to_params(&req)?)?)
    }

    pub fn run_status(&mut self, id: &str) -> io::Result<RunStatus> {
        let params = IdParams { id: id.into() };
        from_value(self.call(method::RUNS_STATUS, to_params(&params)?)?)
    }

    pub fn lookup(&mut self, start_key: &str) -> io::Result<SessionInfo> {
        let params = LookupParams {
            start_key: start_key.into(),
        };
        from_value(self.call(method::RUNS_LOOKUP, to_params(&params)?)?)
    }

    pub fn restore(&mut self, id: &str) -> io::Result<RestoredRun> {
        let params = IdParams { id: id.into() };
        from_value(self.call(method::RUNS_RESTORE, to_params(&params)?)?)
    }

    pub fn resume(&mut self, id: &str, cols: u16, rows: u16) -> io::Result<RestoredRun> {
        self.resume_with(ResumeParams {
            id: id.into(),
            cols,
            rows,
            permission_mode: None,
            no_sandbox: None,
            agent_session_id: None,
            origin: None,
        })
    }

    pub fn resume_with(&mut self, params: ResumeParams) -> io::Result<RestoredRun> {
        from_value(self.call(method::SESSIONS_RESUME, to_params(&params)?)?)
    }

    pub fn fork(
        &mut self,
        id: &str,
        agent_id: &str,
        name: Option<&str>,
        (cols, rows): (u16, u16),
    ) -> io::Result<RestoredRun> {
        let params = ForkParams {
            id: id.into(),
            agent_id: agent_id.into(),
            name: name.map(str::to_string),
            cols,
            rows,
            origin: None,
        };
        from_value(self.call(method::SESSIONS_FORK, to_params(&params)?)?)
    }

    pub fn kill(&mut self, id: &str, signal: &str) -> io::Result<()> {
        self.kill_with_reason(id, signal, None)
    }

    pub fn kill_with_reason(
        &mut self,
        id: &str,
        signal: &str,
        reason: Option<&str>,
    ) -> io::Result<()> {
        let params = KillParams {
            id: id.into(),
            signal: signal.into(),
            reason: reason.map(Into::into),
        };
        self.call(method::SESSIONS_KILL, to_params(&params)?)
            .map(drop)
    }

    pub fn kill_leftovers(&mut self, id: &str) -> io::Result<()> {
        let params = serde_json::json!({"id": id, "signal": "kill", "leftovers": true});
        self.call(method::SESSIONS_KILL, params).map(drop)
    }

    pub fn autopilot_start(&mut self, settings_id: &str) -> io::Result<AutopilotStarted> {
        let params = AutopilotStartParams {
            settings_id: settings_id.into(),
        };
        from_value(self.call(method::AUTOPILOT_START, to_params(&params)?)?)
    }

    pub fn autopilot_status(&mut self) -> io::Result<AutopilotStatus> {
        from_value(self.call(method::AUTOPILOT_STATUS, Value::Null)?)
    }

    pub fn autopilot_control(&mut self, command: AutopilotCommand) -> io::Result<u64> {
        let params = AutopilotControlParams { command };
        let out: AutopilotControlled =
            from_value(self.call(method::AUTOPILOT_CONTROL, to_params(&params)?)?)?;
        Ok(out.seq)
    }

    pub fn autopilot_log(&mut self, tail: u32) -> io::Result<Vec<Value>> {
        let params = AutopilotLogParams { tail };
        let out: AutopilotLog = from_value(self.call(method::AUTOPILOT_LOG, to_params(&params)?)?)?;
        Ok(out.lines)
    }

    pub fn send(&mut self, id: &str, text: &str) -> io::Result<()> {
        self.send_with(id, text, false)
    }

    pub fn send_at_prompt(&mut self, id: &str, text: &str) -> io::Result<()> {
        self.send_with(id, text, true)
    }

    fn send_with(&mut self, id: &str, text: &str, at_prompt: bool) -> io::Result<()> {
        let params = SendParams {
            id: id.into(),
            text: text.into(),
            at_prompt,
        };
        self.call(method::SESSIONS_SEND, to_params(&params)?)
            .map(drop)
    }

    pub fn permissions(&mut self) -> io::Result<Vec<PermissionCard>> {
        from_value(self.call(method::PERMISSIONS_LIST, Value::Null)?)
    }

    pub fn answer_permission(&mut self, answer: &PermissionAnswer) -> io::Result<()> {
        self.call(method::PERMISSIONS_ANSWER, to_params(answer)?)
            .map(drop)
    }

    pub fn text(&mut self, id: &str, lines: Option<u32>) -> io::Result<SessionText> {
        let params = TextParams {
            id: id.into(),
            lines,
        };
        from_value(self.call(method::SESSIONS_TEXT, to_params(&params)?)?)
    }

    pub fn handoff_prepare(&mut self, req: HandoffPrepareReq) -> io::Result<HandoffPrepareResp> {
        from_value(self.call(method::HANDOFF_PREPARE, to_params(&req)?)?)
    }

    pub fn handoff_finish(&mut self, req: HandoffFinishReq) -> io::Result<HandoffFinishResp> {
        from_value(self.call(method::HANDOFF_FINISH, to_params(&req)?)?)
    }

    pub fn remove(&mut self, id: &str) -> io::Result<()> {
        let params = IdParams { id: id.into() };
        self.call(method::SESSIONS_REMOVE, to_params(&params)?)
            .map(drop)
    }

    pub fn rename(&mut self, id: &str, name: &str) -> io::Result<()> {
        let params = RenameParams {
            id: id.into(),
            name: name.into(),
        };
        self.call(method::SESSIONS_RENAME, to_params(&params)?)
            .map(drop)
    }

    pub fn worklog(&mut self, id: &str) -> io::Result<WorkSummary> {
        let params = IdParams { id: id.into() };
        from_value(self.call(method::SESSIONS_WORKLOG, to_params(&params)?)?)
    }

    pub fn checkpoints_enable(
        &mut self,
        id: &str,
        keep: Option<u32>,
    ) -> io::Result<CheckpointList> {
        let params = CheckpointEnableParams {
            id: id.into(),
            keep,
        };
        from_value(self.call(method::CHECKPOINTS_ENABLE, to_params(&params)?)?)
    }

    pub fn checkpoints_list(&mut self, id: &str) -> io::Result<CheckpointList> {
        let params = IdParams { id: id.into() };
        from_value(self.call(method::CHECKPOINTS_LIST, to_params(&params)?)?)
    }

    pub fn checkpoints_diff(
        &mut self,
        id: &str,
        n: u64,
        against: DiffAgainst,
    ) -> io::Result<CheckpointDiff> {
        let params = CheckpointDiffParams {
            id: id.into(),
            n,
            against,
        };
        from_value(self.call(method::CHECKPOINTS_DIFF, to_params(&params)?)?)
    }

    pub fn checkpoints_restore(&mut self, id: &str, n: u64) -> io::Result<CheckpointRestored> {
        let params = CheckpointRestoreParams { id: id.into(), n };
        from_value(self.call(method::CHECKPOINTS_RESTORE, to_params(&params)?)?)
    }

    pub fn stop(&mut self) -> io::Result<()> {
        self.call(method::RUNNER_STOP, Value::Null).map(drop)
    }

    pub fn stop_with(&mut self, actor: &str, reason: &str) -> io::Result<()> {
        let params = tmgr_ipc::api::RunnerStopParams {
            actor: Some(actor.to_owned()),
            reason: Some(reason.to_owned()),
        };
        self.call(method::RUNNER_STOP, to_params(&params)?)
            .map(drop)
    }

    pub fn layout_get(&mut self) -> io::Result<Value> {
        self.call(method::LAYOUT_GET, Value::Null)
    }

    pub fn layout_set(&mut self, layout: Value) -> io::Result<()> {
        self.call(method::LAYOUT_SET, to_params(&LayoutSetParams { layout })?)
            .map(drop)
    }

    pub fn chat_rooms(&mut self) -> io::Result<Vec<wire_chat::RoomInfo>> {
        from_value(self.call(wire_chat::method::ROOMS, Value::Null)?)
    }

    pub fn chat_relay_self(&mut self) -> io::Result<wire_chat::RelaySelf> {
        from_value(self.call(wire_chat::method::RELAY_SELF, Value::Null)?)
    }

    pub fn chat_history(
        &mut self,
        room: &wire_chat::RoomRef,
        before: Option<&str>,
        limit: Option<u32>,
    ) -> io::Result<Vec<wire_chat::ChatMessage>> {
        let params = wire_chat::HistoryParams {
            room: room.clone(),
            before: before.map(str::to_string),
            limit,
        };
        from_value(self.call(wire_chat::method::HISTORY, to_params(&params)?)?)
    }

    pub fn chat_send(
        &mut self,
        room: &wire_chat::RoomRef,
        body_md: &str,
        reply_to: Option<&str>,
    ) -> io::Result<wire_chat::ChatMessage> {
        self.chat_send_with(room, body_md, reply_to, None)
    }

    pub fn chat_send_with(
        &mut self,
        room: &wire_chat::RoomRef,
        body_md: &str,
        reply_to: Option<&str>,
        mention: Option<wire_chat::MentionReq>,
    ) -> io::Result<wire_chat::ChatMessage> {
        let params = wire_chat::SendParams {
            room: room.clone(),
            body_md: body_md.into(),
            reply_to: reply_to.map(str::to_string),
            attachments: Vec::new(),
            id: None,
            ts_ms: None,
            mention,
        };
        from_value(self.call(wire_chat::method::SEND, to_params(&params)?)?)
    }

    pub fn chat_mention_inject(
        &mut self,
        room: &wire_chat::RoomRef,
        mention_id: &str,
        confirmed_risky: bool,
    ) -> io::Result<()> {
        let params = wire_chat::MentionInjectParams {
            room: room.clone(),
            mention_id: mention_id.into(),
            confirmed_risky,
        };
        self.call(wire_chat::method::MENTION_INJECT, to_params(&params)?)
            .map(drop)
    }

    pub fn chat_search(
        &mut self,
        query: &str,
        room: Option<&wire_chat::RoomRef>,
        limit: Option<u32>,
    ) -> io::Result<Vec<wire_chat::ChatMessage>> {
        let params = wire_chat::SearchParams {
            query: query.into(),
            room: room.cloned(),
            limit,
        };
        from_value(self.call(wire_chat::method::SEARCH, to_params(&params)?)?)
    }

    /// Turns this connection into a chat push stream; open another `Client` for further calls.
    pub fn chat_subscribe(mut self) -> io::Result<ChatStream> {
        self.call(wire_chat::method::SUBSCRIBE, Value::Null)?;
        Ok(ChatStream {
            stream: self.stream,
        })
    }

    /// Like `chat_subscribe`, and the runner also sends live tool activity (`ChatStream::recv_item`).
    pub fn chat_subscribe_activity(mut self) -> io::Result<ChatStream> {
        self.call(
            wire_chat::method::SUBSCRIBE,
            serde_json::json!({"activity": true}),
        )?;
        Ok(ChatStream {
            stream: self.stream,
        })
    }

    /// Turns this connection into an attach stream; open another `Client` for further calls.
    pub fn attach(mut self, ids: &[String]) -> io::Result<AttachStream> {
        self.call(method::ATTACH_OPEN, to_params(&attach_params(ids))?)?;
        let writer = AttachWriter {
            inner: Arc::new(Mutex::new(WriterState {
                stream: self.stream.try_clone()?,
                next_id: 1 << 32,
            })),
        };
        Ok(AttachStream {
            reader: AttachReader {
                stream: self.stream,
            },
            writer,
        })
    }
}

pub struct ChatStream {
    stream: UnixStream,
}

pub struct ChatCloser(UnixStream);

impl ChatCloser {
    pub fn close(&self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

impl ChatStream {
    pub fn closer(&self) -> io::Result<ChatCloser> {
        Ok(ChatCloser(self.stream.try_clone()?))
    }

    pub fn recv(&mut self) -> io::Result<Option<wire_chat::ChatMessage>> {
        loop {
            match self.recv_item()? {
                None => return Ok(None),
                Some(ChatItem::Message(m)) => return Ok(Some(*m)),
                Some(ChatItem::Activity(_)) => {}
            }
        }
    }

    pub fn recv_item(&mut self) -> io::Result<Option<ChatItem>> {
        loop {
            match read_frame(&mut &self.stream)? {
                None => return Ok(None),
                Some(Frame::Json(v)) => match from_value::<ServerMsg>(v)? {
                    ServerMsg::Chat(push) => {
                        return from_value::<wire_chat::ChatPush>(push)
                            .map(|p| Some(ChatItem::Message(Box::new(p.message))))
                    }
                    ServerMsg::ChatActivity(a) => {
                        return from_value::<wire_chat::ChatActivity>(a)
                            .map(|a| Some(ChatItem::Activity(a)))
                    }
                    ServerMsg::Closed { .. } => return Ok(None),
                    _ => {}
                },
                Some(Frame::Bin(_)) => return Err(bad("unexpected binary frame")),
            }
        }
    }
}

pub enum ChatItem {
    Message(Box<wire_chat::ChatMessage>),
    Activity(wire_chat::ChatActivity),
}

pub struct AttachReader {
    stream: UnixStream,
}

impl AttachReader {
    pub fn recv(&mut self) -> io::Result<Option<ServerMsg>> {
        match read_frame(&mut &self.stream)? {
            None => Ok(None),
            Some(Frame::Json(v)) => from_value(v).map(Some),
            Some(Frame::Bin(_)) => Err(bad("unexpected binary frame")),
        }
    }
}

struct WriterState {
    stream: UnixStream,
    next_id: u64,
}

#[derive(Clone)]
pub struct AttachWriter {
    inner: Arc<Mutex<WriterState>>,
}

impl AttachWriter {
    fn with<R>(&self, f: impl FnOnce(&mut WriterState) -> io::Result<R>) -> io::Result<R> {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut st)
    }

    fn msg(&self, msg: ClientMsg) -> io::Result<()> {
        self.with(|st| write_json(&mut st.stream, &msg))
    }

    pub fn input(&self, id: &str, bytes: &[u8]) -> io::Result<()> {
        self.with(|st| {
            for chunk in bytes.chunks(MAX_INPUT) {
                let frame = Frame::Bin(BinFrame {
                    tag: TAG_INPUT,
                    session: id.into(),
                    data: chunk.to_vec(),
                });
                write_frame(&mut st.stream, &frame)?;
            }
            Ok(())
        })
    }

    pub fn attention(&self, session: Option<&str>, window: bool) -> io::Result<()> {
        self.msg(ClientMsg::Attention(Attention {
            session: session.map(str::to_string),
            window,
        }))
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> io::Result<()> {
        self.msg(ClientMsg::Resize(Resize {
            session: id.into(),
            cols,
            rows,
        }))
    }

    pub fn scroll(&self, id: &str, offset: u32) -> io::Result<()> {
        self.msg(ClientMsg::Scroll(Scroll {
            session: id.into(),
            offset,
        }))
    }

    pub fn focus(&self, id: &str) -> io::Result<()> {
        self.msg(ClientMsg::Focus(Focus { session: id.into() }))
    }

    pub fn set_sessions(&self, ids: &[String]) -> io::Result<()> {
        self.with(|st| {
            st.next_id += 1;
            let msg = ClientMsg::Request(Request {
                id: st.next_id,
                method: method::ATTACH_SET.into(),
                params: to_params(&attach_params(ids))?,
            });
            write_json(&mut st.stream, &msg)
        })
    }

    pub fn detach(&self) -> io::Result<()> {
        self.msg(ClientMsg::Detach)
    }
}

pub struct AttachStream {
    reader: AttachReader,
    writer: AttachWriter,
}

impl AttachStream {
    pub fn split(self) -> (AttachReader, AttachWriter) {
        (self.reader, self.writer)
    }

    pub fn recv(&mut self) -> io::Result<Option<ServerMsg>> {
        self.reader.recv()
    }

    pub fn writer(&self) -> AttachWriter {
        self.writer.clone()
    }

    pub fn input(&self, id: &str, bytes: &[u8]) -> io::Result<()> {
        self.writer.input(id, bytes)
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> io::Result<()> {
        self.writer.resize(id, cols, rows)
    }

    pub fn scroll(&self, id: &str, offset: u32) -> io::Result<()> {
        self.writer.scroll(id, offset)
    }

    pub fn set_sessions(&self, ids: &[String]) -> io::Result<()> {
        self.writer.set_sessions(ids)
    }

    pub fn detach(&self) -> io::Result<()> {
        self.writer.detach()
    }
}

pub fn parse_event(msg: &ServerMsg) -> Option<EventMsg> {
    msg.event()
}

#[derive(Default)]
pub struct ScreenCache {
    screens: HashMap<String, Snapshot>,
}

impl ScreenCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies a `Screen` push; returns the session it changed.
    pub fn apply(&mut self, msg: &ServerMsg) -> Option<String> {
        let ServerMsg::Screen(v) = msg else {
            return None;
        };
        let push: ScreenPush = serde_json::from_value(v.clone()).ok()?;
        self.apply_push(push)
    }

    pub fn apply_push(&mut self, push: ScreenPush) -> Option<String> {
        if push.full {
            let mut snap = push.snapshot?;
            let rows = snap.rows as usize;
            if snap.lines.len() < rows {
                snap.lines.resize(rows, Line { spans: Vec::new() });
            }
            self.screens.insert(push.session.clone(), snap);
            return Some(push.session);
        }
        let snap = self.screens.get_mut(&push.session)?;
        for (i, line) in push.lines {
            if i >= snap.lines.len() {
                snap.lines.resize(i + 1, Line { spans: Vec::new() });
            }
            snap.lines[i] = line;
        }
        snap.cursor = push.cursor;
        if let Some(m) = push.modes {
            snap.modes = m;
        }
        snap.scroll_offset = push.scroll_offset;
        snap.scroll_max = push.scroll_max;
        Some(push.session)
    }

    pub fn snapshot(&self, id: &str) -> Option<&Snapshot> {
        self.screens.get(id)
    }

    pub fn remove(&mut self, id: &str) {
        self.screens.remove(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_chat_stream_yields_chat_pushes_and_skips_unknown_ones() {
        let (a, b) = UnixStream::pair().unwrap();
        let mut w = &a;
        write_json(&mut w, &json!({"type": "future_thing", "x": 1})).unwrap();
        let message = json!({
            "v": 1, "id": "m_0190a1b2c3d4aabbccddeeff00112233",
            "room": {"kind": "manager", "machine": "mx_0123456789abcdef"},
            "author": {"kind": "owner", "id": "owner"},
            "ts_ms": 1, "kind": "text", "body_md": "hello"
        });
        write_json(&mut w, &json!({"type": "chat", "message": message})).unwrap();
        write_json(&mut w, &json!({"type": "closed", "reason": "bye"})).unwrap();
        let mut stream = ChatStream { stream: b };
        assert_eq!(stream.recv().unwrap().unwrap().body_md, "hello");
        assert!(stream.recv().unwrap().is_none());
    }

    #[test]
    fn the_plain_chat_stream_skips_activity_and_recv_item_yields_it() {
        let (a, b) = UnixStream::pair().unwrap();
        let mut w = &a;
        let activity = json!({
            "type": "chat_activity", "v": 1,
            "room": {"kind": "manager", "machine": "mx_0123456789abcdef"},
            "state": "working", "current": "Bash: ls", "used": []
        });
        write_json(&mut w, &activity).unwrap();
        write_json(&mut w, &activity).unwrap();
        write_json(&mut w, &json!({"type": "closed", "reason": "bye"})).unwrap();
        let mut stream = ChatStream { stream: b };
        match stream.recv_item().unwrap() {
            Some(ChatItem::Activity(x)) => assert_eq!(x.current.as_deref(), Some("Bash: ls")),
            _ => panic!("activity expected"),
        }
        assert!(stream.recv().unwrap().is_none());
    }
}
