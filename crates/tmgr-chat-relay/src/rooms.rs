use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tmgr_ipc::chat::{
    limits, CaptureBlocked, InteractiveDialog, OpenQuestion, RoomRef, TerminalDraft,
};
use tmgr_ipc::mgr_rpc::valid_machine_id;

pub const ROOMS_V: u8 = 1;
pub const MAX_ROOMS: usize = 200;
pub const MAX_LABEL_CHARS: usize = 64;
pub const MAX_FOLLOWERS: usize = 200;
pub const MAX_AGENT_CHARS: usize = 64;
pub const MAX_SWITCH_MODELS: usize = 32;

pub fn valid_switch_model(model: &str) -> bool {
    (1..=64).contains(&model.len())
        && !model.starts_with('-')
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
}

pub fn valid_switch_source_model(model: &str) -> bool {
    (1..=128).contains(&model.len())
        && model.trim() == model
        && !model.starts_with('-')
        && model.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/' | b' ' | b'(' | b')')
        })
}

pub fn valid_room_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 128
        && model.trim() == model
        && model.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
}

pub fn valid_limit_hit(hit: &tmgr_ipc::api::LimitHit) -> bool {
    let chars = hit.line.chars().count();
    (1..=200).contains(&chars) && !hit.line.chars().any(char::is_control)
}

pub fn valid_agent(agent: &str) -> bool {
    (1..=MAX_AGENT_CHARS).contains(&agent.chars().count()) && !agent.chars().any(char::is_control)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Top,
    Sub,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomEntry {
    pub room: RoomRef,
    pub title: String,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub context_pct: Option<u8>,
    #[serde(default)]
    pub last_ts: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mention_ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort_options: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub switch_available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_draft: Option<TerminalDraft>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<OpenQuestion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_dialog: Option<InteractiveDialog>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_capture_blocked"
    )]
    pub capture_blocked: Option<CaptureBlocked>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_limit_hit"
    )]
    pub limit_hit: Option<tmgr_ipc::api::LimitHit>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub switch_bypass: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_sandbox: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bypass: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manager_running: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_handoff_from"
    )]
    pub handoff_from: Option<String>,
}

fn lenient_capture_blocked<'de, D>(d: D) -> Result<Option<CaptureBlocked>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<serde_json::Value>::deserialize(d)?.and_then(|v| serde_json::from_value(v).ok()))
}

fn lenient_limit_hit<'de, D>(d: D) -> Result<Option<tmgr_ipc::api::LimitHit>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<serde_json::Value>::deserialize(d)?
        .and_then(|v| serde_json::from_value::<tmgr_ipc::api::LimitHit>(v).ok())
        .filter(valid_limit_hit))
}

fn lenient_handoff_from<'de, D>(d: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<serde_json::Value>::deserialize(d)?
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|s| tmgr_ipc::chat::valid_token(s)))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomsIndex {
    pub v: u8,
    pub machine: String,
    pub machine_label: String,
    pub role: Role,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub followers: Option<Vec<String>>,
    pub rooms: Vec<RoomEntry>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub activity: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blob: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal_input: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub artifacts: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub session_ctrl: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub session_rename: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub session_interrupt: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub session_lifecycle: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folders: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_pty: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manager_pty: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub switch_models: BTreeMap<String, Vec<String>>,
}

pub fn valid_index_msg_id(id: &str) -> bool {
    id.len() == 34
        && id.starts_with("i_")
        && id[2..]
            .bytes()
            .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

impl RoomsIndex {
    pub fn validate(&self) -> Result<(), String> {
        if self.v != ROOMS_V {
            return Err("unsupported rooms version".into());
        }
        if !valid_machine_id(&self.machine) {
            return Err("invalid machine id".into());
        }
        let label = self.machine_label.chars().count();
        if label == 0 || label > MAX_LABEL_CHARS || self.machine_label.chars().any(char::is_control)
        {
            return Err("invalid machine label".into());
        }
        match (self.role, &self.followers) {
            (Role::Sub, Some(_)) => return Err("a sub runner has no followers".into()),
            (Role::Top, Some(f))
                if f.len() > MAX_FOLLOWERS || !f.iter().all(|m| valid_machine_id(m)) =>
            {
                return Err("invalid followers".into());
            }
            _ => {}
        }
        if self.rooms.len() > MAX_ROOMS {
            return Err("too many rooms".into());
        }
        for r in &self.rooms {
            r.room.validate()?;
            if r.room.machine != self.machine {
                return Err("a room belongs to another machine".into());
            }
            if r.agent.as_deref().is_some_and(|a| !valid_agent(a)) {
                return Err("invalid agent".into());
            }
            if r.model.as_deref().is_some_and(|m| !valid_room_model(m)) {
                return Err("invalid model".into());
            }
            if r.effort.as_deref().is_some_and(|e| {
                !matches!(
                    e,
                    "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra"
                )
            }) {
                return Err("invalid effort".into());
            }
            if r.effort_options.as_ref().is_some_and(|levels| {
                levels.len() > 8
                    || levels.iter().any(|e| {
                        !matches!(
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
            }) {
                return Err("invalid effort options".into());
            }
            if r.switch_available
                && (r.room.kind != tmgr_ipc::chat::RoomKind::Session
                    || !matches!(
                        r.agent.as_deref(),
                        Some("claude-code" | "codex" | "opencode" | "agy")
                    )
                    || !r.model.as_deref().is_some_and(valid_switch_source_model))
            {
                return Err("invalid switch capability".into());
            }
            if let Some(draft) = &r.terminal_draft {
                draft.validate()?;
            }
            if r.questions.len() > limits::MAX_OPEN_QUESTIONS {
                return Err("too many open questions".into());
            }
            for q in &r.questions {
                q.validate()?;
            }
            if r.artifact_count
                .is_some_and(|c| c as usize > tmgr_ipc::artifacts::limits::MAX_ARTIFACTS_PER_ROOM)
            {
                return Err("invalid artifact count".into());
            }
            if let Some(dialog) = &r.active_dialog {
                dialog.validate()?;
            }
            if r.limit_hit.as_ref().is_some_and(|h| !valid_limit_hit(h)) {
                return Err("invalid limit hit".into());
            }
        }
        if self.switch_models.len() > 4
            || self.switch_models.iter().any(|(profile, models)| {
                !matches!(
                    profile.as_str(),
                    "claude-code" | "codex" | "opencode" | "agy"
                ) || models.is_empty()
                    || models.len() > MAX_SWITCH_MODELS
                    || models.iter().any(|m| !valid_switch_model(m))
            })
        {
            return Err("invalid switch models".into());
        }
        Ok(())
    }

    pub fn parse(value: serde_json::Value) -> Result<RoomsIndex, String> {
        let idx: RoomsIndex = serde_json::from_value(value).map_err(|e| e.to_string())?;
        idx.validate()?;
        Ok(idx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use tmgr_ipc::chat::{CaptureAgent, CaptureState};

    const FIXTURE: &str = include_str!("../tests/fixtures/rooms_v1.json");

    fn fixture() -> Value {
        serde_json::from_str(FIXTURE).unwrap()
    }

    fn with(f: impl FnOnce(&mut Value)) -> Value {
        let mut v = fixture();
        f(&mut v);
        v
    }

    #[test]
    fn the_golden_fixture_parses_validates_and_round_trips() {
        let idx = RoomsIndex::parse(fixture()).unwrap();
        assert_eq!(idx.role, Role::Top);
        assert_eq!(idx.rooms.len(), 2);
        assert_eq!(serde_json::to_value(&idx).unwrap(), fixture());
    }

    #[test]
    fn capture_blocked_round_trips_and_unknown_agent_is_dropped() {
        let v = with(|v| {
            v["rooms"][0]["capture_blocked"] = json!({ "agent": "agy", "state": "unset" });
        });
        let idx = RoomsIndex::parse(v.clone()).unwrap();
        assert_eq!(
            idx.rooms[0].capture_blocked,
            Some(CaptureBlocked {
                agent: CaptureAgent::Agy,
                state: CaptureState::Unset,
            })
        );
        assert_eq!(serde_json::to_value(&idx).unwrap(), v);

        let v = with(|v| {
            v["rooms"][0]["capture_blocked"] = json!({ "agent": "gemini", "state": "unset" });
        });
        let idx = RoomsIndex::parse(v).unwrap();
        assert_eq!(idx.rooms[0].capture_blocked, None);
        assert!(serde_json::to_value(&idx.rooms[0])
            .unwrap()
            .get("capture_blocked")
            .is_none());
    }

    #[test]
    fn unknown_fields_are_ignored_for_forward_compat() {
        let v = with(|v| {
            v["future"] = json!(1);
            v["rooms"][0]["extra"] = json!("x");
        });
        assert!(RoomsIndex::parse(v).is_ok());
    }

    #[test]
    fn nullable_fields_may_be_absent() {
        let v = with(|v| {
            v["rooms"][1].as_object_mut().unwrap().remove("state");
            v["rooms"][1].as_object_mut().unwrap().remove("last_ts");
        });
        assert!(RoomsIndex::parse(v).is_ok());
    }

    #[test]
    fn invalid_indexes_are_refused() {
        let long = "x".repeat(65);
        let many: Vec<Value> = (0..201)
            .map(|i| json!({"room": {"kind": "session", "machine": "mx_0123456789abcdef", "session": format!("s{i}")}, "title": "t"}))
            .collect();
        let cases = [
            with(|v| v["v"] = json!(2)),
            with(|v| v["machine"] = json!("mx_nothex")),
            with(|v| v["machine_label"] = json!("")),
            with(|v| v["machine_label"] = json!(long)),
            with(|v| v["machine_label"] = json!("a\nb")),
            with(|v| v["role"] = json!("middle")),
            with(|v| v["role"] = json!("sub")),
            with(|v| v["followers"] = json!(["nope"])),
            with(|v| v["rooms"][0]["room"]["machine"] = json!("mx_aaaaaaaaaaaaaaaa")),
            with(|v| v["rooms"][1]["room"]["session"] = json!("bad id")),
            with(|v| v["rooms"] = json!(many)),
            with(|v| v["rooms"][0]["context_pct"] = json!(300)),
        ];
        for (i, c) in cases.into_iter().enumerate() {
            assert!(RoomsIndex::parse(c).is_err(), "case {i}");
        }
    }

    #[test]
    fn agent_and_context_tokens_are_optional_and_round_trip_when_set() {
        let idx = RoomsIndex::parse(fixture()).unwrap();
        assert_eq!(
            (idx.rooms[0].agent.clone(), idx.rooms[0].context_tokens),
            (None, None)
        );
        let on = with(|v| {
            v["rooms"][1]["agent"] = json!("claude-code");
            v["rooms"][1]["context_tokens"] = json!(64_600);
        });
        let idx = RoomsIndex::parse(on.clone()).unwrap();
        assert_eq!(idx.rooms[1].agent.as_deref(), Some("claude-code"));
        assert_eq!(idx.rooms[1].context_tokens, Some(64_600));
        assert_eq!(serde_json::to_value(&idx).unwrap(), on);
    }

    #[test]
    fn a_long_or_control_agent_is_refused() {
        for agent in ["x".repeat(65), "a\nb".into(), String::new()] {
            let v = with(|v| v["rooms"][1]["agent"] = json!(agent));
            assert!(RoomsIndex::parse(v).is_err(), "{agent:?}");
        }
    }

    #[test]
    fn switch_capability_requires_session_and_bounded_catalog() {
        let valid = with(|v| {
            v["rooms"][1]["agent"] = json!("codex");
            v["rooms"][1]["model"] = json!("default");
            v["rooms"][1]["switch_available"] = json!(true);
            v["switch_models"] = json!({"codex":["default","gpt-6.2"]});
        });
        let parsed = RoomsIndex::parse(valid).unwrap();
        assert!(parsed.rooms[1].switch_available);
        assert_eq!(parsed.switch_models["codex"].len(), 2);
        let manager = with(|v| v["rooms"][0]["switch_available"] = json!(true));
        assert!(RoomsIndex::parse(manager).is_err());
        let bad_model = with(|v| v["switch_models"] = json!({"codex":["bad:model"]}));
        assert!(RoomsIndex::parse(bad_model).is_err());
        let dash_model = with(|v| v["switch_models"] = json!({"codex":["--flag"]}));
        assert!(RoomsIndex::parse(dash_model).is_err());
        let bad_room_model = with(|v| {
            v["rooms"][1]["agent"] = json!("codex");
            v["rooms"][1]["model"] = json!("bad:model");
            v["rooms"][1]["switch_available"] = json!(true);
        });
        assert!(RoomsIndex::parse(bad_room_model).is_err());
        let missing_model = with(|v| {
            v["rooms"][1]["agent"] = json!("codex");
            v["rooms"][1]["switch_available"] = json!(true);
        });
        assert!(RoomsIndex::parse(missing_model).is_err());
        let custom_agent = with(|v| {
            v["rooms"][1]["agent"] = json!("custom-agent");
            v["rooms"][1]["model"] = json!("default");
            v["rooms"][1]["switch_available"] = json!(true);
        });
        assert!(RoomsIndex::parse(custom_agent).is_err());
    }

    #[test]
    fn a_sub_without_followers_is_valid_and_a_top_without_followers_too() {
        let sub = with(|v| {
            v["role"] = json!("sub");
            v.as_object_mut().unwrap().remove("followers");
        });
        assert!(RoomsIndex::parse(sub).is_ok());
        let top = with(|v| {
            v.as_object_mut().unwrap().remove("followers");
        });
        assert!(RoomsIndex::parse(top).is_ok());
    }

    #[test]
    fn the_activity_flag_defaults_to_false_and_round_trips_when_set() {
        let idx = RoomsIndex::parse(fixture()).unwrap();
        assert!(!idx.activity);
        assert!(fixture().get("activity").is_none());
        let on = with(|v| v["activity"] = json!(true));
        let idx = RoomsIndex::parse(on.clone()).unwrap();
        assert!(idx.activity);
        assert_eq!(serde_json::to_value(&idx).unwrap(), on);
    }

    #[test]
    fn the_blob_flag_defaults_to_false_and_round_trips_when_set() {
        let idx = RoomsIndex::parse(fixture()).unwrap();
        assert!(!idx.blob);
        assert!(fixture().get("blob").is_none());
        let on = with(|v| v["blob"] = json!(true));
        let idx = RoomsIndex::parse(on.clone()).unwrap();
        assert!(idx.blob);
        assert_eq!(serde_json::to_value(&idx).unwrap(), on);
    }

    #[test]
    fn the_terminal_input_flag_defaults_to_false_and_round_trips_when_set() {
        let idx = RoomsIndex::parse(fixture()).unwrap();
        assert!(!idx.terminal_input);
        assert!(fixture().get("terminal_input").is_none());
        let on = with(|v| v["terminal_input"] = json!(true));
        let idx = RoomsIndex::parse(on.clone()).unwrap();
        assert!(idx.terminal_input);
        assert_eq!(serde_json::to_value(&idx).unwrap(), on);
    }

    #[test]
    fn the_session_rename_flag_defaults_to_false_and_round_trips_when_set() {
        let idx = RoomsIndex::parse(fixture()).unwrap();
        assert!(!idx.session_rename);
        assert!(fixture().get("session_rename").is_none());
        let on = with(|v| v["session_rename"] = json!(true));
        let idx = RoomsIndex::parse(on.clone()).unwrap();
        assert!(idx.session_rename);
        assert_eq!(serde_json::to_value(&idx).unwrap(), on);
    }

    #[test]
    fn the_session_interrupt_flag_defaults_to_false_and_round_trips_when_set() {
        let idx = RoomsIndex::parse(fixture()).unwrap();
        assert!(!idx.session_interrupt);
        assert!(fixture().get("session_interrupt").is_none());
        let on = with(|v| v["session_interrupt"] = json!(true));
        let idx = RoomsIndex::parse(on.clone()).unwrap();
        assert!(idx.session_interrupt);
        assert_eq!(serde_json::to_value(&idx).unwrap(), on);
    }

    #[test]
    fn the_session_lifecycle_flag_defaults_to_false_and_round_trips_when_set() {
        let idx = RoomsIndex::parse(fixture()).unwrap();
        assert!(!idx.session_lifecycle);
        assert!(fixture().get("session_lifecycle").is_none());
        let on = with(|v| v["session_lifecycle"] = json!(true));
        let idx = RoomsIndex::parse(on.clone()).unwrap();
        assert!(idx.session_lifecycle);
        assert_eq!(serde_json::to_value(&idx).unwrap(), on);
    }

    #[test]
    fn the_session_ctrl_flag_defaults_to_false_and_round_trips_when_set() {
        let idx = RoomsIndex::parse(fixture()).unwrap();
        assert!(!idx.session_ctrl);
        assert!(fixture().get("session_ctrl").is_none());
        let on = with(|v| v["session_ctrl"] = json!(true));
        let idx = RoomsIndex::parse(on.clone()).unwrap();
        assert!(idx.session_ctrl);
        assert_eq!(serde_json::to_value(&idx).unwrap(), on);
    }

    #[test]
    fn the_folders_flag_defaults_to_false_and_round_trips_when_set() {
        let idx = RoomsIndex::parse(fixture()).unwrap();
        assert!(!idx.folders);
        assert!(fixture().get("folders").is_none());
        let on = with(|v| v["folders"] = json!(true));
        let idx = RoomsIndex::parse(on.clone()).unwrap();
        assert!(idx.folders);
        assert_eq!(serde_json::to_value(&idx).unwrap(), on);
    }

    #[test]
    fn terminal_draft_validates_and_round_trips_on_room_entries() {
        let valid = with(|v| {
            v["rooms"][1]["terminal_draft"] = json!({
                "text": "partial prompt",
                "fingerprint": "0123456789abcdef",
                "clearable": true
            });
        });
        let idx = RoomsIndex::parse(valid.clone()).unwrap();
        assert_eq!(
            idx.rooms[1]
                .terminal_draft
                .as_ref()
                .map(|d| d.text.as_str()),
            Some("partial prompt")
        );
        assert_eq!(serde_json::to_value(&idx).unwrap(), valid);

        let bad = with(|v| {
            v["rooms"][1]["terminal_draft"] = json!({
                "text": "partial prompt",
                "fingerprint": "0123456789abcdef",
                "truncated": true,
                "clearable": true
            });
        });
        assert!(RoomsIndex::parse(bad).is_err());
    }

    #[test]
    fn open_questions_validate_round_trip_and_reject_overflow() {
        let valid = with(|v| {
            v["rooms"][1]["questions"] = json!([
                {
                    "id": "0123456789ab",
                    "text": "Should I deploy now?",
                    "asked_s": 1700000000
                }
            ]);
        });
        let idx = RoomsIndex::parse(valid.clone()).unwrap();
        assert_eq!(idx.rooms[1].questions.len(), 1);
        assert_eq!(idx.rooms[1].questions[0].text, "Should I deploy now?");
        assert_eq!(serde_json::to_value(&idx).unwrap(), valid);

        let overflow = with(|v| {
            let many: Vec<_> = (0..=limits::MAX_OPEN_QUESTIONS)
                .map(|i| {
                    json!({
                        "id": format!("{i:012x}"),
                        "text": format!("Question {i}?"),
                        "asked_s": 1700000000
                    })
                })
                .collect();
            v["rooms"][1]["questions"] = json!(many);
        });
        assert!(RoomsIndex::parse(overflow).is_err());
    }

    #[test]
    fn active_dialog_validates_round_trips_and_rejects_malformed() {
        let valid = with(|v| {
            v["rooms"][1]["active_dialog"] = json!({
                "dialog_id": "0123456789abcdef",
                "title": "Bash command · from the general-purpose agent",
                "body": "rm -rf ./tmp/x",
                "warning": "Dangerous rm operation",
                "question": "Do you want to proceed?",
                "options": [
                    { "index": 0, "key": "1", "label": "Yes", "selected": true },
                    { "index": 1, "key": "2", "label": "No" }
                ],
                "cancelable": true,
                "dangerous": true
            });
        });
        let idx = RoomsIndex::parse(valid.clone()).unwrap();
        assert_eq!(
            idx.rooms[1]
                .active_dialog
                .as_ref()
                .map(|d| d.dialog_id.as_str()),
            Some("0123456789abcdef")
        );
        assert_eq!(serde_json::to_value(&idx).unwrap(), valid);

        let bad = with(|v| {
            v["rooms"][1]["active_dialog"] = json!({
                "dialog_id": "not-hex",
                "title": "Bash",
                "question": "Proceed?",
                "options": [{ "index": 0, "key": "1", "label": "Yes" }]
            });
        });
        assert!(RoomsIndex::parse(bad).is_err());
    }

    #[test]
    fn switch_model_allows_display_labels_with_spaces_and_parens() {
        let valid = with(|v| {
            v["rooms"][1]["agent"] = json!("agy");
            v["rooms"][1]["model"] = json!("Gemini 4 Neon (Medium)");
            v["rooms"][1]["switch_available"] = json!(true);
            v["rooms"][1]["switch_bypass"] = json!(true);
            v["switch_models"] = json!({"codex":["default","gpt-6.2"]});
        });
        let idx = RoomsIndex::parse(valid.clone()).unwrap();
        assert!(idx.rooms[1].switch_available);
        assert!(idx.rooms[1].switch_bypass);
        assert_eq!(
            idx.rooms[1].model.as_deref(),
            Some("Gemini 4 Neon (Medium)")
        );
        assert_eq!(serde_json::to_value(&idx).unwrap(), valid);

        let spaced_target = with(|v| {
            v["switch_models"] = json!({"codex":["Gemini 4 Neon (Medium)"]});
        });
        assert!(RoomsIndex::parse(spaced_target).is_err());
    }

    #[test]
    fn limit_hit_round_trips_and_malformed_is_dropped() {
        let valid = with(|v| {
            v["rooms"][1]["limit_hit"] = json!({
                "line": "5-hour limit reached · resets 3pm",
                "at_ms": 1700000000000u64
            });
        });
        let idx = RoomsIndex::parse(valid.clone()).unwrap();
        assert_eq!(
            idx.rooms[1].limit_hit.as_ref().map(|h| h.line.as_str()),
            Some("5-hour limit reached · resets 3pm")
        );
        assert_eq!(serde_json::to_value(&idx).unwrap(), valid);

        let bad = with(|v| {
            v["rooms"][1]["limit_hit"] = json!({
                "line": "bad\ncontrol",
                "at_ms": 1700000000000u64
            });
        });
        let idx = RoomsIndex::parse(bad).unwrap();
        assert_eq!(idx.rooms[1].limit_hit, None);
    }

    #[test]
    fn handoff_from_round_trips_and_malformed_is_dropped() {
        let valid = with(|v| {
            v["rooms"][1]["handoff_from"] = json!("s_prev12345");
        });
        let idx = RoomsIndex::parse(valid.clone()).unwrap();
        assert_eq!(idx.rooms[1].handoff_from.as_deref(), Some("s_prev12345"));
        assert_eq!(serde_json::to_value(&idx).unwrap(), valid);

        for bad_val in [json!("bad id with spaces"), json!(12345), json!("")] {
            let bad = with(|v| {
                v["rooms"][1]["handoff_from"] = bad_val;
            });
            let idx = RoomsIndex::parse(bad).unwrap();
            assert_eq!(idx.rooms[1].handoff_from, None);
        }
    }
}
