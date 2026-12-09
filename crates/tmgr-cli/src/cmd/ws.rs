use crate::cli::WsCommand;
use crate::ctx::{local_workspaces, Ctx};
use crate::interact;
use crate::out::{table, Output};
use serde_json::json;
use std::io::{BufRead, Write};
use tmgr_core::config::Config;
use tmgr_core::error::{Error, Kind, Result};
use tmgr_core::local;
use tmgr_core::models::Workspace;
use tmgr_core::refs::is_workspace_code;
use tmgr_core::text::sanitize_line;

pub fn run(ctx: &Ctx, cmd: &Option<WsCommand>) -> Result<Output> {
    match cmd.as_ref().unwrap_or(&WsCommand::List) {
        WsCommand::List => list(ctx),
        WsCommand::Use { code: Some(code) } => use_ws(ctx, code),
        WsCommand::Use { code: None } => pick_ws(ctx),
        WsCommand::Create { name, code } => create(ctx, name, code.as_deref()),
    }
}

/// Cloud and local workspaces together, plus the code of the current one.
fn all_workspaces(ctx: &Ctx) -> Result<(Vec<Workspace>, Option<String>)> {
    let mut all: Vec<Workspace> = Vec::new();
    let locals = local_workspaces()?;
    match ctx.cloud_client().and_then(|client| ctx.workspaces(client)) {
        Ok(cloud) => all.extend(cloud),
        Err(e) if locals.is_empty() => return Err(e),
        Err(e) if e.kind == Kind::Auth => {}
        Err(e) => ctx.warn(
            "cloud_unavailable",
            format!("cloud workspaces are not listed: {}", e.message),
        ),
    }
    all.extend(locals);
    let wanted = ctx.wanted_workspace()?;
    let current = match &wanted {
        Some(code) => all.iter().find(|w| w.code.eq_ignore_ascii_case(code)),
        None => all
            .iter()
            .find(|w| w.is_default && !w.local)
            .or_else(|| all.iter().find(|w| !w.local)),
    }
    .map(|w| w.code.clone());
    Ok((all, current))
}

fn list(ctx: &Ctx) -> Result<Output> {
    let (all, current) = all_workspaces(ctx)?;
    let is_current = |w: &Workspace| current.as_deref() == Some(w.code.as_str());
    let data: Vec<_> = all
        .iter()
        .map(|w| {
            json!({
                "id": w.id,
                "code": sanitize_line(&w.code),
                "name": sanitize_line(&w.name),
                "current": is_current(w),
                "local": w.local,
            })
        })
        .collect();
    let rows: Vec<Vec<String>> = all
        .iter()
        .map(|w| {
            vec![
                if is_current(w) { "*" } else { " " }.to_string(),
                sanitize_line(&w.code),
                sanitize_line(&w.name),
            ]
        })
        .collect();
    Ok(Output::new(json!({ "workspaces": data }), table(&rows)))
}

fn pick_ws(ctx: &Ctx) -> Result<Output> {
    if !interact::is_interactive() {
        return Err(Error::usage("a workspace code is required")
            .hint("tmgr ws use <code>, see `tmgr ws list`"));
    }
    let (all, current) = all_workspaces(ctx)?;
    let rows: Vec<Vec<String>> = all
        .iter()
        .enumerate()
        .map(|(i, w)| {
            vec![
                if current.as_deref() == Some(w.code.as_str()) {
                    "*"
                } else {
                    " "
                }
                .to_string(),
                (i + 1).to_string(),
                sanitize_line(&w.code),
                sanitize_line(&w.name),
            ]
        })
        .collect();
    eprintln!("{}", table(&rows));
    eprint!("Workspace number or code: ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|_| Error::new(Kind::Interrupted, "could not read the answer"))?;
    let code = choose_workspace(&line, &all)?;
    use_ws(ctx, &code)
}

pub fn choose_workspace(answer: &str, all: &[Workspace]) -> Result<String> {
    let answer = answer.trim();
    if answer.is_empty() {
        return Err(Error::new(
            Kind::Interrupted,
            "cancelled, nothing was changed",
        ));
    }
    if let Ok(n) = answer.parse::<usize>() {
        return n
            .checked_sub(1)
            .and_then(|i| all.get(i))
            .map(|w| w.code.clone())
            .ok_or_else(|| Error::usage("no workspace with that number").hint("tmgr ws list"));
    }
    all.iter()
        .find(|w| w.code.eq_ignore_ascii_case(answer))
        .map(|w| w.code.clone())
        .ok_or_else(|| {
            Error::not_found(format!("workspace {} not found", sanitize_line(answer)))
                .hint("tmgr ws list")
        })
}

pub fn validate_new_workspace(
    name: &str,
    code: Option<&str>,
    existing: &[Workspace],
) -> Result<(String, Option<String>)> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 255 {
        return Err(Error::usage("a workspace name has 1 to 255 characters"));
    }
    let code = match code {
        None => None,
        Some(code) => {
            if !is_workspace_code(code) {
                return Err(Error::usage("invalid workspace code")
                    .hint("a workspace code has letters, digits, - and _"));
            }
            if existing
                .iter()
                .any(|w| !w.local && w.code.eq_ignore_ascii_case(code))
            {
                return Err(Error::usage(format!(
                    "you already have a workspace with the code {code}"
                ))
                .hint("tmgr ws list"));
            }
            Some(code.to_string())
        }
    };
    Ok((name.to_string(), code))
}

fn create(ctx: &Ctx, name: &str, code: Option<&str>) -> Result<Output> {
    let client = ctx.cloud_client()?;
    let (name, code) = match code {
        Some(_) => validate_new_workspace(name, code, &ctx.workspaces(client)?)?,
        None => validate_new_workspace(name, None, &[])?,
    };
    let ws = client.create_workspace(&name, code.as_deref())?;
    Ok(Output::new(
        json!({"workspace": {
            "id": ws.id,
            "code": sanitize_line(&ws.code),
            "name": sanitize_line(&ws.name),
        }}),
        format!(
            "{} created workspace {} (#{})",
            ctx.style.good("\u{2713}"),
            sanitize_line(&ws.code),
            ws.id
        ),
    ))
}

fn use_ws(ctx: &Ctx, code: &str) -> Result<Output> {
    let chosen = if let Some(local) = local::local_code(code) {
        local::find(local)?;
        format!("{}{local}", local::PREFIX)
    } else {
        if !is_workspace_code(code) {
            return Err(Error::usage("invalid workspace code")
                .hint("a workspace code has letters, digits, - and _ (or local:<code>)"));
        }
        let client = ctx.cloud_client()?;
        ctx.workspaces(client)?
            .iter()
            .find(|w| w.code.eq_ignore_ascii_case(code))
            .map(|w| w.code.clone())
            .ok_or_else(|| {
                Error::not_found(format!("workspace {code} not found")).hint("tmgr ws list")
            })?
    };
    let mut cfg = Config::load(&ctx.dir)?;
    cfg.default_workspace = Some(chosen.clone());
    cfg.save(&ctx.dir)?;
    Ok(Output::new(
        json!({"default_workspace": chosen}),
        format!(
            "{} default workspace is now {}",
            ctx.style.good("\u{2713}"),
            sanitize_line(&chosen)
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(id: i64, code: &str) -> Workspace {
        Workspace {
            id,
            name: code.to_string(),
            code: code.to_string(),
            is_default: false,
            local: false,
        }
    }

    #[test]
    fn answer_picks_by_number_or_code() {
        let all = [ws(1, "personal"), ws(2, "team")];
        assert_eq!(choose_workspace("2\n", &all).unwrap(), "team");
        assert_eq!(choose_workspace(" PERSONAL \n", &all).unwrap(), "personal");
    }

    #[test]
    fn new_workspace_is_validated_locally() {
        let mine = [ws(1, "Team")];
        let (name, code) = validate_new_workspace("  Docs ", Some("docs_1"), &mine).unwrap();
        assert_eq!((name.as_str(), code.as_deref()), ("Docs", Some("docs_1")));
        let bad =
            |n: &str, c: Option<&str>| validate_new_workspace(n, c, &mine).unwrap_err().exit_code();
        assert_eq!(bad("   ", None), 2);
        assert_eq!(bad(&"x".repeat(256), None), 2);
        assert_eq!(bad("ok", Some("a/b")), 2);
        assert_eq!(bad("ok", Some("local:x")), 2);
        assert_eq!(bad("ok", Some("TEAM")), 2);
        assert!(validate_new_workspace(&"x".repeat(255), None, &mine).is_ok());
    }

    #[test]
    fn bad_answers_are_errors() {
        let all = [ws(1, "personal")];
        assert_eq!(choose_workspace("0", &all).unwrap_err().exit_code(), 2);
        assert_eq!(choose_workspace("5", &all).unwrap_err().exit_code(), 2);
        assert_eq!(choose_workspace("nope", &all).unwrap_err().exit_code(), 3);
        assert_eq!(choose_workspace("\n", &all).unwrap_err().exit_code(), 130);
    }
}
