use clap::{Args, Subcommand};
use serde_json::{json, Value};
use tmgr_ipc::outbox::{
    notify_desktop, now_ms, outbox_dir, OutboxChannel, OutboxCreateIn, OutboxLastTopic,
    OutboxReplyTarget, OutboxState, OutboxStore, OutboxUrgency, OutboxVariant,
};

use crate::out::Output;
use tmgr_core::error::Error;

#[derive(Debug, Subcommand)]
pub enum OutboxCommand {
    /// Add a draft reply to the Outbox queue
    Add(Box<AddArgs>),
    /// List Outbox items
    List(ListArgs),
    /// Mark an Outbox item as done
    Done(IdArgs),
    /// Snooze an Outbox item
    Snooze(SnoozeArgs),
    /// Restore a done/snoozed Outbox item back to pending
    Restore(IdArgs),
}

#[derive(Debug, Args)]
pub struct AddArgs {
    /// Channel: telegram, jira, gitlab, rocketchat, slack, email, other
    #[arg(long, default_value = "other")]
    pub channel: String,
    /// Recipient or thread name
    #[arg(long)]
    pub who: Option<String>,
    /// Context location (e.g. Direct message, #backend-team, OPS-482)
    #[arg(long, default_value = "")]
    pub r#where: String,
    /// Draft reply text
    #[arg(long)]
    pub draft: Option<String>,
    /// Deep link URL (https://, http://, tg://, slack://, mailto:)
    #[arg(long)]
    pub deep_link: Option<String>,
    /// Urgency: urgent, promise, normal
    #[arg(long, default_value = "normal")]
    pub urgency: String,
    /// Optional promise/status badge label
    #[arg(long)]
    pub promise_label: Option<String>,
    /// Last topic title
    #[arg(long)]
    pub topic: Option<String>,
    /// Last topic status
    #[arg(long)]
    pub status: Option<String>,
    /// What they are waiting for from you
    #[arg(long)]
    pub waiting_for: Option<String>,
    /// Reply target author
    #[arg(long)]
    pub reply_author: Option<String>,
    /// Reply target time
    #[arg(long)]
    pub reply_time: Option<String>,
    /// Reply target quote text
    #[arg(long)]
    pub reply_text: Option<String>,
    /// Context summary for long threads
    #[arg(long)]
    pub context_summary: Option<String>,
    /// Additional draft variant formatted as "Label::Text"
    #[arg(long = "variant")]
    pub variants: Vec<String>,
    /// Full JSON payload matching OutboxCreateIn (overrides individual flags)
    #[arg(long)]
    pub json_input: Option<String>,
    /// Output created item as JSON
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ListArgs {
    /// Filter by state: pending, snoozed, done
    #[arg(long)]
    pub state: Option<String>,
    /// Output JSON
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct IdArgs {
    /// Outbox item ID
    pub id: String,
}

#[derive(Debug, Args)]
pub struct SnoozeArgs {
    /// Outbox item ID
    pub id: String,
    /// Hours to snooze from now (default: 2)
    #[arg(long, default_value_t = 2)]
    pub hours: i64,
    /// Explicit wake timestamp in epoch milliseconds
    #[arg(long)]
    pub until: Option<i64>,
}

pub fn run(command: &OutboxCommand) -> Result<Output, Error> {
    let dir = outbox_dir().map_err(|e| Error::internal(e.to_string()))?;
    let store = OutboxStore::open(&dir).map_err(Error::internal)?;
    match command {
        OutboxCommand::Add(args) => run_add(&store, args),
        OutboxCommand::List(args) => run_list(&store, args),
        OutboxCommand::Done(args) => {
            let item = store.mark_done(&args.id).map_err(Error::usage)?;
            notify_desktop(store.dir());
            Ok(Output::new(&item, format!("Marked {} done.", item.id)))
        }
        OutboxCommand::Snooze(args) => {
            let until = args
                .until
                .unwrap_or_else(|| now_ms() + args.hours.max(1) * 3_600_000);
            let item = store.snooze(&args.id, until).map_err(Error::usage)?;
            notify_desktop(store.dir());
            Ok(Output::new(
                &item,
                format!("Snoozed {} until {}.", item.id, until),
            ))
        }
        OutboxCommand::Restore(args) => {
            let item = store.restore(&args.id).map_err(Error::usage)?;
            notify_desktop(store.dir());
            Ok(Output::new(
                &item,
                format!("Restored {} to pending.", item.id),
            ))
        }
    }
}

fn run_add(store: &OutboxStore, args: &AddArgs) -> Result<Output, Error> {
    let input = if let Some(raw) = &args.json_input {
        serde_json::from_str::<OutboxCreateIn>(raw)
            .map_err(|e| Error::usage(format!("invalid --json-input: {e}")))?
    } else {
        let who = args
            .who
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .ok_or_else(|| Error::usage("--who is required unless --json-input is used"))?;
        let draft_text = args
            .draft
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .ok_or_else(|| Error::usage("--draft is required unless --json-input is used"))?;
        let last_topic = match (&args.topic, &args.status, &args.waiting_for) {
            (None, None, None) => None,
            (topic, status, waiting_for) => Some(OutboxLastTopic {
                topic: topic.clone().unwrap_or_default(),
                status: status.clone().unwrap_or_default(),
                waiting_for: waiting_for.clone().unwrap_or_default(),
            }),
        };
        let reply_target = match (&args.reply_author, &args.reply_time, &args.reply_text) {
            (None, None, None) => None,
            (author, time, text) => Some(OutboxReplyTarget {
                author: author.clone().unwrap_or_default(),
                time: time.clone().unwrap_or_default(),
                text: text.clone().unwrap_or_default(),
            }),
        };
        let variants = args
            .variants
            .iter()
            .filter_map(|raw| {
                let (label, text) = raw.split_once("::")?;
                Some(OutboxVariant {
                    label: label.trim().to_owned(),
                    text: text.trim().to_owned(),
                })
            })
            .collect();
        OutboxCreateIn {
            channel: OutboxChannel::parse(&args.channel),
            who,
            where_: args.r#where.clone(),
            deep_link: args.deep_link.clone(),
            urgency: OutboxUrgency::parse(&args.urgency),
            promise_label: args.promise_label.clone(),
            last_topic,
            reply_target,
            context_messages: Vec::new(),
            context_summary: args.context_summary.clone(),
            variants,
            active_variant_index: 0,
            draft_text,
            state: None,
        }
    };

    let item = store.create(input).map_err(Error::usage)?;
    notify_desktop(store.dir());
    let human = if args.json {
        serde_json::to_string_pretty(&item).map_err(|e| Error::internal(e.to_string()))?
    } else {
        format!(
            "Added {} ({} · {})",
            item.id,
            item.channel.display_name(),
            item.who
        )
    };
    Ok(Output::new(&item, human))
}

fn run_list(store: &OutboxStore, args: &ListArgs) -> Result<Output, Error> {
    let (items, woken) = store.list_with_woken().map_err(Error::internal)?;
    if woken {
        notify_desktop(store.dir());
    }
    let filter_state = args
        .state
        .as_deref()
        .map(|s| match s.to_ascii_lowercase().as_str() {
            "done" | "sent" => OutboxState::Done,
            "snoozed" => OutboxState::Snoozed,
            _ => OutboxState::Pending,
        });
    let filtered: Vec<_> = items
        .into_iter()
        .filter(|item| filter_state.is_none_or(|st| item.state == st))
        .collect();
    let human = if args.json {
        serde_json::to_string_pretty(&filtered).map_err(|e| Error::internal(e.to_string()))?
    } else if filtered.is_empty() {
        "Outbox is empty.".to_owned()
    } else {
        filtered
            .iter()
            .map(|item| {
                let state = match item.state {
                    OutboxState::Pending => "pending",
                    OutboxState::Snoozed => "snoozed",
                    OutboxState::Done => "done",
                };
                let who = sanitize_terminal(&item.who);
                let preview =
                    sanitize_terminal(&item.draft_text.chars().take(72).collect::<String>());
                format!(
                    "{} [{}] {} · {} — {}",
                    item.id,
                    state,
                    item.channel.display_name(),
                    who,
                    preview
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    Ok(Output::new(&filtered, human))
}

fn sanitize_terminal(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

pub fn mcp_def() -> Value {
    json!({
        "name": "propose_reply",
        "description": "Queue a human-approved draft reply in the TMGR Desktop Outbox. Never sends directly; the owner reviews, optionally edits, copies and opens the target app.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "channel": {
                    "type": "string",
                    "enum": ["telegram", "jira", "gitlab", "rocketchat", "slack", "email", "other"],
                    "description": "Target channel"
                },
                "who": {"type": "string", "minLength": 1, "description": "Recipient, channel, or issue title"},
                "where": {"type": "string", "description": "Location context (e.g. Direct message, #backend-team, OPS-482)"},
                "deepLink": {"type": "string", "description": "Optional deep link (https://, http://, tg://, slack://, mailto:)"},
                "urgency": {"type": "string", "enum": ["urgent", "promise", "normal"]},
                "promiseLabel": {"type": "string"},
                "lastTopic": {
                    "type": "object",
                    "properties": {
                        "topic": {"type": "string"},
                        "status": {"type": "string"},
                        "waitingFor": {"type": "string"}
                    },
                    "required": ["topic", "status", "waitingFor"]
                },
                "replyTarget": {
                    "type": "object",
                    "properties": {
                        "author": {"type": "string"},
                        "time": {"type": "string"},
                        "text": {"type": "string"}
                    },
                    "required": ["author", "time", "text"]
                },
                "contextMessages": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "author": {"type": "string"},
                            "time": {"type": "string"},
                            "text": {"type": "string"},
                            "isTarget": {"type": "boolean"}
                        },
                        "required": ["author", "time", "text"]
                    }
                },
                "contextSummary": {"type": "string"},
                "variants": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "label": {"type": "string"},
                            "text": {"type": "string"}
                        },
                        "required": ["label", "text"]
                    }
                },
                "activeVariantIndex": {"type": "integer", "minimum": 0},
                "draftText": {"type": "string", "minLength": 1, "description": "Initial draft reply text"}
            },
            "required": ["channel", "who", "draftText"],
            "additionalProperties": false
        }
    })
}

pub fn mcp_call(args: &Value) -> Value {
    let input: OutboxCreateIn = match serde_json::from_value(args.clone()) {
        Ok(v) => v,
        Err(e) => return crate::cmd::mcp::arg_err(&e.to_string()),
    };
    let dir = match outbox_dir() {
        Ok(d) => d,
        Err(e) => return crate::cmd::mcp::text_result(format!("error: {e}"), true),
    };
    let store = match OutboxStore::open(&dir) {
        Ok(s) => s,
        Err(e) => return crate::cmd::mcp::text_result(format!("error: {e}"), true),
    };
    match store.create(input) {
        Ok(item) => {
            notify_desktop(store.dir());
            crate::cmd::mcp::text_result(
                json!({
                    "status": "queued",
                    "id": item.id,
                    "channel": item.channel,
                    "who": item.who
                })
                .to_string(),
                false,
            )
        }
        Err(e) => crate::cmd::mcp::arg_err(&e),
    }
}
