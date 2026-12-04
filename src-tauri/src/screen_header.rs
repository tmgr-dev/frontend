use serde_json::json;
use tauri::{AppHandle, Emitter, EventTarget, Manager, Runtime, Webview};

use crate::terminal::{require_label, sanitize_title};

const OUTBOX: &str = "outbox";
const TERMINAL: &str = "terminal";
const MAX_COUNT: u32 = 99_999;
const MAX_TABS: usize = 32;

const OUTBOX_ACTIONS: [&str; 2] = ["focus", "sync"];
const TERMINAL_ACTIONS: [&str; 6] = ["select", "close", "new", "autocomplete", "polish", "sync"];
const DOTS: [&str; 5] = ["running", "waiting", "done", "error", "exited"];
const VOICES: [&str; 3] = ["idle", "recording", "transcribing"];

fn pick(list: &[&'static str], value: &str) -> Option<&'static str> {
  list.iter().copied().find(|v| *v == value)
}

fn valid_tab_id(id: &str) -> bool {
  let digits = id.strip_prefix('t').unwrap_or("");
  (1..=9).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
}

fn clamp(n: u32) -> u32 {
  n.min(MAX_COUNT)
}

fn parse_outbox_action(action: &str) -> Result<&'static str, String> {
  pick(&OUTBOX_ACTIONS, action).ok_or_else(|| format!("unknown outbox action: {action}"))
}

#[derive(Debug, PartialEq)]
struct TerminalAction {
  action: &'static str,
  id: Option<String>,
}

fn parse_terminal_action(action: &str, id: Option<String>) -> Result<TerminalAction, String> {
  let action = pick(&TERMINAL_ACTIONS, action).ok_or_else(|| format!("unknown terminal action: {action}"))?;
  if action == "select" || action == "close" {
    return match id {
      Some(id) if valid_tab_id(&id) => Ok(TerminalAction { action, id: Some(id) }),
      _ => Err("invalid tab id".to_owned()),
    };
  }
  Ok(TerminalAction { action, id: None })
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxHeaderState {
  visible: bool,
  done: u32,
  total: u32,
  pending: u32,
  focus: bool,
}

#[derive(serde::Deserialize)]
pub struct TerminalHeaderTab {
  id: String,
  title: String,
  dot: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalHeaderState {
  visible: bool,
  tabs: Vec<TerminalHeaderTab>,
  active_id: String,
  voice: String,
  autocomplete: bool,
  polish: bool,
  llm_ready: bool,
}

fn outbox_payload(state: &OutboxHeaderState) -> serde_json::Value {
  json!({ "visible": state.visible, "done": clamp(state.done), "total": clamp(state.total), "pending": clamp(state.pending), "focus": state.focus })
}

fn terminal_payload(state: &TerminalHeaderState) -> Result<serde_json::Value, String> {
  let voice = pick(&VOICES, &state.voice).ok_or_else(|| format!("unknown voice: {}", state.voice))?;
  let tabs: Vec<_> = state
    .tabs
    .iter()
    .take(MAX_TABS)
    .filter(|tab| valid_tab_id(&tab.id))
    .filter_map(|tab| pick(&DOTS, &tab.dot).map(|dot| json!({ "id": tab.id, "title": sanitize_title(&tab.title), "dot": dot })))
    .collect();
  let active_id = if valid_tab_id(&state.active_id) { state.active_id.as_str() } else { "" };
  Ok(json!({
    "visible": state.visible,
    "tabs": tabs,
    "activeId": active_id,
    "voice": voice,
    "autocomplete": state.autocomplete,
    "polish": state.polish,
    "llmReady": state.llm_ready,
  }))
}

fn forward<R: Runtime>(app: &AppHandle<R>, target: &str, event: &str, payload: serde_json::Value, focus: bool) -> Result<(), String> {
  app.emit_to(EventTarget::webview(target), event, payload).map_err(|e| e.to_string())?;
  if focus {
    if let Some(child) = app.get_webview(target) {
      let _ = child.set_focus();
    }
  }
  Ok(())
}

#[tauri::command]
pub fn outbox_header_state<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, state: OutboxHeaderState) -> Result<(), String> {
  require_label(webview.label(), OUTBOX)?;
  require_label(webview.window().label(), "main")?;
  app.emit_to(EventTarget::webview("main"), "screens://outbox-header", outbox_payload(&state)).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn outbox_header_action<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, action: String) -> Result<(), String> {
  require_label(webview.label(), "main")?;
  let action = parse_outbox_action(&action)?;
  forward(&app, OUTBOX, "outbox://header-action", json!({ "action": action }), action != "sync")
}

#[tauri::command]
pub fn terminal_header_state<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, state: TerminalHeaderState) -> Result<(), String> {
  require_label(webview.label(), TERMINAL)?;
  require_label(webview.window().label(), "main")?;
  let payload = terminal_payload(&state)?;
  app.emit_to(EventTarget::webview("main"), "screens://terminal-header", payload).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn terminal_header_action<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, action: String, id: Option<String>) -> Result<(), String> {
  require_label(webview.label(), "main")?;
  let parsed = parse_terminal_action(&action, id)?;
  let payload = match &parsed.id {
    Some(id) => json!({ "action": parsed.action, "id": id }),
    None => json!({ "action": parsed.action }),
  };
  forward(&app, TERMINAL, "terminal://header-action", payload, parsed.action != "sync")
}

#[cfg(test)]
mod tests {
  use super::*;

  fn tab(id: &str, title: &str, dot: &str) -> TerminalHeaderTab {
    TerminalHeaderTab { id: id.to_owned(), title: title.to_owned(), dot: dot.to_owned() }
  }

  fn state(tabs: Vec<TerminalHeaderTab>, active: &str, voice: &str) -> TerminalHeaderState {
    TerminalHeaderState { visible: true, tabs, active_id: active.to_owned(), voice: voice.to_owned(), autocomplete: true, polish: false, llm_ready: true }
  }

  #[test]
  fn tab_ids_match_t_and_one_to_nine_digits() {
    for ok in ["t0", "t1", "t123456789"] {
      assert!(valid_tab_id(ok), "{ok}");
    }
    for bad in ["", "t", "1", "T1", "t1234567890", "t1a", "t-1", " t1", "t1 ", "t１", "tt1", "t1\n"] {
      assert!(!valid_tab_id(bad), "{bad:?}");
    }
  }

  #[test]
  fn outbox_counts_are_clamped() {
    let s = OutboxHeaderState { visible: true, done: 3, total: 4_000_000, pending: 100_000, focus: false };
    let p = outbox_payload(&s);
    assert_eq!(p, json!({ "visible": true, "done": 3, "total": 99999, "pending": 99999, "focus": false }));
  }

  #[test]
  fn outbox_actions_accept_focus_and_sync_only() {
    assert_eq!(parse_outbox_action("focus"), Ok("focus"));
    assert_eq!(parse_outbox_action("sync"), Ok("sync"));
    for bad in ["", "Focus", "close", "focus "] {
      assert!(parse_outbox_action(bad).is_err(), "{bad}");
    }
  }

  #[test]
  fn terminal_state_drops_invalid_tabs_and_sanitizes_titles() {
    let tabs = vec![tab("t1", "  vim\u{7}\n ", "running"), tab("bad", "x", "done"), tab("t2", "y", "zombie"), tab("t3", "z", "exited")];
    let p = terminal_payload(&state(tabs, "t3", "recording")).unwrap();
    assert_eq!(
      p["tabs"],
      json!([{ "id": "t1", "title": "vim", "dot": "running" }, { "id": "t3", "title": "z", "dot": "exited" }])
    );
    assert_eq!(p["activeId"], "t3");
    assert_eq!(p["voice"], "recording");
    assert_eq!(p["llmReady"], true);
  }

  #[test]
  fn terminal_state_caps_tabs_and_title_length_and_blanks_bad_active_id() {
    let tabs: Vec<_> = (0..50).map(|i| tab(&format!("t{i}"), &"x".repeat(200), "done")).collect();
    let p = terminal_payload(&state(tabs, "nope", "idle")).unwrap();
    assert_eq!(p["tabs"].as_array().unwrap().len(), 32);
    assert_eq!(p["tabs"][0]["title"].as_str().unwrap().chars().count(), 80);
    assert_eq!(p["activeId"], "");
  }

  #[test]
  fn terminal_state_rejects_unknown_voice() {
    assert!(terminal_payload(&state(vec![], "", "shouting")).is_err());
  }

  #[test]
  fn terminal_actions_parse_and_select_close_need_an_id() {
    assert_eq!(parse_terminal_action("select", Some("t4".into())), Ok(TerminalAction { action: "select", id: Some("t4".into()) }));
    assert_eq!(parse_terminal_action("close", Some("t4".into())).unwrap().action, "close");
    for action in ["select", "close"] {
      assert!(parse_terminal_action(action, None).is_err());
      assert!(parse_terminal_action(action, Some("x1".into())).is_err());
    }
    for action in ["new", "autocomplete", "polish", "sync"] {
      assert_eq!(parse_terminal_action(action, Some("t4".into())), Ok(TerminalAction { action: pick(&TERMINAL_ACTIONS, action).unwrap(), id: None }));
    }
    for bad in ["", "kill", "input", "Select"] {
      assert!(parse_terminal_action(bad, None).is_err(), "{bad}");
    }
  }
}
