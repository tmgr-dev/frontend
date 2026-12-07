use super::*;

pub(super) const MAX_RESTORES: usize = 3;
pub(super) const WINDOW_MS: u64 = 10 * 60 * 1000;
pub(super) const NOTE: &str = "Restored after runner restart.";
const REC_FILE: &str = "autorestore.json";
const SUCCESSORS_FILE: &str = "restored.json";
const SUCCESSOR_KEEP_MS: u64 = 6 * 3600 * 1000;
const MAX_SUCCESSORS: usize = 256;
const MAX_HOPS: usize = 4;

const NO_PROFILE: &str = "it has no agent profile, so there is no conversation to resume";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Handled,
    Skipped(String),
    Later(String),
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

pub(super) fn enabled(config_dir: Option<&Path>) -> bool {
    config_dir
        .and_then(|d| fs::read_to_string(d.join("config.toml")).ok())
        .and_then(|t| t.parse::<toml::Table>().ok())
        .and_then(|t| t.get("runner")?.get("auto_restore")?.as_bool())
        .unwrap_or(true)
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
    } else if meta.no_sandbox != intent.no_sandbox {
        Some("its launch record disagrees with the session about the sandbox")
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

    pub(super) fn auto_restore_all(self: &Arc<Self>) {
        let on = enabled(crate::artifact_hint::config_dir().as_deref());
        self.auto_restore_pass(on);
    }

    pub(super) fn auto_restore_pass(self: &Arc<Self>, on: bool) -> Vec<(String, Outcome)> {
        let mut found: Vec<Arc<Session>> = self
            .all()
            .into_iter()
            .filter(|s| is_interrupted(&s.state()) && !s.revoking.load(Ordering::SeqCst))
            .collect();
        found.sort_by_key(|s| lock(&s.inner).meta.created_ms);
        found
            .iter()
            .map(|s| (s.id.clone(), self.auto_restore_one(s, on)))
            .collect()
    }

    fn auto_restore_one(self: &Arc<Self>, s: &Arc<Session>, on: bool) -> Outcome {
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
        let intent = match self.load_launch(&meta, &profile) {
            Ok((intent, _)) => intent,
            Err(e) => return skip(&mut rec, e.msg),
        };
        if let Some(why) = skip_reason(&meta, &intent) {
            return skip(&mut rec, why.into());
        }
        let now = now_ms();
        match restore::status(&intent, now, false) {
            restore::Status::Running | restore::Status::Restoring => {
                let why = "it may still be running".to_string();
                log(&format!(
                    "session {old} not restored after runner restart yet: {why}"
                ));
                return Outcome::Later(why);
            }
            restore::Status::Expired => return skip(&mut rec, "it is older than 7 days".into()),
            _ => {}
        }
        if guard_blocks(&rec.restores, now) {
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
        let params = ResumeParams {
            id: old.to_string(),
            cols: meta.cols,
            rows: meta.rows,
            permission_mode: intent.bypass.then(|| "bypass".to_string()),
            no_sandbox: intent.no_sandbox.then(Default::default),
            agent_session_id: None,
        };
        match self.resume_session_noted(&params, Some(NOTE)) {
            Ok(run) => {
                let new = run.session.id.clone();
                rec.restores.push(now);
                rec.restores.retain(|t| now.saturating_sub(*t) < WINDOW_MS);
                Rec {
                    seen: false,
                    restores: rec.restores,
                }
                .save(&self.sdir(&new));
                remember_successor(&self.cfg.dir, old, &new, now);
                self.note_room(&new, NOTE);
                log(&format!(
                    "session {old} restored as {new} after runner restart ({})",
                    run.via.as_deref().unwrap_or("fresh")
                ));
                Outcome::Restored(new)
            }
            Err(e) if e.code == ErrorCode::Busy => {
                log(&format!(
                    "session {old} not restored after runner restart yet: {}",
                    e.msg
                ));
                Outcome::Later(e.msg)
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
        assert!(cfg("not toml ["));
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
        plant(t.path(), "s_bbbbbbbbbb", json!({"last_state": exited(143)}));
        plant(t.path(), "s_cccccccccc", json!({"kind": "shell"}));
        let rt = restart(t.path());
        let res = rt.auto_restore_pass(true);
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
        let res = rt.auto_restore_pass(false);
        assert_eq!(
            outcome(&res, "s_aaaaaaaaaa").as_deref(),
            Some("Skipped(\"runner.auto_restore is off\")")
        );
        let rt = restart(t.path());
        let res = rt.auto_restore_pass(true);
        assert_eq!(outcome(&res, "s_aaaaaaaaaa").as_deref(), Some("Handled"));
        assert!(rt.session("s_aaaaaaaaaa").is_some());
    }

    #[test]
    fn a_session_the_queue_or_a_link_started_is_left_exited() {
        let t = tmp();
        plant(t.path(), "s_aaaaaaaaaa", json!({"start_key": "k"}));
        plant(t.path(), "s_bbbbbbbbbb", json!({"multi": true}));
        let rt = restart(t.path());
        let res = rt.auto_restore_pass(true);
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
        let res = rt.auto_restore_pass(true);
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
            let res = rt.auto_restore_pass(true);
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
        let res = rt.auto_restore_pass(true);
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
}
