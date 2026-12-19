use super::handoff::{has_permission_modes, supports, switch_err};
use super::*;
use crate::handoff_store::HandoffStore;
use crate::switch::{self as sw, Carry, SwitchError, Target};
use tmgr_ipc::api::{SwitchReq, SwitchResp};

const INT_WAIT: Duration = Duration::from_secs(10);
const TERM_WAIT: Duration = Duration::from_secs(5);
const SCREEN_LINES: u32 = 400;

#[derive(Debug, Clone, Default)]
pub(crate) struct SwitchOpts {
    pub keep_bypass: bool,
    pub manual: bool,
    pub allow_automation_blocked: bool,
    pub model: Option<String>,
}

#[derive(Debug)]
pub(crate) struct SwitchOut {
    pub new_session: SessionInfo,
    pub packet_id: String,
    pub warnings: Vec<String>,
}

struct Plan {
    session: Arc<Session>,
    target: Target,
    carry: Carry,
    keep_bypass: bool,
    model: Option<String>,
}

fn switched_run_req(old: &SessionInfo, plan: &Plan, prompt: &str) -> Result<RunCreateReq, ApiErr> {
    let permission_mode =
        has_permission_modes(plan.target.profile()).then_some(plan.carry.mode.as_str());
    let no_sandbox = (plan.keep_bypass && old.no_sandbox).then(|| tmgr_ipc::api::NoSandbox {
        env: std::collections::BTreeMap::new(),
    });
    let name = lock(&plan.session.inner).meta.carried_switch_name();
    serde_json::from_value(serde_json::json!({
        "profile": plan.target.profile(),
        "cwd": old.cwd,
        "name": name,
        "task": old.task,
        "permission_mode": permission_mode,
        "no_sandbox": no_sandbox,
        "model": plan.model.as_deref().filter(|model| *model != "default"),
        "parent_session": old.id,
        "prompt": prompt,
    }))
    .map_err(|e| api(ErrorCode::Internal, e.to_string()))
}

pub(super) struct SwitchGuard<'a> {
    rt: &'a Runner,
    id: String,
}

impl Drop for SwitchGuard<'_> {
    fn drop(&mut self) {
        lock(&self.rt.switch_lock).remove(&self.id);
    }
}

fn refuse(m: impl Into<String>) -> ApiErr {
    api(ErrorCode::InvalidParams, m)
}

fn switch_target(old: &SessionInfo, to: Target, model: Option<&str>) -> Result<Target, ApiErr> {
    if old.profile.as_deref() == Some(to.profile()) && model.is_some() {
        if let Some(why) = sw::refusal(old) {
            return Err(refuse(why));
        }
        Ok(to)
    } else {
        sw::check(old, Some(to)).map_err(switch_err)
    }
}

pub(super) fn successor_matches_model(session: &SessionInfo, model: &str) -> bool {
    let mut found = 0usize;
    let mut matched = false;
    let mut iter = session.argv.iter().skip(1);
    while let Some(arg) = iter.next() {
        if arg == "--" {
            break;
        }
        if arg == "-m" || arg.starts_with("-m=") || arg.starts_with("--model=") {
            return false;
        }
        if arg == "--model" {
            found += 1;
            if iter.next().map(String::as_str) == Some(model) {
                matched = true;
            }
        }
    }
    if model == "default" {
        found == 0
    } else {
        found == 1 && matched
    }
}

fn preflight_switch_command(
    prof: &Profile,
    model: Option<&str>,
    path: &std::ffi::OsStr,
) -> Result<(), ApiErr> {
    let argv = prof
        .argv(model.filter(|model| *model != "default"))
        .map_err(refuse)?;
    let command = argv
        .first()
        .ok_or_else(|| refuse("profile has no command"))?;
    resolve_exe(command, path, None).map_err(refuse)?;
    Ok(())
}

impl Runner {
    pub(super) fn switch_dispatch(
        self: &Arc<Self>,
        conn: &Conn,
        p: &Value,
    ) -> Result<Value, ApiErr> {
        if conn.client != CLIENT_CLI && conn.client != CLIENT_DESKTOP {
            return Err(api(
                ErrorCode::Forbidden,
                "sessions.switch is accepted only from the tmgr CLI or the desktop app",
            ));
        }
        if p.get("permission_mode").and_then(Value::as_str) == Some("bypass") {
            return Err(refuse("use keep_bypass to carry bypass mode on switch"));
        }
        let req: SwitchReq = params(p)?;
        let to = Target::of_profile(Some(&req.to)).ok_or_else(|| {
            refuse("to must be a built-in claude-code, codex, opencode, agy, cursor-agent or aider")
        })?;
        let out = self.switch_session(
            &req.session,
            to,
            SwitchOpts {
                keep_bypass: req.keep_bypass,
                manual: true,
                allow_automation_blocked: true,
                model: req.model,
            },
        )?;
        log(&format!(
            "session {} switched to {} ({}) {}",
            req.session,
            out.new_session.id,
            to.profile(),
            format_audit(&conn.client, "switch-agent")
        ));
        Ok(to_json(&SwitchResp {
            new_session: out.new_session,
            packet_id: out.packet_id,
            warnings: out.warnings,
        }))
    }

    pub(crate) fn switch_session(
        self: &Arc<Self>,
        old_id: &str,
        to: Target,
        opts: SwitchOpts,
    ) -> Result<SwitchOut, ApiErr> {
        self.switch_session_bound(old_id, to, opts, None)
    }

    pub(super) fn switch_session_bound(
        self: &Arc<Self>,
        old_id: &str,
        to: Target,
        opts: SwitchOpts,
        expected: Option<(&str, &str)>,
    ) -> Result<SwitchOut, ApiErr> {
        let _guard = self.switch_guard(old_id)?;
        if let Some((profile, model)) = expected {
            let session = self
                .session(old_id)
                .ok_or_else(|| refuse("source session changed; refresh the room"))?;
            let old = session.info();
            if session.is_exited()
                || old.profile.as_deref() != Some(profile)
                || self.switch_source_model(&old) != model
            {
                return Err(refuse("source session changed; refresh the room"));
            }
        }
        let plan = self.switch_preflight(old_id, to, opts)?;
        let source_room = tmgr_ipc::chat::RoomRef::session(self.chat.machine(), old_id);
        for queued_id in self.chat.queued_ids(&source_room) {
            self.chat.cancel(&source_room, &queued_id);
        }
        let pre_old = plan.session.info();
        let pre_sessions: Vec<SessionInfo> = self.all().iter().map(|x| x.info()).collect();
        let background = sw::snapshot_background_work(&pre_old, &pre_sessions);
        let screen = plan.session.text(Some(SCREEN_LINES)).lines;
        let pinned_source = self.pin_source_transcript(&pre_old);
        let ran = self.stop_and_wait(&plan.session, plan.target, INT_WAIT, TERM_WAIT)?;
        let old = plan.session.info();
        if !ran {
            self.require_packet(&old, plan.target)?;
        }
        let (preloaded, pinned_export) = self.load_pinned_source(&old, pinned_source);
        let sessions: Vec<SessionInfo> = self.all().iter().map(|x| x.info()).collect();
        let (inputs, fallback_warn) =
            sw::prepare_inputs_with_session(&old, &sessions, plan.target, None, &screen, preloaded)
                .map_err(switch_err)?;
        let store = HandoffStore::open(&self.cfg.dir)
            .map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
        let mut random = [0u8; 10];
        getrandom::fill(&mut random).map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
        let handoff = sw::build_handoff(
            &store,
            &self.chat,
            &old,
            &inputs,
            plan.target,
            &plan.carry,
            &background,
            now_ms(),
            random,
        )
        .map_err(switch_err)?;
        let existing = self.started_from(
            &store,
            &old.id,
            plan.target.profile(),
            handoff.packet.created_ms,
        );
        if let (Some(session), Some(model)) = (&existing, plan.model.as_deref()) {
            if !successor_matches_model(session, model) {
                return Err(refuse(format!(
                    "this source already has successor {}; it uses a different model",
                    session.id
                )));
            }
        }
        let value = serde_json::to_value(&handoff.packet)
            .map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
        let (new_session, already_staged) = match existing {
            Some(existing) => (existing, false),
            None => {
                let packet_json = serde_json::to_vec_pretty(&value)
                    .map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
                let staged = StagedHandoff {
                    packet_json,
                    handoff_md: handoff.prompt.clone(),
                    masked_exports: pinned_export.into_iter().collect(),
                    exports: inputs.exports,
                };
                (
                    self.start_switched(&old, &plan, &handoff.prompt, staged)?,
                    true,
                )
            }
        };
        let mut warnings = self.finish_handoff(
            &store,
            &new_session.id,
            &value,
            &handoff.packet,
            plan.target,
            already_staged,
        );
        if let Some(w) = fallback_warn {
            warnings.push(w);
        }
        if plan.carry.fell_back {
            warnings.push(format!(
                "{} cannot run the old permission mode; the new session started in ask mode",
                plan.target.profile()
            ));
        }
        if plan.carry.bypass_dropped {
            warnings.push("bypass was not carried to the new session".into());
        }
        Ok(SwitchOut {
            new_session,
            packet_id: handoff.packet_id,
            warnings,
        })
    }

    pub(super) fn is_switching(&self, id: &str) -> bool {
        lock(&self.switch_lock).contains(id)
    }

    pub(super) fn switch_guard(&self, id: &str) -> Result<SwitchGuard<'_>, ApiErr> {
        if !lock(&self.switch_lock).insert(id.to_string()) {
            return Err(api(
                ErrorCode::Busy,
                "a switch of this session is already running",
            ));
        }
        Ok(SwitchGuard {
            rt: self,
            id: id.to_string(),
        })
    }

    fn switch_preflight(&self, old_id: &str, to: Target, opts: SwitchOpts) -> Result<Plan, ApiErr> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let user_profiles = profile::user_dir();
        self.switch_preflight_in(
            old_id,
            to,
            opts,
            &path,
            home.as_deref(),
            user_profiles.as_deref(),
        )
    }

    fn switch_preflight_in(
        &self,
        old_id: &str,
        to: Target,
        opts: SwitchOpts,
        path: &std::ffi::OsStr,
        home: Option<&Path>,
        user_profiles: Option<&Path>,
    ) -> Result<Plan, ApiErr> {
        if let Some(model) = opts.model.as_deref() {
            if model != "default" && !profile::valid_model(model) {
                return Err(refuse(format!("invalid model value {model:?}")));
            }
        }
        if !opts.allow_automation_blocked
            && crate::manager::is_automation_blocked_profile(to.profile())
        {
            return Err(refuse(crate::manager::automation_blocked_error(
                to.profile(),
            )));
        }
        if !valid_session_id(old_id) {
            return Err(api(ErrorCode::InvalidParams, "invalid session id"));
        }
        let session = self
            .session(old_id)
            .ok_or_else(|| api(ErrorCode::NotFound, "no such session"))?;
        let old = session.info();
        if old.profile.as_deref() == Some(to.profile())
            && opts
                .model
                .as_deref()
                .is_some_and(|model| successor_matches_model(&old, model))
        {
            return Err(refuse("the session already runs the requested model"));
        }
        if old.manager {
            return Err(refuse("the manager session cannot be switched"));
        }
        let target = switch_target(&old, to, opts.model.as_deref())?;
        if (old.permission_mode.as_deref() == Some("bypass") || old.no_sandbox) && !opts.manual {
            return Err(refuse(
                "sessions in bypass or no-sandbox mode cannot be switched automatically; the owner must initiate the switch",
            ));
        }
        let keep_bypass = opts.manual && opts.keep_bypass;
        let carry = sw::carry(&old, target, keep_bypass, supports).map_err(switch_err)?;
        if session.is_exited() {
            self.require_packet(&old, target)?;
        }
        let (set, _) = ProfileSet::load(user_profiles);
        let prof = known_profile(&set, target.profile())?;
        if prof.source != profile::Source::Builtin {
            return Err(refuse(format!(
                "{} is overridden by a custom profile; switching supports built-in profiles only",
                target.profile()
            )));
        }
        if !opts.allow_automation_blocked {
            let argv = prof
                .argv(opts.model.as_deref().filter(|m| *m != "default"))
                .map_err(refuse)?;
            if let Some(blocked) = crate::manager::argv_automation_blocked(&argv) {
                return Err(refuse(crate::manager::automation_blocked_error(blocked)));
            }
        }
        preflight_switch_command(prof, opts.model.as_deref(), path)?;
        if !Path::new(&old.cwd).is_dir() {
            return Err(refuse("the working directory of the session is gone"));
        }
        self.check_parent_preflight(&old.id, old.task)?;
        let bin = self
            .cfg
            .self_exe
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("tmgr");
        let problem = home.and_then(|home| login::login_problem(prof, home, bin));
        if let Some(p) = problem {
            return Err(refuse(format!(
                "{} is not ready to start: {p}",
                target.profile()
            )));
        }
        Ok(Plan {
            session,
            target,
            carry,
            keep_bypass,
            model: opts.model,
        })
    }

    fn require_packet(&self, old: &SessionInfo, target: Target) -> Result<(), ApiErr> {
        let store = HandoffStore::open(&self.cfg.dir)
            .map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
        if store
            .find_for(&old.id, target.name(), old.state.since_ms)
            .is_none()
        {
            return Err(refuse(
                "the session has already exited and has no unfinished handoff to resume",
            ));
        }
        Ok(())
    }

    fn stop_and_wait(
        &self,
        s: &Arc<Session>,
        target: Target,
        int_wait: Duration,
        term_wait: Duration,
    ) -> Result<bool, ApiErr> {
        if s.is_exited() {
            return Ok(false);
        }
        if !s.has_shim() {
            return Err(switch_err(SwitchError::Conflict(format!(
                "{} cannot be stopped",
                s.info().name
            ))));
        }
        let reason = format!("handed to {}", target.name());
        for (sig, wait) in [(libc::SIGINT, int_wait), (libc::SIGTERM, term_wait)] {
            self.signal_session(s, sig, Some(&reason));
            let end = Instant::now() + wait;
            while Instant::now() < end {
                if s.is_exited() {
                    return Ok(true);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if s.is_exited() {
                return Ok(true);
            }
        }
        Err(switch_err(SwitchError::Conflict(format!(
            "{} is still running",
            s.info().name
        ))))
    }

    fn started_from(
        &self,
        store: &HandoffStore,
        old_id: &str,
        target: &str,
        after_ms: u64,
    ) -> Option<SessionInfo> {
        self.all().iter().map(|s| s.info()).find(|i| {
            i.handoff_from.as_deref() == Some(old_id)
                && i.created_ms >= after_ms
                && i.profile.as_deref() == Some(target)
                && !store.is_successor(&i.id)
        })
    }

    fn start_switched(
        self: &Arc<Self>,
        old: &SessionInfo,
        plan: &Plan,
        prompt: &str,
        staged: StagedHandoff,
    ) -> Result<SessionInfo, ApiErr> {
        let req = switched_run_req(old, plan, prompt)?;
        self.check_parent(&old.id, old.task)?;
        prompt_verdict_for(&req, true, true).map_err(|m| api(ErrorCode::InvalidParams, m))?;
        self.create_run_staged(
            req,
            plan.keep_bypass && old.no_sandbox,
            None,
            None,
            None,
            None,
            Some(staged),
            None,
        )
        .map(|(info, ..)| info)
    }
}

#[cfg(test)]
mod tests {
    use super::super::handoff::tests::runner;
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const OLD: &str = "s_aaaaaaaaaa";

    fn add(rt: &Runner, root: &Path, id: &str, profile: &str, extra: Value) {
        let mut meta = serde_json::json!({
            "id": id, "name": "n", "argv": [profile], "cwd": root,
            "profile": profile, "created_ms": 0, "cols": 100, "rows": 24,
            "shim_pid": 1, "child_pid": 2,
        });
        meta.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let meta: Meta = serde_json::from_value(meta).unwrap();
        let sdir = root.join(id);
        fs::create_dir_all(&sdir).unwrap();
        fs::create_dir_all(rt.cfg.homes.join(id)).unwrap();
        let s = rt.new_session(meta, None, &sdir);
        lock(&rt.sessions).insert(id.into(), s);
    }

    fn kit(profile: &str, extra: Value) -> (tempfile::TempDir, Arc<Runner>) {
        let t = tempfile::tempdir().unwrap();
        let rt = runner(t.path());
        add(&rt, t.path(), OLD, profile, extra);
        (t, rt)
    }

    fn exit(rt: &Runner, id: &str, since_ms: u64) {
        let s = rt.session(id).unwrap();
        lock(&s.inner).fixed = Some(State {
            kind: StateKind::Exited,
            since_ms,
            detail: None,
            exit_code: Some(0),
        });
    }

    fn err(rt: &Arc<Runner>, opts: SwitchOpts) -> ApiErr {
        rt.switch_session(OLD, Target::Codex, opts).unwrap_err()
    }

    fn refused(extra: Value, needle: &str) {
        let (_t, rt) = kit("opencode", extra);
        let e = err(&rt, SwitchOpts::default());
        assert_eq!(e.code, ErrorCode::InvalidParams, "{}", e.msg);
        assert!(e.msg.contains(needle), "{}", e.msg);
    }

    fn conn(client: &str) -> Arc<Conn> {
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        Arc::new(Conn {
            id: 1,
            w: Mutex::new(a),
            watched: Mutex::new(Vec::new()),
            scroll: Mutex::new(HashMap::new()),
            sizes: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
            attached: AtomicBool::new(false),
            client: client.into(),
            peer_pid: None,
            pending_rx: Mutex::new(None),
            chat_rx: Mutex::new(None),
            chat_subscribed: AtomicBool::new(false),
            shell_origins: Mutex::new(HashMap::new()),
        })
    }

    fn call(rt: &Arc<Runner>, client: &str, p: Value) -> Result<Value, ApiErr> {
        rt.dispatch(
            &conn(client),
            &Request {
                id: 1,
                method: method::SESSIONS_SWITCH.into(),
                params: p,
            },
        )
    }

    #[test]
    fn sessions_switch_is_forbidden_for_workers_and_other_clients() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        let p = serde_json::json!({"session": OLD, "to": "codex"});
        for client in [CLIENT_WORKER, "other", ""] {
            let e = call(&rt, client, p.clone()).unwrap_err();
            assert_eq!(e.code, ErrorCode::Forbidden, "{client}");
        }
    }

    #[test]
    fn sessions_switch_reaches_the_switch_for_cli_and_desktop() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        for client in [CLIENT_CLI, CLIENT_DESKTOP] {
            let e = call(
                &rt,
                client,
                serde_json::json!({"session": "s_zzzzzzzzzz", "to": "codex"}),
            )
            .unwrap_err();
            assert_eq!(e.code, ErrorCode::NotFound, "{client}");
        }
        let e = call(&rt, CLIENT_CLI, serde_json::json!({"session": OLD})).unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidParams);
        let e = call(
            &rt,
            CLIENT_CLI,
            serde_json::json!({"session": OLD, "to": "vim"}),
        )
        .unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidParams);
    }

    #[test]
    fn sessions_switch_refuses_invalid_model_before_stopping_the_source() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        for model in [
            "",
            " gpt-6 ",
            "bad\nmodel",
            "bad#model",
            "-leading-dash",
            "--flag",
            &"x".repeat(65),
            &"x".repeat(129),
        ] {
            let p = serde_json::json!({"session": OLD, "to": "codex", "model": model});
            let e = call(&rt, CLIENT_DESKTOP, p).unwrap_err();
            assert_eq!(e.code, ErrorCode::InvalidParams);
            assert!(e.msg.contains("model"), "{}", e.msg);
            assert_eq!(rt.all().len(), 1);
            assert!(!rt.session(OLD).unwrap().is_exited());
        }
    }

    #[test]
    fn switched_run_carries_the_requested_model_into_the_new_run() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        let old = rt.session(OLD).unwrap();
        let plan = Plan {
            session: old.clone(),
            target: Target::Codex,
            carry: Carry {
                mode: "ask".into(),
                fell_back: false,
                bypass_dropped: false,
            },
            keep_bypass: false,
            model: Some("gpt-6.2-astra".into()),
        };
        let req = switched_run_req(&old.info(), &plan, "handoff").unwrap();
        assert_eq!(req.profile, "codex");
        assert_eq!(req.model.as_deref(), Some("gpt-6.2-astra"));
        assert_eq!(req.permission_mode.as_deref(), Some("ask"));
        assert_eq!(req.parent_session.as_deref(), Some(OLD));

        let default = Plan {
            model: Some("default".into()),
            ..plan
        };
        let req = switched_run_req(&old.info(), &default, "handoff").unwrap();
        assert_eq!(req.model, None);
    }

    #[test]
    fn same_agent_requires_an_explicit_model_and_keeps_refusal_rules() {
        let (_t, rt) = kit("codex", serde_json::json!({}));
        let old = rt.session(OLD).unwrap().info();
        assert!(switch_target(&old, Target::Codex, None).is_err());
        assert!(switch_target(&old, Target::Codex, Some("gpt-6.2-astra")).is_ok());
        let (_t, rt) = kit(
            "codex",
            serde_json::json!({"team": {"role": {"worker": 1}, "of": "t1"}}),
        );
        let worker = rt.session(OLD).unwrap().info();
        assert!(switch_target(&worker, Target::Codex, Some("gpt-6.2-astra")).is_err());
    }

    #[test]
    fn a_retry_must_not_reuse_a_successor_running_another_model() {
        let (_t, rt) = kit("claude-code", serde_json::json!({}));
        let mut child = rt.session(OLD).unwrap().info();
        child.argv = vec!["claude".into(), "--model".into(), "haiku".into()];
        assert!(successor_matches_model(&child, "haiku"));
        assert!(!successor_matches_model(&child, "opus"));
        assert!(!successor_matches_model(&child, "default"));
        child.argv = vec![
            "claude".into(),
            "--model".into(),
            "haiku".into(),
            "--model".into(),
            "opus".into(),
        ];
        assert!(!successor_matches_model(&child, "haiku"));
        assert!(!successor_matches_model(&child, "opus"));
        child.argv = vec!["claude".into(), "--model=haiku".into()];
        assert!(!successor_matches_model(&child, "haiku"));
        assert!(!successor_matches_model(&child, "default"));
        child.argv = vec![
            "claude".into(),
            "--model".into(),
            "haiku".into(),
            "--model=opus".into(),
        ];
        assert!(!successor_matches_model(&child, "haiku"));
        child.argv = vec!["codex".into(), "-m".into(), "other".into()];
        assert!(!successor_matches_model(&child, "default"));
        assert!(!successor_matches_model(&child, "other"));
        child.argv = vec![
            "codex".into(),
            "--model".into(),
            "wanted".into(),
            "-m".into(),
            "other".into(),
        ];
        assert!(!successor_matches_model(&child, "wanted"));
        child.argv = vec![
            "codex".into(),
            "--".into(),
            "--model".into(),
            "wanted".into(),
        ];
        assert!(!successor_matches_model(&child, "wanted"));
        child.argv = vec!["opencode".into()];
        assert!(successor_matches_model(&child, "default"));
    }

    #[test]
    fn chat_send_is_refused_while_source_session_is_switching() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        let _guard = rt.switch_guard(OLD).unwrap();
        let room = tmgr_ipc::chat::RoomRef::session(rt.chat.machine(), OLD);
        let c = conn(CLIENT_DESKTOP);
        let p = serde_json::json!({"room": room, "body_md": "follow-up during switch"});
        let e = rt
            .chat_dispatch(&c, tmgr_ipc::chat::method::SEND, &p)
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Busy);
        assert!(e.msg.contains("switching"), "{}", e.msg);
        assert!(rt.chat.history(&room, None, Some(10)).unwrap().is_empty());
    }

    #[test]
    fn queued_delivery_is_linearized_against_switch_guard() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        let room = tmgr_ipc::chat::RoomRef::session(rt.chat.machine(), OLD);
        let held = lock(&rt.switch_lock);
        let rt_bg = rt.clone();
        let (locked_tx, locked_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            let guard = rt_bg.switch_guard(OLD).unwrap();
            let _ = locked_tx.send(());
            let _ = release_rx.recv();
            drop(guard);
        });
        assert!(locked_rx.recv_timeout(Duration::from_millis(25)).is_err());
        drop(held);
        locked_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let delivery = rt.chat_deliver(&room, "queued follow-up", CLIENT_DESKTOP);
        assert!(
            matches!(delivery, chat::Delivery::Gone(ref m) if m.contains("switching")),
            "{delivery:?}"
        );
        let _ = release_tx.send(());
        handle.join().unwrap();
    }

    #[test]
    fn missing_target_executable_is_refused_before_stopping_the_source() {
        let (set, _) = ProfileSet::load(None);
        let prof = known_profile(&set, "claude-code").unwrap();
        let e =
            preflight_switch_command(prof, Some("haiku"), std::ffi::OsStr::new("")).unwrap_err();
        assert!(e.msg.contains("command not found"), "{}", e.msg);
    }

    #[test]
    fn sessions_switch_refuses_raw_bypass_permission_mode_and_allows_keep_bypass() {
        let (_t, rt) = kit("opencode", serde_json::json!({"permission_mode": "bypass"}));
        let p = serde_json::json!({"session": OLD, "to": "codex", "permission_mode": "bypass"});
        let e = call(&rt, CLIENT_DESKTOP, p).unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidParams);
        assert!(e.msg.contains("keep_bypass"), "{}", e.msg);
    }

    #[test]
    fn the_manager_session_is_refused() {
        refused(serde_json::json!({"manager": true}), "manager");
    }

    #[test]
    fn team_members_are_refused() {
        refused(
            serde_json::json!({"team": {"role": {"worker": 1}, "of": "t1"}}),
            "team member",
        );
    }

    #[test]
    fn link_origin_sessions_are_refused() {
        refused(
            serde_json::json!({"origin": {"link": "l1", "generation": 1}}),
            "link",
        );
    }

    #[test]
    fn switched_run_req_preserves_task_and_no_sandbox_when_keep_bypass() {
        let (_t, rt) = kit(
            "opencode",
            serde_json::json!({
                "task": {"workspace_id": -1, "task_id": 7},
                "permission_mode": "bypass",
                "no_sandbox": true
            }),
        );
        let session = rt.session(OLD).unwrap();
        let old = session.info();
        let plan = Plan {
            session,
            target: Target::Codex,
            carry: Carry {
                mode: "bypass".into(),
                fell_back: false,
                bypass_dropped: false,
            },
            keep_bypass: true,
            model: None,
        };
        let req = switched_run_req(&old, &plan, "continue").unwrap();
        assert_eq!(req.task, old.task);
        assert_eq!(req.permission_mode.as_deref(), Some("bypass"));
        assert!(req.no_sandbox.is_some());

        let dropped_plan = Plan {
            keep_bypass: false,
            carry: Carry {
                mode: "ask".into(),
                fell_back: false,
                bypass_dropped: true,
            },
            ..plan
        };
        let dropped = switched_run_req(&old, &dropped_plan, "continue").unwrap();
        assert_eq!(dropped.task, old.task);
        assert_eq!(dropped.permission_mode.as_deref(), Some("ask"));
        assert!(dropped.no_sandbox.is_none());
    }

    #[test]
    fn bypass_and_no_sandbox_are_refused_for_automatic_switches() {
        refused(serde_json::json!({"permission_mode": "bypass"}), "bypass");
        refused(serde_json::json!({"no_sandbox": true}), "bypass");
    }

    #[test]
    fn bypass_is_never_carried_automatically_even_with_keep_bypass() {
        let (_t, rt) = kit("opencode", serde_json::json!({"permission_mode": "bypass"}));
        let e = err(
            &rt,
            SwitchOpts {
                keep_bypass: true,
                manual: false,
                allow_automation_blocked: false,
                model: None,
            },
        );
        assert_eq!(e.code, ErrorCode::InvalidParams);
        assert!(e.msg.contains("bypass"), "{}", e.msg);
        assert!(rt.all().len() == 1, "no session was started");
    }

    #[test]
    fn an_unknown_profile_is_refused() {
        let (_t, rt) = kit("custom", serde_json::json!({}));
        let e = err(&rt, SwitchOpts::default());
        assert_eq!(e.code, ErrorCode::InvalidParams);
    }

    #[test]
    fn an_unknown_session_is_not_found_and_releases_the_lock() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        let e = rt
            .switch_session("s_zzzzzzzzzz", Target::Codex, SwitchOpts::default())
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::NotFound);
        assert!(rt.switch_guard("s_zzzzzzzzzz").is_ok());
    }

    #[test]
    fn an_exited_session_without_a_packet_is_refused() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        exit(&rt, OLD, 0);
        let e = err(&rt, SwitchOpts::default());
        assert_eq!(e.code, ErrorCode::InvalidParams);
        assert!(e.msg.contains("unfinished handoff"), "{}", e.msg);
    }

    #[test]
    fn an_exited_session_with_a_stored_packet_passes_that_check() {
        let (t, rt) = kit("opencode", serde_json::json!({}));
        let store = HandoffStore::open(&rt.cfg.dir).unwrap();
        let id = format!("h_{}", "1".repeat(32));
        store
            .save(
                &id,
                &serde_json::json!({
                    "id": id, "created_ms": 10,
                    "from": {"session": OLD}, "to": {"agent": "codex"},
                }),
            )
            .unwrap();
        exit(&rt, OLD, 5);
        fs::set_permissions(t.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let msg = rt
            .switch_session(OLD, Target::Codex, SwitchOpts::default())
            .err()
            .map(|e| e.msg)
            .unwrap_or_default();
        assert!(!msg.contains("unfinished handoff"), "{msg}");
    }

    #[test]
    fn a_second_switch_of_the_same_session_is_busy() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        let _held = rt.switch_guard(OLD).unwrap();
        let e = err(&rt, SwitchOpts::default());
        assert_eq!(e.code, ErrorCode::Busy);
    }

    #[test]
    fn the_lock_is_released_after_a_refusal() {
        let (_t, rt) = kit("opencode", serde_json::json!({"manager": true}));
        err(&rt, SwitchOpts::default());
        assert!(rt.switch_guard(OLD).is_ok());
    }

    #[test]
    fn signed_switch_refuses_stale_profile_and_model_without_stopping_source() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        let mut signed: tmgr_spawn_auth::SignedSwitch = serde_json::from_value(serde_json::json!({
            "v":1,"user_id":"u_1","device_fp":"a".repeat(64),
            "runner_id":"mx_0123456789abcdef","runner_fp":"b".repeat(64),
            "request_id":"c".repeat(32),"session":OLD,
            "from_profile":"codex","from_model":"default",
            "to_profile":"claude-code","to_model":"default",
            "nonce":"d".repeat(32),"ts_ms":1,"exp_ms":2,
            "alg":"es256","sig":"x"
        }))
        .unwrap();
        let profile_result = rt.execute_signed_switch(&signed);
        assert_eq!(profile_result["state"], "refused");
        signed.from_profile = "opencode".into();
        signed.from_model = "stale-model".into();
        let model_result = rt.execute_signed_switch(&signed);
        assert_eq!(model_result["state"], "refused");
        signed.from_model = "default".into();
        signed.to_model = "unlisted-model".into();
        let unlisted_result = rt.execute_signed_switch(&signed);
        assert_eq!(unlisted_result["state"], "refused");
        assert!(!rt.session(OLD).unwrap().is_exited());
        assert_eq!(rt.all().len(), 1);
        let raced = rt.switch_session_bound(
            OLD,
            Target::Codex,
            SwitchOpts::default(),
            Some(("codex", "default")),
        );
        assert!(raced.unwrap_err().msg.contains("source session changed"));
        assert!(!rt.session(OLD).unwrap().is_exited());
    }

    #[test]
    fn stop_skips_an_exited_session() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        exit(&rt, OLD, 0);
        let s = rt.session(OLD).unwrap();
        rt.stop_and_wait(&s, Target::Codex, Duration::ZERO, Duration::ZERO)
            .unwrap();
    }

    #[test]
    fn a_running_session_without_a_shim_cannot_be_stopped() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        let s = rt.session(OLD).unwrap();
        let e = rt
            .stop_and_wait(&s, Target::Codex, Duration::ZERO, Duration::ZERO)
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Busy);
    }

    #[test]
    fn started_from_finds_only_a_child_made_after_the_packet() {
        let (t, rt) = kit("opencode", serde_json::json!({}));
        add(
            &rt,
            t.path(),
            "s_bbbbbbbbbb",
            "codex",
            serde_json::json!({"handoff_from": OLD, "created_ms": 100}),
        );
        let store = HandoffStore::open(&rt.cfg.dir).unwrap();
        assert!(rt.started_from(&store, OLD, "codex", 100).is_some());
        assert!(rt.started_from(&store, OLD, "codex", 101).is_none());
        assert!(rt
            .started_from(&store, "s_cccccccccc", "codex", 0)
            .is_none());
    }

    #[test]
    fn started_from_ignores_a_child_of_another_profile() {
        let (t, rt) = kit("opencode", serde_json::json!({}));
        add(
            &rt,
            t.path(),
            "s_bbbbbbbbbb",
            "opencode",
            serde_json::json!({"handoff_from": OLD, "created_ms": 100}),
        );
        let store = HandoffStore::open(&rt.cfg.dir).unwrap();
        assert!(rt.started_from(&store, OLD, "codex", 0).is_none());
    }

    #[test]
    fn started_from_ignores_a_child_that_finished_another_packet() {
        let (t, rt) = kit("opencode", serde_json::json!({}));
        add(
            &rt,
            t.path(),
            "s_bbbbbbbbbb",
            "codex",
            serde_json::json!({"handoff_from": OLD, "created_ms": 100}),
        );
        let store = HandoffStore::open(&rt.cfg.dir).unwrap();
        store
            .mark_finished(&format!("h_{}", "2".repeat(32)), "s_bbbbbbbbbb")
            .unwrap();
        assert!(rt.started_from(&store, OLD, "codex", 0).is_none());
    }

    #[test]
    fn stop_reports_whether_the_session_was_running() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        exit(&rt, OLD, 0);
        let s = rt.session(OLD).unwrap();
        let ran = rt
            .stop_and_wait(&s, Target::Codex, Duration::ZERO, Duration::ZERO)
            .unwrap();
        assert!(!ran);
    }

    #[test]
    fn handoff_methods_are_busy_while_a_switch_of_the_session_runs() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        let _held = rt.switch_guard(OLD).unwrap();
        let e = rt
            .dispatch(
                &conn(CLIENT_CLI),
                &Request {
                    id: 1,
                    method: method::HANDOFF_PREPARE.into(),
                    params: serde_json::json!({"session": OLD, "to": "codex"}),
                },
            )
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Busy);
    }

    #[test]
    fn cursor_agent_and_aider_switch_requests_omit_permission_mode_and_allow_large_prompt() {
        let (_t, rt) = kit("claude-code", serde_json::json!({}));
        let workdir = tempfile::tempdir().unwrap();
        let old = rt.session(OLD).unwrap();
        for target in [Target::CursorAgent, Target::Aider] {
            let carry = sw::carry(&old.info(), target, false, supports).unwrap();
            assert_eq!(carry.mode, "ask");
            let plan = Plan {
                session: old.clone(),
                target,
                carry,
                keep_bypass: false,
                model: None,
            };
            let big_prompt = "Handoff context ".repeat(500);
            assert!(big_prompt.len() > MAX_ARGV_ENTRY);
            let req = switched_run_req(&old.info(), &plan, &big_prompt).unwrap();
            assert_eq!(req.permission_mode, None);
            assert_eq!(req.profile, target.profile());

            let create = CreateReq {
                argv: vec!["/bin/echo".into(), big_prompt.clone()],
                cwd: workdir.path().display().to_string(),
                name: None,
                profile: Some(target.profile().into()),
                cols: 80,
                rows: 24,
                env_pass: Vec::new(),
                task: None,
            };
            assert!(rt.validate(&create, None).is_err());
            assert!(rt.validate(&create, Some(1)).is_ok());
        }
    }

    #[test]
    fn automated_switch_into_agy_is_refused_while_manual_passes_guard() {
        let (_t, rt) = kit("opencode", serde_json::json!({}));
        let auto_err = rt
            .switch_session(OLD, Target::Agy, SwitchOpts::default())
            .unwrap_err();
        assert_eq!(auto_err.code, ErrorCode::InvalidParams);
        assert_eq!(
            auto_err.msg,
            "agy sessions accept input only from the owner (Google ToS)"
        );

        let manual_res = rt.switch_preflight(
            OLD,
            Target::Agy,
            SwitchOpts {
                allow_automation_blocked: true,
                ..SwitchOpts::default()
            },
        );
        if let Err(e) = manual_res {
            assert!(
                !e.msg.contains("Google ToS"),
                "manual owner switch must not hit ToS guard: {}",
                e.msg
            );
        }
    }

    fn fake_exe_dir(name: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join(name);
        fs::write(&exe, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    #[test]
    fn switch_preflight_succeeds_for_running_session() {
        let (_t, rt) = kit("claude-code", serde_json::json!({}));
        let bin = fake_exe_dir("opencode");
        let home = tempfile::tempdir().unwrap();
        assert!(!rt.session(OLD).unwrap().is_exited());
        let plan = rt
            .switch_preflight_in(
                OLD,
                Target::OpenCode,
                SwitchOpts::default(),
                bin.path().as_os_str(),
                Some(home.path()),
                None,
            )
            .expect("preflight must allow a running session that stop_and_wait will stop");
        assert_eq!(plan.target, Target::OpenCode);
    }

    #[test]
    fn switch_preflight_and_start_switched_support_task_bound_sessions() {
        let (_t, rt) = kit(
            "claude-code",
            serde_json::json!({"task": {"workspace_id": -1, "task_id": 7}}),
        );
        let bin = fake_exe_dir("opencode");
        let home = tempfile::tempdir().unwrap();
        let plan = rt
            .switch_preflight_in(
                OLD,
                Target::OpenCode,
                SwitchOpts::default(),
                bin.path().as_os_str(),
                Some(home.path()),
                None,
            )
            .expect("preflight must allow a running task-bound session");

        let staged = || StagedHandoff {
            packet_json: Vec::new(),
            handoff_md: "continue".into(),
            masked_exports: Vec::new(),
            exports: Vec::new(),
        };
        let running_err = rt
            .start_switched(&plan.session.info(), &plan, "continue", staged())
            .unwrap_err();
        assert_eq!(running_err.code, ErrorCode::InvalidParams);
        assert!(
            running_err.msg.contains("parent_session is still running"),
            "{}",
            running_err.msg
        );

        exit(&rt, OLD, 5);
        let old = plan.session.info();
        rt.check_parent(&old.id, old.task).unwrap();
        let req = switched_run_req(&old, &plan, "continue").unwrap();
        assert!(prompt_verdict(&req, true).is_err());
        assert!(prompt_verdict_for(&req, true, true).is_ok());

        if let Err(e) = rt.start_switched(&old, &plan, "continue", staged()) {
            assert!(
                !e.msg.contains("parent_session") && !e.msg.contains("plain run"),
                "start_switched rejected exited task-bound session: {}",
                e.msg
            );
        }
    }

    #[test]
    fn switched_run_req_preserves_previous_session_name() {
        let (_t, rt) = kit(
            "codex",
            serde_json::json!({
                "name": "Fix billing webhook",
                "name_auto": true,
                "name_user": false,
            }),
        );
        let old = rt.session(OLD).unwrap();
        let plan = Plan {
            session: old.clone(),
            target: Target::Agy,
            carry: Carry {
                mode: "ask".into(),
                fell_back: false,
                bypass_dropped: false,
            },
            keep_bypass: false,
            model: None,
        };
        let req = switched_run_req(&old.info(), &plan, "# Session Handoff").unwrap();
        assert_eq!(req.name.as_deref(), Some("Fix billing webhook"));

        let (_t2, rt2) = kit(
            "claude-code",
            serde_json::json!({
                "name": "claude",
                "argv": ["claude"],
                "name_auto": true,
                "name_user": false,
            }),
        );
        let default_old = rt2.session(OLD).unwrap();
        let default_plan = Plan {
            session: default_old.clone(),
            target: Target::Agy,
            carry: Carry {
                mode: "ask".into(),
                fell_back: false,
                bypass_dropped: false,
            },
            keep_bypass: false,
            model: None,
        };
        let default_req =
            switched_run_req(&default_old.info(), &default_plan, "# Session Handoff").unwrap();
        assert_eq!(default_req.name, None);

        let (_t3, rt3) = kit(
            "claude-code",
            serde_json::json!({
                "name": "claude",
                "argv": ["claude"],
                "name_auto": false,
                "name_user": true,
            }),
        );
        let explicit_old = rt3.session(OLD).unwrap();
        let explicit_plan = Plan {
            session: explicit_old.clone(),
            target: Target::Agy,
            carry: Carry {
                mode: "ask".into(),
                fell_back: false,
                bypass_dropped: false,
            },
            keep_bypass: false,
            model: None,
        };
        let explicit_req =
            switched_run_req(&explicit_old.info(), &explicit_plan, "# Session Handoff").unwrap();
        assert_eq!(explicit_req.name.as_deref(), Some("claude"));
    }
}
