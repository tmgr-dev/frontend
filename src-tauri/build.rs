/// Every app command is behind a permission, granted only to the app's own windows in
/// capabilities/default.json. Without this list, any webview (a plugin window included) could call them.
const APP_COMMANDS: &[&str] = &[
  "idle_supported",
  "capture_screenshot",
  "capture_selection",
  "take_capture",
  "reveal_download",
  "local_db_backup",
  "local_db_batch",
  "local_db_execute",
  "local_db_select",
  "local_export_write",
  "local_reveal",
  "local_identity_set",
  "local_identity_clear",
  "local_profile_get",
  "local_profile_create",
  "local_profile_update",
  "local_profile_link",
  "local_profile_unlink",
  "local_backup_now",
  "local_backup_list",
  "local_backup_status",
  "local_backup_reveal",
  "local_file_write",
  "local_move_freeze",
  "local_move_unfreeze",
  "local_source_revision",
  "local_move_snapshot",
  "local_move_build_bundle",
  "local_move_put",
  "local_move_archive",
  "local_workspace_remove",
  "local_workspace_create_demo",
  "local_workspace_delete_demo",
  "local_move_export_file",
  "local_move_pick_export_target",
  "local_move_accept_lost",
  "local_move_clear_decision",
  "local_move_add_refused",
  "local_workspace_create",
  "local_workspace_set_schema",
  "local_workspaces_list",
  "plugins_dev_list",
  "plugins_dev_fingerprints",
  "plugins_dev_reveal",
  "plugins_safe_mode",
  "plugins_set_safe_mode",
  "plugin_pick_file",
  "skills_scan",
  "git_track_update",
  "git_track_pick_folder",
  "activity_supported",
  "activity_apps",
  "activity_update",
  "activity_suggestions",
  "activity_consume",
  "activity_forget",
  "skills_pick_folder",
  "skills_read_files",
  "skill_library_read",
  "skill_library_write",
  "skill_library_export",
  "skill_library_import_pick",
  "skill_library_migrate_local",
  "plugin_fetch",
  "plugin_image_fetch",
  "plugin_notify",
  "plugin_open_tg_link",
  "hide_quick_add",
  "open_quick_add",
  "open_task_window",
  "focus_task_window",
  "open_page_window",
  "focus_page_window",
  "take_quick_add",
  "tray_update",
  "dnd_update",
  "hotkeys_update",
  "hotkey_open",
  "popover_state",
  "popover_action",
  "popover_quick_add",
  "popover_resize",
  "popover_extras_update",
  "toast_push",
  "toast_action",
  "toast_dismiss",
  "toast_resize",
  "toast_expand",
  "toast_hover",
  "toast_state",
  "native_locale_set",
  "mark_update_relaunch",
  "relaunch_after_update",
  "plugin_page_put",
  "plugin_window_open",
  "plugin_window_call",
  "plugin_window_reply",
  "plugin_windows_close",
  "plugin_github_release",
  "plugin_catalog",
  "plugin_catalog_refresh",
  "plugin_install",
  "plugins_installed_list",
  "plugin_uninstall",
  "persona_cache_put",
  "persona_cache_get",
  "persona_cache_clear_for_user",
  "persona_cache_migrate_local",
  "persona_llm_clear_for_user",
  "persona_llm_migrate_local",
  "llm_config_set",
  "llm_config_get",
  "llm_chat",
  "llm_cancel",
  "llm_detect",
  "llm_lan_confirm",
  "llm_models",
  "llm_test",
  "llm_complete",
  "agents_detect",
  "agent_connect_run",
  "local_token_issue",
  "local_token_list",
  "local_token_revoke",
  "local_token_revoke_all",
  "local_token_copy",
  "local_access_status",
  "local_access_set_enabled",
  "local_access_ready",
  "local_access_reply",
  "runner_enabled",
  "runner_allowed_list",
  "runner_set_enabled",
  "runner_status",
  "runner_profiles",
  "runner_sessions",
  "runner_start_run",
  "runner_project_folder",
  "runner_pick_folder",
  "runner_halt",
  "runner_switch_agent",
  "runner_auto_switch",
  "runner_set_auto_switch",
  "runner_autopilot_status",
  "runner_autopilot_control",
  "runner_open_terminal",
  "runner_watch",
  "runner_unwatch",
  "runner_term_attach",
  "runner_term_ack",
  "runner_term_input",
  "runner_term_resize",
  "runner_term_scroll",
  "runner_term_detach",
  "runner_term_open_link",
  "usage_scan",
  "usage_consent",
  "usage_consent_set",
  "usage_forget",
  "usage_overview",
  "usage_tasks",
  "usage_task",
  "decisions_open_count",
  "decisions_list",
  "decisions_get",
  "decisions_answer",
  "decisions_message",
  "decisions_dismiss_all",
  "decisions_diff",
  "decisions_open_link",
  "decisions_pending_task_comments",
  "decisions_mark_task_comment",
  "decisions_skip_task_comment",
  "manager_rooms",
  "manager_activity_snapshot",
  "manager_history",
  "manager_send",
  "manager_put_blob",
  "manager_search",
  "manager_commands",
  "manager_queued",
  "manager_queued_why",
  "manager_cancel",
  "manager_submit_draft",
  "manager_clear_draft",
  "manager_dismiss_question",
  "manager_dismiss_all_questions",
  "manager_artifact_list",
  "manager_artifact_read",
  "manager_artifact_write",
  "manager_artifact_versions",
  "manager_artifact_rollback",
  "manager_folder_projects",
  "manager_folder_browse",
  "manager_folder_worktrees",
  "manager_folder_pin",
  "manager_folder_unpin",
  "manager_folder_mkdir",
  "manager_folder_create_worktree",
  "manager_mention_inject",
  "manager_agent_models",
  "manager_switch_agent",
  "manager_stop",
  "manager_remove",
  "manager_spawn_profiles",
  "manager_spawn_session",
  "manager_spawn_card",
  "manager_spawn_decide",
  "manager_permit_answer",
  "manager_permit_refresh",
  "manager_poll_answer",
  "manager_secret_drop_status",
  "manager_secret_drop_reveal",
  "manager_secret_drop_reauth",
  "manager_secret_drop_retry_save",
  "manager_presence_status",
  "manager_presence_setup",
  "manager_presence_publish",
  "manager_presence_lock",
  "manager_trust_state",
  "manager_join_decide",
  "manager_revoke_decide",
  "manager_revoke",
  "manager_confirm_device_kind",
  "manager_reset_identity",
  "manager_open_join_code",
  "manager_close_join_code",
  "manager_join_with_code",
  "manager_pair_local_runner",
  "manager_machines",
  "manager_connect_followers",
  "manager_followers",
  "manager_remote_policy",
  "manager_remote_policy_set",
  "manager_open_external_url",
  "manager_set_relay_auth",
  "manager_clear_relay_auth",
  "tts_status",
  "tts_install",
  "tts_cancel_install",
  "tts_remove",
  "tts_check",
  "tts_synthesize",
  "tts_stop",
  "tts_settings_get",
  "tts_settings_set",
  "tts_external_synthesize",
  "tts_external_test",
  "tts_external_health",
  "manager_stt_models",
  "manager_stt_install",
  "manager_stt_cancel_install",
  "manager_stt_remove",
  "manager_stt_settings_get",
  "manager_stt_settings_set",
  "manager_stt_llm_chat",
  "manager_stt_transcribe",
  "manager_resolve_dialog",
  "decisions_pending_actions",
  "decisions_claim_action",
  "decisions_finish_action",
  "phones_begin_pairing",
  "phones_open_window",
  "phones_list",
  "phones_pairing",
  "phones_confirm",
  "phones_cancel",
  "phones_revoke",
];

fn build_widget_reload() {
  use std::path::PathBuf;
  use std::process::Command;

  println!("cargo:rerun-if-changed=widget-reload/TMGRWidgetReload.swift");
  println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");
  println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
  let min = std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "13.3".into());
  let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
    Ok("aarch64") => "arm64",
    _ => "x86_64",
  };
  let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
  let lib = out.join("libtmgr_widget_reload.a");
  let status = Command::new("xcrun")
    .args(["swiftc", "-emit-library", "-static", "-parse-as-library", "-module-name", "TMGRWidgetReload"])
    .args(["-target", &format!("{arch}-apple-macos{min}")])
    .args(["-Xfrontend", "-disable-autolink-framework", "-Xfrontend", "WidgetKit"])
    .arg("widget-reload/TMGRWidgetReload.swift")
    .arg("-o")
    .arg(&lib)
    .status()
    .expect("failed to run swiftc");
  assert!(status.success(), "swiftc failed");
  let sdk = Command::new("xcrun").args(["--show-sdk-path"]).output().expect("xcrun failed");
  let sdk = String::from_utf8(sdk.stdout).unwrap();
  println!("cargo:rustc-link-search=native={}", out.display());
  println!("cargo:rustc-link-search=native={}/usr/lib/swift", sdk.trim());
  println!("cargo:rustc-link-lib=static=tmgr_widget_reload");
  println!("cargo:rustc-link-arg=-Wl,-weak_framework,WidgetKit");
  println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}

fn build_presence() {
  use std::path::PathBuf;
  use std::process::Command;

  println!("cargo:rerun-if-changed=presence/TMGRPresence.swift");
  let min = std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "13.3".into());
  let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
    Ok("aarch64") => "arm64",
    _ => "x86_64",
  };
  let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
  let status = Command::new("xcrun")
    .args(["swiftc", "-emit-library", "-static", "-parse-as-library", "-module-name", "TMGRPresence"])
    .args(["-target", &format!("{arch}-apple-macos{min}")])
    .arg("presence/TMGRPresence.swift")
    .arg("-o")
    .arg(out.join("libtmgr_presence.a"))
    .status()
    .expect("failed to run swiftc");
  assert!(status.success(), "swiftc failed");
  println!("cargo:rustc-link-lib=static=tmgr_presence");
  println!("cargo:rustc-link-lib=framework=LocalAuthentication");
  println!("cargo:rustc-link-lib=framework=CryptoKit");
}

fn main() {
  if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
    build_widget_reload();
    build_presence();
  }
  tauri_build::try_build(
    tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(APP_COMMANDS)),
  )
  .expect("failed to run tauri-build");
}
