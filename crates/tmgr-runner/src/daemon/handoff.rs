use super::*;
use crate::handoff_store::HandoffStore;
use crate::switch::{self as sw, SwitchError, Target};
use tmgr_ipc::api::{HandoffFinishReq, HandoffFinishResp, HandoffPrepareReq, HandoffPrepareResp};
use tmgr_session::packet::HandoffPacket;

const SCREEN_LINES: u32 = 400;
const PACKET_FILE: &str = "handoff.json";
const MARKDOWN_FILE: &str = "handoff.md";

pub(super) fn switch_err(e: SwitchError) -> ApiErr {
    match e {
        SwitchError::Usage(m) => api(ErrorCode::InvalidParams, m),
        SwitchError::NotFound(m) => api(ErrorCode::NotFound, m),
        SwitchError::Conflict(m) => api(ErrorCode::Busy, m),
        SwitchError::Internal(m) => api(ErrorCode::Internal, m),
    }
}

pub(super) fn supports(profile: &str, mode: &str) -> bool {
    let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
    set.lookup(profile).is_ok_and(|p| {
        if p.has_permission_modes() {
            p.permission_args(mode).is_ok()
        } else {
            mode == "ask"
        }
    })
}

pub(super) fn has_permission_modes(profile: &str) -> bool {
    let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
    set.lookup(profile)
        .is_ok_and(profile::Profile::has_permission_modes)
}

pub(super) enum PinnedSource {
    File(tmgr_session::Agent, tmgr_session::locate::PinnedFile),
    OpenCode(Option<tmgr_session::Session>),
    None,
}

pub(super) type PinnedExport = (tmgr_session::Agent, std::ffi::OsString, Vec<u8>);
pub(super) type LoadedSource = (
    Option<(tmgr_session::Session, Option<PathBuf>)>,
    Option<PinnedExport>,
);

impl Runner {
    pub(super) fn pin_source_transcript(&self, old: &SessionInfo) -> PinnedSource {
        let chat_dir = self.cfg.dir.join("chat");
        match old.profile.as_deref() {
            Some("claude-code") => match crate::chat::tail::resolve_pinned_for_switch(
                old,
                tmgr_session::Agent::Claude,
                &chat_dir,
            ) {
                Some(pinned) => PinnedSource::File(tmgr_session::Agent::Claude, pinned),
                None => PinnedSource::None,
            },
            Some("codex") => match crate::chat::tail::resolve_pinned_for_switch(
                old,
                tmgr_session::Agent::Codex,
                &chat_dir,
            ) {
                Some(pinned) => PinnedSource::File(tmgr_session::Agent::Codex, pinned),
                None => PinnedSource::None,
            },
            Some("agy") => match crate::chat::agy::resolve_pinned_for_switch(old, &chat_dir) {
                Some(pinned) => PinnedSource::File(tmgr_session::Agent::Agy, pinned),
                None => PinnedSource::None,
            },
            Some("opencode") => PinnedSource::OpenCode(
                crate::chat::opencode::load_session_for_switch(old, &chat_dir, &self.chat),
            ),
            _ => PinnedSource::None,
        }
    }

    pub(super) fn load_pinned_source(
        &self,
        old: &SessionInfo,
        pinned: PinnedSource,
    ) -> LoadedSource {
        let chat_dir = self.cfg.dir.join("chat");
        match pinned {
            PinnedSource::File(agent, file) => {
                let path = file.path.clone();
                match tmgr_session::locate::load_and_mask_pinned(agent, file) {
                    Ok((sess, masked)) => {
                        let pinned_export = masked.map(|(name, bytes)| (agent, name, bytes));
                        let export_path = pinned_export.is_none().then_some(path);
                        (Some((sess, export_path)), pinned_export)
                    }
                    Err(_) => (None, None),
                }
            }
            PinnedSource::OpenCode(pre_snapshot) => (
                crate::chat::opencode::load_session_for_switch(old, &chat_dir, &self.chat)
                    .or(pre_snapshot)
                    .map(|sess| (sess, None)),
                None,
            ),
            PinnedSource::None => (None, None),
        }
    }
    fn handoff_session(&self, id: &str) -> Result<Arc<Session>, ApiErr> {
        if !valid_session_id(id) {
            return Err(api(ErrorCode::InvalidParams, "invalid session id"));
        }
        self.session(id)
            .ok_or_else(|| api(ErrorCode::NotFound, "no such session"))
    }

    pub(super) fn handoff_dispatch(
        &self,
        conn: &Conn,
        m: &str,
        p: &Value,
    ) -> Result<Value, ApiErr> {
        if conn.client != CLIENT_CLI {
            return Err(api(
                ErrorCode::Forbidden,
                "handoff methods are accepted only from the tmgr CLI",
            ));
        }
        match m {
            method::HANDOFF_PREPARE => self.handoff_prepare(params(p)?).map(|r| to_json(&r)),
            _ => self.handoff_finish(params(p)?).map(|r| to_json(&r)),
        }
    }

    fn handoff_prepare(&self, req: HandoffPrepareReq) -> Result<HandoffPrepareResp, ApiErr> {
        let s = self.handoff_session(&req.session)?;
        let _guard = self.switch_guard(&req.session)?;
        let old = s.info();
        let target = Target::of_profile(Some(&req.to)).ok_or_else(|| {
            api(
                ErrorCode::InvalidParams,
                format!("{} is not a switch target", req.to),
            )
        })?;
        let target = sw::check(&old, Some(target)).map_err(switch_err)?;
        let carried = sw::carry(&old, target, req.keep_bypass, supports).map_err(switch_err)?;
        let screen = s.text(Some(SCREEN_LINES)).lines;
        let pinned = self.pin_source_transcript(&old);
        let (preloaded, _) = self.load_pinned_source(&old, pinned);
        let sessions: Vec<SessionInfo> = self.all().iter().map(|x| x.info()).collect();
        let (inputs, _fallback_warn) = sw::prepare_inputs_with_session(
            &old,
            &sessions,
            target,
            req.task_ref.as_deref(),
            &screen,
            preloaded,
        )
        .map_err(switch_err)?;
        let store = HandoffStore::open(&self.cfg.dir)
            .map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
        let mut random = [0u8; 10];
        getrandom::fill(&mut random).map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
        let background = sw::snapshot_background_work(&old, &sessions);
        let h = sw::build_handoff(
            &store,
            &self.chat,
            &old,
            &inputs,
            target,
            &carried,
            &background,
            now_ms(),
            random,
        )
        .map_err(switch_err)?;
        Ok(HandoffPrepareResp {
            packet_id: h.packet_id,
            prompt: h.prompt,
            mode: carried.mode,
            fell_back: carried.fell_back,
            bypass_dropped: carried.bypass_dropped,
        })
    }

    pub(super) fn finish_handoff(
        &self,
        store: &HandoffStore,
        new_session: &str,
        value: &Value,
        packet: &HandoffPacket,
        target: Target,
        already_staged: bool,
    ) -> Vec<String> {
        let old = self.handoff_session(&packet.from.session).map(|s| s.info());
        let mut warnings: Vec<String> = Vec::new();
        if !already_staged {
            let home = self.cfg.homes.join(new_session);
            match &old {
                Ok(old) => {
                    let pinned = self.pin_source_transcript(old);
                    let (preloaded, pinned_export) = self.load_pinned_source(old, pinned);
                    if let Some((agent, name, data)) = pinned_export {
                        if let Err(e) =
                            tmgr_session::locate::write_masked_export(agent, &name, &data, &home)
                        {
                            warnings.push(format!(
                                "the old conversation could not be copied for lookup ({e}); the note still carries the essentials"
                            ));
                        }
                    }
                    let sessions: Vec<SessionInfo> = self.all().iter().map(|x| x.info()).collect();
                    match sw::prepare_inputs_with_session(
                        old,
                        &sessions,
                        target,
                        None,
                        &[],
                        preloaded,
                    ) {
                        Ok((inputs, _)) => {
                            warnings.extend(sw::export_all_at(&home, &inputs.exports))
                        }
                        Err(e) => warnings.push(e.to_string()),
                    }
                }
                Err(e) => warnings.push(format!("the old session is unavailable: {}", e.msg)),
            }
            let copied = serde_json::to_vec_pretty(value)
                .map_err(|e| e.to_string())
                .and_then(|b| write_atomic(&home.join(PACKET_FILE), &b).map_err(|e| e.to_string()));
            if let Err(e) = copied {
                warnings.push(format!("the handoff packet could not be copied: {e}"));
            }
            if let Ok(Some(md)) = store.get_markdown(&packet.id) {
                if let Err(e) = write_atomic(&home.join(MARKDOWN_FILE), md.as_bytes()) {
                    warnings.push(format!("the handoff markdown could not be copied: {e}"));
                }
            }
        }
        if let Ok(old) = &old {
            if let Err(e) = sw::announce(&self.chat, old, new_session, packet, target) {
                warnings.push(format!("the chat note was not written: {e}"));
            }
        }
        if let Err(e) = store.mark_finished(&packet.id, new_session) {
            warnings.push(format!("the handoff packet was not marked finished: {e}"));
        }
        warnings
    }

    fn handoff_finish(&self, req: HandoffFinishReq) -> Result<HandoffFinishResp, ApiErr> {
        let new_sess = self.handoff_session(&req.new_session)?.info();
        let store = HandoffStore::open(&self.cfg.dir)
            .map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
        let value = store
            .get(&req.packet_id)
            .map_err(|e| api(ErrorCode::InvalidParams, e.to_string()))?
            .ok_or_else(|| api(ErrorCode::NotFound, "no such handoff packet"))?;
        let packet: HandoffPacket = serde_json::from_value(value.clone())
            .map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
        if req.new_session == packet.from.session {
            return Err(api(
                ErrorCode::InvalidParams,
                "the new session is the one being replaced",
            ));
        }
        if new_sess.handoff_from.as_deref() != Some(packet.from.session.as_str()) {
            return Err(api(
                ErrorCode::InvalidParams,
                "the new session does not belong to this handoff source",
            ));
        }
        if new_sess.profile.as_deref() != Some(packet.to.profile.as_str()) {
            return Err(api(
                ErrorCode::InvalidParams,
                "the new session profile does not match the handoff target",
            ));
        }
        let target = Target::of_profile(Some(&packet.to.profile))
            .ok_or_else(|| api(ErrorCode::Internal, "the packet names an unknown target"))?;
        let _guard = self.switch_guard(&packet.from.session)?;
        if let Some(prev_successor) = store.finished_successor(&req.packet_id) {
            if prev_successor != req.new_session {
                return Err(api(
                    ErrorCode::Busy,
                    "the handoff packet was already finished for another session",
                ));
            }
        }
        let warnings =
            self.finish_handoff(&store, &req.new_session, &value, &packet, target, false);
        Ok(HandoffFinishResp {
            warning: (!warnings.is_empty()).then(|| warnings.join("; ")),
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;

    const OLD: &str = "s_aaaaaaaaaa";
    const NEW: &str = "s_bbbbbbbbbb";

    pub(in crate::daemon) fn runner(dir: &Path) -> Arc<Runner> {
        fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        let cfg = RunnerConfig {
            dir: dir.join("run"),
            homes: dir.join("homes"),
            self_exe: PathBuf::from("tmgr"),
            quiet_ms: 1000,
            version: "test".into(),
            max_sessions: 4,
            relay: None,
            pin_check: None,
        };
        let chat_store = Arc::new(chat::Chat::open(&cfg.dir));
        Arc::new(Runner {
            rename_lock: Mutex::new(()),
            switch_lock: Mutex::new(HashSet::new()),
            switch_relay: Mutex::new(()),
            spawn_gate: super::spawnauth::SpawnGate::default(),
            permit_relay: super::permitrelay::PermitRelay::default(),
            poll_relay: super::pollrelay::PollRelay::default(),
            dialog_relay: super::dialogrelay::DialogRelay::default(),
            capture_fast_until: Mutex::new(None),
            chat: chat_store.clone(),
            artifacts: Arc::new(crate::chat::artifacts::ArtifactStore::open(&cfg.dir).unwrap()),
            mgr: Arc::new(crate::manager::State::new(Box::new(chat_store))),
            cfg,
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
            dialog_seen: Mutex::new(HashMap::new()),
        })
    }

    fn add(rt: &Runner, root: &Path, id: &str, mode: Option<&str>) {
        let meta: Meta = serde_json::from_value(serde_json::json!({
            "id": id, "name": "n", "argv": ["opencode"], "cwd": root,
            "profile": "opencode", "created_ms": 0, "cols": 100, "rows": 24,
            "shim_pid": 1, "child_pid": 2, "permission_mode": mode,
        }))
        .unwrap();
        let sdir = root.join(id);
        fs::create_dir_all(&sdir).unwrap();
        fs::create_dir_all(rt.cfg.homes.join(id)).unwrap();
        let s = rt.new_session(meta, None, &sdir);
        lock(&rt.sessions).insert(id.into(), s);
    }

    fn conn(client: &str) -> Arc<Conn> {
        let (a, _b) = UnixStream::pair().unwrap();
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

    fn call(rt: &Arc<Runner>, client: &str, m: &str, p: Value) -> Result<Value, ApiErr> {
        rt.dispatch(
            &conn(client),
            &Request {
                id: 1,
                method: m.into(),
                params: p,
            },
        )
    }

    fn prepare(rt: &Arc<Runner>, keep_bypass: bool) -> HandoffPrepareResp {
        let req = HandoffPrepareReq {
            session: OLD.into(),
            to: "codex".into(),
            keep_bypass,
            task_ref: None,
        };
        serde_json::from_value(
            call(rt, CLIENT_CLI, method::HANDOFF_PREPARE, to_json(&req)).unwrap(),
        )
        .unwrap()
    }

    fn finish(rt: &Arc<Runner>, id: &str) -> Result<Value, ApiErr> {
        let req = HandoffFinishReq {
            packet_id: id.into(),
            new_session: NEW.into(),
        };
        call(rt, CLIENT_CLI, method::HANDOFF_FINISH, to_json(&req))
    }

    fn add_successor(rt: &Runner, root: &Path, id: &str, profile: &str, parent: &str) {
        let meta: Meta = serde_json::from_value(serde_json::json!({
            "id": id, "name": "n", "argv": [profile], "cwd": root,
            "profile": profile, "created_ms": 0, "cols": 100, "rows": 24,
            "shim_pid": 1, "child_pid": 2, "handoff_from": parent,
        }))
        .unwrap();
        let sdir = root.join(id);
        fs::create_dir_all(&sdir).unwrap();
        fs::create_dir_all(rt.cfg.homes.join(id)).unwrap();
        let s = rt.new_session(meta, None, &sdir);
        lock(&rt.sessions).insert(id.into(), s);
    }

    fn kit() -> (tempfile::TempDir, Arc<Runner>) {
        let t = tempfile::tempdir().unwrap();
        let rt = runner(t.path());
        add(&rt, t.path(), OLD, None);
        add_successor(&rt, t.path(), NEW, "codex", OLD);
        (t, rt)
    }

    #[test]
    fn only_the_cli_may_call_the_handoff_methods() {
        let (_t, rt) = kit();
        let prep = to_json(&HandoffPrepareReq {
            session: OLD.into(),
            to: "codex".into(),
            keep_bypass: false,
            task_ref: None,
        });
        let fin = to_json(&HandoffFinishReq {
            packet_id: "h_x".into(),
            new_session: NEW.into(),
        });
        for client in [CLIENT_DESKTOP, CLIENT_WORKER, "other", ""] {
            for (m, p) in [
                (method::HANDOFF_PREPARE, &prep),
                (method::HANDOFF_FINISH, &fin),
            ] {
                let e = call(&rt, client, m, p.clone()).unwrap_err();
                assert_eq!(e.code, ErrorCode::Forbidden, "{client} {m}");
            }
        }
    }

    #[test]
    fn prepare_stores_a_private_packet_and_a_rerun_reuses_it() {
        let (t, rt) = kit();
        let first = prepare(&rt, false);
        let path = t
            .path()
            .join("run/handoff")
            .join(format!("{}.json", first.packet_id));
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(!first.prompt.is_empty());
        let second = prepare(&rt, false);
        assert_eq!(second.packet_id, first.packet_id);
        let json_files = fs::read_dir(t.path().join("run/handoff"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
            .count();
        assert_eq!(json_files, 1);
        let md_path = t
            .path()
            .join("run/handoff")
            .join(format!("{}.md", first.packet_id));
        assert_eq!(
            fs::metadata(&md_path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn bypass_is_never_carried_without_keep_bypass() {
        let t = tempfile::tempdir().unwrap();
        let rt = runner(t.path());
        add(&rt, t.path(), OLD, Some("bypass"));
        let r = prepare(&rt, false);
        assert_eq!(r.mode, "ask");
        assert!(r.bypass_dropped);
    }

    #[test]
    fn finish_writes_both_messages_once_and_copies_the_packet() {
        let (t, rt) = kit();
        let id = prepare(&rt, false).packet_id;
        finish(&rt, &id).unwrap();
        finish(&rt, &id).unwrap();
        let count = |sid: &str| {
            rt.chat
                .history(&rt.chat.session_room(sid), None, None)
                .unwrap()
                .iter()
                .filter(|m| m.body_md.contains(&id))
                .count()
        };
        assert_eq!(count(OLD), 1);
        assert_eq!(count(NEW), 1);
        let copy = t.path().join("homes").join(NEW).join(PACKET_FILE);
        assert_eq!(
            fs::metadata(&copy).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let v: Value = serde_json::from_slice(&fs::read(&copy).unwrap()).unwrap();
        assert_eq!(v["id"], id.as_str());
    }

    #[test]
    fn finish_refuses_an_unknown_packet() {
        let (_t, rt) = kit();
        let e = finish(&rt, &format!("h_{}", "0".repeat(32))).unwrap_err();
        assert_eq!(e.code, ErrorCode::NotFound);
    }

    #[test]
    fn finish_rejects_the_old_session_and_unknown_or_invalid_new_sessions() {
        let (_t, rt) = kit();
        let id = prepare(&rt, false).packet_id;
        let to = |new: &str| {
            let req = HandoffFinishReq {
                packet_id: id.clone(),
                new_session: new.into(),
            };
            call(&rt, CLIENT_CLI, method::HANDOFF_FINISH, to_json(&req)).unwrap_err()
        };
        assert_eq!(to(OLD).code, ErrorCode::InvalidParams);
        assert_eq!(to("s_cccccccccc").code, ErrorCode::NotFound);
        assert_eq!(to("../x").code, ErrorCode::InvalidParams);
    }

    #[test]
    fn a_chat_failure_still_leaves_the_packet_copy_and_a_warning() {
        let (t, rt) = kit();
        let id = prepare(&rt, false).packet_id;
        let rooms = t.path().join("run/chat");
        if rooms.exists() {
            fs::remove_dir_all(&rooms).unwrap();
        }
        fs::write(&rooms, "x").unwrap();
        let r = finish(&rt, &id).unwrap();
        let copy = t.path().join("homes").join(NEW).join(PACKET_FILE);
        assert!(copy.exists());
        assert!(r["warning"].as_str().unwrap().contains("chat note"));
    }

    #[test]
    fn a_finished_handoff_is_not_reused_by_the_next_prepare() {
        let (_t, rt) = kit();
        let first = prepare(&rt, false).packet_id;
        finish(&rt, &first).unwrap();
        assert_ne!(prepare(&rt, false).packet_id, first);
    }

    #[test]
    fn finish_rejects_mismatched_handoff_parent_and_reused_finished_packet() {
        let (t, rt) = kit();
        let id = prepare(&rt, false).packet_id;
        let other = "s_dddddddddd";
        let meta: Meta = serde_json::from_value(serde_json::json!({
            "id": other, "name": "n", "argv": ["codex"], "cwd": t.path(),
            "profile": "codex", "created_ms": 0, "cols": 100, "rows": 24,
            "shim_pid": 1, "child_pid": 2, "handoff_from": "s_eeeeeeeeee",
        }))
        .unwrap();
        let sdir = t.path().join(other);
        fs::create_dir_all(&sdir).unwrap();
        fs::create_dir_all(rt.cfg.homes.join(other)).unwrap();
        let s = rt.new_session(meta, None, &sdir);
        lock(&rt.sessions).insert(other.into(), s);

        let e = call(
            &rt,
            CLIENT_CLI,
            method::HANDOFF_FINISH,
            to_json(&HandoffFinishReq {
                packet_id: id.clone(),
                new_session: other.into(),
            }),
        )
        .unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidParams);

        finish(&rt, &id).unwrap();
        let another = "s_ffffffffff";
        add_successor(&rt, t.path(), another, "codex", OLD);
        let e = call(
            &rt,
            CLIENT_CLI,
            method::HANDOFF_FINISH,
            to_json(&HandoffFinishReq {
                packet_id: id,
                new_session: another.into(),
            }),
        )
        .unwrap_err();
        assert_eq!(e.code, ErrorCode::Busy);
    }
}
