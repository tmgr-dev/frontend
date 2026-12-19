use crate::attach;
use crate::grammar;
use crate::proto::{self, Channel, Request};
use crate::registry::{self, Attached};
use crate::runner::BackendError;
use crate::runs::{
    attach_loop, audit_down, clean_line, deny, failed, pin_refusal, with_backend, Access,
    ATTACH_MAX, DEFAULT_SIZE,
};
use crate::worker::{say, Conn, State, Step};
use serde_json::{json, Map, Value};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tmgr_ipc::api::limits::{MAX_COLS, MAX_ROWS, MAX_SHELL_COMMAND};
use tmgr_ipc::api::{Origin, SessionInfo, SessionKind, ShellCreateParams, StateKind};
use tmgr_ipc::proto::ServerMsg;
use zeroize::Zeroizing;

const MAX_CWD: usize = 4096;
const NAME_MAX: usize = 64;

pub(crate) fn is_shell(s: &SessionInfo) -> bool {
    s.kind == Some(SessionKind::Shell)
}

pub(crate) fn still_allowed(conn: &Conn, generation: u64) -> bool {
    matches!(conn.current_gen(), Ok(Ok((s, g))) if s.allow_shell && g == generation)
}

pub(crate) fn forward(
    chan: &mut dyn Channel,
    session: &str,
    msg: ServerMsg,
) -> Result<bool, String> {
    match msg {
        ServerMsg::ProgramStatus(p) => Ok(match attach::guard_program_status(p, session) {
            Some(p) => say(chan, attach::encode_program_status(&p)),
            None => true,
        }),
        ServerMsg::ShellState(p) => Ok(match attach::guard_shell_push(p, session) {
            Some(p) => say(chan, attach::encode_shell_state(&p)),
            None => true,
        }),
        other => crate::runs::forward(chan, session, other),
    }
}

fn refused(conn: &Conn, id: Option<u64>, code: &str, reason: &str, message: &str) -> Step {
    let fact = json!({
        "link": conn.name,
        "fp": conn.fingerprint,
        "ip": conn.client.to_string(),
        "reason": reason,
    });
    if conn.note("worker.shell_refused", fact).is_err() {
        return audit_down();
    }
    Step::Reply(proto::error(id, code, message))
}

fn shell_off(conn: &Conn, id: Option<u64>) -> Step {
    let leader = if grammar::link_name(conn.name).is_ok() {
        conn.name
    } else {
        "<leader>"
    };
    let msg = format!(
        "remote shells are off for this link; on this machine run: tmgr link scope {leader} --allow-shell"
    );
    refused(conn, id, "shell_disabled", "shell_off", &msg)
}

fn bad(conn: &Conn, method: &str, id: Option<u64>, why: &str) -> Step {
    deny(conn, method, json!({}), id, "invalid_params", why)
}

fn view(s: &SessionInfo) -> Value {
    let mut v = json!({
        "id": s.id,
        "name": clean_line(&s.name, NAME_MAX),
        "kind": "shell",
        "cwd": clean_line(&s.cwd, MAX_CWD),
        "state": {
            "kind": s.state.kind,
            "since_ms": s.state.since_ms,
            "detail": s.state.detail.as_deref().map(|d| clean_line(d, 200)),
            "exit_code": s.state.exit_code,
        },
        "created_ms": s.created_ms,
        "cols": s.cols,
        "rows": s.rows,
    });
    if let Some(state) = s.shell.clone().map(attach::guard_shell_state) {
        v["shell"] = serde_json::to_value(state).unwrap_or(Value::Null);
    }
    v
}

fn object(params: Value) -> Result<Map<String, Value>, &'static str> {
    match params {
        Value::Object(m) => Ok(m),
        Value::Null => Ok(Map::new()),
        _ => Err("params must be an object"),
    }
}

fn only(obj: &Map<String, Value>, allowed: &[&str]) -> Result<(), &'static str> {
    if obj.keys().all(|k| allowed.contains(&k.as_str())) {
        Ok(())
    } else {
        Err("unknown parameter")
    }
}

fn session_id(obj: &Map<String, Value>) -> Result<String, &'static str> {
    obj.get("session")
        .and_then(Value::as_str)
        .filter(|s| grammar::token(s, 64) && !s.contains('/'))
        .map(str::to_string)
        .ok_or("invalid session id")
}

fn dimension(obj: &Map<String, Value>, key: &str, default: u16, max: u16) -> Result<u16, String> {
    match obj.get(key) {
        None => Ok(default),
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=u64::from(max)).contains(n))
            .map(|n| n as u16)
            .ok_or_else(|| format!("{key} is out of range")),
    }
}

fn printable(s: &str) -> bool {
    !s.chars().any(char::is_control) && attach::is_clean(s)
}

struct Create {
    params: ShellCreateParams,
    pin: Zeroizing<String>,
}

fn take_pin(obj: &mut Map<String, Value>) -> Result<Zeroizing<String>, String> {
    match obj.remove("pin") {
        None | Some(Value::Null) => Ok(Zeroizing::new(String::new())),
        Some(Value::String(s)) => Ok(Zeroizing::new(s)),
        Some(_) => Err("pin must be a string".into()),
    }
}

fn parse_create(obj: &mut Map<String, Value>) -> Result<Create, String> {
    let pin = take_pin(obj)?;
    let obj = &*obj;
    only(obj, &["cwd", "command", "name", "cols", "rows"]).map_err(str::to_string)?;
    let text = |key: &str| match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{key} must be a string")),
    };
    let cwd = text("cwd")?
        .filter(|c| c.starts_with('/') && c.len() <= MAX_CWD && printable(c))
        .ok_or("cwd must be an absolute path")?;
    let command = text("command")?;
    if command
        .as_deref()
        .is_some_and(|c| c.len() > MAX_SHELL_COMMAND || c.chars().any(char::is_control))
    {
        return Err("command must be at most 4096 bytes without control characters".into());
    }
    let name = text("name")?;
    if name
        .as_deref()
        .is_some_and(|n| n.is_empty() || n.chars().count() > NAME_MAX || !printable(n))
    {
        return Err("name must be 1 to 64 printable characters".into());
    }
    Ok(Create {
        params: ShellCreateParams {
            cwd: cwd.into(),
            command,
            name,
            cols: dimension(obj, "cols", DEFAULT_SIZE.0, MAX_COLS)?,
            rows: dimension(obj, "rows", DEFAULT_SIZE.1, MAX_ROWS)?,
            origin: None,
        },
        pin,
    })
}

fn ours(conn: &Conn, s: &SessionInfo, current: &Origin) -> bool {
    s.origin
        .as_ref()
        .is_some_and(|o| o.link == conn.name && o.generation == current.generation)
}

fn owned_shell(
    conn: &Conn,
    st: &mut State,
    id: Option<u64>,
    method: &str,
    session: &str,
    origin: &Origin,
) -> Result<SessionInfo, Step> {
    let args = json!({"session": session});
    let listed = with_backend(conn, st, true, None, |b| b.shell_list(origin))
        .map_err(|e| failed(conn, method, args.clone(), id, &e))?;
    let Some(found) = listed.into_iter().find(|s| s.id == session) else {
        return Err(deny(conn, method, args, id, "not_found", "no such shell"));
    };
    if !is_shell(&found) || !ours(conn, &found, origin) {
        return Err(refused(
            conn,
            id,
            "forbidden",
            "not_owner",
            "this link did not create that shell",
        ));
    }
    Ok(found)
}

pub(crate) fn shell_method(
    conn: &Conn,
    st: &mut State,
    chan: &mut dyn Channel,
    req: &mut Request,
) -> Step {
    let id = Some(req.id);
    let params = std::mem::take(&mut req.params);
    let method = req.method.as_str();
    st.upload = None;
    let (scope, generation) = match conn.current_gen() {
        Ok(Ok(v)) => v,
        Ok(Err(reason)) => {
            let _ = conn.record(method, json!({}), "rejected", reason);
            return Step::Close(proto::error(
                id,
                "revoked",
                "this link is no longer trusted",
            ));
        }
        Err(_) => return Step::Close(proto::error(id, "unavailable", "request refused")),
    };
    if !scope.allow_shell {
        return shell_off(conn, id);
    }
    let origin = Origin {
        link: conn.name.to_string(),
        generation,
    };
    let mut obj = match object(params) {
        Ok(o) => o,
        Err(why) => return bad(conn, method, id, why),
    };
    match method {
        "shell.list" => list(conn, st, id, &obj, &origin),
        "shell.create" => create(conn, st, id, &mut obj, origin),
        "shell.kill" => kill(conn, st, id, &obj, &origin),
        _ => attach_shell(conn, st, chan, id, &obj, &origin),
    }
}

fn list(
    conn: &Conn,
    st: &mut State,
    id: Option<u64>,
    obj: &Map<String, Value>,
    origin: &Origin,
) -> Step {
    let method = "shell.list";
    if let Err(why) = only(obj, &[]) {
        return bad(conn, method, id, why);
    }
    if conn.record(method, json!({}), "accepted", "").is_err() {
        return audit_down();
    }
    match with_backend(conn, st, true, None, |b| b.shell_list(origin)) {
        Err(e) => failed(conn, method, json!({}), id, &e),
        Ok(listed) => {
            let shells: Vec<Value> = listed
                .iter()
                .filter(|s| {
                    is_shell(s) && s.state.kind != StateKind::Exited && ours(conn, s, origin)
                })
                .map(view)
                .collect();
            Step::Reply(proto::ok(id, json!({"shells": shells})))
        }
    }
}

fn create(
    conn: &Conn,
    st: &mut State,
    id: Option<u64>,
    obj: &mut Map<String, Value>,
    origin: Origin,
) -> Step {
    let method = "shell.create";
    let Create { mut params, pin } = match parse_create(obj) {
        Ok(c) => c,
        Err(why) => return bad(conn, method, id, &why),
    };
    let args = json!({
        "cwd": clean_line(&params.cwd.to_string_lossy(), MAX_CWD),
        "name": params.name.as_deref().map(|n| clean_line(n, NAME_MAX)),
        "cols": params.cols,
        "rows": params.rows,
    });
    if pin.is_empty() {
        return refused(
            conn,
            id,
            "pin_required",
            "pin_required",
            "the follower PIN is needed to open a shell",
        );
    }
    match crate::pin::verify_strong(conn.paths, &pin) {
        Ok(verdict) => {
            if let Some((word, message)) = pin_refusal(verdict) {
                let (code, reason) = match word {
                    "unset" => ("pin_required", "pin_unset"),
                    "locked" => ("pin_locked", "pin_locked"),
                    _ => ("pin_invalid", "pin_wrong"),
                };
                return refused(conn, id, code, reason, &message);
            }
        }
        Err(_) => {
            return refused(
                conn,
                id,
                "internal",
                "pin_error",
                "the follower PIN cannot be checked",
            )
        }
    }
    drop(pin);
    let generation = match conn.current_gen() {
        Ok(Ok((fresh, generation))) if fresh.allow_shell => generation,
        Ok(Ok(_)) => return shell_off(conn, id),
        Ok(Err(reason)) => {
            let _ = conn.record(method, args, "rejected", reason);
            return Step::Close(proto::error(
                id,
                "revoked",
                "this link is no longer trusted",
            ));
        }
        Err(_) => return Step::Close(proto::error(id, "unavailable", "request refused")),
    };
    let origin = Origin {
        generation,
        ..origin
    };
    params.origin = Some(origin.clone());
    if conn.record(method, args.clone(), "accepted", "").is_err() {
        return audit_down();
    }
    static CREATING: Mutex<()> = Mutex::new(());
    let serial = CREATING.lock().unwrap_or_else(PoisonError::into_inner);
    let before: Vec<String> = match with_backend(conn, st, false, None, |b| b.shell_list(&origin)) {
        Ok(l) => l.into_iter().map(|s| s.id).collect(),
        Err(e) => return failed(conn, method, args, id, &e),
    };
    let created = with_backend(conn, st, false, None, |b| b.shell_create(&params));
    if let Err(BackendError::Unavailable(_) | BackendError::Protocol(_)) = &created {
        reconcile_lost_create(conn, st, &origin, &before);
    }
    drop(serial);
    let info = match created {
        Ok(i) => i,
        Err(BackendError::Busy) => {
            return failed(
                conn,
                method,
                args,
                id,
                &BackendError::Refused {
                    code: "busy".into(),
                    message: "the follower's runner is busy; try again".into(),
                },
            )
        }
        Err(BackendError::Refused { code, .. }) if code == "limit" => {
            return refused(
                conn,
                id,
                "limit",
                "limit",
                "the follower has too many shells open; close one and retry",
            )
        }
        Err(e) => return failed(conn, method, args, id, &e),
    };
    let stop = |st: &mut State| {
        let deadline = Instant::now() + CONTAIN_WAIT;
        let killed = with_backend(conn, st, false, Some(deadline), |b| {
            b.shell_kill(&info.id, "kill", &origin)
        });
        if killed.is_err() || !confirm_exit(conn, st, &info.id, &origin, deadline) {
            eprintln!(
                "tmgr worker: shell {} could not be confirmed closed after an audit failure",
                info.id
            );
        }
    };
    if !is_shell(&info) {
        stop(st);
        return Step::Reply(proto::error(
            id,
            "internal",
            "the runner did not create a shell",
        ));
    }
    let fact = json!({
        "link": conn.name,
        "fp": conn.fingerprint,
        "ip": conn.client.to_string(),
        "session": info.id,
        "cwd": clean_line(&info.cwd, MAX_CWD),
        "created": true,
    });
    if conn.note("worker.shell_open", fact).is_err() {
        stop(st);
        return audit_down();
    }
    Step::Reply(proto::ok(id, view(&info)))
}

const CONTAIN_WAIT: Duration = Duration::from_secs(2);
const CONTAIN_POLL: Duration = Duration::from_millis(50);

fn exit_confirmed(listed: &[SessionInfo], id: &str, still_current: bool) -> bool {
    still_current
        && listed
            .iter()
            .find(|s| s.id == id)
            .is_none_or(|s| s.state.kind == StateKind::Exited)
}

fn reconcile_lost_create(conn: &Conn, st: &mut State, origin: &Origin, before: &[String]) {
    let deadline = Instant::now() + CONTAIN_WAIT;
    let Ok(listed) = with_backend(conn, st, false, Some(deadline), |b| b.shell_list(origin)) else {
        eprintln!("tmgr worker: a shell may have been created but could not be reconciled");
        return;
    };
    for s in listed
        .iter()
        .filter(|s| is_shell(s) && !before.contains(&s.id) && s.state.kind != StateKind::Exited)
    {
        let killed = with_backend(conn, st, false, Some(deadline), |b| {
            b.shell_kill(&s.id, "kill", origin)
        });
        if killed.is_err() || !confirm_exit(conn, st, &s.id, origin, deadline) {
            eprintln!(
                "tmgr worker: shell {} could not be confirmed closed after a lost create reply",
                s.id
            );
        }
    }
}

fn confirm_exit(conn: &Conn, st: &mut State, id: &str, origin: &Origin, deadline: Instant) -> bool {
    loop {
        let listed = with_backend(conn, st, false, Some(deadline), |b| b.shell_list(origin));
        if let Ok(l) = listed {
            if exit_confirmed(&l, id, still_allowed(conn, origin.generation)) {
                return true;
            }
        }
        if Instant::now() >= deadline || !still_allowed(conn, origin.generation) {
            return false;
        }
        std::thread::sleep(CONTAIN_POLL.min(deadline.saturating_duration_since(Instant::now())));
    }
}

fn kill(
    conn: &Conn,
    st: &mut State,
    id: Option<u64>,
    obj: &Map<String, Value>,
    origin: &Origin,
) -> Step {
    let method = "shell.kill";
    if let Err(why) = only(obj, &["session", "force"]) {
        return bad(conn, method, id, why);
    }
    let session = match session_id(obj) {
        Ok(s) => s,
        Err(why) => return bad(conn, method, id, why),
    };
    let force = match obj.get("force") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return bad(conn, method, id, "force must be a boolean"),
    };
    if let Err(step) = owned_shell(conn, st, id, method, &session, origin) {
        return step;
    }
    let args = json!({"session": session, "force": force});
    if conn.record(method, args.clone(), "accepted", "").is_err() {
        return audit_down();
    }
    let signal = if force { "kill" } else { "hup" };
    match with_backend(conn, st, false, None, |b| {
        b.shell_kill(&session, signal, origin)
    }) {
        Ok(()) => Step::Reply(proto::ok(id, json!({"id": session, "signal": signal}))),
        Err(e) => failed(conn, method, args, id, &e),
    }
}

fn attach_shell(
    conn: &Conn,
    st: &mut State,
    chan: &mut dyn Channel,
    id: Option<u64>,
    obj: &Map<String, Value>,
    origin: &Origin,
) -> Step {
    let method = "shell.attach";
    if let Err(why) = only(obj, &["session", "cols", "rows"]) {
        return bad(conn, method, id, why);
    }
    let session = match session_id(obj) {
        Ok(s) => s,
        Err(why) => return bad(conn, method, id, why),
    };
    let size = match (
        dimension(obj, "cols", DEFAULT_SIZE.0, MAX_COLS),
        dimension(obj, "rows", DEFAULT_SIZE.1, MAX_ROWS),
    ) {
        (Ok(c), Ok(r)) => (c, r),
        (Err(why), _) | (_, Err(why)) => return bad(conn, method, id, &why),
    };
    let found = match owned_shell(conn, st, id, method, &session, origin) {
        Ok(s) => s,
        Err(step) => return step,
    };
    let args = json!({"session": session});
    if found.state.kind == StateKind::Exited {
        return deny(
            conn,
            method,
            args,
            id,
            "not_running",
            "the shell has exited",
        );
    }
    let marker = |attached: Option<Attached>| {
        registry::set_attached(conn.paths, conn.name, conn.enrollment, attached)
    };
    let mark = Attached {
        run: session.clone(),
        input: true,
        remote: false,
        bypass: false,
        shell: true,
    };
    if marker(Some(mark)).is_err() {
        let _ = marker(None);
        return deny(
            conn,
            method,
            args,
            id,
            "unavailable",
            "cannot record the attach",
        );
    }
    if !still_allowed(conn, origin.generation) {
        let _ = marker(None);
        return shell_off(conn, id);
    }
    let mut stream = match with_backend(conn, st, true, None, |b| {
        b.shell_attach(&session, Some(size), origin)
    }) {
        Ok(s) => s,
        Err(e) => {
            let _ = marker(None);
            return failed(conn, method, args, id, &e);
        }
    };
    let opened = json!({
        "link": conn.name,
        "fp": conn.fingerprint,
        "ip": conn.client.to_string(),
        "session": session,
        "cwd": clean_line(&found.cwd, MAX_CWD),
        "created": false,
    });
    if conn.note("worker.shell_open", opened).is_err() {
        stream.detach();
        let _ = marker(None);
        return audit_down();
    }
    if !say(
        chan,
        proto::ok(id, json!({"session": session, "input": true})),
    ) {
        stream.detach();
        let _ = marker(None);
        return Step::Done;
    }
    chan.extend_deadline(ATTACH_MAX);
    let started = Instant::now();
    let access = Access {
        owned: true,
        bypass: false,
        input: true,
        remote: false,
        shell: true,
        generation: origin.generation,
    };
    let (why, stats) = attach_loop(conn, st, chan, stream.as_mut(), &session, &access);
    stream.detach();
    let _ = marker(None);
    let ended = conn.note(
        "worker.shell_end",
        json!({
            "link": conn.name,
            "session": session,
            "reason": clean_line(&why, 200),
            "duration_ms": started.elapsed().as_millis() as u64,
            "input_bytes": stats.bytes,
        }),
    );
    if let Err(e) = ended {
        eprintln!(
            "tmgr worker: could not record worker.shell_end for {session}: {}",
            clean_line(&e.to_string(), 200)
        );
    }
    Step::Done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_is_moved_out_of_the_request_map() {
        let mut obj = match json!({"cwd":"/tmp","pin":"1234-pin"}) {
            Value::Object(m) => m,
            _ => unreachable!(),
        };
        let c = parse_create(&mut obj).unwrap();
        assert_eq!(c.pin.as_str(), "1234-pin");
        assert!(!obj.contains_key("pin"));
        let mut bad = match json!({"cwd":"relative","pin":"1234-pin"}) {
            Value::Object(m) => m,
            _ => unreachable!(),
        };
        assert!(parse_create(&mut bad).is_err());
        assert!(!bad.contains_key("pin"));
    }

    #[test]
    fn an_absent_shell_confirms_the_exit_only_while_the_origin_is_current() {
        let live: SessionInfo = serde_json::from_value(json!({
            "id": "s_abcdefghij", "name": "shell", "argv": ["sh"], "cwd": "/",
            "state": {"kind": "working", "since_ms": 1},
            "created_ms": 1, "cols": 80, "rows": 24, "shim_pid": 1, "child_pid": 2,
            "kind": "shell",
        }))
        .unwrap();
        assert!(exit_confirmed(&[], "s_abcdefghij", true));
        assert!(!exit_confirmed(&[], "s_abcdefghij", false));
        assert!(!exit_confirmed(&[live], "s_abcdefghij", true));
    }
}
