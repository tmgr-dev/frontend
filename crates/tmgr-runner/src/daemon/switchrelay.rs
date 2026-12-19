use super::*;
use crate::mgr_rpc::files::write_private_atomic;
use crate::switch::{self as sw, Target};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use tmgr_chat_relay::engine::SwitchOkSink;
use tmgr_spawn_auth::{
    sha256_hex, switch_signed_string, verify_switch, verify_switch_replay, PermitSenderKind,
    SignedSwitch,
};

const LEDGER_NAME: &str = "switch-requests.json";
const LEDGER_MAX_BYTES: u64 = 256 * 1024;
const LEDGER_HEADROOM_BYTES: u64 = 2048;
const LEDGER_MAX: usize = 512;
const LEDGER_RETENTION_MS: u64 = 7 * 24 * 60 * 60 * 1000;
const LEDGER_MIN_REPLAY_PROTECT_MS: u64 = 10 * 60 * 1000;
const INBOX_MAX: usize = 32;

#[derive(Clone)]
struct Item {
    device: String,
    fp: String,
    signed: SignedSwitch,
}

pub(super) struct SwitchOkInbox {
    tx: SyncSender<Item>,
}

impl SwitchOkSink for SwitchOkInbox {
    fn deliver_switchok(&self, from_device: &str, from_fp: &str, signed: &SignedSwitch) {
        let _ = self.tx.try_send(Item {
            device: from_device.to_owned(),
            fp: from_fp.to_owned(),
            signed: signed.clone(),
        });
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    digest: String,
    #[serde(default)]
    nonce: String,
    created_ms: u64,
    result: Option<Value>,
}

fn load_ledger(dir: &Path) -> Result<BTreeMap<String, Entry>, String> {
    let path = dir.join(LEDGER_NAME);
    let f = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(format!("switch ledger unavailable: {e}")),
    };
    if f.metadata().map_err(|e| e.to_string())?.len() > LEDGER_MAX_BYTES {
        return Err("switch ledger is too large".into());
    }
    let mut raw = String::new();
    f.take(LEDGER_MAX_BYTES + 1)
        .read_to_string(&mut raw)
        .map_err(|e| e.to_string())?;
    if raw.len() as u64 > LEDGER_MAX_BYTES {
        return Err("switch ledger is too large".into());
    }
    serde_json::from_str(&raw).map_err(|_| "switch ledger is unreadable".into())
}

fn save_ledger(dir: &Path, ledger: &BTreeMap<String, Entry>) -> Result<(), String> {
    let raw = serde_json::to_vec(ledger).map_err(|e| e.to_string())?;
    if raw.len() as u64 > LEDGER_MAX_BYTES {
        return Err("switch ledger is too large".into());
    }
    write_private_atomic(dir, LEDGER_NAME, &raw).map_err(|e| e.to_string())
}

fn ledger_needs_space(ledger: &BTreeMap<String, Entry>) -> bool {
    ledger.len() >= LEDGER_MAX
        || serde_json::to_vec(ledger).map_or(true, |raw| {
            raw.len() as u64 + LEDGER_HEADROOM_BYTES > LEDGER_MAX_BYTES
        })
}

fn prune_ledger(ledger: &mut BTreeMap<String, Entry>, now: u64) {
    ledger.retain(|_, e| now.abs_diff(e.created_ms) < LEDGER_RETENTION_MS);
    while ledger_needs_space(ledger) {
        let oldest = ledger
            .iter()
            .filter(|(_, e)| now.saturating_sub(e.created_ms) >= LEDGER_MIN_REPLAY_PROTECT_MS)
            .min_by_key(|(_, e)| e.created_ms)
            .map(|(k, _)| k.clone());
        let Some(key) = oldest else {
            break;
        };
        ledger.remove(&key);
    }
}

fn result(
    s: &SignedSwitch,
    state: &str,
    new_session: Option<&str>,
    packet_id: Option<&str>,
    reason: Option<&str>,
) -> Value {
    let reason = reason.map(|r| super::permitrelay::clean(r, 256));
    json!({
        "v": 1,
        "request_id": s.request_id,
        "session": s.session,
        "state": state,
        "new_session": new_session,
        "packet_id": packet_id,
        "reason": reason,
    })
}

impl Runner {
    pub(super) fn switch_source_model(&self, old: &SessionInfo) -> String {
        self.chat
            .rooms(std::slice::from_ref(old), None)
            .into_iter()
            .find(|room| room.room.session.as_deref() == Some(old.id.as_str()))
            .and_then(|room| room.model)
            .unwrap_or_else(|| "default".into())
    }

    pub(super) fn switch_capabilities(
        &self,
    ) -> (
        BTreeMap<String, Vec<String>>,
        std::collections::BTreeSet<String>,
    ) {
        let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
        let mut models = BTreeMap::new();
        let path = std::env::var_os("PATH").unwrap_or_default();
        for profile_id in [
            "claude-code",
            "codex",
            "opencode",
            "agy",
            "cursor-agent",
            "aider",
        ] {
            let Some(prof) = set
                .get(profile_id)
                .filter(|p| p.source == profile::Source::Builtin)
            else {
                continue;
            };
            let Ok(argv) = prof.argv(None) else { continue };
            if argv
                .first()
                .is_some_and(|command| resolve_exe(command, &path, None).is_ok())
            {
                models.insert(profile_id.to_owned(), vec!["default".to_owned()]);
            }
        }
        let switchable = self
            .all()
            .into_iter()
            .filter_map(|session| {
                let s = session.info();
                let profile = s.profile.as_deref()?;
                let eligible = !session.is_exited()
                    && !s.manager
                    && Target::of_profile(Some(profile)).is_some()
                    && sw::refusal(&s).is_none()
                    && models
                        .keys()
                        .any(|target| target != profile || argv_model(&s.argv).is_some());
                eligible.then_some(s.id)
            })
            .collect();
        (models, switchable)
    }

    pub(super) fn start_switchok_intake(self: &Arc<Self>) -> Arc<SwitchOkInbox> {
        let (tx, rx) = mpsc::sync_channel::<Item>(INBOX_MAX);
        let rt = self.clone();
        let _ = thread::Builder::new()
            .name("switchok-intake".into())
            .spawn(move || {
                while !rt.stop.load(Ordering::SeqCst) {
                    match rx.recv_timeout(Duration::from_secs(1)) {
                        Ok(item) => rt.process_switchok(&item, now_ms()),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        Arc::new(SwitchOkInbox { tx })
    }

    fn process_switchok(self: &Arc<Self>, item: &Item, now: u64) {
        let Some((auth, ids)) = self.permit_ids() else {
            return;
        };
        if ids.runner_id != self.chat.machine()
            || self.chat.relay_device().as_ref().map(|(_, fp)| fp.as_str())
                != Some(ids.runner_fp.as_str())
        {
            return;
        }
        let sender_kind = auth.permit_sender_kind(&item.device, &item.fp);
        if !matches!(
            sender_kind,
            Some(PermitSenderKind::Mobile | PermitSenderKind::Desktop)
        ) {
            return;
        }
        let Some(key) = auth.pinned_key(&item.fp).ok().flatten() else {
            return;
        };
        let signed = &item.signed;
        let check = |replay| {
            let args = (
                &auth.trust_view(),
                item.device.as_str(),
                item.fp.as_str(),
                true,
                ids.runner_id.as_str(),
                ids.runner_fp.as_str(),
                now,
            );
            if replay {
                verify_switch_replay(
                    signed, &key, args.0, args.1, args.2, args.3, args.4, args.5, args.6,
                )
            } else {
                verify_switch(
                    signed, &key, args.0, args.1, args.2, args.3, args.4, args.5, args.6,
                )
            }
        };
        let _lock = lock(&self.switch_relay);
        let mut ledger = match load_ledger(&self.cfg.dir) {
            Ok(v) => v,
            Err(e) => {
                log(&format!("switch relay: {e}"));
                return;
            }
        };
        let digest = sha256_hex(switch_signed_string(signed).as_bytes());
        if let Some(entry) = ledger.get(&signed.request_id) {
            if entry.digest != digest || check(true).is_err() {
                return;
            }
            let reply = entry
                .result
                .clone()
                .unwrap_or_else(|| result(signed, "unknown", None, None, None));
            let _ = self.chat.send_switch_result(&item.device, &item.fp, &reply);
            return;
        }
        if check(false).is_err() {
            return;
        }
        if ledger.values().any(|entry| entry.nonce == signed.nonce) {
            return;
        }
        prune_ledger(&mut ledger, now);
        if ledger_needs_space(&ledger) {
            return;
        }
        ledger.insert(
            signed.request_id.clone(),
            Entry {
                digest,
                nonce: signed.nonce.clone(),
                created_ms: now,
                result: None,
            },
        );
        if let Err(e) = save_ledger(&self.cfg.dir, &ledger) {
            log(&format!("switch relay: cannot persist request: {e}"));
            return;
        }
        let actor = remote_actor(sender_kind, &item.device);
        let reply = self.execute_signed_switch_as(signed, &actor);
        if reply.get("state").and_then(Value::as_str) == Some("ok") {
            self.chat.wake_rooms_sync();
        }
        if let Some(entry) = ledger.get_mut(&signed.request_id) {
            entry.result = Some(reply.clone());
        }
        let reply = match save_ledger(&self.cfg.dir, &ledger) {
            Ok(()) => reply,
            Err(e) => {
                log(&format!(
                    "switch relay: result remains unknown after persistence failure: {e}"
                ));
                result(signed, "unknown", None, None, None)
            }
        };
        if let Err(e) = self.chat.send_switch_result(&item.device, &item.fp, &reply) {
            log(&format!("switch relay: result delivery failed: {e}"));
        }
    }

    #[cfg(test)]
    pub(super) fn execute_signed_switch(self: &Arc<Self>, signed: &SignedSwitch) -> Value {
        self.execute_signed_switch_as(signed, "remote")
    }

    fn execute_signed_switch_as(self: &Arc<Self>, signed: &SignedSwitch, actor: &str) -> Value {
        let Some(session) = self.session(&signed.session) else {
            return result(
                signed,
                "refused",
                None,
                None,
                Some("source session is unavailable"),
            );
        };
        if session.is_exited() {
            return result(
                signed,
                "refused",
                None,
                None,
                Some("source session is unavailable"),
            );
        }
        let old = session.info();
        let current_model = self.switch_source_model(&old);
        if old.profile.as_deref() != Some(signed.from_profile.as_str())
            || current_model != signed.from_model
        {
            return result(
                signed,
                "refused",
                None,
                None,
                Some("source session changed; refresh the room"),
            );
        }
        let Some(target) = Target::of_profile(Some(&signed.to_profile)) else {
            return result(
                signed,
                "refused",
                None,
                None,
                Some("target agent is unavailable"),
            );
        };
        let (catalog, _) = self.switch_capabilities();
        let Some(allowed_models) = catalog.get(&signed.to_profile) else {
            return result(
                signed,
                "refused",
                None,
                None,
                Some("target agent is unavailable"),
            );
        };
        if !allowed_models.iter().any(|m| m == &signed.to_model) {
            return result(
                signed,
                "refused",
                None,
                None,
                Some("target model is unavailable"),
            );
        }
        match self.switch_session_bound(
            &signed.session,
            target,
            switch::SwitchOpts {
                keep_bypass: signed.keep_bypass,
                manual: true,
                allow_automation_blocked: true,
                model: Some(signed.to_model.clone()),
            },
            Some((&signed.from_profile, &signed.from_model)),
        ) {
            Ok(out) => {
                log(&format!(
                    "session {} switched to {} ({}) {}",
                    signed.session,
                    out.new_session.id,
                    signed.to_profile,
                    format_audit(actor, "switch-agent")
                ));
                if !switch::successor_matches_model(&out.new_session, &signed.to_model) {
                    result(
                        signed,
                        "unknown",
                        Some(&out.new_session.id),
                        Some(&out.packet_id),
                        Some("successor started, but its selected model could not be confirmed"),
                    )
                } else {
                    result(
                        signed,
                        "ok",
                        Some(&out.new_session.id),
                        Some(&out.packet_id),
                        None,
                    )
                }
            }
            Err(e) => result(signed, "refused", None, None, Some(&e.msg)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ledger_survives_reopen_and_refuses_a_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let mut ledger = BTreeMap::new();
        ledger.insert(
            "a".repeat(32),
            Entry {
                digest: "b".repeat(64),
                nonce: "c".repeat(32),
                created_ms: 123,
                result: Some(json!({"state":"ok","new_session":"s_abcdefghij"})),
            },
        );
        save_ledger(dir.path(), &ledger).unwrap();
        let loaded = load_ledger(dir.path()).unwrap();
        assert_eq!(
            loaded[&"a".repeat(32)].result,
            ledger[&"a".repeat(32)].result
        );
        let other = tempfile::tempdir().unwrap();
        std::fs::rename(dir.path().join(LEDGER_NAME), other.path().join(LEDGER_NAME)).unwrap();
        std::os::unix::fs::symlink(other.path().join(LEDGER_NAME), dir.path().join(LEDGER_NAME))
            .unwrap();
        assert!(load_ledger(dir.path()).is_err());
    }

    #[test]
    fn ledger_prunes_aged_entries_when_approaching_byte_limit_below_entry_cap() {
        let dir = tempfile::tempdir().unwrap();
        let now = 20_000_000_000u64;
        let reason = "x".repeat(256);
        let mut ledger = BTreeMap::new();
        for i in 0..495usize {
            let id = format!("{i:032x}");
            let created_ms = if i < 485 {
                now - LEDGER_MIN_REPLAY_PROTECT_MS - (485 - i as u64) * 1000
            } else {
                now - 10_000
            };
            ledger.insert(
                id,
                Entry {
                    digest: "b".repeat(64),
                    nonce: format!("{i:032x}"),
                    created_ms,
                    result: Some(json!({
                        "v": 1,
                        "request_id": format!("{i:032x}"),
                        "session": "s_abcdefghij",
                        "state": "refused",
                        "new_session": null,
                        "packet_id": null,
                        "reason": reason,
                    })),
                },
            );
        }
        assert!(ledger.len() < LEDGER_MAX);
        assert!(ledger_needs_space(&ledger));
        prune_ledger(&mut ledger, now);
        assert!(!ledger_needs_space(&ledger));
        for i in 485..495usize {
            assert!(ledger.contains_key(&format!("{i:032x}")));
        }
        save_ledger(dir.path(), &ledger).unwrap();
    }
}
