use crate::attach::{self, Outgoing};
use crate::ownership::{RunRecord, Runs};
use crate::paste;
use crate::proto::{self, Channel, Poll, Request};
use crate::registry::{self, Attached};
use crate::runner::{AttachRecv, AttachSession, Backend, BackendError};
use crate::scope::{self, canonical_repo, is_bypass_session, Scope};
use crate::taskref::format_ref;
use crate::worker::{say, Conn, RunTitle, State, Step, Upload};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::{Duration, Instant};
use tmgr_ipc::api::{EventMsg, Origin, RunCreateReq, ScreenPush, SessionInfo, StateKind};
use tmgr_ipc::proto::ServerMsg;

pub const ATTACH_MAX: Duration = Duration::from_secs(3600);
pub(crate) const ATTACH_IDLE: Duration = Duration::from_secs(45);
pub(crate) const TICK: Duration = Duration::from_secs(1);
pub(crate) const INPUT_MSGS_PER_SEC: u32 = 100;
pub(crate) const INPUT_BYTES_PER_SEC: usize = 64 * 1024;
pub(crate) const DEFAULT_SIZE: (u16, u16) = (120, 40);
pub const BUSY_BUDGET: Duration = Duration::from_secs(10);
pub const BUSY_PAUSE: Duration = Duration::from_millis(500);
pub const BUSY_ATTEMPT_MAX: Duration = Duration::from_secs(6);
const BUSY_MARGIN: Duration = Duration::from_millis(1500);
const HALT_STEP: Duration = Duration::from_secs(3);

pub(crate) fn audit_down() -> Step {
    Step::Close(proto::error(None, "audit_unavailable", "request refused"))
}

pub(crate) fn deny(
    conn: &Conn,
    method: &str,
    args: Value,
    id: Option<u64>,
    code: &str,
    reason: &str,
) -> Step {
    if conn.record(method, args, "rejected", reason).is_err() {
        return audit_down();
    }
    Step::Reply(proto::error(id, code, reason))
}

pub(crate) fn backend_reply(id: Option<u64>, e: &BackendError) -> Vec<u8> {
    match e {
        BackendError::Unavailable(why) if why == "runner not installed" => {
            proto::error(id, "not_available", "runner not installed")
        }
        BackendError::Unavailable(_) => proto::error(id, "not_available", "runner not running"),
        BackendError::NotFound => proto::error(id, "not_found", "no such run"),
        BackendError::NotRunning => proto::error(id, "not_running", "the run is not running"),
        BackendError::Busy => proto::error(id, "busy", "the agent is not reading its input"),
        BackendError::Refused { code, .. } if code == "limit" => proto::error(
            id,
            "limit",
            "runner session limit reached; clean up exited runs on the follower",
        ),
        BackendError::Refused { code, message } => {
            let code = if code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                code.as_str()
            } else {
                "refused"
            };
            proto::error(id, code, &tmgr_core::text::truncate_chars(message, 500).0)
        }
        BackendError::Protocol(_) => {
            proto::error(id, "internal", "the runner sent an unexpected reply")
        }
    }
}

pub(crate) fn failed(
    conn: &Conn,
    method: &str,
    args: Value,
    id: Option<u64>,
    e: &BackendError,
) -> Step {
    let reason = tmgr_core::text::truncate_chars(&e.to_string(), 200).0;
    if conn.record(method, args, "failed", &reason).is_err() {
        return audit_down();
    }
    Step::Reply(backend_reply(id, e))
}

pub(crate) fn with_backend<T>(
    conn: &Conn,
    st: &mut State,
    retry: bool,
    deadline: Option<Instant>,
    mut f: impl FnMut(&mut dyn Backend) -> Result<T, BackendError>,
) -> Result<T, BackendError> {
    for attempt in 0..2 {
        if st.backend.is_none() {
            st.backend = Some((conn.rt.connect)(deadline)?);
        }
        let Some(b) = st.backend.as_mut() else {
            continue;
        };
        b.set_deadline(deadline);
        match f(b.as_mut()) {
            Err(BackendError::Unavailable(_)) if retry && attempt == 0 => st.backend = None,
            other => {
                if matches!(other, Err(BackendError::Unavailable(_))) {
                    st.backend = None;
                }
                return other;
            }
        }
    }
    Err(BackendError::Unavailable("runner not running".into()))
}

pub(crate) fn clean_line(s: &str, max: usize) -> String {
    attach::clean_text(&tmgr_core::text::truncate_chars(s, max).0)
}

fn view(s: &SessionInfo, rec: Option<&RunRecord>, title: Option<&RunTitle>) -> Value {
    let mut v = json!({
        "id": s.id,
        "name": clean_line(&s.name, 64),
        "agent": s.profile,
        "state": {
            "kind": s.state.kind,
            "since_ms": s.state.since_ms,
            "detail": s.state.detail.as_deref().map(|d| clean_line(d, 200)),
            "exit_code": s.state.exit_code,
        },
        "created_ms": s.created_ms,
        "task": s
            .task
            .as_ref()
            .map(format_ref)
            .or_else(|| rec.map(|r| r.task.clone()))
            .filter(|t| !t.is_empty()),
        "persona": rec.and_then(|r| r.persona.clone()),
        "model": rec.and_then(|r| r.model.clone()),
    });
    if rec.is_none() {
        v["via"] = json!("remote_control");
    }
    if let Some(t) = title.filter(|t| !t.text.is_empty()) {
        v["title"] = json!(clean_line(&t.text, 64));
        if t.auto {
            v["title_auto"] = json!(true);
        }
    }
    v
}

struct Reach {
    owned: bool,
    bypass: bool,
}

pub(crate) fn reports_modes(st: &State) -> bool {
    st.backend.as_ref().is_some_and(|b| b.reports_modes())
}

fn resolve(
    conn: &Conn,
    st: &mut State,
    id: Option<u64>,
    method: &str,
    args: &Value,
    run: &str,
    scope: &Scope,
) -> Result<Reach, Step> {
    let hidden = || deny(conn, method, args.clone(), id, "not_found", "no such run");
    let Some(owned) = owned(conn, run) else {
        return Err(Step::Close(proto::error(
            id,
            "unavailable",
            "request refused",
        )));
    };
    if !owned && !scope.remote_control {
        return Err(hidden());
    }
    if !scope.remote_control {
        return Ok(Reach {
            owned,
            bypass: false,
        });
    }
    let listed = with_backend(conn, st, true, None, |b| b.list());
    let found = match &listed {
        Ok(l) => l.iter().find(|s| s.id == run),
        Err(e) if !owned => return Err(failed(conn, method, args.clone(), id, e)),
        Err(_) => None,
    };
    if found.is_some_and(crate::shell::is_shell) {
        return Err(hidden());
    }
    let bypass = found.map_or(owned, is_bypass_session);
    if owned {
        return Ok(Reach { owned, bypass });
    }
    if found.is_none() || !reports_modes(st) || !scope.may_see(false, bypass) {
        return Err(hidden());
    }
    Ok(Reach { owned, bypass })
}

fn run_param(params: &Value) -> String {
    params
        .get("run")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

pub(crate) fn run_method(
    conn: &Conn,
    st: &mut State,
    chan: &mut dyn Channel,
    req: &Request,
    scope: &Scope,
) -> Step {
    let id = Some(req.id);
    let method = req.method.as_str();
    let mut params = req.params.clone();
    if matches!(method, "runs.create" | "runs.start") && scope.repos.len() == 1 {
        if let Value::Object(m) = &mut params {
            m.entry("repo").or_insert_with(|| json!(scope.repos[0]));
        }
    }
    if method != "runs.paste_image" {
        st.upload = None;
    }
    let mut args = scope::audit_args(&params);
    let accepted = match scope::validate_run_method(method, &params, scope, 0) {
        Ok(a) => a,
        Err(r) => return deny(conn, method, args, id, r.code, &r.reason),
    };
    if let (Some(repo), Some(obj)) = (&accepted.repo, args.as_object_mut()) {
        obj.insert("repo_canonical".into(), json!(repo));
    }
    match method {
        "runs.list" => list(conn, st, id, args, scope),
        "runs.get" => get(conn, st, id, args, &run_param(&params), scope),
        "runs.halt" => halt(conn, st, id, args, &run_param(&params), scope),
        "runs.rename" => rename(conn, st, id, args, &params, scope),
        "runs.remove" => remove(conn, st, id, args, &run_param(&params), scope),
        "runs.resume" => revive(conn, st, id, args, &params, Revive::Resume, scope),
        "runs.restart" => revive(conn, st, id, args, &params, Revive::Restart, scope),
        "runs.fork" => revive(conn, st, id, args, &params, Revive::Fork, scope),
        "runs.paste_image" => paste_image(conn, st, id, args, &params, scope),
        "runs.create" => create(conn, st, id, args, &params, accepted.repo, scope),
        "runs.start" => start(conn, st, id, args, &params, accepted.repo, scope),
        _ => attach_open(conn, st, chan, id, args, &params, scope),
    }
}

fn list(conn: &Conn, st: &mut State, id: Option<u64>, args: Value, scope: &Scope) -> Step {
    if conn.record_list(args.clone()).is_err() {
        return audit_down();
    }
    let Ok(mut runs) = Runs::lock(conn.paths) else {
        let _ = conn.record("runs.list", args, "failed", "run store unavailable");
        return Step::Close(proto::error(id, "unavailable", "request refused"));
    };
    let listed = match with_backend(conn, st, true, None, |b| b.list()) {
        Ok(l) => l,
        Err(e) => return failed(conn, "runs.list", args, id, &e),
    };
    if let Ok(store) = crate::store::Store::load(conn.paths) {
        adopt(conn, &mut runs, &listed, &store);
    }
    let existing: Vec<String> = listed.iter().map(|s| s.id.clone()).collect();
    let _ = runs.retain_existing(&existing);
    let modes = reports_modes(st);
    let visible: Vec<(&SessionInfo, Option<RunRecord>)> = listed
        .iter()
        .filter(|s| !crate::shell::is_shell(s))
        .filter(|s| {
            runs.owns(conn.name, conn.enrollment, &s.id)
                || (modes && scope.may_see(false, is_bypass_session(s)))
        })
        .map(|s| {
            let rec = runs
                .get(&s.id)
                .filter(|_| runs.owns(conn.name, conn.enrollment, &s.id))
                .cloned();
            (s, rec)
        })
        .collect();
    drop(runs);
    let sessions: Vec<&SessionInfo> = visible.iter().map(|(s, _)| *s).collect();
    let titles = conn.rt.titles.titles(&sessions);
    let mine: Vec<Value> = visible
        .iter()
        .map(|(s, rec)| view(s, rec.as_ref(), titles.get(&s.id)))
        .collect();
    Step::Reply(proto::ok(id, json!({"runs": mine})))
}

fn adopt(conn: &Conn, runs: &mut Runs, listed: &[SessionInfo], store: &crate::store::Store) {
    for s in listed.iter().filter(|s| !crate::shell::is_shell(s)) {
        let ours = s.origin.as_ref().is_some_and(|o| {
            o.link == conn.name
                && store.enrollment_of(&o.link, o.generation).as_deref() == Some(conn.enrollment)
        });
        if ours && !runs.recorded(&s.id) {
            if conn
                .note("worker.run_adopted", json!({"run": s.id}))
                .is_err()
            {
                return;
            }
            let _ = runs.record(RunRecord {
                run: s.id.clone(),
                link: conn.name.to_string(),
                enrollment: conn.enrollment.to_string(),
                task: s.task.as_ref().map(format_ref).unwrap_or_default(),
                agent: s.profile.clone().unwrap_or_default(),
                persona: None,
                model: None,
                created: crate::now_rfc3339(),
                generation: s.origin.as_ref().map(|o| o.generation),
            });
        }
    }
}

fn owned(conn: &Conn, run: &str) -> Option<bool> {
    Runs::lock(conn.paths)
        .ok()
        .map(|r| r.owns(conn.name, conn.enrollment, run))
}

fn get(
    conn: &Conn,
    st: &mut State,
    id: Option<u64>,
    args: Value,
    run: &str,
    scope: &Scope,
) -> Step {
    let reach = match resolve(conn, st, id, "runs.get", &args, run, scope) {
        Ok(r) => r,
        Err(step) => return step,
    };
    if conn
        .record("runs.get", args.clone(), "accepted", "")
        .is_err()
    {
        return audit_down();
    }
    match with_backend(conn, st, true, None, |b| b.list()) {
        Err(e) => failed(conn, "runs.get", args, id, &e),
        Ok(list) => match list
            .iter()
            .find(|s| s.id == run && !crate::shell::is_shell(s))
        {
            None => Step::Reply(proto::error(id, "not_found", "no such run")),
            Some(s) => {
                let rec = Runs::lock(conn.paths)
                    .ok()
                    .and_then(|r| r.get(run).cloned())
                    .filter(|_| reach.owned);
                Step::Reply(proto::ok(id, view(s, rec.as_ref(), None)))
            }
        },
    }
}

fn wait_exit(b: &mut dyn Backend, run: &str, limit: Duration) -> Result<bool, BackendError> {
    let end = Instant::now() + limit;
    loop {
        let list = b.list()?;
        if list
            .iter()
            .find(|s| s.id == run)
            .is_none_or(|s| s.state.kind == StateKind::Exited)
        {
            return Ok(true);
        }
        if Instant::now() >= end {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub fn stop_run(b: &mut dyn Backend, run: &str) -> Result<&'static str, BackendError> {
    for signal in ["int", "term", "kill"] {
        match b.kill(run, signal) {
            Ok(()) => {}
            Err(BackendError::NotRunning | BackendError::NotFound) => return Ok("already"),
            Err(e) => return Err(e),
        }
        if wait_exit(b, run, HALT_STEP)? {
            return Ok(signal);
        }
    }
    Err(BackendError::Refused {
        code: "conflict".into(),
        message: "the run is still running".into(),
    })
}

fn halt(
    conn: &Conn,
    st: &mut State,
    id: Option<u64>,
    args: Value,
    run: &str,
    scope: &Scope,
) -> Step {
    let reach = match resolve(conn, st, id, "runs.halt", &args, run, scope) {
        Ok(r) => r,
        Err(step) => return step,
    };
    if !matches!(conn.current(), Ok(Ok(s)) if reach.owned || s.controls(reach.bypass)) {
        return deny(conn, "runs.halt", args, id, "not_found", "no such run");
    }
    if conn
        .record("runs.halt", args.clone(), "accepted", "")
        .is_err()
    {
        return audit_down();
    }
    match with_backend(conn, st, false, None, |b| stop_run(b, run)) {
        Ok(signal) => {
            if conn
                .audit
                .append(
                    "worker.run_halted",
                    if reach.owned {
                        json!({"link": conn.name, "run": run, "signal": signal})
                    } else {
                        json!({"link": conn.name, "run": run, "signal": signal, "via": "remote_control"})
                    },
                )
                .is_err()
            {
                return audit_down();
            }
            Step::Reply(proto::ok(
                id,
                json!({"id": run, "signal": signal, "exited": true}),
            ))
        }
        Err(e) => failed(conn, "runs.halt", args, id, &e),
    }
}

fn session_of(
    conn: &Conn,
    st: &mut State,
    run: &str,
    deadline: Option<Instant>,
) -> Result<Option<SessionInfo>, BackendError> {
    let listed = with_backend(conn, st, true, deadline, |b| b.list())?;
    Ok(listed.into_iter().find(|s| s.id == run))
}

fn remove(
    conn: &Conn,
    st: &mut State,
    id: Option<u64>,
    args: Value,
    run: &str,
    scope: &Scope,
) -> Step {
    let method = "runs.remove";
    let reach = match resolve(conn, st, id, method, &args, run, scope) {
        Ok(r) => r,
        Err(step) => return step,
    };
    if !matches!(conn.current(), Ok(Ok(s)) if reach.owned || s.controls(reach.bypass)) {
        return deny(conn, method, args, id, "not_found", "no such run");
    }
    if conn.record(method, args.clone(), "accepted", "").is_err() {
        return audit_down();
    }
    let live = match session_of(conn, st, run, None) {
        Ok(Some(s)) => s.state.kind != StateKind::Exited,
        Ok(None) => return failed(conn, method, args, id, &BackendError::NotFound),
        Err(e) => return failed(conn, method, args, id, &e),
    };
    if live {
        if let Err(e) = with_backend(conn, st, false, None, |b| stop_run(b, run)) {
            return failed(conn, method, args, id, &e);
        }
    }
    match with_backend(conn, st, false, None, |b| b.remove(run)) {
        Ok(()) | Err(BackendError::NotFound) => {}
        Err(e) => return failed(conn, method, args, id, &e),
    }
    let Ok(mut runs) = Runs::lock(conn.paths) else {
        return Step::Close(proto::error(id, "unavailable", "request refused"));
    };
    let _ = runs.forget(run);
    drop(runs);
    let mut fact = json!({"link": conn.name, "run": run});
    if !reach.owned {
        fact["via"] = json!("remote_control");
    }
    if conn.note("worker.run_removed", fact).is_err() {
        return audit_down();
    }
    Step::Reply(proto::ok(id, json!({"id": run, "removed": true})))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Revive {
    Resume,
    Restart,
    Fork,
}

impl Revive {
    fn method(self) -> &'static str {
        match self {
            Revive::Resume => "runs.resume",
            Revive::Restart => "runs.restart",
            Revive::Fork => "runs.fork",
        }
    }

    fn event(self) -> &'static str {
        match self {
            Revive::Resume => "worker.run_resumed",
            Revive::Restart => "worker.run_restarted",
            Revive::Fork => "worker.run_forked",
        }
    }

    fn verb(self) -> &'static str {
        match self {
            Revive::Resume => "resumed",
            Revive::Restart => "restarted",
            Revive::Fork => "forked",
        }
    }
}

const REVIVE_BUSY_TRIES: u32 = 3;

fn revive(
    conn: &Conn,
    st: &mut State,
    id: Option<u64>,
    args: Value,
    params: &Value,
    kind: Revive,
    scope: &Scope,
) -> Step {
    let method = kind.method();
    let run = run_param(params);
    let reach = match resolve(conn, st, id, method, &args, &run, scope) {
        Ok(r) => r,
        Err(step) => return step,
    };
    if !reach.owned {
        return deny(
            conn,
            method,
            args,
            id,
            "forbidden",
            &format!(
                "only runs this link started can be {} over the link",
                kind.verb()
            ),
        );
    }
    let privileged = format!(
        "a bypass or no-sandbox run can be {} only on the machine it runs on",
        kind.verb()
    );
    let size = (
        scope::size_param(params, "cols", DEFAULT_SIZE.0),
        scope::size_param(params, "rows", DEFAULT_SIZE.1),
    );
    let name = string_param(params, "name").map(|n| n.trim().to_string());
    let mut deadline = Instant::now() + BUSY_BUDGET - BUSY_MARGIN;
    if conn.record(method, args.clone(), "accepted", "").is_err() {
        return audit_down();
    }
    let before = match session_of(conn, st, &run, Some(deadline)) {
        Ok(Some(s)) if !crate::shell::is_shell(&s) => s,
        Ok(_) => return deny(conn, method, args, id, "not_found", "no such run"),
        Err(e) => return failed(conn, method, args, id, &e),
    };
    if is_bypass_session(&before) {
        return deny(conn, method, args, id, "forbidden", &privileged);
    }
    if kind == Revive::Restart && before.state.kind != StateKind::Exited {
        let known = Runs::lock(conn.paths)
            .ok()
            .and_then(|r| r.get(&run).cloned());
        let Some(known) = known else {
            return deny(conn, method, args, id, "not_found", "no such run");
        };
        if let Err(r) =
            scope::check_scope(&before.cwd, &known.agent, known.model.as_deref(), scope, 0)
        {
            return deny(conn, method, args, id, r.code, &r.reason);
        }
        match conn.current_gen() {
            Ok(Ok((fresh, _))) if fresh == *scope => {}
            Ok(Ok(_)) => {
                let _ = conn.record(method, args.clone(), "rejected", "scope changed meanwhile");
                return Step::Reply(proto::error(
                    id,
                    "forbidden",
                    "the scope changed, try again",
                ));
            }
            Ok(Err(reason)) => {
                let _ = conn.record(method, args, "rejected", reason);
                return Step::Close(proto::error(
                    id,
                    "revoked",
                    "this link is no longer trusted",
                ));
            }
            Err(_) => return Step::Close(proto::error(id, "unavailable", "request refused")),
        }
        if let Err(e) = with_backend(conn, st, false, None, |b| stop_run(b, &run)) {
            return failed(conn, method, args, id, &e);
        }
        deadline = Instant::now() + BUSY_BUDGET - BUSY_MARGIN;
    }
    let Ok(mut runs) = Runs::lock(conn.paths) else {
        return Step::Close(proto::error(id, "unavailable", "request refused"));
    };
    let (fresh, mut generation) = match conn.current_gen() {
        Ok(Ok(v)) => v,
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
    if fresh != *scope {
        let _ = conn.record(method, args.clone(), "rejected", "scope changed meanwhile");
        return Step::Reply(proto::error(
            id,
            "forbidden",
            "the scope changed, try again",
        ));
    }
    let Some(rec) = runs.get(&run).cloned() else {
        return deny(conn, method, args, id, "not_found", "no such run");
    };
    let listed = match with_backend(conn, st, true, Some(deadline), |b| b.list()) {
        Ok(l) => l,
        Err(e) => return failed(conn, method, args, id, &e),
    };
    let Some(current) = listed.iter().find(|s| s.id == run) else {
        return deny(conn, method, args, id, "not_found", "no such run");
    };
    if is_bypass_session(current) {
        return deny(conn, method, args, id, "forbidden", &privileged);
    }
    let own_slot = u32::from(kind == Revive::Restart && current.state.kind != StateKind::Exited);
    let live = live_count(&listed, &runs, conn.name, conn.enrollment).saturating_sub(own_slot);
    if let Err(r) = scope::check_scope(&current.cwd, &rec.agent, rec.model.as_deref(), &fresh, live)
    {
        return deny(conn, method, args, id, r.code, &r.reason);
    }
    let mut attempts = 0;
    let restored = loop {
        let origin = Origin {
            link: conn.name.to_string(),
            generation,
        };
        let call = |st: &mut State, origin: &Origin| {
            with_backend(conn, st, false, Some(deadline), |b| match kind {
                Revive::Fork => b.fork(&run, origin, name.as_deref(), size.0, size.1),
                _ => b.resume(&run, origin, size.0, size.1),
            })
        };
        let mut result = call(st, &origin);
        if matches!(&result, Err(BackendError::Refused { message, .. }) if message.contains("link changed"))
        {
            if let Ok(Ok((again, newer))) = conn.current_gen() {
                if again == fresh {
                    generation = newer;
                    let origin = Origin {
                        link: conn.name.to_string(),
                        generation,
                    };
                    result = call(st, &origin);
                }
            }
        }
        attempts += 1;
        let retry = kind == Revive::Restart
            && matches!(result, Err(BackendError::Busy))
            && attempts < REVIVE_BUSY_TRIES
            && deadline.saturating_duration_since(Instant::now()) >= BUSY_PAUSE;
        if !retry {
            break result;
        }
        std::thread::sleep(BUSY_PAUSE);
    };
    let restored = match restored {
        Ok(r) => r,
        Err(BackendError::Busy) => {
            if conn
                .record(method, args, "failed", "the run is still busy")
                .is_err()
            {
                return audit_down();
            }
            return Step::Reply(proto::error(
                id,
                "busy",
                "the run is still running or being restored; try again shortly",
            ));
        }
        Err(e) => return failed(conn, method, args, id, &e),
    };
    let info = restored.session;
    let kill = |st: &mut State| {
        let _ = with_backend(conn, st, false, None, |b| b.kill(&info.id, "kill"));
    };
    let record = RunRecord {
        run: info.id.clone(),
        created: crate::now_rfc3339(),
        generation: Some(generation),
        ..rec
    };
    if runs.record(record.clone()).is_err() {
        kill(st);
        return Step::Close(proto::error(id, "internal", "could not record the run"));
    }
    if kind != Revive::Fork {
        let _ = runs.forget(&run);
    }
    let inside = canonical_repo(&info.cwd)
        .map(|c| fresh.repos.iter().any(|r| Path::new(&c).starts_with(r)))
        .unwrap_or(false);
    if !inside {
        kill(st);
        let _ = runs.forget(&info.id);
        let _ = conn.record(
            method,
            args,
            "rejected",
            "the runner placed the run outside the scope",
        );
        return Step::Reply(proto::error(
            id,
            "forbidden",
            "repo is outside the allowed repos",
        ));
    }
    if conn
        .audit
        .append(
            kind.event(),
            json!({
                "link": conn.name,
                "fp": conn.fingerprint,
                "run": info.id,
                "from": run,
                "agent": record.agent,
                "task": record.task,
            }),
        )
        .is_err()
    {
        kill(st);
        return audit_down();
    }
    drop(runs);
    let reply = if kind == Revive::Fork {
        json!({"id": info.id, "from": run})
    } else {
        json!({"id": info.id, "old": run, "resumed": restored.resumed})
    };
    Step::Reply(proto::ok(id, reply))
}

fn input_granted(conn: &Conn, st: &State, reach: &Reach, scope: &Scope) -> bool {
    let grants = if reports_modes(st) {
        scope.may_input(reach.owned, reach.bypass)
    } else {
        reach.owned && scope.allow_attach_input
    };
    grants && matches!(conn.current(), Ok(Ok(s)) if s.may_input(reach.owned, reach.bypass))
}

fn rename(
    conn: &Conn,
    st: &mut State,
    id: Option<u64>,
    args: Value,
    params: &Value,
    scope: &Scope,
) -> Step {
    let method = "runs.rename";
    let run = run_param(params);
    let reach = match resolve(conn, st, id, method, &args, &run, scope) {
        Ok(r) => r,
        Err(step) => return step,
    };
    if !input_granted(conn, st, &reach, scope) {
        return deny(
            conn,
            method,
            args,
            id,
            "forbidden",
            "attach input is not allowed",
        );
    }
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if conn.record(method, args.clone(), "accepted", "").is_err() {
        return audit_down();
    }
    match with_backend(conn, st, false, None, |b| b.rename(&run, &name)) {
        Ok(()) => {
            let mut fact = json!({"link": conn.name, "run": run, "name": name});
            if !reach.owned {
                fact["via"] = json!("remote_control");
            }
            if conn.note("worker.run_renamed", fact).is_err() {
                return audit_down();
            }
            Step::Reply(proto::ok(id, json!({"id": run, "name": name})))
        }
        Err(BackendError::Refused { code, .. }) if code == "conflict" => {
            let clash = with_backend(conn, st, true, None, |b| b.list())
                .map(|list| {
                    let modes = reports_modes(st);
                    list.iter().filter(|s| !crate::shell::is_shell(s)).any(|s| {
                        s.id != run
                            && s.name == name
                            && (owned(conn, &s.id) == Some(true)
                                || (modes && scope.may_see(false, is_bypass_session(s))))
                    })
                })
                .unwrap_or(false);
            let e = if clash {
                BackendError::Refused {
                    code: "conflict".into(),
                    message: "another session already has that name".into(),
                }
            } else {
                BackendError::Refused {
                    code: "refused".into(),
                    message: "that name cannot be used".into(),
                }
            };
            failed(conn, method, args, id, &e)
        }
        Err(e) => failed(conn, method, args, id, &e),
    }
}

fn paste_image(
    conn: &Conn,
    st: &mut State,
    id: Option<u64>,
    mut args: Value,
    params: &Value,
    scope: &Scope,
) -> Step {
    use base64::Engine;
    let method = "runs.paste_image";
    let run = run_param(params);
    let number = |key: &str| params.get(key).and_then(Value::as_u64).unwrap_or(0) as usize;
    let (total, offset) = (number("total"), number("offset"));
    let bracketed = params
        .get("bracketed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if let Value::Object(m) = &mut args {
        m.insert("total".into(), json!(total));
    }
    let reach = match resolve(conn, st, id, method, &args, &run, scope) {
        Ok(r) => r,
        Err(step) => {
            st.upload = None;
            return step;
        }
    };
    if !input_granted(conn, st, &reach, scope) {
        st.upload = None;
        return deny(
            conn,
            method,
            args,
            id,
            "forbidden",
            "attach input is not allowed",
        );
    }
    let data = params.get("data").and_then(Value::as_str).unwrap_or("");
    let chunk = match base64::engine::general_purpose::STANDARD.decode(data) {
        Ok(c) if !c.is_empty() && c.len() <= paste::MAX_CHUNK => c,
        _ => {
            st.upload = None;
            return deny(
                conn,
                method,
                args,
                id,
                "bad_params",
                "data is not a valid chunk",
            );
        }
    };
    if offset == 0 {
        if paste::image_ext(&chunk).is_none() {
            st.upload = None;
            return deny(
                conn,
                method,
                args,
                id,
                "bad_params",
                "not a PNG, JPEG, GIF or WebP image",
            );
        }
        if conn.record(method, args.clone(), "accepted", "").is_err() {
            return audit_down();
        }
        st.upload = Some(Upload {
            run: run.clone(),
            total,
            buf: Vec::with_capacity(total),
        });
    }
    let fits = |u: &Upload| {
        u.run == run && u.total == total && u.buf.len() == offset && offset + chunk.len() <= total
    };
    let Some(up) = st.upload.as_mut().filter(|u| fits(u)) else {
        st.upload = None;
        return deny(
            conn,
            method,
            args,
            id,
            "bad_params",
            "chunk out of sequence",
        );
    };
    up.buf.extend_from_slice(&chunk);
    if up.buf.len() < total {
        let received = up.buf.len();
        return Step::Reply(proto::ok(id, json!({"received": received, "done": false})));
    }
    let image = st.upload.take().map(|u| u.buf).unwrap_or_default();
    let Some(ext) = paste::image_ext(&image) else {
        return deny(
            conn,
            method,
            args,
            id,
            "bad_params",
            "not a PNG, JPEG, GIF or WebP image",
        );
    };
    match with_backend(conn, st, false, None, |b| {
        b.paste_image(&run, &image, ext, bracketed)
    }) {
        Ok(()) => {
            let sha256: String = Sha256::digest(&image)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            let mut fact = json!({
                "link": conn.name,
                "run": run,
                "bytes": image.len(),
                "type": ext,
                "sha256": sha256,
            });
            if !reach.owned {
                fact["via"] = json!("remote_control");
            }
            if conn.note("worker.image_pasted", fact).is_err() {
                return audit_down();
            }
            Step::Reply(proto::ok(
                id,
                json!({"received": image.len(), "done": true}),
            ))
        }
        Err(e) => failed(conn, method, args, id, &e),
    }
}

fn live_count(list: &[SessionInfo], runs: &Runs, link: &str, enrollment: &str) -> u32 {
    list.iter()
        .filter(|s| s.state.kind != StateKind::Exited && runs.owns(link, enrollment, &s.id))
        .count() as u32
}

fn run_name(link: &str, task: &str) -> String {
    tmgr_core::text::truncate_chars(&format!("link-{link}-{task}"), 64).0
}

fn create(
    conn: &Conn,
    st: &mut State,
    id: Option<u64>,
    mut args: Value,
    params: &Value,
    repo: Option<String>,
    scope: &Scope,
) -> Step {
    let method = "runs.create";
    let (Some(repo), Some(task_text), Some(agent)) = (
        repo,
        params.get("task").and_then(Value::as_str),
        params.get("agent").and_then(Value::as_str),
    ) else {
        return deny(conn, method, args, id, "bad_params", "incomplete request");
    };
    let task = match conn.rt.resolver.resolve(task_text) {
        Ok(t) => t,
        Err(why) => return deny(conn, method, args, id, "forbidden", &why),
    };
    if let Some(wanted) = params.get("task_hash").and_then(Value::as_str) {
        match conn.rt.resolver.content_hash(&task) {
            Some(actual) if actual == wanted => {}
            Some(_) => {
                return deny(
                    conn,
                    method,
                    args,
                    id,
                    "forbidden",
                    "the task changed since the leader saw it",
                )
            }
            None => {
                return deny(
                    conn,
                    method,
                    args,
                    id,
                    "forbidden",
                    "the task content cannot be verified on this machine",
                )
            }
        }
    }
    if let Value::Object(m) = &mut args {
        m.insert("task_ref".into(), json!(format_ref(&task)));
        m.insert("mode".into(), json!("default"));
    }
    let start = StartRun {
        method,
        agent,
        repo,
        task: Some(task),
        name: run_name(conn.name, &format_ref(&task)),
        model: string_param(params, "model"),
        persona: string_param(params, "persona"),
    };
    start_run(conn, st, id, args, params, start, scope)
}

fn start(
    conn: &Conn,
    st: &mut State,
    id: Option<u64>,
    mut args: Value,
    params: &Value,
    repo: Option<String>,
    scope: &Scope,
) -> Step {
    let method = "runs.start";
    let (Some(repo), Some(agent)) = (repo, params.get("agent").and_then(Value::as_str)) else {
        return deny(conn, method, args, id, "bad_params", "incomplete request");
    };
    let mut task = None;
    if let Some(task_text) = params.get("task").and_then(Value::as_str) {
        let resolved = match conn.rt.resolver.resolve(task_text) {
            Ok(t) => t,
            Err(why) => return deny(conn, method, args, id, "forbidden", &why),
        };
        if let Some(wanted) = params.get("task_hash").and_then(Value::as_str) {
            match conn.rt.resolver.content_hash(&resolved) {
                Some(actual) if actual == wanted => {}
                Some(_) => {
                    return deny(
                        conn,
                        method,
                        args,
                        id,
                        "forbidden",
                        "the task changed since the leader saw it",
                    )
                }
                None => {
                    return deny(
                        conn,
                        method,
                        args,
                        id,
                        "forbidden",
                        "the task content cannot be verified on this machine",
                    )
                }
            }
        }
        if let Value::Object(m) = &mut args {
            m.insert("task_ref".into(), json!(format_ref(&resolved)));
        }
        task = Some(resolved);
    }
    if let Value::Object(m) = &mut args {
        let mode = if params.get("mode").and_then(Value::as_str) == Some("bypass") {
            "bypass"
        } else {
            "default"
        };
        m.insert("mode".into(), json!(mode));
        m.insert(
            "no_sandbox".into(),
            json!(params.get("no_sandbox").and_then(Value::as_bool) == Some(true)),
        );
    }
    let name = match (string_param(params, "name"), &task) {
        (Some(n), _) => n.trim().to_string(),
        (None, Some(t)) => run_name(conn.name, &format_ref(t)),
        (None, None) => tmgr_core::text::truncate_chars(&format!("link-{}", conn.name), 64).0,
    };
    let start = StartRun {
        method,
        agent,
        repo,
        task,
        name,
        model: string_param(params, "model"),
        persona: string_param(params, "persona"),
    };
    start_run(conn, st, id, args, params, start, scope)
}

fn set_pin_word(args: &mut Value, word: &str) {
    if let Value::Object(m) = args {
        m.insert("pin".into(), json!(word));
    }
}

fn string_param(params: &Value, key: &str) -> Option<String> {
    params.get(key).and_then(Value::as_str).map(str::to_string)
}

struct StartRun<'a> {
    method: &'static str,
    agent: &'a str,
    repo: String,
    task: Option<tmgr_ipc::api::TaskRef>,
    name: String,
    model: Option<String>,
    persona: Option<String>,
}

pub(crate) fn pin_refusal(verdict: crate::pin::Verdict) -> Option<(&'static str, String)> {
    use crate::pin::Verdict;
    match verdict {
        Verdict::Ok => None,
        Verdict::Unset => Some((
            "unset",
            "no PIN is set on this follower; set one there with `tmgr link pin set`".into(),
        )),
        Verdict::Locked => Some((
            "locked",
            "the follower PIN is locked after 5 wrong tries; unlock it there with `tmgr link pin reset`"
                .into(),
        )),
        Verdict::Wrong { left } => Some(("wrong", format!("wrong follower PIN ({left} tries left)"))),
        Verdict::TooShort => Some(("wrong", "the follower PIN is too short".into())),
    }
}

fn start_run(
    conn: &Conn,
    st: &mut State,
    id: Option<u64>,
    mut args: Value,
    params: &Value,
    start: StartRun,
    scope: &Scope,
) -> Step {
    let StartRun {
        method,
        agent,
        repo,
        task,
        name,
        model,
        persona,
    } = start;
    let deadline = Instant::now() + BUSY_BUDGET - BUSY_MARGIN;
    if conn.record(method, args.clone(), "accepted", "").is_err() {
        return audit_down();
    }
    let Ok(mut runs) = Runs::lock(conn.paths) else {
        return Step::Close(proto::error(id, "unavailable", "request refused"));
    };
    let (fresh, generation) = match conn.current_gen() {
        Ok(Ok(v)) => v,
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
    if fresh != *scope {
        let _ = conn.record(method, args.clone(), "rejected", "scope changed meanwhile");
        return Step::Reply(proto::error(
            id,
            "forbidden",
            "the scope changed, try again",
        ));
    }
    let mut listed = match with_backend(conn, st, true, Some(deadline), |b| b.list()) {
        Ok(l) => l,
        Err(e) => return failed(conn, method, args, id, &e),
    };
    if let Ok(store) = crate::store::Store::load(conn.paths) {
        adopt(conn, &mut runs, &listed, &store);
    }
    let exited: Vec<String> = listed
        .iter()
        .filter(|s| {
            s.state.kind == StateKind::Exited && runs.owns(conn.name, conn.enrollment, &s.id)
        })
        .map(|s| s.id.clone())
        .collect();
    for rid in exited {
        if with_backend(conn, st, false, Some(deadline), |b| b.remove(&rid)).is_ok() {
            let _ = runs.forget(&rid);
            listed.retain(|s| s.id != rid);
        }
    }
    let live = live_count(&listed, &runs, conn.name, conn.enrollment);
    let accepted = match scope::validate_run_method(method, params, &fresh, live) {
        Ok(a) => a,
        Err(r) => return deny(conn, method, args, id, r.code, &r.reason),
    };
    if accepted.privileged() {
        let pin = params
            .get("pin")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match crate::pin::verify(conn.paths, pin) {
            Ok(verdict) => match pin_refusal(verdict) {
                None => {
                    set_pin_word(&mut args, "ok");
                    if conn.record(method, args.clone(), "pin_ok", "").is_err() {
                        return audit_down();
                    }
                }
                Some((word, reason)) => {
                    set_pin_word(&mut args, word);
                    return deny(conn, method, args, id, "forbidden", &reason);
                }
            },
            Err(_) => {
                set_pin_word(&mut args, "error");
                return deny(
                    conn,
                    method,
                    args,
                    id,
                    "forbidden",
                    "the follower PIN cannot be checked",
                );
            }
        }
    }
    let mut req = RunCreateReq {
        manager: false,
        team: None,
        finish_marker: false,
        parent_session: None,
        spawn_card: None,
        prompt: None,
        clones: Vec::new(),
        profile: agent.to_string(),
        task,
        cwd: repo,
        name: Some(name),
        model: model.clone(),
        cols: DEFAULT_SIZE.0,
        rows: DEFAULT_SIZE.1,
        bundle: None,
        bundle_sha256: None,
        cwd_pin: None,
        origin: Some(Origin {
            link: conn.name.to_string(),
            generation,
        }),
        permission_mode: accepted.bypass.then(|| "bypass".to_string()),
        start_key: None,
        clone_of: None,
        trust_cwd: None,
        trust_via_repo: None,
        agent_work: false,
        cloud: None,
        unattended: false,
        exe_pin: None,
        argv_sha256: None,
        no_sandbox: accepted.no_sandbox.then(tmgr_ipc::api::NoSandbox::default),
        external_resume: None,
        permission_cards: accepted.permission_cards,
        checkpoints: accepted.checkpoints,
    };
    let mut generation = generation;
    let call = |st: &mut State, req: &RunCreateReq| -> Result<SessionInfo, BackendError> {
        if Instant::now() >= deadline {
            return Err(BackendError::Busy);
        }
        with_backend(conn, st, false, Some(deadline), |b| b.create_run(req))
    };
    let mut result = call(st, &req);
    if matches!(&result, Err(BackendError::Refused { message, .. }) if message.contains("link changed"))
    {
        if let Ok(Ok((again, newer))) = conn.current_gen() {
            if again == fresh {
                generation = newer;
                req.origin = Some(Origin {
                    link: conn.name.to_string(),
                    generation,
                });
                result = call(st, &req);
            }
        }
    }
    if matches!(result, Err(BackendError::Busy))
        && deadline.saturating_duration_since(Instant::now()) >= BUSY_PAUSE + BUSY_ATTEMPT_MAX
    {
        std::thread::sleep(BUSY_PAUSE);
        result = call(st, &req);
    }
    let info = match result {
        Ok(i) => i,
        Err(BackendError::Busy) => {
            if conn
                .record(method, args, "failed", "the runner stayed busy")
                .is_err()
            {
                return audit_down();
            }
            return Step::Reply(proto::error(
                id,
                "busy",
                "the follower's runner is busy (the folder is in use or its trust store is changing); try again",
            ));
        }
        Err(e) => return failed(conn, method, args, id, &e),
    };
    let kill = |st: &mut State| {
        let _ = with_backend(conn, st, false, None, |b| b.kill(&info.id, "kill"));
    };
    let record = RunRecord {
        run: info.id.clone(),
        link: conn.name.to_string(),
        enrollment: conn.enrollment.to_string(),
        task: task.as_ref().map(format_ref).unwrap_or_default(),
        agent: agent.to_string(),
        persona,
        model,
        created: crate::now_rfc3339(),
        generation: Some(generation),
    };
    if runs.record(record.clone()).is_err() {
        kill(st);
        return Step::Close(proto::error(id, "internal", "could not record the run"));
    }
    let inside = canonical_repo(&info.cwd)
        .map(|c| fresh.repos.iter().any(|r| Path::new(&c).starts_with(r)))
        .unwrap_or(false);
    if !inside {
        kill(st);
        let _ = runs.forget(&info.id);
        let _ = conn.record(
            method,
            args,
            "rejected",
            "the runner placed the run outside the scope",
        );
        return Step::Reply(proto::error(
            id,
            "forbidden",
            "repo is outside the allowed repos",
        ));
    }
    if conn
        .audit
        .append(
            "worker.run_created",
            json!({
                "link": conn.name,
                "fp": conn.fingerprint,
                "run": info.id,
                "task": record.task,
                "agent": record.agent,
                "persona": record.persona,
                "model": record.model,
                "mode": if accepted.bypass { "bypass" } else { "default" },
                "no_sandbox": accepted.no_sandbox,
                "permission_cards": accepted.permission_cards,
                "checkpoints": accepted.checkpoints,
                "method": method,
            }),
        )
        .is_err()
    {
        kill(st);
        return audit_down();
    }
    Step::Reply(proto::ok(id, view(&info, Some(&record), None)))
}

pub(crate) struct Stats {
    pub(crate) msgs: u32,
    pub(crate) bytes: u64,
}

fn attach_open(
    conn: &Conn,
    st: &mut State,
    chan: &mut dyn Channel,
    id: Option<u64>,
    mut args: Value,
    params: &Value,
    scope: &Scope,
) -> Step {
    let method = "attach.open";
    let run = run_param(params);
    let read_only = params
        .get("read_only")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let dim = |key: &str, default: u16| {
        params
            .get(key)
            .and_then(Value::as_u64)
            .map_or(default, |n| n as u16)
    };
    let size = (dim("cols", DEFAULT_SIZE.0), dim("rows", DEFAULT_SIZE.1));
    let reach = match resolve(conn, st, id, method, &args, &run, scope) {
        Ok(r) => r,
        Err(step) => return step,
    };
    let grants = if reports_modes(st) {
        scope.may_input(reach.owned, reach.bypass)
    } else {
        reach.owned && scope.allow_attach_input
    };
    let input = !read_only && grants;
    let remote = !reach.owned || (input && !scope.allow_attach_input);
    let (mode, reason) = if input {
        ("interactive", "")
    } else if read_only {
        ("read-only", "")
    } else {
        ("read-only", "the scope has no allow_attach_input")
    };
    if let Value::Object(m) = &mut args {
        m.insert("mode".into(), json!(mode));
        if !reach.owned {
            m.insert("via".into(), json!("remote_control"));
        }
    }
    let marker = |attached: Option<Attached>| {
        registry::set_attached(conn.paths, conn.name, conn.enrollment, attached)
    };
    if marker(Some(Attached {
        run: run.clone(),
        input,
        remote,
        bypass: reach.bypass,
        shell: false,
    }))
    .is_err()
    {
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
    if !matches!(conn.current(), Ok(Ok(s)) if !remote || s.controls(reach.bypass)) {
        let _ = marker(None);
        return deny(conn, method, args, id, "not_found", "no such run");
    }
    let mut session = match with_backend(conn, st, true, None, |b| {
        b.attach(&run, input.then_some(size))
    }) {
        Ok(s) => s,
        Err(e) => {
            let _ = marker(None);
            return failed(conn, method, args, id, &e);
        }
    };
    if conn.record(method, args, "accepted", reason).is_err() {
        session.detach();
        let _ = marker(None);
        return audit_down();
    }
    if !say(chan, proto::ok(id, json!({"run": run, "input": input}))) {
        session.detach();
        let _ = marker(None);
        return Step::Done;
    }
    chan.extend_deadline(ATTACH_MAX);
    let access = Access {
        owned: reach.owned,
        bypass: reach.bypass,
        input,
        remote,
        shell: false,
        generation: 0,
    };
    let (why, stats) = attach_loop(conn, st, chan, session.as_mut(), &run, &access);
    session.detach();
    let _ = marker(None);
    let _ = conn.note(
        "worker.attach_end",
        json!({
            "link": conn.name,
            "run": run,
            "mode": mode,
            "input_msgs": stats.msgs,
            "input_bytes": stats.bytes,
            "reason": why,
        }),
    );
    Step::Done
}

pub(crate) fn forward(chan: &mut dyn Channel, run: &str, msg: ServerMsg) -> Result<bool, String> {
    match msg {
        ServerMsg::Screen(v) => {
            let Ok(push) = serde_json::from_value::<ScreenPush>(v) else {
                return Ok(true);
            };
            match attach::guard_screen(push, run) {
                Ok(Some(p)) => Ok(say(chan, attach::encode_screen(&p))),
                Ok(None) => Ok(true),
                Err(why) => Err(why.to_string()),
            }
        }
        ServerMsg::Event(v) => {
            let Ok(ev) = serde_json::from_value::<EventMsg>(v) else {
                return Ok(true);
            };
            match attach::guard_event(ev, run) {
                Some(ev) => Ok(say(chan, attach::encode_event(&ev))),
                None => Ok(true),
            }
        }
        _ => Ok(true),
    }
}

pub(crate) struct Access {
    pub(crate) owned: bool,
    pub(crate) bypass: bool,
    pub(crate) input: bool,
    pub(crate) remote: bool,
    pub(crate) shell: bool,
    pub(crate) generation: u64,
}

fn input_still_allowed(conn: &Conn, access: &Access) -> bool {
    if access.shell {
        return crate::shell::still_allowed(conn, access.generation);
    }
    matches!(conn.current(), Ok(Ok(s)) if s.may_input(access.owned, access.bypass))
}

pub(crate) fn attach_loop(
    conn: &Conn,
    st: &mut State,
    chan: &mut dyn Channel,
    session: &mut dyn AttachSession,
    run: &str,
    access: &Access,
) -> (String, Stats) {
    let input_allowed = access.input;
    let mut announced = false;
    let mut stats = Stats { msgs: 0, bytes: 0 };
    let mut last_leader = Instant::now();
    let mut last_tick = Instant::now();
    let mut window = (Instant::now(), 0u32, 0usize);
    let mut pending = (0u32, 0usize);
    let flush = |pending: &mut (u32, usize)| -> bool {
        if access.shell {
            *pending = (0, 0);
            return true;
        }
        if pending.0 == 0 {
            return true;
        }
        let mut fact =
            json!({"link": conn.name, "run": run, "msgs": pending.0, "bytes": pending.1});
        if access.remote {
            fact["via"] = json!("remote_control");
        }
        let ok = conn.note("worker.attach_input", fact).is_ok();
        *pending = (0, 0);
        ok
    };
    let end = |chan: &mut dyn Channel, why: &str, pending: &mut (u32, usize), stats: Stats| {
        let _ = flush(pending);
        say(chan, attach::encode_closed(why));
        (why.to_string(), stats)
    };
    loop {
        let mut forwarded = 0;
        loop {
            let wait = if forwarded == 0 {
                Duration::from_millis(15)
            } else {
                Duration::ZERO
            };
            match session.recv(wait) {
                AttachRecv::Msg(m) => {
                    forwarded += 1;
                    match *m {
                        ServerMsg::Closed { reason } => {
                            return end(chan, &format!("runner: {reason}"), &mut pending, stats)
                        }
                        other => match if access.shell {
                            crate::shell::forward(chan, run, other)
                        } else {
                            forward(chan, run, other)
                        } {
                            Ok(true) => {}
                            Ok(false) => {
                                let _ = flush(&mut pending);
                                return ("the leader went away".into(), stats);
                            }
                            Err(why) => {
                                return end(
                                    chan,
                                    &format!("bad screen: {why}"),
                                    &mut pending,
                                    stats,
                                )
                            }
                        },
                    }
                    if forwarded >= 64 {
                        break;
                    }
                }
                AttachRecv::Idle => break,
                AttachRecv::Closed => {
                    return end(chan, "the run's stream ended", &mut pending, stats)
                }
            }
        }
        match chan.poll(Duration::from_millis(5)) {
            Ok(Poll::Frame(frame)) => {
                last_leader = Instant::now();
                match attach::parse_outgoing(&frame) {
                    Err(why) => {
                        return end(chan, &format!("protocol error: {why}"), &mut pending, stats)
                    }
                    Ok(Outgoing::Ping) => {
                        say(chan, attach::encode_pong());
                    }
                    Ok(Outgoing::Detach) => return end(chan, "detached", &mut pending, stats),
                    Ok(Outgoing::Scroll(offset)) => {
                        if session.scroll(offset).is_err() {
                            return end(chan, "the runner went away", &mut pending, stats);
                        }
                    }
                    Ok(Outgoing::Resize { cols, rows }) => {
                        if input_allowed {
                            if !input_still_allowed(conn, access) {
                                let _ = conn.record(
                                    "attach.resize",
                                    json!({"run": run}),
                                    "rejected",
                                    "attach input is no longer allowed",
                                );
                                return end(
                                    chan,
                                    "attach input is no longer allowed",
                                    &mut pending,
                                    stats,
                                );
                            }
                            if session.resize(cols, rows).is_err() {
                                return end(chan, "the runner went away", &mut pending, stats);
                            }
                        }
                    }
                    Ok(Outgoing::Input(text)) => {
                        if !input_allowed {
                            let _ = conn.record(
                                "attach.input",
                                json!({"run": run}),
                                "rejected",
                                "input on a read-only attach",
                            );
                            return end(chan, "input is not allowed here", &mut pending, stats);
                        }
                        if !input_still_allowed(conn, access) {
                            let _ = conn.record(
                                "attach.input",
                                json!({"run": run}),
                                "rejected",
                                "attach input is no longer allowed",
                            );
                            return end(
                                chan,
                                "attach input is no longer allowed",
                                &mut pending,
                                stats,
                            );
                        }
                        let now = Instant::now();
                        if now.duration_since(window.0) >= Duration::from_secs(1) {
                            window = (now, 0, 0);
                        }
                        window.1 += 1;
                        window.2 += text.len();
                        if window.1 > INPUT_MSGS_PER_SEC || window.2 > INPUT_BYTES_PER_SEC {
                            say(
                                chan,
                                attach::encode_notice("typing too fast, input dropped"),
                            );
                            continue;
                        }
                        if access.remote && !announced {
                            let fact =
                                json!({"link": conn.name, "run": run, "via": "remote_control"});
                            if conn.note("worker.attach_input", fact).is_err() {
                                return end(chan, "audit unavailable", &mut pending, stats);
                            }
                            announced = true;
                        }
                        let sent = if access.shell {
                            session.input(text.as_bytes())
                        } else {
                            with_backend(conn, st, false, None, |b| b.send(run, &text))
                        };
                        match sent {
                            Ok(()) => {
                                stats.msgs += 1;
                                stats.bytes += text.len() as u64;
                                pending.0 += 1;
                                pending.1 += text.len();
                            }
                            Err(BackendError::Busy) => {
                                say(
                                    chan,
                                    attach::encode_notice(
                                        "the agent is not reading its input, try again",
                                    ),
                                );
                            }
                            Err(e) => {
                                return end(
                                    chan,
                                    &format!("input failed: {e}"),
                                    &mut pending,
                                    stats,
                                )
                            }
                        }
                    }
                }
            }
            Ok(Poll::Idle) => {}
            Ok(Poll::Closed) => {
                let _ = flush(&mut pending);
                return ("the leader disconnected".into(), stats);
            }
            Err(e) => {
                let _ = flush(&mut pending);
                return (format!("channel: {e}"), stats);
            }
        }
        if last_leader.elapsed() > ATTACH_IDLE {
            return end(chan, "idle", &mut pending, stats);
        }
        if last_tick.elapsed() >= TICK {
            last_tick = Instant::now();
            announced = false;
            if !flush(&mut pending) {
                return end(chan, "audit unavailable", &mut pending, stats);
            }
            let Ok(Ok((now, generation))) = conn.current_gen() else {
                return end(chan, "this link is no longer trusted", &mut pending, stats);
            };
            let seen = if access.shell {
                now.allow_shell && generation == access.generation
            } else {
                now.may_see(owned(conn, run) == Some(true), access.bypass)
            };
            if !seen {
                return end(chan, "the run is no longer yours", &mut pending, stats);
            }
        }
    }
}

#[cfg(test)]
mod reply_tests {
    use super::*;

    #[test]
    fn a_runner_refusal_of_a_few_hundred_characters_reaches_the_leader_whole() {
        let message = "m".repeat(400);
        let e = BackendError::Refused {
            code: "invalid_params".into(),
            message: message.clone(),
        };
        let v: Value = serde_json::from_slice(&backend_reply(Some(1), &e)).unwrap();
        assert_eq!(v["error"], "invalid_params");
        assert_eq!(v["message"], message);
    }
}
