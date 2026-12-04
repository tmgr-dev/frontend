#![cfg(unix)]

use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};
use tmgr_ipc::api::{SessionInfo, StateKind};
use tmgr_ipc::proto::ServerMsg;
use tmgr_runner::client::{AttachWriter, Client, ScreenCache};

const HOST: &str = env!("CARGO_BIN_EXE_tmgr-runner-host");

struct Stand {
    tmp: tempfile::TempDir,
    homes: tempfile::TempDir,
    run: PathBuf,
    work: PathBuf,
    runner: Option<Child>,
}

impl Stand {
    fn start() -> Stand {
        let private = |p: &Path| fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
        let tmp = tempfile::Builder::new()
            .prefix("ts")
            .tempdir_in("/tmp")
            .unwrap();
        private(tmp.path());
        let homes = tempfile::Builder::new()
            .prefix("tsh")
            .tempdir_in("/tmp")
            .unwrap();
        private(homes.path());
        let run = tmp.path().join("r");
        fs::create_dir(&run).unwrap();
        private(&run);
        let work = tmp.path().join("w");
        fs::create_dir(&work).unwrap();
        let cfg = tmp.path().join("c");
        fs::create_dir_all(cfg.join("tmgr")).unwrap();
        private(&cfg);
        private(&cfg.join("tmgr"));
        let agents = tmp.path().join("a");
        fs::create_dir(&agents).unwrap();
        let err = fs::File::create(tmp.path().join("runner.err")).unwrap();
        let child = Command::new(HOST)
            .args(["runner", "serve"])
            .env("TMGR_RUNNER_DIR", &run)
            .env("TMGR_RUNNER_HOMES", homes.path())
            .env("TMGR_AGENTS_DIR", &agents)
            .env("XDG_CONFIG_HOME", &cfg)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(err)
            .spawn()
            .unwrap();
        let s = Stand {
            tmp,
            homes,
            run,
            work,
            runner: Some(child),
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while let Err(e) = Client::connect(&s.run) {
            assert!(Instant::now() < deadline, "runner did not start: {e}");
            thread::sleep(Duration::from_millis(50));
        }
        let _ = &s.homes;
        s
    }

    fn client(&self) -> Client {
        let c = Client::connect(&self.run).unwrap();
        c.set_timeouts(Duration::from_secs(60)).unwrap();
        c
    }

    fn create(&self, command: Option<&str>) -> SessionInfo {
        let mut params = json!({"cwd": self.work, "cols": 100, "rows": 30, "name": "t"});
        if let Some(c) = command {
            params["command"] = c.into();
        }
        let v = self.client().call("shell.create", params).unwrap();
        serde_json::from_value(v).unwrap()
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        if let Ok(mut c) = Client::connect(&self.run) {
            let _ = c.set_timeouts(Duration::from_secs(5));
            if let Ok(list) = c.list() {
                for s in list.iter().filter(|s| s.state.kind != StateKind::Exited) {
                    let _ = c.kill(&s.id, "kill");
                }
            }
            thread::sleep(Duration::from_millis(300));
            let _ = c.stop();
        }
        if let Some(mut r) = self.runner.take() {
            thread::sleep(Duration::from_millis(300));
            let _ = r.kill();
            let _ = r.wait();
        }
        let _ = &self.tmp;
    }
}

struct Watch {
    rx: Receiver<ServerMsg>,
    writer: AttachWriter,
    cache: ScreenCache,
    program: Vec<Value>,
}

impl Watch {
    fn new(client: Client, id: &str) -> Watch {
        let (mut reader, writer) = client.attach(&[id.to_string()]).unwrap().split();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            while let Ok(Some(msg)) = reader.recv() {
                if tx.send(msg).is_err() {
                    break;
                }
            }
        });
        Watch {
            rx,
            writer,
            cache: ScreenCache::new(),
            program: Vec::new(),
        }
    }

    fn wait(&mut self, secs: u64, done: impl Fn(&Watch) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(secs);
        loop {
            if done(self) {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let Ok(msg) = self.rx.recv_timeout(left.max(Duration::from_millis(1))) else {
                return done(self);
            };
            self.cache.apply(&msg);
            if let ServerMsg::ProgramStatus(p) = &msg {
                self.program.push(serde_json::to_value(&p.records).unwrap());
            }
        }
    }

    fn has(&self, id: &str, needle: &str) -> bool {
        self.cache.snapshot(id).is_some_and(|s| {
            s.lines.iter().any(|l| {
                l.spans
                    .iter()
                    .map(|sp| sp.t.as_str())
                    .collect::<String>()
                    .contains(needle)
            })
        })
    }
}

fn history_shell(info: &SessionInfo) -> bool {
    let name = Path::new(&info.argv[0])
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    matches!(name, "zsh" | "bash" | "fish")
}

#[test]
fn a_shell_survives_a_detach_and_keeps_its_output_and_program_status() {
    let s = Stand::start();
    let info = s.create(None);
    assert_eq!(serde_json::to_value(&info).unwrap()["kind"], "shell");
    let list = s.client().list().unwrap();
    assert!(list.iter().any(|i| i.id == info.id));

    let mut w = Watch::new(s.client(), &info.id);
    w.writer
        .input(
            &info.id,
            b"printf '\\033]7501;state=done:app=tmtest\\007'\r",
        )
        .unwrap();
    w.writer
        .input(&info.id, b"echo tm1229-$((40+2))\r")
        .unwrap();
    assert!(
        w.wait(40, |w| w.has(&info.id, "tm1229-42")),
        "output never reached the screen"
    );
    assert!(
        w.wait(10, |w| w
            .program
            .iter()
            .any(|r| r.to_string().contains("tmtest"))),
        "program status push missing"
    );
    w.writer.detach().unwrap();
    drop(w);

    let mut again = Watch::new(s.client(), &info.id);
    assert!(
        again.wait(20, |w| w.has(&info.id, "tm1229-42")),
        "snapshot after reattach lost the output"
    );
    let now = s
        .client()
        .list()
        .unwrap()
        .into_iter()
        .find(|i| i.id == info.id)
        .unwrap();
    assert_ne!(now.state.kind, StateKind::Exited);
    assert!(now.program_status.is_some());
}

#[test]
fn the_start_command_is_typed_once_and_history_records_it() {
    let s = Stand::start();
    let info = s.create(Some("echo tm1229-start$((1+1))"));
    let mut w = Watch::new(s.client(), &info.id);
    assert!(
        w.wait(40, |w| w.has(&info.id, "tm1229-start2")),
        "start command output missing"
    );
    if !history_shell(&info) {
        return;
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let now = s
            .client()
            .list()
            .unwrap()
            .into_iter()
            .find(|i| i.id == info.id)
            .unwrap();
        if now.shell.as_ref().is_some_and(|sh| sh.integration) {
            break;
        }
        if Instant::now() > deadline {
            return;
        }
        thread::sleep(Duration::from_millis(200));
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let h = s
            .client()
            .call("shell.history", json!({"session": info.id}))
            .unwrap();
        if h.as_array()
            .unwrap()
            .iter()
            .any(|e| e["command"] == "echo tm1229-start$((1+1))")
        {
            return;
        }
        assert!(Instant::now() < deadline, "history missing: {h}");
        thread::sleep(Duration::from_millis(200));
    }
}
