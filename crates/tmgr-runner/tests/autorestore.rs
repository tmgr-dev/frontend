#![cfg(unix)]
mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use tmgr_ipc::api::{ExePin, ExternalResume, NoSandbox, RunCreateReq, SessionInfo, StateKind};
use tmgr_ipc::chat::RoomRef;
use tmgr_runner::client::Client;
use tmgr_runner::restore;

const HOST: &str = env!("CARGO_BIN_EXE_tmgr-runner-host");
const U1: &str = "2f0e1c3a-5b7d-4e8f-9a1b-3c4d5e6f7a8b";
const U2: &str = "7c1d9e2b-4a6f-4b3c-8d5e-0f1a2b3c4d5e";
const OC: &str = "ses_dae3f7157ffewm4GNNzoVuBplk";
const AGY: &str = "Ab12Cd34ef9z";
const FLAGGED: &str =
    "[resume]\nargs = [\"--resumed\"]\nby_id = [\"--resume-id\", \"{resume_id}\"]\n\
    [permission_modes]\nask = [\"--ask\"]\nbypass = [\"--yolo\"]\n";

const AGENT: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "codex-cli $(cat "$(dirname "$0")/codex-version" 2>/dev/null || echo 0.164.0)"; exit 0; fi
trap 'kill $! 2>/dev/null; sleep 0.1; kill $! 2>/dev/null; sleep 0.2; kill $! 2>/dev/null; exit 0' HUP TERM
echo "args:$*" >> ./log
if [ -f ./leak ]; then (trap '' TERM HUP; exec sleep 600) & echo $! > ./leakpid; fi
if [ -f ./announce ]; then cat ./announce; rm -f ./announce; fi
if [ -f "$HOME/marker" ]; then echo "home:kept" >> ./log; else echo x > "$HOME/marker"; echo "home:new" >> ./log; fi
if [ -f ./exit-now ]; then exit 0; fi
echo ready
sleep 600 &
wait
"#;

fn private_dir(path: &Path) {
    fs::create_dir_all(path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn sessions_available() -> bool {
    let abi = tmgr_runner::daemon::landlock_abi();
    if cfg!(target_os = "linux") && abi < 6 {
        common::skip_without_landlock(&format!("Landlock ABI {abi} < 6"));
        return false;
    }
    true
}

struct H {
    tmp: tempfile::TempDir,
    run: PathBuf,
    homes: PathBuf,
    work: PathBuf,
    env: Vec<(String, String)>,
    runner: Option<Child>,
    agent_id: String,
}

impl H {
    fn new(resume: &str) -> H {
        H::agent("claude-code", resume)
    }

    fn agent(id: &str, resume: &str) -> H {
        let tmp = tempfile::Builder::new()
            .prefix("rm")
            .tempdir_in("/tmp")
            .unwrap();
        private_dir(tmp.path());
        let (run, homes, work, agents) = (
            tmp.path().join("r"),
            tmp.path().join("h"),
            tmp.path().join("w"),
            tmp.path().join("a"),
        );
        for d in [&run, &homes, &work, &agents] {
            private_dir(d);
        }
        let script = work.join("agent.sh");
        fs::write(&script, AGENT).unwrap();
        fs::write(
            agents.join(format!("{id}.toml")),
            format!(
                "id = \"{id}\"\nname = \"Fake\"\ncommand = [\"/bin/sh\", {:?}]\n{resume}\n[status]\nblocked = ['(?i)do you want to proceed']\n",
                script.display().to_string()
            ),
        )
        .unwrap();
        H {
            tmp,
            run,
            homes,
            work,
            env: Vec::new(),
            runner: None,
            agent_id: id.to_string(),
        }
    }

    fn full() -> H {
        H::new("[resume]\nargs = [\"--resumed\"]\nby_id = [\"--resume-id\", \"{resume_id}\"]\n")
    }

    fn start(&mut self) {
        let err = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.tmp.path().join("runner.err"))
            .unwrap();
        self.runner = Some(
            Command::new(HOST)
                .args(["runner", "serve"])
                .envs(self.env.iter().cloned())
                .env("HOME", self.tmp.path())
                .env("TMGR_RUNNER_DIR", &self.run)
                .env("TMGR_RUNNER_HOMES", &self.homes)
                .env("TMGR_AGENTS_DIR", self.tmp.path().join("a"))
                .env("XDG_CONFIG_HOME", self.tmp.path().join("c"))
                .env("TMGR_USAGE_DIR", self.usage_dir())
                .env("XDG_DATA_HOME", self.tmp.path().join("xdg-data"))
                .env("TMGR_T0_QUIET_MS", "5000")
                .env("TMGR_RESTORE_FORGET_MS", "300")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(err)
                .spawn()
                .unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while Client::connect(&self.run).is_err() {
            assert!(Instant::now() < deadline, "runner did not start");
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn runner_log(&self) -> String {
        fs::read_to_string(self.tmp.path().join("runner.err")).unwrap_or_default()
    }

    fn config(&self, body: &str) {
        let dir = self.tmp.path().join("c").join("tmgr");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("config.toml"), body).unwrap();
    }

    fn crash(&mut self, sessions: &[&SessionInfo]) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !sessions.iter().all(|s| {
            fs::read_to_string(self.run.join("runner-up.json"))
                .is_ok_and(|b| b.contains(&format!("\"{}\"", s.id)))
        }) {
            assert!(
                Instant::now() < deadline,
                "no heartbeat listed the sessions"
            );
            thread::sleep(Duration::from_millis(50));
        }
        let pids: Vec<i32> = sessions
            .iter()
            .filter_map(|s| fs::read_to_string(self.sdir(&s.id).join("shim.pid")).ok())
            .filter_map(|p| p.trim().parse().ok())
            .collect();
        if let Some(mut r) = self.runner.take() {
            let _ = r.kill();
            let _ = r.wait();
        }
        for s in sessions {
            unsafe {
                libc::kill(-(s.child_pid as i32), libc::SIGKILL);
                libc::kill(s.child_pid as i32, libc::SIGKILL);
            }
        }
        for p in pids {
            unsafe { libc::kill(p, libc::SIGKILL) };
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        while sessions
            .iter()
            .any(|s| restore::group_may_run(s.child_pid, None, None))
        {
            assert!(Instant::now() < deadline, "child outlived the kill");
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn wait_restored(&self, old: &str) -> SessionInfo {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(s) = self
                .client()
                .list()
                .unwrap()
                .into_iter()
                .find(|s| s.resumed_from.as_deref() == Some(old))
            {
                return s;
            }
            assert!(
                Instant::now() < deadline,
                "{old} was not restored: {}",
                self.runner_log()
            );
            thread::sleep(Duration::from_millis(100));
        }
    }

    fn assert_not_restored(&self, old: &str) {
        thread::sleep(Duration::from_secs(2));
        let list = self.client().list().unwrap();
        assert!(
            list.iter().all(|s| s.resumed_from.as_deref() != Some(old)),
            "restored: {list:?}"
        );
    }

    fn usage_dir(&self) -> PathBuf {
        self.tmp.path().join("usage")
    }

    fn stop_runner(&mut self) {
        if let Some(mut r) = self.runner.take() {
            let _ = r.kill();
            let _ = r.wait();
        }
    }

    fn client(&self) -> Client {
        let c = Client::connect(&self.run).unwrap();
        c.set_timeouts(Duration::from_secs(60)).unwrap();
        c
    }

    fn sdir(&self, id: &str) -> PathBuf {
        self.run.join("sessions").join(id)
    }

    fn req(&self) -> RunCreateReq {
        RunCreateReq {
            manager: false,
            team: None,
            finish_marker: false,
            parent_session: None,
            spawn_card: None,
            prompt: None,
            clones: Vec::new(),
            profile: self.agent_id.clone(),
            task: None,
            cwd: self.work.display().to_string(),
            name: Some("fake-run".into()),
            model: None,
            cols: 80,
            rows: 24,
            bundle: None,
            bundle_sha256: None,
            cwd_pin: None,
            origin: None,
            permission_mode: None,
            start_key: None,
            clone_of: None,
            trust_cwd: None,
            trust_via_repo: None,
            agent_work: false,
            cloud: None,
            unattended: false,
            exe_pin: None,
            argv_sha256: None,
            no_sandbox: None,
            external_resume: None,
            permission_cards: false,
            checkpoints: false,
        }
    }

    fn log(&self) -> String {
        fs::read_to_string(self.work.join("log")).unwrap_or_default()
    }

    fn wait_log(&self, needle: &str, count: usize) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while self.log().matches(needle).count() < count {
            assert!(
                Instant::now() < deadline,
                "log never had {count}x {needle:?}: {:?} {}",
                self.log(),
                self.runner_log()
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn state_of(&self, id: &str) -> Option<tmgr_ipc::api::State> {
        self.client()
            .list()
            .unwrap()
            .into_iter()
            .find(|s| s.id == id)
            .map(|s| s.state)
    }

    #[track_caller]
    fn wait_exited(&self, id: &str) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if self
                .state_of(id)
                .is_some_and(|s| s.kind == StateKind::Exited)
            {
                return;
            }
            if Instant::now() >= deadline {
                let ps = Command::new("ps")
                    .args(["-A", "-o", "pid,ppid,pgid,stat,command"])
                    .output()
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                    .unwrap_or_default();
                let ps: Vec<&str> = ps
                    .lines()
                    .filter(|l| l.contains(self.tmp.path().to_str().unwrap()) || l.contains("PID"))
                    .collect();
                panic!(
                    "{id} did not exit: {:?}\n{}\nlog:{}",
                    self.state_of(id),
                    ps.join("\n"),
                    self.log()
                );
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn stop(&self, id: &str) {
        let pid = self.stop_leaving_group(id);
        let deadline = Instant::now() + Duration::from_secs(15);
        while restore::group_may_run(pid, None, None) {
            if Instant::now() >= deadline {
                let ps = Command::new("ps")
                    .args(["-A", "-o", "pid,ppid,pgid,stat,command"])
                    .output()
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                    .unwrap_or_default();
                panic!("process group {pid} of {id} outlived its exit:\n{ps}");
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn stop_leaving_group(&self, id: &str) -> u32 {
        let pid = self
            .client()
            .list()
            .unwrap()
            .into_iter()
            .find(|s| s.id == id)
            .map_or(0, |s| s.child_pid);
        self.client().kill(id, "term").unwrap();
        self.wait_exited(id);
        pid
    }

    fn lines(&self, id: &str) -> Vec<String> {
        self.client().text(id, Some(2000)).unwrap().lines
    }

    fn wait_line(&self, id: &str, needle: &str) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if self.lines(id).iter().any(|l| l.contains(needle)) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{needle:?} never shown: {:?}",
                self.lines(id)
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn run(&self, edit: impl FnOnce(&mut RunCreateReq)) -> SessionInfo {
        let mut req = self.req();
        req.cwd = fs::canonicalize(&self.work).unwrap().display().to_string();
        edit(&mut req);
        let before = self.log().matches("home:").count();
        let s = self.client().create_run(req).unwrap();
        self.wait_log("home:", before + 1);
        s
    }

    fn external(&self, id: &str) -> SessionInfo {
        self.run(|r| {
            r.no_sandbox = Some(NoSandbox::default());
            r.external_resume = Some(ExternalResume {
                id: id.into(),
                fork: false,
            });
        })
    }

    fn crash_and_restart(&mut self, s: &SessionInfo) {
        self.crash(&[s]);
        self.start();
    }
}

fn restored_line(h: &H, old: &str) -> bool {
    h.runner_log().lines().any(|l| {
        l.contains(&format!("session {old} restored as ")) && l.contains("after runner restart")
    })
}

#[test]
fn a_crashed_session_is_restored_with_a_note_a_log_line_and_the_old_one_is_gone() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let first = h.external(U1);
    h.crash_and_restart(&first);
    let new = h.wait_restored(&first.id);
    assert_ne!(new.id, first.id);
    assert_eq!(new.name, "fake-run");
    h.wait_log("args:", 2);
    assert!(
        h.log().contains(&format!("args:--resume-id {U1}\n")),
        "{}",
        h.log()
    );
    assert!(new.no_sandbox);
    assert_eq!(h.client().list().unwrap().len(), 1);
    assert!(!h.sdir(&first.id).exists());
    assert!(restored_line(&h, &first.id), "{}", h.runner_log());
    h.wait_line(&new.id, "Restored after runner restart");
    let room = RoomRef::session(&machine(&h), &new.id);
    let history = h.client().chat_history(&room, None, Some(20)).unwrap();
    assert!(
        history
            .iter()
            .any(|m| m.body_md.contains("Restored after runner restart")),
        "{history:?}"
    );
    h.stop_runner();
    h.start();
    thread::sleep(Duration::from_secs(1));
    assert_eq!(
        h.runner_log().matches("restored as").count(),
        1,
        "{}",
        h.runner_log()
    );
}

fn machine(h: &H) -> String {
    h.client()
        .chat_rooms()
        .unwrap()
        .into_iter()
        .map(|r| r.room.machine)
        .next()
        .unwrap()
}

#[test]
fn a_stopped_or_cleanly_exited_session_is_never_restored() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let stopped = h.external(U1);
    h.stop(&stopped.id);
    fs::write(h.work.join("exit-now"), b"").unwrap();
    let exited = h.external(U1);
    h.wait_exited(&exited.id);
    h.stop_runner();
    h.start();
    h.assert_not_restored(&stopped.id);
    h.assert_not_restored(&exited.id);
    assert!(
        !h.runner_log().contains("restored as"),
        "{}",
        h.runner_log()
    );
}

#[test]
fn auto_restore_off_leaves_the_session_down_and_never_restores_it_later() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.config("[runner]\nauto_restore = false\n");
    h.start();
    let first = h.external(U1);
    h.crash_and_restart(&first);
    h.assert_not_restored(&first.id);
    assert!(
        h.runner_log().contains("runner.auto_restore is off"),
        "{}",
        h.runner_log()
    );
    h.config("[runner]\nauto_restore = true\n");
    h.stop_runner();
    h.start();
    h.assert_not_restored(&first.id);
    assert!(h.client().list().unwrap().iter().any(|s| s.id == first.id));
}

#[test]
fn bypass_and_no_sandbox_sessions_come_back_with_the_same_flags() {
    if !sessions_available() {
        return;
    }
    let mut h = H::new(FLAGGED);
    h.start();
    let plain = h.run(|_| {});
    let bypass = h.run(|r| r.permission_mode = Some("bypass".into()));
    let ns = h.external(U1);
    let ns_bypass = h.run(|r| {
        r.permission_mode = Some("bypass".into());
        r.no_sandbox = Some(NoSandbox::default());
        r.external_resume = Some(ExternalResume {
            id: U2.into(),
            fork: false,
        });
    });
    h.crash(&[&plain, &bypass, &ns, &ns_bypass]);
    h.start();
    let r_plain = h.wait_restored(&plain.id);
    let r_bypass = h.wait_restored(&bypass.id);
    let r_ns = h.wait_restored(&ns.id);
    let r_nsb = h.wait_restored(&ns_bypass.id);
    assert_eq!(r_plain.permission_mode.as_deref(), Some("ask"));
    assert!(!r_plain.no_sandbox && r_plain.agent_session_id.is_none());
    assert_eq!(r_bypass.permission_mode.as_deref(), Some("bypass"));
    assert!(!r_bypass.no_sandbox);
    assert!(r_bypass.argv.contains(&"--yolo".to_string()));
    assert!(r_ns.no_sandbox);
    assert_eq!(r_ns.permission_mode.as_deref(), Some("ask"));
    assert_eq!(r_ns.agent_session_id.as_deref(), Some(U1));
    assert_eq!(r_ns.argv[2..], ["--ask", "--resume-id", U1]);
    assert!(r_nsb.no_sandbox);
    assert_eq!(r_nsb.permission_mode.as_deref(), Some("bypass"));
    assert_eq!(r_nsb.argv[2..], ["--yolo", "--resume-id", U2]);
}

#[test]
fn each_agent_resumes_by_its_own_rule_and_never_guesses_an_id() {
    if !sessions_available() {
        return;
    }
    for (agent, ns_id) in [
        ("claude-code", Some(U1)),
        ("codex", Some(U1)),
        ("opencode", Some(OC)),
        ("agy", Some(AGY)),
    ] {
        let mut h = H::agent(agent, FLAGGED);
        h.start();
        let sandboxed = h.run(|_| {});
        let external = ns_id.map(|id| h.external(id));
        let no_id = h.run(|r| r.no_sandbox = Some(NoSandbox::default()));
        let mut all = vec![&sandboxed, &no_id];
        if let Some(e) = &external {
            all.push(e);
        }
        h.crash(&all);
        h.start();
        let r = h.wait_restored(&sandboxed.id);
        assert!(
            r.argv.contains(&"--resumed".to_string()),
            "{agent}: {:?}",
            r.argv
        );
        if let Some(e) = &external {
            let r = h.wait_restored(&e.id);
            assert_eq!(r.agent_session_id.as_deref(), ns_id, "{agent}");
            assert!(r.argv.contains(&"--resume-id".to_string()), "{agent}");
        }
        h.assert_not_restored(&no_id.id);
        assert!(
            h.runner_log().lines().any(|l| l.contains(&format!(
                "session {} not restored after runner restart",
                no_id.id
            ))),
            "{agent}: {}",
            h.runner_log()
        );
        assert!(h.client().list().unwrap().iter().any(|s| s.id == no_id.id));
    }
}

#[test]
fn queue_runs_and_raw_sessions_are_skipped() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let keyed = h.run(|r| r.start_key = Some("k1".into()));
    h.crash_and_restart(&keyed);
    h.assert_not_restored(&keyed.id);
    assert!(
        h.runner_log().contains("started by the queue"),
        "{}",
        h.runner_log()
    );
}

#[test]
fn a_changed_resume_declaration_of_a_pinned_run_is_refused() {
    if !sessions_available() {
        return;
    }
    let mut h = H::new("");
    let script = h.work.join("agent.sh");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let exe = fs::canonicalize(&script).unwrap().display().to_string();
    let agents = h.tmp.path().join("a");
    let profile = |resume: &str| {
        fs::write(
            agents.join("claude-code.toml"),
            format!(
                "id = \"claude-code\"\nname = \"Fake\"\ncommand = [{exe:?}]\n{resume}\n[status]\nblocked = ['(?i)do you want to proceed']\n"
            ),
        )
        .unwrap();
    };
    profile("[resume]\nargs = [\"--resumed\"]\n");
    h.start();
    let first = h.run(|r| {
        r.exe_pin = Some(ExePin {
            path: exe.clone(),
            sha256: tmgr_ipc::api::sha256_hex(AGENT.as_bytes()),
        });
        r.argv_sha256 = Some(tmgr_ipc::api::argv_sha256(std::slice::from_ref(&exe)));
    });
    h.crash(&[&first]);
    profile("[resume]\nargs = [\"--other\"]\n");
    h.start();
    h.assert_not_restored(&first.id);
    assert!(
        h.runner_log().contains("resume arguments changed"),
        "{}",
        h.runner_log()
    );
    assert!(h.client().list().unwrap().iter().any(|s| s.id == first.id));
}

#[test]
fn the_crash_loop_guard_stops_the_fourth_restore_within_ten_minutes() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let first = h.external(U1);
    let mut cur = first;
    for round in 0..3 {
        h.crash_and_restart(&cur);
        cur = h.wait_restored(&cur.id);
        h.wait_log("home:", round + 2);
    }
    assert_eq!(h.runner_log().matches("restored as").count(), 3);
    h.crash_and_restart(&cur);
    h.assert_not_restored(&cur.id);
    assert!(
        h.runner_log()
            .contains("restored 3 times in the last 10 minutes"),
        "{}",
        h.runner_log()
    );
    let room = RoomRef::session(&machine(&h), &cur.id);
    let history = h.client().chat_history(&room, None, Some(20)).unwrap();
    assert!(
        history.iter().any(|m| m.body_md.contains("Not restored")),
        "{history:?}"
    );
}

#[test]
fn a_message_sent_to_the_old_room_reaches_the_restored_session() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let first = h.external(U1);
    let machine = machine(&h);
    h.crash_and_restart(&first);
    let new = h.wait_restored(&first.id);
    let old_room = RoomRef::session(&machine, &first.id);
    let sent = h.client().chat_send(&old_room, "hello after restart", None);
    assert!(sent.is_ok(), "{sent:?}");
    let new_room = RoomRef::session(&machine, &new.id);
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let hist = h.client().chat_history(&new_room, None, Some(50)).unwrap();
        if hist
            .iter()
            .any(|m| m.body_md.contains("hello after restart"))
        {
            break;
        }
        assert!(Instant::now() < deadline, "not delivered: {hist:?}");
        thread::sleep(Duration::from_millis(100));
    }
}
