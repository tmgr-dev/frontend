use crate::cli::{SelfUpdateArgs, UpdateChannel, VERSION};
use crate::ctx::Ctx;
use crate::interact;
use crate::out::Output;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tmgr_core::active::state_dir;
use tmgr_core::error::{Error, Result};
use tmgr_core::text::sanitize_line;
use tmgr_core::update::{self, Channel, Options};

const API_ENV: &str = "TMGR_UPDATE_API_URL";

#[derive(Debug, Serialize)]
struct SelfUpdateOutput {
    #[serde(flatten)]
    report: update::Report,
    #[serde(skip_serializing_if = "Option::is_none")]
    runner_restart: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    runner_status: Option<Value>,
}

struct CmdOut {
    ok: bool,
    stdout: String,
    stderr: String,
}

trait RunnerCli {
    fn status_json(&mut self) -> std::io::Result<CmdOut>;
    fn restart_json(&mut self) -> std::io::Result<CmdOut>;
    fn status_human(&mut self) -> std::io::Result<CmdOut>;
}

struct RealRunnerCli {
    exe: PathBuf,
}

impl RealRunnerCli {
    fn run_args(&self, args: &[&str], envs: &[(&str, &str)]) -> std::io::Result<CmdOut> {
        let mut cmd = Command::new(&self.exe);
        cmd.args(args).stdin(Stdio::null());
        for (k, v) in envs {
            cmd.env(k, v);
        }
        let out = cmd.output()?;
        Ok(CmdOut {
            ok: out.status.success(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

impl RunnerCli for RealRunnerCli {
    fn status_json(&mut self) -> std::io::Result<CmdOut> {
        self.run_args(&["--json", "--no-color", "runner", "status"], &[])
    }

    fn restart_json(&mut self) -> std::io::Result<CmdOut> {
        self.run_args(
            &["--json", "--no-color", "runner", "restart", "--if-running"],
            &[
                ("TMGR_RUNNER_STOP_ACTOR", "cli:self-update"),
                ("TMGR_RUNNER_STOP_REASON", "self-update"),
            ],
        )
    }

    fn status_human(&mut self) -> std::io::Result<CmdOut> {
        self.run_args(&["--no-color", "runner", "status"], &[])
    }
}

enum RunnerProbe {
    Running {
        data: Value,
        version_behind: bool,
    },
    RunningLegacy {
        message: String,
    },
    NotRunning,
    Unsupported,
    Error {
        code: Option<String>,
        message: String,
        hint: Option<String>,
    },
}

#[derive(Default)]
struct RunnerPostUpdate {
    runner_restart: Option<Value>,
    runner_status: Option<Value>,
    human_lines: Vec<String>,
    warnings: Vec<(&'static str, String)>,
}

pub fn run(ctx: &Ctx, args: &SelfUpdateArgs) -> Result<Output> {
    let key = update::embedded_key()?;
    if args.allow_downgrade {
        interact::confirm("Allow installing an older version?", false, ctx.yes)?;
    }
    let state = state_dir().ok_or_else(|| Error::internal("cannot locate the state directory"))?;
    let exe =
        std::env::current_exe().map_err(|_| Error::internal("cannot locate the running binary"))?;
    let installed_exe = std::fs::canonicalize(&exe)
        .map_err(|_| Error::internal("cannot resolve the installed binary path"))?;
    let current = update::Version::parse(VERSION)
        .map_err(|_| Error::internal("the running version is not valid semver"))?;
    let opts = Options {
        api_base: std::env::var(API_ENV).unwrap_or_else(|_| update::DEFAULT_API.to_string()),
        channel: match args.channel {
            UpdateChannel::Stable => Channel::Stable,
            UpdateChannel::Beta => Channel::Beta,
        },
        check_only: args.check,
        allow_downgrade: args.allow_downgrade,
        current,
        target: env!("TMGR_TARGET").to_string(),
        exe,
        state_dir: state,
        now: chrono::Utc::now(),
        user_agent: Ctx::user_agent(),
    };
    let report = update::run(&opts, &key)?;
    let mut runner_cli = RealRunnerCli { exe: installed_exe };
    let (data, human, warnings) = finish(report, args, ctx.json, &mut runner_cli);
    if ctx.json {
        for (code, msg) in warnings {
            ctx.warn(code, msg);
        }
    }
    Ok(Output::new(data, human))
}

fn finish(
    report: update::Report,
    args: &SelfUpdateArgs,
    want_json: bool,
    cli: &mut dyn RunnerCli,
) -> (SelfUpdateOutput, String, Vec<(&'static str, String)>) {
    let mut human = if report.installed {
        format!(
            "Updated tmgr {} -> {}. The previous binary is kept as {}.",
            report.current,
            report.latest.as_deref().unwrap_or("?"),
            report.backup.as_deref().unwrap_or("tmgr.old")
        )
    } else if report.update_available {
        format!(
            "tmgr {} is available (you have {}). Run `tmgr self-update`.",
            report.latest.as_deref().unwrap_or("?"),
            report.current
        )
    } else {
        format!("tmgr {} is up to date.", report.current)
    };

    let post = post_update_runner(&report, args, want_json, cli);
    for line in post.human_lines {
        human.push('\n');
        human.push_str(&line);
    }

    let data = SelfUpdateOutput {
        report,
        runner_restart: post.runner_restart,
        runner_status: post.runner_status,
    };
    (data, human, post.warnings)
}

fn post_update_runner(
    report: &update::Report,
    args: &SelfUpdateArgs,
    want_json: bool,
    cli: &mut dyn RunnerCli,
) -> RunnerPostUpdate {
    if args.check || args.no_restart {
        return RunnerPostUpdate::default();
    }

    match parse_status_probe(cli.status_json()) {
        RunnerProbe::Unsupported => RunnerPostUpdate::default(),
        RunnerProbe::NotRunning => {
            if !report.installed {
                return RunnerPostUpdate::default();
            }
            RunnerPostUpdate {
                runner_restart: Some(json!({
                    "attempted": false,
                    "restarted": false,
                    "reason": "not_running",
                })),
                runner_status: Some(json!({ "running": false })),
                human_lines: vec!["runner is not running".into()],
                warnings: Vec::new(),
            }
        }
        RunnerProbe::Error {
            code,
            message,
            hint,
        } => {
            if !report.installed {
                return RunnerPostUpdate::default();
            }
            let clean_msg = sanitize_line(&message);
            let mut human_lines = vec![format!(
                "warning: could not check runner status: {clean_msg}"
            )];
            if let Some(h) = &hint {
                human_lines.push(format!("hint: {}", sanitize_line(h)));
            }
            RunnerPostUpdate {
                runner_restart: Some(json!({
                    "attempted": false,
                    "restarted": false,
                    "error": error_json(code.as_deref(), &message, hint.as_deref()),
                })),
                runner_status: None,
                human_lines,
                warnings: vec![(
                    "runner_status_failed",
                    format!("could not check runner status: {clean_msg}"),
                )],
            }
        }
        RunnerProbe::Running { version_behind, .. } => {
            if !report.installed && !version_behind {
                return RunnerPostUpdate::default();
            }
            restart_and_status(want_json, cli)
        }
        RunnerProbe::RunningLegacy { .. } => restart_and_status(want_json, cli),
    }
}

fn restart_and_status(want_json: bool, cli: &mut dyn RunnerCli) -> RunnerPostUpdate {
    let mut out = RunnerPostUpdate::default();

    match parse_restart_result(cli.restart_json()) {
        Ok(mut data) => {
            if data["restarted"].as_bool() == Some(false)
                && data["was_running"].as_bool() == Some(false)
            {
                out.runner_restart = Some(json!({
                    "attempted": true,
                    "restarted": false,
                    "reason": "not_running",
                }));
                out.runner_status = Some(json!({ "running": false }));
                out.human_lines.push("runner is not running".into());
                return out;
            }
            if let Some(obj) = data.as_object_mut() {
                obj.insert("attempted".into(), json!(true));
            }
            out.human_lines.extend(format_restart_human(&data));
            out.runner_restart = Some(data);
        }
        Err((code, message, hint)) => {
            let clean_msg = sanitize_line(&message);
            out.human_lines
                .push(format!("warning: could not restart runner: {clean_msg}"));
            let warning_text = match &hint {
                Some(h) => {
                    let clean_hint = sanitize_line(h);
                    out.human_lines.push(format!("hint: {clean_hint}"));
                    format!("could not restart runner: {clean_msg} ({clean_hint})")
                }
                None => format!("could not restart runner: {clean_msg}"),
            };
            out.warnings.push(("runner_restart_failed", warning_text));
            out.runner_restart = Some(json!({
                "attempted": true,
                "restarted": false,
                "error": error_json(code.as_deref(), &message, hint.as_deref()),
            }));
        }
    }

    if want_json {
        out.runner_status = match parse_status_probe(cli.status_json()) {
            RunnerProbe::Running { mut data, .. } => {
                if let Some(obj) = data.as_object_mut() {
                    obj.insert("running".into(), json!(true));
                }
                Some(data)
            }
            RunnerProbe::NotRunning => Some(json!({ "running": false })),
            RunnerProbe::RunningLegacy { message } => Some(json!({
                "running": true,
                "error": error_json(Some("conflict"), &message, None),
            })),
            RunnerProbe::Error {
                code,
                message,
                hint,
            } => Some(json!({
                "running": Value::Null,
                "error": error_json(code.as_deref(), &message, hint.as_deref()),
            })),
            RunnerProbe::Unsupported => None,
        };
    } else {
        match cli.status_human() {
            Ok(cmd) if cmd.ok => {
                let text = cmd.stdout.trim_end();
                if !text.is_empty() {
                    for line in text.lines() {
                        out.human_lines.push(sanitize_line(line));
                    }
                }
            }
            Ok(cmd) => {
                if cmd.stderr.contains("the runner is not running") {
                    out.human_lines.push("runner is not running".into());
                } else {
                    let msg = fallback_text(&cmd.stderr, &cmd.stdout, "runner status failed");
                    out.human_lines.push(format!(
                        "warning: could not read runner status: {}",
                        sanitize_line(&msg)
                    ));
                }
            }
            Err(e) => {
                out.human_lines.push(format!(
                    "warning: could not read runner status: {}",
                    sanitize_line(&e.to_string())
                ));
            }
        }
    }

    out
}

fn parse_status_probe(res: std::io::Result<CmdOut>) -> RunnerProbe {
    let cmd = match res {
        Ok(c) => c,
        Err(e) => {
            return RunnerProbe::Error {
                code: None,
                message: e.to_string(),
                hint: None,
            }
        }
    };
    if let Ok(v) = serde_json::from_str::<Value>(&cmd.stdout) {
        if cmd.ok && v["ok"].as_bool() == Some(true) && v.get("data").is_some() {
            let data = v["data"].clone();
            let version_behind = data["version_behind"].as_bool().unwrap_or(false);
            return RunnerProbe::Running {
                data,
                version_behind,
            };
        }
        if v["ok"].as_bool() == Some(false) && v["error"].is_object() {
            let code = v["error"]["code"].as_str().map(str::to_string);
            let message = v["error"]["message"]
                .as_str()
                .unwrap_or("runner status failed")
                .to_string();
            let hint = v["error"]["hint"].as_str().map(str::to_string);
            if code.as_deref() == Some("offline") && message.contains("not running") {
                return RunnerProbe::NotRunning;
            }
            if code.as_deref() == Some("unknown_method")
                || message.starts_with("unknown_method:")
                || (code.as_deref() == Some("conflict") && message.contains("older than this tmgr"))
            {
                return RunnerProbe::RunningLegacy { message };
            }
            return RunnerProbe::Error {
                code,
                message,
                hint,
            };
        }
    }
    if !cmd.ok && cmd.stderr.contains("unrecognized subcommand") {
        return RunnerProbe::Unsupported;
    }
    RunnerProbe::Error {
        code: None,
        message: fallback_text(&cmd.stderr, &cmd.stdout, "unexpected runner status output"),
        hint: None,
    }
}

fn parse_restart_result(
    res: std::io::Result<CmdOut>,
) -> std::result::Result<Value, (Option<String>, String, Option<String>)> {
    let cmd = res.map_err(|e| (None, e.to_string(), None))?;
    if let Ok(v) = serde_json::from_str::<Value>(&cmd.stdout) {
        if cmd.ok && v["ok"].as_bool() == Some(true) && v["data"].is_object() {
            return Ok(v["data"].clone());
        }
        if v["ok"].as_bool() == Some(false) && v["error"].is_object() {
            let code = v["error"]["code"].as_str().map(str::to_string);
            let message = v["error"]["message"]
                .as_str()
                .unwrap_or("runner restart failed")
                .to_string();
            let hint = v["error"]["hint"].as_str().map(str::to_string);
            return Err((code, message, hint));
        }
    }
    Err((
        None,
        fallback_text(&cmd.stderr, &cmd.stdout, "runner restart failed"),
        None,
    ))
}

fn format_restart_human(data: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    let new_ver = data["new_version"].as_str().unwrap_or("?");
    let new_pid = data["new_pid"]
        .as_u64()
        .map_or_else(|| "?".to_string(), |p| p.to_string());
    let sessions = data["sessions_after"].as_u64().unwrap_or(0);
    let sess = format!("{sessions} session{}", if sessions == 1 { "" } else { "s" });
    let headline = if data["was_running"].as_bool().unwrap_or(true) {
        let old_ver = data["old_version"].as_str().unwrap_or("unknown");
        let old_pid = data["old_pid"]
            .as_u64()
            .map_or_else(|| "unknown".to_string(), |p| p.to_string());
        format!(
            "runner restarted: {} -> {} (pid {old_pid} -> {new_pid}), {sess} kept",
            sanitize_line(old_ver),
            sanitize_line(new_ver)
        )
    } else {
        format!(
            "runner was not running; started {} (pid {new_pid}), {sess}",
            sanitize_line(new_ver)
        )
    };
    lines.push(headline);
    if let Some(warnings) = data["warnings"].as_array() {
        for w in warnings.iter().filter_map(Value::as_str) {
            lines.push(format!("warning: {}", sanitize_line(w)));
        }
    }
    lines
}

fn error_json(code: Option<&str>, message: &str, hint: Option<&str>) -> Value {
    let mut obj = serde_json::Map::new();
    if let Some(c) = code {
        obj.insert("code".into(), json!(c));
    }
    obj.insert("message".into(), json!(message));
    if let Some(h) = hint {
        obj.insert("hint".into(), json!(h));
    }
    Value::Object(obj)
}

fn fallback_text(stderr: &str, stdout: &str, default: &str) -> String {
    let text = stderr.trim();
    if !text.is_empty() {
        return text.lines().next().unwrap_or(default).to_string();
    }
    let text = stdout.trim();
    if !text.is_empty() {
        return text.lines().next().unwrap_or(default).to_string();
    }
    default.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[derive(Default)]
    struct FakeRunnerCli {
        status_json_calls: usize,
        restart_json_calls: usize,
        status_human_calls: usize,
        status_json_res: VecDeque<std::io::Result<CmdOut>>,
        restart_json_res: VecDeque<std::io::Result<CmdOut>>,
        status_human_res: VecDeque<std::io::Result<CmdOut>>,
    }

    impl RunnerCli for FakeRunnerCli {
        fn status_json(&mut self) -> std::io::Result<CmdOut> {
            self.status_json_calls += 1;
            self.status_json_res
                .pop_front()
                .expect("unexpected status_json call")
        }

        fn restart_json(&mut self) -> std::io::Result<CmdOut> {
            self.restart_json_calls += 1;
            self.restart_json_res
                .pop_front()
                .expect("unexpected restart_json call")
        }

        fn status_human(&mut self) -> std::io::Result<CmdOut> {
            self.status_human_calls += 1;
            self.status_human_res
                .pop_front()
                .expect("unexpected status_human call")
        }
    }

    fn ok_cmd(stdout: impl Into<String>) -> std::io::Result<CmdOut> {
        Ok(CmdOut {
            ok: true,
            stdout: stdout.into(),
            stderr: String::new(),
        })
    }

    fn err_cmd(stdout: impl Into<String>, stderr: impl Into<String>) -> std::io::Result<CmdOut> {
        Ok(CmdOut {
            ok: false,
            stdout: stdout.into(),
            stderr: stderr.into(),
        })
    }

    fn installed_report() -> update::Report {
        update::Report {
            current: "1.0.210".into(),
            latest: Some("1.0.211".into()),
            channel: "stable",
            update_available: false,
            installed: true,
            backup: Some("/usr/local/bin/tmgr.old".into()),
            expires_at: Some("2027-01-01T00:00:00Z".into()),
        }
    }

    fn up_to_date_report() -> update::Report {
        update::Report {
            current: "1.0.211".into(),
            latest: Some("1.0.211".into()),
            channel: "stable",
            update_available: false,
            installed: false,
            backup: None,
            expires_at: Some("2027-01-01T00:00:00Z".into()),
        }
    }

    fn check_report() -> update::Report {
        update::Report {
            current: "1.0.210".into(),
            latest: Some("1.0.211".into()),
            channel: "stable",
            update_available: true,
            installed: false,
            backup: None,
            expires_at: Some("2027-01-01T00:00:00Z".into()),
        }
    }

    fn default_args() -> SelfUpdateArgs {
        SelfUpdateArgs {
            check: false,
            channel: UpdateChannel::Stable,
            allow_downgrade: false,
            no_restart: false,
        }
    }

    fn status_up_json(pid: u32, version: &str, sessions: usize, behind: bool) -> String {
        json!({
            "schema": "tmgr.v1",
            "ok": true,
            "data": {
                "pid": pid,
                "version": version,
                "uptime_s": 12,
                "sessions": sessions,
                "version_behind": behind
            }
        })
        .to_string()
    }

    fn status_down_json() -> String {
        json!({
            "schema": "tmgr.v1",
            "ok": false,
            "error": {
                "code": "offline",
                "message": "the runner is not running",
                "hint": "tmgr runner start",
                "exit": 7
            }
        })
        .to_string()
    }

    fn restart_ok_json(warnings: &[&str]) -> String {
        json!({
            "schema": "tmgr.v1",
            "ok": true,
            "data": {
                "restarted": true,
                "was_running": true,
                "old_version": "1.0.210",
                "new_version": "1.0.211",
                "old_pid": 100,
                "new_pid": 200,
                "sessions_before": 2,
                "sessions_after": 2,
                "autopilot_was_running": false,
                "via": "direct",
                "warnings": warnings
            }
        })
        .to_string()
    }

    #[test]
    fn updated_with_running_runner_restarts_and_prints_status() {
        let mut cli = FakeRunnerCli::default();
        cli.status_json_res
            .push_back(ok_cmd(status_up_json(100, "1.0.210", 2, true)));
        cli.restart_json_res.push_back(ok_cmd(restart_ok_json(&[])));
        cli.status_human_res.push_back(ok_cmd(
            "runner is up (pid 200, version 1.0.211, up 0s, 2 sessions)\n",
        ));

        let (_data, human, warnings) = finish(installed_report(), &default_args(), false, &mut cli);

        assert_eq!(cli.status_json_calls, 1);
        assert_eq!(cli.restart_json_calls, 1);
        assert_eq!(cli.status_human_calls, 1);
        assert!(warnings.is_empty());
        assert_eq!(
            human,
            "Updated tmgr 1.0.210 -> 1.0.211. The previous binary is kept as /usr/local/bin/tmgr.old.\n\
             runner restarted: 1.0.210 -> 1.0.211 (pid 100 -> 200), 2 sessions kept\n\
             runner is up (pid 200, version 1.0.211, up 0s, 2 sessions)"
        );
    }

    #[test]
    fn updated_with_running_runner_json_preserves_report_and_adds_runner_fields() {
        let mut cli = FakeRunnerCli::default();
        cli.status_json_res
            .push_back(ok_cmd(status_up_json(100, "1.0.210", 2, true)));
        cli.restart_json_res.push_back(ok_cmd(restart_ok_json(&[])));
        cli.status_json_res
            .push_back(ok_cmd(status_up_json(200, "1.0.211", 2, false)));

        let (data, _human, warnings) = finish(installed_report(), &default_args(), true, &mut cli);

        assert_eq!(cli.status_json_calls, 2);
        assert_eq!(cli.restart_json_calls, 1);
        assert_eq!(cli.status_human_calls, 0);
        assert!(warnings.is_empty());

        let v = serde_json::to_value(&data).unwrap();
        assert_eq!(v["current"], "1.0.210");
        assert_eq!(v["latest"], "1.0.211");
        assert_eq!(v["installed"], true);
        assert_eq!(v["runner_restart"]["attempted"], true);
        assert_eq!(v["runner_restart"]["restarted"], true);
        assert_eq!(v["runner_restart"]["old_pid"], 100);
        assert_eq!(v["runner_restart"]["new_pid"], 200);
        assert_eq!(v["runner_status"]["running"], true);
        assert_eq!(v["runner_status"]["pid"], 200);
        assert_eq!(v["runner_status"]["version"], "1.0.211");
        assert_eq!(v["runner_status"]["version_behind"], false);
    }

    #[test]
    fn updated_with_stopped_runner_does_not_restart_and_prints_status() {
        let mut cli = FakeRunnerCli::default();
        cli.status_json_res
            .push_back(err_cmd(status_down_json(), ""));

        let (data, human, warnings) = finish(installed_report(), &default_args(), false, &mut cli);

        assert_eq!(cli.status_json_calls, 1);
        assert_eq!(cli.restart_json_calls, 0);
        assert_eq!(cli.status_human_calls, 0);
        assert!(warnings.is_empty());
        assert!(human.ends_with("\nrunner is not running"), "{human}");

        let v = serde_json::to_value(&data).unwrap();
        assert_eq!(v["runner_restart"]["attempted"], false);
        assert_eq!(v["runner_restart"]["restarted"], false);
        assert_eq!(v["runner_restart"]["reason"], "not_running");
        assert_eq!(v["runner_status"]["running"], false);
    }

    #[test]
    fn updated_with_no_restart_skips_runner_completely() {
        let mut cli = FakeRunnerCli::default();
        let mut args = default_args();
        args.no_restart = true;

        let (data, human, warnings) = finish(installed_report(), &args, true, &mut cli);

        assert_eq!(cli.status_json_calls, 0);
        assert_eq!(cli.restart_json_calls, 0);
        assert_eq!(cli.status_human_calls, 0);
        assert!(warnings.is_empty());
        assert!(!human.contains("runner"), "{human}");

        let v = serde_json::to_value(&data).unwrap();
        assert!(v.get("runner_restart").is_none());
        assert!(v.get("runner_status").is_none());
    }

    #[test]
    fn check_only_skips_runner_completely() {
        let mut cli = FakeRunnerCli::default();
        let mut args = default_args();
        args.check = true;

        let (data, human, warnings) = finish(check_report(), &args, true, &mut cli);

        assert_eq!(cli.status_json_calls, 0);
        assert_eq!(cli.restart_json_calls, 0);
        assert_eq!(cli.status_human_calls, 0);
        assert!(warnings.is_empty());
        assert!(human.contains("is available"), "{human}");

        let v = serde_json::to_value(&data).unwrap();
        assert!(v.get("runner_restart").is_none());
        assert!(v.get("runner_status").is_none());
    }

    #[test]
    fn up_to_date_with_current_runner_does_not_restart() {
        let mut cli = FakeRunnerCli::default();
        cli.status_json_res
            .push_back(ok_cmd(status_up_json(200, "1.0.211", 1, false)));

        let (data, human, warnings) = finish(up_to_date_report(), &default_args(), false, &mut cli);

        assert_eq!(cli.status_json_calls, 1);
        assert_eq!(cli.restart_json_calls, 0);
        assert!(warnings.is_empty());
        assert_eq!(human, "tmgr 1.0.211 is up to date.");

        let v = serde_json::to_value(&data).unwrap();
        assert!(v.get("runner_restart").is_none());
        assert!(v.get("runner_status").is_none());
    }

    #[test]
    fn up_to_date_with_behind_runner_restarts_and_prints_status() {
        let mut cli = FakeRunnerCli::default();
        cli.status_json_res
            .push_back(ok_cmd(status_up_json(100, "1.0.210", 2, true)));
        cli.restart_json_res.push_back(ok_cmd(restart_ok_json(&[])));
        cli.status_human_res.push_back(ok_cmd(
            "runner is up (pid 200, version 1.0.211, up 0s, 2 sessions)\n",
        ));

        let (_data, human, warnings) =
            finish(up_to_date_report(), &default_args(), false, &mut cli);

        assert_eq!(cli.status_json_calls, 1);
        assert_eq!(cli.restart_json_calls, 1);
        assert_eq!(cli.status_human_calls, 1);
        assert!(warnings.is_empty());
        assert!(human.starts_with("tmgr 1.0.211 is up to date.\n"));
        assert!(human.contains("runner restarted: 1.0.210 -> 1.0.211"));
        assert!(human.contains("runner is up (pid 200, version 1.0.211"));
    }

    #[test]
    fn up_to_date_with_stopped_runner_stays_quiet() {
        let mut cli = FakeRunnerCli::default();
        cli.status_json_res
            .push_back(err_cmd(status_down_json(), ""));

        let (data, human, _) = finish(up_to_date_report(), &default_args(), false, &mut cli);

        assert_eq!(cli.restart_json_calls, 0);
        assert_eq!(human, "tmgr 1.0.211 is up to date.");
        let v = serde_json::to_value(&data).unwrap();
        assert!(v.get("runner_restart").is_none());
        assert!(v.get("runner_status").is_none());
    }

    #[test]
    fn restart_failure_keeps_update_intact_surfaces_warning_hint_and_status() {
        let err_payload = json!({
            "schema": "tmgr.v1",
            "ok": false,
            "error": {
                "code": "conflict",
                "message": "the installed service file lets systemd kill every agent session when the runner stops",
                "hint": "run `tmgr runner install-service --install` first, or pass --force to restart anyway",
                "exit": 4
            }
        })
        .to_string();

        let mut cli = FakeRunnerCli::default();
        cli.status_json_res
            .push_back(ok_cmd(status_up_json(100, "1.0.210", 2, true)));
        cli.restart_json_res
            .push_back(err_cmd(err_payload.clone(), ""));
        cli.status_human_res.push_back(ok_cmd(
            "runner is up (pid 100, version 1.0.210, up 5m, 2 sessions)\n\
             the runner is older than this tmgr (1.0.211); run `tmgr runner restart`\n",
        ));

        let (_data, human, warnings) = finish(installed_report(), &default_args(), false, &mut cli);

        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].0, "runner_restart_failed");
        assert!(human.contains("Updated tmgr 1.0.210 -> 1.0.211."));
        assert!(human.contains("warning: could not restart runner: the installed service file lets systemd kill every agent session"));
        assert!(human.contains("hint: run `tmgr runner install-service --install` first"));
        assert!(human.contains("runner is up (pid 100, version 1.0.210, up 5m, 2 sessions)"));

        let mut cli_json = FakeRunnerCli::default();
        cli_json
            .status_json_res
            .push_back(ok_cmd(status_up_json(100, "1.0.210", 2, true)));
        cli_json
            .restart_json_res
            .push_back(err_cmd(err_payload, ""));
        cli_json
            .status_json_res
            .push_back(ok_cmd(status_up_json(100, "1.0.210", 2, true)));

        let (data, _human, warnings) =
            finish(installed_report(), &default_args(), true, &mut cli_json);
        assert_eq!(warnings.len(), 1);
        let v = serde_json::to_value(&data).unwrap();
        assert_eq!(v["installed"], true);
        assert_eq!(v["runner_restart"]["attempted"], true);
        assert_eq!(v["runner_restart"]["restarted"], false);
        assert_eq!(v["runner_restart"]["error"]["code"], "conflict");
        assert!(v["runner_restart"]["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("install-service --install"));
        assert_eq!(v["runner_status"]["running"], true);
        assert_eq!(v["runner_status"]["version"], "1.0.210");
        assert_eq!(v["runner_status"]["version_behind"], true);
    }

    #[test]
    fn restart_success_with_warnings_surfaces_warnings_and_status() {
        let mut cli = FakeRunnerCli::default();
        cli.status_json_res
            .push_back(ok_cmd(status_up_json(100, "1.0.210", 2, true)));
        cli.restart_json_res.push_back(ok_cmd(restart_ok_json(&[
            "the autopilot loop was running and is stopped; start it again with `tmgr autopilot start`",
        ])));
        cli.status_human_res.push_back(ok_cmd(
            "runner is up (pid 200, version 1.0.211, up 0s, 2 sessions)\n",
        ));

        let (_data, human, _) = finish(installed_report(), &default_args(), false, &mut cli);

        assert!(human.contains("warning: the autopilot loop was running and is stopped"));
        assert!(human.contains("runner is up (pid 200, version 1.0.211"));
    }

    #[test]
    fn legacy_runner_unknown_method_attempts_restart() {
        let legacy_err = json!({
            "schema": "tmgr.v1",
            "ok": false,
            "error": {
                "code": "conflict",
                "message": "the running runner is older than this tmgr",
                "hint": "tmgr runner restart",
                "exit": 4
            }
        })
        .to_string();

        let mut cli = FakeRunnerCli::default();
        cli.status_json_res.push_back(err_cmd(legacy_err, ""));
        cli.restart_json_res.push_back(ok_cmd(restart_ok_json(&[])));
        cli.status_human_res.push_back(ok_cmd(
            "runner is up (pid 200, version 1.0.211, up 0s, 2 sessions)\n",
        ));

        let (_data, human, _) = finish(installed_report(), &default_args(), false, &mut cli);

        assert_eq!(cli.restart_json_calls, 1);
        assert!(human.contains("runner restarted: 1.0.210 -> 1.0.211"));
    }

    #[test]
    fn legacy_runner_unknown_method_code_attempts_restart() {
        let legacy_err = json!({
            "schema": "tmgr.v1",
            "ok": false,
            "error": {
                "code": "unknown_method",
                "message": "unknown method: status",
                "exit": 4
            }
        })
        .to_string();

        let mut cli = FakeRunnerCli::default();
        cli.status_json_res.push_back(err_cmd(legacy_err, ""));
        cli.restart_json_res.push_back(ok_cmd(restart_ok_json(&[])));
        cli.status_human_res.push_back(ok_cmd(
            "runner is up (pid 200, version 1.0.211, up 0s, 2 sessions)\n",
        ));

        let (_data, human, warnings) =
            finish(up_to_date_report(), &default_args(), false, &mut cli);

        assert_eq!(cli.restart_json_calls, 1);
        assert!(warnings.is_empty());
        assert!(human.contains("runner restarted: 1.0.210 -> 1.0.211"));
    }

    #[test]
    fn runner_stopping_between_probe_and_restart_is_not_started() {
        let not_running_restart = json!({
            "schema": "tmgr.v1",
            "ok": true,
            "data": {
                "restarted": false,
                "was_running": false,
                "old_version": null,
                "new_version": "",
                "old_pid": null,
                "new_pid": 0,
                "sessions_before": 0,
                "sessions_after": 0,
                "autopilot_was_running": false,
                "via": "none",
                "warnings": []
            }
        })
        .to_string();

        let mut cli = FakeRunnerCli::default();
        cli.status_json_res
            .push_back(ok_cmd(status_up_json(100, "1.0.210", 1, true)));
        cli.restart_json_res.push_back(ok_cmd(not_running_restart));

        let (data, human, warnings) = finish(installed_report(), &default_args(), true, &mut cli);

        assert_eq!(cli.status_json_calls, 1);
        assert_eq!(cli.restart_json_calls, 1);
        assert_eq!(cli.status_human_calls, 0);
        assert!(warnings.is_empty());
        assert!(human.ends_with("\nrunner is not running"), "{human}");
        let v = serde_json::to_value(&data).unwrap();
        assert_eq!(v["runner_restart"]["attempted"], true);
        assert_eq!(v["runner_restart"]["restarted"], false);
        assert_eq!(v["runner_restart"]["reason"], "not_running");
        assert_eq!(v["runner_status"]["running"], false);
    }

    #[test]
    fn unsupported_runner_subcommand_is_ignored_silently() {
        let mut cli = FakeRunnerCli::default();
        cli.status_json_res
            .push_back(err_cmd("", "error: unrecognized subcommand 'runner'\n"));

        let (data, human, warnings) = finish(installed_report(), &default_args(), false, &mut cli);

        assert_eq!(cli.restart_json_calls, 0);
        assert!(warnings.is_empty());
        assert!(!human.contains("runner"), "{human}");
        let v = serde_json::to_value(&data).unwrap();
        assert!(v.get("runner_restart").is_none());
        assert!(v.get("runner_status").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn real_runner_cli_invokes_exact_installed_binary_path() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let log_path = dir.path().join("invocations.log");
        let fake_exe = dir.path().join("tmgr");
        let script = format!(
            "#!/bin/sh\n\
             printf '%s\\n' \"$*\" >> '{}'\n\
             case \"$*\" in\n\
               *\"--json\"*\"runner status\")\n\
                 printf '%s\\n' '{{\"schema\":\"tmgr.v1\",\"ok\":true,\"data\":{{\"pid\":200,\"version\":\"1.0.211\",\"uptime_s\":1,\"sessions\":1,\"version_behind\":true}}}}'\n\
                 ;;\n\
               *\"--json\"*\"runner restart --if-running\")\n\
                 printf '%s\\n' '{{\"schema\":\"tmgr.v1\",\"ok\":true,\"data\":{{\"restarted\":true,\"was_running\":true,\"old_version\":\"1.0.210\",\"new_version\":\"1.0.211\",\"old_pid\":100,\"new_pid\":200,\"sessions_before\":1,\"sessions_after\":1,\"autopilot_was_running\":false,\"via\":\"direct\",\"warnings\":[]}}}}'\n\
                 ;;\n\
               *\"runner status\")\n\
                 printf '%s\\n' 'runner is up (pid 200, version 1.0.211, up 1s, 1 session)'\n\
                 ;;\n\
               *)\n\
                 exit 2\n\
                 ;;\n\
             esac\n",
            log_path.display()
        );
        std::fs::write(&fake_exe, script).unwrap();
        std::fs::set_permissions(&fake_exe, std::fs::Permissions::from_mode(0o755)).unwrap();

        let mut cli = RealRunnerCli { exe: fake_exe };
        let (_data, human, warnings) = finish(installed_report(), &default_args(), false, &mut cli);

        assert!(warnings.is_empty());
        assert!(
            human.contains("runner restarted: 1.0.210 -> 1.0.211 (pid 100 -> 200), 1 session kept")
        );
        assert!(human.contains("runner is up (pid 200, version 1.0.211, up 1s, 1 session)"));

        let log = std::fs::read_to_string(&log_path).unwrap();
        let lines: Vec<&str> = log.lines().collect();
        assert_eq!(
            lines,
            vec![
                "--json --no-color runner status",
                "--json --no-color runner restart --if-running",
                "--no-color runner status",
            ]
        );
    }
}
