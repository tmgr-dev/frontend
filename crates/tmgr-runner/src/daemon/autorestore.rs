use super::*;

pub(super) const MAX_RESTORES: usize = 3;
pub(super) const WINDOW_MS: u64 = 10 * 60 * 1000;
pub(super) const NOTE: &str = "Restored after runner restart.";
const REC_FILE: &str = "autorestore.json";
pub(super) const STOPPED_FILE: &str = "stopped";
const BEAT_FILE: &str = "runner-up.json";
const SUCCESSORS_FILE: &str = "restored.json";
const SUCCESSOR_KEEP_MS: u64 = 6 * 3600 * 1000;
const MAX_SUCCESSORS: usize = 256;
const MAX_HOPS: usize = 4;
const SIGNAL_EXIT_KEEP_MS: u64 = 2 * 60 * 1000;

static FROZEN: AtomicBool = AtomicBool::new(false);
static TERM_SIG: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

pub(super) fn received_term_signal() -> libc::c_int {
    TERM_SIG.load(Ordering::SeqCst)
}

pub(super) fn freeze_beat_on_term() {
    TERM_SIG.store(0, Ordering::SeqCst);
    extern "C" fn on_term(sig: libc::c_int) {
        FROZEN.store(true, Ordering::SeqCst);
        let _ = TERM_SIG.compare_exchange(0, sig, Ordering::SeqCst, Ordering::SeqCst);
        unsafe {
            libc::signal(sig, libc::SIG_DFL);
        }
    }
    for sig in [libc::SIGTERM, libc::SIGHUP] {
        unsafe {
            let prev = libc::signal(
                sig,
                on_term as extern "C" fn(libc::c_int) as libc::sighandler_t,
            );
            if prev == libc::SIG_IGN {
                libc::signal(sig, libc::SIG_IGN);
            }
        }
    }
}

pub(super) fn died_by_signal(s: &State, signal: Option<i32>) -> bool {
    if s.kind != StateKind::Exited || s.detail.as_deref() == Some("interrupted") {
        return false;
    }
    match signal {
        Some(sig) => matches!(sig, libc::SIGTERM | libc::SIGHUP),
        None => matches!(s.exit_code, Some(143 | 129)),
    }
}

const NO_PROFILE: &str = "it has no agent profile, so there is no conversation to resume";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Handled,
    Skipped(String),
    Restored(String),
}

#[derive(Serialize, Deserialize, Default, Debug, PartialEq, Eq)]
pub(super) struct Rec {
    #[serde(default)]
    pub seen: bool,
    #[serde(default)]
    pub restores: Vec<u64>,
}

impl Rec {
    pub(super) fn load(sdir: &Path) -> Rec {
        fs::read(sdir.join(REC_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub(super) fn save(&self, sdir: &Path) {
        if let Ok(bytes) = serde_json::to_vec(self) {
            let _ = crate::wire::write_atomic(&sdir.join(REC_FILE), &bytes);
        }
    }
}

pub(super) fn guard_blocks(restores: &[u64], now: u64) -> bool {
    restores
        .iter()
        .filter(|t| now.saturating_sub(**t) < WINDOW_MS)
        .count()
        >= MAX_RESTORES
}

#[derive(Serialize, Deserialize, Default, Debug, PartialEq, Eq)]
pub(super) struct Beat {
    pub alive: Vec<String>,
}

pub(super) fn read_beat(dir: &Path) -> Option<Beat> {
    serde_json::from_slice(&fs::read(dir.join(BEAT_FILE)).ok()?).ok()
}

pub(super) fn mark_stopped(sdir: &Path) {
    let _ = crate::wire::write_atomic(&sdir.join(STOPPED_FILE), b"1");
}

pub(super) fn enabled(config_dir: Option<&Path>) -> bool {
    let Some(dir) = config_dir else { return true };
    let text = match fs::read_to_string(dir.join("config.toml")) {
        Ok(t) => t,
        Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
    };
    let Ok(table) = text.parse::<toml::Table>() else {
        return false;
    };
    match table.get("runner") {
        None => true,
        Some(runner) => match runner.as_table().and_then(|r| r.get("auto_restore")) {
            None => runner.is_table(),
            Some(v) => v.as_bool().unwrap_or(false),
        },
    }
}

pub(super) fn skip_reason(meta: &Meta, intent: &restore::Intent) -> Option<&'static str> {
    if meta.kind == Some(SessionKind::Shell) {
        Some("it is a shell")
    } else if meta.manager || meta.unrestricted {
        Some("it is a manager session")
    } else if meta.profile.is_none() {
        Some(NO_PROFILE)
    } else if meta.origin.is_some() || intent.origin.is_some() {
        Some("it was started over a link")
    } else if meta.start_key.is_some() || intent.keyed == Some(true) || intent.needs_queue_pin() {
        Some("it was started by the queue")
    } else if meta.team.is_some() {
        Some("it belongs to a team")
    } else if intent.agent_work || meta.bundled || meta.bundle_sha256.is_some() {
        Some("it was started by an agent work approval")
    } else if meta.clone_of.is_some() || intent.clone_of.is_some() || meta.multi {
        Some("it runs in a task copy")
    } else if meta.spawn_card.is_some() || meta.spawned_by.is_some() {
        Some("it was started by a spawn card or another agent")
    } else if meta.no_sandbox != intent.no_sandbox {
        Some("its launch record disagrees with the session about the sandbox")
    } else if intent.bypass != (meta.permission_mode.as_deref() == Some("bypass")) {
        Some("its launch record disagrees with the session about the permission mode")
    } else {
        None
    }
}

#[derive(Serialize, Deserialize)]
struct Successor {
    new: String,
    at: u64,
}

fn read_successors(dir: &Path) -> HashMap<String, Successor> {
    fs::read(dir.join(SUCCESSORS_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub(super) fn remember_successor(dir: &Path, old: &str, new: &str, now: u64) {
    let mut map = read_successors(dir);
    map.retain(|_, s| now.saturating_sub(s.at) < SUCCESSOR_KEEP_MS);
    if map.len() >= MAX_SUCCESSORS {
        return;
    }
    map.insert(
        old.to_string(),
        Successor {
            new: new.to_string(),
            at: now,
        },
    );
    if let Ok(bytes) = serde_json::to_vec(&map) {
        let _ = crate::wire::write_atomic(&dir.join(SUCCESSORS_FILE), &bytes);
    }
}

pub(super) fn successor(dir: &Path, old: &str, now: u64) -> Option<String> {
    let map = read_successors(dir);
    let mut cur = old;
    let mut hops = 0;
    while let Some(s) = map
        .get(cur)
        .filter(|s| now.saturating_sub(s.at) < SUCCESSOR_KEEP_MS)
    {
        cur = &s.new;
        hops += 1;
        if hops >= MAX_HOPS {
            break;
        }
    }
    (hops > 0).then(|| cur.to_string())
}

fn in_beat(exited: bool, halted: bool, kept: bool) -> bool {
    (!exited && !halted) || kept
}

impl Runner {
    pub(super) fn live_room<'a>(
        &self,
        room: &'a tmgr_ipc::chat::RoomRef,
    ) -> std::borrow::Cow<'a, tmgr_ipc::chat::RoomRef> {
        let Some(id) = room.session.as_deref() else {
            return std::borrow::Cow::Borrowed(room);
        };
        if self.session(id).is_some() {
            return std::borrow::Cow::Borrowed(room);
        }
        match successor(&self.cfg.dir, id, now_ms()) {
            Some(new) if self.session(&new).is_some() => {
                std::borrow::Cow::Owned(tmgr_ipc::chat::RoomRef::session(self.chat.machine(), &new))
            }
            _ => std::borrow::Cow::Borrowed(room),
        }
    }

    pub(super) fn no_such_session(&self, id: &str) -> ApiErr {
        match successor(&self.cfg.dir, id, now_ms()).filter(|n| self.session(n).is_some()) {
            Some(new) => api(
                ErrorCode::NotFound,
                format!(
                    "session {id} was restored as {new} after a runner restart; attach with `tmgr attach {new}`"
                ),
            ),
            None => api(ErrorCode::NotFound, "no such session"),
        }
    }

    pub(super) fn auto_restore_all(self: &Arc<Self>, prev: Option<Beat>) {
        let mut dirs = lock(&self.client_config_dirs).clone();
        if let Some(d) = crate::artifact_hint::config_dir().filter(|d| !dirs.contains(d)) {
            dirs.push(d);
        }
        let on = dirs.iter().all(|d| enabled(Some(d)));
        self.auto_restore_pass(on, prev.as_ref());
    }

    fn signal_exit_kept(&self, s: &Session, now: u64) -> bool {
        let st = s.state();
        died_by_signal(&st, lock(&s.inner).meta.exit_signal)
            && !s.halted.load(Ordering::SeqCst)
            && now.saturating_sub(st.since_ms) < SIGNAL_EXIT_KEEP_MS
            && !s.revoking.load(Ordering::SeqCst)
            && !s.is_shell()
            && !self.sdir(&s.id).join(STOPPED_FILE).exists()
    }

    pub(super) fn beat(&self, last: &mut Option<Vec<String>>) {
        if FROZEN.load(Ordering::SeqCst) {
            return;
        }
        let now = now_ms();
        let mut alive: Vec<String> = self
            .all()
            .iter()
            .filter(|s| {
                in_beat(
                    s.is_exited(),
                    s.halted.load(Ordering::SeqCst),
                    self.signal_exit_kept(s, now),
                )
            })
            .map(|s| s.id.clone())
            .collect();
        alive.sort();
        if last.as_ref() == Some(&alive) {
            return;
        }
        let beat = Beat { alive };
        let written = serde_json::to_vec(&beat)
            .ok()
            .and_then(|b| crate::wire::write_atomic(&self.cfg.dir.join(BEAT_FILE), &b).ok());
        if written.is_some() {
            *last = Some(beat.alive);
        }
    }

    pub(super) fn auto_restore_pass(
        self: &Arc<Self>,
        on: bool,
        prev: Option<&Beat>,
    ) -> Vec<(String, Outcome)> {
        let mut found: Vec<Arc<Session>> = self
            .all()
            .into_iter()
            .filter(|s| {
                let st = s.state();
                !s.revoking.load(Ordering::SeqCst)
                    && (is_interrupted(&st)
                        || (died_by_signal(&st, lock(&s.inner).meta.exit_signal)
                            && prev.is_some_and(|b| b.alive.iter().any(|i| *i == s.id))))
            })
            .collect();
        found.sort_by_key(|s| lock(&s.inner).meta.created_ms);
        found
            .iter()
            .map(|s| (s.id.clone(), self.auto_restore_one(s, on, prev)))
            .collect()
    }

    fn successor_of(&self, old: &str) -> Option<String> {
        self.all()
            .into_iter()
            .find(|o| lock(&o.inner).meta.resumed_from.as_deref() == Some(old))
            .map(|o| o.id.clone())
    }

    fn auto_restore_one(
        self: &Arc<Self>,
        s: &Arc<Session>,
        on: bool,
        prev: Option<&Beat>,
    ) -> Outcome {
        let old = s.id.as_str();
        let sdir = self.sdir(old);
        let mut rec = Rec::load(&sdir);
        if rec.seen {
            return Outcome::Handled;
        }
        let meta = lock(&s.inner).meta.clone();
        if meta.kind == Some(SessionKind::Shell) {
            return Outcome::Handled;
        }
        let skip = |rec: &mut Rec, why: String| {
            rec.seen = true;
            rec.save(&sdir);
            log(&format!(
                "session {old} not restored after runner restart: {why}"
            ));
            Outcome::Skipped(why)
        };
        if !on {
            return skip(&mut rec, "runner.auto_restore is off".into());
        }
        let Some(profile) = meta.profile.clone() else {
            return skip(&mut rec, NO_PROFILE.into());
        };
        if sdir.join(STOPPED_FILE).exists() {
            return skip(&mut rec, "it was stopped".into());
        }
        match prev {
            None => {
                return skip(
                    &mut rec,
                    "there is no record of what ran before the runner went down".into(),
                )
            }
            Some(b) if !b.alive.iter().any(|i| i == old) => {
                return skip(
                    &mut rec,
                    "it was not running when the runner went down".into(),
                )
            }
            Some(_) => {}
        }
        let intent = match self.load_launch(&meta, &profile) {
            Ok((intent, _)) => intent,
            Err(e) => return skip(&mut rec, e.msg),
        };
        if let Some(why) = skip_reason(&meta, &intent) {
            return skip(&mut rec, why.into());
        }
        if let Some(new) = self.successor_of(old) {
            return skip(&mut rec, format!("it was already restored as {new}"));
        }
        let now = now_ms();
        if now.saturating_sub(intent.created_ms) > restore::TTL_MS {
            return skip(&mut rec, "it is older than 7 days".into());
        }
        if matches!(
            restore::status(&intent, now, false),
            restore::Status::Running | restore::Status::Restoring
        ) {
            return skip(&mut rec, "it may still be running".into());
        }
        let mut counted = rec.restores.clone();
        if let Some(from) = meta.resumed_from.as_deref().filter(|f| valid_session_id(f)) {
            counted.extend(Rec::load(&self.sdir(from)).restores);
        }
        if guard_blocks(&counted, now) {
            let why = format!(
                "it was restored {MAX_RESTORES} times in the last {} minutes",
                WINDOW_MS / 60_000
            );
            self.note_room(old, &format!("Not restored: {why}."));
            return skip(&mut rec, why);
        }
        let set = ProfileSet::load(profile::user_dir().as_deref()).0;
        let Some(prof) = set.get(&profile) else {
            return skip(&mut rec, "its agent profile is gone".into());
        };
        if prof.resume.is_none() {
            return skip(
                &mut rec,
                "its agent profile cannot resume a conversation".into(),
            );
        }
        if !intent.no_sandbox && !self.cfg.homes.join(old).is_dir() {
            return skip(
                &mut rec,
                "its run home is gone, so its conversation cannot be resumed".into(),
            );
        }
        counted.push(now);
        counted.retain(|t| now.saturating_sub(*t) < WINDOW_MS);
        rec.restores = counted;
        rec.save(&sdir);
        let params = ResumeParams {
            id: old.to_string(),
            cols: meta.cols,
            rows: meta.rows,
            permission_mode: intent.bypass.then(|| "bypass".to_string()),
            no_sandbox: intent.no_sandbox.then(Default::default),
            agent_session_id: None,
            origin: None,
        };
        match self.resume_session_noted(&params, Some(NOTE)) {
            Ok(run) => {
                let new = run.session.id.clone();
                Rec {
                    seen: false,
                    restores: rec.restores,
                }
                .save(&self.sdir(&new));
                remember_successor(&self.cfg.dir, old, &new, now);
                self.note_room(&new, NOTE);
                self.note_room(old, &format!("Restored as {new} after runner restart."));
                log(&format!(
                    "session {old} restored as {new} after runner restart ({}) {}",
                    run.via.as_deref().unwrap_or("fresh"),
                    format_audit("auto-restore", "runner-restart")
                ));
                Outcome::Restored(new)
            }
            Err(e) => skip(&mut rec, e.msg),
        }
    }

    fn note_room(&self, session: &str, text: &str) {
        let room = tmgr_ipc::chat::RoomRef::session(self.chat.machine(), session);
        if let Err(e) = self.chat.reply_system(&room, None, text) {
            log(&format!("session {session}: restore note not stored: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::manager::tests::runner;
    use serde_json::json;
    use std::os::unix::fs::MetadataExt;

    const DEAD: u32 = 999_999;

    fn exited(code: i32) -> serde_json::Value {
        json!({"kind": "exited", "since_ms": now_ms(), "exit_code": code})
    }

    fn working() -> serde_json::Value {
        json!({"kind": "working", "since_ms": now_ms()})
    }

    fn plant(t: &Path, id: &str, extra: serde_json::Value) {
        let cwd = t.join("work");
        fs::create_dir_all(&cwd).unwrap();
        let md = fs::metadata(&cwd).unwrap();
        let mut meta = json!({
            "id": id, "name": id, "argv": ["claude"], "cwd": cwd,
            "profile": "claude-code", "created_ms": now_ms(), "cols": 100, "rows": 24,
            "shim_pid": DEAD, "child_pid": DEAD, "cwd_id": [md.dev(), md.ino()],
            "last_state": working(),
        });
        meta.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let sdir = t.join("run").join("sessions").join(id);
        fs::create_dir_all(&sdir).unwrap();
        fs::write(sdir.join("meta.json"), meta.to_string()).unwrap();
    }

    fn pass(rt: &Arc<Runner>, on: bool) -> Vec<(String, Outcome)> {
        let beat = Beat {
            alive: rt.all().iter().map(|s| s.id.clone()).collect(),
        };
        rt.auto_restore_pass(on, Some(&beat))
    }

    fn restart(t: &Path) -> Arc<Runner> {
        let rt = runner(t);
        rt.adopt_all();
        rt
    }

    fn outcome(res: &[(String, Outcome)], id: &str) -> Option<String> {
        res.iter()
            .find(|(i, _)| i == id)
            .map(|(_, o)| format!("{o:?}"))
    }

    fn tmp() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("ar")
            .tempdir_in("/tmp")
            .unwrap()
    }

    fn intent(meta: serde_json::Value) -> (Meta, restore::Intent) {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", meta);
        let rt = restart(t.path());
        let s = rt.session("s_aaaaaaaaaa").unwrap();
        let meta = lock(&s.inner).meta.clone();
        let intent = intent_from_meta(&meta, "claude-code").unwrap();
        (meta, intent)
    }

    #[test]
    fn only_plain_agent_sessions_are_candidates() {
        assert_eq!(
            skip_reason(&intent(json!({})).0, &intent(json!({})).1),
            None
        );
        for (extra, why) in [
            (json!({"kind": "shell"}), "it is a shell"),
            (json!({"manager": true}), "it is a manager session"),
            (json!({"profile": null}), NO_PROFILE),
            (json!({"start_key": "k"}), "it was started by the queue"),
            (json!({"multi": true}), "it runs in a task copy"),
            (json!({"clone_of": "/x"}), "it runs in a task copy"),
        ] {
            let t = tmp();
            plant(t.path(), "s_aaaaaaaaaa", extra);
            let rt = restart(t.path());
            let meta = lock(&rt.session("s_aaaaaaaaaa").unwrap().inner)
                .meta
                .clone();
            let mut i = intent(json!({})).1;
            i.session = meta.id.clone();
            assert_eq!(skip_reason(&meta, &i), Some(why));
        }
        let (meta, mut i) = intent(json!({}));
        i.agent_work = true;
        assert!(skip_reason(&meta, &i).is_some());
        let (meta, mut i) = intent(json!({}));
        i.no_sandbox = true;
        assert!(skip_reason(&meta, &i).is_some());
    }

    #[test]
    fn the_guard_counts_restores_inside_the_window_only() {
        let now = 10 * WINDOW_MS;
        assert!(!guard_blocks(&[], now));
        assert!(!guard_blocks(&[now - 1, now - 2], now));
        assert!(guard_blocks(&[now - 1, now - 2, now - 3], now));
        assert!(!guard_blocks(&[now - WINDOW_MS, now - 2, now - 3], now));
    }

    #[test]
    fn the_setting_is_on_unless_the_config_says_false() {
        let t = tmp();
        assert!(enabled(None));
        assert!(enabled(Some(t.path())));
        let cfg = |body: &str| {
            fs::write(t.path().join("config.toml"), body).unwrap();
            enabled(Some(t.path()))
        };
        assert!(!cfg("[runner]\nauto_restore = false\n"));
        assert!(cfg("[runner]\nauto_restore = true\n"));
        assert!(cfg("[attach]\nworktree = false\n"));
    }

    #[test]
    fn a_successor_is_followed_and_forgotten_after_its_keep_time() {
        let t = tmp();
        remember_successor(t.path(), "s_old", "s_mid", 1000);
        remember_successor(t.path(), "s_mid", "s_new", 2000);
        assert_eq!(successor(t.path(), "s_old", 3000).as_deref(), Some("s_new"));
        assert_eq!(successor(t.path(), "s_new", 3000), None);
        assert_eq!(successor(t.path(), "s_old", 2000 + SUCCESSOR_KEEP_MS), None);
    }

    #[test]
    fn a_stopped_exited_or_shell_session_is_not_a_candidate() {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({"last_state": exited(0)}));
        plant(t.path(), "s_bbbbbbbbbb", json!({"last_state": exited(1)}));
        plant(t.path(), "s_cccccccccc", json!({"kind": "shell"}));
        let rt = restart(t.path());
        let res = pass(&rt, true);
        assert_eq!(outcome(&res, "s_aaaaaaaaaa"), None);
        assert_eq!(outcome(&res, "s_bbbbbbbbbb"), None);
        assert_eq!(outcome(&res, "s_cccccccccc").as_deref(), Some("Handled"));
        assert!(!rt.sdir("s_cccccccccc").join(REC_FILE).exists());
    }

    #[test]
    fn with_the_setting_off_nothing_is_restored_now_or_after_it_is_turned_on() {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({}));
        let rt = restart(t.path());
        let res = pass(&rt, false);
        assert_eq!(
            outcome(&res, "s_aaaaaaaaaa").as_deref(),
            Some("Skipped(\"runner.auto_restore is off\")")
        );
        let rt = restart(t.path());
        let res = pass(&rt, true);
        assert_eq!(outcome(&res, "s_aaaaaaaaaa").as_deref(), Some("Handled"));
        assert!(rt.session("s_aaaaaaaaaa").is_some());
    }

    #[test]
    fn a_session_the_queue_or_a_link_started_is_left_exited() {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({"start_key": "k"}));
        plant(t.path(), "s_bbbbbbbbbb", json!({"multi": true}));
        let rt = restart(t.path());
        let res = pass(&rt, true);
        for id in ["s_aaaaaaaaaa", "s_bbbbbbbbbb"] {
            assert!(outcome(&res, id).unwrap().starts_with("Skipped"), "{res:?}");
            assert!(rt.session(id).unwrap().is_exited());
        }
    }

    #[test]
    fn without_its_run_home_a_sandboxed_session_is_not_restarted_fresh() {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({}));
        let rt = restart(t.path());
        let res = pass(&rt, true);
        assert!(outcome(&res, "s_aaaaaaaaaa")
            .unwrap()
            .contains("run home is gone"));
        assert!(rt.session("s_aaaaaaaaaa").is_some());
    }

    #[test]
    fn a_no_sandbox_session_without_a_recorded_conversation_is_never_guessed() {
        for profile in ["claude-code", "codex", "agy", "opencode"] {
            let t = tmp();
            plant(
                t.path(),
                "s_aaaaaaaaaa",
                json!({"profile": profile, "no_sandbox": true}),
            );
            let rt = restart(t.path());
            let res = pass(&rt, true);
            let got = outcome(&res, "s_aaaaaaaaaa").unwrap();
            assert!(got.starts_with("Skipped"), "{profile}: {got}");
            assert!(
                got.contains("not recorded") || got.contains("not found"),
                "{profile}: {got}"
            );
            assert!(rt.session("s_aaaaaaaaaa").unwrap().is_exited(), "{profile}");
            assert_eq!(rt.all().len(), 1, "{profile}");
        }
    }

    #[test]
    fn an_expired_session_and_a_fourth_restore_in_the_window_are_refused_with_a_note() {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({"created_ms": 1}));
        plant(t.path(), "s_bbbbbbbbbb", json!({}));
        let sdir = t.path().join("run/sessions/s_bbbbbbbbbb");
        let now = now_ms();
        Rec {
            seen: false,
            restores: vec![now - 3, now - 2, now - 1],
        }
        .save(&sdir);
        let rt = restart(t.path());
        let res = pass(&rt, true);
        assert!(outcome(&res, "s_aaaaaaaaaa")
            .unwrap()
            .contains("older than 7 days"));
        assert!(outcome(&res, "s_bbbbbbbbbb")
            .unwrap()
            .contains("restored 3 times in the last 10 minutes"));
        let room = tmgr_ipc::chat::RoomRef::session(rt.chat.machine(), "s_bbbbbbbbbb");
        let hist = rt.chat.history(&room, None, Some(10)).unwrap();
        assert!(
            hist.iter().any(|m| m.body_md.starts_with("Not restored")),
            "{hist:?}"
        );
        assert!(rt.session("s_bbbbbbbbbb").unwrap().is_exited());
        assert!(Rec::load(&sdir).seen);
    }

    #[test]
    fn bypass_and_no_sandbox_sessions_expire_like_any_other() {
        let t = tmp();
        plant(
            t.path(),
            "s_aaaaaaaaaa",
            json!({"created_ms": 1, "no_sandbox": true}),
        );
        plant(
            t.path(),
            "s_bbbbbbbbbb",
            json!({"created_ms": 1, "permission_mode": "bypass"}),
        );
        let rt = restart(t.path());
        let res = pass(&rt, true);
        for id in ["s_aaaaaaaaaa", "s_bbbbbbbbbb"] {
            assert!(
                outcome(&res, id).unwrap().contains("older than 7 days"),
                "{res:?}"
            );
        }
    }

    #[test]
    fn a_spawn_card_or_agent_spawned_session_is_not_a_candidate() {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({"spawn_card": "c1"}));
        plant(
            t.path(),
            "s_bbbbbbbbbb",
            json!({"spawned_by": "s_cccccccccc"}),
        );
        let rt = restart(t.path());
        let res = pass(&rt, true);
        for id in ["s_aaaaaaaaaa", "s_bbbbbbbbbb"] {
            assert!(outcome(&res, id).unwrap().contains("spawn"), "{res:?}");
        }
    }

    #[test]
    fn the_attempt_is_recorded_before_the_resume_is_tried() {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({"no_sandbox": true}));
        let rt = restart(t.path());
        let res = pass(&rt, true);
        assert!(outcome(&res, "s_aaaaaaaaaa")
            .unwrap()
            .starts_with("Skipped"));
        assert_eq!(Rec::load(&rt.sdir("s_aaaaaaaaaa")).restores.len(), 1);
    }

    #[test]
    fn a_session_whose_successor_exists_is_not_restored_twice_and_its_count_carries_over() {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({}));
        plant(
            t.path(),
            "s_bbbbbbbbbb",
            json!({"resumed_from": "s_aaaaaaaaaa"}),
        );
        let now = now_ms();
        Rec {
            seen: false,
            restores: vec![now - 3, now - 2, now - 1],
        }
        .save(&t.path().join("run/sessions/s_aaaaaaaaaa"));
        let rt = restart(t.path());
        let res = pass(&rt, true);
        assert!(outcome(&res, "s_aaaaaaaaaa")
            .unwrap()
            .contains("already restored"));
        assert!(outcome(&res, "s_bbbbbbbbbb")
            .unwrap()
            .contains("restored 3 times"));
    }

    #[test]
    fn a_session_that_may_still_run_is_handled_once_and_not_retried_later() {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({}));
        let probe = restart(t.path());
        let meta = lock(&probe.session("s_aaaaaaaaaa").unwrap().inner)
            .meta
            .clone();
        let mut i = intent_from_meta(&meta, "claude-code").unwrap();
        i.pids = vec![std::process::id()];
        i.boot = restore::boot_marker();
        restore::save_relaunch(&probe.sdir("s_aaaaaaaaaa"), &i, None).unwrap();
        let rt = restart(t.path());
        let res = pass(&rt, true);
        assert!(
            outcome(&res, "s_aaaaaaaaaa")
                .unwrap()
                .starts_with("Skipped(\"it may still be running"),
            "{res:?}"
        );
        assert!(Rec::load(&rt.sdir("s_aaaaaaaaaa")).seen);
    }

    #[test]
    fn an_unreadable_or_non_boolean_setting_counts_as_off() {
        let t = tmp();
        let cfg = |body: &str| {
            fs::write(t.path().join("config.toml"), body).unwrap();
            enabled(Some(t.path()))
        };
        assert!(!cfg("not toml ["));
        assert!(!cfg("[runner]\nauto_restore = \"no\"\n"));
        assert!(!cfg("runner = 3\n"));
        assert!(cfg("[runner]\n"));
    }

    #[test]
    fn a_launch_record_that_disagrees_about_bypass_is_not_restored() {
        let (meta, mut i) = intent(json!({}));
        i.bypass = true;
        assert!(skip_reason(&meta, &i).is_some());
        let (meta, i) = intent(json!({"permission_mode": "bypass"}));
        let mut i = i;
        i.bypass = false;
        assert!(skip_reason(&meta, &i).is_some());
    }

    #[test]
    fn a_stop_signal_leaves_a_marker_and_a_stopped_session_is_not_restored() {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({}));
        plant(t.path(), "s_bbbbbbbbbb", json!({}));
        let rt = restart(t.path());
        let s = rt.session("s_aaaaaaaaaa").unwrap();
        rt.signal_session(&s, libc::SIGTERM, None);
        assert!(rt.sdir("s_aaaaaaaaaa").join(STOPPED_FILE).exists());
        let res = pass(&rt, true);
        assert!(outcome(&res, "s_aaaaaaaaaa").unwrap().contains("stopped"));
        assert!(!outcome(&res, "s_bbbbbbbbbb").unwrap().contains("stopped"));
    }

    #[test]
    fn a_session_killed_by_a_signal_stays_in_the_heartbeat_unless_stopped() {
        let t = tmp();
        let sig = |code| json!({"last_state": {"kind": "exited", "since_ms": now_ms(), "exit_code": code}});
        plant(t.path(), "s_aaaaaaaaaa", sig(143));
        plant(t.path(), "s_bbbbbbbbbb", sig(143));
        plant(t.path(), "s_cccccccccc", sig(1));
        plant(t.path(), "s_dddddddddd", sig(0));
        plant(
            t.path(),
            "s_eeeeeeeeee",
            json!({"last_state": {"kind": "exited", "since_ms": 1, "exit_code": 143}}),
        );
        let rt = restart(t.path());
        mark_stopped(&rt.sdir("s_bbbbbbbbbb"));
        rt.beat(&mut None);
        assert_eq!(
            read_beat(&rt.cfg.dir),
            Some(Beat {
                alive: vec!["s_aaaaaaaaaa".into()]
            })
        );
    }

    #[test]
    fn every_signal_leaves_a_stop_marker() {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({}));
        let rt = restart(t.path());
        let s = rt.session("s_aaaaaaaaaa").unwrap();
        rt.signal_session(&s, libc::SIGINT, None);
        assert!(rt.sdir("s_aaaaaaaaaa").join(STOPPED_FILE).exists());
    }

    #[test]
    fn a_halted_session_is_not_kept_in_the_heartbeat() {
        let t = tmp();
        let sig = json!({"last_state": exited(143)});
        plant(t.path(), "s_aaaaaaaaaa", sig);
        let rt = restart(t.path());
        rt.session("s_aaaaaaaaaa")
            .unwrap()
            .halted
            .store(true, Ordering::SeqCst);
        assert!(!rt.signal_exit_kept(&rt.session("s_aaaaaaaaaa").unwrap(), now_ms()));
    }

    #[test]
    fn a_live_halted_session_is_left_out_of_the_heartbeat() {
        assert!(in_beat(false, false, false));
        assert!(!in_beat(false, true, false));
        assert!(!in_beat(true, false, false));
        assert!(in_beat(true, false, true));
    }

    #[test]
    fn only_a_term_or_hup_death_is_a_shutdown_signal() {
        let st = |c: i32| State {
            kind: StateKind::Exited,
            since_ms: 1,
            detail: None,
            exit_code: Some(c),
        };
        assert!(died_by_signal(&st(143), Some(libc::SIGTERM)));
        assert!(died_by_signal(&st(129), Some(libc::SIGHUP)));
        assert!(died_by_signal(&st(143), None));
        assert!(!died_by_signal(&st(137), Some(libc::SIGKILL)));
        assert!(!died_by_signal(&st(130), Some(libc::SIGINT)));
        assert!(!died_by_signal(&st(137), None));
        assert!(!died_by_signal(&st(130), None));
        assert!(!died_by_signal(&st(143), Some(libc::SIGKILL)));
    }

    #[test]
    fn a_session_killed_by_a_signal_is_a_restore_candidate_only_if_it_was_in_the_heartbeat() {
        let t = tmp();
        let sig = json!({"last_state": exited(143)});
        plant(t.path(), "s_aaaaaaaaaa", sig.clone());
        plant(t.path(), "s_bbbbbbbbbb", sig);
        let rt = restart(t.path());
        let beat = Beat {
            alive: vec!["s_aaaaaaaaaa".into()],
        };
        let res = rt.auto_restore_pass(true, Some(&beat));
        assert!(outcome(&res, "s_aaaaaaaaaa").is_some());
        assert_eq!(outcome(&res, "s_bbbbbbbbbb"), None);
    }

    #[test]
    fn only_sessions_alive_at_the_last_heartbeat_qualify() {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({}));
        plant(t.path(), "s_bbbbbbbbbb", json!({}));
        let rt = restart(t.path());
        let beat = Beat {
            alive: vec!["s_aaaaaaaaaa".into()],
        };
        let res = rt.auto_restore_pass(true, Some(&beat));
        assert!(!outcome(&res, "s_aaaaaaaaaa")
            .unwrap()
            .contains("not running when"));
        assert!(outcome(&res, "s_bbbbbbbbbb")
            .unwrap()
            .contains("not running when the runner went down"));
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({}));
        let rt = restart(t.path());
        let res = rt.auto_restore_pass(true, None);
        assert!(outcome(&res, "s_aaaaaaaaaa")
            .unwrap()
            .contains("no record of what ran"));
    }

    #[test]
    fn the_heartbeat_lists_live_sessions_and_is_rewritten_only_on_change() {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({}));
        let rt = restart(t.path());
        let mut last = None;
        rt.beat(&mut last);
        assert_eq!(read_beat(&rt.cfg.dir), Some(Beat { alive: vec![] }));
        fs::remove_file(rt.cfg.dir.join(BEAT_FILE)).unwrap();
        rt.beat(&mut last);
        assert_eq!(read_beat(&rt.cfg.dir), None);
    }

    #[test]
    fn a_message_for_a_replaced_session_follows_its_successor() {
        let t = tmp();
        plant(t.path(), "s_bbbbbbbbbb", json!({}));
        let rt = restart(t.path());
        let old = tmgr_ipc::chat::RoomRef::session(rt.chat.machine(), "s_aaaaaaaaaa");
        remember_successor(&rt.cfg.dir, "s_aaaaaaaaaa", "s_bbbbbbbbbb", now_ms());
        let live = rt.live_room(&old);
        assert_eq!(live.session.as_deref(), Some("s_bbbbbbbbbb"));
        let gone = tmgr_ipc::chat::RoomRef::session(rt.chat.machine(), "s_cccccccccc");
        assert_eq!(rt.live_room(&gone).session.as_deref(), Some("s_cccccccccc"));
    }

    #[test]
    fn a_resume_of_a_replaced_session_points_to_its_successor() {
        let t = tmp();
        plant(t.path(), "s_bbbbbbbbbb", json!({}));
        let rt = restart(t.path());
        remember_successor(&rt.cfg.dir, "s_aaaaaaaaaa", "s_bbbbbbbbbb", now_ms());
        let e = rt.no_such_session("s_aaaaaaaaaa");
        assert!(e.msg.contains("restored as s_bbbbbbbbbb"), "{}", e.msg);
        assert!(e.msg.contains("tmgr attach s_bbbbbbbbbb"));
        assert_eq!(rt.no_such_session("s_cccccccccc").msg, "no such session");
    }
}
