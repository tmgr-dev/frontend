use serde_json::{json, Value};
use sha2::Digest;
use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tmgr_ipc::api::{
    Origin, RestoredRun, RunCreateReq, SessionInfo, ShellCreateParams, State, StateKind,
};
use tmgr_ipc::proto::ServerMsg;
use tmgr_link::attach::{self, Incoming, Outgoing};
use tmgr_link::audit::Audit;
use tmgr_link::proto::{self, Channel, Framed, Timed, MAX_FRAME};
use tmgr_link::registry::Probe;
use tmgr_link::runner::{AttachRecv, AttachSession, Backend, BackendError, OriginKilled};
use tmgr_link::scope::Scope;
use tmgr_link::store::{Leader, Paths, Store};
use tmgr_link::taskref::LocalRefs;
use tmgr_link::worker::{serve_with, Env, Limits, Runtime};

const E1: &str = "0123456789abcdef0123456789abcdef";
const E2: &str = "fedcba9876543210fedcba9876543210";
const E3: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[derive(Default)]
struct FakeState {
    sessions: Vec<SessionInfo>,
    calls: Vec<String>,
    creates: Vec<RunCreateReq>,
    sends: Vec<(String, String)>,
    busy: bool,
    attach: VecDeque<ServerMsg>,
    attach_resizes: Vec<(u16, u16)>,
    attach_sizes: Vec<Option<(u16, u16)>>,
    exit_on: Option<&'static str>,
    lose_create_reply: bool,
    link_changed_once: bool,
    revoke_fails: bool,
    unconfirmed: Vec<String>,
    busy_creates: u32,
    fence_wait_ms: Option<u64>,
    deadline: Option<Instant>,
    list_delay_ms: u64,
    create_delay_ms: u64,
    bump_on_changed: Option<Paths>,
    fence_free_during_revoke: Option<bool>,
    fence_path: Option<std::path::PathBuf>,
    revoke_noop: bool,
    revokes: Vec<(String, u64)>,
    refuse_create: Option<&'static str>,
    refuse_rename: Option<&'static str>,
    refuse_paste: Option<&'static str>,
    pastes: Vec<(String, Vec<u8>, String, bool)>,
    next: u32,
    reports_modes: bool,
    shell_supported: bool,
    remote_off_on_list: Option<Paths>,
    remote_off_skip: u32,
    place_outside: Option<String>,
    shell_creates: Vec<ShellCreateParams>,
    shell_kills: Vec<(String, String)>,
    shell_attach_origins: Vec<Origin>,
    attach_inputs: Vec<Vec<u8>>,
    break_audit_on_shell_create: Option<Paths>,
    fail_shell_kill: bool,
    kill_leaves_shell_alive: bool,
    bump_generation_on_kill: Option<Paths>,
    hide_after_kill: bool,
    lists_after_kill: u32,
    refuse_shell_create: Option<&'static str>,
    lose_shell_create_reply: bool,
    resumes: Vec<(String, Origin, u16, u16)>,
    forks: Vec<(String, Origin, Option<String>)>,
    no_resume_cap: bool,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<FakeState>>);

impl Fake {
    fn calls(&self) -> Vec<String> {
        self.0.lock().unwrap().calls.clone()
    }

    fn called(&self, name: &str) -> usize {
        self.calls().iter().filter(|c| *c == name).count()
    }

    fn exit(&self, id: &str) {
        let mut s = self.0.lock().unwrap();
        for sess in s.sessions.iter_mut().filter(|x| x.id == id) {
            sess.state.kind = StateKind::Exited;
        }
    }

    fn push(&self, msg: ServerMsg) {
        self.0.lock().unwrap().attach.push_back(msg);
    }
}

fn info(id: &str, req: &RunCreateReq) -> SessionInfo {
    SessionInfo {
        kind: None,
        program_status: None,
        shell: None,
        manager: false,
        team: None,
        agent_session_id: None,
        limit: None,
        handoff_from: None,
        managed: false,
        id: id.into(),
        name: req.name.clone().unwrap_or_default(),
        argv: vec!["/usr/bin/true".into(), "--secret-flag".into()],
        cwd: req.cwd.clone(),
        profile: Some(req.profile.clone()),
        state: State {
            kind: StateKind::Working,
            since_ms: 10,
            detail: None,
            exit_code: None,
        },
        created_ms: tmgr_link::ownership::now_ms(),
        cols: req.cols,
        rows: req.rows,
        shim_pid: 4242,
        child_pid: 4243,
        task: req.task,
        bundle_sha256: None,
        origin: req.origin.clone(),
        permission_mode: None,
        resumed_from: None,
        human_s: None,
        no_sandbox: false,
        checkpoints: None,
        permission_cards: false,
    }
}

impl Backend for Fake {
    fn reports_modes(&self) -> bool {
        self.0.lock().unwrap().reports_modes
    }

    fn shell_supported(&self) -> bool {
        self.0.lock().unwrap().shell_supported
    }

    fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.0.lock().unwrap().deadline = deadline;
    }

    fn list(&mut self) -> Result<Vec<SessionInfo>, BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("sessions.list".into());
        if s.remote_off_skip > 0 {
            s.remote_off_skip -= 1;
        } else if let Some(paths) = s.remote_off_on_list.take() {
            Store::update(&paths, |st| {
                let scope = &mut st.leaders.get_mut("laptop").unwrap().scope;
                scope.remote_control = false;
                scope.include_bypass = false;
                Ok(())
            })
            .unwrap();
        }
        if s.list_delay_ms > 0 {
            let delay = Duration::from_millis(s.list_delay_ms);
            let limit = s.deadline.map_or(Duration::from_secs(3600), |d| {
                d.saturating_duration_since(Instant::now())
            });
            std::thread::sleep(delay.min(limit));
            if delay > limit {
                return Err(BackendError::Unavailable("timed out".into()));
            }
        }
        Ok(s.sessions.clone())
    }

    fn create_run(&mut self, req: &RunCreateReq) -> Result<SessionInfo, BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("runs.create".into());
        if let (Some(ms), Some(path)) = (s.fence_wait_ms, s.fence_path.clone()) {
            let f = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)
                .unwrap();
            let end = std::time::Instant::now() + Duration::from_millis(ms);
            while f.try_lock_shared().is_err() {
                if std::time::Instant::now() >= end {
                    return Err(BackendError::Busy);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        if s.busy_creates > 0 {
            s.busy_creates -= 1;
            return Err(BackendError::Busy);
        }
        if s.create_delay_ms > 0 {
            let delay = Duration::from_millis(s.create_delay_ms);
            let limit = s.deadline.map_or(Duration::from_secs(3600), |d| {
                d.saturating_duration_since(Instant::now())
            });
            std::thread::sleep(delay.min(limit));
            if delay > limit {
                return Err(BackendError::Unavailable("timed out".into()));
            }
        }
        if std::mem::take(&mut s.link_changed_once) {
            if let Some(paths) = s.bump_on_changed.clone() {
                Store::update(&paths, |st| {
                    st.generations.insert("laptop".into(), 9);
                    Ok(())
                })
                .unwrap();
            }
            return Err(BackendError::Refused {
                code: "forbidden".into(),
                message: "link changed; re-request".into(),
            });
        }
        if let Some(code) = s.refuse_create {
            return Err(BackendError::Refused {
                code: code.into(),
                message: "no".into(),
            });
        }
        s.creates.push(req.clone());
        s.next += 1;
        let mut i = info(&format!("s_run{:06}", s.next), req);
        if let Some(cwd) = s.place_outside.clone() {
            i.cwd = cwd;
        }
        s.sessions.push(i.clone());
        if s.lose_create_reply {
            return Err(BackendError::Unavailable("connection lost".into()));
        }
        Ok(i)
    }

    fn kill(&mut self, id: &str, signal: &str) -> Result<(), BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("sessions.kill".into());
        if s.exit_on == Some(signal) || s.exit_on.is_none() {
            for sess in s.sessions.iter_mut().filter(|x| x.id == id) {
                sess.state.kind = StateKind::Exited;
            }
        }
        Ok(())
    }

    fn origin_revoke(&mut self, link: &str, generation: u64) -> Result<OriginKilled, BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("origin.revoke".into());
        if let Some(path) = s.fence_path.clone() {
            let f = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)
                .unwrap();
            s.fence_free_during_revoke = Some(f.try_lock_shared().is_ok());
        }
        s.revokes.push((link.to_string(), generation));
        if s.revoke_fails {
            return Err(BackendError::Unavailable("gone".into()));
        }
        if s.revoke_noop {
            return Ok(OriginKilled::default());
        }
        let mut killed = 0;
        for sess in s.sessions.iter_mut() {
            let hit = sess
                .origin
                .as_ref()
                .is_some_and(|o| o.link == link && o.generation <= generation);
            if hit && sess.state.kind != StateKind::Exited {
                sess.state.kind = StateKind::Exited;
                killed += 1;
            }
        }
        Ok(OriginKilled {
            killed,
            unconfirmed: s.unconfirmed.clone(),
        })
    }

    fn remove(&mut self, id: &str) -> Result<(), BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("sessions.remove".into());
        s.sessions.retain(|x| x.id != id);
        Ok(())
    }

    fn rename(&mut self, id: &str, name: &str) -> Result<(), BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("sessions.rename".into());
        if let Some(code) = s.refuse_rename {
            return Err(BackendError::Refused {
                code: code.into(),
                message: "no".into(),
            });
        }
        if s.sessions.iter().any(|x| x.id != id && x.name == name) {
            return Err(BackendError::Refused {
                code: "conflict".into(),
                message: "taken".into(),
            });
        }
        for sess in s.sessions.iter_mut().filter(|x| x.id == id) {
            sess.name = name.into();
        }
        Ok(())
    }

    fn paste_image(
        &mut self,
        id: &str,
        image: &[u8],
        ext: &str,
        bracketed: bool,
    ) -> Result<(), BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("sessions.paste_image".into());
        if let Some(code) = s.refuse_paste {
            return Err(BackendError::Refused {
                code: code.into(),
                message: "no".into(),
            });
        }
        s.pastes
            .push((id.into(), image.to_vec(), ext.into(), bracketed));
        Ok(())
    }

    fn send(&mut self, id: &str, text: &str) -> Result<(), BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("sessions.send".into());
        if s.busy {
            return Err(BackendError::Busy);
        }
        s.sends.push((id.into(), text.into()));
        Ok(())
    }

    fn resume(
        &mut self,
        id: &str,
        origin: &Origin,
        cols: u16,
        rows: u16,
    ) -> Result<RestoredRun, BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("sessions.resume".into());
        if s.no_resume_cap {
            return Err(BackendError::Refused {
                code: "unsupported".into(),
                message: "the tmgr runner on this machine is older than its tmgr; restart it (tmgr runner restart) to use this".into(),
            });
        }
        s.resumes.push((id.into(), origin.clone(), cols, rows));
        let Some(pos) = s.sessions.iter().position(|x| x.id == id) else {
            return Err(BackendError::NotFound);
        };
        if s.sessions[pos].state.kind != StateKind::Exited {
            return Err(BackendError::Busy);
        }
        let mut next = s.sessions.remove(pos);
        s.next += 1;
        next.id = format!("s_rsm{:06}", s.next);
        next.state.kind = StateKind::Working;
        next.origin = Some(origin.clone());
        s.sessions.push(next.clone());
        Ok(RestoredRun {
            session: next,
            resumed: true,
            via: None,
        })
    }

    fn fork(
        &mut self,
        id: &str,
        origin: &Origin,
        name: Option<&str>,
        _cols: u16,
        _rows: u16,
    ) -> Result<RestoredRun, BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("sessions.fork".into());
        if s.no_resume_cap {
            return Err(BackendError::Refused {
                code: "unsupported".into(),
                message: "old runner".into(),
            });
        }
        s.forks
            .push((id.into(), origin.clone(), name.map(str::to_string)));
        let Some(mut next) = s.sessions.iter().find(|x| x.id == id).cloned() else {
            return Err(BackendError::NotFound);
        };
        s.next += 1;
        next.id = format!("s_frk{:06}", s.next);
        next.state.kind = StateKind::Working;
        next.origin = Some(origin.clone());
        s.sessions.push(next.clone());
        Ok(RestoredRun {
            session: next,
            resumed: false,
            via: None,
        })
    }

    fn shell_create(&mut self, req: &ShellCreateParams) -> Result<SessionInfo, BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("shell.create".into());
        if let Some(code) = s.refuse_shell_create {
            return Err(BackendError::Refused {
                code: code.into(),
                message: "no".into(),
            });
        }
        s.shell_creates.push(req.clone());
        if let Some(paths) = s.break_audit_on_shell_create.clone() {
            use std::os::unix::fs::PermissionsExt;
            for e in std::fs::read_dir(paths.audit_dir()).unwrap() {
                let p = e.unwrap().path();
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o000)).unwrap();
            }
        }
        s.next += 1;
        let id = format!("s_shl{:06}", s.next);
        let i = shell_info(&id, &req.cwd.to_string_lossy(), req.origin.clone());
        s.sessions.push(i.clone());
        if s.lose_shell_create_reply {
            return Err(BackendError::Unavailable("connection reset".into()));
        }
        Ok(i)
    }

    fn shell_list(&mut self, origin: &Origin) -> Result<Vec<SessionInfo>, BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("shell.list".into());
        if !s.shell_kills.is_empty() {
            s.lists_after_kill += 1;
        }
        if s.hide_after_kill && !s.shell_kills.is_empty() {
            return Ok(Vec::new());
        }
        Ok(s.sessions
            .iter()
            .filter(|x| {
                x.kind.is_none() || x.origin.as_ref().is_some_and(|o| o.link == origin.link)
            })
            .cloned()
            .collect())
    }

    fn shell_kill(&mut self, id: &str, signal: &str, _origin: &Origin) -> Result<(), BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("shell.kill".into());
        s.shell_kills.push((id.into(), signal.into()));
        if s.fail_shell_kill {
            return Err(BackendError::Unavailable("gone".into()));
        }
        if let Some(paths) = s.bump_generation_on_kill.clone() {
            Store::update(&paths, |st| {
                st.generations.insert("laptop".into(), 99);
                Ok(())
            })
            .unwrap();
        }
        if signal == "kill" && !s.kill_leaves_shell_alive {
            s.sessions.retain(|x| x.id != id);
        }
        Ok(())
    }

    fn shell_attach(
        &mut self,
        _id: &str,
        _size: Option<(u16, u16)>,
        origin: &Origin,
    ) -> Result<Box<dyn AttachSession>, BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("shell.attach".into());
        s.shell_attach_origins.push(origin.clone());
        drop(s);
        Ok(Box::new(FakeAttach(self.0.clone())))
    }

    fn attach(
        &mut self,
        _id: &str,
        size: Option<(u16, u16)>,
    ) -> Result<Box<dyn AttachSession>, BackendError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push("attach.open".into());
        s.attach_sizes.push(size);
        drop(s);
        Ok(Box::new(FakeAttach(self.0.clone())))
    }
}

struct FakeAttach(Arc<Mutex<FakeState>>);

impl AttachSession for FakeAttach {
    fn recv(&mut self, wait: Duration) -> AttachRecv {
        if let Some(m) = self.0.lock().unwrap().attach.pop_front() {
            return AttachRecv::Msg(Box::new(m));
        }
        std::thread::sleep(wait.min(Duration::from_millis(5)));
        AttachRecv::Idle
    }

    fn resize(&mut self, cols: u16, rows: u16) -> Result<(), BackendError> {
        self.0.lock().unwrap().attach_resizes.push((cols, rows));
        Ok(())
    }

    fn scroll(&mut self, _offset: u32) -> Result<(), BackendError> {
        Ok(())
    }

    fn input(&mut self, bytes: &[u8]) -> Result<(), BackendError> {
        self.0.lock().unwrap().attach_inputs.push(bytes.to_vec());
        Ok(())
    }

    fn detach(&mut self) {}
}

fn shell_info(id: &str, cwd: &str, origin: Option<Origin>) -> SessionInfo {
    serde_json::from_value(json!({
        "id": id, "name": "shell", "argv": ["/bin/zsh", "-l"], "cwd": cwd,
        "state": {"kind": "working", "since_ms": 1},
        "created_ms": 1, "cols": 80, "rows": 24, "shim_pid": 1, "child_pid": 2,
        "kind": "shell", "origin": origin,
    }))
    .unwrap()
}

struct World {
    _d: tempfile::TempDir,
    paths: Paths,
    repo: String,
    outside: String,
}

fn scope(repo: &str, input: bool) -> Scope {
    Scope {
        repos: vec![repo.to_string()],
        agents: vec!["codex".into()],
        models: vec![],
        max: 2,
        from: vec![],
        allow_attach_input: input,
        ..Default::default()
    }
}

fn world() -> World {
    let d = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(d.path()).unwrap();
    let paths = Paths::under(&root);
    let repo = root.join("repo");
    let outside = root.join("outside");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(&outside).unwrap();
    let repo = repo.to_str().unwrap().to_string();
    let outside = outside.to_str().unwrap().to_string();
    Store::update(&paths, |s| {
        for (name, enr) in [("laptop", E1), ("phone", E2)] {
            s.leaders.insert(
                name.into(),
                Leader {
                    key: "AAAA".into(),
                    fingerprint: format!("SHA256:{name}"),
                    added: "2026-10-13T00:00:00Z".into(),
                    scope: scope(&repo, false),
                    enrollment: enr.into(),
                    authorized_keys: String::new(),
                    chat_leader_machine: None,
                },
            );
        }
        Ok(())
    })
    .unwrap();
    World {
        _d: d,
        paths,
        repo,
        outside,
    }
}

impl World {
    fn set_scope(&self, name: &str, f: impl FnOnce(&mut Scope)) {
        Store::update(&self.paths, |s| {
            f(&mut s.leaders.get_mut(name).unwrap().scope);
            Ok(())
        })
        .unwrap();
    }

    fn audit(&self) -> Vec<Value> {
        Audit::new(&self.paths.audit_dir()).tail(500).unwrap()
    }
}

fn env() -> Env {
    Env {
        ssh_connection: Some("192.0.2.5 5555 192.0.2.1 22".into()),
        original_command: None,
    }
}

fn frames(items: &[Value]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in items {
        let b = serde_json::to_vec(v).unwrap();
        out.extend_from_slice(&(b.len() as u32).to_be_bytes());
        out.extend_from_slice(&b);
    }
    out
}

fn session(w: &World, name: &str, enr: &str, fake: &Fake, items: &[Value]) -> Vec<Value> {
    session_with(w, name, enr, fake, items, &tmgr_link::worker::NoTitles)
}

fn session_with(
    w: &World,
    name: &str,
    enr: &str,
    fake: &Fake,
    items: &[Value],
    titles: &dyn tmgr_link::worker::Titles,
) -> Vec<Value> {
    let mut out = Vec::new();
    {
        let connect = |_d: Option<Instant>| Ok(Box::new(fake.clone()) as Box<dyn Backend>);
        let rt = Runtime {
            connect: &connect,
            resolver: &LocalRefs,
            titles,
            enroll: None,
        };
        let mut chan = Framed::new(Cursor::new(frames(items)), &mut out);
        let _ = serve_with(
            &w.paths,
            name,
            enr,
            &env(),
            &mut chan,
            &Limits::default(),
            &rt,
        );
    }
    let mut replies = Vec::new();
    let mut cur = Cursor::new(out);
    while let Ok(Some(frame)) = proto::read_frame(&mut cur, MAX_FRAME) {
        replies.push(serde_json::from_slice(&frame).unwrap());
    }
    replies
}

fn create(w: &World, extra: Value) -> Value {
    let mut p = json!({"task":"w1:7","repo":w.repo,"agent":"codex"});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    json!({"id":1,"method":"runs.create","params":p})
}

fn run_id(reply: &Value) -> String {
    reply["result"]["id"].as_str().unwrap().to_string()
}

#[test]
fn a_create_reaches_only_the_profile_based_runner_call() {
    let w = world();
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[create(&w, json!({"model":"m1"}))],
    );
    assert!(r[0]["result"]["id"].is_string(), "{:?}", r[0]);
    assert_eq!(fake.calls(), ["sessions.list", "runs.create"]);
    let s = fake.0.lock().unwrap();
    let req = &s.creates[0];
    assert_eq!(req.profile, "codex");
    assert_eq!(req.cwd, w.repo);
    assert_eq!(req.model.as_deref(), Some("m1"));
    let t = req.task.unwrap();
    assert_eq!((t.workspace_id, t.task_id), (-1, 7));
    assert!(req.name.as_deref().unwrap().starts_with("link-laptop-"));
    let shown = r[0].to_string();
    assert!(!shown.contains("secret-flag") && !shown.contains("4242"));
}

#[test]
fn the_single_repo_of_a_scope_is_the_default() {
    let w = world();
    let fake = Fake::default();
    let req = json!({"id":1,"method":"runs.create","params":{"task":"w1:7","agent":"codex"}});
    let r = session(&w, "laptop", E1, &fake, &[req]);
    assert!(r[0]["result"]["id"].is_string(), "{:?}", r[0]);
    assert_eq!(fake.0.lock().unwrap().creates[0].cwd, w.repo);
}

#[test]
fn nothing_outside_the_scope_reaches_the_runner() {
    let w = world();
    std::os::unix::fs::symlink(&w.outside, format!("{}/escape", w.repo)).unwrap();
    let fake = Fake::default();
    let dotdot = format!("{}/../outside", w.repo);
    let cases = [
        create(&w, json!({"repo": w.outside})),
        create(&w, json!({"repo": dotdot})),
        create(&w, json!({"repo": format!("{}/escape", w.repo)})),
        create(&w, json!({"repo": "/nonexistent-dir-x"})),
        create(&w, json!({"repo": "relative"})),
        create(&w, json!({"agent": "claude-code"})),
        create(&w, json!({"agent": "../codex"})),
        create(&w, json!({"mode": "bypass"})),
        create(&w, json!({"mode": "yolo"})),
        create(&w, json!({"on": "spark"})),
        create(&w, json!({"task": "TM-512"})),
        create(&w, json!({"task": "#8974"})),
        create(&w, json!({"task": "w0:1"})),
        create(&w, json!({"task": "w1:7", "task_hash": "ab"})),
        create(&w, json!({"task_hash": "a".repeat(64)})),
    ];
    let r = session(&w, "laptop", E1, &fake, &cases);
    assert_eq!(r.len(), cases.len());
    for (i, rep) in r.iter().enumerate() {
        assert!(rep["error"].is_string(), "case {i}: {rep}");
    }
    assert_eq!(fake.called("runs.create"), 0, "{:?}", fake.calls());
    assert_eq!(fake.called("sessions.list"), 0);
    let decisions: Vec<_> = w
        .audit()
        .iter()
        .filter(|e| e["event"] == "worker.request")
        .map(|e| e["decision"].as_str().unwrap().to_string())
        .collect();
    assert!(decisions.iter().all(|d| d == "rejected"), "{decisions:?}");
}

#[test]
fn a_model_outside_the_allowlist_is_refused_and_an_allowed_one_passes() {
    let w = world();
    w.set_scope("laptop", |s| s.models = vec!["m1".into()]);
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            create(&w, json!({"model":"m2"})),
            create(&w, json!({})),
            create(&w, json!({"model":"m1"})),
        ],
    );
    assert_eq!(r[0]["error"], "forbidden");
    assert_eq!(r[1]["error"], "forbidden");
    assert!(r[2]["result"]["id"].is_string());
    assert_eq!(fake.called("runs.create"), 1);
}

#[test]
fn raw_argv_and_foreign_parameters_cannot_be_smuggled() {
    let w = world();
    let fake = Fake::default();
    let mut items = Vec::new();
    for key in [
        "argv", "cmd", "command", "cwd", "env", "profile", "text", "prompt", "name", "cols",
        "env_pass",
    ] {
        items.push(create(&w, json!({ key: "x" })));
    }
    items.push(
        json!({"id":9,"method":"sessions.create","params":{"argv":["/bin/sh"],"cwd":w.repo}}),
    );
    items.push(json!({"id":10,"method":"sessions.send","params":{"id":"s_x","text":"rm"}}));
    let r = session(&w, "laptop", E1, &fake, &items);
    for rep in &r {
        assert!(
            ["bad_params", "forbidden", "unknown_method"].contains(&rep["error"].as_str().unwrap()),
            "{rep}"
        );
    }
    assert!(fake.calls().is_empty(), "{:?}", fake.calls());
}

#[test]
fn an_unverifiable_content_hash_is_refused() {
    let w = world();
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[create(&w, json!({"task_hash": "a".repeat(64)}))],
    );
    assert_eq!(r[0]["error"], "forbidden");
    assert!(r[0]["message"]
        .as_str()
        .unwrap()
        .contains("cannot be verified"));
    assert_eq!(fake.called("runs.create"), 0);
}

#[test]
fn the_max_counts_this_links_live_runs_only() {
    let w = world();
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[create(&w, json!({})), create(&w, json!({}))],
    );
    let first = run_id(&r[0]);
    assert!(r[1]["result"]["id"].is_string());
    let third = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    assert_eq!(third[0]["error"], "forbidden");
    assert!(third[0]["message"].as_str().unwrap().contains("max"));
    let other = session(&w, "phone", E2, &fake, &[create(&w, json!({}))]);
    assert!(other[0]["result"]["id"].is_string());
    fake.exit(&first);
    let again = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    assert!(again[0]["result"]["id"].is_string(), "{:?}", again[0]);
    assert_eq!(fake.called("runs.create"), 4);
}

#[test]
fn two_links_never_see_or_touch_each_others_runs() {
    let w = world();
    let fake = Fake::default();
    let mine = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&mine[0]);
    let theirs = session(
        &w,
        "phone",
        E2,
        &fake,
        &[create(&w, json!({"task":"w1:8"}))],
    );
    let other = run_id(&theirs[0]);
    let view = session(
        &w,
        "phone",
        E2,
        &fake,
        &[
            json!({"id":1,"method":"runs.list"}),
            json!({"id":2,"method":"runs.get","params":{"run":id}}),
            json!({"id":3,"method":"runs.halt","params":{"run":id}}),
            json!({"id":4,"method":"attach.open","params":{"run":id}}),
        ],
    );
    let ids: Vec<_> = view[0]["result"]["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, std::slice::from_ref(&other));
    for rep in &view[1..] {
        assert_eq!(rep["error"], "not_found", "{rep}");
    }
    assert_eq!(fake.called("sessions.kill"), 0);
    assert_eq!(fake.called("attach.open"), 0);
    let back = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[json!({"id":1,"method":"runs.list"})],
    );
    assert_eq!(back[0]["result"]["runs"].as_array().unwrap().len(), 1);
    assert_eq!(back[0]["result"]["runs"][0]["id"], json!(id));
}

#[test]
fn a_re_enrolled_link_cannot_see_runs_of_its_earlier_enrollment() {
    let w = world();
    let fake = Fake::default();
    let made = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&made[0]);
    Store::update(&w.paths, |s| {
        s.leaders.get_mut("laptop").unwrap().enrollment = E3.into();
        Ok(())
    })
    .unwrap();
    let r = session(
        &w,
        "laptop",
        E3,
        &fake,
        &[
            json!({"id":1,"method":"runs.list"}),
            json!({"id":2,"method":"runs.halt","params":{"run":id}}),
        ],
    );
    assert_eq!(r[0]["result"]["runs"].as_array().unwrap().len(), 0);
    assert_eq!(r[1]["error"], "not_found");
    assert_eq!(fake.called("sessions.kill"), 0);
}

#[test]
fn halt_stops_an_owned_run_and_is_audited() {
    let w = world();
    let fake = Fake::default();
    let made = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&made[0]);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[json!({"id":1,"method":"runs.halt","params":{"run":id}})],
    );
    assert_eq!(r[0]["result"]["signal"], "int");
    assert_eq!(fake.called("sessions.kill"), 1);
    assert!(w.audit().iter().any(|e| e["event"] == "worker.run_halted"));
}

fn rename_req(run: &str, name: &str) -> Value {
    json!({"id":1,"method":"runs.rename","params":{"run":run,"name":name}})
}

#[test]
fn rename_needs_the_attach_input_scope_and_is_audited() {
    let w = world();
    let fake = Fake::default();
    let made = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&made[0]);
    let r = session(&w, "laptop", E1, &fake, &[rename_req(&id, "web")]);
    assert_eq!(r[0]["error"], "forbidden");
    assert_eq!(fake.called("sessions.rename"), 0);
    assert!(w
        .audit()
        .iter()
        .any(|e| { e["method"] == "runs.rename" && e["decision"] == "rejected" }));
    w.set_scope("laptop", |s| s.allow_attach_input = true);
    let r = session(&w, "laptop", E1, &fake, &[rename_req(&id, "  web  ")]);
    assert_eq!(r[0]["result"]["name"], "web");
    assert_eq!(fake.called("sessions.rename"), 1);
    assert_eq!(fake.0.lock().unwrap().sessions[0].name, "web");
    let ev = w.audit();
    assert!(ev.iter().any(|e| {
        e["method"] == "runs.rename"
            && e["decision"] == "accepted"
            && e["args"]["name"] == "  web  "
    }));
    let done = ev
        .iter()
        .find(|e| e["event"] == "worker.run_renamed")
        .unwrap();
    assert_eq!(done["run"], json!(id));
    assert_eq!(done["name"], "web");
}

#[test]
fn rename_refuses_bad_names_foreign_runs_and_runner_conflicts() {
    let w = world();
    w.set_scope("laptop", |s| s.allow_attach_input = true);
    let fake = Fake::default();
    let made = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&made[0]);
    let long = "x".repeat(65);
    for bad in ["", "   ", long.as_str(), "a\u{1b}[31mb", "two\nlines"] {
        let r = session(&w, "laptop", E1, &fake, &[rename_req(&id, bad)]);
        assert_eq!(r[0]["error"], "bad_params", "{bad:?}");
    }
    let ok = "y".repeat(64);
    let r = session(&w, "laptop", E1, &fake, &[rename_req(&id, &ok)]);
    assert_eq!(r[0]["result"]["name"], json!(ok));
    let other = session(&w, "phone", E2, &fake, &[rename_req(&id, "mine")]);
    assert_eq!(other[0]["error"], "not_found");
    assert_eq!(fake.called("sessions.rename"), 1);
    fake.0.lock().unwrap().refuse_rename = Some("unsupported");
    let r = session(&w, "laptop", E1, &fake, &[rename_req(&id, "again")]);
    assert_eq!(r[0]["error"], "unsupported");
}

#[test]
fn a_rename_clash_names_only_sessions_the_link_can_see() {
    let w = world();
    w.set_scope("laptop", |s| s.allow_attach_input = true);
    let fake = Fake::default();
    let made = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&made[0]);
    fake.0
        .lock()
        .unwrap()
        .sessions
        .push(local("s_hidden0001", |s| s.name = "secret-work".into()));
    let r = session(&w, "laptop", E1, &fake, &[rename_req(&id, "secret-work")]);
    assert_eq!(r[0]["error"], "refused");
    assert!(!r[0].to_string().contains("secret-work"));
    let other = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[create(&w, json!({"task": "w1:8"}))],
    );
    let other_id = run_id(&other[0]);
    let other_name = fake
        .0
        .lock()
        .unwrap()
        .sessions
        .iter()
        .find(|s| s.id == other_id)
        .unwrap()
        .name
        .clone();
    let r = session(&w, "laptop", E1, &fake, &[rename_req(&id, &other_name)]);
    assert_eq!(r[0]["error"], "conflict");
}

fn rename_and_paste(run: &str) -> Vec<Value> {
    let img = png(64);
    vec![
        rename_req(run, "viaremote"),
        paste_req(2, run, &img, 0, 64, 64),
    ]
}

#[test]
fn rename_and_paste_on_a_remote_controlled_run_work_and_are_marked_remote() {
    let w = world();
    let fake = fleet(true);
    control(&w, true, false, true);
    let r = session(&w, "laptop", E1, &fake, &rename_and_paste(PLAIN));
    assert_eq!(r[0]["result"]["name"], "viaremote");
    assert_eq!(r[1]["result"]["done"], true);
    assert_eq!(pastes(&fake).len(), 1);
    let ev = w.audit();
    for event in ["worker.run_renamed", "worker.image_pasted"] {
        let e = ev.iter().find(|e| e["event"] == event).unwrap();
        assert_eq!(e["via"], "remote_control", "{event}");
    }
}

#[test]
fn rename_and_paste_on_bypass_sessions_without_include_bypass_look_like_a_missing_run() {
    let w = world();
    let fake = fleet(true);
    control(&w, true, false, true);
    for run in [NOSB, MODE, ARGV, "s_missing0001"] {
        let r = session(&w, "laptop", E1, &fake, &rename_and_paste(run));
        assert!(refused(&r), "{run}: {r:?}");
    }
    assert_eq!(fake.called("sessions.rename"), 0);
    assert!(pastes(&fake).is_empty());
}

#[test]
fn narrowing_the_scope_between_chunks_stops_the_upload_with_nothing_stored() {
    let w = world();
    let fake = fleet(true);
    control(&w, true, false, true);
    {
        let mut st = fake.0.lock().unwrap();
        st.remote_off_on_list = Some(w.paths.clone());
        st.remote_off_skip = 1;
    }
    let img = png(1000);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            paste_req(1, PLAIN, &img, 0, 400, 1000),
            paste_req(2, PLAIN, &img, 400, 600, 1000),
            paste_req(3, PLAIN, &img, 400, 600, 1000),
        ],
    );
    assert_eq!(r[0]["result"]["done"], false);
    assert!(r[1]["error"].is_string(), "{r:?}");
    assert!(r[2]["error"].is_string(), "{r:?}");
    assert!(pastes(&fake).is_empty());
}

fn png(n: usize) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    v.resize(n, 7);
    v
}

fn paste_req(id: u64, run: &str, image: &[u8], offset: usize, len: usize, total: usize) -> Value {
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(&image[offset..offset + len]);
    json!({"id":id,"method":"runs.paste_image","params":{
        "run":run,"total":total,"offset":offset,"data":data,"bracketed":true}})
}

fn whole(run: &str, image: &[u8]) -> Vec<Value> {
    vec![paste_req(1, run, image, 0, image.len(), image.len())]
}

fn pasting() -> (World, Fake, String) {
    let w = world();
    w.set_scope("laptop", |s| s.allow_attach_input = true);
    let fake = Fake::default();
    let made = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&made[0]);
    (w, fake, id)
}

fn pastes(fake: &Fake) -> Vec<(String, Vec<u8>, String, bool)> {
    fake.0.lock().unwrap().pastes.clone()
}

#[test]
fn an_image_paste_needs_the_attach_input_scope_and_is_audited() {
    let w = world();
    let fake = Fake::default();
    let made = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&made[0]);
    let img = png(100);
    let r = session(&w, "laptop", E1, &fake, &whole(&id, &img));
    assert_eq!(r[0]["error"], "forbidden");
    assert!(pastes(&fake).is_empty());
    assert!(w
        .audit()
        .iter()
        .any(|e| { e["method"] == "runs.paste_image" && e["decision"] == "rejected" }));
    w.set_scope("laptop", |s| s.allow_attach_input = true);
    let r = session(&w, "laptop", E1, &fake, &whole(&id, &img));
    assert_eq!(r[0]["result"]["done"], true);
    assert_eq!(
        pastes(&fake),
        [(id.clone(), img.clone(), "png".to_string(), true)]
    );
    let ev = w.audit();
    let done = ev
        .iter()
        .find(|e| e["event"] == "worker.image_pasted")
        .unwrap();
    assert_eq!(done["bytes"], 100);
    assert_eq!(done["type"], "png");
    let digest: String = sha2::Sha256::digest(&img)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(done["sha256"], json!(digest));
    assert_eq!(done["run"], json!(id));
    assert!(ev.iter().any(|e| {
        e["method"] == "runs.paste_image"
            && e["decision"] == "accepted"
            && e["args"]["total"] == 100
    }));
    assert!(!serde_json::to_string(&ev).unwrap().contains("iVBOR"));
}

#[test]
fn a_large_image_arrives_in_chunks_and_is_pasted_once_when_complete() {
    let (w, fake, id) = pasting();
    let img = png(600_000);
    let split = 512 * 1024;
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            paste_req(1, &id, &img, 0, split, img.len()),
            paste_req(2, &id, &img, split, img.len() - split, img.len()),
        ],
    );
    assert_eq!(r[0]["result"]["done"], false);
    assert_eq!(r[0]["result"]["received"], split);
    assert_eq!(r[1]["result"]["done"], true);
    assert_eq!(pastes(&fake).len(), 1);
    assert_eq!(pastes(&fake)[0].1, img);
}

#[test]
fn an_image_over_the_size_cap_is_refused_before_anything_is_kept() {
    let (w, fake, id) = pasting();
    let img = png(64);
    let over = 10 * 1024 * 1024 + 1;
    let mut req = paste_req(1, &id, &img, 0, 64, over);
    req["params"]["total"] = json!(over);
    let r = session(&w, "laptop", E1, &fake, &[req]);
    assert_eq!(r[0]["error"], "bad_params");
    let mut zero = paste_req(1, &id, &img, 0, 64, 64);
    zero["params"]["total"] = json!(0);
    let r = session(&w, "laptop", E1, &fake, &[zero]);
    assert_eq!(r[0]["error"], "bad_params");
    let mut huge = paste_req(1, &id, &img, 0, 64, 64);
    huge["params"]["data"] = json!("A".repeat(800_000));
    let r = session(&w, "laptop", E1, &fake, &[huge]);
    assert_eq!(r[0]["error"], "bad_params");
    assert!(pastes(&fake).is_empty());
}

#[test]
fn only_png_jpeg_gif_and_webp_are_accepted_whatever_the_leader_claims() {
    let (w, fake, id) = pasting();
    let bad: [&[u8]; 5] = [
        b"#!/bin/sh\nrm -rf ~\n  ",
        b"<svg xmlns='x'><script/></svg>",
        b"RIFF\x01\0\0\0WAVEfmt ....",
        b"%PDF-1.7 0000000000000",
        b"BM000000000000000000000",
    ];
    for body in bad {
        let r = session(&w, "laptop", E1, &fake, &whole(&id, body));
        assert_eq!(r[0]["error"], "bad_params", "{body:?}");
    }
    assert!(pastes(&fake).is_empty());
    let good: [(&[u8], &str); 3] = [
        (b"\xff\xd8\xff\xe0JFIFxxxxxxxx", "jpg"),
        (b"GIF89a\x01\0\x01\0xxxxxxxx", "gif"),
        (b"RIFF\x10\0\0\0WEBPVP8 xxxx", "webp"),
    ];
    for (body, ext) in good {
        let r = session(&w, "laptop", E1, &fake, &whole(&id, body));
        assert_eq!(r[0]["result"]["done"], true, "{ext}");
    }
    let kinds: Vec<String> = pastes(&fake).into_iter().map(|p| p.2).collect();
    assert_eq!(kinds, ["jpg", "gif", "webp"]);
}

#[test]
fn a_chunk_out_of_sequence_or_for_another_upload_discards_the_upload() {
    let (w, fake, id) = pasting();
    let img = png(1000);
    let first = paste_req(1, &id, &img, 0, 400, 1000);
    let skip = paste_req(2, &id, &img, 500, 500, 1000);
    let r = session(&w, "laptop", E1, &fake, &[first.clone(), skip]);
    assert_eq!(r[1]["error"], "bad_params");
    let resumed = paste_req(3, &id, &img, 400, 600, 1000);
    let r = session(&w, "laptop", E1, &fake, &[first.clone(), resumed.clone()]);
    assert_eq!(r[1]["result"]["done"], true);
    let other_total = paste_req(4, &id, &img, 400, 500, 900);
    let r = session(&w, "laptop", E1, &fake, &[first.clone(), other_total]);
    assert_eq!(r[1]["error"], "bad_params");
    let halt = json!({"id":5,"method":"runs.get","params":{"run":id}});
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[first.clone(), halt, resumed.clone()],
    );
    assert_eq!(r[2]["error"], "bad_params");
    let r = session(&w, "laptop", E1, &fake, &[resumed]);
    assert_eq!(r[0]["error"], "bad_params");
    assert_eq!(pastes(&fake).len(), 1);
}

#[test]
fn a_foreign_run_a_broken_chunk_and_a_runner_refusal_paste_nothing() {
    let (w, fake, id) = pasting();
    let img = png(100);
    w.set_scope("phone", |s| s.allow_attach_input = true);
    let r = session(&w, "phone", E2, &fake, &whole(&id, &img));
    assert_eq!(r[0]["error"], "not_found");
    let mut broken = paste_req(1, &id, &img, 0, 100, 100);
    broken["params"]["data"] = json!("not base64!!");
    let r = session(&w, "laptop", E1, &fake, &[broken]);
    assert_eq!(r[0]["error"], "bad_params");
    fake.0.lock().unwrap().refuse_paste = Some("unsupported");
    let r = session(&w, "laptop", E1, &fake, &whole(&id, &img));
    assert_eq!(r[0]["error"], "unsupported");
    assert!(pastes(&fake).is_empty());
    assert!(w
        .audit()
        .iter()
        .any(|e| { e["method"] == "runs.paste_image" && e["decision"] == "failed" }));
}

#[test]
fn every_decision_is_audited_with_the_task_and_profile() {
    let w = world();
    let fake = Fake::default();
    let _ = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            create(&w, json!({"persona":"Builder"})),
            create(&w, json!({"agent":"x1"})),
        ],
    );
    let ev = w.audit();
    let accepted = ev
        .iter()
        .find(|e| e["event"] == "worker.request" && e["decision"] == "accepted")
        .unwrap();
    assert_eq!(accepted["args"]["task_ref"], "w1:7");
    assert_eq!(accepted["args"]["agent"], "codex");
    assert_eq!(accepted["args"]["mode"], "default");
    assert_eq!(accepted["args"]["persona"], "Builder");
    let created = ev
        .iter()
        .find(|e| e["event"] == "worker.run_created")
        .unwrap();
    assert_eq!(created["persona"], "Builder");
    assert!(ev
        .iter()
        .any(|e| e["event"] == "worker.request" && e["decision"] == "rejected"));
    assert!(Audit::new(&w.paths.audit_dir()).verify().unwrap().is_ok());
}

struct Live {
    tx: Timed,
    worker: std::thread::JoinHandle<()>,
}

fn live(w: &World, name: &'static str, enr: &'static str, fake: &Fake) -> Live {
    let (w_in_r, l_out_w) = std::io::pipe().unwrap();
    let (l_in_r, w_out_w) = std::io::pipe().unwrap();
    let paths = w.paths.clone();
    let fake = fake.clone();
    let worker = std::thread::spawn(move || {
        let connect = |_d: Option<Instant>| Ok(Box::new(fake.clone()) as Box<dyn Backend>);
        let rt = Runtime {
            connect: &connect,
            resolver: &LocalRefs,
            titles: &tmgr_link::worker::NoTitles,
            enroll: None,
        };
        let mut chan = Timed::spawn(
            w_in_r,
            w_out_w,
            Duration::from_secs(10),
            Duration::from_secs(60),
            MAX_FRAME,
        );
        let _ = serve_with(
            &paths,
            name,
            enr,
            &env(),
            &mut chan,
            &Limits::default(),
            &rt,
        );
    });
    Live {
        tx: Timed::spawn(
            l_in_r,
            l_out_w,
            Duration::from_secs(10),
            Duration::from_secs(60),
            MAX_FRAME,
        ),
        worker,
    }
}

impl Live {
    fn call(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.tx.send(&proto::request(id, method, params)).unwrap();
        let bytes = self.tx.recv().unwrap().expect("a reply");
        serde_json::from_slice(&bytes).unwrap()
    }

    fn next(&mut self, run: &str) -> Option<Incoming> {
        let end = Instant::now() + Duration::from_secs(8);
        while Instant::now() < end {
            match self.tx.poll(Duration::from_millis(50)).unwrap() {
                proto::Poll::Frame(f) => {
                    if let Some(m) = attach::decode_incoming(&f, run).unwrap() {
                        return Some(m);
                    }
                }
                proto::Poll::Idle => {}
                proto::Poll::Closed => return None,
            }
        }
        None
    }

    fn say(&mut self, m: Outgoing) {
        let _ = self.tx.send(&attach::encode_outgoing(&m));
    }

    fn finish(self) {
        drop(self.tx);
        self.worker.join().unwrap();
    }
}

fn screen(run: &str, text: &str) -> ServerMsg {
    ServerMsg::Screen(json!({
        "session": run, "full": true,
        "snapshot": {"r":1,"c":40,"l":[[{"a":{"f":null,"b":null,"x":0},"t":text}]],
                     "cu":[0,1],"m":{"ac":false,"bp":false,"alt":false,"hc":false},"so":0,"sm":0},
        "lines": [], "cursor":[0,1], "modes": null, "scroll_offset":0, "scroll_max":0
    }))
}

fn started(w: &World, fake: &Fake) -> (Live, String) {
    let made = session(w, "laptop", E1, fake, &[create(w, json!({}))]);
    let id = run_id(&made[0]);
    (live(w, "laptop", E1, fake), id)
}

#[test]
fn a_read_only_attach_streams_sanitised_screens_and_hides_other_sessions() {
    let w = world();
    let fake = Fake::default();
    let (mut l, id) = started(&w, &fake);
    let r = l.call(1, "attach.open", json!({"run": id, "cols": 80, "rows": 24}));
    assert_eq!(r["result"]["input"], false);
    assert_eq!(fake.0.lock().unwrap().attach_sizes, [None]);
    fake.push(ServerMsg::Event(json!({
        "session": "s_zzzzzzzzzz",
        "state": {"kind":"blocked","since_ms":1,"detail":"someone else","exit_code":null}
    })));
    fake.push(screen(&id, "\u{1b}]52;c;aGk=\u{7}\u{1b}[2Jhello\u{9b}31m"));
    match l.next(&id).expect("a screen") {
        Incoming::Screen(p) => {
            let t = &p.snapshot.unwrap().lines[0].spans[0].t;
            assert!(
                t.contains("hello") && !t.contains('\u{1b}') && !t.contains('\u{9b}'),
                "{t:?}"
            );
        }
        other => panic!("{other:?}"),
    }
    l.say(Outgoing::Input("rm -rf\r".into()));
    match l.next(&id) {
        Some(Incoming::Closed(why)) => assert!(why.contains("not allowed"), "{why}"),
        other => panic!("{other:?}"),
    }
    l.finish();
    assert!(fake.0.lock().unwrap().sends.is_empty());
    assert_eq!(fake.0.lock().unwrap().attach_resizes.len(), 0);
    let ev = w.audit();
    let open = ev
        .iter()
        .find(|e| e["args"]["run"] == json!(id) && e["method"] == "attach.open")
        .unwrap();
    assert_eq!(open["args"]["mode"], "read-only");
    assert_eq!(open["decision"], "accepted");
    assert!(ev.iter().any(|e| e["event"] == "worker.attach_end"));
}

#[test]
fn input_flows_only_with_the_scope_flag_and_busy_becomes_a_notice() {
    let w = world();
    w.set_scope("laptop", |s| s.allow_attach_input = true);
    let fake = Fake::default();
    let (mut l, id) = started(&w, &fake);
    let r = l.call(1, "attach.open", json!({"run": id}));
    assert_eq!(r["result"]["input"], true);
    assert_eq!(fake.0.lock().unwrap().attach_sizes, [Some((120, 40))]);
    l.say(Outgoing::Input("ls\r".into()));
    l.say(Outgoing::Ping);
    assert_eq!(l.next(&id), Some(Incoming::Pong));
    assert_eq!(
        fake.0.lock().unwrap().sends,
        [(id.clone(), "ls\r".to_string())]
    );
    fake.0.lock().unwrap().busy = true;
    l.say(Outgoing::Input("x".into()));
    match l.next(&id) {
        Some(Incoming::Notice(n)) => assert!(n.contains("not reading"), "{n}"),
        other => panic!("{other:?}"),
    }
    l.say(Outgoing::Resize {
        cols: 100,
        rows: 30,
    });
    l.say(Outgoing::Detach);
    match l.next(&id) {
        Some(Incoming::Closed(why)) => assert_eq!(why, "detached"),
        other => panic!("{other:?}"),
    }
    l.finish();
    assert_eq!(fake.0.lock().unwrap().attach_resizes, [(100, 30)]);
    let ev = w.audit();
    let end = ev
        .iter()
        .find(|e| e["event"] == "worker.attach_end")
        .unwrap();
    assert_eq!(end["input_msgs"], 1);
    assert_eq!(end["mode"], "interactive");
}

#[test]
fn asking_for_read_only_is_honoured_even_when_input_is_allowed() {
    let w = world();
    w.set_scope("laptop", |s| s.allow_attach_input = true);
    let fake = Fake::default();
    let (mut l, id) = started(&w, &fake);
    let r = l.call(1, "attach.open", json!({"run": id, "read_only": true}));
    assert_eq!(r["result"]["input"], false);
    l.say(Outgoing::Input("x".into()));
    assert!(matches!(l.next(&id), Some(Incoming::Closed(_))));
    l.finish();
    assert!(fake.0.lock().unwrap().sends.is_empty());
}

#[test]
fn narrowing_the_scope_mid_stream_stops_input() {
    let w = world();
    w.set_scope("laptop", |s| s.allow_attach_input = true);
    let fake = Fake::default();
    let (mut l, id) = started(&w, &fake);
    l.call(1, "attach.open", json!({"run": id}));
    w.set_scope("laptop", |s| s.allow_attach_input = false);
    l.say(Outgoing::Input("x".into()));
    match l.next(&id) {
        Some(Incoming::Closed(why)) => assert!(why.contains("no longer allowed"), "{why}"),
        other => panic!("{other:?}"),
    }
    l.finish();
    assert!(fake.0.lock().unwrap().sends.is_empty());
}

#[test]
fn revoking_mid_session_refuses_the_next_request_before_the_runner() {
    let w = world();
    let fake = Fake::default();
    let mut l = live(&w, "laptop", E1, &fake);
    let hello = l.call(1, "hello", json!({"protocol": 1}));
    assert_eq!(hello["result"]["role"], "follower");
    tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    let r = l.call(2, "runs.create", create(&w, json!({}))["params"].clone());
    assert_eq!(r["error"], "revoked");
    l.finish();
    assert_eq!(fake.called("runs.create"), 0);
}

#[test]
fn contain_halts_the_runs_of_that_link_only_and_keeps_others() {
    let w = world();
    let fake = Fake::default();
    let a = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let b = session(&w, "phone", E2, &fake, &[create(&w, json!({}))]);
    let (a, b) = (run_id(&a[0]), run_id(&b[0]));
    tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    let mut backend = fake.clone();
    let out = tmgr_link::follower::contain(&w.paths, "laptop", Some(&mut backend), true).unwrap();
    assert_eq!(out.runs_halted, 1);
    let live: Vec<_> = fake
        .0
        .lock()
        .unwrap()
        .sessions
        .iter()
        .filter(|s| s.state.kind != StateKind::Exited)
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(live, std::slice::from_ref(&b));
    assert_ne!(a, b);
    let labels = tmgr_link::ownership::origin_labels(&w.paths);
    assert_eq!(labels[&a], "link:laptop (revoked)");
    assert_eq!(labels[&b], "link:phone");
}

#[test]
fn runs_that_keep_going_after_a_revoke_are_labelled() {
    let w = world();
    let fake = Fake::default();
    let a = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let a = run_id(&a[0]);
    assert_eq!(
        tmgr_link::ownership::origin_label(&w.paths, &a).as_deref(),
        Some("link:laptop")
    );
    tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    let out = tmgr_link::follower::contain(&w.paths, "laptop", None, false).unwrap();
    assert_eq!((out.runs_known, out.runs_halted), (1, 0));
    assert_eq!(fake.called("sessions.kill"), 0);
    assert_eq!(
        tmgr_link::ownership::origin_label(&w.paths, &a).as_deref(),
        Some("link:laptop (revoked)")
    );
}

#[test]
fn a_runner_limit_gets_a_cleanup_message() {
    let w = world();
    let fake = Fake::default();
    fake.0.lock().unwrap().refuse_create = Some("limit");
    let r = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    assert_eq!(r[0]["error"], "limit");
    assert!(r[0]["message"]
        .as_str()
        .unwrap()
        .contains("clean up exited runs"));
}

#[test]
fn the_current_generation_travels_as_the_origin() {
    let w = world();
    Store::update(&w.paths, |s| {
        s.generations.insert("laptop".into(), 7);
        Ok(())
    })
    .unwrap();
    let fake = Fake::default();
    let r = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    assert!(r[0]["result"]["id"].is_string(), "{:?}", r[0]);
    let origin = fake.0.lock().unwrap().creates[0].origin.clone();
    assert_eq!(
        origin,
        Some(Origin {
            link: "laptop".into(),
            generation: 7
        })
    );
}

#[test]
fn a_changed_link_answer_is_retried_once() {
    let w = world();
    let fake = Fake::default();
    fake.0.lock().unwrap().link_changed_once = true;
    let r = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    assert!(r[0]["result"]["id"].is_string(), "{:?}", r[0]);
    assert_eq!(fake.called("runs.create"), 2);
}

#[test]
fn a_run_whose_reply_was_lost_is_adopted_only_by_the_same_enrollment_and_generation() {
    let w = world();
    let fake = Fake::default();
    fake.0.lock().unwrap().lose_create_reply = true;
    let r = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    assert_eq!(r[0]["error"], "not_available");
    fake.0.lock().unwrap().lose_create_reply = false;
    let lost = fake.0.lock().unwrap().sessions[0].id.clone();
    let phone = session(
        &w,
        "phone",
        E2,
        &fake,
        &[json!({"id":1,"method":"runs.list"})],
    );
    assert_eq!(phone[0]["result"]["runs"].as_array().unwrap().len(), 0);
    let list = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[json!({"id":1,"method":"runs.list"})],
    );
    assert_eq!(list[0]["result"]["runs"][0]["id"], json!(lost));
    assert_eq!(list[0]["result"]["runs"][0]["task"], "w1:7");

    let w2 = world();
    let fake2 = Fake::default();
    fake2.0.lock().unwrap().lose_create_reply = true;
    session(&w2, "laptop", E1, &fake2, &[create(&w2, json!({}))]);
    fake2.0.lock().unwrap().lose_create_reply = false;
    Store::update(&w2.paths, |s| {
        s.generations.insert("laptop".into(), 99);
        Ok(())
    })
    .unwrap();
    let later = session(
        &w2,
        "laptop",
        E1,
        &fake2,
        &[json!({"id":1,"method":"runs.list"})],
    );
    assert_eq!(later[0]["result"]["runs"].as_array().unwrap().len(), 0);
}

#[test]
fn contain_with_halt_asks_the_runner_to_kill_by_origin() {
    let w = world();
    let fake = Fake::default();
    let a = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let b = session(&w, "phone", E2, &fake, &[create(&w, json!({}))]);
    let (a, b) = (run_id(&a[0]), run_id(&b[0]));
    tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    let mut backend = fake.clone();
    let out = tmgr_link::follower::contain(&w.paths, "laptop", Some(&mut backend), true).unwrap();
    assert_eq!(out.runs_halted, 1);
    assert_eq!(fake.0.lock().unwrap().revokes[0].0, "laptop");
    assert_eq!(fake.called("sessions.kill"), 0);
    let live: Vec<String> = fake
        .0
        .lock()
        .unwrap()
        .sessions
        .iter()
        .filter(|s| s.state.kind != StateKind::Exited)
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(live, std::slice::from_ref(&b));
    assert_ne!(a, b);
    let mut again = fake.clone();
    let none = tmgr_link::follower::contain(&w.paths, "laptop", Some(&mut again), false).unwrap();
    assert_eq!(none.runs_halted, 0);
    assert_eq!(fake.0.lock().unwrap().revokes.len(), 1);
}

#[test]
fn exited_runs_of_the_link_are_reaped_before_the_next_create() {
    let w = world();
    let fake = Fake::default();
    let r = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let first = run_id(&r[0]);
    let mine_only = session(&w, "phone", E2, &fake, &[create(&w, json!({}))]);
    let theirs = run_id(&mine_only[0]);
    fake.exit(&first);
    fake.exit(&theirs);
    let again = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    assert!(again[0]["result"]["id"].is_string());
    let ids: Vec<String> = fake
        .0
        .lock()
        .unwrap()
        .sessions
        .iter()
        .map(|s| s.id.clone())
        .collect();
    assert!(!ids.contains(&first), "own exited run is removed");
    assert!(ids.contains(&theirs), "another link's exited run stays");
    assert_eq!(fake.called("sessions.remove"), 1);
}

#[test]
fn resizing_after_the_scope_narrowed_closes_the_stream() {
    let w = world();
    w.set_scope("laptop", |s| s.allow_attach_input = true);
    let fake = Fake::default();
    let (mut l, id) = started(&w, &fake);
    l.call(1, "attach.open", json!({"run": id}));
    w.set_scope("laptop", |s| s.allow_attach_input = false);
    l.say(Outgoing::Resize { cols: 50, rows: 20 });
    assert!(matches!(l.next(&id), Some(Incoming::Closed(_))));
    l.finish();
    assert!(fake.0.lock().unwrap().attach_resizes.is_empty());
}

#[test]
fn revoke_fixes_the_cutoff_and_a_retry_never_touches_a_re_trusted_link() {
    let w = world();
    Store::update(&w.paths, |s| {
        s.generations.insert("laptop".into(), 5);
        Ok(())
    })
    .unwrap();
    let fake = Fake::default();
    let old = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let old = run_id(&old[0]);
    tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    let tombs = tmgr_link::tombstone::for_link(&w.paths, "laptop").unwrap();
    assert_eq!((tombs[0].enrollment.as_str(), tombs[0].generation), (E1, 5));
    Store::update(&w.paths, |s| {
        let mut l = Leader {
            key: "AAAA".into(),
            fingerprint: "SHA256:again".into(),
            added: "2026-10-13T00:00:00Z".into(),
            scope: scope(&w.repo, false),
            enrollment: E3.into(),
            authorized_keys: String::new(),
            chat_leader_machine: None,
        };
        l.scope.max = 2;
        s.leaders.insert("laptop".into(), l);
        s.generations.insert("laptop".into(), 40);
        Ok(())
    })
    .unwrap();
    let fresh = session(
        &w,
        "laptop",
        E3,
        &fake,
        &[create(&w, json!({"task": "w1:9"}))],
    );
    let fresh = run_id(&fresh[0]);
    let mut backend = fake.clone();
    let out = tmgr_link::follower::contain(&w.paths, "laptop", Some(&mut backend), true).unwrap();
    assert!(!out.incomplete(), "{out:?}");
    assert_eq!(fake.0.lock().unwrap().revokes, [("laptop".to_string(), 5)]);
    let alive: Vec<String> = fake
        .0
        .lock()
        .unwrap()
        .sessions
        .iter()
        .filter(|s| s.state.kind != StateKind::Exited)
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(alive, std::slice::from_ref(&fresh));
    assert_ne!(old, fresh);
    assert!(tmgr_link::tombstone::for_link(&w.paths, "laptop")
        .unwrap()
        .is_empty());
}

#[test]
fn an_unreadable_worker_registry_still_halts_the_runs_and_stays_incomplete() {
    let w = world();
    let fake = Fake::default();
    session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    let workers = w.paths.link_dir().join("workers");
    std::fs::create_dir_all(w.paths.link_dir()).unwrap();
    let _ = std::fs::remove_dir_all(&workers);
    std::fs::write(&workers, b"").unwrap();
    let mut backend = fake.clone();
    let out = tmgr_link::follower::contain(&w.paths, "laptop", Some(&mut backend), true).unwrap();
    assert_eq!(out.runs_halted, 1);
    assert!(out.workers_unreadable.is_some());
    assert!(out.incomplete());
    assert!(!tmgr_link::tombstone::for_link(&w.paths, "laptop")
        .unwrap()
        .is_empty());
}

#[test]
fn an_unknown_worker_record_stays_incomplete_and_keeps_the_tombstone() {
    let w = world();
    let fake = Fake::default();
    session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    let workers = w.paths.link_dir().join("workers");
    std::fs::create_dir_all(&workers).unwrap();
    let bad = workers.join("laptop.4242.json");
    std::fs::write(&bad, b"not json").unwrap();
    let mut backend = fake.clone();
    let out = tmgr_link::follower::contain(&w.paths, "laptop", Some(&mut backend), true).unwrap();
    assert_eq!(out.runs_halted, 1);
    assert_eq!(out.workers.unknown, 1);
    assert!(out.incomplete());
    assert!(bad.exists());
    assert!(!tmgr_link::tombstone::for_link(&w.paths, "laptop")
        .unwrap()
        .is_empty());
}

#[test]
fn a_failed_or_missing_origin_revoke_is_incomplete_and_keeps_the_tombstone() {
    let w = world();
    let fake = Fake::default();
    session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    let none = tmgr_link::follower::contain(&w.paths, "laptop", None, true).unwrap();
    assert!(none.incomplete() && none.halt_failed == 1);
    fake.0.lock().unwrap().revoke_fails = true;
    let mut backend = fake.clone();
    let failed =
        tmgr_link::follower::contain(&w.paths, "laptop", Some(&mut backend), true).unwrap();
    assert!(failed.incomplete());
    fake.0.lock().unwrap().revoke_fails = false;
    fake.0.lock().unwrap().revoke_noop = true;
    let mut backend = fake.clone();
    let alive = tmgr_link::follower::contain(&w.paths, "laptop", Some(&mut backend), true).unwrap();
    assert_eq!(alive.runs_surviving, 1);
    assert!(alive.incomplete());
    assert_eq!(
        tmgr_link::tombstone::for_link(&w.paths, "laptop")
            .unwrap()
            .len(),
        1
    );
    fake.0.lock().unwrap().revoke_noop = false;
    let mut backend = fake.clone();
    let done = tmgr_link::follower::contain(&w.paths, "laptop", Some(&mut backend), true).unwrap();
    assert!(!done.incomplete());
    assert!(tmgr_link::tombstone::for_link(&w.paths, "laptop")
        .unwrap()
        .is_empty());
}

#[test]
fn a_damaged_trust_store_aborts_containment() {
    let w = world();
    tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    tmgr_core::config::write_atomic(&w.paths.links_toml(), b"\x00 bad", 0o600).unwrap();
    let mut backend = Fake::default();
    assert!(tmgr_link::follower::contain(&w.paths, "laptop", Some(&mut backend), true).is_err());
    assert!(backend.0.lock().unwrap().revokes.is_empty());
}

#[test]
fn adoption_follows_the_generation_history_through_scope_edits_and_takes_exited_runs() {
    let w = world();
    let fake = Fake::default();
    fake.0.lock().unwrap().lose_create_reply = true;
    session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    fake.0.lock().unwrap().lose_create_reply = false;
    let lost = fake.0.lock().unwrap().sessions[0].id.clone();
    fake.exit(&lost);
    Store::update(&w.paths, |s| {
        s.generations.insert("laptop".into(), 12);
        s.generation_enrollments.insert(
            "laptop".into(),
            vec![
                tmgr_link::store::GenEnrollment {
                    generation: 0,
                    enrollment: E1.into(),
                },
                tmgr_link::store::GenEnrollment {
                    generation: 12,
                    enrollment: E1.into(),
                },
            ],
        );
        Ok(())
    })
    .unwrap();
    let phone = session(
        &w,
        "phone",
        E2,
        &fake,
        &[json!({"id":1,"method":"runs.list"})],
    );
    assert_eq!(phone[0]["result"]["runs"].as_array().unwrap().len(), 0);
    let list = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[json!({"id":1,"method":"runs.list"})],
    );
    assert_eq!(list[0]["result"]["runs"][0]["id"], json!(lost));
    let again = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    assert!(again[0]["result"]["id"].is_string());
    assert_eq!(fake.called("sessions.remove"), 1);
}

#[test]
fn the_exclusive_fence_is_free_while_the_runner_is_asked_to_revoke() {
    let w = world();
    let fake = Fake::default();
    session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    fake.0.lock().unwrap().fence_path = Some(tmgr_link::fence::path(&w.paths));
    let mut backend = fake.clone();
    tmgr_link::follower::contain(&w.paths, "laptop", Some(&mut backend), true).unwrap();
    assert_eq!(fake.0.lock().unwrap().fence_free_during_revoke, Some(true));
}

#[test]
fn unconfirmed_kills_make_containment_incomplete_and_keep_the_tombstone() {
    let w = world();
    let fake = Fake::default();
    session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    fake.0.lock().unwrap().unconfirmed = vec!["s_stuck".into()];
    let mut backend = fake.clone();
    let out = tmgr_link::follower::contain(&w.paths, "laptop", Some(&mut backend), true).unwrap();
    assert_eq!(out.unconfirmed, ["s_stuck"]);
    assert!(out.incomplete());
    assert_eq!(
        tmgr_link::tombstone::for_link(&w.paths, "laptop")
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_busy_runner_is_retried_once_and_then_reported_clearly() {
    let w = world();
    let fake = Fake::default();
    fake.0.lock().unwrap().busy_creates = 1;
    let r = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    assert!(r[0]["result"]["id"].is_string(), "{:?}", r[0]);
    assert_eq!(fake.called("runs.create"), 2);
    let w2 = world();
    let stuck = Fake::default();
    stuck.0.lock().unwrap().busy_creates = 100;
    let r = session(&w2, "laptop", E1, &stuck, &[create(&w2, json!({}))]);
    assert_eq!(r[0]["error"], "busy");
    assert!(r[0]["message"].as_str().unwrap().contains("try again"));
    assert_eq!(stuck.called("runs.create"), 2);
}

#[test]
fn contention_on_the_fence_ends_inside_the_budget_and_clears_afterwards() {
    use std::time::Instant;
    let w = world();
    let fence = tmgr_link::fence::path(&w.paths);
    std::fs::create_dir_all(fence.parent().unwrap()).unwrap();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&fence)
        .unwrap();
    held.lock().unwrap();
    let fake = Fake::default();
    {
        let mut s = fake.0.lock().unwrap();
        s.fence_wait_ms = Some(1000);
        s.fence_path = Some(fence.clone());
    }
    let started = Instant::now();
    let r = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let took = started.elapsed();
    assert_eq!(r[0]["error"], "busy", "{:?}", r[0]);
    assert!(took < tmgr_link::runs::BUSY_BUDGET, "{took:?}");
    assert_eq!(fake.called("runs.create"), 2);
    assert_eq!(fake.0.lock().unwrap().sessions.len(), 0);
    held.unlock().unwrap();
    let ok = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    assert!(ok[0]["result"]["id"].is_string(), "{:?}", ok[0]);
}

#[test]
fn the_old_lock_file_is_removed_and_nothing_recreates_it() {
    let w = world();
    let old = w.paths.config.join("links.lock");
    std::fs::write(&old, b"").unwrap();
    Store::update(&w.paths, |_| Ok(())).unwrap();
    assert!(!old.exists());
    assert!(tmgr_link::fence::path(&w.paths).exists());
}

#[test]
fn without_a_revoked_enrollment_containment_touches_nothing() {
    let w = world();
    let fake = Fake::default();
    session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let mut backend = fake.clone();
    let out = tmgr_link::follower::contain(&w.paths, "laptop", Some(&mut backend), true).unwrap();
    assert!(out.nothing_to_contain && !out.incomplete());
    assert_eq!(fake.called("origin.revoke"), 0);
    assert_eq!(fake.called("sessions.kill"), 0);
}

#[test]
fn the_carried_tombstone_is_used_even_if_the_file_lost_it() {
    let w = world();
    let fake = Fake::default();
    session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let revoked = tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    let carried = revoked.tombstone.clone().unwrap();
    tmgr_link::tombstone::retire(&w.paths, "laptop", &[E1.to_string()]).unwrap();
    let mut backend = fake.clone();
    let out = tmgr_link::follower::contain_revoked(
        &w.paths,
        "laptop",
        Some(&mut backend),
        true,
        Some(carried),
    )
    .unwrap();
    assert_eq!(out.runs_halted, 1);
}

#[test]
fn a_lost_reply_run_is_adopted_after_a_scope_edit_on_a_pre_upgrade_store() {
    let w = world();
    Store::update(&w.paths, |s| {
        s.generations.insert("laptop".into(), 7);
        s.generation_seq = 7;
        Ok(())
    })
    .unwrap();
    let fake = Fake::default();
    fake.0.lock().unwrap().lose_create_reply = true;
    session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    fake.0.lock().unwrap().lose_create_reply = false;
    let lost = fake.0.lock().unwrap().sessions[0].id.clone();
    Store::update(&w.paths, |s| {
        s.bump_generation_for_test("laptop");
        Ok(())
    })
    .unwrap();
    let list = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[json!({"id":1,"method":"runs.list"})],
    );
    assert_eq!(list[0]["result"]["runs"][0]["id"], json!(lost));
}

#[test]
fn a_runner_slower_than_the_budget_is_answered_before_the_deadline() {
    let w = world();
    let fake = Fake::default();
    fake.0.lock().unwrap().create_delay_ms = 60_000;
    let started = Instant::now();
    let r = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let took = started.elapsed();
    assert!(r[0]["error"].is_string(), "{:?}", r[0]);
    assert!(took < tmgr_link::runs::BUSY_BUDGET, "{took:?}");
    assert_eq!(fake.called("runs.create"), 1);
}

#[test]
fn the_generation_of_the_request_that_succeeded_is_recorded() {
    let w = world();
    Store::update(&w.paths, |s| {
        s.generations.insert("laptop".into(), 7);
        Ok(())
    })
    .unwrap();
    let fake = Fake::default();
    {
        let mut s = fake.0.lock().unwrap();
        s.link_changed_once = true;
        s.bump_on_changed = Some(w.paths.clone());
    }
    let r = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&r[0]);
    let sent = fake.0.lock().unwrap().creates[0].origin.clone().unwrap();
    assert_eq!(sent.generation, 9);
    let runs = tmgr_link::ownership::Runs::lock(&w.paths).unwrap();
    assert_eq!(runs.get(&id).unwrap().generation, Some(9));
}

#[test]
fn a_slow_handshake_and_a_slow_list_still_answer_inside_the_deadline() {
    let w = world();
    let fake = Fake::default();
    fake.0.lock().unwrap().list_delay_ms = 60_000;
    let mut out = Vec::new();
    let started = Instant::now();
    {
        let connect = |d: Option<Instant>| {
            let left = d.map_or(Duration::from_secs(3600), |d| {
                d.saturating_duration_since(Instant::now())
            });
            std::thread::sleep(Duration::from_secs(6).min(left));
            Ok(Box::new(fake.clone()) as Box<dyn Backend>)
        };
        let rt = Runtime {
            connect: &connect,
            resolver: &LocalRefs,
            titles: &tmgr_link::worker::NoTitles,
            enroll: None,
        };
        let mut chan = Framed::new(Cursor::new(frames(&[create(&w, json!({}))])), &mut out);
        let _ = serve_with(
            &w.paths,
            "laptop",
            E1,
            &env(),
            &mut chan,
            &Limits::default(),
            &rt,
        );
    }
    let took = started.elapsed();
    let mut cur = Cursor::new(out);
    let frame = proto::read_frame(&mut cur, MAX_FRAME).unwrap().unwrap();
    let reply: Value = serde_json::from_slice(&frame).unwrap();
    assert!(reply["error"].is_string(), "{reply}");
    assert!(took < tmgr_link::runs::BUSY_BUDGET, "{took:?}");
    assert_eq!(fake.called("runs.create"), 0);
}

fn local(id: &str, edit: impl FnOnce(&mut SessionInfo)) -> SessionInfo {
    let mut s = SessionInfo {
        kind: None,
        program_status: None,
        shell: None,
        manager: false,
        team: None,
        agent_session_id: None,
        limit: None,
        handoff_from: None,
        managed: false,
        id: id.into(),
        name: "hand-started".into(),
        argv: vec!["/usr/bin/true".into()],
        cwd: "/nowhere/secret-cwd".into(),
        profile: Some("codex".into()),
        state: State {
            kind: StateKind::Working,
            since_ms: 10,
            detail: None,
            exit_code: None,
        },
        created_ms: tmgr_link::ownership::now_ms(),
        cols: 80,
        rows: 24,
        shim_pid: 1,
        child_pid: 2,
        task: None,
        bundle_sha256: None,
        origin: None,
        permission_mode: None,
        resumed_from: None,
        human_s: None,
        no_sandbox: false,
        checkpoints: None,
        permission_cards: false,
    };
    edit(&mut s);
    s
}

const PLAIN: &str = "s_plain00001";
const NOSB: &str = "s_nosand0001";
const MODE: &str = "s_bypmode001";
const ARGV: &str = "s_rawargv001";

fn fleet(modes: bool) -> Fake {
    let fake = Fake::default();
    {
        let mut st = fake.0.lock().unwrap();
        st.reports_modes = modes;
        st.sessions.push(local(PLAIN, |_| {}));
        st.sessions.push(local(NOSB, |s| s.no_sandbox = true));
        st.sessions
            .push(local(MODE, |s| s.permission_mode = Some("bypass".into())));
        st.sessions.push(local(ARGV, |s| {
            s.argv = vec!["claude".into(), "--dangerously-skip-permissions".into()]
        }));
    }
    fake
}

fn control(w: &World, remote: bool, bypass: bool, input: bool) {
    w.set_scope("laptop", |s| {
        s.remote_control = remote;
        s.include_bypass = bypass;
        s.allow_attach_input = input;
    });
}

fn probe(w: &World, fake: &Fake, run: &str) -> Vec<Value> {
    session(
        w,
        "laptop",
        E1,
        fake,
        &[
            json!({"id":1,"method":"runs.get","params":{"run":run}}),
            json!({"id":2,"method":"attach.open","params":{"run":run,"read_only":true}}),
            json!({"id":3,"method":"runs.halt","params":{"run":run}}),
        ],
    )
}

fn refused(r: &[Value]) -> bool {
    r.iter().all(|x| x["error"] == "not_found")
}

fn listed(w: &World, fake: &Fake) -> Vec<String> {
    let r = session(
        w,
        "laptop",
        E1,
        fake,
        &[json!({"id":1,"method":"runs.list"})],
    );
    let mut ids: Vec<String> = r[0]["result"]["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["id"].as_str().unwrap().to_string())
        .collect();
    ids.sort();
    ids
}

fn strip_id(mut v: Value) -> Value {
    v.as_object_mut().unwrap().remove("id");
    v
}

#[test]
fn flags_off_a_hidden_session_is_refused_exactly_like_a_missing_one() {
    let w = world();
    let fake = fleet(true);
    assert!(listed(&w, &fake).is_empty());
    let seen = probe(&w, &fake, PLAIN);
    let gone = probe(&w, &fake, "s_missing0001");
    assert!(refused(&seen));
    for (a, b) in seen.into_iter().zip(gone) {
        assert_eq!(strip_id(a), strip_id(b));
    }
    assert_eq!(fake.called("sessions.kill"), 0);
    assert_eq!(fake.called("attach.open"), 0);
}

#[test]
fn with_remote_control_a_hidden_session_still_matches_a_missing_one() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    let seen = probe(&w, &fake, NOSB);
    let gone = probe(&w, &fake, "s_missing0001");
    assert!(refused(&seen));
    for (a, b) in seen.into_iter().zip(gone) {
        assert_eq!(strip_id(a), strip_id(b));
    }
}

#[test]
fn remote_control_reaches_a_non_bypass_local_session() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    assert_eq!(listed(&w, &fake), [PLAIN]);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[json!({"id":1,"method":"runs.get","params":{"run":PLAIN}})],
    );
    assert_eq!(r[0]["result"]["id"], PLAIN);
    assert_eq!(r[0]["result"]["via"], "remote_control");
    let text = r[0]["result"].to_string();
    assert!(!text.contains("secret-cwd") && !text.contains("argv"));
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[json!({"id":1,"method":"runs.halt","params":{"run":PLAIN}})],
    );
    assert_eq!(r[0]["result"]["exited"], true);
    assert_eq!(fake.called("sessions.kill"), 1);
}

#[test]
fn every_bypass_form_is_invisible_and_refused_without_include_bypass() {
    for id in [NOSB, MODE, ARGV] {
        let w = world();
        control(&w, true, false, true);
        let fake = fleet(true);
        assert!(!listed(&w, &fake).contains(&id.to_string()), "{id}");
        assert!(refused(&probe(&w, &fake, id)), "{id}");
        assert_eq!(fake.called("sessions.kill"), 0, "{id}");
        assert_eq!(fake.called("attach.open"), 0, "{id}");
    }
}

#[test]
fn a_raw_no_sandbox_argument_counts_as_a_bypass_session() {
    for arg in ["--no-sandbox", "--no-sandbox=true"] {
        let w = world();
        control(&w, true, false, true);
        let fake = fleet(true);
        let id = "s_rawnosb0001";
        fake.0.lock().unwrap().sessions.push(local(id, |s| {
            s.argv = vec!["agent".into(), arg.into()];
        }));
        assert!(!listed(&w, &fake).contains(&id.to_string()), "{arg}");
        assert!(refused(&probe(&w, &fake, id)), "{arg}");
        assert_eq!(fake.called("sessions.kill"), 0, "{arg}");
    }
}

#[test]
fn turning_off_during_authorization_refuses_the_attach() {
    let w = world();
    control(&w, true, false, true);
    let fake = fleet(true);
    fake.0.lock().unwrap().remote_off_on_list = Some(w.paths.clone());
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[json!({"id":1,"method":"attach.open","params":{"run":PLAIN}})],
    );
    assert_eq!(r[0]["error"], "not_found", "{r:?}");
    assert_eq!(fake.called("attach.open"), 0);
    assert!(tmgr_link::registry::attached_leaders(&w.paths).is_empty());
}

#[test]
fn turning_off_during_authorization_refuses_the_halt() {
    let w = world();
    control(&w, true, false, true);
    let fake = fleet(true);
    fake.0.lock().unwrap().remote_off_on_list = Some(w.paths.clone());
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[json!({"id":1,"method":"runs.halt","params":{"run":PLAIN}})],
    );
    assert_eq!(r[0]["error"], "not_found", "{r:?}");
    assert_eq!(fake.called("sessions.kill"), 0);
}

#[test]
fn include_bypass_alone_gives_no_force_at_all() {
    let w = world();
    control(&w, false, true, true);
    let fake = fleet(true);
    assert!(listed(&w, &fake).is_empty());
    for id in [PLAIN, NOSB, MODE, ARGV] {
        assert!(refused(&probe(&w, &fake, id)), "{id}");
    }
    assert_eq!(fake.called("sessions.kill"), 0);
    assert_eq!(fake.called("attach.open"), 0);
}

#[test]
fn both_flags_reach_the_bypass_sessions() {
    let w = world();
    control(&w, true, true, false);
    let fake = fleet(true);
    let mut want = vec![PLAIN, NOSB, MODE, ARGV];
    want.sort();
    assert_eq!(listed(&w, &fake), want);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[json!({"id":1,"method":"runs.halt","params":{"run":NOSB}})],
    );
    assert_eq!(r[0]["result"]["exited"], true);
}

#[test]
fn without_mode_reporting_non_owned_sessions_stay_hidden() {
    let w = world();
    control(&w, true, true, true);
    let fake = fleet(false);
    assert!(listed(&w, &fake).is_empty());
    for id in [PLAIN, NOSB] {
        assert!(refused(&probe(&w, &fake, id)), "{id}");
    }
    assert_eq!(fake.called("sessions.kill"), 0);
    assert_eq!(fake.called("attach.open"), 0);
}

#[test]
fn a_jump_enrollment_stays_refused_for_run_methods_even_with_remote_control() {
    let w = world();
    control(&w, true, true, true);
    Store::update(&w.paths, |s| {
        s.jump_for.insert("laptop".into(), vec!["host:22".into()]);
        Ok(())
    })
    .unwrap();
    let fake = fleet(true);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            json!({"id":1,"method":"runs.list"}),
            json!({"id":2,"method":"runs.get","params":{"run":PLAIN}}),
            json!({"id":3,"method":"runs.halt","params":{"run":PLAIN}}),
            json!({"id":4,"method":"attach.open","params":{"run":PLAIN}}),
        ],
    );
    assert_eq!(r.len(), 4);
    assert!(r.iter().all(|x| x["error"] == "forbidden"), "{r:?}");
    assert!(fake.calls().is_empty());
}

#[test]
fn create_with_both_flags_still_rejects_bypass_and_sends_no_modes() {
    let w = world();
    control(&w, true, true, true);
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[create(&w, json!({"mode":"bypass"}))],
    );
    assert!(r[0]["error"].is_string(), "{r:?}");
    assert_eq!(fake.called("runs.create"), 0);
    let r = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    assert!(r[0]["result"].is_object(), "{r:?}");
    let st = fake.0.lock().unwrap();
    assert_eq!(st.creates.len(), 1);
    assert_eq!(st.creates[0].permission_mode, None);
    assert_eq!(st.creates[0].no_sandbox, None);
}

#[test]
fn a_remote_cannot_ask_for_external_resume_or_no_sandbox() {
    let w = world();
    control(&w, true, true, true);
    let fake = Fake::default();
    let items: Vec<_> = [
        (
            "external_resume",
            json!({"id": "2f0e1c3a-5b7d-4e8f-9a1b-3c4d5e6f7a8b"}),
        ),
        ("resume", json!("2f0e1c3a-5b7d-4e8f-9a1b-3c4d5e6f7a8b")),
        ("fork", json!(true)),
        ("no_sandbox", json!({})),
        ("no_sandbox", json!(true)),
    ]
    .into_iter()
    .map(|(key, value)| create(&w, json!({ key: value })))
    .collect();
    let r = session(&w, "laptop", E1, &fake, &items);
    assert!(r.iter().all(|x| x["error"] == "bad_params"), "{r:?}");
    assert_eq!(fake.called("runs.create"), 0);
    let r = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    assert!(r[0]["result"].is_object(), "{r:?}");
    let st = fake.0.lock().unwrap();
    assert_eq!(st.creates.len(), 1);
    assert_eq!(st.creates[0].external_resume, None);
    assert_eq!(st.creates[0].no_sandbox, None);
}

#[test]
fn remote_sessions_never_enter_the_ownership_records() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    let own = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let own = run_id(&own[0]);
    let before = std::fs::read(w.paths.link_dir().join("runs.json")).ok();
    assert!(listed(&w, &fake).contains(&PLAIN.to_string()));
    session(
        &w,
        "laptop",
        E1,
        &fake,
        &[json!({"id":1,"method":"runs.halt","params":{"run":PLAIN}})],
    );
    let runs = tmgr_link::ownership::Runs::lock(&w.paths).unwrap();
    assert!(runs.get(PLAIN).is_none());
    assert!(!runs.recorded(PLAIN));
    assert!(runs.get(&own).is_some());
    drop(runs);
    assert_eq!(
        std::fs::read(w.paths.link_dir().join("runs.json")).ok(),
        before
    );
}

#[test]
fn revoke_with_halt_leaves_local_sessions_alone() {
    let w = world();
    control(&w, true, true, true);
    let fake = fleet(true);
    let own = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let own = run_id(&own[0]);
    tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    let mut backend = fake.clone();
    let out = tmgr_link::follower::contain(&w.paths, "laptop", Some(&mut backend), true).unwrap();
    assert_eq!(out.runs_halted, 1);
    let st = fake.0.lock().unwrap();
    for id in [PLAIN, NOSB, MODE, ARGV] {
        let s = st.sessions.iter().find(|s| s.id == id).unwrap();
        assert_ne!(s.state.kind, StateKind::Exited, "{id}");
    }
    let s = st.sessions.iter().find(|s| s.id == own).unwrap();
    assert_eq!(s.state.kind, StateKind::Exited);
}

#[test]
fn exited_local_sessions_are_not_reaped_and_do_not_count_toward_the_max() {
    let w = world();
    control(&w, true, true, false);
    let fake = fleet(true);
    fake.exit(PLAIN);
    for _ in 0..2 {
        let r = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
        assert!(r[0]["result"].is_object(), "{r:?}");
    }
    assert_eq!(fake.called("sessions.remove"), 0);
    let st = fake.0.lock().unwrap();
    assert!(st.sessions.iter().any(|s| s.id == PLAIN));
}

fn wait_closed(l: &mut Live, run: &str) -> String {
    match l.next(run) {
        Some(Incoming::Closed(why)) => why,
        other => panic!("{other:?}"),
    }
}

fn marker(w: &World) -> Vec<tmgr_link::registry::AttachedLeader> {
    tmgr_link::registry::attached_leaders(&w.paths)
        .remove(PLAIN)
        .unwrap_or_default()
}

fn until(mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    f()
}

#[test]
fn turning_remote_control_off_closes_the_attach_and_stops_input() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    let mut l = live(&w, "laptop", E1, &fake);
    let r = l.call(1, "attach.open", json!({"run": PLAIN}));
    assert_eq!(r["result"]["input"], true);
    l.say(Outgoing::Input("one".into()));
    l.say(Outgoing::Ping);
    assert_eq!(l.next(PLAIN), Some(Incoming::Pong));
    control(&w, false, false, false);
    l.say(Outgoing::Input("two".into()));
    wait_closed(&mut l, PLAIN);
    l.finish();
    let sends = fake.0.lock().unwrap().sends.clone();
    assert_eq!(sends, [(PLAIN.to_string(), "one".to_string())]);
}

#[test]
fn the_tick_closes_an_idle_remote_attach_when_the_flag_goes_off() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    let mut l = live(&w, "laptop", E1, &fake);
    l.call(1, "attach.open", json!({"run": PLAIN, "read_only": true}));
    control(&w, false, false, false);
    let why = wait_closed(&mut l, PLAIN);
    assert!(why.contains("no longer yours"), "{why}");
    l.finish();
}

#[test]
fn dropping_include_bypass_closes_a_bypass_attach_and_keeps_a_plain_one() {
    let w = world();
    let both = |s: &mut Scope| {
        s.remote_control = true;
        s.include_bypass = true;
    };
    w.set_scope("laptop", both);
    w.set_scope("phone", both);
    let fake = fleet(true);
    let mut plain = live(&w, "laptop", E1, &fake);
    let mut risky = live(&w, "phone", E2, &fake);
    plain.call(1, "attach.open", json!({"run": PLAIN}));
    risky.call(1, "attach.open", json!({"run": NOSB}));
    let narrow = |s: &mut Scope| s.include_bypass = false;
    w.set_scope("laptop", narrow);
    w.set_scope("phone", narrow);
    wait_closed(&mut risky, NOSB);
    risky.finish();
    plain.say(Outgoing::Input("still".into()));
    plain.say(Outgoing::Ping);
    assert_eq!(plain.next(PLAIN), Some(Incoming::Pong));
    plain.finish();
    let sends = fake.0.lock().unwrap().sends.clone();
    assert_eq!(sends, [(PLAIN.to_string(), "still".to_string())]);
}

#[test]
fn revoking_closes_a_remote_attach() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    let mut l = live(&w, "laptop", E1, &fake);
    l.call(1, "attach.open", json!({"run": PLAIN, "read_only": true}));
    tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    let why = wait_closed(&mut l, PLAIN);
    assert!(why.contains("no longer trusted"), "{why}");
    l.finish();
}

fn own_record(w: &World) -> std::path::PathBuf {
    w.paths
        .link_dir()
        .join("workers")
        .join(format!("laptop.{}.json", std::process::id()))
}

#[test]
fn the_tick_closes_a_remote_attach_when_the_process_query_fails_on_revoke() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    let mut l = live(&w, "laptop", E1, &fake);
    l.call(1, "attach.open", json!({"run": PLAIN, "read_only": true}));
    tmgr_link::follower::revoke(&w.paths, "laptop").unwrap();
    let t = tmgr_link::registry::terminate_where_with(
        &w.paths,
        "laptop",
        Duration::from_millis(50),
        &|_, _| true,
        &|_| Probe::Unknown,
    )
    .unwrap();
    assert_eq!(t.signalled, 0);
    assert!(t.unknown >= 1, "{t:?}");
    assert!(own_record(&w).exists());
    let why = wait_closed(&mut l, PLAIN);
    assert!(why.contains("no longer trusted"), "{why}");
    l.finish();
}

#[test]
fn the_tick_closes_a_remote_attach_when_the_process_query_fails_after_a_scope_change() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    let mut l = live(&w, "laptop", E1, &fake);
    l.call(1, "attach.open", json!({"run": PLAIN, "read_only": true}));
    control(&w, false, false, false);
    let narrowed = Scope::default();
    let t = tmgr_link::registry::terminate_where_with(
        &w.paths,
        "laptop",
        Duration::from_millis(50),
        &|_, a| a.is_some_and(|a| tmgr_link::follower::must_close(&narrowed, a)),
        &|_| Probe::Unknown,
    )
    .unwrap();
    assert_eq!(t.signalled, 0);
    assert!(t.unknown >= 1, "{t:?}");
    assert!(own_record(&w).exists());
    let why = wait_closed(&mut l, PLAIN);
    assert!(why.contains("no longer yours"), "{why}");
    l.finish();
}

#[test]
fn the_tick_closes_the_attach_when_the_trust_store_cannot_be_read() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    let mut l = live(&w, "laptop", E1, &fake);
    l.call(1, "attach.open", json!({"run": PLAIN, "read_only": true}));
    std::fs::write(w.paths.links_toml(), b"\x00 not toml").unwrap();
    let why = wait_closed(&mut l, PLAIN);
    assert!(why.contains("no longer trusted"), "{why}");
    l.finish();
}

#[test]
fn an_owned_attach_survives_remote_control_going_off() {
    let w = world();
    w.set_scope("laptop", |s| {
        s.allow_attach_input = true;
        s.remote_control = true;
    });
    let fake = fleet(true);
    let (mut l, id) = started(&w, &fake);
    l.call(1, "attach.open", json!({"run": id}));
    w.set_scope("laptop", |s| s.remote_control = false);
    std::thread::sleep(Duration::from_millis(1500));
    l.say(Outgoing::Input("ok".into()));
    l.say(Outgoing::Ping);
    assert_eq!(l.next(&id), Some(Incoming::Pong));
    l.finish();
    assert_eq!(fake.0.lock().unwrap().sends.len(), 1);
}

#[test]
fn without_mode_reporting_remote_control_grants_no_input_on_an_owned_run() {
    let w = world();
    let fake = fleet(false);
    let (mut l, id) = started(&w, &fake);
    control(&w, true, true, false);
    let r = l.call(1, "attach.open", json!({"run": id}));
    assert_eq!(r["result"]["input"], false);
    l.finish();

    control(&w, true, true, true);
    let mut l = live(&w, "laptop", E1, &fake);
    let r = l.call(1, "attach.open", json!({"run": id}));
    assert_eq!(r["result"]["input"], true);
    l.finish();
}

#[test]
fn the_marker_shows_the_link_while_attached_and_clears_after() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    let mut l = live(&w, "laptop", E1, &fake);
    l.call(1, "attach.open", json!({"run": PLAIN}));
    assert_eq!(
        marker(&w),
        [tmgr_link::registry::AttachedLeader {
            link: "laptop".into(),
            input: true
        }]
    );
    l.say(Outgoing::Detach);
    wait_closed(&mut l, PLAIN);
    l.finish();
    assert!(until(|| marker(&w).is_empty()));
}

#[test]
fn an_attach_is_refused_when_the_marker_cannot_be_written() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    let mut l = live(&w, "laptop", E1, &fake);
    l.call(1, "hello", json!({"protocol": 1}));
    let rec = w
        .paths
        .link_dir()
        .join("workers")
        .join(format!("laptop.{}.json", std::process::id()));
    std::fs::remove_file(&rec).unwrap();
    std::fs::create_dir(&rec).unwrap();
    std::fs::write(rec.join("block"), b"x").unwrap();
    let r = l.call(2, "attach.open", json!({"run": PLAIN}));
    assert!(r["error"].is_string(), "{r:?}");
    l.finish();
    assert_eq!(fake.called("attach.open"), 0);
}

fn audit_files_contain(w: &World, needle: &str) -> bool {
    std::fs::read_dir(w.paths.audit_dir()).unwrap().any(|e| {
        let b = std::fs::read(e.unwrap().path()).unwrap();
        b.windows(needle.len()).any(|x| x == needle.as_bytes())
    })
}

#[test]
fn remote_open_input_and_halt_are_audited_without_the_typed_content() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    let mut l = live(&w, "laptop", E1, &fake);
    l.call(1, "attach.open", json!({"run": PLAIN}));
    l.say(Outgoing::Input("zq9-distinct-typed-text".into()));
    l.say(Outgoing::Ping);
    assert_eq!(l.next(PLAIN), Some(Incoming::Pong));
    l.say(Outgoing::Detach);
    wait_closed(&mut l, PLAIN);
    l.finish();
    session(
        &w,
        "laptop",
        E1,
        &fake,
        &[json!({"id":1,"method":"runs.halt","params":{"run":PLAIN}})],
    );
    let ev = w.audit();
    let open = ev
        .iter()
        .find(|e| e["method"] == "attach.open" && e["decision"] == "accepted")
        .unwrap();
    assert_eq!(open["args"]["via"], "remote_control");
    assert_eq!(open["args"]["run"], PLAIN);
    assert_eq!(open["link"], "laptop");
    let input = ev
        .iter()
        .find(|e| e["event"] == "worker.attach_input")
        .unwrap();
    assert_eq!(input["link"], "laptop");
    assert_eq!(input["run"], PLAIN);
    let halt = ev
        .iter()
        .find(|e| e["event"] == "worker.run_halted")
        .unwrap();
    assert_eq!(halt["link"], "laptop");
    assert_eq!(halt["run"], PLAIN);
    assert!(!audit_files_contain(&w, "zq9-distinct-typed-text"));
    assert!(Audit::new(&w.paths.audit_dir()).verify().unwrap().is_ok());
}

#[test]
fn the_input_fact_is_on_disk_before_the_first_send_of_a_tick() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    let mut l = live(&w, "laptop", E1, &fake);
    l.call(1, "attach.open", json!({"run": PLAIN}));
    fake.0.lock().unwrap().busy = true;
    l.say(Outgoing::Input("a".into()));
    let _ = l.next(PLAIN);
    assert!(w
        .audit()
        .iter()
        .any(|e| e["event"] == "worker.attach_input"));
    l.say(Outgoing::Detach);
    wait_closed(&mut l, PLAIN);
    l.finish();
}

fn input_msgs(w: &World) -> u64 {
    w.audit()
        .iter()
        .filter(|e| e["event"] == "worker.attach_input")
        .filter_map(|e| e["msgs"].as_u64())
        .sum()
}

#[test]
fn every_remote_input_is_counted_on_disk_while_the_attach_is_open() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    let mut l = live(&w, "laptop", E1, &fake);
    l.call(1, "attach.open", json!({"run": PLAIN}));
    for _ in 0..3 {
        l.say(Outgoing::Input("zq9-typed".into()));
    }
    l.say(Outgoing::Ping);
    assert_eq!(l.next(PLAIN), Some(Incoming::Pong));
    std::thread::sleep(Duration::from_millis(1200));
    l.say(Outgoing::Ping);
    assert_eq!(l.next(PLAIN), Some(Incoming::Pong));
    assert_eq!(input_msgs(&w), 3);
    assert!(!audit_files_contain(&w, "zq9-typed"));
    l.say(Outgoing::Detach);
    wait_closed(&mut l, PLAIN);
    l.finish();
}

#[test]
fn input_is_counted_when_the_leader_disconnects_without_detaching() {
    let w = world();
    control(&w, true, false, false);
    let fake = fleet(true);
    let mut l = live(&w, "laptop", E1, &fake);
    l.call(1, "attach.open", json!({"run": PLAIN}));
    l.say(Outgoing::Input("x".into()));
    l.say(Outgoing::Ping);
    assert_eq!(l.next(PLAIN), Some(Incoming::Pong));
    l.finish();
    assert_eq!(input_msgs(&w), 1);
}

#[test]
fn an_owned_attach_audit_has_no_remote_label() {
    let w = world();
    w.set_scope("laptop", |s| s.allow_attach_input = true);
    let fake = Fake::default();
    let (mut l, id) = started(&w, &fake);
    l.call(1, "attach.open", json!({"run": id}));
    l.say(Outgoing::Input("x".into()));
    l.say(Outgoing::Detach);
    wait_closed(&mut l, &id);
    l.finish();
    let ev = w.audit();
    let open = ev
        .iter()
        .find(|e| e["method"] == "attach.open" && e["decision"] == "accepted")
        .unwrap();
    assert!(open["args"].get("via").is_none());
}

struct FixedTitles(String, String, bool);

impl tmgr_link::worker::Titles for FixedTitles {
    fn titles(
        &self,
        sessions: &[&SessionInfo],
    ) -> std::collections::HashMap<String, tmgr_link::worker::RunTitle> {
        sessions
            .iter()
            .filter(|s| s.id == self.0)
            .map(|s| {
                (
                    s.id.clone(),
                    tmgr_link::worker::RunTitle {
                        text: self.1.clone(),
                        auto: self.2,
                    },
                )
            })
            .collect()
    }
}

#[test]
fn a_listed_run_carries_the_title_only_when_the_follower_has_one() {
    let w = world();
    let fake = Fake::default();
    let made = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&made[0]);
    let list = [json!({"id":1,"method":"runs.list"})];
    let plain = session(&w, "laptop", E1, &fake, &list);
    assert!(plain[0]["result"]["runs"][0].get("title").is_none());
    assert!(plain[0]["result"]["runs"][0].get("title_auto").is_none());
    let long = format!("Fix login\u{1b}[31m {}", "x".repeat(100));
    let titled = session_with(
        &w,
        "laptop",
        E1,
        &fake,
        &list,
        &FixedTitles(id.clone(), long, true),
    );
    let run = &titled[0]["result"]["runs"][0];
    let title = run["title"].as_str().unwrap();
    assert!(title.starts_with("Fix login"), "{title}");
    assert!(!title.contains('\u{1b}'));
    assert!(title.chars().count() <= 64);
    assert_eq!(run["title_auto"], json!(true));
    let manual = session_with(
        &w,
        "laptop",
        E1,
        &fake,
        &list,
        &FixedTitles(id, "Mine".into(), false),
    );
    assert_eq!(manual[0]["result"]["runs"][0]["title"], "Mine");
    assert!(manual[0]["result"]["runs"][0].get("title_auto").is_none());
}

fn start(w: &World, extra: Value) -> Value {
    let mut p = json!({"repo":w.repo,"agent":"codex"});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    json!({"id":1,"method":"runs.start","params":p})
}

fn requests<'a>(ev: &'a [Value], method: &str) -> Vec<&'a Value> {
    ev.iter()
        .filter(|e| e["event"] == "worker.request" && e["method"] == method)
        .collect()
}

#[test]
fn an_accepted_start_without_a_task_reaches_the_runner_with_no_task_and_no_bypass() {
    let w = world();
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[start(&w, json!({"name":" scratch "}))],
    );
    assert!(r[0]["result"]["id"].is_string(), "{:?}", r[0]);
    assert!(r[0]["result"]["task"].is_null(), "{:?}", r[0]);
    assert_eq!(r[0]["result"]["name"], "scratch");
    {
        let s = fake.0.lock().unwrap();
        let req = &s.creates[0];
        assert_eq!(req.profile, "codex");
        assert_eq!(req.cwd, w.repo);
        assert!(req.task.is_none());
        assert_eq!(req.name.as_deref(), Some("scratch"));
        assert!(req.permission_mode.is_none() && req.no_sandbox.is_none());
        assert!(req.bundle.is_none() && !req.agent_work);
        let origin = req.origin.as_ref().unwrap();
        assert_eq!(origin.link, "laptop");
    }
    let ev = w.audit();
    let reqs = requests(&ev, "runs.start");
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0]["decision"], "accepted");
    let created = ev
        .iter()
        .find(|e| e["event"] == "worker.run_created")
        .unwrap();
    assert_eq!(created["method"], "runs.start");
    assert_eq!(created["task"], "");
    let rec = tmgr_link::ownership::Runs::lock(&w.paths).unwrap();
    assert_eq!(
        rec.get(r[0]["result"]["id"].as_str().unwrap())
            .unwrap()
            .task,
        ""
    );
    drop(rec);
    let again = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[json!({"id":1,"method":"runs.list"})],
    );
    assert!(again[0]["result"]["runs"][0]["task"].is_null());
}

#[test]
fn a_start_with_a_task_and_no_name_uses_the_task_name_and_a_bare_start_the_link_name() {
    let w = world();
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[start(&w, json!({"task":"w1:7"})), start(&w, json!({}))],
    );
    assert_eq!(r[0]["result"]["task"], "w1:7");
    let s = fake.0.lock().unwrap();
    assert_eq!(s.creates[0].name.as_deref(), Some("link-laptop-w1:7"));
    assert_eq!(s.creates[1].name.as_deref(), Some("link-laptop"));
}

#[test]
fn a_refused_start_is_audited_with_its_reason_and_creates_nothing() {
    let w = world();
    std::os::unix::fs::symlink(&w.outside, format!("{}/escape", w.repo)).unwrap();
    let fake = Fake::default();
    let cases = [
        (
            start(&w, json!({"repo": w.outside})),
            "repo is outside the allowed repos",
        ),
        (
            start(&w, json!({"mode":"bypass"})),
            "bypass-permissions is not allowed on this follower",
        ),
        (
            start(&w, json!({"no_sandbox":true})),
            "running without the sandbox is not allowed on this follower",
        ),
        (
            start(&w, json!({"agent":"claude-code"})),
            "agent is not allowed",
        ),
        (
            start(&w, json!({"repo": format!("{}/escape", w.repo)})),
            "repo is outside the allowed repos",
        ),
        (
            start(&w, json!({"prompt":"do it"})),
            "unknown parameter prompt",
        ),
        (start(&w, json!({"task":"TM-1"})), "invalid task reference"),
        (
            start(&w, json!({"no_sandbox":"yes"})),
            "no_sandbox must be a boolean",
        ),
    ];
    let items: Vec<Value> = cases.iter().map(|(r, _)| r.clone()).collect();
    let r = session(&w, "laptop", E1, &fake, &items);
    assert_eq!(r.len(), cases.len());
    let ev = w.audit();
    let reqs = requests(&ev, "runs.start");
    assert_eq!(reqs.len(), cases.len());
    for (i, (_, reason)) in cases.iter().enumerate() {
        assert!(r[i]["error"].is_string(), "case {i}: {}", r[i]);
        assert_eq!(r[i]["message"], *reason, "case {i}");
        assert_eq!(reqs[i]["decision"], "rejected", "case {i}");
        assert_eq!(reqs[i]["reason"], *reason, "case {i}");
    }
    assert_eq!(fake.called("runs.create"), 0);
    assert!(ev.iter().all(|e| e["event"] != "worker.run_created"));
    let no_sandbox = reqs[2]["args"]["no_sandbox"].clone();
    assert_eq!(no_sandbox, json!(true));
    assert!(reqs[5]["args"].get("prompt").is_none());
}

#[test]
fn a_start_the_runner_places_outside_the_scope_is_killed_and_rejected() {
    let w = world();
    let fake = Fake::default();
    fake.0.lock().unwrap().place_outside = Some(w.outside.clone());
    let r = session(&w, "laptop", E1, &fake, &[start(&w, json!({}))]);
    assert_eq!(r[0]["error"], "forbidden", "{:?}", r[0]);
    assert_eq!(fake.called("sessions.kill"), 1, "{:?}", fake.calls());
    let ev = w.audit();
    assert!(requests(&ev, "runs.start")
        .iter()
        .any(|e| e["decision"] == "rejected"
            && e["reason"] == "the runner placed the run outside the scope"));
    assert!(ev.iter().all(|e| e["event"] != "worker.run_created"));
    assert!(tmgr_link::ownership::Runs::lock(&w.paths)
        .unwrap()
        .get("s_run000001")
        .is_none());
}

#[test]
fn a_runner_failure_on_start_is_audited_as_failed() {
    let w = world();
    let fake = Fake::default();
    fake.0.lock().unwrap().refuse_create = Some("limit");
    let r = session(&w, "laptop", E1, &fake, &[start(&w, json!({}))]);
    assert_eq!(r[0]["error"], "limit");
    let ev = w.audit();
    let decisions: Vec<&Value> = requests(&ev, "runs.start")
        .iter()
        .map(|e| &e["decision"])
        .collect();
    assert_eq!(decisions, [&json!("accepted"), &json!("failed")]);
}

#[test]
fn the_max_counts_runs_made_by_start_and_by_create_together() {
    let w = world();
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[create(&w, json!({})), start(&w, json!({}))],
    );
    assert!(r[1]["result"]["id"].is_string());
    let over_start = session(&w, "laptop", E1, &fake, &[start(&w, json!({}))]);
    assert_eq!(over_start[0]["error"], "forbidden");
    assert!(over_start[0]["message"].as_str().unwrap().contains("max"));
    let over_create = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    assert_eq!(over_create[0]["error"], "forbidden");
    fake.exit(&run_id(&r[1]));
    let again = session(&w, "laptop", E1, &fake, &[start(&w, json!({}))]);
    assert!(again[0]["result"]["id"].is_string(), "{:?}", again[0]);
}

#[test]
fn a_start_checks_a_task_hash_like_a_create() {
    let w = world();
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[start(&w, json!({"task":"w1:7","task_hash":"a".repeat(64)}))],
    );
    assert_eq!(r[0]["error"], "forbidden");
    assert_eq!(fake.called("runs.create"), 0);
}

#[test]
fn hello_lists_start_and_carries_the_scope_and_unknown_methods_keep_the_connection() {
    let w = world();
    w.set_scope("laptop", |s| s.max = 3);
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            json!({"id":1,"method":"hello","params":{"protocol":1}}),
            json!({"id":2,"method":"runs.nope"}),
            json!({"id":3,"method":"runs.list"}),
        ],
    );
    let methods = r[0]["result"]["methods"].as_array().unwrap();
    assert!(methods.contains(&json!("runs.start")));
    assert_eq!(
        r[0]["result"]["scope"],
        json!({
            "repos": [w.repo.clone()],
            "agents": ["codex"],
            "max": 3,
            "chat_enroll": false,
            "remote_control": false,
            "allow_bypass": false,
            "allow_no_sandbox": false,
            "allow_shell": false
        })
    );
    assert_eq!(r[0]["result"]["shell_supported"], json!(false));
    let features = r[0]["result"]["features"].as_array().unwrap();
    assert!(features.contains(&json!("permission_cards")));
    assert!(features.contains(&json!("checkpoints")));
    assert_eq!(r[1]["error"], "unknown_method");
    assert!(r[2]["result"]["runs"].is_array());
}

#[test]
fn hello_reports_the_shell_scope_and_the_runner_shell_support() {
    let w = world();
    w.set_scope("laptop", |s| s.allow_shell = true);
    let fake = Fake::default();
    fake.0.lock().unwrap().shell_supported = true;
    let hello = [json!({"id":1,"method":"hello","params":{"protocol":1}})];
    let r = session(&w, "laptop", E1, &fake, &hello);
    assert_eq!(r[0]["result"]["scope"]["allow_shell"], json!(true));
    assert_eq!(r[0]["result"]["shell_supported"], json!(true));
    assert_eq!(r[0]["result"]["leader_name"], json!("laptop"));
    let r = session(&w, "phone", E2, &Fake::default(), &hello);
    assert_eq!(r[0]["result"]["scope"]["allow_shell"], json!(false));
    assert_eq!(r[0]["result"]["shell_supported"], json!(false));
    assert_eq!(r[0]["result"]["leader_name"], json!("phone"));
}

#[test]
fn input_on_a_run_made_by_start_is_refused_without_the_attach_input_scope() {
    let w = world();
    let fake = Fake::default();
    let made = session(&w, "laptop", E1, &fake, &[start(&w, json!({}))]);
    let id = run_id(&made[0]);
    let mut l = live(&w, "laptop", E1, &fake);
    let r = l.call(1, "attach.open", json!({"run": id}));
    assert_eq!(r["result"]["input"], false);
    l.say(Outgoing::Input("rm -rf\r".into()));
    match l.next(&id) {
        Some(Incoming::Closed(why)) => assert!(why.contains("not allowed"), "{why}"),
        other => panic!("{other:?}"),
    }
    l.finish();
    assert!(fake.0.lock().unwrap().sends.is_empty());
}

const PIN: &str = "owner-pin-1234";

fn privileged_world(remote: bool, bypass: bool, no_sandbox: bool) -> World {
    let w = world();
    w.set_scope("laptop", |s| {
        s.remote_control = remote;
        s.allow_bypass = bypass;
        s.allow_no_sandbox = no_sandbox;
    });
    tmgr_link::pin::set(&w.paths, PIN).unwrap();
    w
}

fn failures(w: &World) -> u32 {
    tmgr_link::pin::status(&w.paths).unwrap().failures
}

#[test]
fn a_refused_opt_in_with_a_valid_pin_is_refused_and_consumes_no_try() {
    let w = privileged_world(true, false, false);
    let fake = Fake::default();
    let items = [
        start(&w, json!({"mode":"bypass","pin":PIN})),
        start(&w, json!({"no_sandbox":true,"pin":PIN})),
    ];
    let r = session(&w, "laptop", E1, &fake, &items);
    assert_eq!(
        r[0]["message"],
        "bypass-permissions is not allowed on this follower"
    );
    assert_eq!(
        r[1]["message"],
        "running without the sandbox is not allowed on this follower"
    );
    assert_eq!(fake.called("runs.create"), 0);
    assert_eq!(failures(&w), 0);
    let ev = w.audit();
    for e in requests(&ev, "runs.start") {
        assert!(e["args"].get("pin").is_none(), "{e}");
    }
}

#[test]
fn a_wrong_pin_counts_down_and_the_fifth_try_locks_even_for_the_right_one() {
    let w = privileged_world(true, true, false);
    let fake = Fake::default();
    let mut items: Vec<Value> = (0..5)
        .map(|_| start(&w, json!({"mode":"bypass","pin":"wrong-pin"})))
        .collect();
    items.push(start(&w, json!({"mode":"bypass","pin":PIN})));
    let r = session(&w, "laptop", E1, &fake, &items);
    for (i, left) in [4, 3, 2, 1].iter().enumerate() {
        assert_eq!(
            r[i]["message"],
            format!("wrong follower PIN ({left} tries left)")
        );
    }
    let locked = "the follower PIN is locked after 5 wrong tries; unlock it there with `tmgr link pin reset`";
    assert_eq!(r[4]["message"], locked);
    assert_eq!(r[5]["message"], locked);
    assert_eq!(fake.called("runs.create"), 0);
    let ev = w.audit();
    let words: Vec<&str> = requests(&ev, "runs.start")
        .iter()
        .filter(|e| e["decision"] == "rejected")
        .map(|e| e["args"]["pin"].as_str().unwrap())
        .collect();
    assert_eq!(
        words,
        ["wrong", "wrong", "wrong", "wrong", "locked", "locked"]
    );
    assert!(!serde_json::to_string(&ev).unwrap().contains("wrong-pin"));
}

#[test]
fn a_missing_or_unset_pin_is_refused_with_its_own_reason() {
    let w = privileged_world(true, true, false);
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[start(&w, json!({"mode":"bypass"}))],
    );
    assert_eq!(r[0]["message"], "a privileged start needs the follower PIN");
    let ev = w.audit();
    let reqs = requests(&ev, "runs.start");
    assert_eq!(reqs.last().unwrap()["args"]["pin"], "missing");

    let w = world();
    w.set_scope("laptop", |s| {
        s.remote_control = true;
        s.allow_bypass = true;
    });
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[start(&w, json!({"mode":"bypass","pin":PIN}))],
    );
    assert_eq!(
        r[0]["message"],
        "no PIN is set on this follower; set one there with `tmgr link pin set`"
    );
    assert_eq!(fake.called("runs.create"), 0);
}

#[test]
fn a_correct_pin_starts_a_bypass_run_and_the_runner_gets_bypass() {
    let w = privileged_world(true, true, false);
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[start(&w, json!({"mode":"bypass","pin":PIN}))],
    );
    assert!(r[0]["result"]["id"].is_string(), "{:?}", r[0]);
    {
        let s = fake.0.lock().unwrap();
        let req = &s.creates[0];
        assert_eq!(req.permission_mode.as_deref(), Some("bypass"));
        assert!(req.no_sandbox.is_none());
        assert!(req.origin.is_some());
    }
    let ev = w.audit();
    let accepted = requests(&ev, "runs.start");
    let args = &accepted.last().unwrap()["args"];
    assert_eq!(args["mode"], "bypass");
    assert_eq!(args["pin"], "ok");
    let created = ev
        .iter()
        .find(|e| e["event"] == "worker.run_created")
        .unwrap();
    assert_eq!(created["mode"], "bypass");
    assert!(!serde_json::to_string(&ev).unwrap().contains(PIN));
}

#[test]
fn a_correct_pin_starts_a_no_sandbox_run_with_an_empty_env() {
    let w = privileged_world(true, false, true);
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[start(&w, json!({"no_sandbox":true,"pin":PIN}))],
    );
    assert!(r[0]["result"]["id"].is_string(), "{:?}", r[0]);
    let s = fake.0.lock().unwrap();
    let req = &s.creates[0];
    assert_eq!(req.no_sandbox, Some(tmgr_ipc::api::NoSandbox::default()));
    assert!(req.permission_mode.is_none());
}

#[test]
fn the_pin_is_checked_once_per_request_and_a_plain_start_never_touches_it() {
    let w = privileged_world(true, true, true);
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            start(&w, json!({"mode":"bypass","pin":"wrong-pin"})),
            start(&w, json!({})),
        ],
    );
    assert_eq!(failures(&w), 1);
    assert!(r[1]["result"]["id"].is_string());
    let s = fake.0.lock().unwrap();
    assert!(s.creates[0].permission_mode.is_none() && s.creates[0].no_sandbox.is_none());
}

fn shell_world(allow: bool) -> World {
    let w = world();
    w.set_scope("laptop", |s| s.allow_shell = allow);
    tmgr_link::pin::set(&w.paths, PIN).unwrap();
    w
}

fn shell_fake() -> Fake {
    let f = Fake::default();
    f.0.lock().unwrap().shell_supported = true;
    f
}

fn open_shell(pin: &str) -> Value {
    json!({"id":1,"method":"shell.create","params":{"cwd":"/tmp","cols":80,"rows":24,"pin":pin}})
}

fn refusals(ev: &[Value]) -> Vec<&Value> {
    ev.iter()
        .filter(|e| e["event"] == "worker.shell_refused")
        .collect()
}

#[test]
fn every_shell_method_is_refused_and_audited_without_allow_shell() {
    let w = shell_world(false);
    let fake = shell_fake();
    let items = [
        json!({"id":1,"method":"shell.list","params":{}}),
        open_shell(PIN),
        json!({"id":3,"method":"shell.attach","params":{"session":"s_x","cols":80,"rows":24}}),
        json!({"id":4,"method":"shell.kill","params":{"session":"s_x"}}),
    ];
    let r = session(&w, "laptop", E1, &fake, &items);
    assert_eq!(r.len(), 4);
    for reply in &r {
        assert_eq!(reply["error"], "shell_disabled", "{reply}");
        assert_eq!(
            reply["message"],
            "remote shells are off for this link; on this machine run: tmgr link scope laptop --allow-shell",
            "{reply}"
        );
    }
    assert!(fake.calls().is_empty());
    let ev = w.audit();
    let refused = refusals(&ev);
    assert_eq!(refused.len(), 4);
    assert!(refused
        .iter()
        .all(|e| e["reason"] == "shell_off" && e["ip"] == "192.0.2.5" && e["link"] == "laptop"));
    assert_eq!(failures(&w), 0);
}

#[test]
fn a_shell_needs_the_pin_and_a_wrong_pin_counts_and_locks() {
    let w = shell_world(true);
    let fake = shell_fake();
    let mut items = vec![open_shell("")];
    items.extend((0..5).map(|_| open_shell("wrong-pin-value")));
    items.push(open_shell(PIN));
    let r = session(&w, "laptop", E1, &fake, &items);
    assert_eq!(r[0]["error"], "pin_required");
    for reply in &r[1..5] {
        assert_eq!(reply["error"], "pin_invalid");
    }
    assert_eq!(r[5]["error"], "pin_locked");
    assert_eq!(r[6]["error"], "pin_locked");
    assert_eq!(fake.called("shell.create"), 0);
    let log = serde_json::to_string(&w.audit()).unwrap();
    assert!(!log.contains(PIN) && !log.contains("wrong-pin-value"));
}

#[test]
fn a_shell_is_created_with_the_link_origin_and_audited_without_the_pin() {
    let w = shell_world(true);
    let fake = shell_fake();
    let items = [
        json!({"id":1,"method":"shell.create","params":{"cwd":"/tmp","command":"ls","name":"ops","cols":100,"rows":30,"pin":PIN}}),
    ];
    let r = session(&w, "laptop", E1, &fake, &items);
    let id = r[0]["result"]["id"].as_str().unwrap().to_string();
    assert_eq!(r[0]["result"]["kind"], "shell");
    assert!(r[0]["result"].get("argv").is_none());
    let made = fake.0.lock().unwrap().shell_creates.clone();
    assert_eq!(made.len(), 1);
    let origin = made[0].origin.clone().unwrap();
    assert_eq!(origin.link, "laptop");
    assert_eq!((made[0].cols, made[0].rows), (100, 30));
    assert_eq!(made[0].command.as_deref(), Some("ls"));
    let ev = w.audit();
    let open: Vec<&Value> = ev
        .iter()
        .filter(|e| e["event"] == "worker.shell_open")
        .collect();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0]["session"], json!(id));
    assert_eq!(open[0]["created"], true);
    assert_eq!(open[0]["fp"], "SHA256:laptop");
    let log = serde_json::to_string(&ev).unwrap();
    assert!(!log.contains(PIN));
}

#[test]
fn shell_params_are_validated_strictly() {
    let w = shell_world(true);
    let fake = shell_fake();
    let items = [
        json!({"id":1,"method":"shell.create","params":{"cwd":"relative","pin":PIN}}),
        json!({"id":2,"method":"shell.create","params":{"cwd":"/tmp","pin":PIN,"extra":1}}),
        json!({"id":3,"method":"shell.create","params":{"cwd":"/tmp","pin":PIN,"cols":0}}),
        json!({"id":4,"method":"shell.create","params":{"cwd":"/tmp","pin":PIN,"command":"a\nb"}}),
        json!({"id":5,"method":"shell.kill","params":{"session":"../x"}}),
        json!({"id":6,"method":"shell.create","params":{"cwd":"/tmp","pin":PIN,"name":"a\u{202e}b"}}),
        json!({"id":7,"method":"shell.create","params":{"cwd":"/tmp/a\u{2028}b","pin":PIN}}),
    ];
    let r = session(&w, "laptop", E1, &fake, &items);
    for reply in &r {
        assert_eq!(reply["error"], "invalid_params", "{reply}");
    }
    assert_eq!(failures(&w), 0);
    assert!(fake.calls().is_empty());
}

fn make_shell(w: &World, fake: &Fake, link: &'static str, enr: &'static str) -> String {
    let r = session(w, link, enr, fake, &[open_shell(PIN)]);
    r[0]["result"]["id"].as_str().unwrap().to_string()
}

#[test]
fn list_shows_only_this_links_live_shells_and_kill_is_owner_only() {
    let w = shell_world(true);
    w.set_scope("phone", |s| s.allow_shell = true);
    let fake = shell_fake();
    let mine = make_shell(&w, &fake, "laptop", E1);
    let theirs = make_shell(&w, &fake, "phone", E2);
    let run = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let run = run_id(&run[0]);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[json!({"id":1,"method":"shell.list","params":{}})],
    );
    let ids: Vec<&str> = r[0]["result"]["shells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [mine.as_str()]);
    let items = [
        json!({"id":1,"method":"shell.kill","params":{"session":theirs}}),
        json!({"id":2,"method":"shell.kill","params":{"session":run}}),
        json!({"id":3,"method":"shell.kill","params":{"session":mine}}),
        json!({"id":4,"method":"shell.kill","params":{"session":mine,"force":true}}),
    ];
    let r = session(&w, "laptop", E1, &fake, &items);
    assert_eq!(r[0]["error"], "not_found");
    assert_eq!(r[1]["error"], "forbidden");
    assert_eq!(r[2]["result"]["signal"], "hup");
    assert_eq!(r[3]["result"]["signal"], "kill");
    assert_eq!(
        fake.0.lock().unwrap().shell_kills,
        [
            (mine.clone(), "hup".to_string()),
            (mine, "kill".to_string())
        ]
    );
}

#[test]
fn a_shell_of_an_unknown_enrollment_is_forbidden_to_attach() {
    let w = shell_world(true);
    let fake = shell_fake();
    let foreign = shell_info(
        "s_shlfore",
        "/tmp",
        Some(Origin {
            link: "laptop".into(),
            generation: 77,
        }),
    );
    fake.0.lock().unwrap().sessions.push(foreign);
    fake.0.lock().unwrap().shell_supported = true;
    let items = [
        json!({"id":1,"method":"shell.attach","params":{"session":"s_shlfore","cols":80,"rows":24}}),
    ];
    let r = session(&w, "laptop", E1, &fake, &items);
    assert_eq!(r[0]["error"], "forbidden");
    assert_eq!(fake.called("shell.attach"), 0);
    let ev = w.audit();
    assert!(refusals(&ev).iter().any(|e| e["reason"] == "not_owner"));
}

#[test]
fn runs_methods_never_show_or_touch_shells_even_with_remote_control() {
    let w = shell_world(true);
    w.set_scope("laptop", |s| {
        s.remote_control = true;
        s.allow_attach_input = true;
    });
    let fake = shell_fake();
    fake.0.lock().unwrap().reports_modes = true;
    let sh = make_shell(&w, &fake, "laptop", E1);
    let items = [
        json!({"id":1,"method":"runs.list","params":{}}),
        json!({"id":2,"method":"runs.get","params":{"run":sh}}),
        json!({"id":3,"method":"runs.halt","params":{"run":sh}}),
        json!({"id":4,"method":"runs.rename","params":{"run":sh,"name":"x"}}),
        json!({"id":5,"method":"attach.open","params":{"run":sh}}),
        json!({"id":6,"method":"runs.paste_image","params":{"run":sh,"total":4,"offset":0,"data":"AAAA"}}),
    ];
    let r = session(&w, "laptop", E1, &fake, &items);
    assert_eq!(r[0]["result"]["runs"], json!([]));
    for reply in &r[1..] {
        assert!(reply["error"].is_string(), "{reply}");
    }
    assert_eq!(r[1]["error"], "not_found");
    assert_eq!(fake.called("attach.open"), 0);
    assert_eq!(fake.called("sessions.kill"), 0);
    assert_eq!(fake.called("sessions.rename"), 0);
    assert_eq!(fake.called("sessions.paste_image"), 0);
}

#[test]
fn a_shell_attach_forwards_input_through_the_attach_stream_and_audits_content_free() {
    let w = shell_world(true);
    let fake = shell_fake();
    let id = make_shell(&w, &fake, "laptop", E1);
    fake.push(ServerMsg::ProgramStatus(tmgr_ipc::api::ProgramStatusPush {
        session: id.clone(),
        records: vec![tmgr_ipc::api::ProgramRecord {
            id: None,
            state: tmgr_ipc::api::ProgramState::Working,
            kind: None,
            progress: Some(250),
            app: None,
            title: Some("t\u{1b}x".into()),
            msg: None,
            updated_ms: 1,
        }],
    }));
    let mut l = live(&w, "laptop", E1, &fake);
    let r = l.call(
        1,
        "shell.attach",
        json!({"session": id, "cols": 90, "rows": 30}),
    );
    assert_eq!(r["result"]["input"], true);
    let got = loop {
        let f = l.tx.recv().unwrap().expect("a frame");
        let v: Value = serde_json::from_slice(&f).unwrap();
        if v["type"] == "program_status" {
            break v;
        }
    };
    assert_eq!(got["records"][0]["progress"], 100);
    assert_eq!(got["records"][0]["title"], "t?x");
    l.say(Outgoing::Input("secret-keystrokes\r".into()));
    let end = Instant::now() + Duration::from_secs(5);
    while fake.0.lock().unwrap().attach_inputs.is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    l.say(Outgoing::Detach);
    l.finish();
    assert_eq!(
        fake.0.lock().unwrap().attach_inputs,
        [b"secret-keystrokes\r".to_vec()]
    );
    assert!(fake.0.lock().unwrap().sends.is_empty());
    assert_eq!(
        fake.0.lock().unwrap().shell_attach_origins[0].link,
        "laptop"
    );
    let ev = w.audit();
    let opens: Vec<&Value> = ev
        .iter()
        .filter(|e| e["event"] == "worker.shell_open" && e["created"] == false)
        .collect();
    assert_eq!(opens.len(), 1);
    let ends: Vec<&Value> = ev
        .iter()
        .filter(|e| e["event"] == "worker.shell_end")
        .collect();
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0]["input_bytes"], 18);
    assert!(ends[0]["duration_ms"].is_u64());
    assert_eq!(ends[0]["session"], json!(id));
    let log = serde_json::to_string(&ev).unwrap();
    assert!(!log.contains("secret-keystrokes") && !log.contains(PIN));
}

#[test]
fn dropping_allow_shell_ends_a_live_shell_attach_on_the_next_input() {
    let w = shell_world(true);
    let fake = shell_fake();
    let id = make_shell(&w, &fake, "laptop", E1);
    let mut l = live(&w, "laptop", E1, &fake);
    l.call(1, "shell.attach", json!({"session": id}));
    w.set_scope("laptop", |s| s.allow_shell = false);
    l.say(Outgoing::Input("ls\r".into()));
    match l.next(&id) {
        Some(Incoming::Closed(why)) => assert!(why.contains("no longer allowed"), "{why}"),
        other => panic!("{other:?}"),
    }
    l.finish();
    assert!(fake.0.lock().unwrap().attach_inputs.is_empty());
}

fn set_generation(w: &World, generation: u64) {
    Store::update(&w.paths, |s| {
        s.generations.insert("laptop".into(), generation);
        Ok(())
    })
    .unwrap();
}

fn shell_is_unreachable(w: &World, enr: &'static str, fake: &Fake, id: &str) {
    let items = [
        json!({"id":1,"method":"shell.list","params":{}}),
        json!({"id":2,"method":"shell.attach","params":{"session":id,"cols":80,"rows":24}}),
        json!({"id":3,"method":"shell.kill","params":{"session":id}}),
    ];
    let r = session(w, "laptop", enr, fake, &items);
    assert_eq!(r[0]["result"]["shells"], json!([]), "{}", r[0]);
    assert_eq!(r[1]["error"], "forbidden", "{}", r[1]);
    assert_eq!(r[2]["error"], "forbidden", "{}", r[2]);
    assert_eq!(fake.called("shell.attach"), 0);
    assert!(fake.0.lock().unwrap().shell_kills.is_empty());
}

#[test]
fn a_scope_bump_with_allow_shell_still_on_strands_the_old_shell() {
    let w = shell_world(true);
    let fake = shell_fake();
    let id = make_shell(&w, &fake, "laptop", E1);
    set_generation(&w, 10);
    shell_is_unreachable(&w, E1, &fake, &id);
}

#[test]
fn deny_then_allow_again_does_not_revive_an_old_shell() {
    let w = shell_world(true);
    let fake = shell_fake();
    let id = make_shell(&w, &fake, "laptop", E1);
    w.set_scope("laptop", |s| s.allow_shell = false);
    set_generation(&w, 10);
    w.set_scope("laptop", |s| s.allow_shell = true);
    set_generation(&w, 11);
    shell_is_unreachable(&w, E1, &fake, &id);
}

#[test]
fn removing_and_re_enrolling_leaves_the_old_shell_unreachable() {
    let w = shell_world(true);
    let fake = shell_fake();
    let id = make_shell(&w, &fake, "laptop", E1);
    Store::update(&w.paths, |s| {
        s.leaders.get_mut("laptop").unwrap().enrollment = E2.into();
        s.generations.insert("laptop".into(), 10);
        Ok(())
    })
    .unwrap();
    shell_is_unreachable(&w, E2, &fake, &id);
}

#[test]
fn a_generation_bump_ends_a_live_shell_attach_even_with_allow_shell_on() {
    let w = shell_world(true);
    let fake = shell_fake();
    let id = make_shell(&w, &fake, "laptop", E1);
    let mut l = live(&w, "laptop", E1, &fake);
    l.call(1, "shell.attach", json!({"session": id}));
    set_generation(&w, 10);
    l.say(Outgoing::Input("ls\r".into()));
    match l.next(&id) {
        Some(Incoming::Closed(_)) => {}
        other => panic!("{other:?}"),
    }
    l.finish();
    assert!(fake.0.lock().unwrap().attach_inputs.is_empty());
}

fn audit_failing_shell_create(kill_fails: bool, stays_alive: bool) -> (World, Fake, Vec<Value>) {
    let w = shell_world(true);
    let fake = shell_fake();
    {
        let mut s = fake.0.lock().unwrap();
        s.break_audit_on_shell_create = Some(w.paths.clone());
        s.fail_shell_kill = kill_fails;
        s.kill_leaves_shell_alive = stays_alive;
    }
    let r = session(&w, "laptop", E1, &fake, &[open_shell(PIN)]);
    (w, fake, r)
}

#[test]
fn a_shell_whose_open_audit_fails_is_killed_and_confirmed_gone_without_polling_on() {
    let (_w, fake, r) = audit_failing_shell_create(false, false);
    assert_eq!(r[0]["error"], "audit_unavailable", "{}", r[0]);
    let s = fake.0.lock().unwrap();
    assert_eq!(s.shell_kills.len(), 1);
    assert_eq!(s.shell_kills[0].1, "kill");
    assert_eq!(s.lists_after_kill, 1);
}

#[test]
fn a_shell_that_keeps_listing_after_the_kill_is_polled_until_the_deadline_and_refused() {
    let (_w, fake, r) = audit_failing_shell_create(false, true);
    assert_eq!(r[0]["error"], "audit_unavailable", "{}", r[0]);
    let s = fake.0.lock().unwrap();
    assert_eq!(s.shell_kills.len(), 1);
    assert!(s.lists_after_kill >= 5, "{}", s.lists_after_kill);
}

#[test]
fn a_shell_hidden_by_a_generation_change_during_containment_is_not_a_confirmed_exit() {
    let w = shell_world(true);
    let fake = shell_fake();
    {
        let mut s = fake.0.lock().unwrap();
        s.break_audit_on_shell_create = Some(w.paths.clone());
        s.kill_leaves_shell_alive = true;
        s.hide_after_kill = true;
        s.bump_generation_on_kill = Some(w.paths.clone());
    }
    let r = session(&w, "laptop", E1, &fake, &[open_shell(PIN)]);
    assert_eq!(r[0]["error"], "audit_unavailable", "{}", r[0]);
    assert_eq!(fake.0.lock().unwrap().lists_after_kill, 1);
}

#[test]
fn when_the_kill_after_a_failed_open_audit_errors_the_request_is_still_refused() {
    let (_w, fake, r) = audit_failing_shell_create(true, true);
    assert_eq!(r[0]["error"], "audit_unavailable", "{}", r[0]);
    assert_eq!(fake.0.lock().unwrap().shell_kills.len(), 1);
}

fn lost_create_reply(stays_alive: bool) -> (Fake, String, Value) {
    let w = shell_world(true);
    let fake = shell_fake();
    let old = make_shell(&w, &fake, "laptop", E1);
    {
        let mut s = fake.0.lock().unwrap();
        s.lose_shell_create_reply = true;
        s.kill_leaves_shell_alive = stays_alive;
    }
    let r = session(&w, "laptop", E1, &fake, &[open_shell(PIN)]);
    (fake, old, r[0].clone())
}

#[test]
fn a_shell_created_behind_a_lost_reply_is_killed_and_confirmed_gone() {
    let (fake, old, r) = lost_create_reply(false);
    assert!(r.get("error").is_some(), "{r}");
    let s = fake.0.lock().unwrap();
    assert_eq!(s.shell_kills.len(), 1);
    assert_ne!(s.shell_kills[0].0, old);
    assert_eq!(s.shell_kills[0].1, "kill");
    assert_eq!(s.lists_after_kill, 1);
    assert!(s.sessions.iter().any(|x| x.id == old));
}

#[test]
fn a_shell_behind_a_lost_reply_that_stays_alive_is_polled_until_the_deadline() {
    let (fake, old, r) = lost_create_reply(true);
    assert!(r.get("error").is_some(), "{r}");
    let s = fake.0.lock().unwrap();
    assert_eq!(s.shell_kills.len(), 1);
    assert_ne!(s.shell_kills[0].0, old);
    assert!(s.lists_after_kill >= 5, "{}", s.lists_after_kill);
}

#[test]
fn a_refused_shell_create_is_not_reconciled() {
    let w = shell_world(true);
    let fake = shell_fake();
    make_shell(&w, &fake, "laptop", E1);
    fake.0.lock().unwrap().refuse_shell_create = Some("limit");
    session(&w, "laptop", E1, &fake, &[open_shell(PIN)]);
    assert!(fake.0.lock().unwrap().shell_kills.is_empty());
}

#[test]
fn the_runner_shell_limit_is_audited_as_a_limit_refusal() {
    let w = shell_world(true);
    let fake = shell_fake();
    fake.0.lock().unwrap().refuse_shell_create = Some("limit");
    let r = session(&w, "laptop", E1, &fake, &[open_shell(PIN)]);
    assert_eq!(r[0]["error"], "limit", "{}", r[0]);
    let ev = w.audit();
    assert!(refusals(&ev).iter().any(|e| e["reason"] == "limit"));
    assert_eq!(failures(&w), 0);
}

#[test]
fn the_shell_methods_are_advertised_in_hello() {
    for m in ["shell.list", "shell.create", "shell.attach", "shell.kill"] {
        assert!(proto::METHODS.contains(&m));
    }
}

fn call(method: &str, params: Value) -> Value {
    json!({"id":1,"method":method,"params":params})
}

fn owned(w: &World, name: &str, enr: &str, run: &str) -> bool {
    tmgr_link::ownership::Runs::lock(&w.paths)
        .unwrap()
        .owns(name, enr, run)
}

#[test]
fn remove_stops_a_live_owned_run_then_removes_and_forgets_it() {
    let w = world();
    let fake = Fake::default();
    let made = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&made[0]);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[call("runs.remove", json!({"run": id}))],
    );
    assert_eq!(r[0]["result"], json!({"id": id, "removed": true}));
    let calls = fake.calls();
    let kill = calls.iter().position(|c| c == "sessions.kill").unwrap();
    let remove = calls.iter().position(|c| c == "sessions.remove").unwrap();
    assert!(kill < remove, "{calls:?}");
    assert!(fake.0.lock().unwrap().sessions.is_empty());
    assert!(!owned(&w, "laptop", E1, &id));
    assert!(w.audit().iter().any(|e| e["event"] == "worker.run_removed"));
}

#[test]
fn remove_of_an_exited_run_does_not_kill_and_a_foreign_run_is_not_found() {
    let w = world();
    let fake = Fake::default();
    let mine = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&mine[0]);
    let theirs = session(
        &w,
        "phone",
        E2,
        &fake,
        &[create(&w, json!({"task":"w1:8"}))],
    );
    let other = run_id(&theirs[0]);
    fake.exit(&id);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            call("runs.remove", json!({"run": other})),
            call("runs.remove", json!({"run": id})),
        ],
    );
    assert_eq!(r[0]["error"], "not_found");
    assert_eq!(r[1]["result"]["removed"], true);
    assert_eq!(fake.called("sessions.kill"), 0);
    assert_eq!(fake.called("sessions.remove"), 1);
    assert!(owned(&w, "phone", E2, &other));
}

fn exited_run(w: &World, fake: &Fake) -> String {
    let made = session(w, "laptop", E1, fake, &[create(w, json!({}))]);
    let id = run_id(&made[0]);
    fake.exit(&id);
    id
}

#[test]
fn resume_records_the_new_run_forgets_the_old_and_passes_the_link_origin() {
    let w = world();
    let fake = Fake::default();
    let id = exited_run(&w, &fake);
    let first_origin = fake.0.lock().unwrap().creates[0].origin.clone().unwrap();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[call(
            "runs.resume",
            json!({"run": id, "cols": 100, "rows": 30}),
        )],
    );
    let new = run_id(&r[0]);
    assert_ne!(new, id);
    assert_eq!(r[0]["result"]["old"], json!(id));
    assert_eq!(r[0]["result"]["resumed"], true);
    {
        let s = fake.0.lock().unwrap();
        assert_eq!(s.resumes.len(), 1);
        assert_eq!(s.resumes[0].0, id);
        assert_eq!(s.resumes[0].1.link, "laptop");
        assert_eq!(s.resumes[0].1.generation, first_origin.generation);
        assert_eq!((s.resumes[0].2, s.resumes[0].3), (100, 30));
    }
    assert!(owned(&w, "laptop", E1, &new));
    assert!(!owned(&w, "laptop", E1, &id));
    let ev = w.audit();
    let done = ev
        .iter()
        .find(|e| e["event"] == "worker.run_resumed")
        .unwrap();
    assert_eq!(done["run"], json!(new));
    assert_eq!(done["from"], json!(id));
    assert!(!r[0].to_string().contains("secret-flag"));
}

#[test]
fn resume_of_a_live_run_is_busy_and_changes_nothing() {
    let w = world();
    let fake = Fake::default();
    let made = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&made[0]);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[call("runs.resume", json!({"run": id}))],
    );
    assert_eq!(r[0]["error"], "busy");
    assert!(owned(&w, "laptop", E1, &id));
}

#[test]
fn resume_restart_and_fork_refuse_runs_this_link_did_not_start() {
    let w = world();
    w.set_scope("laptop", |s| {
        s.remote_control = true;
        s.include_bypass = true;
    });
    let fake = Fake::default();
    fake.0.lock().unwrap().reports_modes = true;
    let theirs = session(
        &w,
        "phone",
        E2,
        &fake,
        &[create(&w, json!({"task":"w1:8"}))],
    );
    let other = run_id(&theirs[0]);
    fake.exit(&other);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            call("runs.resume", json!({"run": other})),
            call("runs.restart", json!({"run": other})),
            call("runs.fork", json!({"run": other})),
        ],
    );
    for rep in &r {
        assert_eq!(rep["error"], "forbidden", "{rep}");
        assert!(rep["message"]
            .as_str()
            .unwrap()
            .contains("only runs this link started"));
    }
    assert_eq!(
        fake.called("sessions.resume") + fake.called("sessions.fork"),
        0
    );
}

#[test]
fn a_bypass_run_cannot_be_resumed_restarted_or_forked_over_the_link() {
    let w = world();
    let fake = Fake::default();
    let id = exited_run(&w, &fake);
    fake.0.lock().unwrap().sessions[0].permission_mode = Some("bypass".into());
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            call("runs.resume", json!({"run": id})),
            call("runs.restart", json!({"run": id})),
            call("runs.fork", json!({"run": id})),
        ],
    );
    for rep in &r {
        assert_eq!(rep["error"], "forbidden", "{rep}");
        assert!(rep["message"]
            .as_str()
            .unwrap()
            .contains("bypass or no-sandbox"));
    }
    assert_eq!(
        fake.called("sessions.resume") + fake.called("sessions.fork"),
        0
    );
    assert_eq!(fake.called("sessions.kill"), 0);
}

#[test]
fn a_run_whose_folder_left_the_scope_or_whose_agent_is_gone_is_not_revived() {
    let w = world();
    let fake = Fake::default();
    let id = exited_run(&w, &fake);
    w.set_scope("laptop", |s| s.repos = vec![w.outside.clone()]);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            call("runs.resume", json!({"run": id})),
            call("runs.fork", json!({"run": id})),
        ],
    );
    assert_eq!(r[0]["error"], "forbidden");
    assert_eq!(r[1]["error"], "forbidden");
    w.set_scope("laptop", |s| {
        s.repos = vec![w.repo.clone()];
        s.agents = vec!["other".into()];
    });
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[call("runs.resume", json!({"run": id}))],
    );
    assert_eq!(r[0]["error"], "forbidden");
    assert_eq!(
        fake.called("sessions.resume") + fake.called("sessions.fork"),
        0
    );
}

#[test]
fn revive_respects_the_max_of_live_runs() {
    let w = world();
    let fake = Fake::default();
    let made = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[create(&w, json!({})), create(&w, json!({"task":"w1:8"}))],
    );
    let id = run_id(&made[0]);
    fake.exit(&id);
    w.set_scope("laptop", |s| s.max = 1);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            call("runs.resume", json!({"run": id})),
            call("runs.fork", json!({"run": id})),
        ],
    );
    assert_eq!(r[0]["error"], "forbidden");
    assert!(r[0]["message"].as_str().unwrap().contains("max"));
    assert_eq!(r[1]["error"], "forbidden");
}

#[test]
fn restart_of_a_live_run_stops_it_then_resumes() {
    let w = world();
    let fake = Fake::default();
    let made = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&made[0]);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[call("runs.restart", json!({"run": id}))],
    );
    let new = run_id(&r[0]);
    assert_eq!(r[0]["result"]["old"], json!(id));
    let calls = fake.calls();
    let kill = calls.iter().position(|c| c == "sessions.kill").unwrap();
    let resume = calls.iter().position(|c| c == "sessions.resume").unwrap();
    assert!(kill < resume, "{calls:?}");
    assert!(owned(&w, "laptop", E1, &new) && !owned(&w, "laptop", E1, &id));
    assert!(w
        .audit()
        .iter()
        .any(|e| e["event"] == "worker.run_restarted"));
}

#[test]
fn restart_at_the_max_still_works_because_the_run_frees_its_own_slot() {
    let w = world();
    let fake = Fake::default();
    let made = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[create(&w, json!({})), create(&w, json!({"task":"w1:9"}))],
    );
    let id = run_id(&made[0]);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[call("runs.restart", json!({"run": id}))],
    );
    assert!(r[0]["result"]["id"].is_string(), "{:?}", r[0]);
}

#[test]
fn fork_keeps_the_old_record_and_adds_the_new_one() {
    let w = world();
    let fake = Fake::default();
    let made = session(&w, "laptop", E1, &fake, &[create(&w, json!({}))]);
    let id = run_id(&made[0]);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[call("runs.fork", json!({"run": id, "name": " side "}))],
    );
    let new = run_id(&r[0]);
    assert_eq!(r[0]["result"], json!({"id": new, "from": id}));
    assert!(owned(&w, "laptop", E1, &id) && owned(&w, "laptop", E1, &new));
    let s = fake.0.lock().unwrap();
    assert_eq!(s.forks[0].0, id);
    assert_eq!(s.forks[0].1.link, "laptop");
    assert_eq!(s.forks[0].2.as_deref(), Some("side"));
    drop(s);
    assert!(w.audit().iter().any(|e| e["event"] == "worker.run_forked"));
}

#[test]
fn an_old_runner_without_the_capability_is_relayed_as_unsupported() {
    let w = world();
    let fake = Fake::default();
    let id = exited_run(&w, &fake);
    fake.0.lock().unwrap().no_resume_cap = true;
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            call("runs.resume", json!({"run": id})),
            call("runs.fork", json!({"run": id})),
        ],
    );
    for rep in &r {
        assert_eq!(rep["error"], "unsupported", "{rep}");
    }
    assert!(r[0]["message"]
        .as_str()
        .unwrap()
        .contains("tmgr runner restart"));
    assert!(owned(&w, "laptop", E1, &id));
}

#[test]
fn the_new_methods_validate_their_parameters() {
    let w = world();
    let fake = Fake::default();
    let long = "n".repeat(65);
    let cases = [
        call("runs.remove", json!({"run": "a b"})),
        call("runs.remove", json!({"run": "x/y"})),
        call("runs.remove", json!({})),
        call("runs.remove", json!({"run": "s_x", "force": true})),
        call("runs.resume", json!({"run": "s_x", "cols": 0})),
        call("runs.resume", json!({"run": "s_x", "rows": 9999})),
        call("runs.resume", json!({"run": "s_x", "cols": "80"})),
        call("runs.resume", json!({"run": "s_x", "name": "x"})),
        call("runs.restart", json!({"run": "s_x", "mode": "bypass"})),
        call("runs.fork", json!({"run": "s_x", "name": long})),
        call("runs.fork", json!({"run": "s_x", "name": "a\nb"})),
        call("runs.fork", json!({"run": "s_x", "on": "spark"})),
        call("folders.projects", json!({"x": 1})),
        call("folders.browse", json!({"dir": "relative"})),
        call("folders.browse", json!({"dir": "/a\u{0007}"})),
        call("folders.browse", json!({"dir": "/a", "x": 1})),
        call("folders.worktrees", json!({"repo": "rel"})),
        call("folders.pin", json!({})),
        call("folders.unpin", json!({"path": "nope"})),
    ];
    let r = session(&w, "laptop", E1, &fake, &cases);
    assert_eq!(r.len(), cases.len());
    for (i, rep) in r.iter().enumerate() {
        assert!(
            ["bad_params", "forbidden"].contains(&rep["error"].as_str().unwrap_or("")),
            "case {i}: {rep}"
        );
    }
    assert!(fake.calls().is_empty(), "{:?}", fake.calls());
}

#[test]
fn folders_are_refused_outside_the_scope_and_when_it_has_no_repos() {
    let w = world();
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            call("folders.browse", json!({"dir": w.outside})),
            call("folders.browse", json!({"dir": "/"})),
            call("folders.pin", json!({"path": w.outside})),
            call("folders.worktrees", json!({"repo": w.outside})),
            call("folders.browse", json!({"dir": w.repo})),
        ],
    );
    for rep in &r[..4] {
        assert_eq!(rep["error"], "forbidden", "{rep}");
    }
    assert_eq!(r[4]["result"]["dir"], json!(w.repo));
    w.set_scope("laptop", |s| s.repos = vec![]);
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            call("folders.projects", json!({})),
            call("folders.browse", json!({"dir": w.outside})),
            call("folders.browse", json!({"dir": "/"})),
            call("folders.pin", json!({"path": w.repo})),
        ],
    );
    for rep in &r {
        assert_eq!(rep["error"], "forbidden", "{rep}");
    }
}

#[test]
fn folders_do_not_reach_the_worktrees_sibling_or_escape_with_dot_dot() {
    let w = world();
    let sibling = format!("{}-worktrees", w.repo);
    std::fs::create_dir_all(format!("{sibling}/feature")).unwrap();
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            call("folders.browse", json!({"dir": sibling})),
            call("folders.pin", json!({"path": format!("{sibling}/feature")})),
            call(
                "folders.pin",
                json!({"path": format!("{}/../../nowhere", w.repo)}),
            ),
            call("folders.worktrees", json!({"repo": sibling})),
            call(
                "folders.browse",
                json!({"dir": format!("{sibling}/missing")}),
            ),
        ],
    );
    for rep in &r {
        assert_eq!(rep["error"], "forbidden", "{rep}");
    }
}

#[test]
fn projects_list_only_scope_repos_and_the_runs_this_link_may_see() {
    let w = world();
    let mine = format!("{}/mine", w.repo);
    let theirs = format!("{}/theirs", w.repo);
    std::fs::create_dir(&mine).unwrap();
    std::fs::create_dir(&theirs).unwrap();
    let fake = Fake::default();
    session(
        &w,
        "laptop",
        E1,
        &fake,
        &[create(&w, json!({"repo": mine}))],
    );
    session(
        &w,
        "phone",
        E2,
        &fake,
        &[create(&w, json!({"repo": theirs, "task":"w1:8"}))],
    );
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[call("folders.projects", json!({}))],
    );
    let paths: Vec<String> = r[0]["result"]["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["path"].as_str().unwrap().to_string())
        .collect();
    assert!(paths.contains(&w.repo), "{paths:?}");
    assert!(paths.contains(&mine), "{paths:?}");
    assert!(!paths.contains(&theirs), "{paths:?}");
    let live = r[0]["result"]["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["path"] == json!(mine))
        .unwrap()["live"]
        .clone();
    assert_eq!(live, 1);
}

#[test]
fn projects_include_other_runs_only_with_remote_control_and_never_shells() {
    let w = world();
    let theirs = format!("{}/theirs", w.repo);
    std::fs::create_dir(&theirs).unwrap();
    let fake = Fake::default();
    fake.0.lock().unwrap().reports_modes = true;
    session(
        &w,
        "phone",
        E2,
        &fake,
        &[create(&w, json!({"repo": theirs, "task":"w1:8"}))],
    );
    fake.0
        .lock()
        .unwrap()
        .sessions
        .push(shell_info("s_shl000001", &w.repo, None));
    let list = |w: &World| {
        let r = session(
            w,
            "laptop",
            E1,
            &fake,
            &[call("folders.projects", json!({}))],
        );
        r[0]["result"]["projects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p["path"].as_str().unwrap().to_string(), p["live"].clone()))
            .collect::<Vec<_>>()
    };
    let before = list(&w);
    assert!(!before.iter().any(|(p, _)| *p == theirs));
    assert!(before.iter().all(|(_, live)| *live == 0));
    w.set_scope("laptop", |s| s.remote_control = true);
    let after = list(&w);
    assert!(after.iter().any(|(p, live)| *p == theirs && *live == 1));
    assert!(after.iter().any(|(p, live)| *p == w.repo && *live == 0));
}

#[test]
fn pins_live_in_a_per_link_file_and_do_not_leak_between_links() {
    let w = world();
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[call("folders.pin", json!({"path": w.repo}))],
    );
    assert_eq!(r[0]["result"]["pins"], json!([w.repo]));
    let file = w.paths.link_dir().join("folder-pins").join("laptop.toml");
    assert!(file.is_file());
    assert!(!w
        .paths
        .link_dir()
        .join("folder-pins")
        .join("phone.toml")
        .exists());
    let r = session(
        &w,
        "phone",
        E2,
        &fake,
        &[call("folders.projects", json!({}))],
    );
    assert_eq!(r[0]["result"]["pins"], json!([]));
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[
            call("folders.projects", json!({})),
            call("folders.unpin", json!({"path": w.repo})),
        ],
    );
    assert_eq!(r[0]["result"]["pins"], json!([w.repo]));
    assert_eq!(r[1]["result"]["pins"], json!([]));
    assert!(w
        .audit()
        .iter()
        .any(|e| e["method"] == "folders.pin" && e["decision"] == "accepted"));
}

#[test]
fn folder_replies_fit_one_frame() {
    let w = world();
    for i in 0..300 {
        std::fs::create_dir(format!("{}/{}{i}", w.repo, "d".repeat(100))).unwrap();
    }
    let fake = Fake::default();
    let r = session(
        &w,
        "laptop",
        E1,
        &fake,
        &[call("folders.browse", json!({"dir": w.repo}))],
    );
    assert!(r[0]["result"]["entries"].as_array().unwrap().len() <= 200);
    assert!(r[0].to_string().len() < MAX_FRAME);
}
