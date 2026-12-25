use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{get_ipc_response, mock_builder, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::{LogicalPosition, LogicalSize, Manager, WebviewBuilder, WebviewUrl, WebviewWindowBuilder};

macro_rules! probes {
  ($($name:ident),*) => {
    $(#[tauri::command] fn $name() -> bool { true })*
    fn handler() -> impl Fn(tauri::ipc::Invoke<tauri::test::MockRuntime>) -> bool + Send + Sync + 'static {
      tauri::generate_handler![$($name),*]
    }
  };
}
probes!(
  decisions_answer,
  outbox_create,
  outbox_list,
  outbox_pending_count,
  decisions_open_count,
  local_db_select,
  local_db_execute,
  runner_open_terminal,
  idle_supported,
  popover_state,
  popover_action,
  popover_quick_add,
  popover_resize,
  popover_extras_update,
  toast_push,
  toast_action,
  toast_hover,
  runner_enabled,
  llm_chat,
  local_access_event,
  decisions_list,
  decisions_get,
  decisions_open_for_session,
  decisions_focus_card,
  decisions_open_link,
  manager_rooms,
  manager_open_chat_window,
  manager_popout_rooms,
  manager_send,
  manager_focus_room,
  manager_take_focus_room,
  manager_stage_draft,
  manager_take_staged_draft,
  manager_available_agents,
  manager_start,
  manager_spawn_profiles,
  manager_spawn_session,
  manager_activity_snapshot,
  manager_switch_agent,
  manager_trust_state,
  manager_reset_identity,
  manager_open_apps,
  manager_open_url_in,
  manager_open_path,
  manager_open_join_code,
  manager_close_join_code,
  manager_join_with_code,
  manager_pair_local_runner,
  manager_machines,
  manager_connect_followers,
  manager_followers,
  manager_join_decide,
  manager_revoke_decide,
  manager_revoke,
  manager_confirm_device_kind,
  manager_set_relay_auth,
  manager_clear_relay_auth,
  persona_cache_clear_for_user,
  persona_llm_clear_for_user,
  skill_library_read,
  skill_library_write,
  skill_library_export,
  skill_library_import_pick,
  skill_library_migrate_local,
  git_track_update,
  git_track_pick_folder,
  activity_supported,
  activity_apps,
  activity_update,
  activity_suggestions,
  activity_consume,
  activity_forget,
  recorder_status,
  recorder_start,
  recorder_stop,
  recorder_list,
  recorder_get,
  recorder_transcribe,
  recorder_set_muted,
  recorder_note_add,
  recorder_notes_list,
  recorder_live_captions,
  recorder_set_live_captions,
  recorder_export,
  recorder_prepare_audio,
  recorder_reveal_folder,
  recorder_cancel,
  recorder_delete,
  recorder_selftest,
  recorder_llm_status,
  recorder_process,
  recorder_process_cancel,
  recorder_call_detect_get,
  recorder_call_detect_set,
  recorder_call_detect_dismiss,
  recorder_set_consent,
  recorder_hotkey_get,
  recorder_hotkey_set,
  recorder_overlay_stop,
  recorder_overlay_hide,
  recorder_overlay_resize,
  recorder_overlay_set_expanded,
  recorder_overlay_list_sessions,
  recorder_overlay_send_to_chat,
  recorder_overlay_focus_note,
  recorder_overlay_open,
  manager_stt_settings_get,
  manager_stt_transcribe,
  manager_stt_llm_chat,
  terminal_llm_suggest,
  terminal_ai_generate,
  manager_stt_models,
  screen_show,
  screens_layout,
  screens_suspend,
  screens_set_background,
  screens_trace,
  terminal_set_title,
  screens_active,
  screen_pop_out,
  screen_dock_back,
  screens_popped,
  decisions_tabs_state,
  decisions_tab_select,
  outbox_header_state,
  outbox_header_action,
  terminal_header_state,
  terminal_header_action,
  shell_machines,
  shell_caps,
  shell_list,
  shell_create,
  shell_attach,
  shell_input,
  shell_resize,
  shell_scroll,
  shell_ack,
  shell_detach,
  shell_kill,
  shell_open_link,
  runner_term_attach,
  runner_term_ack,
  runner_term_input,
  runner_term_resize,
  runner_term_scroll,
  runner_term_detach,
  runner_term_open_link,
  manager_pty_attach,
  manager_pty_ack,
  manager_pty_input,
  manager_pty_resize,
  manager_pty_scroll,
  manager_pty_detach,
  system_voice_apply,
  system_voice_status,
  system_voice_request_permission,
  system_voice_input_devices,
  system_voice_stats,
  system_voice_history_clear,
  system_voice_set_in_app_voice_active,
  system_voice_retry_last,
  system_voice_action_result
);

fn build_app() -> tauri::App<tauri::test::MockRuntime> {
  mock_builder().invoke_handler(handler()).build(tauri::generate_context!()).unwrap()
}

fn perm_ids(cap: &serde_json::Value) -> Vec<String> {
  cap["permissions"]
    .as_array()
    .map(|list| {
      list
        .iter()
        .filter_map(|p| p.as_str().or_else(|| p["identifier"].as_str()).map(str::to_owned))
        .collect()
    })
    .unwrap_or_default()
}

fn call(label: &str, cmd: &str) -> Result<(), String> {
  let app = build_app();
  let window = WebviewWindowBuilder::new(&app, label, WebviewUrl::default()).build().unwrap();
  let request = InvokeRequest {
    cmd: cmd.into(),
    callback: CallbackFn(0),
    error: CallbackFn(1),
    url: "tauri://localhost".parse().unwrap(),
    body: InvokeBody::default(),
    headers: Default::default(),
    invoke_key: INVOKE_KEY.into(),
  };
  get_ipc_response(&window, request).map(|_| ()).map_err(|e| e.to_string())
}

#[test]
fn the_manager_window_reaches_only_its_own_commands_and_inline_cards() {
  assert!(call("manager", "manager_rooms").is_ok());
  assert!(call("manager", "manager_activity_snapshot").is_ok());
  assert!(call("manager", "manager_switch_agent").is_ok());
  for label in ["main", "task-1", "decisions"] {
    assert!(call(label, "manager_switch_agent").unwrap_err().contains("not allowed on window"), "{label}");
  }
  assert!(call("manager", "decisions_get").is_ok());
  assert!(call("manager", "manager_trust_state").is_ok());
  assert!(call("manager", "manager_reset_identity").is_ok());
  for command in ["manager_join_decide", "manager_revoke_decide", "manager_revoke", "manager_confirm_device_kind"] {
    assert!(call("manager", command).is_ok(), "{command}");
    assert!(call("main", command).unwrap_err().contains("not allowed on window"), "{command}");
  }
  for command in ["manager_open_join_code", "manager_close_join_code", "manager_join_with_code", "manager_pair_local_runner", "manager_machines", "manager_connect_followers", "manager_followers"] {
    assert!(call("manager", command).is_ok(), "{command}");
    for label in ["main", "task-1", "decisions"] {
      assert!(call(label, command).unwrap_err().contains("not allowed on window"), "{command} {label}");
    }
  }
  for command in ["manager_open_apps", "manager_open_url_in", "manager_open_path"] {
    assert!(call("manager", command).is_ok(), "{command}");
    for label in ["main", "task-1", "decisions"] {
      assert!(call(label, command).unwrap_err().contains("not allowed on window"), "{command} {label}");
    }
  }
  assert!(call("main", "manager_reset_identity").unwrap_err().contains("not allowed on window"));
  assert!(call("manager", "decisions_open_link").unwrap_err().contains("not allowed on window"));
  assert!(call("decisions", "decisions_open_link").is_ok());
  assert!(call("manager", "decisions_list").unwrap_err().contains("not allowed on window"));
  assert!(call("manager", "runner_enabled").unwrap_err().contains("not allowed on window"));
  for label in ["main", "task-1", "decisions"] {
    assert!(call(label, "manager_rooms").unwrap_err().contains("not allowed on window"), "{label}");
    assert!(call(label, "manager_activity_snapshot").unwrap_err().contains("not allowed on window"), "{label}");
  }
}

#[test]
fn the_acl_decides_per_command_and_window() {
  assert!(call("main", "idle_supported").is_ok());
  assert!(call("main", "runner_enabled").is_ok());
  assert!(call("task-1", "llm_chat").is_ok());
  assert!(call("task-1", "runner_enabled").unwrap_err().contains("not allowed on window"));
  assert!(call("page-1", "llm_chat").unwrap_err().contains("not allowed on window"));
  assert!(call("decisions", "decisions_list").is_ok());
  assert!(call("main", "decisions_list").unwrap_err().contains("not allowed on window"));
  assert!(call("task-1", "decisions_list").unwrap_err().contains("not allowed on window"));
  assert!(call("decisions", "runner_enabled").unwrap_err().contains("not allowed on window"));
  assert!(call("main", "local_access_event").unwrap_err().contains("Command not found"));

  for command in [
    "skill_library_read",
    "skill_library_write",
    "skill_library_export",
    "skill_library_import_pick",
    "skill_library_migrate_local",
  ] {
    assert!(call("main", command).is_ok(), "{command}");
    assert!(call("task-1", command).unwrap_err().contains("not allowed on window"), "{command}");
    assert!(call("decisions", command).unwrap_err().contains("not allowed on window"), "{command}");
  }
}

#[test]
fn sign_out_cleanup_is_allowed_for_the_main_window_only() {
  for cmd in ["persona_cache_clear_for_user", "persona_llm_clear_for_user"] {
    assert!(call("main", cmd).is_ok(), "{cmd} on main");
    for label in ["task-1", "page-1", "decisions", "quick-add"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} on {label}");
    }
  }
}

#[test]
fn git_track_commands_are_allowed_for_the_main_window_only() {
  for cmd in ["git_track_update", "git_track_pick_folder"] {
    assert!(call("main", cmd).is_ok(), "{cmd} on main");
    for label in ["task-1", "page-1", "decisions", "quick-add"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} on {label}");
    }
  }
}

#[test]
fn activity_commands_are_allowed_for_the_main_window_only() {
  for cmd in ["activity_supported", "activity_apps", "activity_update", "activity_suggestions", "activity_consume", "activity_forget"] {
    assert!(call("main", cmd).is_ok(), "{cmd} on main");
    for label in ["task-1", "page-1", "decisions", "quick-add"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} on {label}");
    }
  }
}

#[test]
fn recorder_commands_are_allowed_for_the_main_window_only() {
  for cmd in [
    "recorder_status",
    "recorder_start",
    "recorder_stop",
    "recorder_list",
    "recorder_get",
    "recorder_transcribe",
    "recorder_set_muted",
    "recorder_note_add",
    "recorder_export",
    "recorder_prepare_audio",
    "recorder_reveal_folder",
    "recorder_cancel",
    "recorder_delete",
    "recorder_selftest",
    "recorder_llm_status",
    "recorder_process",
    "recorder_process_cancel",
    "recorder_set_consent",
  ] {
    assert!(call("main", cmd).is_ok(), "{cmd} on main");
    for label in ["manager", "task-1", "page-1", "decisions", "quick-add"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} on {label}");
    }
  }
}

#[test]
fn relay_auth_commands_are_allowed_for_main_only() {
  for cmd in ["manager_set_relay_auth", "manager_clear_relay_auth"] {
    assert!(call("main", cmd).is_ok(), "{cmd} on main");
    for label in ["manager", "task-1", "page-1", "decisions", "quick-add"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} on {label}");
    }
  }
}

#[test]
fn popover_commands_are_scoped_to_the_popover_and_main_windows() {
  for cmd in ["popover_state", "popover_action", "popover_quick_add", "popover_resize"] {
    assert!(call("popover", cmd).is_ok(), "{cmd} on popover");
    for label in ["main", "task-1", "decisions", "quick-add"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} on {label}");
    }
  }
  assert!(call("main", "popover_extras_update").is_ok());
  for label in ["popover", "task-1", "decisions", "quick-add"] {
    assert!(call(label, "popover_extras_update").unwrap_err().contains("not allowed on window"), "{label}");
  }
  assert!(call("popover", "decisions_list").is_ok());
  assert!(call("popover", "idle_supported").unwrap_err().contains("not allowed on window"));
}

#[test]
fn the_recorder_overlay_window_reaches_only_what_it_needs() {
  for cmd in [
    "recorder_status",
    "recorder_get",
    "recorder_set_muted",
    "recorder_note_add",
    "recorder_notes_list",
    "recorder_live_captions",
    "recorder_set_live_captions",
    "recorder_cancel",
    "recorder_overlay_stop",
    "recorder_overlay_hide",
    "recorder_overlay_resize",
    "recorder_overlay_set_expanded",
    "recorder_overlay_list_sessions",
    "recorder_overlay_send_to_chat",
    "recorder_overlay_focus_note",
    "recorder_overlay_open",
  ] {
    assert!(call("recorder-overlay", cmd).is_ok(), "{cmd} on the overlay");
  }
  for cmd in ["recorder_start", "recorder_stop", "recorder_transcribe", "recorder_list", "recorder_delete", "recorder_export", "recorder_prepare_audio", "recorder_reveal_folder", "recorder_selftest", "recorder_set_consent", "recorder_hotkey_get", "recorder_hotkey_set", "recorder_call_detect_get", "recorder_call_detect_set", "recorder_call_detect_dismiss"] {
    assert!(call("recorder-overlay", cmd).unwrap_err().contains("not allowed on window"), "{cmd} on the overlay");
  }
  for cmd in [
    "recorder_overlay_stop",
    "recorder_overlay_hide",
    "recorder_overlay_resize",
    "recorder_overlay_set_expanded",
    "recorder_overlay_list_sessions",
    "recorder_overlay_send_to_chat",
    "recorder_overlay_focus_note",
    "recorder_overlay_open",
  ] {
    for label in ["main", "toast", "popover", "task-1"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} on {label}");
    }
  }
}

#[test]
fn toast_push_is_for_the_main_window_and_toast_action_for_the_toast_window() {
  assert!(call("main", "toast_push").is_ok());
  for label in ["toast", "popover"] {
    assert!(call(label, "toast_push").unwrap_err().contains("not allowed on window"), "toast_push on {label}");
  }
  assert!(call("toast", "toast_action").is_ok());
  assert!(call("main", "toast_action").unwrap_err().contains("not allowed on window"));
  assert!(call("toast", "toast_hover").is_ok());
  for label in ["main", "popover"] {
    assert!(call(label, "toast_hover").unwrap_err().contains("not allowed on window"), "toast_hover on {label}");
  }
}

#[test]
fn the_main_window_never_reaches_shell_commands() {
  let shell = [
    "shell_machines",
    "shell_caps",
    "shell_list",
    "shell_create",
    "shell_attach",
    "shell_input",
    "shell_resize",
    "shell_scroll",
    "shell_ack",
    "shell_detach",
    "shell_kill",
    "shell_open_link",
  ];
  for cmd in shell {
    assert!(call("terminal", cmd).is_ok(), "{cmd} on terminal");
    assert!(call("main", cmd).unwrap_err().contains("not allowed on window"), "{cmd} on main");
  }
  let runner_term = [
    "runner_term_attach",
    "runner_term_ack",
    "runner_term_input",
    "runner_term_resize",
    "runner_term_scroll",
    "runner_term_detach",
    "runner_term_open_link",
  ];
  for cmd in runner_term {
    assert!(call("runner-1", cmd).is_ok(), "{cmd} on runner-1");
    assert!(call("main", cmd).unwrap_err().contains("not allowed on window"), "{cmd} on main");
  }
}

#[test]
fn screen_show_is_allowed_for_the_main_window_only() {
  assert!(call("main", "screen_show").is_ok());
  for label in ["terminal", "task-1", "decisions", "manager"] {
    assert!(call(label, "screen_show").unwrap_err().contains("not allowed on window"), "{label}");
  }
}

#[test]
fn no_capability_reaching_main_grants_shell_permissions() {
  let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
  let matches_main = |pattern: &str| {
    pattern == "main" || pattern == "*" || pattern.strip_suffix('*').is_some_and(|prefix| "main".starts_with(prefix))
  };
  for entry in std::fs::read_dir(&dir).unwrap() {
    let path = entry.unwrap().path();
    let cap: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let reaches_main = ["windows", "webviews"].iter().any(|key| {
      cap[key].as_array().is_some_and(|list| list.iter().filter_map(|v| v.as_str()).any(matches_main))
    });
    if !reaches_main {
      continue;
    }
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    for perm in perm_ids(&cap) {
      assert!(!perm.starts_with("allow-shell-"), "{name}: {perm}");
      assert!(!perm.starts_with("allow-runner-term-"), "{name}: {perm}");
    }
  }
}

struct Child(tauri::Webview<tauri::test::MockRuntime>);

impl AsRef<tauri::Webview<tauri::test::MockRuntime>> for Child {
  fn as_ref(&self) -> &tauri::Webview<tauri::test::MockRuntime> {
    &self.0
  }
}

fn child_call(child: &str, cmd: &str) -> Result<(), String> {
  let app = build_app();
  let window = tauri::window::WindowBuilder::new(&app, "main").build().unwrap();
  for label in ["main", "manager", "decisions", "outbox", "terminal"] {
    window
      .add_child(
        WebviewBuilder::new(label, WebviewUrl::default()),
        LogicalPosition::new(0, 0),
        LogicalSize::new(100, 100),
      )
      .unwrap();
  }
  let webview = Child(app.get_webview(child).unwrap());
  let request = InvokeRequest {
    cmd: cmd.into(),
    callback: CallbackFn(0),
    error: CallbackFn(1),
    url: "tauri://localhost".parse().unwrap(),
    body: InvokeBody::default(),
    headers: Default::default(),
    invoke_key: INVOKE_KEY.into(),
  };
  get_ipc_response(&webview, request).map(|_| ()).map_err(|e| e.to_string())
}

fn denied(child: &str, cmd: &str) -> bool {
  child_call(child, cmd).is_err_and(|e| e.contains("not allowed"))
}

#[test]
fn chat_and_card_links_are_reachable_from_exactly_one_side() {
  for cmd in ["decisions_open_for_session", "decisions_focus_card", "manager_take_focus_room"] {
    assert!(call("manager", cmd).is_ok(), "{cmd}");
    assert!(child_call("manager", cmd).is_ok(), "{cmd}");
    for label in ["main", "decisions"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} {label}");
    }
  }
  assert!(call("decisions", "manager_focus_room").is_ok());
  assert!(child_call("decisions", "manager_focus_room").is_ok());
  for label in ["main", "manager"] {
    assert!(call(label, "manager_focus_room").unwrap_err().contains("not allowed on window"), "{label}");
  }
}

#[test]
fn child_manager_webview_gets_manager_grants_only() {
  for cmd in ["manager_rooms", "manager_activity_snapshot", "manager_switch_agent", "manager_open_apps", "manager_revoke", "decisions_get", "manager_reset_identity", "outbox_create"] {
    assert!(child_call("manager", cmd).is_ok(), "{cmd}");
  }
  for cmd in [
    "runner_open_terminal",
    "local_db_execute",
    "local_db_select",
    "screen_show",
    "screens_active",
    "terminal_show",
    "runner_enabled",
    "decisions_list",
    "outbox_list",
    "shell_create",
    "shell_input",
    "shell_kill",
    "shell_machines",
    "runner_term_attach",
  ] {
    assert!(denied("manager", cmd), "{cmd}");
  }
}

#[test]
fn main_webview_cannot_reach_embedded_page_commands() {
  for cmd in ["manager_rooms", "manager_switch_agent", "manager_reset_identity", "decisions_answer", "decisions_list", "outbox_create", "shell_create"] {
    assert!(denied("main", cmd), "{cmd}");
  }
}

#[test]
fn child_decisions_webview_reaches_decisions_not_manager() {
  assert!(child_call("decisions", "decisions_list").is_ok());
  assert!(child_call("decisions", "decisions_open_link").is_ok());
  for cmd in ["manager_rooms", "manager_switch_agent", "outbox_create", "runner_open_terminal", "local_db_execute", "screen_show", "shell_create"] {
    assert!(denied("decisions", cmd), "{cmd}");
  }
}

#[test]
fn child_outbox_webview_reaches_outbox_not_manager() {
  assert!(child_call("outbox", "outbox_create").is_ok());
  for cmd in ["manager_rooms", "decisions_list", "runner_open_terminal", "local_db_execute", "screen_show", "shell_create"] {
    assert!(denied("outbox", cmd), "{cmd}");
  }
}

#[test]
fn main_webview_keeps_its_migrated_permissions() {
  for cmd in ["screen_show", "decisions_open_count", "outbox_pending_count", "local_db_select", "idle_supported", "runner_enabled", "toast_push", "recorder_status", "skill_library_read"] {
    assert!(child_call("main", cmd).is_ok(), "{cmd}");
  }
}

#[test]
fn embedded_children_do_not_inherit_main_window_grants() {
  for child in ["manager", "decisions", "outbox"] {
    for cmd in ["screen_show", "idle_supported", "toast_push", "recorder_status", "skill_library_read", "manager_set_relay_auth"] {
      assert!(denied(child, cmd), "{cmd} on {child}");
    }
  }
  assert!(denied("manager", "decisions_open_count"));
  assert!(denied("decisions", "decisions_open_count"));
}

fn glob_matches(pattern: &str, text: &str) -> bool {
  fn go(p: &[char], t: &[char]) -> bool {
    match p.split_first() {
      None => t.is_empty(),
      Some(('*', rest)) => (0..=t.len()).any(|i| go(rest, &t[i..])),
      Some(('?', rest)) => !t.is_empty() && go(rest, &t[1..]),
      Some((c, rest)) => t.first() == Some(c) && go(rest, &t[1..]),
    }
  }
  go(&pattern.chars().collect::<Vec<_>>(), &text.chars().collect::<Vec<_>>())
}

#[test]
fn glob_matcher_handles_wildcards() {
  assert!(glob_matches("main", "main"));
  assert!(!glob_matches("main", "mai"));
  assert!(glob_matches("*", "main"));
  assert!(glob_matches("ma*", "main"));
  assert!(glob_matches("*in", "main"));
  assert!(glob_matches("m*n", "main"));
  assert!(glob_matches("*a*i*", "main"));
  assert!(!glob_matches("task-*", "main"));
  assert!(!glob_matches("mainx*", "main"));
  assert!(!glob_matches("ma*ain", "main"));
  assert!(glob_matches("ma?n", "main"));
  assert!(glob_matches("?*", "m"));
  assert!(!glob_matches("ma?n", "man"));
  assert!(!glob_matches("?", ""));
}

#[test]
fn no_capability_lists_main_under_windows() {
  let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
  let mut naming_main = 0;
  for entry in std::fs::read_dir(&dir).unwrap() {
    let path = entry.unwrap().path();
    let cap: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let list = |key: &str| -> Vec<String> {
      cap[key].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
    };
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    assert!(!list("windows").iter().any(|w| glob_matches(w, "main")), "{name} lists main under windows");
    if list("webviews").iter().any(|w| w == "main") {
      naming_main += 1;
    }
  }
  assert!(naming_main >= 23, "{naming_main}");
}

const WINDOW_CHROME: [&str; 5] = [
  "plugin:window|close",
  "plugin:window|minimize",
  "plugin:window|start_dragging",
  "plugin:window|toggle_maximize",
  "plugin:window|internal_toggle_maximize",
];

#[test]
fn docked_children_get_no_window_chrome_while_standalone_windows_keep_it() {
  for label in ["manager", "decisions", "outbox", "terminal"] {
    for cmd in WINDOW_CHROME {
      assert!(denied(label, cmd), "{cmd} on child {label}");
      let standalone = call(label, cmd);
      assert!(!standalone.as_ref().is_err_and(|e| e.contains("not allowed")), "{cmd} on standalone {label}: {standalone:?}");
    }
  }
}

#[test]
fn window_chrome_capabilities_are_window_scoped_only() {
  let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
  for label in ["manager", "decisions", "outbox", "terminal"] {
    let text = std::fs::read_to_string(dir.join(format!("{label}-window.json"))).unwrap();
    let cap: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(cap["windows"], serde_json::json!([label]));
    assert!(cap.get("webviews").is_none(), "{label}-window must not name webviews");
    let main = std::fs::read_to_string(dir.join(format!("{label}.json"))).unwrap();
    assert!(!main.contains("core:window:"), "{label}.json still grants window chrome");
  }
}

#[test]
fn standalone_pages_keep_default_commands_and_children_do_not_get_them() {
  for label in ["task-1", "page-1", "quick-add"] {
    assert!(call(label, "local_db_select").is_ok(), "{label}");
  }
  for child in ["manager", "decisions", "outbox"] {
    assert!(denied(child, "local_db_select"), "{child}");
  }
}

#[test]
fn a_real_main_webview_window_can_dock_children_with_production_grants() {
  let app = build_app();
  let main = WebviewWindowBuilder::new(&app, "main", WebviewUrl::default()).build().unwrap();
  main
    .as_ref()
    .window()
    .add_child(WebviewBuilder::new("manager", WebviewUrl::default()), LogicalPosition::new(72, 40), LogicalSize::new(400, 300))
    .unwrap();
  let request = |cmd: &str| InvokeRequest {
    cmd: cmd.into(),
    callback: CallbackFn(0),
    error: CallbackFn(1),
    url: "tauri://localhost".parse().unwrap(),
    body: InvokeBody::default(),
    headers: Default::default(),
    invoke_key: INVOKE_KEY.into(),
  };
  assert!(get_ipc_response(&main, request("screens_layout")).is_ok());
  assert!(get_ipc_response(&main, request("screen_show")).is_ok());
  assert!(get_ipc_response(&main, request("screens_active")).is_ok());
  let child = Child(app.get_webview("manager").unwrap());
  assert!(get_ipc_response(&child, request("manager_rooms")).is_ok());
  for cmd in ["screens_layout", "screens_active", "screen_show", "plugin:window|close", "plugin:window|start_dragging"] {
    let err = get_ipc_response(&child, request(cmd)).unwrap_err().to_string();
    assert!(err.contains("not allowed"), "{cmd}: {err}");
  }
  assert!(app.get_webview("main").is_some());
}

#[test]
fn screens_layout_is_allowed_for_the_main_webview_only() {
  for cmd in ["screens_layout", "screens_active"] {
    assert!(child_call("main", cmd).is_ok(), "{cmd}");
    for child in ["manager", "decisions", "outbox"] {
      assert!(denied(child, cmd), "{cmd} on {child}");
    }
    for label in ["terminal", "task-1", "decisions", "manager"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} on {label}");
    }
  }
}

#[test]
fn docked_pages_never_take_a_webview_window_command_argument() {
  let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
  let text = std::fs::read_to_string(src.join("screens.rs")).unwrap();
  let production = text.split("#[cfg(test)]").next().unwrap();
  let mut commands = 0;
  for chunk in production.split("#[tauri::command]").skip(1) {
    let signature = chunk.split('{').next().unwrap();
    assert!(!signature.contains("WebviewWindow"), "{signature}");
    commands += 1;
  }
  assert_eq!(commands, 11);
  let header = std::fs::read_to_string(src.join("screen_header.rs")).unwrap();
  let header = header.split("#[cfg(test)]").next().unwrap();
  let mut header_commands = 0;
  for chunk in header.split("#[tauri::command]").skip(1) {
    let signature = chunk.split('{').next().unwrap();
    assert!(!signature.contains("WebviewWindow"), "{signature}");
    header_commands += 1;
  }
  assert_eq!(header_commands, 4);
}

const SHELL: [&str; 12] = [
  "shell_machines",
  "shell_caps",
  "shell_list",
  "shell_create",
  "shell_attach",
  "shell_input",
  "shell_resize",
  "shell_scroll",
  "shell_ack",
  "shell_detach",
  "shell_kill",
  "shell_open_link",
];

const RUNNER_TERM: [&str; 7] = [
  "runner_term_attach",
  "runner_term_ack",
  "runner_term_input",
  "runner_term_resize",
  "runner_term_scroll",
  "runner_term_detach",
  "runner_term_open_link",
];

#[test]
fn docked_terminal_child_reaches_shell_and_voice_commands() {
  for cmd in SHELL.into_iter().chain([
    "manager_stt_settings_get",
    "manager_stt_transcribe",
    "manager_stt_llm_chat",
    "terminal_llm_suggest",
    "terminal_ai_generate",
  ]) {
    assert!(child_call("terminal", cmd).is_ok(), "{cmd}");
  }
}

#[test]
fn docked_terminal_child_is_denied_everything_else() {
  for cmd in [
    "screen_show",
    "screens_layout",
    "screens_active",
    "manager_take_staged_draft",
    "manager_switch_agent",
    "manager_reset_identity",
    "manager_stt_models",
    "decisions_list",
    "decisions_get",
    "decisions_answer",
    "outbox_create",
    "outbox_list",
    "runner_open_terminal",
    "local_db_execute",
    "idle_supported",
  ]
  .into_iter()
  .chain(RUNNER_TERM)
  .chain(WINDOW_CHROME)
  {
    assert!(denied("terminal", cmd), "{cmd}");
  }
}

#[test]
fn terminal_manager_chat_bridge_is_scoped_correctly() {
  for cmd in [
    "manager_rooms",
    "manager_send",
    "manager_stage_draft",
    "manager_spawn_profiles",
    "manager_spawn_session",
    "manager_focus_room",
  ] {
    assert!(call("terminal", cmd).is_ok(), "standalone {cmd}");
    assert!(child_call("terminal", cmd).is_ok(), "docked {cmd}");
  }
  assert!(call("manager", "manager_take_staged_draft").is_ok());
  assert!(child_call("manager", "manager_take_staged_draft").is_ok());
  for label in ["main", "decisions", "outbox"] {
    assert!(denied(label, "manager_stage_draft"), "stage_draft on {label}");
    assert!(denied(label, "manager_take_staged_draft"), "take_staged_draft on {label}");
  }
  for cmd in ["manager_available_agents", "manager_start"] {
    assert!(call("manager", cmd).is_ok(), "manager {cmd}");
    assert!(child_call("manager", cmd).is_ok(), "docked manager {cmd}");
    for label in ["main", "decisions", "outbox", "terminal"] {
      assert!(denied(label, cmd), "{cmd} denied on {label}");
    }
  }
}

#[test]
fn standalone_terminal_window_keeps_shell_and_window_controls() {
  for cmd in SHELL {
    assert!(call("terminal", cmd).is_ok(), "{cmd}");
  }
  for cmd in WINDOW_CHROME {
    let result = call("terminal", cmd);
    assert!(!result.as_ref().is_err_and(|e| e.contains("not allowed")), "{cmd}: {result:?}");
  }
}

#[test]
fn main_and_other_docked_children_never_reach_shell_commands() {
  for child in ["main", "manager", "decisions", "outbox"] {
    for cmd in SHELL.into_iter().chain(RUNNER_TERM) {
      assert!(denied(child, cmd), "{cmd} on {child}");
    }
  }
}

#[test]
fn shell_grants_live_only_in_terminal_scoped_capabilities() {
  let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
  let docked_or_main = ["main", "manager", "decisions", "outbox"];
  for entry in std::fs::read_dir(&dir).unwrap() {
    let path = entry.unwrap().path();
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let cap: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let list = |key: &str| -> Vec<String> {
      cap[key].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
    };
    let targets: Vec<String> = list("windows").into_iter().chain(list("webviews")).collect();
    let perms = perm_ids(&cap);
    let shell = perms.iter().any(|p| p.starts_with("allow-shell-"));
    let runner_term = perms.iter().any(|p| p.starts_with("allow-runner-term-"));
    if shell {
      assert!(!targets.is_empty() && targets.iter().all(|t| t == "terminal"), "{name}: {targets:?}");
    }
    if runner_term {
      assert!(!targets.is_empty() && targets.iter().all(|t| t.starts_with("runner-")), "{name}: {targets:?}");
    }
    if perms.iter().any(|p| p == "allow-terminal-set-title") {
      for label in docked_or_main {
        assert!(!targets.iter().any(|t| glob_matches(t, label)), "{name} reaches {label}");
      }
    }
    if shell || runner_term {
      for label in docked_or_main {
        assert!(!targets.iter().any(|t| glob_matches(t, label)), "{name} reaches {label}");
      }
    }
    if name == "terminal-window.json" {
      assert!(cap.get("webviews").is_none());
      assert_eq!(list("windows"), ["terminal"]);
      assert!(!shell && !runner_term);
    }
    if name == "terminal.json" {
      assert_eq!(list("windows"), ["terminal"]);
      assert_eq!(list("webviews"), ["terminal"]);
    }
  }
}

#[test]
fn pop_out_and_popped_are_allowed_for_the_main_webview_only() {
  for cmd in ["screen_pop_out", "screens_popped"] {
    assert!(child_call("main", cmd).is_ok(), "{cmd}");
    assert!(call("main", cmd).is_ok(), "{cmd} on window main");
    for label in ["manager", "decisions", "outbox", "terminal", "task-1"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} on window {label}");
    }
  }
}

#[test]
fn dock_back_is_allowed_for_the_standalone_screen_windows_only() {
  for label in ["manager", "decisions", "outbox", "terminal"] {
    assert!(call(label, "screen_dock_back").is_ok(), "{label}");
  }
  for label in ["main", "task-1", "page-1"] {
    assert!(call(label, "screen_dock_back").unwrap_err().contains("not allowed on window"), "{label}");
  }
  assert!(denied("main", "screen_dock_back"));
}

#[test]
fn docked_children_are_denied_pop_out_dock_back_and_popped() {
  for child in ["manager", "decisions", "outbox", "terminal"] {
    for cmd in ["screen_pop_out", "screen_dock_back", "screens_popped"] {
      assert!(denied(child, cmd), "{cmd} on child {child}");
    }
  }
}

#[test]
fn standalone_screen_windows_are_denied_pop_out() {
  for label in ["manager", "decisions", "outbox", "terminal"] {
    for cmd in ["screen_pop_out", "screens_popped"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} on {label}");
    }
  }
}

#[test]
fn dock_back_is_granted_only_by_window_scoped_capabilities() {
  let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
  for entry in std::fs::read_dir(&dir).unwrap() {
    let path = entry.unwrap().path();
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let cap: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let has = |perm: &str| perm_ids(&cap).iter().any(|p| p == perm);
    let is_window_file = ["manager", "decisions", "outbox", "terminal"].iter().any(|l| name == format!("{l}-window.json"));
    assert_eq!(has("allow-screen-dock-back"), is_window_file, "{name}");
    if has("allow-screen-pop-out") || has("allow-screens-popped") {
      assert_eq!(name, "runner-main.json");
      assert_eq!(cap["webviews"], serde_json::json!(["main"]));
      assert!(cap.get("windows").is_none());
    }
  }
}

#[test]
fn screens_set_background_is_allowed_for_the_main_webview_only() {
  assert!(call("main", "screens_set_background").is_ok());
  for child in ["manager", "decisions", "outbox", "terminal"] {
    assert!(denied(child, "screens_set_background"), "child {child}");
  }
}

#[test]
fn screens_trace_is_allowed_for_main_and_docked_children() {
  assert!(call("main", "screens_trace").is_ok());
  for child in ["manager", "decisions", "outbox", "terminal"] {
    assert!(child_call(child, "screens_trace").is_ok(), "child {child}");
  }
}

#[test]
fn screens_suspend_is_allowed_for_the_main_webview_only() {
  assert!(child_call("main", "screens_suspend").is_ok());
  assert!(call("main", "screens_suspend").is_ok());
  for child in ["manager", "decisions", "outbox", "terminal"] {
    assert!(denied(child, "screens_suspend"), "child {child}");
  }
  for label in ["manager", "decisions", "outbox", "terminal", "task-1", "page-1"] {
    assert!(call(label, "screens_suspend").unwrap_err().contains("not allowed on window"), "window {label}");
  }
}

#[test]
fn terminal_set_title_is_allowed_for_the_terminal_only() {
  assert!(child_call("terminal", "terminal_set_title").is_ok());
  assert!(call("terminal", "terminal_set_title").is_ok());
  for child in ["main", "manager", "decisions", "outbox"] {
    assert!(denied(child, "terminal_set_title"), "child {child}");
  }
  for label in ["main", "manager", "decisions", "outbox", "task-1"] {
    assert!(call(label, "terminal_set_title").unwrap_err().contains("not allowed on window"), "window {label}");
  }
}

#[test]
fn suspend_and_title_grants_are_scoped_to_one_capability_each() {
  let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
  let (mut suspend, mut title) = (0, 0);
  for entry in std::fs::read_dir(&dir).unwrap() {
    let path = entry.unwrap().path();
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let cap: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let has = |perm: &str| perm_ids(&cap).iter().any(|p| p == perm);
    if has("allow-screens-suspend") {
      suspend += 1;
      assert_eq!(name, "runner-main.json");
      assert_eq!(cap["webviews"], serde_json::json!(["main"]));
      assert!(cap.get("windows").is_none());
    }
    if has("allow-terminal-set-title") {
      title += 1;
      assert_eq!(name, "terminal.json");
      assert_eq!(cap["webviews"], serde_json::json!(["terminal"]));
      assert!(!perm_ids(&cap).iter().any(|p| p == "allow-screens-suspend"));
    }
  }
  assert_eq!((suspend, title), (1, 1));
}

#[test]
fn terminal_llm_suggest_is_reachable_from_the_terminal_only() {
  assert!(call("terminal", "terminal_llm_suggest").is_ok());
  assert!(child_call("terminal", "terminal_llm_suggest").is_ok());
  assert!(call("main", "terminal_llm_suggest").unwrap_err().contains("not allowed on window"));
  for child in ["main", "manager", "decisions", "outbox"] {
    assert!(denied(child, "terminal_llm_suggest"), "{child}");
  }
}

#[test]
fn terminal_ai_generate_is_reachable_from_the_terminal_only() {
  assert!(call("terminal", "terminal_ai_generate").is_ok());
  assert!(child_call("terminal", "terminal_ai_generate").is_ok());
  assert!(call("main", "terminal_ai_generate").unwrap_err().contains("not allowed on window"));
  for child in ["main", "manager", "decisions", "outbox"] {
    assert!(denied(child, "terminal_ai_generate"), "{child}");
  }
}

#[test]
fn decisions_tab_bridge_is_split_between_the_docked_child_and_main() {
  assert!(child_call("decisions", "decisions_tabs_state").is_ok());
  assert!(denied("main", "decisions_tabs_state"));
  assert!(child_call("main", "decisions_tab_select").is_ok());
  for child in ["manager", "decisions", "outbox", "terminal"] {
    assert!(denied(child, "decisions_tab_select"), "{child}");
  }
  for child in ["manager", "outbox", "terminal"] {
    assert!(denied(child, "decisions_tabs_state"), "{child}");
  }
  assert!(call("manager", "decisions_tab_select").unwrap_err().contains("not allowed on window"));
  assert!(call("task-1", "decisions_tabs_state").unwrap_err().contains("not allowed on window"));
}

#[test]
fn outbox_header_bridge_is_split_between_the_docked_child_and_main() {
  assert!(child_call("outbox", "outbox_header_state").is_ok());
  assert!(child_call("main", "outbox_header_action").is_ok());
  for child in ["main", "manager", "decisions", "terminal"] {
    assert!(denied(child, "outbox_header_state"), "{child}");
  }
  for child in ["manager", "decisions", "outbox", "terminal"] {
    assert!(denied(child, "outbox_header_action"), "{child}");
  }
  assert!(call("task-1", "outbox_header_state").unwrap_err().contains("not allowed on window"));
  assert!(call("task-1", "outbox_header_action").unwrap_err().contains("not allowed on window"));
}

#[test]
fn terminal_header_bridge_is_split_between_the_docked_child_and_main() {
  assert!(child_call("terminal", "terminal_header_state").is_ok());
  assert!(child_call("main", "terminal_header_action").is_ok());
  for child in ["main", "manager", "decisions", "outbox"] {
    assert!(denied(child, "terminal_header_state"), "{child}");
  }
  for child in ["manager", "decisions", "outbox", "terminal"] {
    assert!(denied(child, "terminal_header_action"), "{child}");
  }
  for cmd in SHELL {
    assert!(denied("main", cmd), "{cmd}");
  }
  assert!(call("task-1", "terminal_header_state").unwrap_err().contains("not allowed on window"));
  assert!(call("task-1", "terminal_header_action").unwrap_err().contains("not allowed on window"));
}

const MANAGER_PTY: [&str; 6] = [
  "manager_pty_attach",
  "manager_pty_ack",
  "manager_pty_input",
  "manager_pty_resize",
  "manager_pty_scroll",
  "manager_pty_detach",
];

#[test]
fn manager_pty_commands_are_scoped_to_manager_only() {
  for cmd in MANAGER_PTY {
    assert!(call("manager", cmd).is_ok(), "standalone {cmd}");
    assert!(child_call("manager", cmd).is_ok(), "docked {cmd}");
    for label in ["main", "task-1", "decisions", "outbox", "terminal"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} on window {label}");
    }
    for child in ["main", "decisions", "outbox", "terminal"] {
      assert!(denied(child, cmd), "{cmd} on child {child}");
    }
  }
  let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
  for entry in std::fs::read_dir(&dir).unwrap() {
    let path = entry.unwrap().path();
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let cap: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    if perm_ids(&cap).iter().any(|p| p.starts_with("allow-manager-pty-")) {
      assert_eq!(name, "manager.json", "unexpected capability with allow-manager-pty-*: {name}");
    }
  }
}

#[test]
fn manager_popout_commands_are_scoped_to_manager_webviews_only() {
  for cmd in ["manager_open_chat_window", "manager_popout_rooms"] {
    assert!(call("manager", cmd).is_ok(), "standalone {cmd}");
    assert!(child_call("manager", cmd).is_ok(), "docked {cmd}");
    assert!(call("manager-chat-0123456789abcdef", cmd).is_ok(), "popout {cmd}");
    for label in ["main", "task-1", "decisions", "outbox", "terminal"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} on window {label}");
    }
    for child in ["main", "decisions", "outbox", "terminal"] {
      assert!(denied(child, cmd), "{cmd} on child {child}");
    }
  }
}

#[test]
fn system_voice_commands_are_allowed_for_main_and_manager_only() {
  let build = include_str!("../build.rs");
  let commands: Vec<&str> = build
    .lines()
    .filter_map(|l| l.trim().strip_prefix('"'))
    .filter_map(|l| l.strip_suffix("\","))
    .filter(|c| c.starts_with("system_voice_"))
    .collect();
  assert_eq!(commands.len(), 9, "{commands:?}");
  for cmd in commands {
    assert!(child_call("main", cmd).is_ok(), "{cmd} on main child");
    assert!(child_call("manager", cmd).is_ok(), "{cmd} on manager child");
    assert!(call("manager", cmd).is_ok(), "{cmd} on manager window");
    for child in ["decisions", "outbox", "terminal"] {
      assert!(denied(child, cmd), "{cmd} on child {child}");
    }
    for label in ["task-1", "page-1", "decisions", "quick-add", "popover", "system-voice-pill"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} on {label}");
    }
  }
  assert!(call("system-voice-pill", "local_db_select").unwrap_err().contains("not allowed on window"));
}
