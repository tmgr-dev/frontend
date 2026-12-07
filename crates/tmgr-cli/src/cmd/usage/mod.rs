mod accounts;
mod fmt;
mod limits;
mod machine;
mod pricing;
mod runs;
mod statusline;
mod summary;
mod sync;
mod task;

use crate::cli_usage::{ConsentCommand, UsageArgs, UsageCommand};
use crate::ctx::Ctx;
use crate::out::Output;
use chrono::{DateTime, Utc};
use serde_json::json;
use std::io::IsTerminal;
use std::path::PathBuf;
use tmgr_core::error::{Error, Result};
use tmgr_usage::collector::Collector;
use tmgr_usage::consent::ReadLogs;
use tmgr_usage::error::UsageError;
use tmgr_usage::paths::{self, Env};
use tmgr_usage::{scan_account, Account, PriceBook, Store, Tool, Tz};

pub use statusline::statusline_hook;

const RETENTION_DAYS: u32 = 90;
const SNAPSHOT_KEEP_DAYS: u64 = 8;
const HISTORY_DROPPED_NOTICES: u32 = 3;
const BIG_FIRST_SCAN_BYTES: u64 = 50 * 1024 * 1024;

pub fn fail(e: UsageError) -> Error {
    match e {
        UsageError::Invalid(msg) => Error::usage(msg),
        UsageError::Unsupported => Error::internal("this part of tmgr usage is not available yet"),
        UsageError::Busy => Error::conflict("a usage scan is running; try again in a moment"),
        other => Error::internal(format!("usage data: {other}")),
    }
}

pub struct Usage {
    pub env: Env,
    pub dir: PathBuf,
    pub store: Store,
    pub book: PriceBook,
}

impl Usage {
    pub fn open() -> Result<Usage> {
        let env = Env::from_process();
        let dir = paths::ensure_data_dir(&env).map_err(fail)?;
        let store = Store::open(&paths::db_path(&dir)).map_err(fail)?;
        let book = match store.load_prices().map_err(fail)? {
            Some((book, _)) => book,
            None => PriceBook::bundled(),
        };
        Ok(Usage {
            env,
            dir,
            store,
            book,
        })
    }

    pub fn accounts(&self) -> Result<Vec<Account>> {
        paths::all_accounts(&self.dir, &self.env).map_err(fail)
    }

    pub fn claude_snapshots(&self) -> PathBuf {
        paths::snapshots_dir(&self.dir).join("claude")
    }
}

#[derive(Default, Clone)]
pub struct ScanTotals {
    pub files: u64,
    pub events_new: u64,
    pub events_updated: u64,
    pub errors: u64,
    pub bad_lines: u64,
    pub skipped_before_floor: u64,
    pub reading_off: bool,
    /// Tools covered: allowed by the choice as it stood after the last account, never skipped.
    #[cfg_attr(not(feature = "runner"), allow(dead_code))]
    pub allowed: Vec<Tool>,
    /// Tools with log files or accounts that could not be read.
    #[cfg_attr(not(feature = "runner"), allow(dead_code))]
    pub failed: Vec<Tool>,
}

fn first_scan_is_big(u: &Usage, accounts: &[Account]) -> bool {
    if u.store.event_count().unwrap_or(1) > 0 {
        return false;
    }
    let mut bytes = 0u64;
    for acc in accounts {
        let files = match acc.tool {
            Tool::Claude => tmgr_usage::claude::ClaudeCollector.discover(acc),
            Tool::Codex => tmgr_usage::codex::CodexCollector.discover(acc),
        };
        bytes += files
            .iter()
            .filter_map(|f| std::fs::metadata(&f.path).ok())
            .map(|m| m.len())
            .sum::<u64>();
    }
    bytes > BIG_FIRST_SCAN_BYTES
}

const READING_OFF: &str = "Reading Claude Code and Codex logs is off on this device. Turn it on in TMGR desktop (AI Usage) or run `tmgr usage consent allow`.";

/// `user_run`: the user typed this command; background scans (autopilot, `sync --auto`) pass false
/// and need reading granted. A scan skipped for consent returns `reading_off`. Holds the shared
/// scan lock and re-reads the choice before each account and before the statusLine snapshots.
pub fn scan(ctx: &Ctx, u: &mut Usage, now: DateTime<Utc>, user_run: bool) -> Result<ScanTotals> {
    let _lock = tmgr_usage::consent::scan_lock(&u.dir).map_err(fail)?;
    let consent = u.store.log_consent().map_err(fail)?;
    if !consent.allows_any(user_run) {
        if user_run {
            ctx.warn("usage_reading_off", READING_OFF);
        }
        return Ok(ScanTotals {
            reading_off: true,
            ..ScanTotals::default()
        });
    }
    let accounts = u.accounts()?;
    let allowed: Vec<Account> = accounts
        .iter()
        .filter(|a| consent.allows(a.tool, user_run))
        .cloned()
        .collect();
    if !ctx.json && std::io::stderr().is_terminal() && first_scan_is_big(u, &allowed) {
        eprintln!("Reading AI tool logs for the first time, this can take a minute...");
    }
    let mut totals = ScanTotals::default();
    let book = &u.book;
    let covered =
        tmgr_usage::consent::each_allowed(&mut u.store, &accounts, user_run, |store, acc| {
            match scan_account(store, acc, book, now) {
                Ok(r) => {
                    totals.files += r.files;
                    totals.events_new += r.events_new;
                    totals.events_updated += r.events_updated;
                    totals.errors += r.errors;
                    totals.bad_lines += r.bad_lines + r.skipped_oversized;
                    totals.skipped_before_floor += r.skipped_before_floor;
                    if r.errors > 0 && !totals.failed.contains(&acc.tool) {
                        totals.failed.push(acc.tool);
                    }
                }
                Err(_) => {
                    totals.errors += 1;
                    if !totals.failed.contains(&acc.tool) {
                        totals.failed.push(acc.tool);
                    }
                    ctx.warn(
                        "usage_scan_failed",
                        format!("scanning the account {} failed", acc.label),
                    );
                }
            }
        })
        .map_err(fail)?;
    totals.allowed.clone_from(&covered);
    if totals.errors > 0 {
        ctx.warn(
            "usage_scan_errors",
            format!("{} log files could not be read", totals.errors),
        );
    }
    if totals.bad_lines > 0 {
        ctx.warn(
            "usage_scan_bad_lines",
            format!(
                "{} log lines could not be parsed or were too long and were skipped",
                totals.bad_lines
            ),
        );
    }
    if totals.skipped_before_floor > 0
        && (ctx.json
            || (!ctx.quiet
                && u.store
                    .take_notice("usage_history_dropped", HISTORY_DROPPED_NOTICES)
                    .unwrap_or(false)))
    {
        ctx.warn(
            "usage_history_dropped",
            format!(
                "{} events are older than the {RETENTION_DAYS} days of kept history and were not stored",
                totals.skipped_before_floor
            ),
        );
    }
    if covered.contains(&Tool::Claude) {
        ingest_statusline(u, &accounts);
        tmgr_usage::statusline::prune_snapshots(&u.claude_snapshots(), now, SNAPSHOT_KEEP_DAYS);
    }
    let _ = u.store.prune_with_tz(RETENTION_DAYS, now, Tz::Local);
    Ok(totals)
}

fn ingest_statusline(u: &Usage, accounts: &[Account]) {
    let Ok(snaps) = tmgr_usage::statusline::read_snapshots(&u.claude_snapshots()) else {
        return;
    };
    for snap in snaps {
        let Some(tag) = snap.config_dir_tag.as_deref() else {
            continue;
        };
        let claude_accounts = || accounts.iter().filter(|a| a.tool == Tool::Claude);
        let label = match tag {
            "default" => claude_accounts().find(|a| a.label == "claude"),
            _ => claude_accounts().find(|a| tmgr_usage::statusline::account_tag(&a.root) == tag),
        };
        let Some(label) = label.map(|a| a.label.as_str()) else {
            continue;
        };
        for limit in snap.to_limits(label) {
            let _ = u.store.record_limit(&limit);
        }
    }
}

pub fn run(ctx: &Ctx, args: &UsageArgs) -> Result<Output> {
    match &args.command {
        None => summary::run(ctx, &args.summary),
        Some(UsageCommand::Limits { no_scan }) => limits::run(ctx, *no_scan),
        Some(UsageCommand::Task(task_args)) => task::run(ctx, task_args),
        Some(UsageCommand::Scan) => run_scan(ctx),
        Some(UsageCommand::Accounts { command }) => accounts::run(ctx, command.as_ref()),
        Some(UsageCommand::Pricing { command }) => pricing::run(ctx, command.as_ref()),
        Some(UsageCommand::Sync(sync_args)) => sync::run(ctx, sync_args),
        Some(UsageCommand::Machine(machine_args)) => machine::run(ctx, machine_args),
        Some(UsageCommand::Consent { command }) => consent(*command),
        Some(UsageCommand::Reset) => reset(ctx),
        Some(UsageCommand::Statusline { command }) => statusline::run(ctx, command),
        Some(UsageCommand::StatuslineHook(_)) => {
            Err(Error::internal("handled before the session starts"))
        }
    }
}

fn run_scan(ctx: &Ctx) -> Result<Output> {
    let mut u = Usage::open()?;
    let t = scan(ctx, &mut u, Utc::now(), true)?;
    let events = u.store.event_count().map_err(fail)?;
    Ok(Output::new(
        json!({
            "files": t.files,
            "events_new": t.events_new,
            "events_updated": t.events_updated,
            "errors": t.errors,
            "bad_lines": t.bad_lines,
            "skipped_before_floor": t.skipped_before_floor,
            "reading_off": t.reading_off,
            "events_total": events,
        }),
        format!(
            "Scanned {} log files: {} new events, {} updated ({} stored in total).",
            t.files, t.events_new, t.events_updated, events
        ),
    ))
}

fn consent(command: Option<ConsentCommand>) -> Result<Output> {
    let u = Usage::open()?;
    let command = command.unwrap_or(ConsentCommand::Status);
    let state = match command {
        ConsentCommand::Status
        | ConsentCommand::AgyAllow
        | ConsentCommand::AgyDeny
        | ConsentCommand::OpencodeAllow
        | ConsentCommand::OpencodeDeny => None,
        ConsentCommand::Allow => Some(ReadLogs::Granted),
        ConsentCommand::Deny => Some(ReadLogs::Denied),
    };
    let change = tmgr_usage::consent::ConsentChange {
        state,
        agy: match command {
            ConsentCommand::AgyAllow => Some(true),
            ConsentCommand::AgyDeny => Some(false),
            _ => None,
        },
        opencode: match command {
            ConsentCommand::OpencodeAllow => Some(true),
            ConsentCommand::OpencodeDeny => Some(false),
            _ => None,
        },
        ..Default::default()
    };
    let c = u
        .store
        .change_log_consent(&change, Utc::now())
        .map_err(fail)?;
    #[cfg(feature = "runner")]
    if let Some(path) = tmgr_usage::paths::sessions_index(&tmgr_usage::paths::Env::from_process()) {
        let granted = c.state == ReadLogs::Granted;
        crate::cmd::runner::catalog::index::enforce_consent(
            &path,
            granted && c.claude,
            granted && c.codex,
        )
        .map_err(|e| Error::internal(format!("could not remove the search index: {e}")))?;
    }
    let tools: Vec<&str> = [
        (c.claude, "Claude Code"),
        (c.codex, "Codex"),
        (c.agy, "Antigravity CLI"),
        (c.opencode, "OpenCode"),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect();
    let kept = "Kept: counts, tokens, cost, model names, timestamps, session ids, project folders and branches, names of the tools, skills and commands used, edited file types and pull requests. Prompt and reply text is never stored. Nothing leaves this device unless you upload it with `tmgr usage sync`. The runner reads the logs of sessions it started only while reading is on (see `tmgr usage consent`); it saves detected questions (prompt and reply text) on disk and may send reply text to Claude (Haiku) to classify them.";
    let mut human = match c.state {
        ReadLogs::Granted => format!(
            "Reading {} logs is on for this device. {kept}",
            tools.join(" and ")
        ),
        ReadLogs::Denied => "Reading Claude Code and Codex logs is off on this device; usage shows only stored data, and the runner reads no session logs. `tmgr usage consent allow` turns it on.".to_string(),
        ReadLogs::Unset => format!(
            "Not decided yet: tmgr reads the Claude Code and Codex logs only when you run a usage command; TMGR desktop and background scans wait for `tmgr usage consent allow`. {kept}"
        ),
    };
    for (on, name, flag) in [
        (c.agy, "Antigravity CLI (agy)", "agy"),
        (c.opencode, "OpenCode", "opencode"),
    ] {
        if on && c.state == ReadLogs::Granted {
            human.push_str(&format!(
                " {name} chat transcript reading is on; `tmgr usage consent {flag}-deny` turns it off."
            ));
        } else if c.state == ReadLogs::Granted {
            human.push_str(&format!(
                " {name} chat transcript reading is off; run `tmgr usage consent {flag}-allow` to enable it."
            ));
        } else {
            let also = if c.claude || c.codex {
                ""
            } else {
                " (`allow` also turns on Claude Code and Codex reading)"
            };
            human.push_str(&format!(
                " {name} chat transcript reading is off; run `tmgr usage consent allow`{also} and `tmgr usage consent {flag}-allow` to enable it."
            ));
        }
    }
    Ok(Output::new(
        json!({
            "state": c.state.as_str(),
            "claude": c.claude,
            "codex": c.codex,
            "agy": c.agy,
            "opencode": c.opencode,
            "decided_at": c.decided_at.map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
        }),
        human,
    ))
}

fn reset(ctx: &Ctx) -> Result<Output> {
    #[cfg(feature = "runner")]
    let prompt = "Delete all stored usage data and saved runner questions (the AI tool logs themselves stay)?";
    #[cfg(not(feature = "runner"))]
    let prompt = "Delete all stored usage data (the AI tool logs themselves stay)?";
    crate::interact::confirm(prompt, true, ctx.yes)?;
    let mut u = Usage::open()?;
    let _lock = tmgr_usage::consent::exclusive_lock(&u.dir, tmgr_usage::consent::FORGET_WAIT)
        .map_err(fail)?;
    tmgr_usage::consent::wipe(&mut u.store, &u.dir).map_err(fail)?;
    tmgr_usage::consent::delete_sessions_index(&tmgr_usage::paths::Env::from_process())
        .map_err(|e| Error::internal(format!("could not remove the search index: {e}")))?;
    #[cfg(feature = "runner")]
    let questions = {
        let runner_dir = tmgr_ipc::dirs::runner_dir()
            .map_err(|e| Error::internal(format!("runner directory: {e}")))?;
        if !tmgr_ipc::dirs::clear_questions(&runner_dir, tmgr_usage::consent::FORGET_WAIT)
            .map_err(|e| Error::internal(format!("runner questions: {e}")))?
        {
            return Err(fail(UsageError::Busy));
        }
        " Saved runner questions deleted too."
    };
    #[cfg(not(feature = "runner"))]
    let questions = "";
    let denied = u.store.log_consent().map_err(fail)?.state == ReadLogs::Denied;
    #[cfg_attr(not(feature = "runner"), allow(unused_mut))]
    let mut data = json!({"reset": true});
    #[cfg(feature = "runner")]
    {
        data["questions_deleted"] = json!(true);
    }
    Ok(Output::new(
        data,
        if denied {
            format!("Usage data deleted.{questions} Reading the logs stays off (`tmgr usage consent allow` turns it on).")
        } else {
            format!("Usage data deleted.{questions} The next `tmgr usage` reads the logs again.")
        },
    ))
}
