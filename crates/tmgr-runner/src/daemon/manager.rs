use super::chat_api::REMOTE_CLIENT;
use super::switch::SwitchOpts;
use super::*;
use crate::manager as core;
use crate::switch::Target;
use tmgr_ipc::manager::{tool, SpoolReq, SpoolResp};

impl Runner {
    pub(super) fn audit_remote_write(&self, note: &str) {
        let room = self.chat.manager_room();
        if let Err(e) = self.chat.reply_system(&room, None, note) {
            log(&format!("manager: audit note not posted: {e}"));
        }
        log(&format!("manager: {note}"));
    }

    pub(super) fn live_manager(&self) -> Option<Arc<Session>> {
        self.all()
            .into_iter()
            .find(|s| lock(&s.inner).meta.manager && !s.is_exited())
    }

    pub(super) fn check_manager_create(
        &self,
        client: &str,
        req: &RunCreateReq,
    ) -> Result<(), ApiErr> {
        core::check_create(req, client == CLIENT_CLI, false, false).map_err(|(c, m)| api(c, m))
    }

    pub(super) fn manager_pass(self: &Arc<Self>) {
        if let Some(m) = self.live_manager() {
            let home = self.cfg.homes.join(&m.id);
            match core::take_pending(&home, now_ms()) {
                Ok(reqs) => {
                    self.mgr.warned.store(false, Ordering::SeqCst);
                    let host = ManagerHost {
                        rt: self,
                        me: &m.id,
                        unrestricted: is_unrestricted(&m),
                    };
                    let link = crate::manager_remote::Live {
                        dir: &self.cfg.dir,
                        chat: &self.chat,
                    };
                    for req in reqs {
                        if goes_off_thread(&host, &req) {
                            self.answer_remote_async(&m.id, home.clone(), req);
                            continue;
                        }
                        let resp =
                            match crate::manager_remote::execute(&link, &host, &self.mgr, &req) {
                                Ok(v) => SpoolResp::ok(&req.id, v),
                                Err(e) => SpoolResp::err(&req.id, e),
                            };
                        if let Err(e) = core::respond(&home, &resp) {
                            log(&format!("manager {}: response not written: {e}", m.id));
                        }
                    }
                }
                Err(e) => {
                    if !self.mgr.warned.swap(true, Ordering::SeqCst) {
                        log(&format!("manager {}: spool refused: {e}", m.id));
                    }
                }
            }
        }
        self.mgr.deliver_prompts(now_ms(), |p| {
            match self.session(&p.session).filter(|s| !s.is_exited()) {
                None => core::Delivery::Done,
                Some(s) if core::session_automation_blocked(&s.info()).is_some() => {
                    if is_owner_message_only_manager(&s) {
                        self.mgr.buffer_owner_only_event(
                            core::OwnerOnlyEventSource::RunnerEvent,
                            None,
                            &p.text,
                        );
                        core::Delivery::Done
                    } else if p.allow_agy_target
                        && self
                            .live_manager()
                            .is_some_and(|m| is_owner_message_only_manager(&m))
                    {
                        match s.input_at_prompt(&core::prompt_bytes(&p.text), Instant::now()) {
                            Ok(()) => core::Delivery::Done,
                            Err(_) => core::Delivery::Retry,
                        }
                    } else {
                        core::Delivery::Done
                    }
                }
                Some(s) => match s.input_at_prompt(&core::prompt_bytes(&p.text), Instant::now()) {
                    Ok(()) => core::Delivery::Done,
                    Err(_) => core::Delivery::Retry,
                },
            }
        });
    }
}

impl Runner {
    pub(super) fn trusted_dir_of(&self, cwd: &str) -> Result<core::TrustedDir, String> {
        let bad = || "cwd must be an existing absolute directory".to_string();
        if !Path::new(cwd).is_absolute() {
            return Err(bad());
        }
        let dir =
            bundle::open_path(fs::canonicalize(cwd).map_err(|_| bad())?).map_err(|_| bad())?;
        if !folders::is_trusted(&self.cfg.homes, &dir.path, dir.id()) {
            return Err(
                "cwd is not a trusted folder; the owner must trust it with tmgr runner trust"
                    .into(),
            );
        }
        let (dev, ino) = dir.id();
        Ok(core::TrustedDir {
            path: dir.path.clone(),
            pin: CwdPin { dev, ino },
        })
    }

    fn answer_remote_async(self: &Arc<Self>, manager: &str, home: PathBuf, req: SpoolReq) {
        let rt = Arc::clone(self);
        let id = manager.to_string();
        let unrestricted = self.session(manager).is_some_and(|s| is_unrestricted(&s));
        let req_id = req.id.clone();
        let thread_home = home.clone();
        let spawned = std::thread::Builder::new()
            .name("manager-call".into())
            .spawn(move || {
                let host = ManagerHost {
                    rt: &rt,
                    me: &id,
                    unrestricted,
                };
                let link = crate::manager_remote::Live {
                    dir: &rt.cfg.dir,
                    chat: &rt.chat,
                };
                let resp = guarded(&req.id, || {
                    crate::manager_remote::execute(&link, &host, &rt.mgr, &req)
                });
                if let Err(e) = core::respond(&thread_home, &resp) {
                    log(&format!("manager {id}: response not written: {e}"));
                }
            });
        if let Err(e) = spawned {
            log(&format!("manager {manager}: call thread not started: {e}"));
            let resp = SpoolResp::err(&req_id, "the call could not be started");
            if let Err(e) = core::respond(&home, &resp) {
                log(&format!("manager {manager}: response not written: {e}"));
            }
        }
    }
}

fn goes_off_thread(host: &ManagerHost, req: &SpoolReq) -> bool {
    use core::Host;
    match req.tool.as_str() {
        tool::SWITCH_AGENT => true,
        tool::SPAWN_SESSION | tool::PROPOSE_SPAWN | tool::PROPOSE_RESUME | tool::PROPOSE_SWITCH => {
            req.args
                .get("machine")
                .and_then(Value::as_str)
                .is_some_and(|m| m != host.machine())
        }
        _ => false,
    }
}

pub(super) fn is_unrestricted(s: &Session) -> bool {
    let g = lock(&s.inner);
    g.meta.manager
        && g.meta.unrestricted
        && g.meta.no_sandbox
        && g.meta.permission_mode.as_deref() == Some("bypass")
}

pub(super) fn is_owner_message_only_manager(s: &Session) -> bool {
    let info = s.info();
    info.manager && core::session_automation_blocked(&info).is_some()
}

fn guarded(req_id: &str, run: impl FnOnce() -> Result<Value, String>) -> SpoolResp {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(Ok(v)) => SpoolResp::ok(req_id, v),
        Ok(Err(e)) => SpoolResp::err(req_id, e),
        Err(_) => SpoolResp::err(req_id, "the call failed unexpectedly"),
    }
}

fn builtin<'a>(set: &'a ProfileSet, id: &str) -> Result<&'a Profile, String> {
    set.get(id)
        .filter(|p| p.source == profile::Source::Builtin)
        .ok_or_else(|| "profile must be a built-in agent".into())
}

pub(super) fn spawn_req(spec: &core::SpawnSpec) -> Result<RunCreateReq, String> {
    let mut req = serde_json::json!({
        "profile": spec.profile,
        "cwd": spec.cwd.display().to_string(),
        "name": spec.name,
        "model": spec.model,
        "permission_mode": spec.mode,
        "permission_cards": spec.permission_cards
            && spec.remote_spawn
            && spec.card.is_some()
            && spec.mode != "bypass",
        "checkpoints": spec.checkpoints,
        "parent_session": spec.parent,
        "spawn_card": spec.card,
        "cwd_pin": spec.pin,
    });
    if spec.no_sandbox {
        req["no_sandbox"] = serde_json::json!({});
    }
    serde_json::from_value(req).map_err(|e| e.to_string())
}

pub(super) struct ManagerHost<'a> {
    pub(super) rt: &'a Arc<Runner>,
    pub(super) me: &'a str,
    pub(super) unrestricted: bool,
}

impl ManagerHost<'_> {
    fn caller_is_agy_manager(&self) -> bool {
        self.rt
            .session(self.me)
            .is_some_and(|s| is_owner_message_only_manager(&s))
    }
}

impl core::Host for ManagerHost<'_> {
    fn me(&self) -> &str {
        self.me
    }

    fn machine(&self) -> String {
        self.rt.chat.machine().to_string()
    }

    fn now_ms(&self) -> u64 {
        now_ms()
    }

    fn sessions(&self) -> Vec<SessionInfo> {
        let mut list: Vec<SessionInfo> = self.rt.all().iter().map(|s| s.info()).collect();
        list.sort_by(|a, b| (a.created_ms, &a.id).cmp(&(b.created_ms, &b.id)));
        list
    }

    fn text(&self, id: &str, lines: u32) -> Result<Vec<String>, String> {
        let s = self.rt.session(id).ok_or("no such session")?;
        Ok(s.text(Some(lines)).lines)
    }

    fn send(&self, id: &str, text: &str) -> Result<(), String> {
        let s = self.rt.live(id).map_err(|e| e.msg)?;
        if !self.caller_is_agy_manager() {
            if let Some(profile) = core::session_automation_blocked(&s.info()) {
                return Err(core::automation_blocked_error(profile));
            }
        }
        s.input_at_prompt(&core::prompt_bytes(text), Instant::now())
            .map_err(|e| e.msg)
    }

    fn trusted_dir(&self, cwd: &str) -> Result<core::TrustedDir, String> {
        self.rt.trusted_dir_of(cwd)
    }

    fn precheck_spawn(&self, spec: &core::SpawnSpec) -> Result<(), String> {
        let agy_mgr = self.caller_is_agy_manager();
        if !agy_mgr && core::is_automation_blocked_profile(&spec.profile) {
            return Err(core::automation_blocked_error(&spec.profile));
        }
        let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
        let prof = builtin(&set, &spec.profile)?;
        let argv = prof.argv(spec.model.as_deref())?;
        if !agy_mgr {
            if let Some(blocked) = core::argv_automation_blocked(&argv) {
                return Err(core::automation_blocked_error(blocked));
            }
        }
        plan_mode(
            prof,
            &spawn_req(spec)?,
            &None,
            false,
            !spec.no_sandbox,
            sandbox::network_restriction_enforced(),
        )
        .map(|_| ())
        .map_err(|e| e.msg)
    }

    fn spawn(&self, spec: core::SpawnSpec) -> Result<SessionInfo, String> {
        let agy_mgr = self.caller_is_agy_manager();
        if !agy_mgr && core::is_automation_blocked_profile(&spec.profile) {
            return Err(core::automation_blocked_error(&spec.profile));
        }
        let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
        let prof = builtin(&set, &spec.profile)?;
        let argv = prof.argv(spec.model.as_deref())?;
        if !agy_mgr {
            if let Some(blocked) = core::argv_automation_blocked(&argv) {
                return Err(core::automation_blocked_error(blocked));
            }
        }
        self.rt
            .create_run_as(spawn_req(&spec)?, false, None, None, None, None)
            .map(|(info, ..)| info)
            .map_err(|e| e.msg)
    }

    fn switch(&self, id: &str, to: &str) -> Result<core::SwitchResult, String> {
        let agy_mgr = self.caller_is_agy_manager();
        if !agy_mgr && core::is_automation_blocked_profile(to) {
            return Err(core::automation_blocked_error(to));
        }
        let target = Target::of_profile(Some(to)).ok_or("to must be a built-in agent")?;
        let old = self.rt.session(id).ok_or("no such session")?.info();
        let trusted = self.trusted_dir(&old.cwd).map_err(|e| {
            format!("{e}; the owner switches sessions of untrusted folders from the CLI or the app")
        })?;
        if fs::canonicalize(&old.cwd).ok().as_deref() != Some(trusted.path.as_path()) {
            return Err(
                "cwd is not a trusted folder; the owner switches it from the CLI or the app".into(),
            );
        }
        let by = self
            .rt
            .session(id)
            .and_then(|s| lock(&s.inner).meta.spawned_by.clone());
        self.rt
            .switch_session(
                id,
                target,
                SwitchOpts {
                    keep_bypass: false,
                    manual: false,
                    allow_automation_blocked: agy_mgr,
                    model: None,
                },
            )
            .map(|o| {
                log(&format!(
                    "session {id} switched to {} ({to}) {}",
                    o.new_session.id,
                    format_audit(&format!("manager-rpc:{}", self.me), "switch-agent")
                ));
                if let Some(by) = &by {
                    self.rt.set_spawned_by(&o.new_session.id, by);
                }
                core::SwitchResult {
                    session: o.new_session,
                    packet_id: o.packet_id,
                    warnings: o.warnings,
                }
            })
            .map_err(|e| e.msg)
    }

    fn verify_spawn(
        &self,
        approval: &core::Approval,
        proposal: &tmgr_spawn_auth::SpawnProposal,
        proposer: Option<&str>,
    ) -> Result<core::Verdict, String> {
        self.rt.verify_spawn(approval, proposal, proposer)
    }

    fn spawn_done(&self, card_id: &str, session: &str) {
        self.rt.spawn_done(card_id, session);
    }

    fn propose_spawn(
        &self,
        proposal: &tmgr_spawn_auth::SpawnProposal,
        proposer: Option<&str>,
        prompt: Option<&str>,
    ) -> Result<core::Proposed, String> {
        self.rt.propose_spawn_by(proposal, proposer, prompt)
    }

    fn spawn_failed(&self, card_id: &str, reason: &str) {
        self.rt.spawn_failed(card_id, reason);
    }

    fn approved_spawn(
        &self,
        card_id: &str,
        proposer: Option<&str>,
    ) -> Result<core::Approval, core::CardMiss> {
        self.rt.approved_spawn(card_id, proposer)
    }

    fn proposer(&self) -> Option<String> {
        (self.me != "-").then(|| self.me.to_string())
    }

    fn remote_caller(&self) -> Option<&str> {
        None
    }

    fn spawned_for(&self, session: &str, from: &str) -> bool {
        self.rt.spawned_for(session, from)
    }

    fn unrestricted(&self) -> bool {
        self.unrestricted
    }

    fn audit_remote_write(&self, note: &str) {
        self.rt.audit_remote_write(note);
    }

    fn local_manager_unrestricted(&self) -> bool {
        self.rt.live_manager().is_some_and(|m| is_unrestricted(&m))
    }

    fn queue_remote_ask(
        &self,
        room: &tmgr_ipc::chat::RoomRef,
        id: &str,
        body: &str,
    ) -> Result<(), String> {
        if self
            .rt
            .live_manager()
            .is_some_and(|m| is_owner_message_only_manager(&m))
        {
            self.rt.mgr.buffer_owner_only_event(
                core::OwnerOnlyEventSource::RemoteManager,
                Some(id),
                body,
            );
            return Ok(());
        }
        let outcome = self.rt.chat.submit(
            room,
            id,
            body,
            REMOTE_CLIENT,
            None,
            false,
            now_ms(),
            |body, _, _, _| self.rt.remote_deliver(room, body),
        );
        self.rt.chat.note_undelivered(room, id, &outcome);
        match outcome {
            chat::Submit::Delivered | chat::Submit::Queued => Ok(()),
            chat::Submit::Gone(r) => Err(r),
            chat::Submit::Refused(why) => Err(why.into()),
            chat::Submit::Full => Err("the manager's input queue is full".into()),
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::manager::Host;
    use serde_json::json;

    const MGR: &str = "s_aaaaaaaaaa";
    const OTHER: &str = "s_bbbbbbbbbb";

    pub(in crate::daemon) fn runner(t: &Path) -> Arc<Runner> {
        runner_with(t, None)
    }

    pub(in crate::daemon) fn runner_with(t: &Path, pin_check: Option<PinCheck>) -> Arc<Runner> {
        Arc::new(Runner {
            rename_lock: Mutex::new(()),
            switch_lock: Mutex::new(HashSet::new()),
            switch_relay: Mutex::new(()),
            chat: Arc::new(crate::chat::Chat::open(&t.join("run"))),
            artifacts: Arc::new(
                crate::chat::artifacts::ArtifactStore::open(&t.join("run")).unwrap(),
            ),
            cfg: RunnerConfig {
                dir: t.join("run"),
                homes: t.join("homes"),
                self_exe: PathBuf::from("tmgr"),
                quiet_ms: 1000,
                version: "test".into(),
                max_sessions: 4,
                relay: None,
                pin_check,
            },
            secret: String::new(),
            started: Instant::now(),
            sessions: Mutex::new(HashMap::new()),
            hub: Arc::new(Hub::default()),
            create_lock: Mutex::new(()),
            key_lock: Mutex::new(()),
            external_lock: Mutex::new(()),
            layout_lock: Mutex::new(()),
            stop: AtomicBool::new(false),
            stop_audit: Mutex::new(None),
            conns: Arc::new(AtomicUsize::new(0)),
            pending: Arc::new(AtomicUsize::new(0)),
            lifecycle_workers: Arc::new(AtomicUsize::new(0)),
            rejects: Mutex::new(Rejects::default()),
            client_config_dirs: Mutex::new(Vec::new()),
            config_dir_warned: AtomicBool::new(false),
            next_conn: AtomicU64::new(1),
            autopilot: autopilot::Host::default(),
            clock: Mutex::new(humantime::Clock::new(0)),
            mgr: Arc::new(core::State::default()),
            spawn_gate: spawnauth::SpawnGate::default(),
            permit_relay: permitrelay::PermitRelay::default(),
            poll_relay: pollrelay::PollRelay::default(),
            dialog_relay: dialogrelay::DialogRelay::default(),
            capture_fast_until: Mutex::new(None),
            dialog_seen: Mutex::new(HashMap::new()),
        })
    }

    pub(in crate::daemon) fn add(rt: &Arc<Runner>, t: &Path, id: &str, manager: bool) {
        add_meta(rt, t, id, json!({"manager": manager}));
    }

    pub(in crate::daemon) fn add_meta(rt: &Arc<Runner>, t: &Path, id: &str, extra: Value) {
        let mut meta = json!({
            "id": id, "name": id, "argv": ["claude"], "cwd": t,
            "profile": "claude-code", "created_ms": 0, "cols": 100, "rows": 24,
            "shim_pid": 1, "child_pid": 2,
        });
        meta.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let meta: Meta = serde_json::from_value(meta).unwrap();
        let sdir = t.join("sessions").join(id);
        fs::create_dir_all(&sdir).unwrap();
        let s = rt.new_session(meta, None, &sdir);
        lock(&rt.sessions).insert(id.to_string(), s);
    }

    fn plant(home: &Path, tool: &str) -> String {
        let stem = format!("{}-1-ab", now_ms());
        let d = core::req_dir(home);
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join(format!("{stem}.json")),
            json!({"v":1,"id":stem,"tool":tool,"args":{}}).to_string(),
        )
        .unwrap();
        stem
    }

    fn pair() -> (tempfile::TempDir, Arc<Runner>) {
        let t = tempfile::Builder::new()
            .prefix("mh")
            .tempdir_in("/tmp")
            .unwrap();
        let rt = runner(t.path());
        add(&rt, t.path(), MGR, true);
        add(&rt, t.path(), OTHER, false);
        (t, rt)
    }

    #[test]
    fn only_the_recorded_managers_spool_is_read() {
        let (t, rt) = pair();
        let homes = t.path().join("homes");
        let mine = plant(&homes.join(MGR), "list_sessions");
        let foreign = plant(&homes.join(OTHER), "list_sessions");
        rt.manager_pass();
        let answered = homes
            .join(MGR)
            .join(format!(".cache/tmgr-manager/resp/{mine}.json"));
        let v: Value = serde_json::from_slice(&fs::read(answered).unwrap()).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["result"].as_array().unwrap().len(), 2);
        let theirs = core::req_dir(&homes.join(OTHER)).join(format!("{foreign}.json"));
        assert!(theirs.exists());
        assert!(!homes.join(OTHER).join(".cache/tmgr-manager/resp").exists());
    }

    fn reply(t: &Path, stem: &str) -> Value {
        let p = t
            .join("homes")
            .join(MGR)
            .join(format!(".cache/tmgr-manager/resp/{stem}.json"));
        serde_json::from_slice(&fs::read(p).unwrap()).unwrap()
    }

    #[test]
    fn the_remote_tools_are_refused_for_a_sub_and_answered_for_the_top() {
        let (t, rt) = pair();
        let home = t.path().join("homes").join(MGR);
        let ask = |tool: &str| {
            let stem = plant(&home, tool);
            rt.manager_pass();
            reply(t.path(), &stem)
        };
        assert_eq!(ask("list_machines")["error"], "not available");
        assert_eq!(ask("__caps")["result"], json!({"top": false}));

        crate::mgr_rpc::top::apply_top(&t.path().join("run"), Some(true)).unwrap();
        assert_eq!(ask("__caps")["result"], json!({"top": true}));
        let v = ask("list_machines");
        assert_eq!(v["ok"], true);
        assert_eq!(v["result"], json!({"machines": [], "relay_ready": false}));
    }

    #[test]
    fn a_switch_request_is_answered_from_its_own_thread() {
        let (t, rt) = pair();
        let home = t.path().join("homes").join(MGR);
        let stem = format!("{}-1-ab", now_ms());
        let d = core::req_dir(&home);
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join(format!("{stem}.json")),
            json!({"v":1,"id":stem,"tool":"switch_agent","args":{"session": MGR, "to": "codex"}})
                .to_string(),
        )
        .unwrap();
        rt.manager_pass();
        let resp = home.join(format!(".cache/tmgr-manager/resp/{stem}.json"));
        let end = Instant::now() + Duration::from_secs(5);
        while !resp.exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        let v: Value = serde_json::from_slice(&fs::read(resp).unwrap()).unwrap();
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().unwrap().contains("itself"));
    }

    #[test]
    fn calls_naming_a_foreign_machine_go_through_the_remote_router_off_the_spool_thread() {
        let (t, rt) = pair();
        let home = t.path().join("homes").join(MGR);
        let host = ManagerHost {
            rt: &rt,
            me: MGR,
            unrestricted: false,
        };
        let own = core::Host::machine(&host);
        let req = |tool: &str, machine: &str| SpoolReq {
            v: 1,
            id: "1-1-a".into(),
            tool: tool.into(),
            args: json!({"machine": machine}),
        };
        assert!(goes_off_thread(&host, &req("switch_agent", &own)));
        assert!(goes_off_thread(
            &host,
            &req("spawn_session", "mx_00000000000000bb")
        ));
        assert!(goes_off_thread(
            &host,
            &req("propose_spawn", "mx_00000000000000bb")
        ));
        assert!(!goes_off_thread(&host, &req("spawn_session", &own)));
        assert!(!goes_off_thread(
            &host,
            &req("list_sessions", "mx_00000000000000bb")
        ));
        let stem = format!("{}-1-ab", now_ms());
        let d = core::req_dir(&home);
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join(format!("{stem}.json")),
            json!({"v":1,"id":stem,"tool":"propose_spawn","args":{"machine":"mx_00000000000000bb","profile":"codex","cwd":"/tmp"}})
                .to_string(),
        )
        .unwrap();
        rt.manager_pass();
        let resp = home.join(format!(".cache/tmgr-manager/resp/{stem}.json"));
        let end = Instant::now() + Duration::from_secs(5);
        while !resp.exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        let v: Value = serde_json::from_slice(&fs::read(resp).unwrap()).unwrap();
        assert_eq!(v["error"], "not available");
    }

    #[test]
    fn a_switch_of_an_untrusted_cwd_is_refused_and_starts_nothing() {
        let (t, rt) = pair();
        let home = t.path().join("homes").join(MGR);
        let stem = plant(&home, "switch_agent");
        let d = core::req_dir(&home);
        fs::write(
            d.join(format!("{stem}.json")),
            json!({"v":1,"id":stem,"tool":"switch_agent","args":{"session": OTHER, "to": "codex"}})
                .to_string(),
        )
        .unwrap();
        rt.manager_pass();
        let resp = home.join(format!(".cache/tmgr-manager/resp/{stem}.json"));
        let end = Instant::now() + Duration::from_secs(5);
        while !resp.exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        let v: Value = serde_json::from_slice(&fs::read(resp).unwrap()).unwrap();
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().unwrap().contains("trusted folder"));
        assert_eq!(rt.all().len(), 2);
    }

    #[test]
    fn a_trusted_cwd_passes_the_trust_check() {
        let (t, rt) = pair();
        let homes = t.path().join("homes");
        fs::create_dir_all(&homes).unwrap();
        fs::set_permissions(&homes, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        fs::set_permissions(
            t.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        folders::add(&homes, t.path(), None, 0).unwrap();
        let host = ManagerHost {
            rt: &rt,
            me: MGR,
            unrestricted: false,
        };
        let e = core::Host::switch(&host, OTHER, "codex")
            .err()
            .unwrap_or_default();
        assert!(!e.contains("trusted folder"), "{e}");
    }

    #[test]
    fn a_panic_in_the_switch_becomes_an_error_response() {
        let r = guarded("rid", || panic!("boom"));
        assert!(!r.ok);
        assert_eq!(r.id, "rid");
        assert!(r.error.unwrap().contains("unexpectedly"));
        assert!(guarded("rid", || Ok(json!(1))).ok);
    }

    #[test]
    fn without_a_manager_no_spool_is_read() {
        let t = tempfile::Builder::new()
            .prefix("mh")
            .tempdir_in("/tmp")
            .unwrap();
        let rt = runner(t.path());
        add(&rt, t.path(), OTHER, false);
        let homes = t.path().join("homes");
        let stem = plant(&homes.join(OTHER), "list_sessions");
        assert!(rt.live_manager().is_none());
        rt.manager_pass();
        assert!(core::req_dir(&homes.join(OTHER))
            .join(format!("{stem}.json"))
            .exists());
    }

    #[test]
    fn a_manager_spool_that_is_a_symlink_is_refused_and_answers_nothing() {
        let (t, rt) = pair();
        let homes = t.path().join("homes");
        let elsewhere = t.path().join("elsewhere");
        fs::create_dir_all(elsewhere.join("req")).unwrap();
        let stem = format!("{}-1-ab", now_ms());
        fs::write(
            elsewhere.join("req").join(format!("{stem}.json")),
            json!({"v":1,"id":stem,"tool":"list_sessions"}).to_string(),
        )
        .unwrap();
        fs::create_dir_all(homes.join(MGR).join(".cache")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, homes.join(MGR).join(".cache/tmgr-manager"))
            .unwrap();
        rt.manager_pass();
        assert!(elsewhere.join("req").join(format!("{stem}.json")).exists());
        assert!(!elsewhere.join("resp").exists());
    }

    #[test]
    fn a_second_manager_create_is_refused_while_one_lives() {
        let (_t, rt) = pair();
        assert_eq!(rt.live_manager().unwrap().id, MGR);
        let req: RunCreateReq = serde_json::from_value(json!({
            "profile": "claude-code", "cwd": "/tmp", "manager": true
        }))
        .unwrap();
        let e = rt.create_run(req.clone(), true).unwrap_err();
        assert_eq!(e.code, ErrorCode::Busy);
        assert!(rt.check_manager_create("desktop", &req).is_err());
        let mut other = req;
        other.profile = "opencode".into();
        assert_eq!(
            rt.check_manager_create(CLIENT_CLI, &other)
                .unwrap_err()
                .code,
            ErrorCode::InvalidParams
        );
    }

    #[test]
    fn a_folder_swapped_after_the_trust_check_is_refused_at_spawn() {
        use std::os::unix::fs::MetadataExt;
        let (t, rt) = pair();
        let dir = fs::canonicalize(t.path()).unwrap().join("proj");
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(t.path().join("homes")).unwrap();
        folders::add(&t.path().join("homes"), &dir, None, 1).unwrap();
        let host = ManagerHost {
            rt: &rt,
            me: MGR,
            unrestricted: false,
        };
        let trusted = host.trusted_dir(dir.to_str().unwrap()).unwrap();
        let meta = fs::metadata(&dir).unwrap();
        assert_eq!((trusted.pin.dev, trusted.pin.ino), (meta.dev(), meta.ino()));
        let spec = |pin| core::SpawnSpec {
            profile: "claude-code".into(),
            cwd: dir.clone(),
            name: None,
            model: None,
            mode: "ask".into(),
            no_sandbox: false,
            permission_cards: false,
            checkpoints: false,
            parent: Some(MGR.into()),
            card: None,
            remote_spawn: false,
            pin: Some(pin),
        };
        let moved = t.path().join("proj-moved");
        fs::rename(&dir, &moved).unwrap();
        fs::create_dir_all(&dir).unwrap();
        let err = host.spawn(spec(trusted.pin)).unwrap_err();
        assert_eq!(err, "approved folder changed");
    }

    #[test]
    fn spawn_req_carries_no_sandbox_only_when_asked() {
        let spec = |no_sandbox| core::SpawnSpec {
            profile: "claude-code".into(),
            cwd: "/w".into(),
            name: None,
            model: None,
            mode: "bypass".into(),
            no_sandbox,
            permission_cards: false,
            checkpoints: false,
            parent: None,
            card: Some("card_1".into()),
            remote_spawn: true,
            pin: None,
        };
        assert!(spawn_req(&spec(false)).unwrap().no_sandbox.is_none());
        let req = spawn_req(&spec(true)).unwrap();
        assert_eq!(req.no_sandbox, Some(Default::default()));
        assert_eq!(req.spawn_card.as_deref(), Some("card_1"));
    }

    #[test]
    fn remote_signed_spawns_carry_approval_cards_except_in_bypass_and_local_manager_spawns_do_not()
    {
        let make = |parent: Option<&str>,
                    card: Option<&str>,
                    remote_spawn: bool,
                    mode: &str,
                    permission_cards| core::SpawnSpec {
            profile: "claude-code".into(),
            cwd: "/w".into(),
            name: None,
            model: None,
            mode: mode.into(),
            no_sandbox: false,
            permission_cards,
            checkpoints: false,
            parent: parent.map(String::from),
            card: card.map(String::from),
            remote_spawn,
            pin: None,
        };
        assert!(
            spawn_req(&make(None, Some("card_1"), true, "ask", true))
                .unwrap()
                .permission_cards
        );
        assert!(
            !spawn_req(&make(None, Some("card_1"), true, "bypass", true))
                .unwrap()
                .permission_cards
        );
        assert!(
            !spawn_req(&make(None, Some("card_1"), true, "ask", false))
                .unwrap()
                .permission_cards
        );
        assert!(
            !spawn_req(&make(None, None, true, "ask", true))
                .unwrap()
                .permission_cards
        );
        assert!(
            !spawn_req(&make(Some(MGR), Some("card_1"), false, "ask", true))
                .unwrap()
                .permission_cards
        );
        assert!(
            !spawn_req(&make(None, Some("card_1"), false, "ask", true))
                .unwrap()
                .permission_cards
        );
        assert!(
            !spawn_req(&make(Some(MGR), None, false, "ask", true))
                .unwrap()
                .permission_cards
        );
    }

    #[test]
    fn precheck_refuses_what_the_run_plan_would_refuse() {
        let (t, rt) = pair();
        let host = ManagerHost {
            rt: &rt,
            me: MGR,
            unrestricted: false,
        };
        let spec = |profile: &str, mode: &str, card: Option<&str>| core::SpawnSpec {
            profile: profile.into(),
            cwd: t.path().to_path_buf(),
            name: None,
            model: None,
            mode: mode.into(),
            no_sandbox: false,
            permission_cards: false,
            checkpoints: false,
            parent: Some(MGR.into()),
            card: card.map(String::from),
            remote_spawn: false,
            pin: None,
        };
        host.precheck_spawn(&spec("claude-code", "bypass", Some("card_1")))
            .unwrap();
        let agy_err = host
            .precheck_spawn(&spec("agy", "bypass", Some("card_1")))
            .unwrap_err();
        assert_eq!(
            agy_err,
            "agy sessions accept input only from the owner (Google ToS)"
        );
        host.precheck_spawn(&spec("claude-code", "ask", None))
            .unwrap();
        assert!(host
            .precheck_spawn(&spec("cursor-agent", "bypass", Some("card_1")))
            .unwrap_err()
            .contains("cannot run in mode bypass"));
        assert!(host
            .precheck_spawn(&spec("codex", "plan", None))
            .unwrap_err()
            .contains("plan"));
        assert!(host
            .precheck_spawn(&spec("claude-code", "bypass", None))
            .is_err());
    }

    const RISKY: &str = "s_cccccccccc";

    fn unrestricted_pair(flags: Value) -> (tempfile::TempDir, Arc<Runner>) {
        let t = tempfile::Builder::new()
            .prefix("mu")
            .tempdir_in("/tmp")
            .unwrap();
        let rt = runner(t.path());
        let mut meta = json!({"manager": true});
        meta.as_object_mut()
            .unwrap()
            .extend(flags.as_object().unwrap().clone());
        add_meta(&rt, t.path(), MGR, meta);
        add_meta(
            &rt,
            t.path(),
            RISKY,
            json!({"permission_mode": "bypass", "no_sandbox": true}),
        );
        (t, rt)
    }

    fn send_through_the_spool(t: &Path, rt: &Arc<Runner>) -> String {
        let home = t.join("homes").join(MGR);
        let stem = format!("{}-1-ab", now_ms());
        let d = core::req_dir(&home);
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join(format!("{stem}.json")),
            json!({"v":1,"id":stem,"tool":"send_to_session","args":{"session": RISKY, "text": "hi"}})
                .to_string(),
        )
        .unwrap();
        rt.manager_pass();
        reply(t, &stem)["error"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    fn unrestricted_flags() -> Value {
        json!({"unrestricted": true, "no_sandbox": true, "permission_mode": "bypass"})
    }

    #[test]
    fn an_unrestricted_managers_spool_may_write_to_a_bypass_session() {
        let (t, rt) = unrestricted_pair(unrestricted_flags());
        assert!(is_unrestricted(&rt.live_manager().unwrap()));
        let e = send_through_the_spool(t.path(), &rt);
        assert!(!e.contains("bypass mode or without"), "{e}");
    }

    #[test]
    fn a_manager_missing_any_unrestricted_marker_may_not() {
        for flags in [
            json!({}),
            json!({"unrestricted": true, "no_sandbox": true}),
            json!({"unrestricted": true, "permission_mode": "bypass"}),
            json!({"no_sandbox": true, "permission_mode": "bypass"}),
        ] {
            let (t, rt) = unrestricted_pair(flags.clone());
            assert!(!is_unrestricted(&rt.live_manager().unwrap()), "{flags}");
            let e = send_through_the_spool(t.path(), &rt);
            assert!(e.contains("bypass mode or without"), "{flags}: {e}");
        }
    }

    #[test]
    fn the_mgr_rpc_host_writes_to_a_bypass_session_for_a_restricted_and_an_unrestricted_manager() {
        for flags in [unrestricted_flags(), json!({})] {
            let (_t, rt) = unrestricted_pair(flags);
            let manager = rt.live_manager().unwrap();
            let local = ManagerHost {
                rt: &rt,
                me: manager.id.as_str(),
                unrestricted: false,
            };
            let rpc = crate::mgr_rpc::dispatch::RpcHost {
                inner: &local,
                from: "mx_00000000000000bb",
                proposer: "remote:mx_00000000000000bb".into(),
            };
            let req = SpoolReq {
                v: 1,
                id: "1-1-a".into(),
                tool: "send_to_session".into(),
                args: json!({"session": RISKY, "text": "hi"}),
            };
            let e = core::execute(&rpc, &rt.mgr, &req);
            assert!(
                !e.as_ref()
                    .err()
                    .is_some_and(|e| e.contains("bypass mode or without")),
                "{e:?}"
            );
            let room = rt.chat.manager_room();
            let notes: Vec<String> = rt
                .chat
                .history(&room, None, Some(50))
                .unwrap()
                .into_iter()
                .map(|m| m.body_md)
                .collect();
            assert!(
                notes.contains(&format!(
                    "manager on mx_00000000000000bb wrote into no-sandbox session {RISKY}"
                )) || notes.contains(&format!(
                    "manager on mx_00000000000000bb wrote into bypass session {RISKY}"
                )),
                "{notes:?}"
            );
            let local_err = core::execute(&local, &rt.mgr, &req).unwrap_err();
            assert!(local_err.contains("bypass mode or without"), "{local_err}");
        }
    }

    #[test]
    fn runs_create_still_refuses_a_manager_without_the_sandbox_or_in_bypass() {
        let t = tempfile::Builder::new()
            .prefix("mr")
            .tempdir_in("/tmp")
            .unwrap();
        let rt = runner(t.path());
        for extra in [
            json!({"no_sandbox": {}}),
            json!({"permission_mode": "bypass"}),
            json!({"no_sandbox": {}, "permission_mode": "bypass"}),
        ] {
            let mut req = json!({"profile": "claude-code", "cwd": t.path(), "manager": true});
            req.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            let req: RunCreateReq = serde_json::from_value(req).unwrap();
            assert!(
                rt.check_manager_create(CLIENT_CLI, &req).is_err(),
                "{extra}"
            );
            let e = rt.create_run(req, true).unwrap_err();
            assert_eq!(e.code, ErrorCode::InvalidParams, "{extra}: {}", e.msg);
        }
    }

    #[test]
    fn agy_manager_remote_ask_buffers_event_without_enqueuing_pty_input() {
        let t = tempfile::Builder::new()
            .prefix("ma")
            .tempdir_in("/tmp")
            .unwrap();
        let rt = runner(t.path());
        add_meta(
            &rt,
            t.path(),
            MGR,
            json!({"manager": true, "profile": "agy", "argv": ["agy"]}),
        );
        let host = ManagerHost {
            rt: &rt,
            me: MGR,
            unrestricted: false,
        };
        let room = rt.chat.manager_room();
        host.queue_remote_ask(&room, "m_remote1", "status from peer")
            .unwrap();
        assert!(rt.chat.queued_ids(&room).is_empty());
        assert_eq!(
            rt.mgr.pending_owner_only_events(),
            vec!["status from peer".to_string()]
        );
    }

    #[test]
    fn deliver_prompts_drops_worker_agy_and_buffers_manager_agy() {
        let t = tempfile::Builder::new()
            .prefix("md")
            .tempdir_in("/tmp")
            .unwrap();
        let rt = runner(t.path());
        add_meta(
            &rt,
            t.path(),
            OTHER,
            json!({"manager": false, "profile": "agy", "argv": ["agy"]}),
        );
        add_meta(
            &rt,
            t.path(),
            MGR,
            json!({"manager": true, "profile": "agy", "argv": ["agy"]}),
        );
        rt.mgr.queue_prompt(OTHER, "should not be sent", now_ms());
        rt.mgr
            .queue_prompt(MGR, "card approved while switching", now_ms());
        rt.manager_pass();
        let mut remaining = 0usize;
        rt.mgr.deliver_prompts(now_ms(), |_| {
            remaining += 1;
            core::Delivery::Done
        });
        assert_eq!(remaining, 0);
        assert_eq!(
            rt.mgr.pending_owner_only_events(),
            vec!["card approved while switching".to_string()]
        );
    }

    #[test]
    fn deliver_prompts_delivers_agy_manager_queued_prompt_to_idle_worker_and_drops_when_non_agy() {
        let t = tempfile::Builder::new()
            .prefix("ma2")
            .tempdir_in("/tmp")
            .unwrap();
        let rt = runner(t.path());
        let (_d, worker, rx) = crate::daemon::tests::lone_session_for("agy", 80, 24);
        worker.feed(b"> \r\n? for shortcuts\r\n", true);
        lock(&rt.sessions).insert(OTHER.to_owned(), worker);

        let (_dm, mgr_agy, _rxm) = crate::daemon::tests::lone_session_for("agy", 80, 24);
        lock(&mgr_agy.inner).meta.manager = true;
        lock(&rt.sessions).insert(MGR.to_owned(), mgr_agy);

        rt.mgr
            .queue_prompt_for_agy_manager(OTHER, "run checks", now_ms());
        rt.manager_pass();
        let mut written = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            if let Frame::Bin(b) = msg {
                written.extend_from_slice(&b.data);
            }
        }
        assert!(
            String::from_utf8_lossy(&written).contains("run checks"),
            "expected prompt delivery for agy manager"
        );

        lock(&rt.sessions).remove(MGR);
        let (_dc, mgr_claude, _rxc) = crate::daemon::tests::lone_session_for("claude-code", 80, 24);
        lock(&mgr_claude.inner).meta.manager = true;
        lock(&rt.sessions).insert(MGR.to_owned(), mgr_claude);

        rt.mgr
            .queue_prompt_for_agy_manager(OTHER, "must drop", now_ms());
        rt.manager_pass();
        let mut after = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            if let Frame::Bin(b) = msg {
                after.extend_from_slice(&b.data);
            }
        }
        assert!(
            after.is_empty(),
            "non-agy manager must drop queued agy prompt"
        );
    }
}
