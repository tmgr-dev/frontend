use crate::api::{ErrorCode, EventMsg, ProgramStatusPush, ScreenPush, ShellStatePush};
use crate::chat::{ChatActivity, ChatPush};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PROTO_VERSION: u32 = 1;

const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

pub fn new_session_id() -> String {
    let mut b = [0u8; 10];
    getrandom::fill(&mut b).expect("system random source");
    let mut s = String::from("s_");
    s.extend(b.iter().map(|x| ALPHABET[(x & 31) as usize] as char));
    s
}

pub fn valid_session_id(s: &str) -> bool {
    match s.strip_prefix("s_") {
        Some(rest) => rest.len() == 10 && rest.bytes().all(|c| ALPHABET.contains(&c)),
        None => false,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub proto: u32,
    #[serde(default)]
    pub client: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub pid: u32,
    #[serde(default)]
    pub nonce_c: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_dir: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Challenge {
    pub nonce_s: String,
    pub proof_s: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Auth {
    pub proof_c: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    pub proto: u32,
    pub runner_version: String,
    #[serde(default)]
    pub caps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: ErrorCode,
    pub message: String,
}

/// Handshake messages on the main socket, in both directions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Handshake {
    Hello(Hello),
    Challenge(Challenge),
    Auth(Auth),
    Welcome(Welcome),
    Error(ErrorBody),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err: Option<ErrorBody>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resize {
    pub session: String,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scroll {
    pub session: String,
    pub offset: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Focus {
    pub session: String,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attention {
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default = "yes")]
    pub window: bool,
}

/// Client to server JSON messages after the handshake. Input travels as a binary
/// frame with `TAG_INPUT`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Request(Request),
    Resize(Resize),
    Scroll(Scroll),
    Focus(Focus),
    Attention(Attention),
    Detach,
}

/// Server to client JSON messages. `Screen` and `Event` carry JSON objects
/// (`ScreenPush`, `EventMsg`); a `type` this build does not know decodes to
/// `Unknown` and must be ignored.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    Response(Response),
    Screen(Value),
    Event(Value),
    Chat(Value),
    ChatActivity(Value),
    ProgramStatus(ProgramStatusPush),
    ShellState(ShellStatePush),
    Closed {
        reason: String,
    },
    #[serde(other)]
    Unknown,
}

impl ServerMsg {
    pub fn event(&self) -> Option<EventMsg> {
        match self {
            ServerMsg::Event(v) => serde_json::from_value(v.clone()).ok(),
            _ => None,
        }
    }

    pub fn chat(&self) -> Option<ChatPush> {
        match self {
            ServerMsg::Chat(v) => serde_json::from_value(v.clone()).ok(),
            _ => None,
        }
    }

    pub fn chat_activity(&self) -> Option<ChatActivity> {
        match self {
            ServerMsg::ChatActivity(v) => serde_json::from_value(v.clone()).ok(),
            _ => None,
        }
    }

    pub fn screen(&self) -> Option<ScreenPush> {
        match self {
            ServerMsg::Screen(v) => serde_json::from_value(v.clone()).ok(),
            _ => None,
        }
    }
}

/// Runner to shim JSON messages. Input is a binary frame with `TAG_INPUT`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToShim {
    Adopt {
        nonce_r: String,
    },
    AdoptAuth {
        proof_r: String,
    },
    Resize {
        cols: u16,
        rows: u16,
    },
    Signal {
        sig: i32,
        #[serde(default)]
        id: u64,
    },
    Reap,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExitInfo {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputCredit {
    pub received_bytes: u64,
    pub received_frames: u64,
    pub queued_bytes: u64,
    pub queued_frames: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShimHello {
    pub pid: u32,
    pub child_pid: u32,
    pub started_at_ms: u64,
    #[serde(default)]
    pub exit: Option<ExitInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd_dev: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd_ino: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<InputCredit>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stat {
    pub fg_pgid: Option<i32>,
    pub fg_cpu_ns: Option<u64>,
    pub fg_waiting_tty: Option<bool>,
}

/// Shim to runner JSON messages. Output is a binary frame with `TAG_OUTPUT`,
/// the ring replay one with `TAG_REPLAY`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromShim {
    AdoptChallenge {
        nonce_sh: String,
        proof_sh: String,
    },
    Hello(ShimHello),
    Stat(Stat),
    Exited(ExitInfo),
    InputDropped {
        bytes: u64,
    },
    InputCredit(InputCredit),
    SignalAck {
        sig: i32,
        delivered: bool,
        #[serde(default)]
        id: u64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hello_config_dir_is_optional_in_both_directions() {
        let old: Hello = serde_json::from_value(json!({"proto": 1, "nonce_c": "n"})).unwrap();
        assert_eq!(old.config_dir, None);
        let v = serde_json::to_value(&old).unwrap();
        assert!(v.get("config_dir").is_none());
        let new: Hello =
            serde_json::from_value(json!({"proto": 1, "config_dir": "/x/tmgr"})).unwrap();
        assert_eq!(new.config_dir.as_deref(), Some("/x/tmgr"));
    }

    #[test]
    fn chat_activity_has_the_flat_shape_and_old_clients_decode_it_as_unknown() {
        use crate::chat::{ActivityState, RoomRef};
        let activity = ChatActivity {
            v: 1,
            room: RoomRef::manager("mx_0123456789abcdef"),
            state: ActivityState::Working,
            current: Some("Bash: ls".into()),
            used: vec!["Read: a.rs".into()],
            calls: Vec::new(),
        };
        let wire = serde_json::to_value(ServerMsg::ChatActivity(
            serde_json::to_value(&activity).unwrap(),
        ))
        .unwrap();
        assert_eq!(wire["type"], "chat_activity");
        assert_eq!(wire["state"], "working");
        assert_eq!(wire["current"], "Bash: ls");
        assert_eq!(wire["used"], json!(["Read: a.rs"]));
        let back: ServerMsg = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(back.chat_activity(), Some(activity));
        assert_eq!(back.chat(), None);
        let mut idle = wire;
        idle["state"] = json!("idle");
        idle["current"] = Value::Null;
        let back: ServerMsg = serde_json::from_value(idle).unwrap();
        assert_eq!(back.chat_activity().unwrap().state, ActivityState::Idle);
    }

    #[test]
    fn chat_activity_calls_are_optional_in_both_directions() {
        use crate::chat::ToolCall;
        let old = json!({"v": 1, "room": {"kind": "manager", "machine": "mx_0123456789abcdef"},
            "state": "working", "current": null, "used": []});
        let decoded: ChatActivity = serde_json::from_value(old).unwrap();
        assert!(decoded.calls.is_empty());
        let wire = serde_json::to_value(&decoded).unwrap();
        assert!(wire.get("calls").is_none());
        let mut new = wire;
        new["calls"] = json!([{"name": "Bash", "summary": "ls", "future": 1}]);
        new["extra"] = json!(true);
        let decoded: ChatActivity = serde_json::from_value(new).unwrap();
        assert_eq!(
            decoded.calls,
            vec![ToolCall {
                n: 0,
                name: "Bash".into(),
                summary: "ls".into(),
                result: None,
                diff: None,
                running: false,
                error: false
            }]
        );
    }

    #[test]
    fn a_chat_push_has_the_flat_shape_and_old_clients_decode_it_as_unknown() {
        use crate::chat::{Author, AuthorKind, ChatMessage, ChatPush, MessageKind, RoomRef};
        let message = ChatMessage {
            secret_drop: None,
            artifact: None,
            dialog_ref: None,
            poll: None,
            v: 1,
            id: crate::chat::message_id_at(1, [0; 10]),
            room: RoomRef::manager("mx_0123456789abcdef"),
            author: Author {
                kind: AuthorKind::Owner,
                id: "owner".into(),
                machine: None,
                device: None,
                agent: None,
            },
            ts_ms: 1,
            kind: MessageKind::Text,
            body_md: "hi".into(),
            attachments: Vec::new(),
            reply_to: None,
            decision: None,
            session_meta: None,
            user_turn: false,
            mention: None,
        };
        let msg = ServerMsg::Chat(
            serde_json::to_value(ChatPush {
                message: message.clone(),
            })
            .unwrap(),
        );
        let v = serde_json::to_value(&msg).unwrap();
        assert_eq!(v["type"], "chat");
        assert_eq!(v["message"]["body_md"], "hi");
        assert_eq!(
            serde_json::from_value::<ServerMsg>(v.clone())
                .unwrap()
                .chat()
                .unwrap()
                .message,
            message
        );

        #[derive(Deserialize)]
        #[serde(tag = "type", rename_all = "snake_case")]
        enum Old {
            Closed,
            #[serde(other)]
            Unknown,
        }
        assert!(matches!(
            serde_json::from_value::<Old>(v).unwrap(),
            Old::Unknown
        ));
    }

    #[test]
    fn generated_ids_are_valid_and_distinct() {
        let a = new_session_id();
        assert!(valid_session_id(&a), "{a}");
        assert_ne!(a, new_session_id());
    }

    #[test]
    fn id_validation() {
        for ok in ["s_abcdefghij", "s_2345672345"] {
            assert!(valid_session_id(ok), "{ok}");
        }
        for bad in [
            "",
            "s_",
            "s_abcdefghi",
            "s_abcdefghijk",
            "S_abcdefghij",
            "s_ABCDEFGHIJ",
            "s_abcdefgh10",
            "s_abcdefgh1j",
            "../abcdefghij",
            "s_../..//..",
            "x_abcdefghij",
            "s_abcdefghi\n",
        ] {
            assert!(!valid_session_id(bad), "{bad}");
        }
    }

    #[test]
    fn wire_shapes() {
        let v = serde_json::to_value(ClientMsg::Detach).unwrap();
        assert_eq!(v, json!({"type": "detach"}));
        let v = serde_json::to_value(ServerMsg::Response(Response {
            id: 3,
            ok: Some(json!({"a": 1})),
            err: None,
        }))
        .unwrap();
        assert_eq!(v, json!({"type": "response", "id": 3, "ok": {"a": 1}}));
        let m: ToShim = serde_json::from_value(json!({"type": "signal", "sig": 15})).unwrap();
        assert_eq!(m, ToShim::Signal { sig: 15, id: 0 });
        let h = FromShim::Hello(ShimHello {
            pid: 1,
            child_pid: 2,
            started_at_ms: 3,
            exit: None,
            cwd_dev: Some(4),
            cwd_ino: None,
            input: None,
        });
        let back: FromShim = serde_json::from_value(serde_json::to_value(&h).unwrap()).unwrap();
        assert_eq!(back, h);
        assert!(serde_json::to_value(&h).unwrap().get("input").is_none());
        let credit = InputCredit {
            received_bytes: 5,
            received_frames: 2,
            queued_bytes: 3,
            queued_frames: 1,
        };
        let h = FromShim::Hello(ShimHello {
            pid: 1,
            child_pid: 2,
            started_at_ms: 3,
            exit: None,
            cwd_dev: None,
            cwd_ino: None,
            input: Some(credit),
        });
        let v = serde_json::to_value(&h).unwrap();
        assert_eq!(v["input"]["queued_bytes"], 3);
        assert_eq!(serde_json::from_value::<FromShim>(v).unwrap(), h);
        let old: FromShim = serde_json::from_value(
            json!({"type": "hello", "pid": 1, "child_pid": 2, "started_at_ms": 3}),
        )
        .unwrap();
        assert!(matches!(
            old,
            FromShim::Hello(ShimHello { input: None, .. })
        ));
        let c = FromShim::InputCredit(credit);
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(
            v,
            json!({"type": "input_credit", "received_bytes": 5, "received_frames": 2,
                   "queued_bytes": 3, "queued_frames": 1})
        );
        assert_eq!(serde_json::from_value::<FromShim>(v).unwrap(), c);
        let e = ServerMsg::Event(json!({"session": "s_abcdefghij", "state": "working"}));
        let back: ServerMsg = serde_json::from_value(serde_json::to_value(&e).unwrap()).unwrap();
        assert_eq!(back, e);
    }

    #[test]
    fn program_status_and_shell_state_pushes_decode_and_unknown_stays_unknown() {
        let m: ServerMsg = serde_json::from_value(json!({"type":"program_status","session":"s_1",
            "records":[{"state":"working","updated_ms":1}]}))
        .unwrap();
        assert!(matches!(&m, ServerMsg::ProgramStatus(p) if p.records.len() == 1));
        let m: ServerMsg = serde_json::from_value(json!({"type":"shell_state","session":"s_1",
            "integration":true,"at_prompt":true,"cwd":"/a"}))
        .unwrap();
        assert!(matches!(&m, ServerMsg::ShellState(p) if p.session == "s_1" && p.state.at_prompt));
        let wire = serde_json::to_value(&m).unwrap();
        assert_eq!(wire["type"], "shell_state");
        assert_eq!(wire["cwd"], "/a");
        let u: ServerMsg = serde_json::from_value(json!({"type":"from_the_future","x":1})).unwrap();
        assert_eq!(u, ServerMsg::Unknown);
    }
}
