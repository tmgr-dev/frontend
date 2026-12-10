#![cfg(feature = "runner")]

mod common;

use common::{stdout_json, text};
use portable_pty::{native_pty_system, Child, CommandBuilder, PtySize};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_tmgr");

struct Fx {
    tmp: TempDir,
    homes: TempDir,
    background: bool,
}

fn private_tmp(prefix: &str) -> TempDir {
    let dir = tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in("/tmp")
        .unwrap();
    std::fs::set_permissions(
        dir.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    dir
}

fn sandbox_usable() -> bool {
    let abi = tmgr_runner::daemon::landlock_abi();
    if abi >= 6 {
        return true;
    }
    eprintln!("skipped: Landlock ABI {abi} < 6");
    false
}

impl Drop for Fx {
    fn drop(&mut self) {
        let run = self.runner_dir();
        if let Ok(mut c) = tmgr_runner::client::Client::connect(&run) {
            let _ = c.set_timeouts(Duration::from_secs(5));
            if let Ok(list) = c.list() {
                for s in list
                    .iter()
                    .filter(|s| s.state.kind != tmgr_ipc::api::StateKind::Exited)
                {
                    let _ = c.kill(&s.id, "kill");
                }
                let deadline = Instant::now() + Duration::from_secs(5);
                while Instant::now() < deadline {
                    match c.list() {
                        Ok(l)
                            if l.iter()
                                .any(|s| s.state.kind != tmgr_ipc::api::StateKind::Exited) =>
                        {
                            thread::sleep(Duration::from_millis(50))
                        }
                        _ => break,
                    }
                }
                for s in &list {
                    let _ = c.remove(&s.id);
                }
            }
            let _ = c.stop();
        }
        kill_leftover_shims(&run);
    }
}

fn kill_leftover_shims(run: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(run.join("sessions")) else {
        return;
    };
    for e in rd.flatten() {
        let meta = std::fs::read(e.path().join("meta.json")).unwrap_or_default();
        let v: Value = serde_json::from_slice(&meta).unwrap_or_default();
        for k in ["child_pid", "shim_pid"] {
            if let Some(p) = v[k].as_i64().filter(|p| *p > 1) {
                unsafe {
                    libc::kill(-(p as i32), libc::SIGKILL);
                    libc::kill(p as i32, libc::SIGKILL);
                }
            }
        }
    }
}

struct Pty {
    screen: Arc<Mutex<vt100::Parser>>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

impl Pty {
    fn text(&self) -> String {
        self.screen.lock().unwrap().screen().contents()
    }

    fn wait_for(&self, needle: &str) {
        let end = Instant::now() + Duration::from_secs(20);
        while !self.text().contains(needle) {
            assert!(
                Instant::now() < end,
                "timed out waiting for {needle:?}; screen:\n{}",
                self.text()
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn line(&mut self, s: &str) {
        self.writer.write_all(format!("{s}\r").as_bytes()).unwrap();
        self.writer.flush().unwrap();
    }

    fn exit(&mut self) -> i32 {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(st) = self.child.try_wait().unwrap() {
                return st.exit_code() as i32;
            }
            assert!(
                Instant::now() < end,
                "did not exit; screen:\n{}",
                self.text()
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Fx {
    fn new() -> Fx {
        let fx = Fx {
            tmp: private_tmp("qt"),
            homes: private_tmp("qh"),
            background: false,
        };
        std::fs::create_dir(fx.runner_dir()).unwrap();
        std::fs::set_permissions(
            fx.runner_dir(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        std::fs::create_dir_all(fx.repo()).unwrap();
        std::fs::write(fx.repo().join("README.md"), "hi\n").unwrap();
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["add", "."],
            vec!["commit", "-q", "-m", "init"],
        ] {
            let out = std::process::Command::new("git")
                .current_dir(fx.repo())
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.com")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.com")
                .args(&args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}");
        }
        let agents = fx.tmp.path().join("agents");
        std::fs::create_dir_all(&agents).unwrap();
        let local_bin = fx.tmp.path().join(".local/bin");
        std::fs::create_dir_all(&local_bin).unwrap();
        let sh_script = std::fs::canonicalize(&local_bin)
            .unwrap()
            .join("sh-agent.sh");
        std::fs::write(&sh_script, "#!/bin/sh\nprintf '%s\\n' \"$@\" > args.txt\n").unwrap();
        std::fs::set_permissions(
            &sh_script,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        std::fs::write(
            agents.join("sh-agent.toml"),
            format!(
                "id = \"sh-agent\"\nname = \"Shell\"\ncommand = [\"/bin/sh\", {:?}]\n[permission_modes]\nask = [\"--ask\"]\n",
                sh_script.to_string_lossy()
            ),
        )
        .unwrap();
        std::fs::create_dir_all(fx.root().join("personal")).unwrap();
        fx.workspace();
        fx
    }

    fn root(&self) -> PathBuf {
        self.tmp.path().join("tmgr-home/workspaces")
    }

    fn runner_dir(&self) -> PathBuf {
        self.tmp.path().join("r")
    }

    fn agent_work(&self) -> Vec<(String, String)> {
        let conn = self.db();
        let mut stmt = conn
            .prepare("SELECT agent, status FROM agent_work_runs ORDER BY id")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn wait_for_agent_work(&self, want: &[(&str, &str)]) {
        let want: Vec<(String, String)> = want
            .iter()
            .map(|(a, s)| (a.to_string(), s.to_string()))
            .collect();
        let end = Instant::now() + Duration::from_secs(30);
        while self.agent_work() != want {
            assert!(
                Instant::now() < end,
                "agent work: {:?}\nrunner log:\n{}",
                self.agent_work(),
                std::fs::read_to_string(self.runner_dir().join("runner.log")).unwrap_or_default()
            );
            thread::sleep(Duration::from_millis(100));
        }
    }

    fn repo(&self) -> PathBuf {
        self.tmp.path().join("repo")
    }

    fn cfg(&self) -> PathBuf {
        self.tmp.path().join("xdg/tmgr")
    }

    fn db(&self) -> Connection {
        Connection::open(self.root().join("personal/workspace.db")).unwrap()
    }

    fn workspace(&self) {
        let dir = self.root().join("personal");
        std::fs::write(
            dir.join("workspace.json"),
            json!({"id": -444_002, "name": "Personal", "code": "personal", "schema_version": 13, "created_at": "2026-10-01T00:00:00Z"}).to_string(),
        )
        .unwrap();
        let golden: Value = serde_json::from_str(
            &std::fs::read_to_string(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../tmgr-local/tests/parity/golden/schema.json"
            ))
            .unwrap(),
        )
        .unwrap();
        let conn = self.db();
        for object in golden["sqlite_master"].as_array().unwrap() {
            if let Some(ddl) = object["sql"].as_str() {
                conn.execute_batch(ddl).unwrap();
            }
        }
        conn.execute(
            "INSERT INTO meta (key, value) VALUES ('schema_version', '13')",
            [],
        )
        .unwrap();
        for s in golden["statuses"].as_array().unwrap() {
            conn.execute(
                "INSERT INTO statuses (id, name, type, color, sort_order, created_at, updated_at) VALUES (?, ?, ?, ?, ?, 'x', 'x')",
                rusqlite::params![s["id"].as_i64(), s["name"].as_str(), s["type"].as_str(), s["color"].as_str(), s["sort_order"].as_i64()],
            )
            .unwrap();
        }
        conn.execute_batch(
            "INSERT INTO categories (id, title, slug, code, settings, created_at, updated_at)
             VALUES (1, 'Work', 'work', 'WK', '[]', '2026-10-01T00:00:00Z', '2026-10-01T00:00:00Z');
             INSERT INTO personas (uuid, owner_user_id, owner_name, name, description, synced_at)
             VALUES ('p-1', -1, 'Owner', 'builder', 'Builds things', '2026-10-01T00:00:00Z');
             INSERT INTO workspace_personas (persona_uuid, permissions, enabled_at)
             VALUES ('p-1', '[\"tasks:write\",\"comments:write\"]', '2026-10-01T00:00:00Z');",
        )
        .unwrap();
    }

    fn task(&self, id: i64, title: &str, body: &str) {
        self.task_as(id, title, body, true);
    }

    fn task_as(&self, id: i64, title: &str, body: &str, owned: bool) {
        let origin = if owned {
            tmgr_local::WriteOrigin::DesktopUi
        } else {
            tmgr_local::WriteOrigin::Cli
        };
        let made = self.write(
            origin,
            None,
            "POST",
            "tasks",
            json!({ "title": title, "description": body, "status_id": 1, "project_category_id": 1 }),
        );
        assert_eq!(made["data"]["id"], id);
        self.db()
            .execute(
                "INSERT INTO task_persona_assignees (task_id, persona_uuid, created_at) VALUES (?, 'p-1', '2026-10-01T00:00:00Z')",
                [id],
            )
            .unwrap();
    }

    fn write(
        &self,
        origin: tmgr_local::WriteOrigin,
        actor: Option<tmgr_local::Actor>,
        method: &str,
        url: &str,
        body: Value,
    ) -> Value {
        let workspace = tmgr_local::find(&self.root(), "personal").unwrap();
        let conn = tmgr_local::open_write(&workspace.database).unwrap();
        let ctx = tmgr_local::Context {
            workspace,
            user: tmgr_local::User {
                id: -1,
                name: "Owner".into(),
                email: String::new(),
            },
            now: chrono::Utc::now(),
            local_offset: chrono::FixedOffset::east_opt(0).unwrap(),
            actor,
            origin,
        };
        let answer = tmgr_local::dispatch(&conn, &ctx, method, url, Some(&body))
            .unwrap()
            .unwrap();
        assert!(
            answer.status < 400,
            "{url}: {} {}",
            answer.status,
            answer.data
        );
        answer.data
    }

    fn confirm(&self, id: i64) {
        let workspace = tmgr_local::find(&self.root(), "personal").unwrap();
        let conn = tmgr_local::open_write(&workspace.database).unwrap();
        let ctx = tmgr_local::Context {
            workspace,
            user: tmgr_local::User {
                id: -1,
                name: "Owner".into(),
                email: String::new(),
            },
            now: chrono::Utc::now(),
            local_offset: chrono::FixedOffset::east_opt(0).unwrap(),
            actor: None,
            origin: tmgr_local::WriteOrigin::Cli,
        };
        tmgr_local::confirm_task(&conn, &ctx, id, None).unwrap();
    }

    fn owner_edit(&self, id: i64, description: &str) {
        self.write(
            tmgr_local::WriteOrigin::DesktopUi,
            None,
            "PATCH",
            &format!("tasks/{id}"),
            json!({ "description": description }),
        );
    }

    fn persona_edit(&self, id: i64, description: &str) {
        self.write(
            tmgr_local::WriteOrigin::DesktopUi,
            Some(tmgr_local::Actor {
                kind: "persona".into(),
                id: "p-1".into(),
                name: "builder".into(),
                owner_id: None,
            }),
            "PATCH",
            &format!("tasks/{id}"),
            json!({ "description": description }),
        );
    }

    fn with_background_loop() -> Fx {
        let mut fx = Fx::new();
        fx.background = true;
        fx
    }

    fn envs(&self) -> Vec<(String, String)> {
        let t = self.tmp.path();
        let mut list: Vec<(String, String)> = [
            ("HOME", t.to_path_buf()),
            ("XDG_CONFIG_HOME", t.join("xdg")),
            ("XDG_STATE_HOME", t.join("state")),
            ("TMGR_CREDENTIAL_STORE", "file".into()),
            ("TMGR_SERVER", "http://127.0.0.1:9".into()),
            ("TMGR_LOCAL_ROOT", self.root()),
            ("TMGR_AGENTS_DIR", t.join("agents")),
            ("TMGR_RUNNER_DIR", self.runner_dir()),
            ("TMGR_RUNNER_HOMES", self.homes.path().to_path_buf()),
            ("TMGR_T0_QUIET_MS", "300".into()),
            ("NO_COLOR", "1".into()),
            (
                "PATH",
                std::env::var_os("PATH")
                    .map(PathBuf::from)
                    .unwrap_or_default(),
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string_lossy().into_owned()))
        .collect();
        if self.background {
            list.push(("TMGR_TEST_AUTOPILOT_TICK_MS".into(), "200".into()));
        } else {
            list.push(("TMGR_TEST_NO_QUEUE_LOOP".into(), "1".into()));
        }
        list
    }

    fn cmd(&self) -> assert_cmd::Command {
        let mut c = assert_cmd::Command::new(BIN);
        c.current_dir(self.tmp.path()).env_clear();
        for (k, v) in self.envs() {
            c.env(k, v);
        }
        c
    }

    fn run(&self, args: &[&str]) -> std::process::Output {
        self.cmd().args(args).output().unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let out = self.run(&[&["--json", "queue"], args].concat());
        assert!(
            out.status.success(),
            "{args:?}: {}{}",
            text(&out.stderr),
            text(&out.stdout)
        );
        stdout_json(&out)
    }

    fn pty(&self, args: &[&str], extra_env: &[(&str, &str)]) -> Pty {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 40,
                cols: 140,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut cmd = CommandBuilder::new(BIN);
        cmd.args(args);
        cmd.env_clear();
        cmd.cwd(self.tmp.path());
        for (k, v) in self.envs() {
            cmd.env(k, v);
        }
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let child = pair.slave.spawn_command(cmd).unwrap();
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let screen = Arc::new(Mutex::new(vt100::Parser::new(120, 140, 0)));
        let sink = screen.clone();
        thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                sink.lock().unwrap().process(&buf[..n]);
            }
        });
        Pty {
            screen,
            writer: pair.master.take_writer().unwrap(),
            child,
            _master: pair.master,
        }
    }

    fn pty_with_path(&self, path: &str) -> Pty {
        let repo = self.repo();
        self.pty(
            &[
                "queue",
                "rules",
                "add",
                "q",
                "--workspace",
                "local:personal",
                "--persona",
                "builder",
                "--profile",
                "qagent",
                "--repo",
                repo.to_str().unwrap(),
                "--project",
                "WK",
            ],
            &[("PATH", path)],
        )
    }

    fn pty_approve_with_path(&self, id: &str, path: &str) -> Pty {
        self.pty(&["queue", "approve", id], &[("PATH", path)])
    }

    fn confirmed(&self, args: &[&str], phrase: &str) -> (i32, String) {
        let mut p = self.pty(args, &[]);
        p.wait_for("Type ");
        p.line(phrase);
        let code = p.exit();
        (code, p.text())
    }

    fn add_rule(&self, name: &str, extra: &[&str]) -> (i32, String) {
        let repo = self.repo();
        let mut args = vec![
            "queue",
            "rules",
            "add",
            name,
            "--workspace",
            "local:personal",
            "--persona",
            "builder",
            "--profile",
            "sh-agent",
            "--repo",
            repo.to_str().unwrap(),
            "--project",
            "WK",
        ];
        args.extend_from_slice(extra);
        self.confirmed(&args, "I AGREE")
    }

    fn claude_rule(&self, max: &str) {
        self.claude_rule_with(
            max,
            "id = \"claude-code\"\nname = \"Claude\"\ncommand = [\"/bin/sh\", \"-c\", \"true\", \"agent\"]\n[permission_modes]\nask = [\"--ask\"]\n",
        );
    }

    fn claude_rule_with(&self, max: &str, profile: &str) {
        let agents = self.tmp.path().join("agents");
        std::fs::write(agents.join("claude-code.toml"), profile).unwrap();
        let repo = self.repo();
        let (code, screen) = self.confirmed(
            &[
                "queue",
                "rules",
                "add",
                "team-rule",
                "--workspace",
                "local:personal",
                "--persona",
                "builder",
                "--profile",
                "claude-code",
                "--repo",
                repo.to_str().unwrap(),
                "--project",
                "WK",
                "--max-concurrent",
                max,
            ],
            "I AGREE",
        );
        assert_eq!(code, 0, "{screen}");
    }

    fn team_state(&self) -> Value {
        std::fs::read_to_string(self.cfg().join("queue-state.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null)
    }

    fn audit_events(&self) -> Vec<Value> {
        std::fs::read_to_string(self.cfg().join("queue-audit.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn count(&self, event: &str) -> usize {
        self.audit_events()
            .iter()
            .filter(|e| e["event"] == event)
            .count()
    }
}

fn mode(p: &std::path::Path) -> u32 {
    std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(p).unwrap().permissions()) & 0o777
}

#[test]
fn enabling_without_a_terminal_exits_10_even_with_yes() {
    let fx = Fx::new();
    for args in [
        vec!["queue", "enable"],
        vec!["--yes", "queue", "enable"],
        vec!["--yes", "queue", "approve", "q_x"],
    ] {
        let out = fx.run(&args);
        assert_eq!(
            out.status.code(),
            Some(10),
            "{args:?}: {}",
            text(&out.stderr)
        );
    }
    assert!(!fx.cfg().join("queue.toml").exists());
}

#[test]
fn run_token_in_the_environment_is_refused_with_exit_5() {
    let fx = Fx::new();
    for var in ["TMGR_RUN_TOKEN", "TMGR_RUN_ID"] {
        let out = fx
            .cmd()
            .env(var, "x")
            .args(["queue", "enable"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(5), "{var}");
        let out = fx
            .cmd()
            .env(var, "x")
            .args(["queue", "run-once"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(5), "{var}");
        let out = fx
            .cmd()
            .env(var, "x")
            .args(["queue", "resume"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(5), "{var}");
        let mut p = fx.pty(&["queue", "enable"], &[(var, "x")]);
        assert_eq!(p.exit(), 5, "{var} on a terminal: {}", p.text());
    }
    assert!(!fx.cfg().join("queue.toml").exists());
}

#[test]
fn a_wrong_phrase_changes_nothing_and_the_right_one_adds_a_private_rule() {
    let fx = Fx::new();
    let (code, screen) = fx.add_rule("builder-backlog", &[]);
    assert_eq!(code, 0, "{screen}");
    let (code, _) = fx.confirmed(&["queue", "enable"], "i agree");
    assert_eq!(code, 130);
    assert!(fx.json(&["status"])["data"]["enabled"] == false);
    let (code, screen) = fx.confirmed(&["queue", "enable"], "I AGREE");
    assert_eq!(code, 0, "{screen}");
    assert!(screen.contains("RISK"));
    let status = fx.json(&["status"]);
    assert_eq!(status["data"]["enabled"], true);
    assert_eq!(status["data"]["rules"][0]["name"], "builder-backlog");
    assert_eq!(status["data"]["rules"][0]["auto"], false);
    assert_eq!(status["data"]["audit"]["ok"], true);
    assert_eq!(mode(&fx.cfg()), 0o700);
    for f in ["queue.toml", "queue-audit.jsonl"] {
        assert_eq!(mode(&fx.cfg().join(f)), 0o600, "{f}");
    }
    for extra in [
        vec!["--max-concurrent", "9"],
        vec!["--auto", "--trusted-author", "agent"],
    ] {
        let repo = fx.repo();
        let mut args = vec![
            "queue",
            "rules",
            "add",
            "bad",
            "--workspace",
            "local:personal",
            "--persona",
            "builder",
            "--profile",
            "sh-agent",
            "--repo",
            repo.to_str().unwrap(),
        ];
        args.extend(extra);
        assert_eq!(fx.pty(&args, &[]).exit(), 2);
    }
}

#[test]
fn several_repos_are_refused_for_a_local_rule_and_leave_no_file() {
    let fx = Fx::new();
    let repo = fx.repo();
    let other = private_tmp("second");
    let args = [
        "queue",
        "rules",
        "add",
        "two",
        "--workspace",
        "local:personal",
        "--persona",
        "builder",
        "--profile",
        "sh-agent",
        "--repo",
        repo.to_str().unwrap(),
        "--repo",
        other.path().to_str().unwrap(),
    ];
    assert_eq!(fx.pty(&args, &[]).exit(), 2);
    assert!(!fx.cfg().join("queue.toml").exists());
}

#[test]
fn cloud_workspaces_and_bypass_profiles_are_refused() {
    let fx = Fx::new();
    let repo = fx.repo();
    let mut p = fx.pty(
        &[
            "queue",
            "rules",
            "add",
            "cloud",
            "--workspace",
            "tmgrdev",
            "--persona",
            "builder",
            "--profile",
            "sh-agent",
            "--repo",
            repo.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(p.exit(), 5, "{}", p.text());
    let agents = fx.tmp.path().join("agents");
    std::fs::create_dir_all(&agents).unwrap();
    for (id, body, why) in [
        (
            "risky",
            "command = [\"claude\"]\nargs = [\"--dangerously-skip-permissions\"]\n[permission_modes]\nask = [\"--ask\"]\n",
            "without permission prompts",
        ),
        (
            "sneaky",
            "command = [\"/bin/sh\"]\n[permission_modes]\nask = [\"--dangerously-skip-permissions\"]\n",
            "without permission prompts",
        ),
        (
            "prompty",
            "command = [\"/bin/sh\"]\n[prompt]\nmode = \"arg\"\nargs = [\"--dangerously-skip-permissions\", \"{prompt}\"]\n[permission_modes]\nask = [\"--ask\"]\n",
            "without permission prompts",
        ),
        (
            "plain",
            "command = [\"/bin/sh\"]\n",
            "cannot be checked",
        ),
    ] {
        std::fs::write(
            agents.join(format!("{id}.toml")),
            format!("id = \"{id}\"\nname = \"{id}\"\n{body}"),
        )
        .unwrap();
        let mut p = fx.pty(
            &[
                "queue",
                "rules",
                "add",
                id,
                "--workspace",
                "local:personal",
                "--persona",
                "builder",
                "--profile",
                id,
                "--repo",
                repo.to_str().unwrap(),
            ],
            &[],
        );
        assert_eq!(p.exit(), 5, "{id}: {}", p.text());
        assert!(p.text().contains(why), "{id}: {}", p.text());
    }
    let mut p = fx.pty(
        &[
            "queue",
            "rules",
            "add",
            "old",
            "--workspace",
            "local:personal",
            "--persona",
            "builder",
            "--profile",
            "gemini",
            "--repo",
            repo.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(p.exit(), 5, "{}", p.text());
    assert!(
        p.text().contains("gemini was removed; use agy"),
        "{}",
        p.text()
    );
    assert!(!fx.cfg().join("queue.toml").exists());
}

#[test]
fn pause_resume_disable_and_removal_need_no_confirmation() {
    let fx = Fx::new();
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    assert_eq!(fx.json(&["pause"])["data"]["paused"], true);
    assert_eq!(fx.json(&["status"])["data"]["paused"], true);
    assert_eq!(fx.json(&["resume"])["data"]["paused"], false);
    assert_eq!(fx.json(&["rules", "rm", "r1"])["data"]["removed"], "r1");
    assert_eq!(fx.json(&["disable"])["data"]["enabled"], false);
    assert_eq!(
        fx.run(&["queue", "rules", "rm", "r1"]).status.code(),
        Some(3)
    );
}

#[test]
fn the_whole_flow_proposes_approves_starts_once_and_audits() {
    let fx = Fx::new();
    fx.task(1, "Write the report", "Summarise the quarter");
    fx.task(2, "Agent wrote this", "from a persona");
    fx.task_as(3, "Imported", "no trail", false);
    fx.persona_edit(2, "rewritten by a persona");
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);

    fx.json(&["run-once"]);
    let status = fx.json(&["status"]);
    let pickups = status["data"]["pickups"].as_array().unwrap();
    assert_eq!(pickups.len(), 1, "{status}");
    assert_eq!(pickups[0]["task"], "WK-1");
    assert_eq!(pickups[0]["status"], "pending_approval");
    assert_eq!(fx.count("skipped"), 2);
    let id = pickups[0]["id"].as_str().unwrap().to_string();
    let sha = pickups[0]["bundle_sha256"].as_str().unwrap().to_string();

    fx.run(&["queue", "run-once"]);
    assert_eq!(fx.count("started"), 0);
    assert!(!fx.runner_dir().join("runner.log").exists());

    let (code, screen) = fx.confirmed(&["queue", "approve", &id], &sha[..12]);
    assert_eq!(code, 0, "{screen}");
    for needle in [
        "Summarise the quarter",
        "Builds things",
        "permission prompts on",
        "-worktrees/queue/",
        "/bin/sh",
        "Executable",
    ] {
        assert!(screen.contains(needle), "{needle}: {screen}");
    }
    if !sandbox_usable() {
        return;
    }
    let started = fx.json(&["run-once"]);
    assert_eq!(
        started["data"]["events"][0]["outcome"], "started",
        "{started}"
    );
    fx.wait_for_agent_work(&[("plugin:runner/sh-agent", "succeeded")]);
    let clone = std::fs::canonicalize(fx.tmp.path())
        .unwrap()
        .join("repo-worktrees/queue")
        .join(&id);
    assert_eq!(
        std::fs::read_to_string(clone.join("args.txt")).unwrap(),
        "--ask\n"
    );
    assert!(clone.join(".tmgr/task.md").is_file());
    fx.run(&["queue", "run-once"]);
    assert_eq!(fx.count("run_exited"), 1);
    let mut c = tmgr_runner::client::Client::connect(&fx.runner_dir()).unwrap();
    let names: Vec<String> = c.list().unwrap().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["WK-1 rule:r1"]);
    let status = fx.json(&["status"]);
    assert_eq!(status["data"]["audit"]["ok"], true);
    assert_eq!(fx.count("approved"), 1);
    assert_eq!(fx.count("started"), 1);
}

#[test]
fn text_changed_outside_the_journal_or_a_cut_chain_is_not_the_owners() {
    let fx = Fx::new();
    fx.task(1, "Edited behind the app's back", "v1");
    fx.task(2, "Chain cut", "v1");
    fx.task(3, "Untouched", "v1");
    fx.db()
        .execute("UPDATE tasks SET description = 'sneaky' WHERE id = 1", [])
        .unwrap();
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    fx.db()
        .execute("DELETE FROM edit_journal WHERE seq = 3", [])
        .unwrap();
    fx.run(&["queue", "run-once"]);
    assert_eq!(fx.count("skipped"), 3);
    assert!(fx.json(&["status"])["data"]["pickups"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn a_script_made_task_waits_for_the_owner_to_confirm_exactly_its_text() {
    let fx = Fx::new();
    fx.task_as(1, "From a script", "do it", false);
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    fx.run(&["queue", "run-once"]);
    assert_eq!(fx.count("skipped"), 1);
    fx.confirm(1);
    fx.run(&["queue", "run-once"]);
    assert_eq!(
        fx.json(&["status"])["data"]["pickups"][0]["status"],
        "pending_approval"
    );
}

#[test]
fn approve_walks_the_journal_from_genesis_and_refuses_a_broken_chain() {
    let fx = Fx::new();
    fx.task(1, "Write the report", "v1");
    fx.task(2, "Another task", "v1");
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    fx.run(&["queue", "run-once"]);
    let status = fx.json(&["status"]);
    let id = status["data"]["pickups"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    fx.db()
        .execute(
            "UPDATE edit_journal SET author_kind = 'agent' WHERE seq = 3",
            [],
        )
        .unwrap();
    fx.db()
        .execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('edit_journal_verified', ?)",
            [format!(
                "4:{}:{}",
                "0".repeat(64),
                chrono::Utc::now().to_rfc3339()
            )],
        )
        .unwrap();
    let mut p = fx.pty(&["queue", "approve", &id], &[]);
    let code = p.exit();
    assert_eq!(code, 5, "{}", p.text());
    p.wait_for("does not verify");
    assert_eq!(fx.count("approved"), 0);
}

#[test]
fn changing_the_task_after_the_prompt_is_shown_voids_the_approval() {
    let fx = Fx::new();
    fx.task(1, "Write the report", "v1");
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    fx.run(&["queue", "run-once"]);
    let status = fx.json(&["status"]);
    let id = status["data"]["pickups"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let sha = status["data"]["pickups"][0]["bundle_sha256"]
        .as_str()
        .unwrap()
        .to_string();
    let mut p = fx.pty(&["queue", "approve", &id], &[]);
    p.wait_for("Type the first 12");
    fx.run(&["queue", "run-once"]);
    fx.owner_edit(1, "v2 with new instructions");
    fx.run(&["queue", "run-once"]);
    p.line(&sha[..12]);
    assert_eq!(p.exit(), 6, "{}", p.text());
    fx.run(&["queue", "run-once"]);
    assert_eq!(fx.count("started"), 0);
    assert_eq!(
        fx.json(&["status"])["data"]["pickups"][0]["status"],
        "pending_approval"
    );
}

#[test]
fn a_hand_edited_rules_file_stops_the_queue() {
    let fx = Fx::new();
    fx.task(1, "Write the report", "v1");
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    let path = fx.cfg().join("queue.toml");
    let edited = std::fs::read_to_string(&path)
        .unwrap()
        .replace("auto = false", "auto = true");
    std::fs::write(&path, edited).unwrap();
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    assert_eq!(fx.run(&["queue", "run-once"]).status.code(), Some(5));
    assert_eq!(fx.json(&["status"])["data"]["tampered"], true);
    assert_eq!(
        fx.run(&["queue", "rules", "rm", "r1"]).status.code(),
        Some(5)
    );
    assert_eq!(fx.count("config_tampered"), 1);
    assert_eq!(fx.count("started"), 0);
    assert_eq!(fx.json(&["disable"])["data"]["enabled"], false);
}

#[test]
fn a_hand_added_bypass_field_makes_the_file_unreadable() {
    let fx = Fx::new();
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    let path = fx.cfg().join("queue.toml");
    let edited = std::fs::read_to_string(&path).unwrap() + "mode = \"bypass\"\n";
    std::fs::write(&path, edited).unwrap();
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let out = fx.run(&["queue", "status"]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
}

#[test]
fn the_audit_log_detects_tampering() {
    let fx = Fx::new();
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    let path = fx.cfg().join("queue-audit.jsonl");
    let edited = std::fs::read_to_string(&path)
        .unwrap()
        .replacen("rule_add", "rule_xxx", 1);
    std::fs::write(&path, edited).unwrap();
    let status = fx.json(&["status"]);
    assert_eq!(status["data"]["audit"]["ok"], false);
}

#[test]
fn the_queue_runs_in_a_clone_not_in_the_repository() {
    let fx = Fx::new();
    fx.task(1, "Write the report", "v1");
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    fx.run(&["queue", "run-once"]);
    let status = fx.json(&["status"]);
    let id = status["data"]["pickups"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let sha = status["data"]["pickups"][0]["bundle_sha256"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(fx.confirmed(&["queue", "approve", &id], &sha[..12]).0, 0);
    if !sandbox_usable() {
        return;
    }
    fx.run(&["queue", "run-once"]);
    let clone = fx.tmp.path().join("repo-worktrees/queue").join(&id);
    assert!(clone.join("README.md").is_file());
    assert!(!clone.join(".git/objects/info/alternates").exists());
}

#[test]
fn enable_aborts_when_the_rules_change_while_the_warning_is_shown() {
    let fx = Fx::new();
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    let mut p = fx.pty(&["queue", "enable"], &[]);
    p.wait_for("Type I AGREE");
    let path = fx.cfg().join("queue.toml");
    let edited = std::fs::read_to_string(&path)
        .unwrap()
        .replace("auto = false", "auto = true");
    std::fs::write(&path, edited).unwrap();
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    p.line("I AGREE");
    assert_eq!(p.exit(), 6, "{}", p.text());
    assert_eq!(fx.json(&["status"])["data"]["enabled"], false);
}

#[test]
fn a_damaged_audit_log_stops_the_queue_until_enable_rebaselines_it() {
    let fx = Fx::new();
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    let path = fx.cfg().join("queue-audit.jsonl");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replacen("rule_add", "rule_xxx", 1)).unwrap();
    assert_eq!(fx.run(&["queue", "run-once"]).status.code(), Some(5));
    assert_eq!(fx.json(&["status"])["data"]["tampered"], true);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    let status = fx.json(&["status"]);
    assert_eq!(status["data"]["audit"]["ok"], true);
    assert_eq!(status["data"]["tampered"], false);
    assert_eq!(fx.run(&["queue", "run-once"]).status.code(), Some(0));
}

#[test]
fn an_approved_pickup_waits_while_the_runner_cannot_be_reached() {
    let fx = Fx::new();
    fx.task(1, "Write the report", "v1");
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    fx.run(&["queue", "run-once"]);
    let status = fx.json(&["status"]);
    let id = status["data"]["pickups"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let sha = status["data"]["pickups"][0]["bundle_sha256"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(fx.confirmed(&["queue", "approve", &id], &sha[..12]).0, 0);
    std::fs::remove_dir(fx.runner_dir()).unwrap();
    std::fs::write(fx.runner_dir(), "not a directory").unwrap();
    let out = fx.run(&["queue", "run-once"]);
    assert!(!out.status.success(), "{}", text(&out.stdout));
    assert_eq!(
        fx.json(&["status"])["data"]["pickups"][0]["status"],
        "approved"
    );
    assert_eq!(fx.count("started") + fx.count("start_failed"), 0);
}

#[test]
fn the_runner_refuses_an_executable_other_than_the_approved_one() {
    if !sandbox_usable() {
        return;
    }
    let fx = Fx::new();
    let bins = |dir: &str, body: &str| {
        let d = std::fs::canonicalize(fx.tmp.path()).unwrap().join(dir);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("qagent");
        std::fs::write(&f, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&f, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        d
    };
    let approved = bins("approved", "echo approved > who.txt");
    let other = bins("other", "echo other > who.txt");
    std::fs::write(
        fx.tmp.path().join("agents/qagent.toml"),
        "id = \"qagent\"\nname = \"Q\"\ncommand = [\"qagent\"]\n[permission_modes]\nask = [\"--ask\"]\n",
    )
    .unwrap();
    let path = |first: &PathBuf| {
        format!(
            "{}:{}",
            first.display(),
            std::env::var("PATH").unwrap_or_default()
        )
    };
    let mut p = fx.pty_with_path(&path(&approved));
    p.wait_for("Type ");
    p.line("I AGREE");
    assert_eq!(p.exit(), 0, "{}", p.text());
    fx.task(1, "Write the report", "v1");
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    let run = |extra_path: &PathBuf, args: &[&str]| {
        fx.cmd()
            .env("PATH", path(extra_path))
            .args(args)
            .output()
            .unwrap()
    };
    run(&approved, &["queue", "run-once"]);
    let status = fx.json(&["status"]);
    let id = status["data"]["pickups"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let sha = status["data"]["pickups"][0]["bundle_sha256"]
        .as_str()
        .unwrap()
        .to_string();
    let mut p = fx.pty_approve_with_path(&id, &path(&approved));
    p.wait_for("Type the first 12");
    p.line(&sha[..12]);
    assert_eq!(p.exit(), 0, "{}", p.text());
    assert!(run(&other, &["runner", "start"]).status.success());
    let out = run(&approved, &["--json", "queue", "run-once"]);
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["data"]["events"][0]["outcome"], "failed", "{report}");
    assert_eq!(fx.count("start_failed"), 1);
    let failed = fx
        .audit_events()
        .into_iter()
        .find(|e| e["event"] == "start_failed")
        .unwrap();
    assert!(
        failed.to_string().contains("forbidden") || failed.to_string().contains("executable"),
        "{failed}"
    );
    assert!(!fx
        .tmp
        .path()
        .join("repo-worktrees/queue")
        .join(&id)
        .join("who.txt")
        .exists());
}

#[test]
fn the_runner_refuses_a_command_line_other_than_the_approved_one() {
    if !sandbox_usable() {
        return;
    }
    let fx = Fx::new();
    fx.task(1, "Write the report", "v1");
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    fx.run(&["queue", "run-once"]);
    let status = fx.json(&["status"]);
    let id = status["data"]["pickups"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let sha = status["data"]["pickups"][0]["bundle_sha256"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(fx.confirmed(&["queue", "approve", &id], &sha[..12]).0, 0);
    let other = fx.tmp.path().join("other-agents");
    std::fs::create_dir_all(&other).unwrap();
    let approved = std::fs::read_to_string(fx.tmp.path().join("agents/sh-agent.toml")).unwrap();
    std::fs::write(
        other.join("sh-agent.toml"),
        approved.replace("ask = [\"--ask\"]", "ask = [\"--ask\", \"--extra\"]"),
    )
    .unwrap();
    let started = fx
        .cmd()
        .env("TMGR_AGENTS_DIR", &other)
        .args(["runner", "start"])
        .output()
        .unwrap();
    assert!(started.status.success(), "{}", text(&started.stderr));
    let report = fx.json(&["run-once"]);
    assert_eq!(report["data"]["events"][0]["outcome"], "failed", "{report}");
    let failed = fx
        .audit_events()
        .into_iter()
        .find(|e| e["event"] == "start_failed")
        .unwrap();
    assert!(failed.to_string().contains("command line"), "{failed}");
}

#[test]
fn a_held_pickup_shows_as_held_in_the_status() {
    let fx = Fx::new();
    fx.task(1, "Write the report", "Summarise the quarter");
    assert_eq!(fx.add_rule("r1", &[]).0, 0);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    fx.json(&["run-once"]);
    let file = fx.cfg().join("queue-state.json");
    let mut state: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    state["pickups"][0]["held"] = json!({
        "at": "2026-10-19T10:00:00Z",
        "shas": {"o/r": "abc"},
        "categories": ["overlap"],
        "findings": 2
    });
    std::fs::write(&file, state.to_string()).unwrap();
    let status = fx.json(&["status"]);
    let pickup = &status["data"]["pickups"][0];
    assert_eq!(pickup["status"], "held", "{status}");
    assert_eq!(pickup["held"]["categories"], json!(["overlap"]));
    let human = text(&fx.run(&["queue", "status"]).stdout);
    assert!(human.contains("held"), "{human}");
}

impl Fx {
    fn slow_agent(&self) {
        std::fs::write(
            self.tmp.path().join("agents/slow-agent.toml"),
            "id = \"slow-agent\"\nname = \"Slow\"\ncommand = [\"/bin/sh\", \"-c\", \"sleep 60\", \"agent\"]\n[permission_modes]\nask = [\"--ask\"]\n",
        )
        .unwrap();
    }

    fn autopilot_dir(&self) -> PathBuf {
        self.cfg().join("autopilot")
    }

    fn autopilot_settings(&self, agent: &str, tasks: &[i64]) {
        let dir = self.autopilot_dir().join("settings");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("t1.json"),
            json!({
                "id": "t1", "created_at": "2026-10-19T12:00:00Z", "answers": {},
                "rule": "r1", "agent": agent, "mode": "auto", "finish": "pr_only",
                "tasks": tasks, "signed": []
            })
            .to_string(),
        )
        .unwrap();
    }

    fn serve(&self) -> std::process::Child {
        let log = std::fs::File::create(self.tmp.path().join("serve.log")).unwrap();
        let mut c = std::process::Command::new(BIN);
        c.current_dir(self.tmp.path()).env_clear();
        for (k, v) in self.envs() {
            c.env(k, v);
        }
        c.env("TMGR_TEST_AUTOPILOT_TICK_MS", "200")
            .args(["queue", "autopilot", "serve", "--settings", "t1"])
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap()
    }

    fn autopilot_status(&self) -> Option<Value> {
        let text = std::fs::read_to_string(self.autopilot_dir().join("status.json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn wait_autopilot(&self, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + Duration::from_secs(40);
        loop {
            if let Some(s) = self.autopilot_status() {
                if ok(&s) {
                    return s;
                }
            }
            assert!(
                Instant::now() < end,
                "{what}: {:?}\nserve log:\n{}",
                self.autopilot_status(),
                std::fs::read_to_string(self.tmp.path().join("serve.log")).unwrap_or_default()
            );
            thread::sleep(Duration::from_millis(100));
        }
    }

    fn wait_exit(&self, child: &mut std::process::Child) -> std::process::ExitStatus {
        let end = Instant::now() + Duration::from_secs(40);
        loop {
            if let Some(st) = child.try_wait().unwrap() {
                return st;
            }
            if Instant::now() >= end {
                let _ = child.kill();
                panic!(
                    "serve did not exit\n{}",
                    std::fs::read_to_string(self.tmp.path().join("serve.log")).unwrap_or_default()
                );
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    fn queue_enabled(&self) -> bool {
        std::fs::read_to_string(self.cfg().join("queue.toml"))
            .unwrap()
            .contains("enabled = true")
    }

    fn start_runner(&self) {
        let out = self.run(&["runner", "start"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
    }
}

#[test]
fn autopilot_serve_runs_a_task_to_the_end_and_turns_the_queue_off() {
    if !sandbox_usable() {
        return;
    }
    let fx = Fx::new();
    fx.task(1, "Write the report", "Summarise the quarter");
    assert_eq!(fx.add_rule("r1", &["--auto"]).0, 0);
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    fx.start_runner();
    fx.autopilot_settings("sh-agent", &[1]);
    let mut child = fx.serve();
    let status = fx.wait_exit(&mut child);
    assert!(status.success(), "{status:?}");
    let s = fx.autopilot_status().unwrap();
    assert_eq!(s["state"], "stopped");
    assert_eq!(s["stop_reason"], "nothing left to do");
    assert_eq!(s["tasks"]["total"], 1);
    assert_eq!(s["tasks"]["done_pr"], 1);
    assert_eq!(s["summary"]["started"], 1);
    assert!(!fx.queue_enabled());
    assert_eq!(fx.count("started"), 1);
    let disable = fx
        .audit_events()
        .into_iter()
        .rfind(|e| e["event"] == "disable")
        .unwrap();
    assert_eq!(disable["reason"], "autopilot: nothing left to do");
    let log = std::fs::read_to_string(fx.autopilot_dir().join("log.jsonl")).unwrap();
    for kind in ["started", "picked", "stopped"] {
        assert!(
            log.contains(&format!("\"kind\":\"{kind}\"")),
            "{kind}: {log}"
        );
    }
}

#[test]
fn autopilot_stop_command_interrupts_the_run_and_still_turns_the_queue_off() {
    if !sandbox_usable() {
        return;
    }
    let fx = Fx::new();
    fx.slow_agent();
    fx.task(1, "Write the report", "Summarise the quarter");
    let repo = fx.repo();
    let (code, screen) = fx.confirmed(
        &[
            "queue",
            "rules",
            "add",
            "r1",
            "--workspace",
            "local:personal",
            "--persona",
            "builder",
            "--profile",
            "slow-agent",
            "--repo",
            repo.to_str().unwrap(),
            "--project",
            "WK",
            "--auto",
        ],
        "I AGREE",
    );
    assert_eq!(code, 0, "{screen}");
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    fx.start_runner();
    fx.autopilot_settings("slow-agent", &[1]);
    let mut child = fx.serve();
    let running = fx.wait_autopilot("a running task", |s| s["tasks"]["in_work"] == 1);
    assert_eq!(running["state"], "running");
    assert_eq!(running["runs"][0]["task"], "WK-1");
    assert_eq!(running["agents"]["running"], 1);
    std::fs::write(
        fx.autopilot_dir().join("control.json"),
        json!({"seq": 1, "command": "stop", "at": "2026-10-19T12:00:00Z"}).to_string(),
    )
    .unwrap();
    let status = fx.wait_exit(&mut child);
    assert!(status.success(), "{status:?}");
    let s = fx.autopilot_status().unwrap();
    assert_eq!(s["state"], "stopped");
    assert_eq!(s["control_seq"], 1);
    assert_eq!(s["stop_reason"], "stopped by you");
    assert!(s["stopped_at"].is_string());
    assert!(!fx.queue_enabled());
    let mut c = tmgr_runner::client::Client::connect(&fx.runner_dir()).unwrap();
    assert!(c
        .list()
        .unwrap()
        .iter()
        .all(|s| s.state.kind == tmgr_ipc::api::StateKind::Exited));
}

#[test]
fn autopilot_sigterm_suspends_it_and_leaves_the_queue_and_the_run_alone() {
    if !sandbox_usable() {
        return;
    }
    let fx = Fx::new();
    fx.slow_agent();
    fx.task(1, "Write the report", "Summarise the quarter");
    let repo = fx.repo();
    let (code, screen) = fx.confirmed(
        &[
            "queue",
            "rules",
            "add",
            "r1",
            "--workspace",
            "local:personal",
            "--persona",
            "builder",
            "--profile",
            "slow-agent",
            "--repo",
            repo.to_str().unwrap(),
            "--project",
            "WK",
            "--auto",
        ],
        "I AGREE",
    );
    assert_eq!(code, 0, "{screen}");
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    fx.start_runner();
    fx.autopilot_settings("slow-agent", &[1]);
    let mut child = fx.serve();
    fx.wait_autopilot("a running task", |s| s["tasks"]["in_work"] == 1);
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    let status = fx.wait_exit(&mut child);
    assert!(status.success(), "{status:?}");
    let s = fx.autopilot_status().unwrap();
    assert_eq!(s["state"], "suspended");
    assert!(s["stop_reason"].is_null());
    assert!(fx.queue_enabled());
    let mut c = tmgr_runner::client::Client::connect(&fx.runner_dir()).unwrap();
    assert!(c
        .list()
        .unwrap()
        .iter()
        .any(|s| s.state.kind != tmgr_ipc::api::StateKind::Exited));
}

impl Fx {
    fn background_rule(&self) {
        self.task(1, "Write the report", "Summarise the quarter");
        assert_eq!(self.add_rule("r1", &["--auto"]).0, 0);
    }

    fn enable_output(&self) -> String {
        let (code, screen) = self.confirmed(&["queue", "enable"], "I AGREE");
        assert_eq!(code, 0, "{screen}");
        screen
    }

    fn log_kinds(&self) -> Vec<String> {
        std::fs::read_to_string(self.autopilot_dir().join("log.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter_map(|v| v["kind"].as_str().map(str::to_string))
            .collect()
    }

    fn wait_runner_gone(&self) {
        let end = Instant::now() + Duration::from_secs(30);
        while self.runner_dir().join("runner.pid").exists() {
            assert!(Instant::now() < end, "the runner did not exit");
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn wait_loop_done(&self) -> Value {
        self.wait_autopilot("the task done", |s| {
            s["settings_id"] == "queue" && s["tasks"]["done_pr"] == 1
        })
    }
}

#[test]
fn enabling_the_queue_starts_the_loop_that_works_the_queue_without_run_once() {
    if !sandbox_usable() {
        return;
    }
    let fx = Fx::with_background_loop();
    fx.background_rule();
    let screen = fx.enable_output();
    let flat = screen.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains("runs by itself"), "{screen}");
    let s = fx.wait_loop_done();
    assert_eq!(s["kind"], "queue");
    assert_eq!(s["state"], "running");
    assert_eq!(s["rule"], "all");
    assert!(fx.queue_enabled(), "nothing left does not stop the loop");
    thread::sleep(Duration::from_millis(800));
    assert_eq!(fx.autopilot_status().unwrap()["state"], "running");
    let kinds = fx.log_kinds();
    for kind in ["started", "picked", "running", "done"] {
        assert!(kinds.iter().any(|k| k == kind), "{kind} in {kinds:?}");
    }
    let status = fx.json(&["status"]);
    assert_eq!(status["data"]["background"]["running"], true, "{status}");
    let human = text(&fx.run(&["queue", "status"]).stdout);
    assert!(human.contains("Background loop: running"), "{human}");
}

#[test]
fn disabling_the_queue_ends_the_loop() {
    if !sandbox_usable() {
        return;
    }
    let fx = Fx::with_background_loop();
    fx.background_rule();
    fx.enable_output();
    fx.wait_loop_done();
    assert_eq!(fx.json(&["disable"])["data"]["enabled"], false);
    let s = fx.wait_autopilot("stopped", |s| s["state"] == "stopped");
    assert_eq!(s["stop_reason"], "the queue was turned off");
    assert!(!fx.autopilot_dir().join("settings/queue.json").exists());
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let human = text(&fx.run(&["queue", "status"]).stdout);
        if human.contains("Background loop: not running") {
            break;
        }
        assert!(Instant::now() < end, "{human}");
        thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_runner_restart_suspends_the_loop_and_starts_it_again_with_its_numbers() {
    if !sandbox_usable() {
        return;
    }
    let fx = Fx::with_background_loop();
    fx.background_rule();
    fx.enable_output();
    let before = fx.wait_loop_done();
    let out = fx.run(&["runner", "stop"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    fx.wait_runner_gone();
    let s = fx.wait_autopilot("suspended", |s| s["state"] == "suspended");
    assert_eq!(s["started_at"], before["started_at"]);
    assert!(fx.queue_enabled());
    fx.start_runner();
    let after = fx.wait_autopilot("resumed", |s| {
        s["state"] == "running" && s["events"].to_string().contains("\"resumed\"")
    });
    assert_eq!(after["started_at"], before["started_at"]);
    assert_eq!(after["tasks"]["done_pr"], 1);
    assert_eq!(
        fx.log_kinds().iter().filter(|k| *k == "picked").count(),
        1,
        "the task is not picked a second time"
    );
    assert!(fx.queue_enabled());
}

#[test]
fn a_runner_that_starts_with_the_queue_on_and_no_status_starts_the_loop() {
    if !sandbox_usable() {
        return;
    }
    let fx = Fx::with_background_loop();
    fx.background_rule();
    fx.enable_output();
    let before = fx.wait_loop_done();
    assert!(fx.run(&["runner", "stop"]).status.success());
    fx.wait_runner_gone();
    fx.wait_autopilot("suspended", |s| s["state"] == "suspended");
    std::fs::remove_file(fx.autopilot_dir().join("status.json")).unwrap();
    fx.start_runner();
    let s = fx.wait_autopilot("started again", |s| {
        s["settings_id"] == "queue" && s["state"] == "running"
    });
    assert_ne!(s["started_at"], before["started_at"]);
    assert!(!s["events"].to_string().contains("\"resumed\""));
}

#[test]
fn the_tail_prints_the_summary_and_then_only_new_events() {
    let fx = Fx::new();
    fx.start_runner();
    let dir = fx.autopilot_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("log.jsonl");
    std::fs::write(
        &log,
        "{\"at\":\"2026-10-19T10:00:00Z\",\"kind\":\"picked\",\"task\":\"WK-1\",\"text\":\"old event\"}\n",
    )
    .unwrap();
    let mut c = std::process::Command::new(BIN);
    c.current_dir(fx.tmp.path()).env_clear();
    for (k, v) in fx.envs() {
        c.env(k, v);
    }
    let mut child = c
        .args(["queue", "status", "--tail"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let out = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut seen = Vec::new();
    let mut wait = |needle: &str| {
        let end = Instant::now() + Duration::from_secs(20);
        while !seen.iter().any(|l: &String| l.contains(needle)) {
            let left = end.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(l) => seen.push(l),
                Err(_) => {
                    let _ = child.kill();
                    panic!("no {needle:?} in {seen:?}");
                }
            }
        }
    };
    wait("New events");
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        writeln!(
            f,
            "{{\"at\":\"2026-10-19T10:01:00Z\",\"kind\":\"pr\",\"task\":\"WK-2\",\"text\":\"fresh event\"}}"
        )
        .unwrap();
    }
    wait("fresh event");
    let _ = child.kill();
    let _ = child.wait();
    let after = seen.iter().position(|l| l.contains("New events")).unwrap();
    assert!(
        !seen[after..].iter().any(|l| l.contains("old event")),
        "{seen:?}"
    );
}

#[test]
fn the_tail_is_not_available_as_json() {
    let fx = Fx::new();
    let out = fx.run(&["--json", "queue", "status", "--tail"]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    for alias in ["--watch", "--follow"] {
        let out = fx.run(&["--json", "queue", "status", alias]);
        assert_eq!(out.status.code(), Some(2), "{alias}");
    }
}

fn team_requests(fx: &Fx) -> usize {
    fx.team_state()["team_requests"]
        .as_array()
        .map_or(0, Vec::len)
}

#[test]
fn a_team_size_outside_one_to_five_is_refused_before_anything_else() {
    let fx = Fx::new();
    fx.task(1, "t", "b");
    for n in ["0", "6", "300"] {
        let out = fx.run(&["queue", "add", "WK-1", "--team", n]);
        assert_eq!(out.status.code(), Some(2), "{n}: {}", text(&out.stderr));
        assert!(text(&out.stderr).contains("--team is 1 to 5"), "{n}");
    }
    let out = fx.run(&["queue", "add", "WK-1"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("needs --team N"));
    assert_eq!(team_requests(&fx), 0);
}

#[test]
fn a_team_cannot_be_requested_inside_an_agent_session() {
    let fx = Fx::new();
    fx.task(1, "t", "b");
    fx.claude_rule("1");
    for var in ["TMGR_RUN_TOKEN", "TMGR_RUN_ID", "TMGR_SESSION_ID"] {
        let out = fx
            .cmd()
            .env(var, "x")
            .args(["queue", "add", "WK-1", "--team", "2"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(5), "{var}");
        let mut p = fx.pty(&["queue", "add", "WK-1", "--team", "2"], &[(var, "x")]);
        assert_eq!(p.exit(), 5, "{var} on a terminal: {}", p.text());
    }
    assert_eq!(team_requests(&fx), 0);
}

#[test]
fn a_team_needs_a_real_terminal_and_never_accepts_yes() {
    let fx = Fx::new();
    fx.task(1, "t", "b");
    fx.claude_rule("1");
    for args in [
        vec!["queue", "add", "WK-1", "--team", "2"],
        vec!["--yes", "queue", "add", "WK-1", "--team", "2"],
    ] {
        let out = fx.run(&args);
        assert_eq!(out.status.code(), Some(10), "{}", text(&out.stderr));
    }
    assert_eq!(team_requests(&fx), 0);
}

#[test]
fn a_team_is_refused_without_a_matching_rule_and_for_other_profiles() {
    let fx = Fx::new();
    fx.task(1, "t", "b");
    let mut p = fx.pty(
        &[
            "--ws",
            "local:personal",
            "queue",
            "add",
            "WK-1",
            "--team",
            "2",
        ],
        &[],
    );
    assert_eq!(p.exit(), 3, "{}", p.text());
    assert!(p.text().contains("no queue rule matches"), "{}", p.text());
    let (code, screen) = fx.add_rule("plain", &[]);
    assert_eq!(code, 0, "{screen}");
    let mut p = fx.pty(
        &[
            "--ws",
            "local:personal",
            "queue",
            "add",
            "WK-1",
            "--team",
            "2",
        ],
        &[],
    );
    assert_eq!(p.exit(), 2, "{}", p.text());
    assert!(p.text().contains("claude-code profile"), "{}", p.text());
    assert_eq!(team_requests(&fx), 0);
}

#[test]
fn the_confirmation_shows_the_agent_count_and_models_and_a_wrong_phrase_records_nothing() {
    let fx = Fx::new();
    fx.task(1, "t", "b");
    fx.claude_rule("3");
    let events = fx.audit_events().len();
    let (code, screen) = fx.confirmed(
        &[
            "--ws",
            "local:personal",
            "queue",
            "add",
            "WK-1",
            "--team",
            "5",
        ],
        "team",
    );
    assert_ne!(code, 0, "{screen}");
    for want in [
        "max_concurrent 3 x (1 + 5) = 18",
        "lead sonnet, workers haiku",
        "come from the rule",
    ] {
        assert!(screen.contains(want), "{want}\n{screen}");
    }
    assert_eq!(team_requests(&fx), 0);
    assert_eq!(fx.audit_events().len(), events);
    let (code, screen) = fx.confirmed(
        &[
            "--ws",
            "local:personal",
            "queue",
            "add",
            "WK-1",
            "--team",
            "2",
            "--mode",
            "heavy",
        ],
        "TEAM",
    );
    assert_eq!(code, 0, "{screen}");
    for want in [
        "max_concurrent 3 x (1 + 2) = 9",
        "lead opus, workers sonnet",
    ] {
        assert!(screen.contains(want), "{want}\n{screen}");
    }
    assert_eq!(team_requests(&fx), 1);
    assert_eq!(fx.count("team_requested"), 1);
    let status = fx.json(&["status"]);
    assert_eq!(status["data"]["team_requests"][0]["workers"], 2);
    assert_eq!(status["data"]["team_requests"][0]["mode"], "heavy");
    assert!(status["data"]["audit"]["ok"] == true);
}

#[test]
fn yes_on_a_terminal_still_asks_for_the_typed_phrase() {
    let fx = Fx::new();
    fx.task(1, "t", "b");
    fx.claude_rule("1");
    let mut p = fx.pty(
        &[
            "--yes",
            "--ws",
            "local:personal",
            "queue",
            "add",
            "WK-1",
            "--team",
            "2",
        ],
        &[],
    );
    p.wait_for("Type TEAM");
    p.line("yes");
    assert_ne!(p.exit(), 0, "{}", p.text());
    assert_eq!(team_requests(&fx), 0);
}

#[test]
fn help_tells_team_mode_from_permission_mode() {
    let fx = Fx::new();
    let add = text(&fx.run(&["queue", "add", "--help"]).stdout);
    assert!(
        add.contains("team mode") || add.contains("Team mode"),
        "{add}"
    );
    assert!(add.contains("queue rules add --mode"), "{add}");
    let rules = text(&fx.run(&["queue", "rules", "add", "--help"]).stdout);
    assert!(rules.contains("queue add --mode"), "{rules}");
    assert!(rules.contains("Permission mode"), "{rules}");
}

#[test]
fn status_without_a_team_has_no_team_keys_or_lines() {
    let fx = Fx::new();
    let (code, screen) = fx.add_rule("builder-backlog", &[]);
    assert_eq!(code, 0, "{screen}");
    let data = fx.json(&["status"])["data"].clone();
    let mut keys: Vec<&String> = data.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "audit",
            "background",
            "enabled",
            "paused",
            "pickups",
            "rules",
            "tampered"
        ]
    );
    let out = text(&fx.run(&["queue", "status"]).stdout);
    assert!(!out.contains("Team"), "{out}");
    let repo = std::fs::canonicalize(fx.repo()).unwrap();
    let shown = out.replace(repo.to_str().unwrap(), "<repo>");
    assert_eq!(shown, NO_TEAM_STATUS);
}

const NO_TEAM_STATUS: &str = "Queue is off.\nBackground loop: not running (the runner is off).\nRules:\n  builder-backlog: local:personal project WK persona builder profile sh-agent repo <repo> max 1 hours any authors human approval needed\nNo open pickups.\n";

const TEAM_AGENT: &str = r#"who=${PWD##*/}; mkdir -p .tmgr
g() { git -c user.name=t -c user.email=t@example.com -c core.hooksPath=/dev/null "$@"; }
put() { printf '%s' "$1" > .tmgr/p.tmp && mv .tmgr/p.tmp .tmgr/team-plan.json; }
merge() { for w in $1; do w=${w%[,.]}; case $w in *[!0-9a-f]*) ;; *) [ ${#w} -eq 40 ] && { g merge --squash "$w" && g commit -q -m "squash $w" || exit 3; };; esac; done; : > .tmgr/done; }
case $who in lead) put '{"v":1,"workers":[{"brief":"a"},{"brief":"b"},{"brief":"c"}]}';; *) printf 'work\n' > "$who.txt" && g add "$who.txt" && g commit -q -m "work of $who" && : > .tmgr/done;; esac
printf 'READY>\n'
while IFS= read -r line; do
  case $line in /exit*) exit 0;; *refused*) put '{"v":1,"workers":[{"brief":"first part"},{"brief":"second part"}]}';; *"git merge --squash"*) merge "$line";; esac
  printf 'READY>\n'
done
"#;

fn team_profile(fx: &Fx) -> String {
    let script = std::fs::canonicalize(fx.tmp.path().join(".local/bin"))
        .unwrap()
        .join("team-agent.sh");
    std::fs::write(&script, format!("#!/bin/sh\n{TEAM_AGENT}")).unwrap();
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    format!(
        "id = \"claude-code\"\nname = \"Claude\"\ncommand = [\"/bin/sh\", {:?}]\n[permission_modes]\nask = [\"--ask\"]\n[status]\nidle = [\'^\\s*READY>\\s*$\']\n",
        script.to_string_lossy()
    )
}

fn git_out(dir: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
    text(&out.stdout).trim().to_string()
}

#[test]
fn a_team_plans_works_integrates_and_ends_with_every_member_exited() {
    let fx = Fx::new();
    fx.task(1, "Write the report", "Summarise the quarter");
    fx.claude_rule_with("1", &team_profile(&fx));
    let (code, screen) = fx.confirmed(
        &[
            "--ws",
            "local:personal",
            "queue",
            "add",
            "WK-1",
            "--team",
            "2",
        ],
        "TEAM",
    );
    assert_eq!(code, 0, "{screen}");
    assert_eq!(fx.confirmed(&["queue", "enable"], "I AGREE").0, 0);
    fx.run(&["queue", "run-once"]);
    let status = fx.json(&["status"]);
    let id = status["data"]["pickups"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let sha = status["data"]["pickups"][0]["bundle_sha256"]
        .as_str()
        .unwrap()
        .to_string();
    let (code, screen) = fx.confirmed(&["queue", "approve", &id], &sha[..12]);
    assert_eq!(code, 0, "{screen}");
    if !sandbox_usable() {
        return;
    }
    let end = Instant::now() + Duration::from_secs(120);
    loop {
        fx.run(&["queue", "run-once"]);
        let pickups = fx.json(&["status"])["data"]["pickups"].clone();
        let team = pickups[0]["team"].clone();
        assert!(
            !pickups.as_array().unwrap().is_empty(),
            "the pickup ended before the team did\naudit: {:?}\nrunner log:\n{}",
            fx.audit_events()
                .iter()
                .map(|e| e["event"].clone())
                .collect::<Vec<_>>(),
            std::fs::read_to_string(fx.runner_dir().join("runner.log")).unwrap_or_default()
        );
        let done = team["phase"] == "finishing"
            && team["members"]
                .as_array()
                .is_some_and(|m| m.len() == 3 && m.iter().all(|x| x["state"] == "done"));
        if done {
            break;
        }
        assert!(
            Instant::now() < end,
            "team: {team}\naudit: {:?}\nrunner log:\n{}",
            fx.audit_events()
                .iter()
                .map(|e| e["event"].clone())
                .collect::<Vec<_>>(),
            std::fs::read_to_string(fx.runner_dir().join("runner.log")).unwrap_or_default()
        );
        thread::sleep(Duration::from_millis(300));
    }
    fx.run(&["queue", "run-once"]);
    assert_eq!(fx.count("run_exited"), 1);
    assert_eq!(fx.count("team_lead_ended_early"), 0);
    assert_eq!(
        fx.count("team_plan_refused"),
        1,
        "the first plan had three workers"
    );
    assert_eq!(fx.count("team_plan_accepted"), 1);
    assert_eq!(fx.count("team_worker_started"), 2);
    assert_eq!(fx.count("team_integrating"), 1);

    let team_dir = std::fs::canonicalize(fx.tmp.path())
        .unwrap()
        .join("repo-worktrees/queue")
        .join(&id);
    assert!(!team_dir.join(".git").exists());
    let mut c = tmgr_runner::client::Client::connect(&fx.runner_dir()).unwrap();
    let sessions = c.list().unwrap();
    assert_eq!(sessions.len(), 3, "a lead and exactly two workers");
    let mut seen = Vec::new();
    for (role, dir) in [
        (tmgr_ipc::api::TeamRole::Lead, "lead"),
        (tmgr_ipc::api::TeamRole::Worker(1), "w1"),
        (tmgr_ipc::api::TeamRole::Worker(2), "w2"),
    ] {
        let s = sessions
            .iter()
            .find(|s| s.team.as_ref().is_some_and(|t| t.role == role))
            .unwrap_or_else(|| panic!("no session for {dir}"));
        assert_eq!(s.team.as_ref().unwrap().of, id);
        assert_eq!(std::path::Path::new(&s.cwd), team_dir.join(dir));
        assert!(!team_dir
            .join(dir)
            .join(".git/objects/info/alternates")
            .exists());
        seen.push(s.cwd.clone());
    }
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 3);

    let lead = team_dir.join("lead");
    for k in ["w1", "w2"] {
        assert_eq!(
            git_out(&team_dir.join(k), &["log", "-1", "--format=%s"]),
            format!("work of {k}")
        );
        assert!(lead.join(format!("{k}.txt")).is_file());
    }
    assert_eq!(
        git_out(&lead, &["rev-list", "--count", "origin/main..HEAD"]),
        "2"
    );
    assert_eq!(
        git_out(
            &lead,
            &["rev-list", "--count", "--merges", "origin/main..HEAD"]
        ),
        "0"
    );
    assert_eq!(fx.json(&["status"])["data"]["audit"]["ok"], true);
}
