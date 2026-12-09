use crate::ownership::Runs;
use crate::proto::{self, Request};
use crate::runs::{audit_down, deny, reports_modes, with_backend};
use crate::scope::{self, is_bypass_session, Scope};
use crate::worker::{Conn, State, Step};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use tmgr_core::config::ensure_private_dir;
use tmgr_ipc::api::StateKind;
use tmgr_ipc::folders::FolderRpcErrorCode;
use tmgr_runner::folder_ops::{
    browse_folder, fit_browse_budget, fit_projects_budget, fit_worktrees_budget, list_projects,
    list_worktrees, load_pins, pin_folder, unpin_folder, FolderError, RecentInput,
};

fn code_of(e: &FolderError) -> &'static str {
    match e.code {
        FolderRpcErrorCode::Invalid => "bad_params",
        FolderRpcErrorCode::NotFound => "not_found",
        FolderRpcErrorCode::Conflict => "conflict",
        FolderRpcErrorCode::Forbidden => "forbidden",
        FolderRpcErrorCode::Limit => "limit",
        FolderRpcErrorCode::Internal => "internal",
    }
}

fn pins_path(conn: &Conn, create: bool) -> Result<PathBuf, FolderError> {
    let name = conn.name;
    if name.is_empty() || name.starts_with('.') || name.contains('/') {
        return Err(FolderError::internal("invalid link name"));
    }
    let dir = conn.paths.link_dir().join("folder-pins");
    if create {
        for d in [&conn.paths.config, &conn.paths.link_dir(), &dir] {
            ensure_private_dir(d)
                .map_err(|_| FolderError::internal("cannot create the pins directory"))?;
        }
    }
    Ok(dir.join(format!("{name}.toml")))
}

fn visible(conn: &Conn, st: &mut State, scope: &Scope) -> (Vec<RecentInput>, HashMap<String, u32>) {
    let mut recents: Vec<RecentInput> = scope
        .repos
        .iter()
        .map(|r| RecentInput {
            path: r.clone(),
            last_ms: 0,
            live: 0,
        })
        .collect();
    let mut live_counts: HashMap<String, u32> = HashMap::new();
    let listed = with_backend(conn, st, true, None, |b| b.list()).unwrap_or_default();
    let modes = reports_modes(st);
    let runs = Runs::lock(conn.paths).ok();
    for s in listed.iter().filter(|s| !crate::shell::is_shell(s)) {
        let owned = runs
            .as_ref()
            .is_some_and(|r| r.owns(conn.name, conn.enrollment, &s.id));
        if !(owned || (modes && scope.may_see(false, is_bypass_session(s)))) || s.cwd.is_empty() {
            continue;
        }
        let live = s.state.kind != StateKind::Exited;
        if live {
            *live_counts.entry(s.cwd.clone()).or_insert(0) += 1;
        }
        recents.push(RecentInput {
            path: s.cwd.clone(),
            last_ms: s.created_ms,
            live: u32::from(live),
        });
    }
    (recents, live_counts)
}

fn val<T: serde::Serialize>(v: &T) -> Result<Value, FolderError> {
    serde_json::to_value(v).map_err(|e| FolderError::internal(e.to_string()))
}

fn run(
    conn: &Conn,
    st: &mut State,
    method: &str,
    params: &Value,
    scope: &Scope,
) -> Result<Value, FolderError> {
    let home = conn.paths.home.clone();
    let repos = Some(scope.repos.as_slice());
    let text = |key: &str| {
        params
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
    };
    match method {
        "folders.projects" => {
            let (recents, _) = visible(conn, st, scope);
            let res = list_projects(&pins_path(conn, false)?, &recents, &home, repos);
            val(&fit_projects_budget(res))
        }
        "folders.browse" => {
            let (_, live) = visible(conn, st, scope);
            let pins = load_pins(&pins_path(conn, false)?);
            let res = browse_folder(text("dir").unwrap_or("~"), &live, &pins, &home, repos)?;
            val(&fit_browse_budget(res))
        }
        "folders.worktrees" => {
            let (recents, live) = visible(conn, st, scope);
            let pins = load_pins(&pins_path(conn, false)?);
            let mut known = pins.clone();
            for r in &recents {
                if !known.contains(&r.path) {
                    known.push(r.path.clone());
                }
            }
            if let Some(repo) = text("repo") {
                browse_folder(repo, &HashMap::new(), &[], &home, repos)?;
            }
            let res = list_worktrees(text("repo"), &known, &live, &pins, &home, repos)?;
            val(&fit_worktrees_budget(res))
        }
        "folders.pin" | "folders.unpin" => {
            let path = text("path").ok_or_else(|| FolderError::invalid("missing path"))?;
            let file = pins_path(conn, true)?;
            let res = if method == "folders.pin" {
                pin_folder(&file, path, &home, repos)?
            } else {
                unpin_folder(&file, path, &home, repos)?
            };
            val(&res)
        }
        _ => Err(FolderError::invalid("not a folder method")),
    }
}

pub(crate) fn folder_method(conn: &Conn, st: &mut State, req: &Request, scope: &Scope) -> Step {
    let id = Some(req.id);
    let method = req.method.as_str();
    let args = scope::audit_args(&req.params);
    if let Err(r) = scope::validate_folder_method(method, &req.params) {
        return deny(conn, method, args, id, r.code, &r.reason);
    }
    if scope.repos.is_empty() {
        return deny(
            conn,
            method,
            args,
            id,
            "forbidden",
            "no folders are shared over this link",
        );
    }
    if conn.record(method, args.clone(), "accepted", "").is_err() {
        return audit_down();
    }
    match run(conn, st, method, &req.params, scope) {
        Ok(v) => Step::Reply(proto::ok(id, v)),
        Err(e) => {
            if conn.record(method, args, "failed", &e.message).is_err() {
                return audit_down();
            }
            Step::Reply(proto::error(
                id,
                code_of(&e),
                &tmgr_core::text::truncate_chars(&e.message, 200).0,
            ))
        }
    }
}
