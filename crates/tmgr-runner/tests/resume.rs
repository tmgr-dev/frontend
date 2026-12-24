#![cfg(unix)]
mod common;

use chrono::Utc;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use tmgr_ipc::api::{
    CreateReq, NoSandbox, ResumeParams, RunCreateReq, SessionInfo, StateKind, CLIENT_CLI,
    CLIENT_DESKTOP, CLIENT_WORKER,
};
use tmgr_runner::client::Client;
use tmgr_runner::restore;
use tmgr_usage::consent::{ConsentChange, ReadLogs};
use tmgr_usage::paths::db_path;
use tmgr_usage::Store;

const HOST: &str = env!("CARGO_BIN_EXE_tmgr-runner-host");
const OLD_GROUP_BUSY: &str = "busy: background processes of the old session are still running; wait a moment and try again, or stop them with halt --kill";
const U1: &str = "2f0e1c3a-5b7d-4e8f-9a1b-3c4d5e6f7a8b";
const U2: &str = "0199a213-81c0-7800-8aa1-bbab2a035a53";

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

const RAW: &str = r#"#!/bin/sh
trap 'kill $! 2>/dev/null; sleep 0.1; kill $! 2>/dev/null; sleep 0.2; kill $! 2>/dev/null; exit 0' HUP TERM
echo "raw:$LC_RAWTEST:$*" >> ./log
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
        fs::write(work.join("raw.sh"), RAW).unwrap();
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
        let cfg = self.tmp.path().join("c").join("tmgr");
        private_dir(&cfg);
        fs::write(cfg.join("config.toml"), "[runner]\nauto_restore = false\n").unwrap();
        let err = fs::File::create(self.tmp.path().join("runner.err")).unwrap();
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

    fn usage_dir(&self) -> PathBuf {
        self.tmp.path().join("usage")
    }

    fn consent(&self, state: Option<ReadLogs>, claude: Option<bool>, codex: Option<bool>) {
        let dir = self.usage_dir();
        fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&db_path(&dir)).unwrap();
        let ch = ConsentChange {
            state,
            claude,
            codex,
            agy: None,
            opencode: None,
        };
        store.change_log_consent(&ch, Utc::now()).unwrap();
    }

    fn allow_forks(&self) {
        self.consent(Some(ReadLogs::Granted), None, None);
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

    fn store(&self) -> PathBuf {
        restore::store(&self.homes)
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

    fn raw_req(&self, argv: &[&str]) -> CreateReq {
        CreateReq {
            argv: argv.iter().map(|s| s.to_string()).collect(),
            cwd: self.work.display().to_string(),
            name: Some("rawone".into()),
            profile: None,
            cols: 80,
            rows: 24,
            env_pass: Vec::new(),
            task: None,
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
                "log never had {count}x {needle:?}: {:?}",
                self.log()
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

    fn announce(&self, text: &str) {
        fs::write(self.work.join("announce"), text).unwrap();
    }

    fn started(&self) -> SessionInfo {
        let before = self.log().matches("home:").count();
        let s = self.client().create_run(self.req()).unwrap();
        self.wait_log("home:", before + 1);
        s
    }
}

impl Drop for H {
    fn drop(&mut self) {
        if let Ok(mut c) = Client::connect(&self.run) {
            let _ = c.set_timeouts(Duration::from_secs(5));
            if let Ok(list) = c.list() {
                for s in list.iter().filter(|s| s.state.kind != StateKind::Exited) {
                    let _ = c.kill(&s.id, "kill");
                }
                thread::sleep(Duration::from_millis(300));
                for s in &list {
                    let _ = c.remove(&s.id);
                }
            }
            let _ = c.stop();
        }
        self.stop_runner();
    }
}

fn claude_exit(id: &str) -> String {
    format!("\x1b[1mResume this session with:\x1b[0m\nclaude --resume {id}\n")
}

#[test]
fn a_clean_exit_resumes_by_id_from_the_relaunch_record() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    h.announce(&claude_exit(U1));
    fs::write(h.work.join("exit-now"), b"").unwrap();
    let first = h.client().create_run(h.req()).unwrap();
    h.wait_exited(&first.id);
    let deadline = Instant::now() + Duration::from_secs(15);
    while restore::load(&h.store(), &first.id).is_ok() {
        assert!(
            Instant::now() < deadline,
            "restore record kept after exit 0"
        );
        thread::sleep(Duration::from_millis(50));
    }
    assert!(h.sdir(&first.id).join("relaunch.json").is_file());
    fs::remove_file(h.work.join("exit-now")).unwrap();

    let r = h.client().resume(&first.id, 100, 30).unwrap();
    assert!(r.resumed);
    assert_eq!(r.via.as_deref(), Some("id"));
    assert_ne!(r.session.id, first.id);
    assert_eq!(r.session.resumed_from.as_deref(), Some(first.id.as_str()));
    assert_eq!(r.session.name, "fake-run");
    assert_eq!((r.session.cols, r.session.rows), (100, 30));
    h.wait_log("home:kept", 1);
    assert!(
        h.log().contains(&format!("args:--resume-id {U1}\n")),
        "{}",
        h.log()
    );
    let list = h.client().list().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, r.session.id);
    assert_eq!(list[0].resumed_from.as_deref(), Some(first.id.as_str()));
    assert!(!h.sdir(&first.id).exists());
    assert!(!h.homes.join(&first.id).exists());
    assert!(h.sdir(&r.session.id).join("relaunch.json").is_file());
    assert!(restore::load(&h.store(), &r.session.id).is_ok());
    h.wait_line(&r.session.id, "-- resumed --");
    h.wait_line(&r.session.id, &format!("claude --resume {U1}"));

    let again = h.client().resume(&r.session.id, 80, 24).unwrap_err();
    assert!(again.to_string().starts_with("busy"), "{again}");
    let gone = h.client().resume(&first.id, 80, 24).unwrap_err();
    assert!(gone.to_string().starts_with("not_found"), "{gone}");
}

#[test]
fn a_killed_session_resumes_with_the_last_id_it_printed() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    h.announce(&format!("{}{}", claude_exit(U1), claude_exit(U2)));
    let first = h.started();
    h.stop(&first.id);
    assert!(restore::load(&h.store(), &first.id).is_err());
    let r = h.client().resume(&first.id, 80, 24).unwrap();
    assert_eq!(r.via.as_deref(), Some("id"));
    h.wait_log("home:kept", 1);
    assert!(
        h.log().contains(&format!("args:--resume-id {U2}\n")),
        "{}",
        h.log()
    );
}

#[test]
fn without_an_id_the_profiles_resume_args_run_and_without_a_home_it_starts_fresh() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let first = h.started();
    h.stop(&first.id);
    let r = h.client().resume(&first.id, 80, 24).unwrap();
    assert!(r.resumed);
    assert_eq!(r.via.as_deref(), Some("continue"));
    h.wait_log("home:kept", 1);
    assert!(h.log().contains("args:--resumed\n"), "{}", h.log());

    h.stop(&r.session.id);
    fs::remove_dir_all(h.homes.join(&r.session.id)).unwrap();
    let again = h.client().resume(&r.session.id, 80, 24).unwrap();
    assert!(!again.resumed);
    assert_eq!(again.via.as_deref(), Some("fresh"));
    h.wait_log("home:new", 2);
    assert!(h.log().ends_with("args:\nhome:new\n"), "{}", h.log());
}

#[test]
fn a_profile_without_by_id_never_passes_an_id() {
    if !sessions_available() {
        return;
    }
    let mut h = H::new("[resume]\nargs = [\"--resumed\"]\n");
    h.start();
    h.announce(&claude_exit(U1));
    let first = h.started();
    h.stop(&first.id);
    let r = h.client().resume(&first.id, 80, 24).unwrap();
    assert_eq!(r.via.as_deref(), Some("continue"));
    h.wait_log("home:kept", 1);
    assert!(!h.log().contains("--resume-id"));
    assert!(h.log().contains("args:--resumed\n"));
}

#[test]
fn a_profile_without_resume_starts_fresh() {
    if !sessions_available() {
        return;
    }
    let mut h = H::new("");
    h.start();
    h.announce(&claude_exit(U1));
    let first = h.started();
    h.stop(&first.id);
    let r = h.client().resume(&first.id, 80, 24).unwrap();
    assert!(!r.resumed);
    assert_eq!(r.via.as_deref(), Some("fresh"));
}

type Edit = Box<dyn Fn(&mut restore::Intent)>;

fn rewrite_relaunch(h: &H, id: &str, edit: impl Fn(&mut restore::Intent)) {
    let (mut intent, bundle) = restore::load_relaunch(&h.sdir(id), id).unwrap();
    assert!(bundle.is_none());
    edit(&mut intent);
    restore::save_relaunch(&h.sdir(id), &intent, None).unwrap();
}

#[test]
fn link_bypass_expired_and_unpinned_queue_records_are_refused() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    h.announce(&claude_exit(U1));
    let cases: [(&str, Edit); 3] = [
        (
            "started over a link",
            Box::new(|i| {
                i.origin = Some(tmgr_ipc::api::Origin {
                    link: "laptop".into(),
                    generation: 1,
                })
            }),
        ),
        ("bypass", Box::new(|i| i.bypass = true)),
        ("queue the task again", Box::new(|i| i.keyed = Some(true))),
    ];
    for (needle, edit) in cases {
        let s = h.started();
        h.stop(&s.id);
        rewrite_relaunch(&h, &s.id, edit);
        let err = h.client().resume(&s.id, 80, 24).unwrap_err().to_string();
        assert!(err.starts_with("forbidden"), "{needle}: {err}");
        assert!(err.contains(needle), "{needle}: {err}");
        assert!(h.homes.join(&s.id).is_dir(), "{needle}: home lost");
        assert!(h.state_of(&s.id).is_some(), "{needle}: session lost");
        h.client().remove(&s.id).unwrap();
    }
}

#[test]
fn a_session_without_a_launch_record_resumes_from_its_metadata() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    h.announce(&claude_exit(U1));
    let s = h.started();
    h.stop(&s.id);
    fs::remove_file(h.sdir(&s.id).join("relaunch.json")).unwrap();
    restore::forget(&h.store(), &s.id);
    let r = h.client().resume(&s.id, 80, 24).unwrap();
    assert!(r.resumed);
    assert_eq!(r.via.as_deref(), Some("id"));
    assert_eq!(r.session.resumed_from.as_deref(), Some(s.id.as_str()));
    h.wait_log("home:kept", 1);
    assert!(
        h.log().contains(&format!("args:--resume-id {U1}\n")),
        "{}",
        h.log()
    );
    assert!(h.sdir(&r.session.id).join("relaunch.json").is_file());
}

#[test]
fn a_session_that_cannot_be_rebuilt_from_its_metadata_says_what_to_do() {
    if !sessions_available() {
        return;
    }
    for (field, edit) in [
        ("start_key", serde_json::json!("k")),
        ("profile", serde_json::json!("gone-agent")),
    ] {
        let mut h = H::full();
        h.start();
        h.announce(&claude_exit(U1));
        let s = h.started();
        h.stop(&s.id);
        h.stop_runner();
        fs::remove_file(h.sdir(&s.id).join("relaunch.json")).unwrap();
        restore::forget(&h.store(), &s.id);
        let path = h.sdir(&s.id).join("meta.json");
        let mut meta: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        meta[field] = edit;
        fs::write(&path, serde_json::to_vec(&meta).unwrap()).unwrap();
        h.start();
        let err = match h.client().resume(&s.id, 80, 24) {
            Ok(r) => panic!("{field}: resumed via {:?}", r.via),
            Err(e) => e.to_string(),
        };
        match field {
            "profile" => assert!(err.starts_with("unknown_profile"), "{field}: {err}"),
            _ => {
                assert!(err.starts_with("not_found"), "{field}: {err}");
                assert!(err.contains("tmgr run"), "{field}: {err}");
            }
        }
        assert!(h.state_of(&s.id).is_some(), "{field}: session lost");
    }
}

#[test]
fn only_exited_sessions_known_ids_and_the_cli_may_resume() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let s = h.started();
    let err = h.client().resume(&s.id, 80, 24).unwrap_err().to_string();
    assert!(err.starts_with("busy"), "{err}");
    let err = h
        .client()
        .resume("s_zzzzzzzzzz", 80, 24)
        .unwrap_err()
        .to_string();
    assert!(err.starts_with("not_found"), "{err}");
    let err = h.client().resume("../etc", 80, 24).unwrap_err().to_string();
    assert!(err.starts_with("invalid_params"), "{err}");
    h.stop(&s.id);
    for who in [CLIENT_WORKER, CLIENT_DESKTOP] {
        let mut c = Client::connect_as(&h.run, who).unwrap();
        let err = c.resume(&s.id, 80, 24).unwrap_err().to_string();
        assert!(err.starts_with("forbidden"), "{who}: {err}");
    }
    assert!(h.state_of(&s.id).is_some());
}

#[test]
fn a_second_resume_while_the_first_is_starting_is_busy() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    let go = h.tmp.path().join("go");
    fs::write(&go, b"").unwrap();
    h.env.push((
        "TMGR_TEST_HOLD_BEFORE_SPAWN".into(),
        go.display().to_string(),
    ));
    h.start();
    let first = h.started();
    h.stop(&first.id);
    fs::remove_file(&go).unwrap();
    let mut c = h.client();
    let id = first.id.clone();
    let worker = thread::spawn(move || c.resume(&id, 80, 24));
    let reached = go.with_extension("reached");
    let deadline = Instant::now() + Duration::from_secs(15);
    while !reached.exists() {
        assert!(Instant::now() < deadline, "the first resume never started");
        thread::sleep(Duration::from_millis(20));
    }
    let err = h
        .client()
        .resume(&first.id, 80, 24)
        .unwrap_err()
        .to_string();
    assert!(err.starts_with("busy"), "{err}");
    assert!(err.contains("already in progress"), "{err}");
    fs::write(&go, b"").unwrap();
    let done = worker.join().unwrap().unwrap();
    assert_ne!(done.session.id, first.id);
}

#[test]
fn a_replaced_folder_is_refused_and_nothing_is_lost() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let s = h.started();
    h.stop(&s.id);
    fs::rename(&h.work, h.tmp.path().join("w-old")).unwrap();
    private_dir(&h.work);
    assert_folder_changed(&h, &s.id);
}

fn assert_folder_changed(h: &H, id: &str) {
    let err = h.client().resume(id, 80, 24).unwrap_err().to_string();
    assert!(err.starts_with("forbidden"), "{err}");
    assert!(
        err.contains("the folder of this session changed since it started"),
        "{err}"
    );
    assert!(h.state_of(id).is_some());
    assert!(h.homes.join(id).is_dir());
    assert_eq!(h.client().list().unwrap().len(), 1);
}

fn drop_launch_record(h: &H, id: &str) {
    fs::remove_file(h.sdir(id).join("relaunch.json")).unwrap();
    restore::forget(&h.store(), id);
}

#[test]
fn without_a_launch_record_a_replaced_folder_is_refused() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let s = h.started();
    h.stop(&s.id);
    drop_launch_record(&h, &s.id);
    fs::rename(&h.work, h.tmp.path().join("w-old")).unwrap();
    private_dir(&h.work);
    assert_folder_changed(&h, &s.id);
}

#[test]
fn a_folder_swapped_for_a_symlink_is_refused_on_both_paths() {
    if !sessions_available() {
        return;
    }
    for record in [true, false] {
        let mut h = H::full();
        h.start();
        let s = h.started();
        h.stop(&s.id);
        if !record {
            drop_launch_record(&h, &s.id);
        }
        let other = h.tmp.path().join("other");
        private_dir(&other);
        fs::rename(&h.work, h.tmp.path().join("w-old")).unwrap();
        std::os::unix::fs::symlink(&other, &h.work).unwrap();
        assert_folder_changed(&h, &s.id);
    }
}

#[test]
fn a_recorded_folder_identity_that_does_not_match_is_refused() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let s = h.started();
    h.stop(&s.id);
    h.stop_runner();
    let shim = fs::read_to_string(h.sdir(&s.id).join("shim.pid")).unwrap();
    let shim: i32 = shim.trim().parse().unwrap();
    unsafe { libc::kill(shim, libc::SIGKILL) };
    let deadline = Instant::now() + Duration::from_secs(10);
    while unsafe { libc::kill(shim, 0) } == 0 {
        assert!(Instant::now() < deadline, "shim {shim} still alive");
        thread::sleep(Duration::from_millis(20));
    }
    drop_launch_record(&h, &s.id);
    let path = h.sdir(&s.id).join("meta.json");
    let mut meta: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    meta["cwd_id"] = serde_json::json!([1, 2]);
    fs::write(&path, serde_json::to_vec(&meta).unwrap()).unwrap();
    h.start();
    assert_folder_changed(&h, &s.id);
    let meta: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(meta["cwd_id"], serde_json::json!([1, 2]));
}

#[test]
fn a_raw_session_reruns_its_command_with_the_same_name_and_env() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.env.push(("LC_RAWTEST".into(), "v1".into()));
    h.start();
    let mut req = h.raw_req(&[
        "/bin/sh",
        &h.work.join("raw.sh").display().to_string(),
        "a b",
    ]);
    req.env_pass = vec!["LC_RAWTEST".into()];
    let first = h.client().create(req).unwrap();
    h.wait_log("raw:v1:a b", 1);
    h.stop(&first.id);
    let r = h.client().resume(&first.id, 90, 20).unwrap();
    assert!(!r.resumed);
    assert_eq!(r.via.as_deref(), Some("rerun"));
    assert_eq!(r.session.name, "rawone");
    assert_eq!(r.session.profile, None);
    assert_eq!(r.session.resumed_from.as_deref(), Some(first.id.as_str()));
    assert_eq!((r.session.cols, r.session.rows), (90, 20));
    h.wait_log("raw:v1:a b", 2);
    let meta: serde_json::Value =
        serde_json::from_slice(&fs::read(h.sdir(&r.session.id).join("meta.json")).unwrap())
            .unwrap();
    assert_eq!(meta["env_pass"], serde_json::json!(["LC_RAWTEST"]));
    assert!(h.state_of(&first.id).is_none());
    assert_eq!(h.client().list().unwrap().len(), 1);
    h.wait_line(&r.session.id, "-- resumed --");
}

#[test]
fn a_raw_session_whose_folder_was_replaced_is_refused() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let first = h
        .client()
        .create(h.raw_req(&["/bin/sh", &h.work.join("raw.sh").display().to_string()]))
        .unwrap();
    h.wait_log("raw:", 1);
    h.stop(&first.id);
    let script = fs::read(h.work.join("raw.sh")).unwrap();
    fs::rename(&h.work, h.tmp.path().join("w-old")).unwrap();
    private_dir(&h.work);
    fs::write(h.work.join("raw.sh"), script).unwrap();
    let err = h
        .client()
        .resume(&first.id, 80, 24)
        .unwrap_err()
        .to_string();
    assert!(err.starts_with("forbidden"), "{err}");
    assert!(h.state_of(&first.id).is_some());
}

fn not_blocked(h: &H, id: &str) {
    thread::sleep(Duration::from_millis(1500));
    let st = h.state_of(id).unwrap();
    assert_ne!(st.kind, StateKind::Blocked, "{st:?}");
}

#[test]
fn the_old_scrollback_survives_runner_restarts_and_never_blocks_the_new_session() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    h.announce(&format!("Do you want to proceed?\n{}", claude_exit(U1)));
    let first = h.started();
    h.stop(&first.id);
    let r = h.client().resume(&first.id, 80, 24).unwrap();
    let id = r.session.id.clone();
    h.wait_line(&id, "-- resumed --");
    h.wait_line(&id, "Do you want to proceed?");
    let prior = fs::read_to_string(h.sdir(&id).join("prior.txt")).unwrap();
    assert!(prior.contains("Do you want to proceed?"));
    assert!(!prior.contains("-- resumed --"));
    assert_eq!(
        fs::metadata(h.sdir(&id).join("prior.txt"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    not_blocked(&h, &id);

    h.stop_runner();
    h.start();
    h.wait_line(&id, "-- resumed --");
    h.wait_line(&id, "Do you want to proceed?");
    not_blocked(&h, &id);

    h.stop(&id);
    h.stop_runner();
    h.start();
    h.wait_line(&id, "-- resumed --");
    h.wait_line(&id, "Do you want to proceed?");
    let lines = h.lines(&id);
    let marker = lines
        .iter()
        .position(|l| l.contains("-- resumed --"))
        .unwrap();
    let before = lines
        .iter()
        .position(|l| l.contains("Do you want to proceed?"))
        .unwrap();
    assert!(before < marker, "{lines:?}");
}

#[test]
fn a_resume_works_when_the_runner_is_full() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let first = h.started();
    h.stop(&first.id);
    for n in 0..63 {
        let mut req = h.raw_req(&["/bin/sleep", "600"]);
        req.name = Some(format!("sleeper-{n}"));
        h.client().create(req).unwrap();
    }
    assert_eq!(h.client().list().unwrap().len(), 64);
    let r = h.client().resume(&first.id, 80, 24).unwrap();
    assert!(r.resumed);
    assert_eq!(h.client().list().unwrap().len(), 64);
    let err = h
        .client()
        .create(h.raw_req(&["/bin/sleep", "600"]))
        .unwrap_err()
        .to_string();
    assert!(err.starts_with("limit"), "{err}");
    assert!(err.contains("limit 64"), "{err}");
}

fn hold_before_spawn(h: &mut H) -> PathBuf {
    let go = h.tmp.path().join("go");
    fs::write(&go, b"").unwrap();
    h.env.push((
        "TMGR_TEST_HOLD_BEFORE_SPAWN".into(),
        go.display().to_string(),
    ));
    go
}

fn wait_reached(go: &Path) {
    let reached = go.with_extension("reached");
    let deadline = Instant::now() + Duration::from_secs(15);
    while !reached.exists() {
        assert!(Instant::now() < deadline, "the resume never started");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn resume_and_restore_of_one_session_exclude_each_other() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    let go = hold_before_spawn(&mut h);
    h.start();
    let first = h.started();
    h.stop(&first.id);
    thread::sleep(Duration::from_secs(2));
    let (intent, _) = restore::load_relaunch(&h.sdir(&first.id), &first.id).unwrap();
    restore::record(&h.store(), &intent, None).unwrap();

    let claim = restore::claim(&h.store(), &first.id).unwrap();
    let err = h
        .client()
        .resume(&first.id, 80, 24)
        .unwrap_err()
        .to_string();
    assert!(err.starts_with("busy"), "{err}");
    assert!(err.contains("restore of this session"), "{err}");
    claim.release();

    fs::remove_file(&go).unwrap();
    let mut c = h.client();
    let id = first.id.clone();
    let worker = thread::spawn(move || c.resume(&id, 80, 24));
    wait_reached(&go);
    restore::record(&h.store(), &intent, None).unwrap();
    let err = h.client().restore(&first.id).unwrap_err().to_string();
    assert!(err.starts_with("busy"), "{err}");
    assert!(err.contains("resume of this session"), "{err}");
    assert!(restore::load(&h.store(), &first.id).is_ok());
    assert!(!restore::is_claimed(&h.store(), &first.id));
    fs::write(&go, b"").unwrap();
    let done = worker.join().unwrap().unwrap();
    assert_ne!(done.session.id, first.id);
}

#[test]
fn removing_a_session_that_is_being_resumed_is_busy() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    let go = hold_before_spawn(&mut h);
    h.start();
    let first = h.started();
    h.stop(&first.id);
    fs::remove_file(&go).unwrap();
    let mut c = h.client();
    let id = first.id.clone();
    let worker = thread::spawn(move || c.resume(&id, 80, 24));
    wait_reached(&go);
    let err = h.client().remove(&first.id).unwrap_err().to_string();
    assert!(err.starts_with("busy"), "{err}");
    assert!(h.state_of(&first.id).is_some());
    fs::write(&go, b"").unwrap();
    worker.join().unwrap().unwrap();
    assert!(h.state_of(&first.id).is_none());
}

#[test]
fn background_processes_of_the_old_session_block_the_resume() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    fs::write(h.work.join("leak"), b"").unwrap();
    let first = h.started();
    let pid_file = h.work.join("leakpid");
    let deadline = Instant::now() + Duration::from_secs(15);
    while fs::read_to_string(&pid_file).map_or(true, |t| t.trim().is_empty()) {
        assert!(Instant::now() < deadline, "no leftover process started");
        thread::sleep(Duration::from_millis(50));
    }
    let leaked = fs::read_to_string(&pid_file).unwrap().trim().to_string();
    let group = h.stop_leaving_group(&first.id);
    let alive = |pid: &str| {
        Command::new("kill")
            .args(["-0", pid])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    assert!(alive(&leaked), "the leftover process did not survive");
    let err = h
        .client()
        .resume(&first.id, 80, 24)
        .unwrap_err()
        .to_string();
    assert!(err.starts_with("busy"), "{err}");
    assert!(err.contains("background processes"), "{err}");
    assert!(h.state_of(&first.id).is_some());

    let _ = Command::new("kill").args(["-9", &leaked]).status();
    let deadline = Instant::now() + Duration::from_secs(15);
    while alive(&leaked) {
        assert!(Instant::now() < deadline, "leftover process kept running");
        thread::sleep(Duration::from_millis(50));
    }
    fs::remove_file(h.work.join("leak")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while restore::group_may_run(group, None, None) {
        assert!(Instant::now() < deadline, "process group {group} stayed");
        thread::sleep(Duration::from_millis(50));
    }
    let r = h.client().resume(&first.id, 80, 24).unwrap();
    assert_ne!(r.session.id, first.id);
}

fn pid_alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

fn exited_with_leftover(h: &mut H) -> (String, String, u32) {
    h.start();
    fs::write(h.work.join("leak"), b"").unwrap();
    let first = h.started();
    let pid_file = h.work.join("leakpid");
    let deadline = Instant::now() + Duration::from_secs(15);
    while fs::read_to_string(&pid_file).map_or(true, |t| t.trim().is_empty()) {
        assert!(Instant::now() < deadline, "no leftover process started");
        thread::sleep(Duration::from_millis(50));
    }
    let leaked = fs::read_to_string(&pid_file).unwrap().trim().to_string();
    let group = h.stop_leaving_group(&first.id);
    assert!(pid_alive(&leaked), "the leftover process did not survive");
    (first.id, leaked, group)
}

fn wait_group_gone(group: u32) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while restore::group_may_run(group, None, None) {
        assert!(Instant::now() < deadline, "process group {group} stayed");
        thread::sleep(Duration::from_millis(50));
    }
}

fn not_running(r: std::io::Result<impl std::fmt::Debug>) {
    let err = r.unwrap_err().to_string();
    assert!(err.starts_with("not_running"), "{err}");
}

#[test]
fn killing_the_leftovers_of_an_exited_session_lets_the_resume_through() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    let (id, _, group) = exited_with_leftover(&mut h);
    let err = h.client().resume(&id, 80, 24).unwrap_err().to_string();
    assert!(err.starts_with("busy"), "{err}");
    assert!(err.contains("background processes"), "{err}");
    h.client().kill_leftovers(&id).unwrap();
    wait_group_gone(group);
    fs::remove_file(h.work.join("leak")).unwrap();
    let r = h.client().resume(&id, 80, 24).unwrap();
    assert_ne!(r.session.id, id);
}

#[test]
fn a_leftover_survives_the_remove_when_nobody_asked_to_kill_it() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    let (id, leaked, _) = exited_with_leftover(&mut h);
    h.client().remove(&id).unwrap();
    thread::sleep(Duration::from_secs(2));
    let survived = pid_alive(&leaked);
    let _ = Command::new("kill").args(["-9", &leaked]).status();
    assert!(survived, "the leftover died without a kill request");
}

#[test]
fn only_the_cli_with_an_explicit_request_kills_a_leftover() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    let (id, leaked, group) = exited_with_leftover(&mut h);
    let ask = |client: &str, signal: &str, leftovers: bool| {
        let mut c = Client::connect_as(&h.run, client).unwrap();
        c.set_timeouts(Duration::from_secs(60)).unwrap();
        c.call(
            "sessions.kill",
            serde_json::json!({"id": id, "signal": signal, "leftovers": leftovers}),
        )
    };
    not_running(h.client().kill(&id, "kill"));
    not_running(ask(CLIENT_WORKER, "kill", true));
    not_running(ask(CLIENT_DESKTOP, "kill", true));
    not_running(ask(CLIENT_CLI, "term", true));
    not_running(ask(CLIENT_CLI, "kill", false));
    thread::sleep(Duration::from_millis(300));
    assert!(pid_alive(&leaked), "a refused request killed the leftover");
    ask(CLIENT_CLI, "kill", true).unwrap();
    wait_group_gone(group);
    let err = ask(CLIENT_CLI, "kill", true).unwrap_err().to_string();
    assert!(err.starts_with("not_running"), "{err}");
    assert!(err.contains("no background processes are left"), "{err}");
}

#[test]
fn another_agents_resume_line_is_never_used() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    h.announce(&format!("codex resume {U1}\n"));
    let first = h.started();
    h.stop(&first.id);
    let r = h.client().resume(&first.id, 80, 24).unwrap();
    assert_eq!(r.via.as_deref(), Some("continue"));
    h.wait_log("home:kept", 1);
    assert!(!h.log().contains("--resume-id"), "{}", h.log());

    let mut h = H::agent(
        "codex",
        "[resume]\nargs = [\"--resumed\"]\nby_id = [\"--resume-id\", \"{resume_id}\"]\n",
    );
    h.start();
    h.announce(&format!("{}codex resume {U2}\n", claude_exit(U1)));
    let first = h.started();
    h.stop(&first.id);
    let r = h.client().resume(&first.id, 80, 24).unwrap();
    assert_eq!(r.via.as_deref(), Some("id"));
    h.wait_log("home:kept", 1);
    assert!(
        h.log().contains(&format!("args:--resume-id {U2}\n")),
        "{}",
        h.log()
    );

    let mut h = H::agent("unknown-agent", "[resume]\nargs = [\"--resumed\"]\n");
    h.start();
    h.announce(&claude_exit(U1));
    let first = h.started();
    h.stop(&first.id);
    let r = h.client().resume(&first.id, 80, 24).unwrap();
    assert_eq!(r.via.as_deref(), Some("continue"));
}

#[test]
fn a_rename_before_the_resume_is_kept_and_survives_a_second_resume() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let first = h.started();
    h.stop(&first.id);
    h.client().rename(&first.id, "renamed").unwrap();
    let r = h.client().resume(&first.id, 80, 24).unwrap();
    assert_eq!(r.session.name, "renamed");
    h.stop(&r.session.id);
    let again = h.client().resume(&r.session.id, 80, 24).unwrap();
    assert_eq!(again.session.name, "renamed");
}

#[test]
fn an_approval_without_by_id_never_gains_one_across_resumes() {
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
    let mut req = h.req();
    req.exe_pin = Some(tmgr_ipc::api::ExePin {
        path: exe.clone(),
        sha256: tmgr_ipc::api::sha256_hex(AGENT.as_bytes()),
    });
    req.argv_sha256 = Some(tmgr_ipc::api::argv_sha256(std::slice::from_ref(&exe)));
    let first = h.client().create_run(req).unwrap();
    h.wait_log("home:", 1);
    h.stop(&first.id);

    profile("[resume]\nargs = [\"--resumed\"]\nby_id = [\"--resume-id\", \"{resume_id}\"]\n");
    h.announce(&claude_exit(U1));
    let r1 = h.client().resume(&first.id, 80, 24).unwrap();
    assert_eq!(r1.via.as_deref(), Some("continue"));
    h.wait_log("home:kept", 1);
    h.announce(&claude_exit(U1));
    h.wait_line(&r1.session.id, "ready");
    h.stop(&r1.session.id);

    let r2 = h.client().resume(&r1.session.id, 80, 24).unwrap();
    assert_eq!(r2.via.as_deref(), Some("continue"));
    h.wait_log("home:kept", 2);
    assert!(!h.log().contains("--resume-id"), "{}", h.log());
}

#[test]
fn fork_copies_the_transcript_into_a_new_home_and_leaves_the_live_session_alone() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.allow_forks();
    h.start();
    let first = h.started();
    let proj = h.homes.join(&first.id).join(".claude/projects/-w");
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join(format!("{U1}.jsonl")), b"{\"type\":\"user\"}\n").unwrap();

    let r = h
        .client()
        .fork(&first.id, U1, Some("fake-run-fork-1"), (90, 20))
        .unwrap();
    assert_ne!(r.session.id, first.id);
    assert_eq!(r.session.name, "fake-run-fork-1");
    assert_eq!((r.session.cols, r.session.rows), (90, 20));
    h.wait_log("home:new", 2);
    assert!(
        h.log()
            .contains(&format!("args:--resume-id {U1} --fork-session\n")),
        "{}",
        h.log()
    );
    let copy = h
        .homes
        .join(&r.session.id)
        .join(format!(".claude/projects/-w/{U1}.jsonl"));
    assert_eq!(fs::read(copy).unwrap(), b"{\"type\":\"user\"}\n");
    assert!(h.homes.join(&first.id).is_dir());
    assert_ne!(h.state_of(&first.id).unwrap().kind, StateKind::Exited);
    assert_eq!(h.client().list().unwrap().len(), 2);
}

#[test]
fn fork_refuses_bad_ids_a_missing_transcript_and_other_agents() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.allow_forks();
    h.start();
    let first = h.started();
    let bad = h
        .client()
        .fork(&first.id, "x; rm -rf", None, (80, 24))
        .unwrap_err();
    assert!(bad.to_string().starts_with("invalid_params"), "{bad}");
    let none = h.client().fork(&first.id, U1, None, (80, 24)).unwrap_err();
    assert!(none.to_string().starts_with("not_found"), "{none}");
    let gone = h.client().fork("nope", U1, None, (80, 24)).unwrap_err();
    assert!(gone.to_string().starts_with("invalid_params"), "{gone}");

    assert_eq!(h.log().matches("fork-session").count(), 0);
}

#[test]
fn fork_is_refused_for_agents_that_are_neither_claude_code_nor_codex() {
    if !sessions_available() {
        return;
    }
    let mut o = H::agent(
        "unknown-agent",
        "[resume]\nargs = [\"--resumed\"]\nby_id = [\"--resume-id\", \"{resume_id}\"]\n",
    );
    o.start();
    let s = o.started();
    let e = o.client().fork(&s.id, U1, None, (80, 24)).unwrap_err();
    assert!(e.to_string().starts_with("forbidden"), "{e}");
}

const CODEX_RESUME: &str = "[resume]\nargs = [\"--resumed\"]\nby_id = [\"resume\", \"{resume_id}\"]\nfork_by_id = [\"fork\", \"{resume_id}\"]\n";

fn rollout_rel(id: &str) -> String {
    format!(".codex/sessions/2026/11/05/rollout-2026-11-05T10-00-00-{id}.jsonl")
}

fn rollout_body(id: &str, cwd: &Path) -> Vec<u8> {
    format!(
        "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":{:?}}}}}\n{{\"type\":\"event_msg\"}}\n",
        cwd.display().to_string()
    )
    .into_bytes()
}

fn put_rollout(home: &Path, name_id: &str, body: &[u8]) -> PathBuf {
    let path = home.join(rollout_rel(name_id));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, body).unwrap();
    path
}

fn codex_copies(h: &H, id: &str) -> usize {
    fs::read_dir(&h.homes)
        .unwrap()
        .flatten()
        .filter(|d| d.path().join(rollout_rel(id)).exists())
        .count()
}

#[test]
fn a_codex_fork_copies_the_rollout_and_starts_codex_fork_with_the_id() {
    if !sessions_available() {
        return;
    }
    let mut h = H::agent("codex", CODEX_RESUME);
    h.allow_forks();
    h.start();
    let first = h.client().create_run(h.req()).unwrap();
    let body = rollout_body(U1, &h.work);
    let source = put_rollout(&h.homes.join(&first.id), U1, &body);

    let r = h
        .client()
        .fork(&first.id, U1, Some("fake-run-fork-1"), (90, 20))
        .unwrap();
    assert_ne!(r.session.id, first.id);
    assert_eq!(r.via.as_deref(), Some("fork"));
    assert_eq!(r.session.argv[2..], ["fork", U1]);
    assert_eq!(
        fs::read(h.homes.join(&r.session.id).join(rollout_rel(U1))).unwrap(),
        body
    );
    assert_eq!(fs::read(source).unwrap(), body);
    assert_eq!(h.client().list().unwrap().len(), 2);
}

#[test]
fn a_codex_fork_never_copies_another_conversations_rollout_or_a_linked_one() {
    use std::os::unix::fs::symlink;
    if !sessions_available() {
        return;
    }
    let mut h = H::agent("codex", CODEX_RESUME);
    h.allow_forks();
    h.start();
    let first = h.client().create_run(h.req()).unwrap();
    let home = h.homes.join(&first.id);
    let none = h.client().fork(&first.id, U1, None, (80, 24)).unwrap_err();
    assert!(none.to_string().starts_with("not_found"), "{none}");

    put_rollout(&home, U1, &rollout_body(U2, &h.work));
    let other = h.client().fork(&first.id, U1, None, (80, 24)).unwrap_err();
    assert!(other.to_string().starts_with("not_found"), "{other}");

    fs::remove_file(home.join(rollout_rel(U1))).unwrap();
    let outside = h.tmp.path().join("outside.jsonl");
    fs::write(&outside, rollout_body(U1, &h.work)).unwrap();
    symlink(&outside, home.join(rollout_rel(U1))).unwrap();
    let linked = h.client().fork(&first.id, U1, None, (80, 24)).unwrap_err();
    assert!(linked.to_string().starts_with("not_found"), "{linked}");

    assert_eq!(codex_copies(&h, U1), 1);
    assert_eq!(h.client().list().unwrap().len(), 1);
}

#[test]
fn a_codex_fork_is_refused_when_the_rollout_belongs_to_another_folder() {
    if !sessions_available() {
        return;
    }
    let mut h = H::agent("codex", CODEX_RESUME);
    h.allow_forks();
    h.start();
    let first = h.client().create_run(h.req()).unwrap();
    put_rollout(
        &h.homes.join(&first.id),
        U1,
        &rollout_body(U1, Path::new("/elsewhere")),
    );
    let e = h.client().fork(&first.id, U1, None, (80, 24)).unwrap_err();
    assert!(e.to_string().starts_with("forbidden"), "{e}");
    assert!(e.to_string().contains("another folder"), "{e}");
    assert_eq!(codex_copies(&h, U1), 1);
    assert_eq!(h.client().list().unwrap().len(), 1);
}

#[test]
fn a_codex_fork_is_refused_when_only_claude_may_be_read() {
    if !sessions_available() {
        return;
    }
    let mut h = H::agent("codex", CODEX_RESUME);
    h.start();
    let first = h.client().create_run(h.req()).unwrap();
    put_rollout(&h.homes.join(&first.id), U1, &rollout_body(U1, &h.work));
    h.consent(Some(ReadLogs::Granted), Some(true), Some(false));
    let e = h.client().fork(&first.id, U1, None, (80, 24)).unwrap_err();
    assert!(e.to_string().starts_with("forbidden"), "{e}");
    assert!(e.to_string().contains("cannot be forked"), "{e}");
    assert_eq!(codex_copies(&h, U1), 1);
    assert_eq!(h.client().list().unwrap().len(), 1);
}

fn fork_refused_for_version(version: &str, expect: &str) {
    if !sessions_available() {
        return;
    }
    let mut h = H::agent("codex", CODEX_RESUME);
    h.allow_forks();
    fs::write(h.work.join("codex-version"), version).unwrap();
    h.start();
    let first = h.client().create_run(h.req()).unwrap();
    put_rollout(&h.homes.join(&first.id), U1, &rollout_body(U1, &h.work));
    let e = h.client().fork(&first.id, U1, None, (80, 24)).unwrap_err();
    assert!(e.to_string().starts_with("forbidden"), "{e}");
    assert!(e.to_string().contains(expect), "{e}");
    assert_eq!(codex_copies(&h, U1), 1);
    assert_eq!(h.client().list().unwrap().len(), 1);
}

#[test]
fn an_external_codex_fork_is_refused_when_codex_is_too_old() {
    if !sessions_available() {
        return;
    }
    let mut h = H::agent("codex", CODEX_RESUME);
    h.allow_forks();
    fs::write(h.work.join("codex-version"), "0.155.1").unwrap();
    h.start();
    let mut req = h.req();
    req.cwd = fs::canonicalize(&h.work).unwrap().display().to_string();
    req.no_sandbox = Some(NoSandbox::default());
    req.external_resume = Some(tmgr_ipc::api::ExternalResume {
        id: U1.into(),
        fork: true,
    });
    let e = h.client().create_run(req).unwrap_err();
    assert!(e.to_string().starts_with("forbidden"), "{e}");
    assert!(
        e.to_string().contains("update to Codex 0.156.0 or newer"),
        "{e}"
    );
    assert_eq!(h.client().list().unwrap().len(), 0);
}

#[test]
fn a_codex_fork_is_refused_when_codex_is_too_old() {
    fork_refused_for_version("0.155.1", "update to Codex 0.156.0 or newer");
}

#[test]
fn a_codex_fork_is_refused_when_the_codex_version_cannot_be_read() {
    fork_refused_for_version("garbage", "cannot tell which Codex version");
}

fn refused_fork_leaves_nothing(h: &H, first: &SessionInfo) {
    let e = h.client().fork(&first.id, U1, None, (80, 24)).unwrap_err();
    assert!(e.to_string().starts_with("forbidden"), "{e}");
    assert!(e.to_string().contains("cannot be forked"), "{e}");
    assert_eq!(h.log().matches("fork-session").count(), 0, "{}", h.log());
    let copies = fs::read_dir(&h.homes)
        .unwrap()
        .flatten()
        .filter(|d| {
            d.path()
                .join(format!(".claude/projects/-w/{U1}.jsonl"))
                .exists()
        })
        .count();
    assert_eq!(copies, 1);
    assert_eq!(h.client().list().unwrap().len(), 1);
}

fn fork_fixture() -> (H, SessionInfo) {
    let mut h = H::full();
    h.start();
    let first = h.started();
    let proj = h.homes.join(&first.id).join(".claude/projects/-w");
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join(format!("{U1}.jsonl")), b"{\"type\":\"user\"}\n").unwrap();
    (h, first)
}

#[test]
fn fork_is_refused_without_a_consent_database() {
    if !sessions_available() {
        return;
    }
    let (h, first) = fork_fixture();
    assert!(!h.usage_dir().exists());
    refused_fork_leaves_nothing(&h, &first);
}

#[test]
fn fork_is_refused_when_reading_is_denied() {
    if !sessions_available() {
        return;
    }
    let (h, first) = fork_fixture();
    h.consent(Some(ReadLogs::Denied), Some(true), Some(true));
    refused_fork_leaves_nothing(&h, &first);
}

#[test]
fn fork_is_refused_when_the_choice_is_undecided() {
    if !sessions_available() {
        return;
    }
    let (h, first) = fork_fixture();
    h.consent(None, Some(true), None);
    refused_fork_leaves_nothing(&h, &first);
}

#[test]
fn fork_is_refused_when_only_codex_may_be_read() {
    if !sessions_available() {
        return;
    }
    let (h, first) = fork_fixture();
    h.consent(Some(ReadLogs::Granted), Some(false), Some(true));
    refused_fork_leaves_nothing(&h, &first);
}

#[test]
fn fork_is_refused_when_consent_is_withdrawn_before_the_copy() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.allow_forks();
    let go = h.tmp.path().join("go");
    fs::write(&go, b"").unwrap();
    h.env.push((
        "TMGR_TEST_HOLD_AFTER_PROFILE".into(),
        go.display().to_string(),
    ));
    h.start();
    let first = h.started();
    let proj = h.homes.join(&first.id).join(".claude/projects/-w");
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join(format!("{U1}.jsonl")), b"{\"type\":\"user\"}\n").unwrap();
    fs::remove_file(&go).unwrap();
    let c = h.client();
    let id = first.id.clone();
    let worker = thread::spawn(move || {
        let mut c = c;
        c.fork(&id, U1, None, (80, 24))
    });
    let reached = go.with_extension("reached");
    let deadline = Instant::now() + Duration::from_secs(15);
    while !reached.exists() {
        assert!(Instant::now() < deadline, "the fork never started");
        thread::sleep(Duration::from_millis(20));
    }
    h.consent(Some(ReadLogs::Denied), None, None);
    fs::write(&go, b"").unwrap();
    let e = worker.join().unwrap().unwrap_err();
    assert!(e.to_string().starts_with("forbidden"), "{e}");
    assert!(e.to_string().contains("cannot be forked"), "{e}");
    assert_eq!(h.log().matches("fork-session").count(), 0, "{}", h.log());
    assert_eq!(h.client().list().unwrap().len(), 1);
    let copies = fs::read_dir(&h.homes)
        .unwrap()
        .flatten()
        .filter(|d| {
            d.path()
                .join(format!(".claude/projects/-w/{U1}.jsonl"))
                .exists()
        })
        .count();
    assert_eq!(copies, 1);
}

fn git_fx(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

struct CloneRun {
    repo: PathBuf,
    clone: PathBuf,
}

impl CloneRun {
    fn new(h: &H) -> CloneRun {
        let base = fs::canonicalize(h.tmp.path()).unwrap();
        let repo = base.join("repo");
        fs::create_dir_all(&repo).unwrap();
        git_fx(&repo, &["init", "-q", "-b", "main"]);
        fs::write(repo.join("a.txt"), "a").unwrap();
        git_fx(&repo, &["add", "a.txt"]);
        git_fx(&repo, &["commit", "-q", "-m", "one"]);
        git_fx(&repo, &["gc", "-q"]);
        fs::write(repo.join("b.txt"), "b").unwrap();
        git_fx(&repo, &["add", "b.txt"]);
        git_fx(&repo, &["commit", "-q", "-m", "two"]);
        let trees = base.join("repo-worktrees");
        fs::create_dir_all(&trees).unwrap();
        let clone = trees.join("old");
        git_fx(
            &base,
            &[
                "clone",
                "-q",
                "--no-local",
                "--reference",
                repo.to_str().unwrap(),
                repo.to_str().unwrap(),
                clone.to_str().unwrap(),
            ],
        );
        fs::write(clone.join("c.txt"), "c").unwrap();
        git_fx(&clone, &["add", "c.txt"]);
        git_fx(&clone, &["commit", "-q", "-m", "three"]);
        let script = clone.join("agent.sh");
        fs::write(&script, AGENT).unwrap();
        let toml = h.tmp.path().join("a").join(format!("{}.toml", h.agent_id));
        let profile = fs::read_to_string(&toml).unwrap().replace(
            h.work.join("agent.sh").to_str().unwrap(),
            script.to_str().unwrap(),
        );
        fs::write(&toml, profile).unwrap();
        CloneRun { repo, clone }
    }

    fn req(&self, h: &H) -> RunCreateReq {
        let mut r = h.req();
        r.cwd = self.clone.display().to_string();
        r.clone_of = Some(self.repo.display().to_string());
        r
    }

    fn log(&self) -> String {
        fs::read_to_string(self.clone.join("log")).unwrap_or_default()
    }

    fn wait_log(&self, needle: &str, count: usize) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while self.log().matches(needle).count() < count {
            assert!(
                Instant::now() < deadline,
                "log never had {count}x {needle:?}: {:?}",
                self.log()
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn started(&self, h: &H) -> SessionInfo {
        fs::write(self.clone.join("announce"), claude_exit(U1)).unwrap();
        let s = h.client().create_run(self.req(h)).unwrap();
        self.wait_log("home:", 1);
        s
    }

    fn object_file(&self) -> PathBuf {
        let mut todo = vec![self.clone.join(".git/objects")];
        while let Some(dir) = todo.pop() {
            for e in fs::read_dir(&dir).unwrap().flatten() {
                let p = e.path();
                let meta = fs::symlink_metadata(&p).unwrap();
                if meta.is_dir() {
                    if p.file_name().is_some_and(|n| n != "info") {
                        todo.push(p);
                    }
                } else if meta.is_file() {
                    return p;
                }
            }
        }
        panic!("no object file in the clone");
    }
}

#[test]
fn a_clone_that_shares_object_files_is_not_resumed_and_is_left_alone() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    let c = CloneRun::new(&h);
    h.start();
    let first = c.started(&h);
    h.stop(&first.id);
    fs::write(c.clone.join("wip.txt"), "unsaved").unwrap();
    let object = c.object_file();
    let extra = fs::canonicalize(h.tmp.path()).unwrap().join("extra-link");
    fs::hard_link(&object, &extra).unwrap();

    let err = h
        .client()
        .resume(&first.id, 80, 24)
        .unwrap_err()
        .to_string();
    assert!(err.starts_with("invalid_params"), "{err}");
    assert!(err.contains(c.clone.to_str().unwrap()), "{err}");
    assert!(err.contains("re-clone it or remove it"), "{err}");
    assert!(c.clone.is_dir());
    assert_eq!(
        fs::read_to_string(c.clone.join("wip.txt")).unwrap(),
        "unsaved"
    );
    assert!(object.is_file());
    assert!(extra.is_file());
    assert_eq!(c.log().matches("home:").count(), 1, "{}", c.log());
    let list = h.client().list().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, first.id);
    assert_eq!(list[0].state.kind, StateKind::Exited);
}

#[test]
fn a_folder_with_shared_object_files_is_not_resumed_and_is_left_alone() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    let c = CloneRun::new(&h);
    h.start();
    fs::write(c.clone.join("announce"), claude_exit(U1)).unwrap();
    let mut req = c.req(&h);
    req.clone_of = None;
    let first = h.client().create_run(req).unwrap();
    c.wait_log("home:", 1);
    h.stop(&first.id);
    fs::write(c.clone.join("wip.txt"), "unsaved").unwrap();
    let object = c.object_file();
    let extra = fs::canonicalize(h.tmp.path()).unwrap().join("extra-link");
    fs::hard_link(&object, &extra).unwrap();

    let err = h
        .client()
        .resume(&first.id, 80, 24)
        .unwrap_err()
        .to_string();
    assert!(err.starts_with("invalid_params"), "{err}");
    assert!(err.contains("object files"), "{err}");
    assert!(err.contains(c.clone.to_str().unwrap()), "{err}");
    assert_eq!(
        fs::read_to_string(c.clone.join("wip.txt")).unwrap(),
        "unsaved"
    );
    assert!(object.is_file());
    assert!(extra.is_file());
    assert_eq!(c.log().matches("home:").count(), 1, "{}", c.log());
    let list = h.client().list().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].state.kind, StateKind::Exited);
}

#[test]
fn a_clone_without_shared_object_files_resumes_as_before() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    let c = CloneRun::new(&h);
    h.start();
    let first = c.started(&h);
    h.stop(&first.id);
    fs::write(c.clone.join("wip.txt"), "unsaved").unwrap();

    let r = h.client().resume(&first.id, 80, 24).unwrap();
    assert!(r.resumed);
    assert_ne!(r.session.id, first.id);
    assert_eq!(r.session.resumed_from.as_deref(), Some(first.id.as_str()));
    c.wait_log("home:kept", 1);
    assert!(
        c.log().contains(&format!("args:--resume-id {U1}\n")),
        "{}",
        c.log()
    );
    assert_eq!(
        fs::read_to_string(c.clone.join("wip.txt")).unwrap(),
        "unsaved"
    );
}

impl CloneRun {
    fn self_contained(h: &H) -> CloneRun {
        let base = fs::canonicalize(h.tmp.path()).unwrap();
        let repo = base.join("repo");
        fs::create_dir_all(&repo).unwrap();
        git_fx(&repo, &["init", "-q", "-b", "main"]);
        fs::write(repo.join("a.txt"), "a").unwrap();
        git_fx(&repo, &["add", "a.txt"]);
        git_fx(&repo, &["commit", "-q", "-m", "one"]);
        let plan = tmgr_runner::worktree::plan(&repo, "task", None).unwrap();
        let clone = tmgr_runner::worktree::clone_mode(&plan).unwrap().path;
        assert!(!clone.join(".git/objects/info/alternates").exists());
        let script = clone.join("agent.sh");
        fs::write(&script, AGENT).unwrap();
        let toml = h.tmp.path().join("a").join(format!("{}.toml", h.agent_id));
        let profile = fs::read_to_string(&toml).unwrap().replace(
            h.work.join("agent.sh").to_str().unwrap(),
            script.to_str().unwrap(),
        );
        fs::write(&toml, profile).unwrap();
        CloneRun { repo, clone }
    }
}

#[test]
fn a_self_contained_clone_resumes() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    let c = CloneRun::self_contained(&h);
    h.start();
    let first = c.started(&h);
    h.stop(&first.id);
    fs::write(c.clone.join("wip.txt"), "unsaved").unwrap();

    let r = h.client().resume(&first.id, 80, 24).unwrap();
    assert!(r.resumed);
    assert_eq!(r.session.resumed_from.as_deref(), Some(first.id.as_str()));
    c.wait_log("home:kept", 1);
    assert_eq!(
        fs::read_to_string(c.clone.join("wip.txt")).unwrap(),
        "unsaved"
    );
}

#[test]
fn a_self_contained_clone_forks() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.allow_forks();
    let c = CloneRun::self_contained(&h);
    h.start();
    let first = c.started(&h);
    let encoded: String = c
        .clone
        .to_string_lossy()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect();
    let proj = h
        .homes
        .join(&first.id)
        .join(format!(".claude/projects/{encoded}"));
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join(format!("{U1}.jsonl")), b"{\"type\":\"user\"}\n").unwrap();

    let r = h.client().fork(&first.id, U1, None, (90, 20)).unwrap();
    assert_ne!(r.session.id, first.id);
    c.wait_log("home:new", 2);
    assert!(
        c.log()
            .contains(&format!("args:--resume-id {U1} --fork-session\n")),
        "{}",
        c.log()
    );
}

const FLAGGED: &str =
    "[resume]\nargs = [\"--resumed\"]\nby_id = [\"--resume-id\", \"{resume_id}\"]\n\
    [permission_modes]\nask = [\"--ask\"]\nbypass = [\"--yolo\"]\n";

#[derive(Clone, Copy)]
struct Was {
    no_sandbox: bool,
    bypass: bool,
}

impl H {
    fn finished(&self, was: Was) -> SessionInfo {
        let mut req = self.req();
        req.cwd = fs::canonicalize(&self.work).unwrap().display().to_string();
        if was.bypass {
            req.permission_mode = Some("bypass".into());
        }
        if was.no_sandbox {
            req.no_sandbox = Some(NoSandbox::default());
        }
        let s = self.client().create_run(req).unwrap();
        let _ = self.client().kill(&s.id, "term");
        self.wait_exited(&s.id);
        let deadline = Instant::now() + Duration::from_secs(15);
        while restore::group_may_run(s.child_pid, None, None) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        // A clean exit forgets the record after TMGR_RESTORE_FORGET_MS; callers record it again afterwards.
        thread::sleep(Duration::from_secs(2));
        fs::write(self.sdir(&s.id).join("output.log"), claude_exit(U1)).unwrap();
        s
    }

    fn resume_flags(
        &self,
        id: &str,
        mode: Option<&str>,
        no_sandbox: bool,
    ) -> std::io::Result<tmgr_ipc::api::RestoredRun> {
        self.resume_flags_with(id, mode, no_sandbox, None)
    }

    fn resume_flags_with(
        &self,
        id: &str,
        mode: Option<&str>,
        no_sandbox: bool,
        agent_id: Option<&str>,
    ) -> std::io::Result<tmgr_ipc::api::RestoredRun> {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let r = self.client().resume_with(ResumeParams {
                id: id.into(),
                cols: 80,
                rows: 24,
                permission_mode: mode.map(str::to_string),
                no_sandbox: no_sandbox.then(NoSandbox::default),
                agent_session_id: agent_id.map(str::to_string),
                origin: None,
            });
            match r {
                Err(e) if e.to_string() == OLD_GROUP_BUSY && Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(50));
                }
                other => return other,
            }
        }
    }
}

fn flagged_h() -> H {
    let mut h = H::new(FLAGGED);
    h.start();
    h
}

#[test]
fn flagged_resume_follows_the_sandbox_and_bypass_rules() {
    if !sessions_available() {
        return;
    }
    let h = flagged_h();
    let plain = Was {
        no_sandbox: false,
        bypass: false,
    };
    let (bypass, ns, ns_bypass) = (
        Was {
            bypass: true,
            ..plain
        },
        Was {
            no_sandbox: true,
            ..plain
        },
        Was {
            no_sandbox: true,
            bypass: true,
        },
    );
    let refused: [(&str, Was, Option<&str>, bool, &str); 7] = [
        (
            "ns, no flags",
            ns,
            None,
            false,
            "resume it with --no-sandbox",
        ),
        (
            "ns, mode only",
            ns,
            Some("bypass"),
            false,
            "resume it with --no-sandbox",
        ),
        (
            "ns bypass, ns only",
            ns_bypass,
            None,
            true,
            "repeat with --mode bypass",
        ),
        ("sandboxed, ns", plain, None, true, "cannot be moved out"),
        (
            "sandboxed bypass, ns",
            bypass,
            Some("bypass"),
            true,
            "cannot be moved out",
        ),
        (
            "bypass, no flags",
            bypass,
            None,
            false,
            "repeat with --mode bypass",
        ),
        (
            "bypass, other mode",
            bypass,
            Some("ask"),
            false,
            "repeat with --mode bypass",
        ),
    ];
    for (what, was, mode, no_sandbox, needle) in refused {
        let s = h.finished(was);
        let e = h
            .resume_flags(&s.id, mode, no_sandbox)
            .unwrap_err()
            .to_string();
        assert!(
            e.starts_with("forbidden: ") && e.contains(needle),
            "{what}: {e}"
        );
        assert!(h.state_of(&s.id).is_some(), "{what}: session lost");
        assert!(h.homes.join(&s.id).is_dir(), "{what}: home lost");
        h.client().remove(&s.id).unwrap();
    }

    let s = h.finished(ns);
    let r = h.resume_flags(&s.id, None, true).unwrap();
    assert_eq!(r.via.as_deref(), Some("id"));
    assert!(r.session.no_sandbox);
    assert_eq!(r.session.agent_session_id.as_deref(), Some(U1));
    assert_eq!(r.session.resumed_from.as_deref(), Some(s.id.as_str()));
    assert_eq!(r.session.cwd, s.cwd);
    assert_eq!(r.session.permission_mode.as_deref(), Some("ask"));
    assert_eq!(r.session.argv[2..], ["--ask", "--resume-id", U1]);
    h.stop_and_remove(&r.session.id);

    let s = h.finished(ns_bypass);
    let r = h.resume_flags(&s.id, Some("bypass"), true).unwrap();
    assert!(r.session.no_sandbox);
    assert_eq!(r.session.permission_mode.as_deref(), Some("bypass"));
    assert_eq!(r.session.argv[2..], ["--yolo", "--resume-id", U1]);
    h.stop_and_remove(&r.session.id);

    let s = h.finished(plain);
    let r = h.resume_flags(&s.id, Some("bypass"), false).unwrap();
    assert!(!r.session.no_sandbox);
    assert_eq!(r.session.agent_session_id, None);
    assert_eq!(r.session.permission_mode.as_deref(), Some("bypass"));
    assert_eq!(r.session.resumed_from.as_deref(), Some(s.id.as_str()));
    assert!(r.session.argv.contains(&"--yolo".to_string()));
    h.stop_and_remove(&r.session.id);

    let s = h.finished(bypass);
    let r = h.resume_flags(&s.id, Some("bypass"), false).unwrap();
    assert_eq!(r.session.permission_mode.as_deref(), Some("bypass"));
    h.stop_and_remove(&r.session.id);
}

#[test]
fn flagged_resume_needs_the_agent_id_and_a_valid_mode() {
    if !sessions_available() {
        return;
    }
    let h = flagged_h();
    let s = h.finished(Was {
        no_sandbox: true,
        bypass: false,
    });
    fs::write(h.sdir(&s.id).join("output.log"), "nothing to see\n").unwrap();
    let e = h.resume_flags(&s.id, None, true).unwrap_err().to_string();
    assert!(
        e.starts_with("not_found: ") && e.contains("conversation id was not found"),
        "{e}"
    );
    let e = h
        .resume_flags(&s.id, Some("bogus"), true)
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("invalid_params: "), "{e}");
    assert!(h.state_of(&s.id).is_some());
}

#[test]
fn flagged_resume_takes_the_conversation_from_the_client_when_the_log_has_none() {
    if !sessions_available() {
        return;
    }
    let h = flagged_h();
    let s = h.finished(Was {
        no_sandbox: true,
        bypass: false,
    });
    fs::write(h.sdir(&s.id).join("output.log"), "nothing to see\n").unwrap();
    let e = h
        .resume_flags_with(&s.id, None, true, Some("not-an-id"))
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("invalid_params: "), "{e}");
    let r = h.resume_flags_with(&s.id, None, true, Some(U2)).unwrap();
    assert_eq!(r.session.agent_session_id.as_deref(), Some(U2));
    assert_eq!(r.session.argv[2..], ["--ask", "--resume-id", U2]);
    h.stop_and_remove(&r.session.id);
}

#[test]
fn a_resume_without_no_sandbox_ignores_the_client_conversation() {
    if !sessions_available() {
        return;
    }
    let h = flagged_h();
    let s = h.finished(Was {
        no_sandbox: false,
        bypass: false,
    });
    fs::write(h.sdir(&s.id).join("output.log"), "nothing to see\n").unwrap();
    let r = h.resume_flags_with(&s.id, None, false, Some(U2)).unwrap();
    assert!(
        !r.session.argv.iter().any(|a| a == U2),
        "{:?}",
        r.session.argv
    );
    h.stop_and_remove(&r.session.id);
}

#[test]
fn the_log_wins_over_the_client_conversation() {
    if !sessions_available() {
        return;
    }
    let h = flagged_h();
    let s = h.finished(Was {
        no_sandbox: true,
        bypass: false,
    });
    let r = h.resume_flags_with(&s.id, None, true, Some(U2)).unwrap();
    assert_eq!(r.session.agent_session_id.as_deref(), Some(U1));
    h.stop_and_remove(&r.session.id);
}

#[test]
fn flagged_resume_is_refused_for_link_queue_cloud_and_unattended_sessions() {
    if !sessions_available() {
        return;
    }
    let h = flagged_h();
    let plain = Was {
        no_sandbox: false,
        bypass: false,
    };
    let cases: [(&str, Edit, &str); 5] = [
        (
            "origin",
            Box::new(|i| {
                i.origin = Some(tmgr_ipc::api::Origin {
                    link: "laptop".into(),
                    generation: 1,
                })
            }),
            "started over a link",
        ),
        (
            "agent_work",
            Box::new(|i| i.agent_work = true),
            "cannot be resumed with --mode or --no-sandbox",
        ),
        (
            "keyed",
            Box::new(|i| i.keyed = Some(true)),
            "queue the task again",
        ),
        (
            "clone_of",
            Box::new(|i| i.clone_of = Some("/repo".into())),
            "cannot be resumed with --mode or --no-sandbox",
        ),
        (
            "unpinned queue",
            Box::new(|i| {
                i.keyed = Some(true);
                i.agent_work = true;
            }),
            "queue the task again",
        ),
    ];
    for (what, edit, needle) in cases {
        for (mode, no_sandbox) in [
            (Some("bypass"), false),
            (None, true),
            (Some("bypass"), true),
        ] {
            let s = h.finished(plain);
            rewrite_relaunch(&h, &s.id, &edit);
            let e = h
                .resume_flags(&s.id, mode, no_sandbox)
                .unwrap_err()
                .to_string();
            assert!(
                e.starts_with("forbidden: ") && e.contains(needle),
                "{what} {mode:?} {no_sandbox}: {e}"
            );
            assert!(h.state_of(&s.id).is_some(), "{what}: session lost");
            h.client().remove(&s.id).unwrap();
        }
    }
}

#[test]
fn an_expired_session_resumes_only_while_its_home_exists_and_restore_still_refuses() {
    if !sessions_available() {
        return;
    }
    let h = flagged_h();
    let plain = Was {
        no_sandbox: false,
        bypass: false,
    };
    let s = h.finished(plain);
    rewrite_relaunch(&h, &s.id, |i| i.created_ms = 1);
    let (mut intent, _) = restore::load_relaunch(&h.sdir(&s.id), &s.id).unwrap();
    intent.pids.clear();
    restore::record(&h.store(), &intent, None).unwrap();
    let e = h.client().restore(&s.id).unwrap_err().to_string();
    assert!(
        e.starts_with("forbidden: ") && e.contains("older than 7 days"),
        "{e}"
    );
    assert!(restore::load(&h.store(), &s.id).is_ok());
    let r = h.client().resume(&s.id, 80, 24).unwrap();
    assert_eq!(r.via.as_deref(), Some("id"));
    assert_eq!(r.session.resumed_from.as_deref(), Some(s.id.as_str()));
    assert!(!r.session.no_sandbox);
    h.client().remove(&r.session.id).ok();

    let gone = h.finished(plain);
    rewrite_relaunch(&h, &gone.id, |i| i.created_ms = 1);
    fs::remove_dir_all(h.homes.join(&gone.id)).unwrap();
    let e = h.client().resume(&gone.id, 80, 24).unwrap_err().to_string();
    assert!(
        e.starts_with("not_found: ") && e.contains("run home of this expired session is gone"),
        "{e}"
    );
    assert!(h.state_of(&gone.id).is_some());
}

#[test]
fn restore_keeps_refusing_what_a_flagged_resume_accepts_and_the_result_is_never_restorable() {
    if !sessions_available() {
        return;
    }
    let h = flagged_h();
    let was = Was {
        no_sandbox: true,
        bypass: true,
    };
    let s = h.finished(was);
    let (mut intent, _) = restore::load_relaunch(&h.sdir(&s.id), &s.id).unwrap();
    intent.pids.clear();
    assert!(intent.no_sandbox && intent.bypass);
    restore::record(&h.store(), &intent, None).unwrap();
    let e = h.client().restore(&s.id).unwrap_err().to_string();
    assert!(
        e.starts_with("forbidden: ") && e.contains("without the sandbox"),
        "{e}"
    );
    assert!(restore::load(&h.store(), &s.id).is_ok());
    let r = h.resume_flags(&s.id, Some("bypass"), true).unwrap();
    let (mut next, _) = restore::load_relaunch(&h.sdir(&r.session.id), &r.session.id).unwrap();
    assert!(next.no_sandbox && next.bypass);
    next.pids.clear();
    assert_eq!(
        restore::status(&next, next.created_ms, false),
        restore::Status::NoSandbox
    );
    h.client().remove(&r.session.id).ok();

    let s = h.finished(Was {
        no_sandbox: false,
        bypass: true,
    });
    let (mut intent, _) = restore::load_relaunch(&h.sdir(&s.id), &s.id).unwrap();
    intent.pids.clear();
    restore::record(&h.store(), &intent, None).unwrap();
    let e = h.client().restore(&s.id).unwrap_err().to_string();
    assert!(
        e.starts_with("forbidden: ") && e.contains("bypass runs are never restored"),
        "{e}"
    );
    let r = h.resume_flags(&s.id, Some("bypass"), false).unwrap();
    let (mut next, _) = restore::load_relaunch(&h.sdir(&r.session.id), &r.session.id).unwrap();
    assert!(next.bypass && !next.no_sandbox);
    next.pids.clear();
    assert_eq!(
        restore::status(&next, next.created_ms, false),
        restore::Status::Bypass
    );
    h.client().remove(&r.session.id).ok();
}

impl H {
    fn stop_and_remove(&self, id: &str) {
        let _ = self.client().kill(id, "term");
        self.wait_exited(id);
        self.client().remove(id).ok();
    }

    fn finished_external(&self, id: &str) -> SessionInfo {
        let mut req = self.req();
        req.cwd = fs::canonicalize(&self.work).unwrap().display().to_string();
        req.no_sandbox = Some(NoSandbox::default());
        req.external_resume = Some(tmgr_ipc::api::ExternalResume {
            id: id.into(),
            fork: false,
        });
        let s = self.client().create_run(req).unwrap();
        let _ = self.client().kill(&s.id, "term");
        self.wait_exited(&s.id);
        let deadline = Instant::now() + Duration::from_secs(15);
        while restore::group_may_run(s.child_pid, None, None) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        s
    }
}

#[test]
fn flagged_resume_prefers_the_recorded_conversation_over_the_output_tail() {
    if !sessions_available() {
        return;
    }
    let h = flagged_h();
    for log in [claude_exit(U2), "nothing to see\n".to_string()] {
        let s = h.finished_external(U1);
        fs::write(h.sdir(&s.id).join("output.log"), log).unwrap();
        let r = h.resume_flags(&s.id, None, true).unwrap();
        assert_eq!(r.session.agent_session_id.as_deref(), Some(U1));
        assert_eq!(r.session.argv[2..], ["--ask", "--resume-id", U1]);
        h.stop_and_remove(&r.session.id);
    }
}

const OC: &str = "ses_dae3f7157ffewm4GNNzoVuBplk";
const AGY: &str = "Ab12Cd34ef9z";

#[test]
fn flagged_resume_uses_the_recorded_opencode_and_agy_conversation() {
    if !sessions_available() {
        return;
    }
    for (agent, id) in [("opencode", OC), ("agy", AGY)] {
        let mut h = H::agent(agent, FLAGGED);
        h.start();
        let s = h.finished_external(id);
        fs::write(h.sdir(&s.id).join("output.log"), "nothing to see\n").unwrap();
        let r = h.resume_flags(&s.id, None, true).unwrap();
        assert_eq!(r.session.agent_session_id.as_deref(), Some(id));
        assert_eq!(r.session.argv[2..], ["--ask", "--resume-id", id]);
        h.stop_and_remove(&r.session.id);
    }
}

#[test]
fn flagged_resume_without_a_recorded_id_names_what_unlocks_it() {
    if !sessions_available() {
        return;
    }
    for (agent, needles) in [
        ("opencode", &["not recorded", "opencode-allow"][..]),
        ("codex", &["not recorded", "usage consent allow"][..]),
        ("agy", &["not recorded", "while the session was open"][..]),
        ("claude-code", &["conversation id was not found"][..]),
    ] {
        let mut h = H::agent(agent, FLAGGED);
        h.start();
        let s = h.finished(Was {
            no_sandbox: true,
            bypass: false,
        });
        fs::write(h.sdir(&s.id).join("output.log"), "nothing to see\n").unwrap();
        let e = h.resume_flags(&s.id, None, true).unwrap_err().to_string();
        assert!(e.starts_with("not_found: "), "{agent}: {e}");
        for n in needles {
            assert!(e.contains(n), "{agent}: {n}: {e}");
        }
    }
}

#[test]
fn flagged_resume_refuses_an_id_of_another_agents_shape() {
    if !sessions_available() {
        return;
    }
    let mut h = H::agent("opencode", FLAGGED);
    h.start();
    let s = h.finished(Was {
        no_sandbox: true,
        bypass: false,
    });
    fs::write(h.sdir(&s.id).join("output.log"), "nothing to see\n").unwrap();
    for bad in [U1, "ses_a-b", "--session", "-ses_abcdefgh"] {
        let e = h
            .resume_flags_with(&s.id, None, true, Some(bad))
            .unwrap_err()
            .to_string();
        assert!(e.starts_with("invalid_params: "), "{bad}: {e}");
    }
    let r = h.resume_flags_with(&s.id, None, true, Some(OC)).unwrap();
    assert_eq!(r.session.agent_session_id.as_deref(), Some(OC));
    h.stop_and_remove(&r.session.id);
}

#[test]
fn a_raw_session_cannot_be_resumed_with_flags() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let first = h
        .client()
        .create(h.raw_req(&["/bin/sh", &h.work.join("raw.sh").display().to_string()]))
        .unwrap();
    let _ = h.client().kill(&first.id, "term");
    h.wait_exited(&first.id);
    for (mode, ns) in [(Some("bypass"), false), (None, true)] {
        let e = h.resume_flags(&first.id, mode, ns).unwrap_err().to_string();
        assert!(
            e.starts_with("forbidden: ") && e.contains("without an agent profile"),
            "{e}"
        );
    }
    assert!(h.state_of(&first.id).is_some());
}

fn lifecycle(h: &H, who: &str, session: &str, op: &str) -> std::io::Result<serde_json::Value> {
    lifecycle_in(h, who, "session", None, session, op)
}

fn lifecycle_in(
    h: &H,
    who: &str,
    kind: &str,
    machine: Option<&str>,
    session: &str,
    op: &str,
) -> std::io::Result<serde_json::Value> {
    let mut c = Client::connect_as(&h.run, CLIENT_CLI).unwrap();
    c.set_timeouts(Duration::from_secs(60)).unwrap();
    let rooms = c.call("chat.rooms", serde_json::Value::Null).unwrap();
    let own = rooms[0]["room"]["machine"].as_str().unwrap().to_string();
    let mut c = Client::connect_as(&h.run, who).unwrap();
    c.set_timeouts(Duration::from_secs(60)).unwrap();
    let mut room = serde_json::json!({"kind": kind, "machine": machine.unwrap_or(&own)});
    if kind == "session" {
        room["session"] = session.into();
    }
    c.call(
        "chat.lifecycle",
        serde_json::json!({"room": room, "op": op}),
    )
}

fn new_session(r: &serde_json::Value) -> String {
    assert_eq!(r["ok"], true, "{r}");
    r["session"].as_str().unwrap().to_string()
}

#[test]
fn chat_lifecycle_resumes_an_exited_session_and_refuses_a_running_one() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let s = h.started();
    let e = lifecycle(&h, CLIENT_DESKTOP, &s.id, "resume")
        .unwrap_err()
        .to_string();
    assert!(
        e.starts_with("busy: ") && e.contains("still running"),
        "{e}"
    );
    h.stop(&s.id);
    let new = new_session(&lifecycle(&h, CLIENT_DESKTOP, &s.id, "resume").unwrap());
    assert_ne!(new, s.id);
    assert!(h.state_of(&s.id).is_none());
    assert!(h.state_of(&new).is_some());
    h.wait_log("home:kept", 1);
    let again = new_session(&lifecycle(&h, CLIENT_CLI, &new, "restart").unwrap());
    assert_ne!(again, new);
    assert!(h.state_of(&new).is_none());
    assert!(h.state_of(&again).is_some());
}

#[test]
fn chat_lifecycle_restart_stops_a_running_session_and_resumes_it() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let s = h.started();
    let new = new_session(&lifecycle(&h, CLIENT_DESKTOP, &s.id, "restart").unwrap());
    assert_ne!(new, s.id);
    assert!(h.state_of(&s.id).is_none());
    assert_ne!(h.state_of(&new).unwrap().kind, StateKind::Exited);
    h.wait_log("home:kept", 1);
    assert_eq!(h.client().list().unwrap().len(), 1);
}

#[test]
fn chat_lifecycle_is_cli_and_desktop_only_local_only_session_only_and_claude_or_codex_only() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let s = h.started();
    let e = lifecycle(&h, CLIENT_WORKER, &s.id, "restart")
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("forbidden: "), "{e}");
    let e = lifecycle_in(
        &h,
        CLIENT_DESKTOP,
        "session",
        Some("mx_0123456789abcdef"),
        &s.id,
        "restart",
    )
    .unwrap_err()
    .to_string();
    assert!(e.starts_with("forbidden: "), "{e}");
    let e = lifecycle_in(&h, CLIENT_DESKTOP, "manager", None, "", "restart")
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("invalid_params: "), "{e}");
    let e = lifecycle(&h, CLIENT_DESKTOP, "s_zzzzzzzzzz", "resume")
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("not_found: "), "{e}");
    let e = lifecycle(&h, CLIENT_DESKTOP, &s.id, "close")
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("invalid_params: "), "{e}");
    assert_ne!(h.state_of(&s.id).unwrap().kind, StateKind::Exited);

    let mut o = H::agent(
        "unknown-agent",
        "[resume]\nargs = [\"--resumed\"]\nby_id = [\"--resume-id\", \"{resume_id}\"]\n",
    );
    o.start();
    let s = o.started();
    let e = lifecycle(&o, CLIENT_DESKTOP, &s.id, "fork")
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("forbidden: "), "{e}");
}

#[test]
fn chat_lifecycle_refuses_shell_sessions() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.start();
    let v = h
        .client()
        .call(
            "shell.create",
            serde_json::json!({"cwd": h.work, "cols": 80, "rows": 24, "name": "sh"}),
        )
        .unwrap();
    let id = v["id"].as_str().unwrap().to_string();
    for op in ["resume", "restart", "fork"] {
        let e = lifecycle(&h, CLIENT_DESKTOP, &id, op)
            .unwrap_err()
            .to_string();
        assert!(e.starts_with("forbidden: ") && e.contains("Shell"), "{e}");
    }
    assert_ne!(h.state_of(&id).unwrap().kind, StateKind::Exited);
}

#[test]
fn chat_lifecycle_forks_a_live_session_by_the_id_it_picked_itself() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.allow_forks();
    h.start();
    h.announce(&claude_exit(U1));
    let s = h.started();
    h.wait_line(&s.id, &format!("claude --resume {U1}"));
    let e = lifecycle(&h, CLIENT_DESKTOP, &s.id, "fork")
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("not_found: "), "{e}");
    let proj = h.homes.join(&s.id).join(".claude/projects/-w");
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join(format!("{U1}.jsonl")), b"{\"type\":\"user\"}\n").unwrap();
    let new = new_session(&lifecycle(&h, CLIENT_DESKTOP, &s.id, "fork").unwrap());
    assert_ne!(new, s.id);
    h.wait_log("home:new", 2);
    assert!(
        h.log()
            .contains(&format!("args:--resume-id {U1} --fork-session\n")),
        "{}",
        h.log()
    );
    assert_ne!(h.state_of(&s.id).unwrap().kind, StateKind::Exited);
    assert_eq!(h.client().list().unwrap().len(), 2);
}

#[test]
fn fork_no_sandbox_claude_session_locates_transcript_in_real_home_and_skips_copy() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.allow_forks();
    h.start();
    let mut req = h.req();
    req.cwd = fs::canonicalize(&h.work).unwrap().display().to_string();
    req.no_sandbox = Some(NoSandbox::default());
    let s = h.client().create_run(req).unwrap();
    assert!(s.no_sandbox);

    let real_home = h.tmp.path();
    let encoded_cwd: String = s
        .cwd
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let proj = real_home.join(".claude/projects").join(&encoded_cwd);
    fs::create_dir_all(&proj).unwrap();
    fs::write(
        proj.join(format!("{U1}.jsonl")),
        format!(
            "{{\"type\":\"user\",\"cwd\":{}}}\n",
            serde_json::json!(&s.cwd)
        ),
    )
    .unwrap();

    assert!(!h.homes.join(&s.id).join(".claude/projects").exists());

    let r = h.client().fork(&s.id, U1, None, (80, 24)).unwrap();
    assert_ne!(r.session.id, s.id);
    assert_eq!(r.via.as_deref(), Some("fork"));
    assert!(r.session.no_sandbox);
    assert_eq!(r.session.argv[2..], ["--resume-id", U1, "--fork-session"]);
    assert_eq!(h.client().list().unwrap().len(), 2);
    assert!(!h
        .homes
        .join(&r.session.id)
        .join(".claude/projects")
        .exists());

    let other_proj = real_home.join(".claude/projects/-unrelated-folder");
    fs::create_dir_all(&other_proj).unwrap();
    fs::write(
        other_proj.join(format!("{U2}.jsonl")),
        b"{\"type\":\"user\"}\n",
    )
    .unwrap();
    let err = h
        .client()
        .fork(&s.id, U2, None, (80, 24))
        .unwrap_err()
        .to_string();
    assert!(
        err.starts_with("not_found: ") && err.contains("conversation file was not found"),
        "{err}"
    );
}

#[test]
fn chat_lifecycle_forks_a_live_sandboxed_claude_session_without_exit_log() {
    if !sessions_available() {
        return;
    }
    let mut h = H::full();
    h.allow_forks();
    h.start();
    let s = h.client().create_run(h.req()).unwrap();
    assert!(!s.no_sandbox);
    assert!(s.agent_session_id.is_none());

    let encoded_cwd: String = s
        .cwd
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let proj = h
        .homes
        .join(&s.id)
        .join(".claude/projects")
        .join(&encoded_cwd);
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join(format!("{U1}.jsonl")), b"{\"type\":\"user\"}\n").unwrap();

    let new = new_session(&lifecycle(&h, CLIENT_DESKTOP, &s.id, "fork").unwrap());
    assert_ne!(new, s.id);
    let list = h.client().list().unwrap();
    assert_eq!(list.len(), 2);
    let forked = list.iter().find(|x| x.id == new).unwrap();
    assert!(!forked.no_sandbox);
    assert_eq!(forked.argv[2..], ["--resume-id", U1, "--fork-session"]);
    assert!(h
        .homes
        .join(&new)
        .join(".claude/projects")
        .join(&encoded_cwd)
        .join(format!("{U1}.jsonl"))
        .is_file());
}

fn lifecycle_opts(
    h: &H,
    who: &str,
    id: &str,
    op: &str,
    no_sandbox: Option<bool>,
    bypass: Option<bool>,
) -> std::io::Result<serde_json::Value> {
    let mut c = Client::connect_as(&h.run, CLIENT_CLI).unwrap();
    c.set_timeouts(Duration::from_secs(60)).unwrap();
    let rooms = c.call("chat.rooms", serde_json::Value::Null).unwrap();
    let own = rooms[0]["room"]["machine"].as_str().unwrap().to_string();
    let mut c = Client::connect_as(&h.run, who).unwrap();
    c.set_timeouts(Duration::from_secs(60)).unwrap();
    let mut params = serde_json::json!({
        "room": { "kind": "session", "machine": own, "session": id },
        "op": op,
    });
    if let Some(v) = no_sandbox {
        params["no_sandbox"] = serde_json::json!(v);
    }
    if let Some(v) = bypass {
        params["bypass"] = serde_json::json!(v);
    }
    c.call("chat.lifecycle", params)
}

#[test]
fn chat_lifecycle_resumes_and_restarts_no_sandbox_and_bypass_when_confirmed() {
    if !sessions_available() {
        return;
    }
    let mut h = H::new(FLAGGED);
    h.start();
    let s = h.finished(Was {
        no_sandbox: true,
        bypass: true,
    });

    let mut c = Client::connect_as(&h.run, CLIENT_DESKTOP).unwrap();
    c.set_timeouts(Duration::from_secs(60)).unwrap();
    let rooms = c.call("chat.rooms", serde_json::Value::Null).unwrap();
    let room = rooms
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["room"]["session"].as_str() == Some(s.id.as_str()))
        .expect("session room present");
    assert_eq!(room["no_sandbox"], true);
    assert_eq!(room["bypass"], true);

    let e = lifecycle_opts(&h, CLIENT_DESKTOP, &s.id, "resume", None, None)
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("forbidden: "), "{e}");

    let e = lifecycle_opts(&h, CLIENT_DESKTOP, &s.id, "resume", Some(true), None)
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("forbidden: "), "{e}");

    let resumed = new_session(
        &lifecycle_opts(&h, CLIENT_DESKTOP, &s.id, "resume", Some(true), Some(true)).unwrap(),
    );
    assert_ne!(resumed, s.id);
    let list = h.client().list().unwrap();
    let info = list.iter().find(|x| x.id == resumed).unwrap();
    assert!(info.no_sandbox);
    assert_eq!(info.permission_mode.as_deref(), Some("bypass"));
    assert_eq!(info.argv[2..], ["--yolo", "--resume-id", U1]);

    let _ = h.client().kill(&resumed, "term");
    h.wait_exited(&resumed);
    fs::write(h.sdir(&resumed).join("output.log"), claude_exit(U1)).unwrap();
    let e = lifecycle_opts(&h, CLIENT_DESKTOP, &resumed, "restart", None, None)
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("forbidden: "), "{e}");

    let restarted = new_session(
        &lifecycle_opts(
            &h,
            CLIENT_DESKTOP,
            &resumed,
            "restart",
            Some(true),
            Some(true),
        )
        .unwrap(),
    );
    assert_ne!(restarted, resumed);
    let list = h.client().list().unwrap();
    let info = list.iter().find(|x| x.id == restarted).unwrap();
    assert!(info.no_sandbox);
    assert_eq!(info.permission_mode.as_deref(), Some("bypass"));
    assert_eq!(info.argv[2..], ["--yolo", "--resume-id", U1]);
}

#[test]
fn chat_lifecycle_refuses_escalating_plain_session_to_no_sandbox_or_bypass() {
    if !sessions_available() {
        return;
    }
    let mut h = H::new(FLAGGED);
    h.start();
    let s = h.finished(Was {
        no_sandbox: false,
        bypass: false,
    });

    let e = lifecycle_opts(&h, CLIENT_DESKTOP, &s.id, "resume", Some(true), None)
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("forbidden: "), "{e}");

    let e = lifecycle_opts(&h, CLIENT_DESKTOP, &s.id, "resume", None, Some(true))
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("forbidden: "), "{e}");
}
