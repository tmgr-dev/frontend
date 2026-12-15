use crate::cmd::decisions::{
    self, agent_name, check_checked, default_wait, event_text, fact_checked, parent_pid,
    parse_check, parse_fact, pending_json, priority_checked, reason_checked, scope_checked,
    send_card_full_meta, send_priority_with, send_withdraw_bulk, send_withdraw_with, source,
    wait_cards, SentFull, Spec, Waited, KINDS, MAX_CODE_BYTES, MAX_CONTEXT, MAX_TITLE,
};
use crate::cmd::mcp::{arg_err, bool_arg, int_arg, str_arg, text_result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tmgr_ipc::decisions::{
    Cancel, CardPatch, Client, CodeIn, DiffSpec, Found, LineComment, PatchIn, Source, WaitCard,
    MAX_BULK_WITHDRAW, MAX_PATCH_BYTES, MAX_WAIT_CARDS, MAX_WITHDRAW_REASON, OUTCOME_DUPLICATE,
    OUTCOME_SIMILAR, PRIORITIES, SCOPE_CREATOR, SCOPE_WORKSPACE,
};
use tmgr_ipc::decisions::{MAX_DIFFS, MAX_PATCHES};

static CLIENT: Mutex<String> = Mutex::new(String::new());
static CURSORS: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

const MAX_REPLY: usize = 16 * 1024;

pub fn note_client(name: Option<&str>) {
    if let (Some(n), Ok(mut c)) = (name, CLIENT.lock()) {
        *c = n.chars().take(100).collect();
    }
}

pub(crate) fn client_agent() -> &'static str {
    agent_name(
        CLIENT
            .lock()
            .map(|c| c.clone())
            .unwrap_or_default()
            .as_str(),
    )
}

fn cursor(card_id: &str) -> u64 {
    CURSORS
        .lock()
        .ok()
        .and_then(|m| m.as_ref().and_then(|m| m.get(card_id).copied()))
        .unwrap_or(0)
}

fn advance(card_id: &str, seq: u64) {
    if let Ok(mut m) = CURSORS.lock() {
        let e = m
            .get_or_insert_with(HashMap::new)
            .entry(card_id.to_string())
            .or_insert(0);
        *e = (*e).max(seq);
    }
}

const FIND_UNAVAILABLE: &str = "error: the Decisions inbox could not be reached or is too old for find_answers (update the desktop app)";
const SIMILAR_HINT: &str = "An earlier card on this task looks like the same question. Reuse its answer (dismissed=true means the owner declined to answer, not a choice), or if it is still open call get_answer with its card_id; if your question really differs, call ask_owner again with force_new:true and a new key.";

pub fn is_decisions_tool(name: &str) -> bool {
    matches!(
        name,
        "ask_owner"
            | "get_answer"
            | "reply_owner"
            | "find_answers"
            | "withdraw_card"
            | "withdraw_cards"
            | "set_card_priority"
    )
}

pub fn defs() -> Vec<Value> {
    let wait = json!({"type": "integer", "minimum": 0, "maximum": 3600, "description": "Seconds to wait for the owner (default 600; 0 only checks). If the MCP client times out tool calls early (Codex: tool_timeout_sec, default 60), use a smaller value and call get_answer again."});
    vec![
        json!({
            "name": "ask_owner",
            "description": "Before asking, call find_answers for the same task: the owner often already answered. If ask_owner returns status similar_answered, use that answer instead of asking again. Ask the owner a question and wait for the answer in the TMGR desktop Decisions inbox. Call it for decisions, reviews and release gates: anything where you would otherwise guess or stop and wait for the human. Give a short title, the question, and the options when the answer is a choice (set recommended to the option you advise). Add facts, checks, repo/base/head or repos (the owner sees the diffs and can comment on lines), patches (diff text you hold, no repository needed), code (one code block: file, text, optional start), task, prs, commits, tags and links when useful. Line comments on a card with 2 or more diff groups (repos plus patches) arrive as file = \"<label>:<path>\" where the label is the repository folder name (a second one gets -2) or the patch label; with one group the file is the plain path. Keep the repos order when you resend so the labels stay stable. To resend a question instead of piling up cards, pass key or replaces. key names one question for good: the same key from the same agent and working directory updates the still-open card in place (same card_id, queue position and messages), and if the owner already answered or dismissed it nothing is reopened and the existing answer is returned; a new round of the question needs a new key. A deliberate new round of a question the owner already answered needs force_new:true together with a new key. The key is scoped to (agent, working directory, key), so a resend from another worktree needs replaces (the card_id returned the first time), which wins over key. Always use the card_id the call returns. On a card with 2 or more options the owner may tick several options and add a note to each (you cannot force a single pick): choice and choice_label are only the first pick, so read every pick from choices. Returns JSON: an event with type \"answer\" (choice and choice_label are the first pick, choices is [{id, label, note}] with every pick and its note, note, free_text, line_comments; deferred=true means the owner postponed the decision: continue other work and call get_answer later; dismissed=true means they declined to answer) or type \"message\" (an interim owner comment, chat message or fix request: address it, then call reply_owner with your reply). If nothing arrives in time it returns {\"status\":\"pending\",\"card_id\":...}: continue other work and call get_answer with that card_id later. The card is queued even when the desktop is not running. When the owner's chat messages change the facts or options, update the card with the card field of reply_owner in the same call as your reply instead of sending a new card.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": {"type": "string", "minLength": 1, "maxLength": MAX_TITLE, "description": "One-line headline of the card"},
                    "question": {"type": "string", "description": "What you need decided"},
                    "context": {"type": "string", "maxLength": MAX_CONTEXT, "description": "Background in Markdown"},
                    "kind": {"type": "string", "enum": KINDS, "description": "Default decision"},
                    "blocking": {"type": "boolean", "description": "Whether you cannot continue without the answer (default true)"},
                    "priority": {"type": "string", "enum": PRIORITIES, "description": "How soon the owner should look at it. The owner's list is sorted by it. Default medium; use urgent only when work is stuck on the answer."},
                    "options": {
                        "type": "array",
                        "maxItems": 9,
                        "items": {"anyOf": [
                            {"type": "string"},
                            {"type": "object", "properties": {"label": {"type": "string"}, "recommended": {"type": "boolean"}}, "required": ["label"], "additionalProperties": false}
                        ]},
                        "description": "Choices, as labels or {label, recommended}"
                    },
                    "recommended": {"type": "integer", "minimum": 1, "maximum": 9, "description": "1-based number of the recommended option"},
                    "facts": {"type": "array", "maxItems": 50, "items": {"anyOf": [
                        {"type": "string", "description": "STATE:TEXT with STATE ok, bad or wait"},
                        {"type": "object", "properties": {"state": {"type": "string", "enum": ["ok", "bad", "wait"]}, "text": {"type": "string"}, "link": {"type": "string", "description": "http(s) URL"}}, "required": ["state", "text"], "additionalProperties": false}
                    ]}},
                    "checks": {"type": "array", "maxItems": 50, "items": {"anyOf": [
                        {"type": "string", "description": "STATE:TEXT with STATE ok, bad or todo"},
                        {"type": "object", "properties": {"state": {"type": "string", "enum": ["ok", "bad", "todo"]}, "text": {"type": "string"}}, "required": ["state", "text"], "additionalProperties": false}
                    ]}},
                    "repo": {"type": "string", "description": "Local git repository to show the diff of"},
                    "base": {"type": "string", "description": "Base ref of the diff (with repo)"},
                    "head": {"type": "string", "description": "Head ref of the diff (default: the working tree)"},
                    "task": {"type": "string", "description": "Task reference or http(s) URL"},
                    "pr": {"type": "string", "description": "Pull request http(s) URL or reference"},
                    "repos": {"type": "array", "maxItems": MAX_DIFFS, "items": {
                        "type": "object",
                        "properties": {
                            "repo": {"type": "string", "description": "Local git repository"},
                            "base": {"type": "string", "description": "Base ref"},
                            "head": {"type": "string", "description": "Head ref (default: the working tree)"}
                        },
                        "required": ["repo"],
                        "additionalProperties": false
                    }, "description": "More repositories to show; with repo, the repo field comes first. At most 8 repositories in all. Keep the order when you resend."},
                    "patches": {"type": "array", "maxItems": MAX_PATCHES, "items": {
                        "type": "object",
                        "properties": {
                            "label": {"type": "string", "description": "Name shown for the patch and used in line comment file names (default patch)"},
                            "text": {"type": "string", "description": "Unified diff text"}
                        },
                        "required": ["text"],
                        "additionalProperties": false
                    }, "description": "Diffs given as text. At most 8, 1 MiB in total; a bigger card is refused, never cut."},
                    "code": {"type": "object", "properties": {
                        "file": {"type": "string", "description": "File name shown above the code; name it like the source file (for example src/main.rs) so the owner sees the language"},
                        "start": {"type": "integer", "minimum": 1, "description": "Number of the first line (default 1)"},
                        "text": {"type": "string", "description": "The code, at most 64 KiB; a bigger block is refused, never cut"}
                    }, "required": ["file", "text"], "additionalProperties": false, "description": "One code block to show on the card."},
                    "prs": {"type": "array", "items": {"type": "string"}, "description": "Pull requests: http(s) URL or owner/repo#123"},
                    "commits": {"type": "array", "items": {"type": "string"}, "description": "Commits: URL or owner/repo@<7-40 hex sha>"},
                    "tags": {"type": "array", "items": {"type": "string"}, "description": "Release tags: URL or owner/repo@tag"},
                    "links": {"type": "array", "items": {"type": "string"}, "description": "Other links: [LABEL=]URL. Only http and https; at most 50 links in all."},
                    "replaces": {"type": "string", "description": "card_id of an earlier card to update in place (wins over key). Needed to resend from another worktree. If that card is already answered or dismissed the existing answer is returned."},
                    "key": {"type": "string", "maxLength": 200, "description": "Names one question for good. The same key from the same agent and working directory updates the open card instead of creating another; a new round needs a new key, and with force_new:true. Scope is (agent, working directory, key)."},
                    "force_new": {"type": "boolean", "description": "Set true for a deliberate new round of a question that earlier cards on the same task already asked. Without it, ask_owner returns the similar earlier card (status similar_answered) instead of creating a new one. Pass it with a new key."},
                    "supersede": {"type": "boolean", "description": "When true and an open/deferred card already exists for the same PR and head commit, automatically withdraw the older duplicate card(s) linked to this new card instead of returning a duplicate."},
                    "waitSeconds": wait
                },
                "required": ["title"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "get_answer",
            "description": "Collect the owner's answer to a card created by ask_owner that came back pending (or was deferred). Waits up to waitSeconds for the next event after the ones already returned in this session: an \"answer\" (final unless deferred=true) or a \"message\" (an interim owner comment: address it, then call reply_owner). When the owner may have ticked several options, choices lists every pick as {id, label, note} (choice is the first one). Pass card_ids (up to 64) to cover several cards with one wait: it returns the first event from any of them, and the event JSON includes its card_id. For a card from propose_action the final answer carries approved and result. Returns {\"status\":\"pending\",\"card_id\":...} when nothing new arrived (with card_ids: {\"status\":\"pending\",\"card_ids\":[...]}).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "card_id": {"type": "string", "description": "card_id from ask_owner"},
                    "card_ids": {"type": "array", "minItems": 1, "maxItems": MAX_WAIT_CARDS, "items": {"type": "string"}, "description": "Several card_ids to wait on at once; merged with card_id. Either card_id or card_ids is required."},
                    "waitSeconds": wait
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "find_answers",
            "description": "Look up the owner's past answers in the TMGR desktop Decisions inbox: answered and dismissed cards, newest first, filtered by task (TM-123 or a task URL), by key prefix or by text (query: every word must occur in the title, question, choice, free text or note). Each result gives the choice, choices (every pick with its label and note, when the owner picked several or added a note), free text, note and state (dismissed=true means the owner declined to answer). Call it before ask_owner: the owner often already answered the same question. Returns {\"answers\":[...]}.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "task": {"type": "string", "minLength": 1, "maxLength": 2000, "description": "Task reference (TM-123) or http(s) URL"},
                    "key": {"type": "string", "minLength": 1, "maxLength": 200, "description": "Prefix of the card key"},
                    "query": {"type": "string", "minLength": 1, "maxLength": 2000, "description": "Words that must all occur in the card text"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 50, "description": "How many cards to return (default 10)"}
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "reply_owner",
            "description": "Answer an interim \"message\" event from the owner (a thread comment, chat message or fix request) on a card, then wait for the next event like get_answer. When your reply changes facts, options or the question, send the same update in the card field in this call, so the card on the owner's screen matches what you wrote (text and card are applied together; the card shows an \"Updated\" line in the chat). card is a patch: fields you omit stay, a field you send replaces that whole field (options replaces the whole option list, ids are positional; recommended alone moves the star to that 1-based option; facts, checks, prs, commits, tags and links replace the whole list of that kind). It follows the same validation and limits as ask_owner. A card that is already answered or dismissed is not changed, but your text is still posted and the result says card_patch refused. Use line_replies to answer comments on specific lines of the diff. A text-only reply goes to the general chat, unless the owner has no unanswered chat message and exactly one line thread is waiting for you: then it is posted in that thread. If two or more line threads are waiting the call is refused with the list; answer them with line_replies.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "card_id": {"type": "string", "description": "card_id of the card"},
                    "text": {"type": "string", "maxLength": MAX_REPLY, "description": "Your reply. Goes to the general chat, or to the single line thread waiting for you when the chat has no unanswered owner message; refused when two or more line threads are waiting (use line_replies)"},
                    "card": {
                        "type": "object",
                        "description": "Optional patch of the card itself, applied in the same call as the reply. Omitted fields stay as they are",
                        "properties": {
                            "title": {"type": "string", "minLength": 1, "maxLength": MAX_TITLE},
                            "question": {"type": "string", "maxLength": MAX_CONTEXT, "description": "New question; an empty string removes it"},
                            "context": {"type": "string", "maxLength": MAX_CONTEXT, "description": "New context (Markdown); an empty string removes it"},
                            "options": {"type": "array", "maxItems": 9, "description": "The full new option list (strings or {label, recommended}); replaces the old one"},
                            "recommended": {"type": "integer", "minimum": 1, "maximum": 9, "description": "1-based option to recommend"},
                            "facts": {"type": "array", "description": "Full new list, same format as ask_owner facts"},
                            "checks": {"type": "array", "description": "Full new list, same format as ask_owner checks"},
                            "prs": {"type": "array", "items": {"type": "string"}},
                            "commits": {"type": "array", "items": {"type": "string"}},
                            "tags": {"type": "array", "items": {"type": "string"}},
                            "links": {"type": "array", "items": {"type": "string"}}
                        },
                        "additionalProperties": false
                    },
                    "line_replies": {"type": "array", "maxItems": 50, "items": {
                        "type": "object",
                        "properties": {"file": {"type": "string"}, "line": {"type": "integer", "minimum": 1}, "side": {"type": "string", "enum": ["old", "new"], "description": "old = the deleted line, new = the added or unchanged line; omit to join the thread already on that line"}, "text": {"type": "string"}},
                        "required": ["file", "line", "text"],
                        "additionalProperties": false
                    }},
                    "waitSeconds": wait
                },
                "required": ["card_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "propose_action",
            "description": "Propose a write action for the owner to approve in the TMGR desktop Decisions inbox: kind comment (comment on a task), task (create a task), pr (GitHub pull request for an already pushed branch) or tag (GitHub release tag). The action runs only if the owner approves it, from the exact payload the owner saw; the owner may edit the text fields first (comment text, task title and description, PR title and body, tag name). If the owner rejects, get_answer returns choice \"reject\" with the reason in note or free_text and nothing runs; if the owner approves, it returns choice \"approve\" with approved (the final payload and edited=true when the owner changed it) and result ({ok, url, sha, error}). This call does not wait: it returns {status, card_id} at once and you collect the outcome with get_answer. It is refused when the desktop app is not running or too old; action cards are never queued. Per kind: comment needs task (TM-12 or a numeric id) and text; task needs workspace (id or code) and title, optional description, category_id, status_id; pr needs title, optional body, branch (default current), base (default the default branch of origin), repo_dir; the branch must already be pushed to github.com origin; tag needs name, optional target (default HEAD, must be on a remote branch), repo_dir. Text limits: title 255 bytes, text 6000 bytes, at most 50 commits; over the limit is refused, not cut.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": {"type": "string", "enum": ["comment", "task", "pr", "tag"]},
                    "task": {"type": "string", "minLength": 1, "maxLength": 100, "description": "comment: task key (TM-12) or numeric id"},
                    "text": {"type": "string", "minLength": 1, "maxLength": 6000, "description": "comment: the comment text"},
                    "workspace": {"type": "string", "minLength": 1, "maxLength": 100, "description": "task: workspace id or code"},
                    "title": {"type": "string", "minLength": 1, "maxLength": 255, "description": "task or pr: title"},
                    "description": {"type": "string", "maxLength": 6000, "description": "task: description"},
                    "category_id": {"type": "integer", "minimum": 1, "description": "task: project category id"},
                    "status_id": {"type": "integer", "minimum": 1, "description": "task: status id"},
                    "body": {"type": "string", "maxLength": 6000, "description": "pr: description"},
                    "branch": {"type": "string", "maxLength": 100, "description": "pr: head branch (default: the current branch of repo_dir)"},
                    "base": {"type": "string", "maxLength": 100, "description": "pr: base branch (default: the default branch of origin)"},
                    "name": {"type": "string", "minLength": 1, "maxLength": 100, "description": "tag: the tag name"},
                    "target": {"type": "string", "maxLength": 200, "description": "tag: revision to tag (default HEAD)"},
                    "repo_dir": {"type": "string", "maxLength": 4096, "description": "pr or tag: git repository (default: the working directory)"}
                },
                "required": ["kind"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "withdraw_card",
            "description": "Withdraw an open or deferred card because it is wrong, a duplicate or no longer relevant, so the owner stops seeing it as pending. The reason is REQUIRED (1 to 500 characters) and is shown to the owner; say plainly why. By default (scope: \"creator\") only the creating session can withdraw it; pass scope: \"workspace\" to withdraw cards from other or stopped sessions in the same workspace/repo (or legacy cards without creator identity). An answered or dismissed card cannot be withdrawn: the answer wins, get_answer returns it. If the owner wrote on the card and you have not read it yet, withdraw is refused: read it with get_answer first. Calling it again on a withdrawn card is safe (status already_withdrawn).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "card_id": {"type": "string", "description": "card_id of the card to withdraw"},
                    "reason": {"type": "string", "minLength": 1, "maxLength": MAX_WITHDRAW_REASON, "description": "Why the card is withdrawn; shown to the owner (required)"},
                    "scope": {"type": "string", "enum": [SCOPE_CREATOR, SCOPE_WORKSPACE], "description": "Authorization scope: \"creator\" (default) or \"workspace\" (same workspace/repo or legacy cards)"},
                    "superseded_by": {"type": "string", "description": "Optional card_id that supersedes this card (recorded in the audit trail)"}
                },
                "required": ["card_id", "reason"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "withdraw_cards",
            "description": "Bulk-withdraw open or deferred cards by card_ids, key_prefix, or PR/MR reference. Returns per-card results (withdrawn, already_withdrawn, skipped, or matched when dry_run=true). Pass scope: \"workspace\" to maintain cards created by other or stopped sessions in the same workspace/repo.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "card_ids": {
                        "type": "array",
                        "items": {"type": "string"},
                        "maxItems": MAX_BULK_WITHDRAW,
                        "description": "Explicit card_ids to withdraw (optional if key_prefix or pr is given)"
                    },
                    "key_prefix": {"type": "string", "minLength": 1, "maxLength": 200, "description": "Withdraw open/deferred cards whose key starts with this prefix"},
                    "pr": {"type": "string", "minLength": 1, "maxLength": 2000, "description": "Withdraw open/deferred cards linked to this PR/MR (URL, owner/repo#N, or !N/#N)"},
                    "reason": {"type": "string", "minLength": 1, "maxLength": MAX_WITHDRAW_REASON, "description": "Why the cards are withdrawn; shown to the owner (required)"},
                    "scope": {"type": "string", "enum": [SCOPE_CREATOR, SCOPE_WORKSPACE], "description": "Authorization scope: \"creator\" (default) or \"workspace\""},
                    "superseded_by": {"type": "string", "description": "Optional card_id that supersedes the withdrawn cards (never withdrawn itself)"},
                    "dry_run": {"type": "boolean", "description": "When true, preview matched/already_withdrawn/skipped cards without modifying anything"}
                },
                "required": ["reason"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "set_card_priority",
            "description": "Change the priority of an open or deferred card. The owner's list is sorted by priority (urgent, high, medium, low). By default (scope: \"creator\") only the creating session can change it; pass scope: \"workspace\" for cards in the same workspace/repo.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "card_id": {"type": "string", "description": "card_id of the card"},
                    "priority": {"type": "string", "enum": PRIORITIES},
                    "scope": {"type": "string", "enum": [SCOPE_CREATOR, SCOPE_WORKSPACE], "description": "Authorization scope: \"creator\" (default) or \"workspace\""}
                },
                "required": ["card_id", "priority"],
                "additionalProperties": false
            }
        }),
    ]
}

fn wait_arg(a: &Value) -> Result<Duration, String> {
    Ok(int_arg(a, "waitSeconds", 0, 3600)?
        .map(|n| Duration::from_secs(n as u64))
        .unwrap_or_else(default_wait))
}

fn items<'a>(a: &'a Value, key: &str) -> Result<&'a [Value], String> {
    match a.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(v)) => Ok(v),
        Some(_) => Err(format!("{key} must be an array")),
    }
}

fn parse_spec(a: &Value) -> Result<Spec, String> {
    let title = str_arg(a, "title", 1, MAX_TITLE)?.ok_or("title is required")?;
    let mut spec = Spec {
        title: title.to_string(),
        question: str_arg(a, "question", 0, MAX_CONTEXT)?.map(str::to_string),
        context: str_arg(a, "context", 0, MAX_CONTEXT)?.map(str::to_string),
        kind: str_arg(a, "kind", 0, 20)?.unwrap_or("decision").to_string(),
        blocking: bool_arg(a, "blocking")?.unwrap_or(true),
        recommended: int_arg(a, "recommended", 1, 9)?.map(|n| n as usize),
        force_new: Some(bool_arg(a, "force_new")?.unwrap_or(false)),
        supersede: bool_arg(a, "supersede")?.unwrap_or(false),
        priority: str_arg(a, "priority", 1, 10)?.map(str::to_string),
        repo: str_arg(a, "repo", 1, 4096)?.map(str::to_string),
        base: str_arg(a, "base", 1, 300)?.map(str::to_string),
        head: str_arg(a, "head", 1, 300)?.map(str::to_string),
        task: str_arg(a, "task", 1, 2000)?.map(str::to_string),
        prs: str_arg(a, "pr", 1, 2000)?
            .map(str::to_string)
            .into_iter()
            .collect(),
        replaces: str_arg(a, "replaces", 1, 64)?.map(str::to_string),
        key: str_arg(a, "key", 1, 200)?.map(str::to_string),
        ..Spec::default()
    };
    for r in items(a, "repos")? {
        spec.diffs.push(DiffSpec {
            repo: str_arg(r, "repo", 1, 4096)?
                .ok_or("repos need repo")?
                .to_string(),
            base: str_arg(r, "base", 1, 300)?.map(str::to_string),
            head: str_arg(r, "head", 1, 300)?.map(str::to_string),
        });
    }
    for p in items(a, "patches")? {
        spec.patches.push(PatchIn {
            label: str_arg(p, "label", 0, MAX_TITLE)?
                .unwrap_or_default()
                .to_string(),
            text: str_arg(p, "text", 1, MAX_PATCH_BYTES)?
                .ok_or("patches need text")?
                .to_string(),
        });
    }
    spec.code = match a.get("code") {
        None | Some(Value::Null) => None,
        Some(c @ Value::Object(_)) => Some(CodeIn {
            file: str_arg(c, "file", 1, MAX_TITLE)?
                .ok_or("code needs file")?
                .to_string(),
            start: int_arg(c, "start", 1, u32::MAX as i64)?.map_or(1, |n| n as u32),
            text: str_arg(c, "text", 1, MAX_CODE_BYTES)?
                .ok_or("code needs text")?
                .to_string(),
        }),
        Some(_) => return Err("code must be an object".into()),
    };
    for (key, list) in [
        ("prs", &mut spec.prs),
        ("commits", &mut spec.commits),
        ("tags", &mut spec.tags),
        ("links", &mut spec.links),
    ] {
        for v in items(a, key)? {
            let s = v.as_str().ok_or_else(|| format!("{key} must be strings"))?;
            list.push(s.to_string());
        }
    }
    for (i, o) in items(a, "options")?.iter().enumerate() {
        match o {
            Value::String(s) => spec.options.push(s.clone()),
            Value::Object(_) => {
                let label = str_arg(o, "label", 1, MAX_TITLE)?.ok_or("option label is required")?;
                spec.options.push(label.to_string());
                if bool_arg(o, "recommended")? == Some(true) && spec.recommended.is_none() {
                    spec.recommended = Some(i + 1);
                }
            }
            _ => return Err("options must be strings or {label, recommended}".into()),
        }
    }
    for f in items(a, "facts")? {
        spec.facts.push(match f {
            Value::String(s) => parse_fact(s)?,
            Value::Object(_) => fact_checked(
                serde_json::from_value(f.clone()).map_err(|_| "facts need state and text")?,
            )?,
            _ => return Err("facts must be strings or objects".into()),
        });
    }
    for c in items(a, "checks")? {
        spec.checks.push(match c {
            Value::String(s) => parse_check(s)?,
            Value::Object(_) => check_checked(
                serde_json::from_value(c.clone()).map_err(|_| "checks need state and text")?,
            )?,
            _ => return Err("checks must be strings or objects".into()),
        });
    }
    Ok(spec)
}

fn card_id_arg(a: &Value) -> Result<String, String> {
    let id = str_arg(a, "card_id", 1, 64)?.ok_or("card_id is required")?;
    if !tmgr_ipc::decisions::valid_card_id(id) {
        return Err("card_id is not a card id".into());
    }
    Ok(id.to_string())
}

fn card_ids_arg(a: &Value) -> Result<Vec<String>, String> {
    let mut ids: Vec<String> = Vec::new();
    let mut add = |id: &str| {
        if !tmgr_ipc::decisions::valid_card_id(id) {
            return Err("card_id is not a card id".to_string());
        }
        if !ids.iter().any(|i| i == id) {
            ids.push(id.to_string());
        }
        Ok(())
    };
    if let Some(id) = str_arg(a, "card_id", 1, 64)? {
        add(id)?;
    }
    match a.get("card_ids") {
        None | Some(Value::Null) => {}
        Some(Value::Array(list)) => {
            for v in list {
                let id = v.as_str().ok_or("card_ids must be strings")?;
                add(id)?;
            }
        }
        Some(_) => return Err("card_ids must be an array".into()),
    }
    if ids.is_empty() {
        return Err("card_id or card_ids is required".into());
    }
    if ids.len() > MAX_WAIT_CARDS {
        return Err(format!("at most {MAX_WAIT_CARDS} cards can be waited on"));
    }
    Ok(ids)
}

fn event_result(card_ids: &[String], waited: Waited) -> Value {
    match waited {
        Waited::Event(key, e) => {
            advance(&key, e.seq);
            text_result(
                serde_json::to_string(&*e).unwrap_or_else(|_| event_text(&e)),
                false,
            )
        }
        Waited::Pending { unreachable } => {
            let v = match card_ids {
                [id] => pending_json(id, unreachable),
                _ => {
                    let mut v = json!({"status": "pending", "card_ids": card_ids});
                    if unreachable {
                        v["note"] = Value::String(decisions::PENDING_NOTE.to_string());
                    }
                    v
                }
            };
            text_result(v.to_string(), false)
        }
        Waited::Refused(m) => text_result(format!("error: {m}"), true),
        Waited::Cancelled => text_result("error: cancelled", true),
    }
}

fn collect(
    card_ids: &[String],
    total: Duration,
    cancel: Option<&Cancel>,
    progress: &mut dyn FnMut(&str),
) -> Value {
    let cards: Vec<WaitCard> = card_ids
        .iter()
        .map(|id| WaitCard {
            card_id: id.clone(),
            since: cursor(id),
        })
        .collect();
    let waited = wait_cards(&cards, total, false, cancel, &mut || {
        progress("waiting for the owner")
    });
    event_result(card_ids, waited)
}

fn similar_answer(similar: &[Found]) -> Value {
    let best = &similar[0];
    let already_answered =
        best.dismissed || matches!(best.state.as_str(), "answered" | "dismissed");
    json!({
        "status": "similar_answered",
        "already_answered": already_answered,
        "card_id": best.card_id,
        "similar_answered": similar,
        "hint": SIMILAR_HINT,
    })
}

type FindArgs<'a> = (Option<&'a str>, Option<&'a str>, Option<&'a str>, u32);

fn find_args(a: &Value) -> Result<FindArgs<'_>, String> {
    Ok((
        str_arg(a, "task", 1, 2000)?,
        str_arg(a, "key", 1, 200)?,
        str_arg(a, "query", 1, 2000)?,
        int_arg(a, "limit", 1, 50)?.unwrap_or(10) as u32,
    ))
}

fn find_answers(a: &Value) -> Value {
    let (task, key, query, limit) = match find_args(a) {
        Ok(p) => p,
        Err(m) => return arg_err(&m),
    };
    let found = tmgr_ipc::decisions::decisions_dir()
        .and_then(|d| Client::open_in(&d))
        .and_then(|c| c.find(task, key, query, Some(limit)));
    match found {
        Ok(answers) => text_result(json!({"answers": answers}).to_string(), false),
        Err(_) => text_result(FIND_UNAVAILABLE, true),
    }
}

fn ask_owner(
    a: &Value,
    cancel: Option<&Cancel>,
    meta_session: Option<&str>,
    progress: &mut dyn FnMut(&str),
) -> Value {
    let parsed = parse_spec(a).and_then(|s| {
        let wait = wait_arg(a)?;
        let card = s.into_card("mcp", source(client_agent(), Some(parent_pid())))?;
        Ok((card, wait))
    });
    let (card, wait) = match parsed {
        Ok(p) => p,
        Err(m) => return arg_err(&m),
    };
    match send_card_full_meta(card, meta_session) {
        Ok(SentFull::Live(r)) if r.outcome.as_deref() == Some(OUTCOME_DUPLICATE) => {
            let existing_id = r.card_id.unwrap_or_default();
            text_result(
                json!({
                    "status": "duplicate",
                    "card_id": existing_id,
                    "existing_card_id": existing_id,
                    "existing": r.similar,
                    "hint": "An open card already exists for this PR and head commit. Wait on it with get_answer, pass supersede:true to replace it, or force_new:true to create another."
                })
                .to_string(),
                false,
            )
        }
        Ok(SentFull::Live(r))
            if r.outcome.as_deref() == Some(OUTCOME_SIMILAR) && !r.similar.is_empty() =>
        {
            text_result(similar_answer(&r.similar).to_string(), false)
        }
        Ok(SentFull::Live(r)) => collect(&[r.card_id.unwrap_or_default()], wait, cancel, progress),
        Ok(SentFull::Spooled(id)) => text_result(pending_json(&id, true).to_string(), false),
        Err(e) => text_result(format!("error: {e}"), true),
    }
}

fn card_change_error(e: &std::io::Error) -> Value {
    match e.kind() {
        std::io::ErrorKind::Unsupported => text_result(format!("error: {e}"), true),
        _ if decisions::is_refusal(e) => text_result(format!("error: {e}"), true),
        _ => text_result(format!("error: {}", decisions::DESKTOP_DOWN), true),
    }
}

fn optional_card_id(a: &Value, key: &str) -> Result<Option<String>, String> {
    match str_arg(a, key, 1, 64)? {
        None => Ok(None),
        Some(id) if tmgr_ipc::decisions::valid_card_id(id) => Ok(Some(id.to_string())),
        Some(_) => Err(format!("{key} must be a valid card_id")),
    }
}

fn withdraw_card(a: &Value) -> Value {
    let parsed = card_id_arg(a).and_then(|id| {
        let reason = reason_checked(str_arg(a, "reason", 0, 100_000)?.unwrap_or_default())?;
        let scope = str_arg(a, "scope", 1, 20)?.map(scope_checked).transpose()?;
        let superseded_by = optional_card_id(a, "superseded_by")?;
        Ok((id, reason, scope, superseded_by))
    });
    let (id, reason, scope, superseded_by) = match parsed {
        Ok(p) => p,
        Err(m) => return arg_err(&m),
    };
    match send_withdraw_with(
        &id,
        &reason,
        true,
        scope.as_deref(),
        Some(client_agent()),
        superseded_by.as_deref(),
    ) {
        Ok(status) => text_result(json!({"status": status, "card_id": id}).to_string(), false),
        Err(e) => card_change_error(&e),
    }
}

fn withdraw_cards(a: &Value) -> Value {
    let parsed = (|| -> Result<_, String> {
        let reason = reason_checked(str_arg(a, "reason", 0, 100_000)?.unwrap_or_default())?;
        let scope = str_arg(a, "scope", 1, 20)?.map(scope_checked).transpose()?;
        let superseded_by = optional_card_id(a, "superseded_by")?;
        let key_prefix = str_arg(a, "key_prefix", 1, 200)?.map(str::to_string);
        let pr = str_arg(a, "pr", 1, 2000)?.map(str::to_string);
        let dry_run = bool_arg(a, "dry_run")?.unwrap_or(false);
        let raw_ids = items(a, "card_ids")?;
        if raw_ids.len() > MAX_BULK_WITHDRAW {
            return Err(format!(
                "card_ids must have at most {MAX_BULK_WITHDRAW} items"
            ));
        }
        let mut ids = Vec::with_capacity(raw_ids.len());
        for v in raw_ids {
            let s = v.as_str().ok_or("card_ids entries must be strings")?;
            if !tmgr_ipc::decisions::valid_card_id(s) {
                return Err(format!("invalid card_id: {s}"));
            }
            ids.push(s.to_string());
        }
        if ids.is_empty() && key_prefix.is_none() && pr.is_none() {
            return Err("provide at least one of card_ids, key_prefix, or pr".into());
        }
        Ok((ids, key_prefix, pr, reason, scope, superseded_by, dry_run))
    })();
    let (ids, key_prefix, pr, reason, scope, superseded_by, dry_run) = match parsed {
        Ok(p) => p,
        Err(m) => return arg_err(&m),
    };
    match send_withdraw_bulk(
        &ids,
        key_prefix.as_deref(),
        pr.as_deref(),
        &reason,
        true,
        scope.as_deref(),
        Some(client_agent()),
        superseded_by.as_deref(),
        dry_run,
    ) {
        Ok(res) => text_result(json!(res).to_string(), false),
        Err(e) => card_change_error(&e),
    }
}

fn set_card_priority(a: &Value) -> Value {
    let parsed = card_id_arg(a).and_then(|id| {
        let level =
            priority_checked(str_arg(a, "priority", 1, 20)?.ok_or("priority is required")?)?;
        let scope = str_arg(a, "scope", 1, 20)?.map(scope_checked).transpose()?;
        Ok((id, level, scope))
    });
    let (id, level, scope) = match parsed {
        Ok(p) => p,
        Err(m) => return arg_err(&m),
    };
    match send_priority_with(&id, &level, true, scope.as_deref(), Some(client_agent())) {
        Ok(status) => text_result(
            json!({"status": status, "card_id": id, "priority": level}).to_string(),
            false,
        ),
        Err(e) => card_change_error(&e),
    }
}

fn get_answer(a: &Value, cancel: Option<&Cancel>, progress: &mut dyn FnMut(&str)) -> Value {
    let parsed = card_ids_arg(a).and_then(|ids| Ok((ids, wait_arg(a)?)));
    match parsed {
        Ok((ids, wait)) => collect(&ids, wait, cancel, progress),
        Err(m) => arg_err(&m),
    }
}

const OLD_DESKTOP: &str = "error: this TMGR desktop is too old to update cards from a reply; nothing was posted. Update the app, or call reply_owner again without card";

const PATCH_KEYS: [&str; 11] = [
    "title",
    "question",
    "context",
    "options",
    "recommended",
    "facts",
    "checks",
    "prs",
    "commits",
    "tags",
    "links",
];

fn card_patch(a: &Value) -> Result<Option<CardPatch>, String> {
    let Some(v) = a.get("card") else {
        return Ok(None);
    };
    let obj = v.as_object().ok_or("card must be an object")?;
    if obj.is_empty() {
        return Err("card must name at least one field to change".into());
    }
    if let Some(k) = obj.keys().find(|k| !PATCH_KEYS.contains(&k.as_str())) {
        return Err(format!(
            "card.{k} cannot be patched; allowed: {}",
            PATCH_KEYS.join(", ")
        ));
    }
    let mut probe = obj.clone();
    probe.retain(|_, v| !v.is_null());
    let keys: Vec<String> = probe.keys().cloned().collect();
    let has = |k: &str| keys.iter().any(|x| x == k);
    probe
        .entry("title")
        .or_insert_with(|| Value::String("-".into()));
    let mut patch = CardPatch::default();
    if has("recommended") && !has("options") {
        let n = int_arg(&Value::Object(probe.clone()), "recommended", 1, 9)?
            .ok_or("recommended must be a number")?;
        patch.recommended = Some(n as u32);
        probe.remove("recommended");
    }
    let probe = Value::Object(probe);
    let card = parse_spec(&probe)?.into_card("mcp", Source::default())?;
    let links = |kind: &str| {
        card.links
            .items
            .iter()
            .filter(|i| i.kind == kind)
            .cloned()
            .collect::<Vec<_>>()
    };
    if has("title") {
        patch.title = Some(card.title.clone());
    }
    if has("question") {
        patch.question = Some(card.question.clone().unwrap_or_default());
    }
    if has("context") {
        patch.context = Some(card.context.clone().unwrap_or_default());
    }
    if has("options") {
        patch.options = Some(card.options.clone());
    }
    if has("facts") {
        patch.facts = Some(card.facts.clone());
    }
    if has("checks") {
        patch.checks = Some(card.checks.clone());
    }
    if has("prs") {
        let wanted = items(&probe, "prs")?.len();
        let kept = links("pr");
        if kept.len() != wanted {
            return Err("prs must be http(s) URLs or owner/repo#123".into());
        }
        patch.prs = Some(kept);
    }
    if has("commits") {
        patch.commits = Some(links("commit"));
    }
    if has("tags") {
        patch.tags = Some(links("tag"));
    }
    if has("links") {
        patch.links = Some(links("url"));
    }
    Ok(Some(patch))
}

fn with_patch_status(result: Value, status: Option<String>) -> Value {
    let Some(status) = status else {
        return result;
    };
    let is_error = result.get("isError").and_then(Value::as_bool) == Some(true);
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(mut m)) => {
            m.insert("card_patch".into(), Value::String(status));
            text_result(Value::Object(m).to_string(), is_error)
        }
        _ => result,
    }
}

fn reply_owner(a: &Value, cancel: Option<&Cancel>, progress: &mut dyn FnMut(&str)) -> Value {
    let parsed = (|| {
        let id = card_id_arg(a)?;
        let text = str_arg(a, "text", 1, MAX_REPLY)?.map(str::to_string);
        let mut lines = Vec::new();
        for r in items(a, "line_replies")? {
            let file = str_arg(r, "file", 1, 4096)?.ok_or("line_replies need file")?;
            let line = int_arg(r, "line", 1, u32::MAX as i64)?.ok_or("line_replies need line")?;
            let text = str_arg(r, "text", 1, MAX_REPLY)?.ok_or("line_replies need text")?;
            let side = match str_arg(r, "side", 1, 3)? {
                None => None,
                Some(s @ ("old" | "new")) => Some(s.to_string()),
                Some(_) => return Err("line_replies side must be old or new".to_string()),
            };
            lines.push(LineComment {
                file: file.to_string(),
                line: line as u32,
                side,
                text: text.to_string(),
            });
        }
        let patch = card_patch(a)?;
        if text.is_none() && lines.is_empty() && patch.is_none() {
            return Err("text, line_replies or card is required".to_string());
        }
        Ok((id, text, lines, patch, wait_arg(a)?))
    })();
    let (id, text, lines, patch, wait) = match parsed {
        Ok(p) => p,
        Err(m) => return arg_err(&m),
    };
    let patched = patch.is_some();
    let sent = tmgr_ipc::decisions::decisions_dir()
        .and_then(|d| Client::open_in(&d))
        .and_then(|c| match patch {
            Some(p) => c.reply_card(&id, text, lines, p),
            None => c.reply(&id, text, lines).map(|()| None),
        });
    match sent {
        Ok(status) => {
            let status = patched.then(|| status.unwrap_or_default());
            with_patch_status(collect(&[id], wait, cancel, progress), status)
        }
        Err(e) if e.kind() == std::io::ErrorKind::Unsupported => text_result(OLD_DESKTOP, true),
        Err(e) if decisions::is_refusal(&e) => text_result(format!("error: {e}"), true),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => text_result(
            "error: the Decisions inbox did not accept the connection (unauthorized); the reply was not delivered, try again".to_string(),
            true,
        ),
        Err(_) => text_result(
            format!(
                "error: {}; the reply was not delivered",
                decisions::PENDING_NOTE
            ),
            true,
        ),
    }
}

pub fn call(
    name: &str,
    args: &Value,
    cancel: Option<&Cancel>,
    meta_session: Option<&str>,
    progress: &mut dyn FnMut(&str),
) -> Value {
    match name {
        "find_answers" => find_answers(args),
        "ask_owner" => ask_owner(args, cancel, meta_session, progress),
        "get_answer" => get_answer(args, cancel, progress),
        "withdraw_card" => withdraw_card(args),
        "withdraw_cards" => withdraw_cards(args),
        "set_card_priority" => set_card_priority(args),
        _ => reply_owner(args, cancel, progress),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "c_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "c_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[test]
    fn a_card_is_required() {
        assert_eq!(
            card_ids_arg(&json!({})).unwrap_err(),
            "card_id or card_ids is required"
        );
        assert!(card_ids_arg(&json!({"card_ids": []})).is_err());
    }

    #[test]
    fn card_id_and_card_ids_are_merged_and_deduped() {
        let ids = card_ids_arg(&json!({"card_id": B, "card_ids": [A, B, A]})).unwrap();
        assert_eq!(ids, [B, A]);
        assert_eq!(card_ids_arg(&json!({"card_id": A})).unwrap(), [A]);
    }

    #[test]
    fn at_most_64_cards_after_the_merge() {
        let id = |i: usize| format!("c_{i:032x}");
        let many: Vec<String> = (0..64).map(id).collect();
        assert_eq!(card_ids_arg(&json!({"card_ids": many})).unwrap().len(), 64);
        let mut over = many.clone();
        over.push(id(64));
        assert!(card_ids_arg(&json!({"card_ids": over})).is_err());
        assert!(card_ids_arg(&json!({"card_id": id(64), "card_ids": many})).is_err());
    }

    #[test]
    fn bad_ids_are_refused() {
        assert!(card_ids_arg(&json!({"card_ids": [A, "nope"]})).is_err());
        assert!(card_ids_arg(&json!({"card_id": "nope"})).is_err());
        assert!(card_ids_arg(&json!({"card_ids": [1]})).is_err());
        assert!(card_ids_arg(&json!({"card_ids": "c_x"})).is_err());
    }

    fn found(state: &str, dismissed: bool) -> Found {
        Found {
            card_id: A.into(),
            title: "Ship it?".into(),
            question: Some("Release 1.2?".into()),
            state: state.into(),
            choice_label: None,
            choices: Vec::new(),
            free_text: None,
            note: None,
            dismissed,
            key: None,
            task: Some("TM-1".into()),
            created_ms: 1,
        }
    }

    #[test]
    fn ask_owner_takes_a_code_block() {
        let spec =
            parse_spec(&json!({"title": "t", "code": {"file": "a.rs", "text": "x", "start": 5}}))
                .unwrap();
        let code = spec.code.unwrap();
        assert_eq!(
            (code.file.as_str(), code.start, code.text.as_str()),
            ("a.rs", 5, "x")
        );
        let spec =
            parse_spec(&json!({"title": "t", "code": {"file": "a.rs", "text": "x"}})).unwrap();
        assert_eq!(spec.code.unwrap().start, 1);
        assert!(parse_spec(&json!({"title": "t"})).unwrap().code.is_none());
        for bad in [
            json!("x"),
            json!({"file": "a.rs"}),
            json!({"text": "x"}),
            json!({"file": "a.rs", "text": "x", "start": 0}),
        ] {
            assert!(parse_spec(&json!({"title": "t", "code": bad})).is_err());
        }
        let ask = defs()
            .into_iter()
            .find(|t| t["name"] == "ask_owner")
            .unwrap();
        assert_eq!(
            ask["inputSchema"]["properties"]["code"]["required"],
            json!(["file", "text"])
        );
    }

    #[test]
    fn find_answers_is_a_decisions_tool_with_its_schema() {
        assert!(is_decisions_tool("find_answers"));
        let def = defs()
            .into_iter()
            .find(|d| d["name"] == "find_answers")
            .expect("find_answers is listed");
        let props = &def["inputSchema"]["properties"];
        for key in ["task", "key", "query"] {
            assert_eq!(props[key]["type"], "string", "{key}");
        }
        assert_eq!(props["limit"]["type"], "integer");
        assert_eq!(props["limit"]["minimum"], 1);
        assert_eq!(props["limit"]["maximum"], 50);
        assert_eq!(def["inputSchema"]["additionalProperties"], false);
    }

    #[test]
    fn ask_owner_takes_force_new() {
        let def = defs()
            .into_iter()
            .find(|d| d["name"] == "ask_owner")
            .unwrap();
        assert_eq!(
            def["inputSchema"]["properties"]["force_new"]["type"],
            "boolean"
        );
        assert!(def["description"].as_str().unwrap().starts_with(
            "Before asking, call find_answers for the same task: the owner often already answered."
        ));
    }

    #[test]
    fn force_new_defaults_to_a_similarity_check() {
        let spec = parse_spec(&json!({"title": "t"})).unwrap();
        assert_eq!(spec.force_new, Some(false));
        let spec = parse_spec(&json!({"title": "t", "force_new": true})).unwrap();
        assert_eq!(spec.force_new, Some(true));
        assert!(parse_spec(&json!({"title": "t", "force_new": "yes"})).is_err());
    }

    #[test]
    fn find_args_are_bounded_and_default_to_ten() {
        let empty = json!({});
        let (task, key, query, limit) = find_args(&empty).unwrap();
        assert_eq!((task, key, query, limit), (None, None, None, 10));
        let given = json!({"task": "TM-1", "limit": 50});
        let (task, _, _, limit) = find_args(&given).unwrap();
        assert_eq!((task, limit), (Some("TM-1"), 50));
        assert!(find_args(&json!({"limit": 0})).is_err());
        assert!(find_args(&json!({"limit": 51})).is_err());
        assert!(find_args(&json!({"query": ""})).is_err());
    }

    #[test]
    fn reply_owner_schema_has_a_card_patch() {
        let reply = defs()
            .into_iter()
            .find(|d| d["name"] == "reply_owner")
            .unwrap();
        assert!(reply["inputSchema"]["properties"]["card"]["properties"]["options"].is_object());
        assert!(reply["description"]
            .as_str()
            .unwrap()
            .contains("card field"));
    }

    #[test]
    fn no_card_means_no_patch_and_unknown_fields_are_refused() {
        assert_eq!(card_patch(&json!({"card_id": A})).unwrap(), None);
        assert!(card_patch(&json!({"card": {}})).is_err());
        let err = card_patch(&json!({"card": {"repos": []}})).unwrap_err();
        assert!(err.contains("card.repos"), "{err}");
        assert!(card_patch(&json!({"card": "x"})).is_err());
    }

    #[test]
    fn only_the_named_fields_land_in_the_patch() {
        let p = card_patch(&json!({"card": {
            "question": "Ship v2?",
            "options": ["Ship", {"label": "Hold", "recommended": true}],
            "facts": ["ok: CI green"],
            "prs": ["o/r#7"],
            "links": []
        }}))
        .unwrap()
        .unwrap();
        assert_eq!(p.title, None);
        assert_eq!(p.question.as_deref(), Some("Ship v2?"));
        let options = p.options.unwrap();
        assert_eq!(options.len(), 2);
        assert!(options[1].recommended && !options[0].recommended);
        assert_eq!(p.facts.unwrap()[0].text, "CI green");
        assert_eq!(p.prs.unwrap()[0].url, "https://github.com/o/r/pull/7");
        assert_eq!(p.links, Some(vec![]));
        assert_eq!(
            (p.checks, p.commits, p.tags, p.context),
            (None, None, None, None)
        );
    }

    #[test]
    fn recommended_alone_is_passed_through_and_limits_match_ask_owner() {
        let p = card_patch(&json!({"card": {"recommended": 2}}))
            .unwrap()
            .unwrap();
        assert_eq!((p.recommended, p.options), (Some(2), None));
        assert!(card_patch(&json!({"card": {"recommended": 0}})).is_err());
        assert!(card_patch(&json!({"card": {"options": ["a"], "recommended": 3}})).is_err());
        assert!(card_patch(&json!({"card": {"facts": ["bogus: x"]}})).is_err());
        assert!(card_patch(&json!({"card": {"title": ""}})).is_err());
        assert!(card_patch(&json!({"card": {"prs": ["not a pr"]}})).is_err());
        let long = "x".repeat(MAX_CONTEXT + 1);
        assert!(card_patch(&json!({"card": {"context": long}})).is_err());
    }

    #[test]
    fn the_patch_status_is_added_to_the_event_json() {
        let base = text_result(
            json!({"status": "pending", "card_id": A}).to_string(),
            false,
        );
        let out = with_patch_status(base.clone(), Some("applied: title changed".into()));
        let v: Value = serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(v["card_patch"], "applied: title changed");
        assert_eq!(v["card_id"], A);
        assert_eq!(with_patch_status(base.clone(), None), base);
    }

    #[test]
    fn a_similar_answer_reports_the_best_match_and_its_state() {
        let answered = similar_answer(&[found("answered", false), found("open", false)]);
        assert_eq!(answered["status"], "similar_answered");
        assert_eq!(answered["already_answered"], true);
        assert_eq!(answered["card_id"], A);
        assert_eq!(answered["similar_answered"].as_array().unwrap().len(), 2);
        assert!(answered["hint"]
            .as_str()
            .unwrap()
            .contains("force_new:true"));

        let dismissed = similar_answer(&[found("answered", true)]);
        assert_eq!(dismissed["already_answered"], true);
        assert_eq!(dismissed["similar_answered"][0]["dismissed"], true);

        let open = similar_answer(&[found("open", false)]);
        assert_eq!(open["already_answered"], false);
        assert!(open["hint"].as_str().unwrap().contains("get_answer"));
    }
}
