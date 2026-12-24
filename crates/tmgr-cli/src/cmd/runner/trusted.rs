use super::{connect, emit, rerr, runner_config, Opts};
use crate::interact;
use crate::out::table;
use serde_json::{json, Value};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use tmgr_core::error::{Error, Kind, Result};
use tmgr_ipc::api::{caps, method, TrustRemoved, TrustedFolder};
use tmgr_link::privileged;
use tmgr_runner::client::Client;
use tmgr_runner::daemon;
use tmgr_runner::wire::now_ms;

fn client() -> Result<Client> {
    let cfg = runner_config()?;
    daemon::start_background(&cfg).map_err(rerr)?;
    let c = connect(&cfg)?;
    if !c
        .welcome()
        .caps
        .iter()
        .any(|h| h == caps::TRUSTED_FOLDERS_V1)
    {
        return Err(Error::new(
            Kind::Conflict,
            "the running runner is older than this tmgr and keeps no trusted folders",
        )
        .hint(format!("{0} runner restart", super::bin())));
    }
    Ok(c)
}

fn clean(s: &str) -> String {
    tmgr_core::text::sanitize_line(s)
}

fn absolute(dir: &Path) -> Result<String> {
    let abs = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| Error::usage(e.to_string()))?
            .join(dir)
    };
    abs.to_str()
        .map(str::to_string)
        .ok_or_else(|| Error::usage("the folder path is not valid UTF-8"))
}

pub fn trust(o: &Opts, dir: &Path, tree: bool) -> Result<i32> {
    let in_agent = privileged::RUN_ENV
        .iter()
        .any(|k| std::env::var_os(k).is_some());
    privileged::check(in_agent, true)?;
    let path = absolute(dir)?;
    let shown = std::fs::canonicalize(&path)
        .map_err(|_| Error::usage(format!("{} is not an existing folder", clean(&path))))?;
    let id = std::fs::metadata(&shown).map_err(|e| Error::usage(e.to_string()))?;
    if !id.is_dir() {
        return Err(Error::usage(format!(
            "{} is not a folder",
            clean(&shown.display().to_string())
        )));
    }
    if tree {
        tmgr_runner::folders::validate_tree_root(&shown).map_err(Error::usage)?;
    }
    let prompt = if tree {
        format!(
            "Trust {} and all subfolders beneath it? Agents started anywhere inside this folder tree will no longer ask whether to trust it.",
            clean(&shown.display().to_string())
        )
    } else {
        format!(
            "Trust {}? Agents started in exactly this folder, or in the clones `tmgr run` makes of it for a task, will no longer ask whether to trust it.",
            clean(&shown.display().to_string())
        )
    };
    interact::confirm(&prompt, false, false)?;
    let params = if tree {
        json!({ "path": shown, "dev": id.dev(), "ino": id.ino(), "tree": true })
    } else {
        json!({ "path": shown, "dev": id.dev(), "ino": id.ino() })
    };
    let v = client()?.call(method::TRUST_ADD, params).map_err(rerr)?;
    let f: TrustedFolder = serde_json::from_value(v).map_err(|e| Error::usage(e.to_string()))?;
    let human = if f.tree {
        format!("trusted {} (tree)", clean(&f.path))
    } else {
        format!("trusted {}", clean(&f.path))
    };
    Ok(emit(o, &f, human))
}

pub fn untrust(o: &Opts, dir: &Path) -> Result<i32> {
    let path = absolute(dir)?;
    let v = client()?
        .call(method::TRUST_REMOVE, json!({ "path": path }))
        .map_err(rerr)?;
    let r: TrustRemoved = serde_json::from_value(v).map_err(|e| Error::usage(e.to_string()))?;
    let human = if r.removed {
        format!("{} is no longer trusted", clean(&path))
    } else {
        format!("{} was not trusted", clean(&path))
    };
    Ok(emit(o, &r, human))
}

pub fn list(o: &Opts) -> Result<i32> {
    let v = client()?
        .call(method::TRUST_LIST, Value::Null)
        .map_err(rerr)?;
    let folders: Vec<TrustedFolder> =
        serde_json::from_value(v).map_err(|e| Error::usage(e.to_string()))?;
    let human = if folders.is_empty() {
        "no trusted folders".to_string()
    } else {
        let mut rows = vec![vec!["FOLDER".into(), "HOW".into(), "ADDED".into()]];
        for f in &folders {
            let how = if f.tree {
                format!("{} (tree)", clean(&f.how))
            } else {
                clean(&f.how)
            };
            rows.push(vec![
                clean(&f.path),
                how,
                format!(
                    "{} ago",
                    super::ops::span(now_ms().saturating_sub(f.added_ms) / 1000)
                ),
            ]);
        }
        table(&rows)
    };
    Ok(emit(o, &folders, human))
}
