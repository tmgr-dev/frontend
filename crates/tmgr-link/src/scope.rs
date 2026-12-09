use crate::grammar;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    #[serde(default)]
    pub repos: Vec<String>,
    #[serde(default)]
    pub agents: Vec<String>,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub max: u32,
    #[serde(default)]
    pub from: Vec<String>,
    #[serde(default)]
    pub allow_attach_input: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remote_control: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_bypass: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_bypass: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_no_sandbox: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub chat_enroll: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_shell: bool,
}

pub fn is_bypass_session(s: &tmgr_ipc::api::SessionInfo) -> bool {
    s.no_sandbox
        || s.permission_mode.as_deref() == Some("bypass")
        || tmgr_ipc::api::policy::argv_is_bypass(&s.argv)
        || s.argv
            .iter()
            .any(|a| a == "--no-sandbox" || a.starts_with("--no-sandbox="))
}

impl Scope {
    pub fn controls(&self, bypass: bool) -> bool {
        self.remote_control && (!bypass || self.include_bypass)
    }

    pub fn may_see(&self, owned: bool, bypass: bool) -> bool {
        owned || self.controls(bypass)
    }

    pub fn may_input(&self, owned: bool, bypass: bool) -> bool {
        self.controls(bypass) || (owned && self.allow_attach_input)
    }

    pub fn widens(&self, old: &Scope) -> bool {
        let repos = self
            .repos
            .iter()
            .any(|r| !old.repos.iter().any(|o| Path::new(r).starts_with(o)));
        let agents = self.agents.iter().any(|a| !old.agents.contains(a));
        let from = !old.from.is_empty()
            && (self.from.is_empty()
                || self
                    .from
                    .iter()
                    .any(|f| !old.from.iter().any(|o| cidr_within(f, o))));
        let models = !old.models.is_empty()
            && (self.models.is_empty() || self.models.iter().any(|m| !old.models.contains(m)));
        let input = self.allow_attach_input && !old.allow_attach_input;
        let enroll = self.chat_enroll && !old.chat_enroll;
        let remote = (self.remote_control && !old.remote_control)
            || (self.include_bypass && !old.include_bypass)
            || (self.allow_bypass && !old.allow_bypass)
            || (self.allow_no_sandbox && !old.allow_no_sandbox)
            || (self.allow_shell && !old.allow_shell);
        repos || agents || models || self.max > old.max || from || input || remote || enroll
    }

    pub fn summary(&self) -> String {
        let repos = if self.repos.is_empty() {
            "no repos".to_string()
        } else {
            format!("repo {}", self.repos.join(", "))
        };
        let agents = if self.agents.is_empty() {
            "no agents".to_string()
        } else {
            format!("agents {}", self.agents.join(", "))
        };
        let models = if self.models.is_empty() {
            "any model".to_string()
        } else {
            format!("models {}", self.models.join(", "))
        };
        let from = if self.from.is_empty() {
            "from any address".to_string()
        } else {
            format!("from {}", self.from.join(", "))
        };
        let input = if self.allow_attach_input {
            "attach input: allowed"
        } else {
            "attach input: forbidden"
        };
        let remote = match (self.remote_control, self.include_bypass) {
            (false, false) => "remote control: off",
            (true, false) => "remote control: on, bypass sessions excluded",
            (true, true) => "remote control: on, bypass sessions included",
            (false, true) => "remote control: off (include-bypass has no effect)",
        };
        let privileged = |on: bool| match (on, self.remote_control) {
            (true, true) => "allowed with the PIN",
            (true, false) => "forbidden (needs remote control)",
            (false, _) => "forbidden",
        };
        let enroll = if self.chat_enroll {
            "chat enroll: allowed"
        } else {
            "chat enroll: forbidden"
        };
        let shell = if self.allow_shell {
            "remote shell: allowed with the PIN"
        } else {
            "remote shell: forbidden"
        };
        format!(
            "{repos} · {agents} · {models} · max {} running · {from} · {input} · {remote} · bypass-permissions: {} · no-sandbox: {} · {enroll} · {shell}",
            self.max,
            privileged(self.allow_bypass),
            privileged(self.allow_no_sandbox)
        )
    }
}

fn split_cidr(c: &str) -> Option<(std::net::IpAddr, u32)> {
    let (addr, prefix) = match c.split_once('/') {
        Some((a, p)) => (a, Some(p.parse::<u32>().ok()?)),
        None => (c, None),
    };
    let ip: std::net::IpAddr = addr.parse().ok()?;
    let bits = if ip.is_ipv4() { 32 } else { 128 };
    let prefix = prefix.unwrap_or(bits);
    (prefix <= bits).then_some((ip, prefix))
}

pub fn cidr_within(inner: &str, outer: &str) -> bool {
    let (Some((ip, ip_prefix)), Some((_, outer_prefix))) = (split_cidr(inner), split_cidr(outer))
    else {
        return false;
    };
    ip_prefix >= outer_prefix && crate::worker::cidr_contains(outer, ip)
}

pub fn canonical_repo(raw: &str) -> Result<String, String> {
    let p = Path::new(raw);
    if !p.is_absolute() {
        return Err("repo paths must be absolute".into());
    }
    let canon: PathBuf = std::fs::canonicalize(p).map_err(|_| "the path does not exist")?;
    if !canon.is_dir() {
        return Err("the path is not a directory".into());
    }
    canon
        .to_str()
        .map(str::to_string)
        .ok_or_else(|| "the path is not valid UTF-8".into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reject {
    pub code: &'static str,
    pub reason: String,
}

impl Reject {
    fn bad(reason: impl Into<String>) -> Self {
        Reject {
            code: "bad_params",
            reason: reason.into(),
        }
    }

    fn forbidden(reason: impl Into<String>) -> Self {
        Reject {
            code: "forbidden",
            reason: reason.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Accepted {
    pub repo: Option<String>,
    pub bypass: bool,
    pub no_sandbox: bool,
    pub permission_cards: bool,
    pub checkpoints: bool,
}

impl Accepted {
    pub fn privileged(&self) -> bool {
        self.bypass || self.no_sandbox
    }
}

pub const AUDIT_VALUE_MAX: usize = 256;
const AUDIT_FIELDS: &[&str] = &[
    "run",
    "name",
    "task",
    "task_hash",
    "repo",
    "agent",
    "persona",
    "model",
    "mode",
    "dir",
    "path",
];

pub fn audit_args(params: &Value) -> Value {
    match params {
        Value::Object(m) => {
            let mut out = Map::new();
            for (k, v) in m {
                match v {
                    Value::String(s) if AUDIT_FIELDS.contains(&k.as_str()) => {
                        let bounded = s.chars().take(AUDIT_VALUE_MAX).collect();
                        out.insert(k.clone(), Value::String(bounded));
                    }
                    Value::Bool(b)
                        if matches!(
                            k.as_str(),
                            "no_sandbox" | "permission_cards" | "checkpoints"
                        ) =>
                    {
                        out.insert(k.clone(), Value::Bool(*b));
                    }
                    _ => {}
                }
            }
            let asks = m.get("mode").and_then(Value::as_str) == Some("bypass")
                || m.get("no_sandbox").and_then(Value::as_bool) == Some(true);
            let has_pin = m
                .get("pin")
                .and_then(Value::as_str)
                .is_some_and(|p| !p.is_empty());
            if asks && !has_pin {
                out.insert("pin".into(), Value::String("missing".into()));
            }
            Value::Object(out)
        }
        _ => Value::Object(Map::new()),
    }
}

fn only_keys(obj: &Map<String, Value>, allowed: &[&str]) -> Result<(), Reject> {
    if obj.contains_key("on") {
        return Err(Reject::forbidden("--on is not accepted over a link"));
    }
    match obj.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => Err(Reject::bad(format!(
            "unknown parameter {}",
            tmgr_core::text::truncate_chars(k, 24).0
        ))),
        None => Ok(()),
    }
}

fn object(params: &Value) -> Result<Map<String, Value>, Reject> {
    match params {
        Value::Null => Ok(Map::new()),
        Value::Object(m) => Ok(m.clone()),
        _ => Err(Reject::bad("params must be an object")),
    }
}

fn string<'a>(obj: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, Reject> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(Reject::bad(format!("{key} must be a string"))),
    }
}

fn required<'a>(obj: &'a Map<String, Value>, key: &str) -> Result<&'a str, Reject> {
    string(obj, key)?.ok_or_else(|| Reject::bad(format!("{key} is required")))
}

pub fn validate_run_method(
    method: &str,
    params: &Value,
    scope: &Scope,
    live_runs: u32,
) -> Result<Accepted, Reject> {
    let obj = object(params)?;
    match method {
        "runs.list" => only_keys(&obj, &[]).map(|_| Accepted::default()),
        "runs.get" | "runs.halt" | "runs.remove" => {
            only_keys(&obj, &["run"])?;
            let run = required(&obj, "run")?;
            if grammar::token(run, 64) && !run.contains('/') {
                Ok(Accepted::default())
            } else {
                Err(Reject::bad("invalid run id"))
            }
        }
        "runs.rename" => validate_rename(&obj),
        "runs.resume" | "runs.restart" => validate_revive(&obj, false),
        "runs.fork" => validate_revive(&obj, true),
        "runs.paste_image" => validate_paste(&obj),
        "runs.create" => validate_create(&obj, scope, live_runs),
        "runs.start" => validate_start(&obj, scope, live_runs),
        "attach.open" => validate_attach(&obj),
        _ => Err(Reject::bad("not a run method")),
    }
}

pub const NAME_MAX: usize = 64;

fn validate_revive(obj: &Map<String, Value>, fork: bool) -> Result<Accepted, Reject> {
    only_keys(
        obj,
        if fork {
            &["run", "name", "cols", "rows"]
        } else {
            &["run", "cols", "rows"]
        },
    )?;
    let run = required(obj, "run")?;
    if !grammar::token(run, 64) || run.contains('/') {
        return Err(Reject::bad("invalid run id"));
    }
    if let Some(name) = string(obj, "name")? {
        valid_name(name)?;
    }
    for (key, max) in [
        ("cols", tmgr_ipc::api::limits::MAX_COLS),
        ("rows", tmgr_ipc::api::limits::MAX_ROWS),
    ] {
        if let Some(v) = obj.get(key) {
            let ok = v
                .as_u64()
                .is_some_and(|n| (1..=u64::from(max)).contains(&n));
            if !ok {
                return Err(Reject::bad(format!("{key} is out of range")));
            }
        }
    }
    Ok(Accepted::default())
}

pub fn size_param(params: &Value, key: &str, default: u16) -> u16 {
    params
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|n| u16::try_from(n).ok())
        .unwrap_or(default)
}

pub fn validate_folder_method(method: &str, params: &Value) -> Result<(), Reject> {
    let obj = object(params)?;
    let path = |key: &str, optional: bool| -> Result<(), Reject> {
        match string(&obj, key)? {
            Some(p) if tmgr_ipc::folders::valid_folder_path(p) => Ok(()),
            Some(_) => Err(Reject::bad(format!("invalid {key}"))),
            None if optional => Ok(()),
            None => Err(Reject::bad(format!("{key} is required"))),
        }
    };
    match method {
        "folders.projects" => only_keys(&obj, &[]),
        "folders.browse" => only_keys(&obj, &["dir"]).and_then(|_| path("dir", true)),
        "folders.worktrees" => only_keys(&obj, &["repo"]).and_then(|_| path("repo", true)),
        "folders.pin" | "folders.unpin" => {
            only_keys(&obj, &["path"]).and_then(|_| path("path", false))
        }
        _ => Err(Reject::bad("not a folder method")),
    }
}

fn validate_rename(obj: &Map<String, Value>) -> Result<Accepted, Reject> {
    only_keys(obj, &["run", "name"])?;
    let run = required(obj, "run")?;
    if !grammar::token(run, 64) || run.contains('/') {
        return Err(Reject::bad("invalid run id"));
    }
    let name = required(obj, "name")?;
    valid_name(name)?;
    Ok(Accepted::default())
}

fn valid_name(name: &str) -> Result<(), Reject> {
    let len = name.trim().chars().count();
    if len == 0 || len > NAME_MAX || name.chars().any(char::is_control) {
        return Err(Reject::bad("name must be 1 to 64 printable characters"));
    }
    Ok(())
}

const PASTE_DATA_MAX: usize = crate::paste::MAX_CHUNK.div_ceil(3) * 4;

fn validate_paste(obj: &Map<String, Value>) -> Result<Accepted, Reject> {
    only_keys(obj, &["run", "total", "offset", "data", "bracketed"])?;
    let run = required(obj, "run")?;
    if !grammar::token(run, 64) || run.contains('/') {
        return Err(Reject::bad("invalid run id"));
    }
    let number = |key: &str| {
        obj.get(key)
            .and_then(Value::as_u64)
            .ok_or_else(|| Reject::bad(format!("{key} must be a number")))
    };
    let total = number("total")?;
    if total == 0 || total > crate::paste::MAX_IMAGE as u64 {
        return Err(Reject::bad("the image is larger than 10 MB"));
    }
    if number("offset")? >= total {
        return Err(Reject::bad("offset is past the end of the image"));
    }
    let data = required(obj, "data")?;
    if data.is_empty() || data.len() > PASTE_DATA_MAX {
        return Err(Reject::bad("data is empty or too large for one chunk"));
    }
    if obj.get("bracketed").is_some_and(|v| !v.is_boolean()) {
        return Err(Reject::bad("bracketed must be a boolean"));
    }
    Ok(Accepted::default())
}

fn validate_attach(obj: &Map<String, Value>) -> Result<Accepted, Reject> {
    only_keys(obj, &["run", "read_only", "cols", "rows"])?;
    let run = required(obj, "run")?;
    if !grammar::token(run, 64) || run.contains('/') {
        return Err(Reject::bad("invalid run id"));
    }
    if obj.get("read_only").is_some_and(|v| !v.is_boolean()) {
        return Err(Reject::bad("read_only must be a boolean"));
    }
    for (key, max) in [("cols", 500u64), ("rows", 200u64)] {
        if let Some(v) = obj.get(key) {
            if !v.as_u64().is_some_and(|n| (1..=max).contains(&n)) {
                return Err(Reject::bad(format!("{key} must be between 1 and {max}")));
            }
        }
    }
    Ok(Accepted::default())
}

fn validate_create(obj: &Map<String, Value>, scope: &Scope, live: u32) -> Result<Accepted, Reject> {
    only_keys(
        obj,
        &[
            "task",
            "task_hash",
            "repo",
            "agent",
            "persona",
            "model",
            "mode",
        ],
    )?;
    if let Some(h) = string(obj, "task_hash")? {
        if h.len() != 64
            || !h
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(Reject::bad("task_hash must be 64 lowercase hex characters"));
        }
    }
    let task = required(obj, "task")?;
    if !grammar::token(task, 64) || task.contains('/') {
        return Err(Reject::bad("invalid task reference"));
    }
    let agent = required(obj, "agent")?;
    grammar::agent_name(agent).map_err(|_| Reject::bad("invalid agent name"))?;
    if let Some(v) = string(obj, "persona")? {
        if !grammar::persona_name(v) {
            return Err(Reject::bad("invalid persona"));
        }
    }
    let model = string(obj, "model")?;
    if let Some(v) = model {
        if !grammar::model_name(v) {
            return Err(Reject::bad("invalid model"));
        }
    }
    match string(obj, "mode")? {
        None | Some("default") => {}
        Some("bypass") => return Err(Reject::forbidden("bypass not allowed")),
        Some(_) => return Err(Reject::bad("invalid mode")),
    }
    let repo = required(obj, "repo")?;
    check_scope(repo, agent, model, scope, live)
}

fn validate_start(obj: &Map<String, Value>, scope: &Scope, live: u32) -> Result<Accepted, Reject> {
    only_keys(
        obj,
        &[
            "agent",
            "repo",
            "task",
            "task_hash",
            "name",
            "model",
            "persona",
            "mode",
            "no_sandbox",
            "permission_cards",
            "checkpoints",
            "pin",
        ],
    )?;
    let task = string(obj, "task")?;
    match (task, string(obj, "task_hash")?) {
        (None, Some(_)) => return Err(Reject::bad("task_hash needs a task")),
        (_, Some(h))
            if h.len() != 64
                || !h
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) =>
        {
            return Err(Reject::bad("task_hash must be 64 lowercase hex characters"));
        }
        _ => {}
    }
    if let Some(t) = task {
        if !grammar::token(t, 64) || crate::taskref::parse_local(t).is_none() {
            return Err(Reject::bad("invalid task reference"));
        }
    }
    let agent = required(obj, "agent")?;
    grammar::agent_name(agent).map_err(|_| Reject::bad("invalid agent name"))?;
    if let Some(v) = string(obj, "persona")? {
        if !grammar::persona_name(v) {
            return Err(Reject::bad("invalid persona"));
        }
    }
    let model = string(obj, "model")?;
    if let Some(v) = model {
        if !grammar::model_name(v) {
            return Err(Reject::bad("invalid model"));
        }
    }
    if let Some(name) = string(obj, "name")? {
        valid_name(name)?;
    }
    let bypass = match string(obj, "mode")? {
        None | Some("default") => false,
        Some("bypass") if scope.remote_control && scope.allow_bypass => true,
        Some("bypass") => {
            return Err(Reject::forbidden(
                "bypass-permissions is not allowed on this follower",
            ))
        }
        Some(_) => return Err(Reject::bad("invalid mode")),
    };
    let no_sandbox = match obj.get("no_sandbox") {
        None | Some(Value::Bool(false)) => false,
        Some(Value::Bool(true)) if scope.remote_control && scope.allow_no_sandbox => true,
        Some(Value::Bool(true)) => {
            return Err(Reject::forbidden(
                "running without the sandbox is not allowed on this follower",
            ))
        }
        Some(_) => return Err(Reject::bad("no_sandbox must be a boolean")),
    };
    let permission_cards = match obj.get("permission_cards") {
        None | Some(Value::Bool(false)) => false,
        Some(Value::Bool(true)) if scope.remote_control => true,
        Some(Value::Bool(true)) => {
            return Err(Reject::forbidden(
                "permission cards require remote control on this follower",
            ))
        }
        Some(_) => return Err(Reject::bad("permission_cards must be a boolean")),
    };
    let checkpoints = match obj.get("checkpoints") {
        None | Some(Value::Bool(false)) => false,
        Some(Value::Bool(true)) => true,
        Some(_) => return Err(Reject::bad("checkpoints must be a boolean")),
    };
    let privileged = bypass || no_sandbox;
    if obj.contains_key("pin") && !privileged {
        return Err(Reject::bad("unknown parameter pin"));
    }
    let pin = string(obj, "pin")?;
    if pin.is_some_and(|p| p.chars().count() > PIN_MAX) {
        return Err(Reject::bad("invalid pin"));
    }
    let repo = required(obj, "repo")?;
    let mut accepted = check_scope(repo, agent, model, scope, live)?;
    if privileged && pin.is_none_or(str::is_empty) {
        return Err(Reject::forbidden(PIN_MISSING));
    }
    accepted.bypass = bypass;
    accepted.no_sandbox = no_sandbox;
    accepted.permission_cards = permission_cards;
    accepted.checkpoints = checkpoints;
    Ok(accepted)
}

const PIN_MAX: usize = 256;
pub const PIN_MISSING: &str = "a privileged start needs the follower PIN";

pub(crate) fn check_scope(
    repo: &str,
    agent: &str,
    model: Option<&str>,
    scope: &Scope,
    live: u32,
) -> Result<Accepted, Reject> {
    let canon =
        canonical_repo(repo).map_err(|e| Reject::forbidden(format!("repo refused: {e}")))?;
    if !scope.repos.iter().any(|r| Path::new(&canon).starts_with(r)) {
        return Err(Reject::forbidden("repo is outside the allowed repos"));
    }
    if !scope.agents.iter().any(|a| a == agent) {
        return Err(Reject::forbidden("agent is not allowed"));
    }
    if !scope.models.is_empty() {
        match model {
            Some(m) if scope.models.iter().any(|a| a == m) => {}
            Some(_) => return Err(Reject::forbidden("model is not allowed")),
            None => return Err(Reject::forbidden("a model from the allowlist is required")),
        }
    }
    if live >= scope.max {
        return Err(Reject::forbidden("max running runs reached"));
    }
    Ok(Accepted {
        repo: Some(canon),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scope(repo: &str) -> Scope {
        Scope {
            repos: vec![repo.to_string()],
            agents: vec!["claude-code".into(), "codex".into()],
            models: vec![],
            max: 2,
            from: vec![],
            allow_attach_input: false,
            ..Default::default()
        }
    }

    fn create(repo: &str) -> Value {
        json!({"task":"TM-512","repo":repo,"agent":"codex"})
    }

    #[test]
    fn create_inside_the_scope_is_accepted() {
        let d = crate::testutil::private_tempdir();
        let repo = canonical_repo(d.path().to_str().unwrap()).unwrap();
        let sub = format!("{repo}/sub");
        std::fs::create_dir(&sub).unwrap();
        let s = scope(&repo);
        assert!(validate_run_method("runs.create", &create(&repo), &s, 0).is_ok());
        assert!(validate_run_method("runs.create", &create(&sub), &s, 1).is_ok());
    }

    #[test]
    fn create_outside_the_scope_is_refused() {
        let a = crate::testutil::private_tempdir();
        let b = crate::testutil::private_tempdir();
        let ra = canonical_repo(a.path().to_str().unwrap()).unwrap();
        let rb = canonical_repo(b.path().to_str().unwrap()).unwrap();
        let s = scope(&ra);
        let err = validate_run_method("runs.create", &create(&rb), &s, 0).unwrap_err();
        assert_eq!(err.code, "forbidden");
        let dotdot = format!(
            "{ra}/../{}",
            Path::new(&rb).file_name().unwrap().to_str().unwrap()
        );
        assert!(validate_run_method("runs.create", &create(&dotdot), &s, 0).is_err());
        assert!(validate_run_method("runs.create", &create("/nonexistent-path-x"), &s, 0).is_err());
        assert!(validate_run_method("runs.create", &create("relative/dir"), &s, 0).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_out_of_the_scope_are_refused() {
        let a = crate::testutil::private_tempdir();
        let b = crate::testutil::private_tempdir();
        let ra = canonical_repo(a.path().to_str().unwrap()).unwrap();
        let link = format!("{ra}/escape");
        std::os::unix::fs::symlink(b.path(), &link).unwrap();
        let s = scope(&ra);
        assert!(validate_run_method("runs.create", &create(&link), &s, 0).is_err());
    }

    #[test]
    fn agent_mode_max_and_on_are_enforced() {
        let d = crate::testutil::private_tempdir();
        let repo = canonical_repo(d.path().to_str().unwrap()).unwrap();
        let s = scope(&repo);
        let mut p = create(&repo);
        p["agent"] = json!("aider");
        assert_eq!(
            validate_run_method("runs.create", &p, &s, 0)
                .unwrap_err()
                .code,
            "forbidden"
        );
        let mut p = create(&repo);
        p["mode"] = json!("bypass");
        let e = validate_run_method("runs.create", &p, &s, 0).unwrap_err();
        assert_eq!(e.reason, "bypass not allowed");
        let mut p = create(&repo);
        p["on"] = json!("spark");
        assert_eq!(
            validate_run_method("runs.create", &p, &s, 0)
                .unwrap_err()
                .code,
            "forbidden"
        );
        assert!(validate_run_method("runs.create", &create(&repo), &s, 2).is_err());
        let mut zero = s.clone();
        zero.max = 0;
        assert!(validate_run_method("runs.create", &create(&repo), &zero, 0).is_err());
        assert!(validate_run_method("runs.create", &create(&repo), &Scope::default(), 0).is_err());
    }

    #[test]
    fn the_canonical_repo_is_passed_on() {
        let d = crate::testutil::private_tempdir();
        let repo = canonical_repo(d.path().to_str().unwrap()).unwrap();
        let s = scope(&repo);
        let dotted = format!(
            "{repo}/../{}",
            Path::new(&repo).file_name().unwrap().to_str().unwrap()
        );
        let ok = validate_run_method("runs.create", &create(&dotted), &s, 0).unwrap();
        assert_eq!(ok.repo.as_deref(), Some(repo.as_str()));
    }

    #[test]
    fn models_are_an_allowlist_and_personas_cannot_be_paths() {
        let d = crate::testutil::private_tempdir();
        let repo = canonical_repo(d.path().to_str().unwrap()).unwrap();
        let mut s = scope(&repo);
        s.models = vec!["claude-opus-4".into()];
        let with = |k: &str, v: &str| {
            let mut p = create(&repo);
            p[k] = json!(v);
            p
        };
        assert!(validate_run_method("runs.create", &with("model", "claude-opus-4"), &s, 0).is_ok());
        assert_eq!(
            validate_run_method("runs.create", &with("model", "other"), &s, 0)
                .unwrap_err()
                .reason,
            "model is not allowed"
        );
        assert!(validate_run_method("runs.create", &create(&repo), &s, 0).is_err());
        assert!(validate_run_method("runs.create", &create(&repo), &scope(&repo), 0).is_ok());
        let free = scope(&repo);
        for bad in ["../x", "/etc/passwd", "a/b", ".hidden"] {
            assert!(
                validate_run_method("runs.create", &with("persona", bad), &free, 0).is_err(),
                "{bad}"
            );
        }
        assert!(validate_run_method("runs.create", &with("persona", "Builder"), &free, 0).is_ok());
    }

    fn start(repo: &str) -> Value {
        json!({"agent":"codex","repo":repo})
    }

    fn start_with(repo: &str, k: &str, v: Value) -> Value {
        let mut p = start(repo);
        p[k] = v;
        p
    }

    #[test]
    fn start_inside_the_scope_is_accepted_with_or_without_a_task() {
        let d = crate::testutil::private_tempdir();
        let repo = canonical_repo(d.path().to_str().unwrap()).unwrap();
        let sub = format!("{repo}/sub");
        std::fs::create_dir(&sub).unwrap();
        let s = scope(&repo);
        let ok = |p: Value| validate_run_method("runs.start", &p, &s, 0);
        assert_eq!(
            ok(start(&repo)).unwrap().repo.as_deref(),
            Some(repo.as_str())
        );
        assert!(ok(start(&sub)).is_ok());
        assert!(ok(start_with(&repo, "task", json!("w1:7"))).is_ok());
        assert!(ok(start_with(&repo, "name", json!("  my session "))).is_ok());
        let mut full = start_with(&repo, "task", json!("w1:7"));
        full["task_hash"] = json!("a".repeat(64));
        full["mode"] = json!("default");
        full["no_sandbox"] = json!(false);
        full["model"] = json!("m1");
        full["persona"] = json!("Builder");
        assert!(ok(full).is_ok());
    }

    #[test]
    fn start_outside_the_scope_or_with_a_broken_path_is_forbidden() {
        let a = crate::testutil::private_tempdir();
        let b = crate::testutil::private_tempdir();
        let ra = canonical_repo(a.path().to_str().unwrap()).unwrap();
        let rb = canonical_repo(b.path().to_str().unwrap()).unwrap();
        let s = scope(&ra);
        let err = validate_run_method("runs.start", &start(&rb), &s, 0).unwrap_err();
        assert_eq!(
            (err.code, err.reason.as_str()),
            ("forbidden", "repo is outside the allowed repos")
        );
        let dotdot = format!(
            "{ra}/../{}",
            Path::new(&rb).file_name().unwrap().to_str().unwrap()
        );
        for bad in [dotdot.as_str(), "/nonexistent-path-x", "relative/dir"] {
            let e = validate_run_method("runs.start", &start(bad), &s, 0).unwrap_err();
            assert_eq!(e.code, "forbidden", "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn start_through_a_symlink_out_of_the_scope_is_forbidden() {
        let a = crate::testutil::private_tempdir();
        let b = crate::testutil::private_tempdir();
        let ra = canonical_repo(a.path().to_str().unwrap()).unwrap();
        let link = format!("{ra}/escape");
        std::os::unix::fs::symlink(b.path(), &link).unwrap();
        let e = validate_run_method("runs.start", &start(&link), &scope(&ra), 0).unwrap_err();
        assert_eq!(e.code, "forbidden");
    }

    #[test]
    fn start_enforces_agent_models_and_max() {
        let d = crate::testutil::private_tempdir();
        let repo = canonical_repo(d.path().to_str().unwrap()).unwrap();
        let s = scope(&repo);
        let e = validate_run_method(
            "runs.start",
            &start_with(&repo, "agent", json!("aider")),
            &s,
            0,
        )
        .unwrap_err();
        assert_eq!(
            (e.code, e.reason.as_str()),
            ("forbidden", "agent is not allowed")
        );
        let e = validate_run_method("runs.start", &start(&repo), &s, 2).unwrap_err();
        assert_eq!(e.reason, "max running runs reached");
        let mut limited = s.clone();
        limited.models = vec!["m1".into()];
        assert!(validate_run_method("runs.start", &start(&repo), &limited, 0).is_err());
        let ok = start_with(&repo, "model", json!("m1"));
        assert!(validate_run_method("runs.start", &ok, &limited, 0).is_ok());
    }

    #[test]
    fn start_refuses_bypass_and_no_sandbox_with_the_follower_reasons() {
        let d = crate::testutil::private_tempdir();
        let repo = canonical_repo(d.path().to_str().unwrap()).unwrap();
        let s = scope(&repo);
        let check = |k: &str, v: Value| {
            validate_run_method("runs.start", &start_with(&repo, k, v), &s, 0).unwrap_err()
        };
        let e = check("mode", json!("bypass"));
        assert_eq!(
            (e.code, e.reason.as_str()),
            (
                "forbidden",
                "bypass-permissions is not allowed on this follower"
            )
        );
        assert_eq!(check("mode", json!("yolo")).code, "bad_params");
        let e = check("no_sandbox", json!(true));
        assert_eq!(
            (e.code, e.reason.as_str()),
            (
                "forbidden",
                "running without the sandbox is not allowed on this follower"
            )
        );
        for bad in [json!("true"), json!(1), json!(null)] {
            assert_eq!(check("no_sandbox", bad).code, "bad_params");
        }
    }

    fn privileged_scope(repo: &str, remote: bool, bypass: bool, no_sandbox: bool) -> Scope {
        Scope {
            remote_control: remote,
            allow_bypass: bypass,
            allow_no_sandbox: no_sandbox,
            ..scope(repo)
        }
    }

    #[test]
    fn privileged_starts_are_admitted_with_the_opt_in_remote_control_and_a_pin() {
        let d = crate::testutil::private_tempdir();
        let repo = canonical_repo(d.path().to_str().unwrap()).unwrap();
        let s = privileged_scope(&repo, true, true, true);
        let run = |p: &Value| validate_run_method("runs.start", p, &s, 0);
        let mut p = start_with(&repo, "mode", json!("bypass"));
        assert_eq!(
            run(&p).unwrap_err().reason,
            "a privileged start needs the follower PIN"
        );
        p["pin"] = json!("");
        assert_eq!(
            run(&p).unwrap_err().reason,
            "a privileged start needs the follower PIN"
        );
        p["pin"] = json!("123456");
        let a = run(&p).unwrap();
        assert!(a.bypass && !a.no_sandbox && a.privileged());
        let mut q = start_with(&repo, "no_sandbox", json!(true));
        q["pin"] = json!("123456");
        let a = run(&q).unwrap();
        assert!(!a.bypass && a.no_sandbox);
        p["pin"] = json!("x".repeat(PIN_MAX + 1));
        assert_eq!(run(&p).unwrap_err().code, "bad_params");
        p["pin"] = json!(7);
        assert_eq!(run(&p).unwrap_err().code, "bad_params");
        let mut outside = start_with(&repo, "mode", json!("bypass"));
        outside["pin"] = json!("123456");
        outside["agent"] = json!("other-agent");
        assert_eq!(run(&outside).unwrap_err().reason, "agent is not allowed");
        let one = privileged_scope(&repo, true, true, false);
        assert!(validate_run_method("runs.start", &q, &one, 0).is_err());
    }

    #[test]
    fn privileged_starts_are_refused_without_remote_control_or_the_opt_in_even_with_a_pin() {
        let d = crate::testutil::private_tempdir();
        let repo = canonical_repo(d.path().to_str().unwrap()).unwrap();
        for s in [
            privileged_scope(&repo, false, true, true),
            privileged_scope(&repo, true, false, false),
            privileged_scope(&repo, false, false, false),
        ] {
            for (k, v, why) in [
                (
                    "mode",
                    json!("bypass"),
                    "bypass-permissions is not allowed on this follower",
                ),
                (
                    "no_sandbox",
                    json!(true),
                    "running without the sandbox is not allowed on this follower",
                ),
            ] {
                let mut p = start_with(&repo, k, v);
                p["pin"] = json!("123456");
                let e = validate_run_method("runs.start", &p, &s, 0).unwrap_err();
                assert_eq!((e.code, e.reason.as_str()), ("forbidden", why));
            }
        }
    }

    #[test]
    fn a_pin_without_a_privileged_request_is_an_unknown_parameter() {
        let d = crate::testutil::private_tempdir();
        let repo = canonical_repo(d.path().to_str().unwrap()).unwrap();
        let s = privileged_scope(&repo, true, true, true);
        let p = start_with(&repo, "pin", json!("123456"));
        let e = validate_run_method("runs.start", &p, &s, 0).unwrap_err();
        assert_eq!(
            (e.code, e.reason.as_str()),
            ("bad_params", "unknown parameter pin")
        );
    }

    #[test]
    fn create_keeps_refusing_bypass_even_when_it_is_opted_in() {
        let d = crate::testutil::private_tempdir();
        let repo = canonical_repo(d.path().to_str().unwrap()).unwrap();
        let s = privileged_scope(&repo, true, true, true);
        let mut p = create(&repo);
        p["mode"] = json!("bypass");
        let e = validate_run_method("runs.create", &p, &s, 0).unwrap_err();
        assert_eq!(e.reason, "bypass not allowed");
    }

    #[test]
    fn an_old_scope_without_the_new_fields_reads_as_off_and_a_round_trip_keeps_them() {
        let old: Scope = toml::from_str("repos = [\"/srv/a\"]\nremote_control = true\n").unwrap();
        assert!(old.remote_control && !old.allow_bypass && !old.allow_no_sandbox);
        let text = toml::to_string(&old).unwrap();
        assert!(!text.contains("allow_bypass") && !text.contains("allow_no_sandbox"));
        let on = Scope {
            allow_bypass: true,
            allow_no_sandbox: true,
            ..old
        };
        let back: Scope = toml::from_str(&toml::to_string(&on).unwrap()).unwrap();
        assert_eq!(back, on);
    }

    #[test]
    fn allow_shell_defaults_off_is_not_written_when_off_widens_and_is_summarized() {
        let old: Scope = toml::from_str("max = 1").unwrap();
        assert!(!old.allow_shell);
        assert!(!toml::to_string(&old).unwrap().contains("allow_shell"));
        let on = Scope {
            allow_shell: true,
            ..old.clone()
        };
        assert!(toml::to_string(&on).unwrap().contains("allow_shell = true"));
        let back: Scope = toml::from_str(&toml::to_string(&on).unwrap()).unwrap();
        assert!(back.allow_shell);
        assert!(on.widens(&old));
        assert!(!old.widens(&on));
        assert!(old.summary().contains("remote shell: forbidden"));
        assert!(on.summary().contains("remote shell: allowed"));
    }

    #[test]
    fn allow_shell_is_independent_of_remote_control_and_visibility() {
        let shell = Scope {
            allow_shell: true,
            ..scope("/srv/a")
        };
        assert!(!shell.remote_control && !shell.controls(false));
        assert!(!shell.may_see(false, false) && !shell.may_input(false, false));
        assert!(shell.may_see(true, false));
        let remote = Scope {
            remote_control: true,
            ..scope("/srv/a")
        };
        assert!(!remote.allow_shell);
        assert!(remote.may_see(false, false) && remote.may_input(false, false));
    }

    #[test]
    fn chat_enroll_defaults_off_for_old_records_is_not_written_when_off_and_widens_when_turned_on()
    {
        let old: Scope = toml::from_str("max = 1").unwrap();
        assert!(!old.chat_enroll);
        assert!(!toml::to_string(&old).unwrap().contains("chat_enroll"));
        let on = Scope {
            chat_enroll: true,
            ..old.clone()
        };
        assert!(toml::to_string(&on).unwrap().contains("chat_enroll = true"));
        let back: Scope = toml::from_str(&toml::to_string(&on).unwrap()).unwrap();
        assert!(back.chat_enroll);
        assert!(on.widens(&old));
        assert!(!old.widens(&on));
        assert!(old.summary().contains("chat enroll: forbidden"));
        assert!(on.summary().contains("chat enroll: allowed"));
    }

    #[test]
    fn turning_the_privileged_opt_ins_on_widens_and_the_summary_tells_the_truth() {
        let base = Scope::default();
        for f in [
            |s: &mut Scope| s.allow_bypass = true,
            |s: &mut Scope| s.allow_no_sandbox = true,
        ] {
            let mut on = base.clone();
            f(&mut on);
            assert!(on.widens(&base));
            assert!(!base.widens(&on));
        }
        assert!(base.summary().contains("bypass-permissions: forbidden"));
        let mut s = Scope {
            allow_bypass: true,
            ..Default::default()
        };
        assert!(s
            .summary()
            .contains("bypass-permissions: forbidden (needs remote control)"));
        s.remote_control = true;
        s.allow_no_sandbox = true;
        let sum = s.summary();
        assert!(sum.contains("bypass-permissions: allowed with the PIN"));
        assert!(sum.contains("no-sandbox: allowed with the PIN"));
    }

    #[test]
    fn audit_args_mark_a_privileged_request_without_a_pin_as_missing() {
        let a = audit_args(&json!({"mode":"bypass"}));
        assert_eq!(a, json!({"mode":"bypass","pin":"missing"}));
        let a = audit_args(&json!({"mode":"bypass","pin":""}));
        assert_eq!(a["pin"], "missing");
        assert_eq!(
            audit_args(&json!({"mode":"default"})),
            json!({"mode":"default"})
        );
    }

    #[test]
    fn audit_args_never_copy_the_pin() {
        let a = audit_args(&json!({"mode":"bypass","no_sandbox":true,"pin":"123456"}));
        assert_eq!(a, json!({"mode":"bypass","no_sandbox":true}));
    }

    #[test]
    fn start_refuses_bad_names_tasks_and_foreign_keys() {
        let d = crate::testutil::private_tempdir();
        let repo = canonical_repo(d.path().to_str().unwrap()).unwrap();
        let s = scope(&repo);
        let refused = |k: &str, v: Value| {
            validate_run_method("runs.start", &start_with(&repo, k, v), &s, 0)
                .unwrap_err()
                .code
        };
        for name in [
            json!(""),
            json!("   "),
            json!("x".repeat(65)),
            json!("a\u{1b}b"),
            json!("a\nb"),
        ] {
            assert_eq!(refused("name", name), "bad_params");
        }
        assert!(validate_run_method(
            "runs.start",
            &start_with(&repo, "name", json!("x".repeat(64))),
            &s,
            0
        )
        .is_ok());
        for task in ["TM-1", "c1:2", "w1:0", "#5", "w1:7/x", ""] {
            assert_eq!(refused("task", json!(task)), "bad_params", "{task}");
        }
        assert_eq!(refused("task_hash", json!("a".repeat(64))), "bad_params");
        let mut bad_hash = start_with(&repo, "task", json!("w1:7"));
        bad_hash["task_hash"] = json!("ab");
        assert!(validate_run_method("runs.start", &bad_hash, &s, 0).is_err());
        assert_eq!(refused("prompt", json!("do it")), "bad_params");
        assert_eq!(refused("cwd", json!("/")), "bad_params");
        assert_eq!(refused("on", json!("spark")), "forbidden");
        assert_eq!(refused("agent", json!(5)), "bad_params");
    }

    #[test]
    fn start_needs_a_repo_and_an_agent_in_the_params() {
        let d = crate::testutil::private_tempdir();
        let repo = canonical_repo(d.path().to_str().unwrap()).unwrap();
        let s = scope(&repo);
        assert!(validate_run_method("runs.start", &json!({"agent":"codex"}), &s, 0).is_err());
        assert!(validate_run_method("runs.start", &json!({"repo":repo}), &s, 0).is_err());
    }

    #[test]
    fn audit_args_keep_a_boolean_no_sandbox_only() {
        let a = audit_args(&json!({"no_sandbox":true,"prompt":"x","mode":"default"}));
        assert_eq!(
            a,
            json!({"no_sandbox":true,"mode":"default","pin":"missing"})
        );
        assert_eq!(audit_args(&json!({"no_sandbox":"yes"})), json!({}));
    }

    #[test]
    fn parameter_shapes_are_strict() {
        let s = Scope::default();
        assert!(validate_run_method("runs.list", &Value::Null, &s, 0).is_ok());
        assert!(validate_run_method("runs.list", &json!({"x":1}), &s, 0).is_err());
        assert!(validate_run_method("runs.get", &json!({"run":"r-1"}), &s, 0).is_ok());
        assert!(validate_run_method("runs.get", &json!({"run":"../x"}), &s, 0).is_err());
        assert!(validate_run_method("runs.halt", &json!({}), &s, 0).is_err());
        assert!(validate_run_method("runs.halt", &json!([1]), &s, 0).is_err());
        assert!(validate_run_method("runs.get", &json!({"run":5}), &s, 0).is_err());
    }

    #[test]
    fn widening_is_detected() {
        let base = Scope {
            repos: vec!["/srv/a".into()],
            agents: vec!["codex".into()],
            models: vec!["m1".into()],
            max: 2,
            from: vec!["192.0.2.0/24".into()],
            allow_attach_input: false,
            ..Default::default()
        };
        assert!(!base.widens(&base));
        let mut narrower = base.clone();
        narrower.repos = vec!["/srv/a/sub".into()];
        narrower.max = 1;
        narrower.from = vec!["192.0.2.0/24".into()];
        assert!(!narrower.widens(&base));
        for f in [
            |s: &mut Scope| s.repos.push("/srv/b".into()),
            |s: &mut Scope| s.repos = vec!["/srv".into()],
            |s: &mut Scope| s.agents.push("claude-code".into()),
            |s: &mut Scope| s.max = 3,
            |s: &mut Scope| s.models.clear(),
            |s: &mut Scope| s.models.push("m2".into()),
            |s: &mut Scope| s.from.clear(),
            |s: &mut Scope| s.from.push("198.51.100.1".into()),
            |s: &mut Scope| s.allow_attach_input = true,
        ] {
            let mut wider = base.clone();
            f(&mut wider);
            assert!(wider.widens(&base));
        }
        let mut input_on = base.clone();
        input_on.allow_attach_input = true;
        assert!(!base.widens(&input_on));
        let mut any_to_cidr = base.clone();
        any_to_cidr.from.clear();
        assert!(!base.widens(&any_to_cidr));
    }

    #[test]
    fn cidrs_are_compared_by_containment() {
        assert!(cidr_within("192.0.2.0/25", "192.0.2.0/24"));
        assert!(cidr_within("192.0.2.77", "192.0.2.0/24"));
        assert!(cidr_within("192.0.2.0/24", "192.0.2.0/24"));
        assert!(!cidr_within("192.0.2.0/24", "192.0.2.0/25"));
        assert!(!cidr_within("192.0.2.0/23", "192.0.2.0/24"));
        assert!(!cidr_within("198.51.100.0/24", "192.0.2.0/24"));
        assert!(!cidr_within("2001:db8::/48", "192.0.2.0/24"));
        assert!(cidr_within("2001:db8:1::/48", "2001:db8::/32"));
        assert!(!cidr_within("nonsense", "192.0.2.0/24"));
        let old = Scope {
            from: vec!["192.0.2.0/24".into()],
            ..Scope::default()
        };
        let narrower = Scope {
            from: vec!["192.0.2.128/25".into(), "192.0.2.5".into()],
            ..Scope::default()
        };
        let wider = Scope {
            from: vec!["192.0.0.0/16".into()],
            ..Scope::default()
        };
        assert!(!narrower.widens(&old));
        assert!(wider.widens(&old));
    }

    #[test]
    fn audit_args_keep_only_short_string_fields() {
        let a = audit_args(&json!({"task":"TM-1","n":5,"nested":{"a":1}}));
        assert_eq!(a, json!({"task":"TM-1"}));
    }

    #[test]
    fn audit_args_drop_unknown_fields_and_bound_the_values() {
        let long = "x".repeat(5000);
        let a = audit_args(&json!({"text":"typed","\u{1b}[2Jevil":"v","run":long}));
        let m = a.as_object().unwrap();
        assert_eq!(m.keys().collect::<Vec<_>>(), ["run"]);
        assert_eq!(m["run"].as_str().unwrap().chars().count(), AUDIT_VALUE_MAX);
    }

    #[test]
    fn access_needs_remote_control_and_bypass_needs_its_own_flag() {
        let mut s = Scope::default();
        for bypass in [false, true] {
            assert!(s.may_see(true, bypass));
            assert!(!s.may_see(false, bypass));
            assert!(!s.may_input(false, bypass));
        }
        s.include_bypass = true;
        assert!(!s.may_see(false, false) && !s.may_see(false, true));
        assert!(!s.may_input(false, true));
        s.remote_control = true;
        s.include_bypass = false;
        assert!(s.may_see(false, false) && s.may_input(false, false));
        assert!(!s.may_see(false, true) && !s.may_input(false, true));
        s.include_bypass = true;
        assert!(s.may_see(false, true) && s.may_input(false, true));
    }

    #[test]
    fn owned_input_keeps_the_old_rule_unless_remote_control_applies() {
        let mut s = Scope::default();
        assert!(!s.may_input(true, false));
        s.allow_attach_input = true;
        assert!(s.may_input(true, false) && s.may_input(true, true));
        s.allow_attach_input = false;
        s.remote_control = true;
        assert!(s.may_input(true, false) && !s.may_input(true, true));
    }

    #[test]
    fn bypass_is_detected_from_every_form() {
        let mut s = serde_json::from_value::<tmgr_ipc::api::SessionInfo>(json!({
            "id": "s_x", "name": "n", "argv": [], "cwd": "/", "profile": null,
            "state": {"kind": "working", "since_ms": 1, "detail": null, "exit_code": null},
            "created_ms": 1, "cols": 80, "rows": 24, "shim_pid": 1, "child_pid": 2
        }))
        .unwrap();
        assert!(!is_bypass_session(&s));
        s.no_sandbox = true;
        assert!(is_bypass_session(&s));
        s.no_sandbox = false;
        s.permission_mode = Some("bypass".into());
        assert!(is_bypass_session(&s));
        s.permission_mode = None;
        s.argv = vec!["claude".into(), "--dangerously-skip-permissions".into()];
        assert!(is_bypass_session(&s));
    }

    #[test]
    fn start_validates_permission_cards_and_checkpoints_and_audits_them() {
        let d = crate::testutil::private_tempdir();
        let repo = canonical_repo(d.path().to_str().unwrap()).unwrap();
        let mut s = scope(&repo);
        let e = validate_run_method(
            "runs.start",
            &start_with(&repo, "permission_cards", json!(true)),
            &s,
            0,
        )
        .unwrap_err();
        assert_eq!(e.code, "forbidden");
        s.remote_control = true;
        let mut both = start_with(&repo, "permission_cards", json!(true));
        both["checkpoints"] = json!(true);
        let acc = validate_run_method("runs.start", &both, &s, 0).unwrap();
        assert!(acc.permission_cards && acc.checkpoints);
        let audited = audit_args(&both);
        assert_eq!(audited["permission_cards"], json!(true));
        assert_eq!(audited["checkpoints"], json!(true));
        let bad = start_with(&repo, "checkpoints", json!("yes"));
        assert_eq!(
            validate_run_method("runs.start", &bad, &s, 0)
                .unwrap_err()
                .code,
            "bad_params"
        );
    }
}
