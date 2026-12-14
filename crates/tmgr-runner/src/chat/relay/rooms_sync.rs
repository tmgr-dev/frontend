use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use serde_json::Value;
use tmgr_chat_relay::engine::{ChatSink, KeyStore, RelayEngine, Transport};
use tmgr_chat_relay::rooms::{
    valid_agent, valid_limit_hit, valid_room_model, valid_switch_model, valid_switch_source_model,
    Role, RoomEntry, RoomsIndex, MAX_ROOMS, ROOMS_V,
};
use tmgr_chat_relay::wire::random_msg_id;
use tmgr_ipc::chat::{AuthorKind, ChatMessage, RoomInfo, RoomRef};

use crate::mgr_rpc::files::write_private_atomic;

const OWNER_IDLE_MS: u64 = 3 * 60 * 1000;
pub const BACKFILL_PER_ROOM: u32 = 20;
pub const BACKFILL_CAP_BYTES: usize = 200 * 1024;
const BACKFILLED_FILE: &str = "rooms-backfilled.json";
const MAX_BACKFILLED_BYTES: u64 = 64 * 1024;
const MAX_LABEL: usize = 64;
const MAX_TITLE_BYTES: usize = 256;
const FALLBACK_LABEL: &str = "This machine";
/// Keep complete serialized `RoomsIndex` safely below `tmgr_chat_relay`'s 256 KiB `ROOMS_MAX_BYTES`.
const MAX_ROOMS_INDEX_JSON_BYTES: usize = 240 * 1024;

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

pub struct Snapshot {
    pub machine: String,
    pub label: String,
    pub top: bool,
    pub followers: Vec<String>,
    pub rooms: Vec<RoomInfo>,
    pub switch_models: BTreeMap<String, Vec<String>>,
    pub switchable: BTreeSet<String>,
}

pub trait OwnerSink {
    fn owners(&self) -> Result<Vec<String>, String>;
    fn send_index(&self, id: &str, payload: &Value, only: Option<&[String]>) -> Result<(), String>;
    fn send_chat(&self, msg: &ChatMessage, only: &[String]) -> Result<(), String>;
}

impl<T: Transport, K: KeyStore, S: ChatSink> OwnerSink for RelayEngine<T, K, S> {
    fn owners(&self) -> Result<Vec<String>, String> {
        self.active_owner_device_ids(OWNER_IDLE_MS)
    }

    fn send_index(&self, id: &str, payload: &Value, only: Option<&[String]>) -> Result<(), String> {
        self.send_sealed_to_owners("rooms", id, payload, only)
    }

    fn send_chat(&self, msg: &ChatMessage, only: &[String]) -> Result<(), String> {
        self.send_chat_to_owners(msg, only)
    }
}

pub fn clean_label(raw: &str) -> String {
    let name = raw.trim().strip_suffix(".local").unwrap_or(raw.trim());
    let cleaned: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_LABEL)
        .collect();
    let cleaned = cleaned.trim().to_owned();
    if cleaned.is_empty() {
        FALLBACK_LABEL.to_owned()
    } else {
        cleaned
    }
}

pub fn host_label() -> String {
    let mut buf = [0u8; 256];
    let ok = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) } == 0;
    if !ok {
        return FALLBACK_LABEL.to_owned();
    }
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    clean_label(&String::from_utf8_lossy(&buf[..end]))
}

pub fn build_index(s: &Snapshot) -> RoomsIndex {
    let rooms = s
        .rooms
        .iter()
        .take(MAX_ROOMS)
        .map(|r| {
            let switch_available = r
                .room
                .session
                .as_ref()
                .is_some_and(|id| s.switchable.contains(id))
                && matches!(
                    r.agent.as_deref(),
                    Some("claude-code" | "codex" | "opencode" | "agy")
                )
                && r.model.as_deref().is_none_or(valid_switch_source_model);
            RoomEntry {
                room: r.room.clone(),
                title: truncate_utf8_bytes(&r.title, MAX_TITLE_BYTES),
                state: r.state.clone(),
                context_pct: r.context_pct,
                last_ts: r.last.as_ref().map(|m| m.ts_ms),
                mention_ok: r.mention.as_ref().is_some_and(|m| m.ok),
                agent: r.agent.clone().filter(|a| valid_agent(a)),
                context_tokens: r.context_tokens,
                model: r
                    .model
                    .clone()
                    .filter(|m| valid_room_model(m))
                    .or_else(|| switch_available.then(|| "default".into())),
                effort: r.effort.clone().filter(|e| {
                    matches!(
                        e.as_str(),
                        "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra"
                    )
                }),
                effort_options: r.effort_options.clone().filter(|levels| {
                    levels.len() <= 8
                        && levels.iter().all(|e| {
                            matches!(
                                e.as_str(),
                                "none"
                                    | "minimal"
                                    | "low"
                                    | "medium"
                                    | "high"
                                    | "xhigh"
                                    | "max"
                                    | "ultra"
                            )
                        })
                }),
                switch_available,
                terminal_draft: r.terminal_draft.clone().filter(|d| d.validate().is_ok()),
                questions: r
                    .questions
                    .iter()
                    .filter(|q| q.validate().is_ok())
                    .take(tmgr_ipc::chat::limits::MAX_OPEN_QUESTIONS)
                    .cloned()
                    .collect(),
                artifact_count: r.artifact_count,
                active_dialog: r.active_dialog.clone().filter(|d| d.validate().is_ok()),
                capture_blocked: r.capture_blocked,
                limit_hit: r.limit_hit.clone().filter(valid_limit_hit),
                switch_bypass: r.switch_bypass,
                no_sandbox: r.no_sandbox,
                bypass: r.bypass,
                manager_running: r.manager_running,
                handoff_from: r.handoff_from.clone().filter(|p| {
                    tmgr_ipc::chat::valid_token(p) && r.room.session.as_deref() != Some(p.as_str())
                }),
            }
        })
        .collect();
    let mut index = RoomsIndex {
        v: ROOMS_V,
        machine: s.machine.clone(),
        machine_label: s.label.clone(),
        role: if s.top { Role::Top } else { Role::Sub },
        followers: s.top.then(|| s.followers.clone()),
        rooms,
        activity: true,
        blob: true,
        terminal_input: true,
        artifacts: true,
        session_ctrl: true,
        session_rename: true,
        session_interrupt: true,
        session_lifecycle: true,
        folders: true,
        can_pty: true,
        manager_pty: true,
        switch_models: s
            .switch_models
            .iter()
            .filter(|(profile, _)| {
                matches!(
                    profile.as_str(),
                    "claude-code" | "codex" | "opencode" | "agy"
                )
            })
            .filter_map(|(profile, models)| {
                let valid: Vec<String> = models
                    .iter()
                    .filter(|m| valid_switch_model(m))
                    .cloned()
                    .collect();
                (!valid.is_empty()).then(|| (profile.clone(), valid))
            })
            .collect(),
    };
    if serde_json::to_vec(&index).is_ok_and(|v| v.len() > MAX_ROOMS_INDEX_JSON_BYTES) {
        let mut order: Vec<(u64, usize)> = index
            .rooms
            .iter()
            .enumerate()
            .map(|(i, r)| (r.last_ts.unwrap_or(0), i))
            .collect();
        order.sort_by_key(|(ts, i)| (*ts, *i));

        // 1. Shed active_dialog from least-recent rooms first.
        for &(_, idx) in &order {
            if index.rooms[idx].active_dialog.take().is_some()
                && serde_json::to_vec(&index).is_ok_and(|v| v.len() <= MAX_ROOMS_INDEX_JSON_BYTES)
            {
                return index;
            }
        }
        // 2. Shed terminal_draft from least-recent rooms if still over budget.
        for &(_, idx) in &order {
            if index.rooms[idx].terminal_draft.take().is_some()
                && serde_json::to_vec(&index).is_ok_and(|v| v.len() <= MAX_ROOMS_INDEX_JSON_BYTES)
            {
                return index;
            }
        }
        // 3. Shed questions from least-recent rooms if still over budget.
        for &(_, idx) in &order {
            if !index.rooms[idx].questions.is_empty() {
                index.rooms[idx].questions.clear();
                if serde_json::to_vec(&index).is_ok_and(|v| v.len() <= MAX_ROOMS_INDEX_JSON_BYTES) {
                    return index;
                }
            }
        }
        // 4. Final guarantee: drop least-recent non-manager rooms until serialized index fits.
        while serde_json::to_vec(&index).is_ok_and(|v| v.len() > MAX_ROOMS_INDEX_JSON_BYTES) {
            let drop_pos = index
                .rooms
                .iter()
                .enumerate()
                .filter(|(_, r)| r.room.kind == tmgr_ipc::chat::RoomKind::Session)
                .min_by_key(|(i, r)| (r.last_ts.unwrap_or(0), *i))
                .map(|(i, _)| i);
            let Some(pos) = drop_pos else { break };
            index.rooms.remove(pos);
        }
    }
    index
}

pub fn new_devices(owners: &[String], done: &BTreeSet<String>) -> Vec<String> {
    owners
        .iter()
        .filter(|d| !done.contains(*d))
        .cloned()
        .collect()
}

fn relayable(m: &ChatMessage) -> bool {
    m.author.device.is_none() && m.author.kind != AuthorKind::Owner
}

fn size_of(m: &ChatMessage) -> usize {
    serde_json::to_vec(m).map_or(usize::MAX, |v| v.len())
}

fn eligible_recent(
    room: &RoomRef,
    history: &dyn Fn(&RoomRef, u32) -> Vec<ChatMessage>,
) -> Vec<ChatMessage> {
    let mut limit = BACKFILL_PER_ROOM;
    loop {
        let got = history(room, limit);
        let exhausted = got.len() < limit as usize;
        let eligible: Vec<ChatMessage> = got
            .into_iter()
            .filter(relayable)
            .filter(|m| m.validate().is_ok())
            .collect();
        if eligible.len() >= BACKFILL_PER_ROOM as usize
            || exhausted
            || limit >= tmgr_ipc::chat::limits::MAX_HISTORY
        {
            return eligible;
        }
        limit = (limit * 2).min(tmgr_ipc::chat::limits::MAX_HISTORY);
    }
}

pub fn backfill_plan(
    rooms: &[RoomInfo],
    history: &dyn Fn(&RoomRef, u32) -> Vec<ChatMessage>,
    cap: usize,
) -> Vec<ChatMessage> {
    let mut ordered: Vec<&RoomInfo> = rooms.iter().collect();
    ordered.sort_by_key(|r| std::cmp::Reverse(r.last.as_ref().map_or(0, |m| m.ts_ms)));
    let mut groups: Vec<Vec<ChatMessage>> = ordered
        .iter()
        .map(|r| {
            let mut msgs = eligible_recent(&r.room, history);
            msgs.sort_by_key(|m| m.ts_ms);
            let skip = msgs.len().saturating_sub(BACKFILL_PER_ROOM as usize);
            msgs.drain(..skip);
            msgs
        })
        .collect();
    let mut total: usize = groups.iter().flatten().map(size_of).sum();
    while total > cap {
        let oldest = groups
            .iter()
            .enumerate()
            .filter_map(|(i, g)| g.first().map(|m| (m.ts_ms, std::cmp::Reverse(i), i)))
            .min();
        let Some((_, _, i)) = oldest else { break };
        let dropped = groups[i].remove(0);
        total -= size_of(&dropped);
    }
    groups.into_iter().flatten().collect()
}

pub fn load_backfilled(dir: &Path) -> BTreeSet<String> {
    let path = dir.join(BACKFILLED_FILE);
    let Ok(mut f) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    else {
        return BTreeSet::new();
    };
    let mut text = String::new();
    if f.by_ref()
        .take(MAX_BACKFILLED_BYTES)
        .read_to_string(&mut text)
        .is_err()
    {
        return BTreeSet::new();
    }
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_backfilled(dir: &Path, done: &BTreeSet<String>) -> std::io::Result<()> {
    let text = serde_json::to_vec(done).map_err(std::io::Error::other)?;
    write_private_atomic(dir, BACKFILLED_FILE, &text)
}

pub struct RoomsSync {
    last_sent: BTreeMap<String, String>,
    last_error: Option<String>,
}

impl RoomsSync {
    pub fn new() -> Self {
        Self {
            last_sent: BTreeMap::new(),
            last_error: None,
        }
    }

    fn note(&mut self, e: Option<String>) {
        if e != self.last_error {
            if let Some(e) = &e {
                crate::daemon::log(&format!("chat relay: rooms sync failed: {e}"));
            }
            self.last_error = e;
        }
    }

    pub fn invalidate(&mut self, devices: &[String]) {
        for device in devices {
            self.last_sent.remove(device);
        }
    }

    pub fn tick(
        &mut self,
        sink: &dyn OwnerSink,
        dir: &Path,
        snapshot: &dyn Fn() -> Snapshot,
        history: &dyn Fn(&RoomRef, u32) -> Vec<ChatMessage>,
    ) {
        let result = self.tick_inner(sink, dir, snapshot, history);
        self.note(result.err());
    }

    fn tick_inner(
        &mut self,
        sink: &dyn OwnerSink,
        dir: &Path,
        snapshot: &dyn Fn() -> Snapshot,
        history: &dyn Fn(&RoomRef, u32) -> Vec<ChatMessage>,
    ) -> Result<(), String> {
        let owners = sink.owners()?;
        self.last_sent.retain(|d, _| owners.contains(d));
        if owners.is_empty() {
            return Ok(());
        }
        let snap = snapshot();
        let index = build_index(&snap);
        index.validate()?;
        let payload = serde_json::to_value(&index).map_err(|e| e.to_string())?;
        let json = payload.to_string();
        let mut done = load_backfilled(dir);
        let fresh = new_devices(&owners, &done);
        let mut failure = None;
        for device in &fresh {
            let only = std::slice::from_ref(device);
            let sent = sink
                .send_index(
                    &random_msg_id("rooms").map_err(|e| e.to_string())?,
                    &payload,
                    Some(only),
                )
                .and_then(|()| {
                    for m in backfill_plan(
                        &snap.rooms[..index.rooms.len()],
                        history,
                        BACKFILL_CAP_BYTES,
                    ) {
                        sink.send_chat(&m, only)?;
                    }
                    Ok(())
                });
            match sent {
                Ok(()) => {
                    done.insert(device.clone());
                    self.last_sent.insert(device.clone(), json.clone());
                    save_backfilled(dir, &done).map_err(|e| e.to_string())?;
                }
                Err(e) => failure = Some(e),
            }
        }
        let handled: Vec<String> = fresh
            .iter()
            .filter(|d| done.contains(*d))
            .cloned()
            .collect();
        let rest: Vec<String> = owners
            .iter()
            .filter(|d| !handled.contains(*d))
            .filter(|d| self.last_sent.get(*d) != Some(&json))
            .cloned()
            .collect();
        if !rest.is_empty() {
            match sink.send_index(
                &random_msg_id("rooms").map_err(|e| e.to_string())?,
                &payload,
                Some(&rest),
            ) {
                Ok(()) => {
                    for d in rest {
                        self.last_sent.insert(d, json.clone());
                    }
                }
                Err(e) => {
                    failure.get_or_insert(e);
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

impl Default for RoomsSync {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use tmgr_ipc::chat::{
        new_message_id, Author, CaptureAgent, CaptureBlocked, CaptureState, MessageKind, CHAT_V,
    };

    const MACHINE: &str = "mx_0123456789abcdef";

    fn chat_msg(room: &RoomRef, ts: u64, body: &str) -> ChatMessage {
        ChatMessage {
            secret_drop: None,
            artifact: None,
            dialog_ref: None,
            poll: None,
            v: CHAT_V,
            id: new_message_id(),
            room: room.clone(),
            author: Author {
                kind: AuthorKind::Manager,
                id: "s_manager01".into(),
                machine: None,
                device: None,
                agent: None,
            },
            ts_ms: ts,
            kind: MessageKind::Text,
            body_md: body.into(),
            attachments: Vec::new(),
            reply_to: None,
            decision: None,
            session_meta: None,
            user_turn: false,
            mention: None,
        }
    }

    fn info(room: RoomRef, title: &str, last: Option<u64>) -> RoomInfo {
        let last = last.map(|ts| chat_msg(&room, ts, "last"));
        RoomInfo {
            room,
            title: title.into(),
            agent: None,
            state: Some("working".into()),
            context_pct: Some(5),
            context_tokens: None,
            model: None,
            effort: None,
            effort_options: None,
            last,
            unrestricted: false,
            mention: None,
            terminal_draft: None,
            questions: Vec::new(),
            artifact_count: None,
            active_dialog: None,
            capture_blocked: None,
            limit_hit: None,
            switch_bypass: false,
            no_sandbox: false,
            bypass: false,
            manager_running: None,
            handoff_from: None,
        }
    }

    fn two_rooms() -> Vec<RoomInfo> {
        vec![
            info(RoomRef::manager(MACHINE), "Manager", Some(10)),
            info(RoomRef::session(MACHINE, "s_abc"), "fix login", Some(50)),
        ]
    }

    #[test]
    fn encrypted_index_marks_only_eligible_session_and_lists_runner_models() {
        let mut s = snap(vec![
            info(RoomRef::manager(MACHINE), "Manager", None),
            info(RoomRef::session(MACHINE, "s_aaaaaaaaaa"), "coding", None),
        ]);
        s.rooms[1].agent = Some("codex".into());
        s.rooms[1].model = Some("gpt-6.2".into());
        s.switchable.insert("s_aaaaaaaaaa".into());
        s.switch_models
            .insert("codex".into(), vec!["default".into()]);
        let index = build_index(&s);
        assert!(!index.rooms[0].switch_available);
        assert!(index.rooms[1].switch_available);
        assert_eq!(index.rooms[1].model.as_deref(), Some("gpt-6.2"));
        assert_eq!(index.switch_models["codex"], vec!["default"]);
        index.validate().unwrap();
        s.rooms[1].model = None;
        assert_eq!(build_index(&s).rooms[1].model.as_deref(), Some("default"));
    }

    #[test]
    fn display_source_models_keep_switch_available_while_non_cli_targets_are_filtered() {
        let mut s = snap(vec![
            info(RoomRef::manager(MACHINE), "Manager", None),
            info(RoomRef::session(MACHINE, "s_aaaaaaaaaa"), "coding", None),
        ]);
        s.rooms[1].agent = Some("agy".into());
        s.rooms[1].model = Some("Gemini 4 Neon (Medium)".into());
        s.rooms[1].switch_bypass = true;
        s.rooms[1].limit_hit = Some(tmgr_ipc::api::LimitHit {
            line: "Quota exceeded".into(),
            at_ms: 1700000000000,
        });
        s.switchable.insert("s_aaaaaaaaaa".into());
        s.switch_models.insert(
            "codex".into(),
            vec!["default".into(), "Gemini 4 Neon (Medium)".into()],
        );
        let index = build_index(&s);
        index.validate().unwrap();
        assert!(index.rooms[1].switch_available);
        assert!(index.rooms[1].switch_bypass);
        assert_eq!(
            index.rooms[1].model.as_deref(),
            Some("Gemini 4 Neon (Medium)")
        );
        assert_eq!(
            index.rooms[1].limit_hit.as_ref().map(|h| h.line.as_str()),
            Some("Quota exceeded")
        );
        assert_eq!(index.switch_models["codex"], vec!["default"]);
    }

    #[test]
    fn handoff_from_propagates_and_filters_self_or_invalid() {
        let mut s = snap(vec![
            info(RoomRef::manager(MACHINE), "Manager", None),
            info(RoomRef::session(MACHINE, "s_bbbbbbbbbb"), "coding", None),
            info(RoomRef::session(MACHINE, "s_cccccccccc"), "self", None),
            info(RoomRef::session(MACHINE, "s_dddddddddd"), "bad", None),
        ]);
        s.rooms[1].handoff_from = Some("s_aaaaaaaaaa".into());
        s.rooms[2].handoff_from = Some("s_cccccccccc".into());
        s.rooms[3].handoff_from = Some("bad id".into());
        let index = build_index(&s);
        index.validate().unwrap();
        assert_eq!(index.rooms[1].handoff_from.as_deref(), Some("s_aaaaaaaaaa"));
        assert_eq!(index.rooms[2].handoff_from, None);
        assert_eq!(index.rooms[3].handoff_from, None);
    }

    #[test]
    fn agents_the_index_cannot_carry_are_left_out_of_switch_models() {
        let mut s = snap(vec![info(RoomRef::manager(MACHINE), "Manager", None)]);
        for profile in [
            "claude-code",
            "codex",
            "opencode",
            "agy",
            "cursor-agent",
            "aider",
        ] {
            s.switch_models
                .insert(profile.into(), vec!["default".into()]);
        }
        let index = build_index(&s);
        index.validate().unwrap();
        assert_eq!(
            index
                .switch_models
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["agy", "claude-code", "codex", "opencode"]
        );
    }

    fn snap(rooms: Vec<RoomInfo>) -> Snapshot {
        Snapshot {
            machine: MACHINE.into(),
            label: "Studio".into(),
            top: true,
            followers: vec!["mx_fedcba9876543210".into()],
            rooms,
            switch_models: BTreeMap::new(),
            switchable: BTreeSet::new(),
        }
    }

    fn history_of(per_room: usize, body_len: usize) -> impl Fn(&RoomRef, u32) -> Vec<ChatMessage> {
        move |room, limit| {
            let base = if room.session.is_some() { 1000 } else { 100 };
            (0..per_room.min(limit as usize))
                .map(|i| chat_msg(room, base + i as u64, &"x".repeat(body_len)))
                .collect()
        }
    }

    #[derive(Default)]
    struct Sink {
        owners: RefCell<Vec<String>>,
        index_to: RefCell<Vec<Option<Vec<String>>>>,
        chats_to: RefCell<Vec<(String, Vec<String>)>>,
        fail: RefCell<bool>,
    }

    impl Sink {
        fn with_owners(owners: &[&str]) -> Sink {
            let s = Sink::default();
            *s.owners.borrow_mut() = owners.iter().map(|o| (*o).to_owned()).collect();
            s
        }
    }

    impl OwnerSink for Sink {
        fn owners(&self) -> Result<Vec<String>, String> {
            Ok(self.owners.borrow().clone())
        }
        fn send_index(&self, id: &str, _: &Value, only: Option<&[String]>) -> Result<(), String> {
            assert!(id.starts_with("i_"));
            if *self.fail.borrow() {
                return Err("down".into());
            }
            self.index_to
                .borrow_mut()
                .push(only.map(<[String]>::to_vec));
            Ok(())
        }
        fn send_chat(&self, m: &ChatMessage, only: &[String]) -> Result<(), String> {
            if *self.fail.borrow() {
                return Err("down".into());
            }
            self.chats_to
                .borrow_mut()
                .push((m.id.clone(), only.to_vec()));
            Ok(())
        }
    }

    #[test]
    fn the_index_follows_the_contract_for_top_and_sub() {
        let top = build_index(&snap(two_rooms()));
        assert_eq!(top.role, Role::Top);
        assert_eq!(
            top.followers.as_deref(),
            Some(&["mx_fedcba9876543210".to_owned()][..])
        );
        assert_eq!(top.rooms[1].last_ts, Some(50));
        assert!(top.validate().is_ok());
        let mut s = snap(two_rooms());
        s.top = false;
        let sub = build_index(&s);
        assert_eq!((sub.role, sub.followers), (Role::Sub, None));
    }

    #[test]
    fn the_index_carries_the_agent_and_context_tokens_of_a_room() {
        let mut rooms = two_rooms();
        rooms[1].agent = Some("claude-code".into());
        rooms[1].context_tokens = Some(64_600);
        let idx = build_index(&snap(rooms));
        assert_eq!(idx.rooms[1].agent.as_deref(), Some("claude-code"));
        assert_eq!(idx.rooms[1].context_tokens, Some(64_600));
        assert_eq!(
            (idx.rooms[0].agent.clone(), idx.rooms[0].context_tokens),
            (None, None)
        );
        assert!(idx.validate().is_ok());
    }

    #[test]
    fn the_index_is_capped_at_the_room_limit() {
        let rooms = (0..250)
            .map(|i| info(RoomRef::session(MACHINE, &format!("s{i}")), "t", None))
            .collect();
        let idx = build_index(&snap(rooms));
        assert_eq!(idx.rooms.len(), MAX_ROOMS);
        assert!(idx.validate().is_ok());
    }

    #[test]
    fn labels_are_cleaned_and_never_empty() {
        assert_eq!(clean_label("Studio.local\n"), "Studio");
        assert_eq!(clean_label("a\u{7}b"), "ab");
        assert_eq!(clean_label("  "), FALLBACK_LABEL);
        assert_eq!(clean_label(&"y".repeat(100)).chars().count(), 64);
    }

    #[test]
    fn new_devices_are_the_owners_not_yet_backfilled() {
        let done: BTreeSet<String> = ["a".to_owned()].into();
        assert_eq!(new_devices(&["a".into(), "b".into()], &done), ["b"]);
    }

    #[test]
    fn backfill_puts_newest_rooms_first_and_skips_owner_input() {
        let mut owner_msg = chat_msg(&RoomRef::manager(MACHINE), 120, "mine");
        owner_msg.author.kind = AuthorKind::Owner;
        let hist = move |room: &RoomRef, _: u32| {
            let mut v = history_of(2, 4)(room, 20);
            if room.session.is_none() {
                v.push(owner_msg.clone());
            }
            v
        };
        let plan = backfill_plan(&two_rooms(), &hist, BACKFILL_CAP_BYTES);
        assert_eq!(plan.len(), 4);
        assert!(plan[..2].iter().all(|m| m.room.session.is_some()));
        assert!(plan.iter().all(|m| m.author.kind != AuthorKind::Owner));
    }

    #[test]
    fn backfill_keeps_the_last_twenty_per_room() {
        let plan = backfill_plan(&two_rooms(), &history_of(30, 4), BACKFILL_CAP_BYTES);
        assert_eq!(plan.len(), 40);
    }

    #[test]
    fn backfill_over_the_cap_drops_the_oldest_messages_first() {
        let one = size_of(&chat_msg(&RoomRef::manager(MACHINE), 0, &"x".repeat(1000)));
        let plan = backfill_plan(&two_rooms(), &history_of(20, 1000), one * 10 + 5);
        assert!((9..=10).contains(&plan.len()));
        let min_kept = plan.iter().map(|m| m.ts_ms).min().unwrap();
        assert!(
            min_kept >= 1010,
            "manager history is older than the session's"
        );
        assert!(plan.iter().map(size_of).sum::<usize>() <= one * 10 + 5);
    }

    #[test]
    fn a_new_owner_gets_the_index_and_backfill_only_and_is_marked_once() {
        let dir = tempfile::tempdir().unwrap();
        let sink = Sink::with_owners(&["phone"]);
        let rooms = two_rooms();
        let snapshot = || snap(rooms.clone());
        let hist = history_of(3, 10);
        let mut sync = RoomsSync::new();
        sync.tick(&sink, dir.path(), &snapshot, &hist);
        assert_eq!(*sink.index_to.borrow(), [Some(vec!["phone".to_owned()])]);
        assert_eq!(sink.chats_to.borrow().len(), 6);
        assert!(sink.chats_to.borrow().iter().all(|c| c.1 == ["phone"]));
        assert!(load_backfilled(dir.path()).contains("phone"));
        sync.tick(&sink, dir.path(), &snapshot, &hist);
        assert_eq!(sink.index_to.borrow().len(), 1);
        assert_eq!(sink.chats_to.borrow().len(), 6);
    }

    #[test]
    fn a_restart_does_not_resend_the_backfill() {
        let dir = tempfile::tempdir().unwrap();
        let sink = Sink::with_owners(&["phone"]);
        let rooms = two_rooms();
        let snapshot = || snap(rooms.clone());
        let hist = history_of(3, 10);
        RoomsSync::new().tick(&sink, dir.path(), &snapshot, &hist);
        let chats = sink.chats_to.borrow().len();
        RoomsSync::new().tick(&sink, dir.path(), &snapshot, &hist);
        assert_eq!(sink.chats_to.borrow().len(), chats);
    }

    #[test]
    fn a_later_owner_is_backfilled_alone_and_a_changed_index_reaches_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let sink = Sink::with_owners(&["phone"]);
        let rooms = RefCell::new(two_rooms());
        let snapshot = || snap(rooms.borrow().clone());
        let hist = history_of(1, 10);
        let mut sync = RoomsSync::new();
        sync.tick(&sink, dir.path(), &snapshot, &hist);
        sink.index_to.borrow_mut().clear();
        sink.chats_to.borrow_mut().clear();
        sink.owners.borrow_mut().push("desk".into());
        sync.tick(&sink, dir.path(), &snapshot, &hist);
        assert_eq!(*sink.index_to.borrow(), [Some(vec!["desk".to_owned()])]);
        assert!(sink.chats_to.borrow().iter().all(|c| c.1 == ["desk"]));
        assert_eq!(sink.chats_to.borrow().len(), 2);
        sink.index_to.borrow_mut().clear();
        rooms
            .borrow_mut()
            .push(info(RoomRef::session(MACHINE, "s_new"), "new", None));
        sync.tick(&sink, dir.path(), &snapshot, &hist);
        assert_eq!(
            *sink.index_to.borrow(),
            [Some(vec!["phone".to_owned(), "desk".to_owned()])]
        );
        assert_eq!(sink.chats_to.borrow().len(), 2);
    }

    fn synced_world(
        owners: &[&str],
    ) -> (tempfile::TempDir, Sink, RefCell<Vec<RoomInfo>>, RoomsSync) {
        let dir = tempfile::tempdir().unwrap();
        let sink = Sink::with_owners(owners);
        let rooms = RefCell::new(two_rooms());
        let mut sync = RoomsSync::new();
        sync.tick(
            &sink,
            dir.path(),
            &|| snap(rooms.borrow().clone()),
            &history_of(0, 1),
        );
        sink.index_to.borrow_mut().clear();
        (dir, sink, rooms, sync)
    }

    #[test]
    fn an_idle_owner_is_not_sent_the_index_while_another_is_active() {
        let (dir, sink, rooms, mut sync) = synced_world(&["phone", "desk"]);
        *sink.owners.borrow_mut() = vec!["desk".into()];
        rooms
            .borrow_mut()
            .push(info(RoomRef::session(MACHINE, "s_new"), "new", None));
        sync.tick(
            &sink,
            dir.path(),
            &|| snap(rooms.borrow().clone()),
            &history_of(0, 1),
        );
        assert_eq!(*sink.index_to.borrow(), [Some(vec!["desk".to_owned()])]);
    }

    #[test]
    fn an_owner_that_becomes_active_again_gets_the_current_index_once() {
        let (dir, sink, rooms, mut sync) = synced_world(&["phone", "desk"]);
        let snapshot = || snap(rooms.borrow().clone());
        *sink.owners.borrow_mut() = vec!["desk".into()];
        sync.tick(&sink, dir.path(), &snapshot, &history_of(0, 1));
        assert!(sink.index_to.borrow().is_empty());
        *sink.owners.borrow_mut() = vec!["desk".into(), "phone".into()];
        sync.tick(&sink, dir.path(), &snapshot, &history_of(0, 1));
        assert_eq!(*sink.index_to.borrow(), [Some(vec!["phone".to_owned()])]);
        sync.tick(&sink, dir.path(), &snapshot, &history_of(0, 1));
        assert_eq!(sink.index_to.borrow().len(), 1);
    }

    #[test]
    fn an_index_change_while_idle_is_sent_once_on_return_not_while_idle() {
        let (dir, sink, rooms, mut sync) = synced_world(&["phone", "desk"]);
        *sink.owners.borrow_mut() = vec!["desk".into()];
        rooms
            .borrow_mut()
            .push(info(RoomRef::session(MACHINE, "s_a"), "a", None));
        sync.tick(
            &sink,
            dir.path(),
            &|| snap(rooms.borrow().clone()),
            &history_of(0, 1),
        );
        rooms
            .borrow_mut()
            .push(info(RoomRef::session(MACHINE, "s_b"), "b", None));
        sync.tick(
            &sink,
            dir.path(),
            &|| snap(rooms.borrow().clone()),
            &history_of(0, 1),
        );
        assert!(sink
            .index_to
            .borrow()
            .iter()
            .all(|t| t.as_deref() == Some(&["desk".to_owned()][..])));
        sink.index_to.borrow_mut().clear();
        *sink.owners.borrow_mut() = vec!["desk".into(), "phone".into()];
        sync.tick(
            &sink,
            dir.path(),
            &|| snap(rooms.borrow().clone()),
            &history_of(0, 1),
        );
        assert_eq!(*sink.index_to.borrow(), [Some(vec!["phone".to_owned()])]);
    }

    #[test]
    fn a_failed_send_does_not_mark_the_device_and_is_retried() {
        let dir = tempfile::tempdir().unwrap();
        let sink = Sink::with_owners(&["phone"]);
        let rooms = two_rooms();
        let snapshot = || snap(rooms.clone());
        let hist = history_of(1, 10);
        let mut sync = RoomsSync::new();
        *sink.fail.borrow_mut() = true;
        sync.tick(&sink, dir.path(), &snapshot, &hist);
        assert!(load_backfilled(dir.path()).is_empty());
        *sink.fail.borrow_mut() = false;
        sync.tick(&sink, dir.path(), &snapshot, &hist);
        assert!(load_backfilled(dir.path()).contains("phone"));
        assert_eq!(sink.chats_to.borrow().len(), 2);
    }

    #[test]
    fn nothing_is_sent_without_owner_devices() {
        let dir = tempfile::tempdir().unwrap();
        let sink = Sink::with_owners(&[]);
        let rooms = two_rooms();
        RoomsSync::new().tick(
            &sink,
            dir.path(),
            &|| snap(rooms.clone()),
            &history_of(1, 1),
        );
        assert!(sink.index_to.borrow().is_empty() && sink.chats_to.borrow().is_empty());
    }

    #[test]
    fn the_backfilled_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        save_backfilled(dir.path(), &["a".to_owned()].into()).unwrap();
        let mode = std::fs::metadata(dir.path().join(BACKFILLED_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn backfill_pages_past_owner_messages_to_fill_twenty_runner_messages() {
        let room = RoomRef::manager(MACHINE);
        let hist = |r: &RoomRef, limit: u32| {
            let all: Vec<ChatMessage> = (0..60u64)
                .map(|i| {
                    let mut m = chat_msg(r, i, "x");
                    if i >= 30 {
                        m.author.kind = AuthorKind::Owner;
                    }
                    m
                })
                .collect();
            all[all.len().saturating_sub(limit as usize)..].to_vec()
        };
        let plan = backfill_plan(&[info(room, "Manager", Some(1))], &hist, BACKFILL_CAP_BYTES);
        assert_eq!(plan.len(), 20);
        assert!(plan.iter().all(|m| m.author.kind != AuthorKind::Owner));
        assert_eq!(plan.iter().map(|m| m.ts_ms).max(), Some(29));
    }

    #[test]
    fn backfill_uses_only_the_rooms_advertised_in_the_index() {
        let dir = tempfile::tempdir().unwrap();
        let sink = Sink::with_owners(&["phone"]);
        let rooms: Vec<RoomInfo> = (0..250)
            .map(|i| info(RoomRef::session(MACHINE, &format!("s{i}")), "t", Some(i)))
            .collect();
        let snapshot = || snap(rooms.clone());
        let hist = history_of(1, 4);
        RoomsSync::new().tick(&sink, dir.path(), &snapshot, &hist);
        assert_eq!(sink.chats_to.borrow().len(), MAX_ROOMS);
    }

    #[test]
    fn the_index_advertises_blob_support_next_to_activity() {
        let v = serde_json::to_value(build_index(&snap(two_rooms()))).unwrap();
        assert_eq!(v["blob"], true);
        assert_eq!(v["activity"], true);
    }

    #[test]
    fn build_index_truncates_oversized_utf8_title_to_256_bytes() {
        let long_title = "Ж".repeat(200);
        let rooms = vec![
            info(RoomRef::manager(MACHINE), "Manager", Some(10)),
            info(RoomRef::session(MACHINE, "s_abc"), &long_title, Some(50)),
        ];
        let idx = build_index(&snap(rooms));
        assert!(idx.rooms[1].title.len() <= MAX_TITLE_BYTES);
        assert_eq!(idx.rooms[1].title.len(), 256);
        assert!(idx.validate().is_ok());
    }

    #[test]
    fn capture_blocked_is_indexed_and_resent_when_it_appears_and_clears() {
        let blocked = RefCell::new(None);
        let snapshot = || {
            let mut rooms = two_rooms();
            rooms[1].capture_blocked = *blocked.borrow();
            snap(rooms)
        };
        let idx = build_index(&snapshot());
        assert_eq!(idx.rooms[1].capture_blocked, None);

        let dir = tempfile::tempdir().unwrap();
        let sink = Sink::with_owners(&["desktop"]);
        let hist = history_of(0, 0);
        let mut sync = RoomsSync::new();
        sync.tick(&sink, dir.path(), &snapshot, &hist);
        assert_eq!(sink.index_to.borrow().len(), 1);

        *blocked.borrow_mut() = Some(CaptureBlocked {
            agent: CaptureAgent::Codex,
            state: CaptureState::Unset,
        });
        let idx = build_index(&snapshot());
        assert_eq!(
            idx.rooms[1].capture_blocked,
            Some(CaptureBlocked {
                agent: CaptureAgent::Codex,
                state: CaptureState::Unset,
            })
        );
        sync.tick(&sink, dir.path(), &snapshot, &hist);
        assert_eq!(sink.index_to.borrow().len(), 2);

        *blocked.borrow_mut() = None;
        sync.tick(&sink, dir.path(), &snapshot, &hist);
        assert_eq!(sink.index_to.borrow().len(), 3);
    }

    #[test]
    fn invalidate_forces_resend_even_when_snapshot_is_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let sink = Sink::with_owners(&["desktop"]);
        let rooms = two_rooms();
        let snapshot = || snap(rooms.clone());
        let hist = history_of(0, 0);
        let mut sync = RoomsSync::new();
        sync.tick(&sink, dir.path(), &snapshot, &hist);
        assert_eq!(sink.index_to.borrow().len(), 1);
        sync.tick(&sink, dir.path(), &snapshot, &hist);
        assert_eq!(sink.index_to.borrow().len(), 1);
        sync.invalidate(&["desktop".to_owned()]);
        sync.tick(&sink, dir.path(), &snapshot, &hist);
        assert_eq!(sink.index_to.borrow().len(), 2);
    }

    #[test]
    fn build_index_enforces_aggregate_payload_budget_across_200_rooms_with_dialogs() {
        let rooms: Vec<RoomInfo> = (0..MAX_ROOMS)
            .map(|i| {
                let mut r = info(
                    RoomRef::session(MACHINE, &format!("s_{i:010}")),
                    &format!("session {i}"),
                    Some(1000 + i as u64),
                );
                r.active_dialog = Some(tmgr_ipc::chat::InteractiveDialog {
                    dialog_id: format!("{i:016x}"),
                    title: "Bash command · from the general-purpose agent".into(),
                    body: Some("x".repeat(1800)),
                    warning: Some("Dangerous rm operation".into()),
                    question: "Do you want to proceed?".into(),
                    options: vec![
                        tmgr_ipc::chat::InteractiveDialogOption {
                            index: 0,
                            key: "1".into(),
                            label: "Yes".into(),
                            selected: true,
                        },
                        tmgr_ipc::chat::InteractiveDialogOption {
                            index: 1,
                            key: "2".into(),
                            label: "No".into(),
                            selected: false,
                        },
                    ],
                    cancelable: true,
                    dangerous: true,
                    presence: Some(tmgr_ipc::chat::DialogPresence {
                        runner_id: "mx_0123456789abcdef".into(),
                        runner_fp: "a".repeat(64),
                        nonce: "b".repeat(32),
                        exp_ms: 1_800_000_000_000,
                        fps: (0..4).map(|f| format!("{f:x}").repeat(64)).collect(),
                    }),
                });
                r.questions = (0..16)
                    .map(|q| tmgr_ipc::chat::OpenQuestion {
                        id: format!("{q:012x}"),
                        text: "q".repeat(250),
                        asked_s: 1_700_000_000,
                        context: "c".repeat(500),
                    })
                    .collect();
                r
            })
            .collect();
        let idx = build_index(&snap(rooms));
        idx.validate().unwrap();
        let serialized_len = serde_json::to_vec(&idx).unwrap().len();
        assert!(
            serialized_len <= MAX_ROOMS_INDEX_JSON_BYTES,
            "serialized index size {serialized_len} exceeded budget {MAX_ROOMS_INDEX_JSON_BYTES}"
        );
        // Most recent room survives within budget after shedding oldest optional fields/rooms.
        assert!(idx
            .rooms
            .iter()
            .any(|r| r.room.session.as_deref() == Some("s_0000000199")));
    }

    #[test]
    fn index_advertises_can_pty_and_manager_running_state() {
        let mut rooms = two_rooms();
        rooms[0].manager_running = Some(true);
        let running = build_index(&snap(rooms.clone()));
        assert!(running.can_pty);
        assert!(running.manager_pty);
        assert_eq!(running.rooms[0].manager_running, Some(true));
        running.validate().unwrap();

        rooms[0].manager_running = Some(false);
        let stopped = build_index(&snap(rooms));
        assert!(stopped.can_pty);
        assert!(stopped.manager_pty);
        assert_eq!(stopped.rooms[0].manager_running, Some(false));
        stopped.validate().unwrap();
    }
}
