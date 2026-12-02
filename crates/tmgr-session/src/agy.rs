use crate::lines::for_each_line;
use crate::model::{Agent, Builder, Session, ToolCall};
use serde_json::Value;
use std::io::BufRead;

const USER_REQUEST_OPEN: &str = "<USER_REQUEST>";
const USER_REQUEST_CLOSE: &str = "</USER_REQUEST>";
const ADDITIONAL_METADATA_OPEN: &str = "<ADDITIONAL_METADATA>";
const ADDITIONAL_METADATA_CLOSE: &str = "</ADDITIONAL_METADATA>";
const SYSTEM_MESSAGE_OPEN: &str = "<SYSTEM_MESSAGE>";
const SYSTEM_MESSAGE_CLOSE: &str = "</SYSTEM_MESSAGE>";
const SYSTEM_MESSAGE_PREAMBLE: &str = "The following is a <SYSTEM_MESSAGE>";

pub fn parse(reader: impl BufRead, fallback_id: &str) -> Session {
    let mut b = Builder::new(Agent::Agy, fallback_id.to_string());
    let mut pending_call_ids: Vec<String> = Vec::new();
    let mut seq: usize = 0;

    let skipped = for_each_line(reader, |line| {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return false;
        };
        if b.session.cwd.is_none() {
            b.session.cwd = v
                .get("cwd")
                .or_else(|| v.get("workspace"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }
        let source = v.get("source").and_then(Value::as_str).unwrap_or("");
        let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
        let status = v.get("status").and_then(Value::as_str).unwrap_or("");

        match (source, kind) {
            ("USER_EXPLICIT", "USER_INPUT") => {
                if status != "DONE" {
                    return true;
                }
                pending_call_ids.clear();
                if let Some(raw) = v.get("content").and_then(Value::as_str) {
                    if let Some(text) = unwrap_user_input(raw) {
                        b.user(text);
                    }
                }
            }
            ("MODEL", "PLANNER_RESPONSE") => {
                if let Some(arr) = v.get("tool_calls").and_then(Value::as_array) {
                    for tc in arr {
                        if let Some(call) = agy_tool_call(tc) {
                            seq += 1;
                            let id = tc
                                .get("id")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                                .unwrap_or_else(|| format!("agy_{seq}"));
                            pending_call_ids.push(id.clone());
                            b.tool(id, call);
                        }
                    }
                }
                if status == "DONE" {
                    if let Some(text) = v.get("content").and_then(Value::as_str) {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            b.text(trimmed.to_string());
                        }
                    }
                }
            }
            ("MODEL", _) => {
                let failed = status == "ERROR";
                let out = v
                    .get("content")
                    .or_else(|| v.get("output"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if !pending_call_ids.is_empty() {
                    let id = pending_call_ids.remove(0);
                    b.result(&id, out, failed);
                }
            }
            _ => {}
        }
        true
    });

    b.session.skipped = skipped;
    b.session
}

fn agy_tool_call(tc: &Value) -> Option<ToolCall> {
    let name = tc.get("name").and_then(Value::as_str)?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let args = tc.get("args").unwrap_or(&Value::Null);
    let path = [
        "Path",
        "path",
        "TargetFile",
        "file_path",
        "AbsolutePath",
        "DirectoryPath",
    ]
    .iter()
    .find_map(|k| args.get(*k).and_then(Value::as_str))
    .map(str::to_string);
    let command = ["CommandLine", "command", "cmd"]
        .iter()
        .find_map(|k| args.get(*k).and_then(Value::as_str))
        .map(str::to_string);
    let summary = command
        .clone()
        .or_else(|| path.clone())
        .or_else(|| {
            ["Query", "query", "Pattern", "pattern", "Description"]
                .iter()
                .find_map(|k| args.get(*k).and_then(Value::as_str).map(str::to_string))
        })
        .unwrap_or_else(|| name.clone());

    let mut call = ToolCall {
        name: name.clone(),
        summary,
        command,
        ..ToolCall::default()
    };
    if let Some(p) = path {
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "read_file" | "view_file" | "view_file_outline" | "view_code_item"
        ) {
            call.read.push(p);
        } else if matches!(
            lower.as_str(),
            "write_file"
                | "write_to_file"
                | "edit_file"
                | "replace_file_content"
                | "multi_replace_file_content"
        ) {
            call.edited.push(p);
        }
    }
    Some(call)
}

fn next_wrapper(s: &str) -> Option<usize> {
    [
        USER_REQUEST_OPEN,
        ADDITIONAL_METADATA_OPEN,
        SYSTEM_MESSAGE_OPEN,
        SYSTEM_MESSAGE_PREAMBLE,
    ]
    .iter()
    .filter_map(|tag| s.find(tag))
    .min()
}

pub(crate) fn unwrap_user_input(raw: &str) -> Option<String> {
    let mut parts = Vec::new();
    let mut rest = raw.trim();
    while !rest.is_empty() {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix(USER_REQUEST_OPEN) {
            if let Some(end) = after.find(USER_REQUEST_CLOSE) {
                let inner = after[..end].trim();
                if !inner.is_empty() {
                    parts.push(inner);
                }
                rest = &after[end + USER_REQUEST_CLOSE.len()..];
            } else {
                match next_wrapper(after) {
                    Some(idx) => {
                        let inner = after[..idx].trim();
                        if !inner.is_empty() {
                            parts.push(inner);
                        }
                        rest = &after[idx..];
                    }
                    None => {
                        let inner = after.trim();
                        if !inner.is_empty() {
                            parts.push(inner);
                        }
                        break;
                    }
                }
            }
        } else if let Some(after) = rest.strip_prefix(ADDITIONAL_METADATA_OPEN) {
            match after.find(ADDITIONAL_METADATA_CLOSE) {
                Some(end) => rest = &after[end + ADDITIONAL_METADATA_CLOSE.len()..],
                None => break,
            }
        } else if let Some(after) = rest.strip_prefix(SYSTEM_MESSAGE_OPEN) {
            match after.find(SYSTEM_MESSAGE_CLOSE) {
                Some(end) => rest = &after[end + SYSTEM_MESSAGE_CLOSE.len()..],
                None => break,
            }
        } else if rest.starts_with(SYSTEM_MESSAGE_PREAMBLE) {
            match rest.find(SYSTEM_MESSAGE_CLOSE) {
                Some(end) => rest = &rest[end + SYSTEM_MESSAGE_CLOSE.len()..],
                None => break,
            }
        } else {
            match next_wrapper(rest) {
                Some(idx) => {
                    let chunk = rest[..idx].trim();
                    if !chunk.is_empty() {
                        parts.push(chunk);
                    }
                    rest = &rest[idx..];
                }
                None => {
                    let chunk = rest.trim();
                    if !chunk.is_empty() {
                        parts.push(chunk);
                    }
                    break;
                }
            }
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    #[test]
    fn parses_agy_user_assistant_and_tool_calls() {
        let log = concat!(
            "{\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"status\":\"DONE\",\"content\":\"<ADDITIONAL_METADATA>meta</ADDITIONAL_METADATA><USER_REQUEST>Fix the auth bug</USER_REQUEST>\"}\n",
            "{\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"status\":\"DONE\",\"content\":\"Checking auth.rs\",\"tool_calls\":[{\"name\":\"read_file\",\"args\":{\"Path\":\"/repo/src/auth.rs\"}},{\"name\":\"edit_file\",\"args\":{\"Path\":\"/repo/src/auth.rs\"}},{\"name\":\"run_command\",\"args\":{\"CommandLine\":\"cargo test\"}}]}\n",
            "{\"source\":\"MODEL\",\"type\":\"TOOL_RESULT\",\"status\":\"DONE\",\"content\":\"ok\"}\n",
            "{\"source\":\"MODEL\",\"type\":\"TOOL_RESULT\",\"status\":\"DONE\",\"content\":\"edited\"}\n",
            "{\"source\":\"MODEL\",\"type\":\"TOOL_RESULT\",\"status\":\"DONE\",\"content\":\"test result: ok\"}\n",
            "{\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"status\":\"DONE\",\"content\":\"Fixed auth bug and tests pass.\"}\n"
        );
        let s = parse(BufReader::new(log.as_bytes()), "conv-123");
        assert_eq!(s.agent, Agent::Agy);
        assert_eq!(s.id, "conv-123");
        assert_eq!(s.turns.len(), 1);
        assert_eq!(s.turns[0].user, "Fix the auth bug");
        assert_eq!(
            s.turns[0].final_reply(),
            Some("Fixed auth bug and tests pass.")
        );
        let (read, edited) = s.files();
        assert_eq!(read, vec!["/repo/src/auth.rs"]);
        assert_eq!(edited, vec!["/repo/src/auth.rs"]);
        let cmds: Vec<&str> = s.turns[0]
            .tools()
            .filter_map(|t| t.command.as_deref())
            .collect();
        assert_eq!(cmds, vec!["cargo test"]);
        assert!(s.turns[0].tools().all(|t| !t.interrupted()));
    }
}
