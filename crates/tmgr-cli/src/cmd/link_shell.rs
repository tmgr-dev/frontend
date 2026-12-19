use crate::cli_link::ShellArgs;
use serde_json::{json, Map, Value};
use std::io::{Read, Write};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tmgr_core::config::{self, Config};
use tmgr_core::creds::Backend;
use tmgr_ipc::api::limits::MAX_SHELLS;
use tmgr_ipc::proto::valid_session_id;
use tmgr_link::attach::{self, Outgoing};
use tmgr_link::leader::{self, Client};
use tmgr_link::proto::{read_frame, write_frame, Reply, MAX_FRAME};
use tmgr_link::store::Paths;
use zeroize::Zeroize;

const PING_EVERY: Duration = Duration::from_secs(15);

#[derive(Debug, PartialEq)]
enum Op {
    List,
    Create(Secret),
    Attach(Map<String, Value>),
    Kill(Map<String, Value>),
}

#[derive(Debug, PartialEq, Default)]
struct Secret(Map<String, Value>);

fn wipe(m: &mut Map<String, Value>) {
    if let Some(Value::String(pin)) = m.get_mut("pin") {
        pin.zeroize();
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

fn take(obj: &mut Map<String, Value>, keys: &[&str]) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    for k in keys {
        if let Some(v) = obj.remove(*k) {
            out.insert((*k).to_string(), v);
        }
    }
    match obj.keys().next() {
        Some(extra) => {
            wipe(&mut out);
            Err(format!("unknown field {:?}", attach::clean_text(extra)))
        }
        None => Ok(out),
    }
}

fn parse_op(bytes: &[u8]) -> Result<Op, String> {
    let Value::Object(mut obj) = serde_json::from_slice(bytes).map_err(|_| "not valid JSON")?
    else {
        return Err("the first frame must be an object".into());
    };
    let parsed = parse_fields(&mut obj);
    wipe(&mut obj);
    parsed
}

fn parse_fields(obj: &mut Map<String, Value>) -> Result<Op, String> {
    let op = obj
        .remove("op")
        .and_then(|v| v.as_str().map(str::to_string))
        .ok_or("the first frame needs an op")?;
    Ok(match op.as_str() {
        "list" => {
            take(obj, &[])?;
            Op::List
        }
        "create" => Op::Create(Secret(take(
            obj,
            &["cwd", "command", "name", "cols", "rows", "pin"],
        )?)),
        "attach" => Op::Attach(take(obj, &["session", "cols", "rows"])?),
        "kill" => Op::Kill(take(obj, &["session", "force"])?),
        _ => return Err("unknown op".into()),
    })
}

fn send<W: Write>(w: &mut W, v: &Value) -> bool {
    let bytes = serde_json::to_vec(v).unwrap_or_default();
    write_frame(w, &bytes, MAX_FRAME).is_ok() && w.flush().is_ok()
}

fn err_frame(code: &str, message: &str) -> Value {
    json!({"err": {"code": code, "message": attach::clean_text(message)}})
}

fn unsupported(link: &str) -> Value {
    err_frame(
        "shell_unsupported",
        &format!("Update tmgr on {link} to use remote shells"),
    )
}

fn pre_check(link: &str, hello: &Value) -> Option<Value> {
    let has = |m: &str| {
        hello
            .get("methods")
            .and_then(Value::as_array)
            .is_some_and(|a| a.iter().any(|x| x == m))
    };
    if !has("shell.create") || !has("shell.attach") {
        return Some(unsupported(link));
    }
    let allowed = hello
        .pointer("/scope/allow_shell")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !allowed {
        let leader = hello
            .get("leader_name")
            .and_then(Value::as_str)
            .filter(|s| tmgr_link::grammar::link_name(s).is_ok());
        let msg = match leader {
            Some(l) => format!(
                "Remote shell is off on {link}. On {link}, run: tmgr link scope {l} --allow-shell"
            ),
            None => format!("Remote shell is off on {link}"),
        };
        return Some(err_frame("shell_disabled", &msg));
    }
    if hello.get("shell_supported").and_then(Value::as_bool) != Some(true) {
        return Some(unsupported(link));
    }
    None
}

fn dial(link: &str) -> tmgr_core::error::Result<Client> {
    tmgr_link::grammar::link_name(link)?;
    let paths = Paths::from_env()?;
    let cfg = Config::load(&config::config_dir()?)?;
    let preferred = cfg.credential_store.as_deref().and_then(Backend::parse);
    let cred = leader::credential_store(&paths, preferred);
    let (client, _key) = Client::dial(&paths, &cred, link)?;
    Ok(client)
}

#[derive(Debug, PartialEq, Eq)]
enum Ended {
    Clean,
    Transport,
}

fn pump_down<R: Read, W: Write>(reader: &mut R, out: &mut W, session: &str) -> Ended {
    loop {
        let frame = match read_frame(reader, MAX_FRAME) {
            Ok(Some(f)) => f,
            Ok(None) | Err(_) => return Ended::Transport,
        };
        match attach::relay_shell_frame(&frame, session) {
            Err(_) => return Ended::Transport,
            Ok(None) => {}
            Ok(Some(bytes)) => {
                if write_frame(out, &bytes, MAX_FRAME).is_err() || out.flush().is_err() {
                    return Ended::Transport;
                }
                let closed = serde_json::from_slice::<Value>(&bytes)
                    .ok()
                    .is_some_and(|v| v["type"] == "closed");
                if closed {
                    return Ended::Clean;
                }
            }
        }
    }
}

fn pump_up<R: Read, W: Write>(input: &mut R, to: &Mutex<W>) -> Ended {
    loop {
        let frame = match read_frame(input, MAX_FRAME) {
            Ok(Some(f)) => f,
            Ok(None) => {
                let _ = attach::write_outgoing(&mut *lock(to), &Outgoing::Detach);
                return Ended::Clean;
            }
            Err(_) => return Ended::Transport,
        };
        let Ok(msg) = attach::parse_outgoing(&frame) else {
            continue;
        };
        let detach = msg == Outgoing::Detach;
        if attach::write_outgoing(&mut *lock(to), &msg).is_err() {
            return Ended::Transport;
        }
        if detach {
            return Ended::Clean;
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn stream(mut client: Client, session: &str) -> i32 {
    let Ok((mut reader, writer)) = client.take_stream() else {
        return 1;
    };
    let writer = Arc::new(Mutex::new(writer));
    let (tx, rx) = mpsc::channel::<Ended>();
    {
        let (tx, session) = (tx.clone(), session.to_string());
        std::thread::spawn(move || {
            let mut out = std::io::stdout();
            let _ = tx.send(pump_down(&mut reader, &mut out, &session));
        });
    }
    {
        let (tx, writer) = (tx.clone(), Arc::clone(&writer));
        std::thread::spawn(move || {
            let _ = tx.send(pump_up(&mut std::io::stdin(), &writer));
        });
    }
    {
        let writer = Arc::clone(&writer);
        std::thread::spawn(move || loop {
            std::thread::sleep(PING_EVERY);
            if attach::write_outgoing(&mut *lock(&writer), &Outgoing::Ping).is_err() {
                return;
            }
        });
    }
    let code = match rx.recv() {
        Ok(Ended::Clean) => 0,
        _ => 1,
    };
    drop(client);
    code
}

fn session_of(v: &Value) -> Option<String> {
    v.get("id")
        .and_then(Value::as_str)
        .filter(|id| valid_session_id(id))
        .map(str::to_string)
}

fn vet_reply(
    method: &str,
    requested: Option<&str>,
    result: &mut Value,
) -> Result<(), &'static str> {
    let drop_origin = |v: &mut Value| {
        if let Value::Object(m) = v {
            m.remove("origin");
        }
    };
    match method {
        "shell.list" => {
            let Some(shells) = result.get_mut("shells").and_then(Value::as_array_mut) else {
                return Err("the follower sent a malformed shell list");
            };
            shells.retain(|s| session_of(s).is_some());
            shells.truncate(MAX_SHELLS);
            shells.iter_mut().for_each(drop_origin);
        }
        "shell.create" => {
            if session_of(result).is_none() {
                return Err("the follower sent no valid session id");
            }
            drop_origin(result);
        }
        "shell.attach" => {
            let echoed = result.get("session").and_then(Value::as_str);
            if echoed.is_none() || echoed != requested {
                return Err("the follower answered for another session");
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn run(args: &ShellArgs) -> i32 {
    let mut stdout = std::io::stdout();
    let mut first = match read_frame(&mut std::io::stdin(), MAX_FRAME) {
        Ok(Some(f)) => f,
        _ => return 1,
    };
    let parsed = parse_op(&first);
    first.zeroize();
    let op = match parsed {
        Ok(op) => op,
        Err(why) => {
            send(&mut stdout, &err_frame("invalid_params", &why));
            return 1;
        }
    };
    let link = args.name.as_str();
    let mut client = match dial(link) {
        Ok(c) => c,
        Err(e) => {
            send(&mut stdout, &err_frame("link_error", &e.message));
            return 1;
        }
    };
    let gated = matches!(op, Op::Create(_) | Op::Attach(_));
    if gated {
        match client.hello() {
            Ok(hello) => {
                if let Some(refusal) = pre_check(link, &hello) {
                    send(&mut stdout, &refusal);
                    return 0;
                }
            }
            Err(e) => {
                send(&mut stdout, &err_frame("link_error", &e.message));
                return 1;
            }
        }
    }
    let (method, mut params) = match op {
        Op::List => ("shell.list", Map::new()),
        Op::Kill(p) => ("shell.kill", p),
        Op::Attach(p) => ("shell.attach", p),
        Op::Create(mut s) => ("shell.create", std::mem::take(&mut s.0)),
    };
    let creating = method == "shell.create";
    let size: Map<String, Value> = ["cols", "rows"]
        .iter()
        .filter_map(|k| params.get(*k).map(|v| ((*k).to_string(), v.clone())))
        .collect();
    let requested = params
        .get("session")
        .and_then(Value::as_str)
        .map(str::to_string);
    let reply = client.call(method, Value::Object(std::mem::take(&mut params)));
    let reply = match reply {
        Ok(r) => r,
        Err(e) => {
            send(&mut stdout, &err_frame("link_error", &e.message));
            return 1;
        }
    };
    let result = match reply {
        Reply::Err { code, message } => {
            send(&mut stdout, &err_frame(&code, &message));
            return 0;
        }
        Reply::Ok(mut v) => {
            attach::clean_value(&mut v);
            if let Err(why) = vet_reply(method, requested.as_deref(), &mut v) {
                send(&mut stdout, &err_frame("internal", why));
                return 1;
            }
            v
        }
    };
    let session = match method {
        "shell.attach" => result
            .get("session")
            .and_then(Value::as_str)
            .map(str::to_string),
        "shell.create" => {
            if !send(&mut stdout, &json!({"ok": result})) {
                return 1;
            }
            session_of(&result)
        }
        _ => {
            send(&mut stdout, &json!({"ok": result}));
            return 0;
        }
    };
    let Some(session) = session else {
        send(
            &mut stdout,
            &err_frame("internal", "the follower sent no session id"),
        );
        return 1;
    };
    if creating {
        let mut p = Map::new();
        p.insert("session".into(), json!(session));
        p.extend(size);
        match client.call("shell.attach", Value::Object(p)) {
            Ok(Reply::Ok(mut v)) => {
                attach::clean_value(&mut v);
                if let Err(why) = vet_reply("shell.attach", Some(&session), &mut v) {
                    send(&mut stdout, &err_frame("internal", why));
                    return 1;
                }
            }
            Ok(Reply::Err { code, message }) => {
                send(&mut stdout, &err_frame(&code, &message));
                return 0;
            }
            Err(e) => {
                send(&mut stdout, &err_frame("link_error", &e.message));
                return 1;
            }
        }
    }
    stream(client, &session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn framed(items: &[Value]) -> Vec<u8> {
        let mut out = Vec::new();
        for v in items {
            write_frame(&mut out, &serde_json::to_vec(v).unwrap(), MAX_FRAME).unwrap();
        }
        out
    }

    fn frames(bytes: Vec<u8>) -> Vec<Value> {
        let mut c = Cursor::new(bytes);
        let mut out = Vec::new();
        while let Ok(Some(f)) = read_frame(&mut c, MAX_FRAME) {
            out.push(serde_json::from_slice(&f).unwrap());
        }
        out
    }

    #[test]
    fn the_first_frame_is_one_strict_op() {
        let p = |v: Value| parse_op(&serde_json::to_vec(&v).unwrap());
        assert_eq!(p(json!({"op":"list"})), Ok(Op::List));
        assert!(matches!(
            p(json!({"op":"create","cwd":"/tmp","cols":80,"rows":24,"pin":"x"})),
            Ok(Op::Create(m)) if m.0.len() == 4 && m.0.contains_key("pin")
        ));
        assert!(matches!(
            p(json!({"op":"kill","session":"s","force":true})),
            Ok(Op::Kill(_))
        ));
        assert!(p(json!({"op":"list","x":1})).is_err());
        assert!(p(json!({"op":"attach","session":"s","pin":"x"})).is_err());
        assert!(p(json!({"op":"nope"})).is_err());
        assert!(p(json!({"cwd":"/"})).is_err());
        assert!(parse_op(b"[]").is_err());
    }

    #[test]
    fn an_attach_reply_must_name_the_requested_session() {
        let mut ok = json!({"session":"s_abcdefghij","input":true});
        assert!(vet_reply("shell.attach", Some("s_abcdefghij"), &mut ok).is_ok());
        let mut other = json!({"session":"s_abcdefghik"});
        assert!(vet_reply("shell.attach", Some("s_abcdefghij"), &mut other).is_err());
        let mut none = json!({"input":true});
        assert!(vet_reply("shell.attach", Some("s_abcdefghij"), &mut none).is_err());
    }

    #[test]
    fn create_and_list_replies_carry_only_valid_session_ids_and_no_origin() {
        let mut bad = json!({"id":"../etc","kind":"shell"});
        assert!(vet_reply("shell.create", None, &mut bad).is_err());
        let mut good = json!({"id":"s_abcdefghij","origin":{"link":"x","generation":1}});
        assert!(vet_reply("shell.create", None, &mut good).is_ok());
        assert!(good.get("origin").is_none());
        let mut list = json!({"shells":[
            {"id":"s_abcdefghij","origin":{"link":"x"}},
            {"id":"nope"},
            {"name":"no id"}
        ]});
        assert!(vet_reply("shell.list", None, &mut list).is_ok());
        assert_eq!(list["shells"], json!([{"id":"s_abcdefghij"}]));
        let mut shape = json!({"shells":"x"});
        assert!(vet_reply("shell.list", None, &mut shape).is_err());
        let mut many =
            json!({"shells": (0..40).map(|_| json!({"id":"s_abcdefghij"})).collect::<Vec<_>>()});
        vet_reply("shell.list", None, &mut many).unwrap();
        assert_eq!(many["shells"].as_array().unwrap().len(), MAX_SHELLS);
    }

    #[test]
    fn a_pin_in_a_refused_first_frame_is_not_kept() {
        let bytes =
            serde_json::to_vec(&json!({"op":"create","cwd":"/","pin":"secret","extra":1})).unwrap();
        assert!(parse_op(&bytes).is_err());
        let mut m = Map::new();
        m.insert("pin".into(), json!("secret"));
        let mut s = Secret(m);
        wipe(&mut s.0);
        assert_eq!(s.0["pin"], json!(""));
    }

    #[test]
    fn a_refusal_comes_before_any_pin_is_sent() {
        let ok = json!({"methods":["shell.create","shell.attach"],"scope":{"allow_shell":true},"shell_supported":true});
        assert!(pre_check("lap", &ok).is_none());
        let mut off = ok.clone();
        off["scope"]["allow_shell"] = json!(false);
        assert_eq!(
            pre_check("lap", &off).unwrap()["err"]["code"],
            "shell_disabled"
        );
        off["leader_name"] = json!("macbook");
        assert_eq!(
            pre_check("lap", &off).unwrap()["err"]["message"],
            "Remote shell is off on lap. On lap, run: tmgr link scope macbook --allow-shell"
        );
        let mut old = ok.clone();
        old["shell_supported"] = json!(false);
        let e = pre_check("lap", &old).unwrap();
        assert_eq!(e["err"]["code"], "shell_unsupported");
        assert_eq!(
            e["err"]["message"],
            "Update tmgr on lap to use remote shells"
        );
        let ancient = json!({"methods":["hello"],"scope":{}});
        assert_eq!(
            pre_check("lap", &ancient).unwrap()["err"]["code"],
            "shell_unsupported"
        );
    }

    #[test]
    fn follower_frames_are_revalidated_and_unknown_ones_dropped() {
        let input = framed(&[
            json!({"type":"mystery"}),
            json!({"type":"pong"}),
            json!({"type":"notice","text":"a\u{1b}b"}),
            json!({"type":"program_status","session":"s_1","records":[{"state":"working","updated_ms":1,"progress":250}]}),
            json!({"type":"program_status","session":"s_other","records":[]}),
            json!({"type":"shell_state","session":"s_1","integration":true,"at_prompt":true,"cwd":"/a\u{7}"}),
            json!({"type":"closed","reason":"done"}),
            json!({"type":"pong"}),
        ]);
        let mut out = Vec::new();
        assert_eq!(
            pump_down(&mut Cursor::new(input), &mut out, "s_1"),
            Ended::Clean
        );
        let got = frames(out);
        let kinds: Vec<&str> = got.iter().map(|v| v["type"].as_str().unwrap()).collect();
        assert_eq!(
            kinds,
            ["pong", "notice", "program_status", "shell_state", "closed"]
        );
        assert_eq!(got[1]["text"], "a?b");
        assert_eq!(got[2]["records"][0]["progress"], 100);
        assert_eq!(got[3]["cwd"], "/a?");
    }

    #[test]
    fn shell_state_suggestions_survive_when_safe_and_are_dropped_when_not() {
        let sug = |c: &str| json!({"line":"git ch","completion":c,"source":"git","row":0,"col":6});
        let state = |c: &str| json!({"type":"shell_state","session":"s_1","integration":true,"at_prompt":true,"input_line":"git ch","suggest":sug(c)});
        let input = framed(&[
            state("eckout"),
            state("a\u{1b}[2J"),
            state(&"x".repeat(300)),
        ]);
        let mut out = Vec::new();
        assert_eq!(
            pump_down(&mut Cursor::new(input), &mut out, "s_1"),
            Ended::Transport
        );
        let got = frames(out);
        assert_eq!(got.len(), 3);
        assert_eq!(got[0]["suggest"]["completion"], "eckout");
        assert_eq!(got[0]["suggest"]["row"], 0);
        assert!(got[1].get("suggest").is_none());
        assert!(got[2].get("suggest").is_none());
        assert_eq!(got[1]["input_line"], "git ch");
    }

    #[test]
    fn a_malformed_or_cut_stream_is_a_transport_error() {
        let bad = framed(&[json!({"type":"program_status","session":"s_1","records":"x"})]);
        assert_eq!(
            pump_down(&mut Cursor::new(bad), &mut Vec::new(), "s_1"),
            Ended::Transport
        );
        assert_eq!(
            pump_down(&mut Cursor::new(Vec::new()), &mut Vec::new(), "s_1"),
            Ended::Transport
        );
    }

    #[test]
    fn desktop_frames_are_validated_before_they_reach_the_follower() {
        let input = framed(&[
            json!({"type":"input","text":"ls\r"}),
            json!({"type":"evil"}),
            json!({"type":"input","text":"x","extra":1}),
            json!({"type":"resize","cols":0,"rows":10}),
            json!({"type":"resize","cols":100,"rows":30}),
            json!({"type":"scroll","offset":3}),
            json!({"type":"ping"}),
            json!({"type":"detach"}),
            json!({"type":"input","text":"after"}),
        ]);
        let to = Mutex::new(Vec::new());
        assert_eq!(pump_up(&mut Cursor::new(input), &to), Ended::Clean);
        let got = frames(to.into_inner().unwrap());
        let kinds: Vec<&str> = got.iter().map(|v| v["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["input", "resize", "scroll", "ping", "detach"]);
        assert_eq!(got[0]["text"], "ls\r");
    }

    #[test]
    fn closing_the_desktop_side_detaches() {
        let to = Mutex::new(Vec::new());
        assert_eq!(pump_up(&mut Cursor::new(Vec::new()), &to), Ended::Clean);
        let got = frames(to.into_inner().unwrap());
        assert_eq!(got, [json!({"type":"detach"})]);
    }
}
