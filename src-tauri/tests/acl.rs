use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{get_ipc_response, mock_builder, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::{WebviewUrl, WebviewWindowBuilder};

macro_rules! probes {
  ($($name:ident),*) => {
    $(#[tauri::command] fn $name() -> bool { true })*
    fn handler() -> impl Fn(tauri::ipc::Invoke<tauri::test::MockRuntime>) -> bool + Send + Sync + 'static {
      tauri::generate_handler![$($name),*]
    }
  };
}
probes!(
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
  decisions_open_link,
  manager_rooms,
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
  system_voice_apply,
  system_voice_status,
  system_voice_request_permission,
  system_voice_input_devices
);

fn call(label: &str, cmd: &str) -> Result<(), String> {
  let app = mock_builder().invoke_handler(handler()).build(tauri::generate_context!()).unwrap();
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
fn system_voice_commands_are_allowed_for_main_and_manager_only() {
  let build = include_str!("../build.rs");
  let commands: Vec<&str> = build
    .lines()
    .filter_map(|l| l.trim().strip_prefix('"'))
    .filter_map(|l| l.strip_suffix("\","))
    .filter(|c| c.starts_with("system_voice_"))
    .collect();
  assert_eq!(commands.len(), 4, "{commands:?}");
  for cmd in commands {
    for label in ["main", "manager"] {
      assert!(call(label, cmd).is_ok(), "{cmd} on {label}");
    }
    for label in ["task-1", "page-1", "decisions", "quick-add", "popover"] {
      assert!(call(label, cmd).unwrap_err().contains("not allowed on window"), "{cmd} on {label}");
    }
  }
}
