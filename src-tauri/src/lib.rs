mod activity;
mod agent_connect;
mod cli_install;
mod app_links;
#[cfg(target_os = "macos")]
mod app_menu;
mod capture;
#[cfg(unix)]
mod decisions;
mod manager;
mod system_voice;
#[cfg(unix)]
mod outbox;
#[cfg(feature = "relay-probe")]
pub mod relay_probe {
  pub use crate::manager::relay::http::LoginToken;
  pub use crate::manager::relay::port::RelayPort;
  pub use crate::manager::relay::ports::{KeyStore, Slot};
  pub use crate::manager::relay::switch::{build_engine, EngineSpec};
}
mod downloads;
mod embeds;
mod git_track;
mod idle;
mod local_access;
mod local_backups;
mod local_db;
mod local_demo;
mod local_export;
mod local_files;
#[doc(hidden)]
pub mod local_identity;
mod local_move;
mod local_profile;
mod local_watch;
mod local_workspaces;
mod native_i18n;
mod page_windows;
mod persona_cache;
#[doc(hidden)]
pub mod persona_llm;
mod plugin_catalog;
mod plugin_dev;
mod plugin_files;
mod plugin_images;
mod plugin_market;
mod plugin_net;
mod plugin_notify;
mod plugin_open_link;
#[cfg(feature = "isolation-selftest")]
mod plugin_selftest;
mod plugin_tick;
mod plugin_windows;
mod popover;
mod recorder;
mod recorder_overlay;
mod quick_add;
mod runner;
mod screen_assist;
mod screen_header;
mod screens;
mod skill_files;
mod skill_library;
mod skill_scan;
mod task_windows;
mod terminal;
mod terminal_llm;
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
mod toast;
mod toast_fullscreen;
mod tray;
mod update_relaunch;
mod walk;
mod usage;
#[cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]
mod widget_state;

use std::path::{Path, PathBuf};

use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, RunEvent, Runtime, Url, WebviewWindowBuilder, WindowEvent};
#[cfg(target_os = "macos")]
use tauri::WebviewWindow;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_window_state::StateFlags;

pub(crate) fn configured_dev_url<R: Runtime>(app: &AppHandle<R>) -> Option<Url> {
  if cfg!(debug_assertions) {
    app.config().build.dev_url.clone()
  } else {
    None
  }
}

pub(crate) fn is_app_url_with_dev(url: &Url, dev_url: Option<&Url>) -> bool {
  match url.scheme() {
    "tauri" | "about" | "blob" | "data" => true,
    "http" | "https" => {
      if !url.username().is_empty() || url.password().is_some() {
        return false;
      }
      if url.host_str() == Some("tauri.localhost") && url.port().is_none() {
        return true;
      }
      dev_url.is_some_and(|dev| {
        dev.scheme() == "http"
          && matches!(dev.host_str(), Some("localhost") | Some("127.0.0.1"))
          && dev.port().is_some()
          && (url.scheme(), url.host_str(), url.port()) == (dev.scheme(), dev.host_str(), dev.port())
      })
    }
    _ => false,
  }
}

pub(crate) fn is_external_url_with_dev(url: &Url, dev_url: Option<&Url>) -> bool {
  matches!(url.scheme(), "http" | "https" | "mailto" | "tel") && !is_app_url_with_dev(url, dev_url)
}

pub(crate) fn is_app_url_filter<R: Runtime>(app: &AppHandle<R>) -> impl Fn(&Url) -> bool + Send + Sync + 'static {
  let dev = configured_dev_url(app);
  move |url| is_app_url_with_dev(url, dev.as_ref())
}

fn unique_download_path(dir: PathBuf, suggested: &Path, url: &Url) -> PathBuf {
  let name = suggested
    .file_name()
    .map(|n| n.to_string_lossy().into_owned())
    .or_else(|| url.path_segments().and_then(|mut s| s.next_back().map(str::to_owned)))
    .filter(|n| !n.is_empty())
    .unwrap_or_else(|| "download".to_owned());
  let candidate = dir.join(&name);
  if !candidate.exists() {
    return candidate;
  }
  let path = PathBuf::from(&name);
  let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| name.clone());
  let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
  (1..).map(|i| dir.join(format!("{stem} ({i}){ext}"))).find(|p| !p.exists()).unwrap()
}

fn home_url<R: Runtime>(app: &AppHandle<R>) -> Url {
  if cfg!(debug_assertions) {
    app.config().build.dev_url.clone().unwrap_or_else(|| "tauri://localhost".parse().unwrap())
  } else if cfg!(windows) {
    "http://tauri.localhost".parse().unwrap()
  } else {
    "tauri://localhost".parse().unwrap()
  }
}

fn app_navigation_guard<R: Runtime>(app: &AppHandle<R>) -> impl Fn(&Url) -> bool + Send + 'static {
  let nav_handle = app.clone();
  let dev_nav = configured_dev_url(app);
  move |url| {
    if is_app_url_with_dev(url, dev_nav.as_ref()) || embeds::is_embed_url(url) {
      return true;
    }
    if app_links::is_task_web_link(url) {
      app_links::forward_task_link(&nav_handle, url);
    } else if is_external_url_with_dev(url, dev_nav.as_ref()) {
      let _ = nav_handle.opener().open_url(url.as_str(), None::<&str>);
    }
    false
  }
}

fn app_new_window_guard<R: Runtime>(app: &AppHandle<R>) -> impl Fn(Url, tauri::webview::NewWindowFeatures) -> NewWindowResponse<R> + Send + 'static {
  let popup_handle = app.clone();
  let dev_popup = configured_dev_url(app);
  move |url, _features| {
    if app_links::is_task_web_link(&url) {
      app_links::forward_task_link(&popup_handle, &url);
    } else if is_external_url_with_dev(&url, dev_popup.as_ref()) {
      let _ = popup_handle.opener().open_url(url.as_str(), None::<&str>);
    }
    NewWindowResponse::Deny
  }
}

fn app_download_handler<R: Runtime>(app: &AppHandle<R>) -> impl Fn(tauri::Webview<R>, DownloadEvent<'_>) -> bool + Send + Sync + 'static {
  let download_handle = app.clone();
  move |_webview, event| {
    match event {
      DownloadEvent::Requested { url, destination } => {
        if let Ok(dir) = download_handle.path().download_dir() {
          *destination = unique_download_path(dir, destination, &url);
        }
        downloads::remember(&download_handle, url.as_str(), destination);
      }
      DownloadEvent::Finished { url, path, success } => {
        downloads::finished(&download_handle, url.as_str(), path, success);
      }
      _ => {}
    }
    true
  }
}

fn left_the_app(label: &str, payload: &tauri::webview::PageLoadPayload<'_>, dev: Option<&Url>) -> bool {
  persona_llm::on_page_load(label, payload.event());
  let left = payload.event() == PageLoadEvent::Started && !is_app_url_with_dev(payload.url(), dev);
  if left {
    log::warn!("[nav] {label} left the app for {}; returning", payload.url().host_str().unwrap_or(""));
  }
  left
}

pub(crate) fn with_app_webview_handlers<'a, R: Runtime>(builder: WebviewWindowBuilder<'a, R, AppHandle<R>>, app: &AppHandle<R>) -> WebviewWindowBuilder<'a, R, AppHandle<R>> {
  let dev_load = configured_dev_url(app);
  let home = home_url(app);
  builder
    .on_navigation(app_navigation_guard(app))
    // Embed addresses are allowed for iframes, but the hook cannot tell frames apart. If the page itself
    // ever lands on one, bring the app back.
    .on_page_load(move |window, payload| {
      if window.label() == "main" && payload.event() == PageLoadEvent::Started {
        screens::resume_on_main_load(window.app_handle());
      }
      if left_the_app(window.label(), &payload, dev_load.as_ref()) {
        let _ = window.navigate(home.clone());
      }
    })
    .on_new_window(app_new_window_guard(app))
    .on_download(app_download_handler(app))
}

#[cfg(target_os = "macos")]
pub(crate) fn with_app_child_handlers<R: Runtime>(builder: tauri::WebviewBuilder<R>, app: &AppHandle<R>) -> tauri::WebviewBuilder<R> {
  let dev_load = configured_dev_url(app);
  let home = home_url(app);
  builder
    .on_navigation(app_navigation_guard(app))
    .on_page_load(move |webview, payload| {
      if left_the_app(webview.label(), &payload, dev_load.as_ref()) {
        let _ = webview.navigate(home.clone());
      }
    })
    .on_new_window(app_new_window_guard(app))
    .on_download(app_download_handler(app))
}

#[cfg(target_os = "macos")]
fn hide_traffic_lights(window: &WebviewWindow) {
  use objc2_app_kit::{NSWindow, NSWindowButton};
  let Ok(ns_window) = window.ns_window() else {
    return;
  };
  let ns_window = unsafe { &*(ns_window as *const NSWindow) };
  for kind in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
    if let Some(button) = ns_window.standardWindowButton(kind) {
      button.setHidden(true);
    }
  }
}

/// `TMGR mcp ...`: runs the stdio<->socket bridge and exits, called from `main()` before Tauri
/// initializes. A no-op for any other invocation.
pub fn maybe_run_mcp_bridge() {
  local_access::bridge::maybe_run_and_exit();
}

pub(crate) fn updater_enabled() -> bool {
  std::env::var_os("TMGR_DISABLE_UPDATER").is_none_or(|v| v.is_empty())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
  let builder = tauri::Builder::default();
  #[cfg(any(windows, target_os = "linux"))]
  let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| tray::show_main_keep_docked(app)));
  let builder = builder
    .plugin(tauri_plugin_window_state::Builder::default().with_state_flags(StateFlags::all() & !StateFlags::VISIBLE).build())
    .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
    .plugin(tauri_plugin_notification::init())
    .plugin(tauri_plugin_global_shortcut::Builder::new().build())
    .plugin(tauri_plugin_deep_link::init())
    .plugin(tauri_plugin_clipboard_manager::init())
    .manage(runner::remote_shell::RemoteShells::system())
    .manage(terminal_llm::SuggestGate::default())
    .manage(screens::ScreensState::default())
    .manage(screen_assist::ScreenAssistState::default())
    .manage(manager::tts::TtsState::default())
    .manage(manager::stt::SttState::default())
    .manage(recorder::RecorderState::default())
    .manage(system_voice::SystemVoiceState::default())
    .manage(manager::stt::llm_runtime::LlmRuntimeState::default())
    .manage(tray::TrayStore::default())
    .manage(tray::DndStore::default())
    .manage(tray::HotkeyStore::default())
    .manage(walk::WalkState::default())
    .manage(popover::PopoverStore::default())
    .manage(toast::ToastStore::default())
    .manage(quick_add::QuickAddStore::default())
    .manage(local_db::LocalDbs::default())
    .manage(local_backups::BackupErrors::default())
    .manage(local_move::Moving::default())
    .manage(downloads::PendingDownloads::default())
    .manage(plugin_windows::PluginWindows::default())
    .manage(skill_scan::PickedFolders::default())
    .manage(git_track::GitTrackStore::default())
    .manage(activity::ActivityStore::default())
    .manage(skill_scan::ScannedSkills::default())
    .register_uri_scheme_protocol(plugin_windows::SCHEME, |ctx, request| plugin_windows::handle(ctx.app_handle(), ctx.webview_label(), request))
    .register_uri_scheme_protocol(local_files::SCHEME, |ctx, request| local_files::handle(ctx.app_handle(), request))
    .invoke_handler(tauri::generate_handler![
      idle::idle_supported,
      usage::usage_scan,
      usage::usage_consent,
      usage::usage_consent_set,
      usage::usage_forget,
      usage::usage_overview,
      usage::usage_tasks,
      usage::usage_task,
      tray::tray_update,
      tray::dnd_update,
      tray::hotkeys_update,
      tray::hotkey_open,
      walk::walk_mode_indicator,
      walk::walk_mode_heartbeat,
      walk::walk_take_toggle,
      popover::popover_state,
      popover::popover_action,
      popover::popover_quick_add,
      popover::popover_resize,
      popover::popover_extras_update,
      toast::toast_push,
      toast::toast_action,
      toast::toast_dismiss,
      toast::toast_resize,
      toast::toast_expand,
      toast::toast_hover,
      toast::toast_state,
      native_i18n::native_locale_set,
      update_relaunch::mark_update_relaunch,
      update_relaunch::relaunch_after_update,
      task_windows::open_task_window,
      task_windows::focus_task_window,
      page_windows::open_page_window,
      page_windows::focus_page_window,
      quick_add::open_quick_add,
      quick_add::take_quick_add,
      quick_add::hide_quick_add,
      capture::capture_screenshot,
      capture::take_capture,
      capture::capture_selection,
      local_workspaces::local_workspaces_list,
      local_workspaces::local_workspace_create,
      local_workspaces::local_workspace_set_schema,
      local_db::local_db_select,
      local_db::local_db_execute,
      local_db::local_db_backup,
      local_db::local_db_batch,
      local_identity::local_identity_set,
      local_identity::local_identity_clear,
      local_profile::local_profile_get,
      local_profile::local_profile_create,
      local_profile::local_profile_update,
      local_profile::local_profile_link,
      local_profile::local_profile_unlink,
      local_backups::local_backup_now,
      local_backups::local_backup_list,
      local_backups::local_backup_status,
      local_backups::local_backup_reveal,
      local_files::local_file_write,
      local_move::local_move_freeze,
      local_move::local_move_unfreeze,
      local_move::local_source_revision,
      local_move::local_move_snapshot,
      local_move::local_move_build_bundle,
      local_move::local_move_put,
      local_move::local_move_archive,
      local_move::local_workspace_remove,
      local_demo::local_workspace_create_demo,
      local_demo::local_workspace_delete_demo,
      local_move::local_move_export_file,
      local_move::local_move_pick_export_target,
      local_move::local_move_accept_lost,
      local_move::local_move_clear_decision,
      local_move::local_move_add_refused,
      downloads::reveal_download,
      plugin_dev::plugins_dev_list,
      plugin_dev::plugins_dev_fingerprints,
      plugin_dev::plugins_dev_reveal,
      plugin_dev::plugins_safe_mode,
      plugin_dev::plugins_set_safe_mode,
      plugin_net::plugin_fetch,
      plugin_images::plugin_image_fetch,
      plugin_notify::plugin_notify,
      plugin_open_link::plugin_open_tg_link,
      plugin_catalog::plugin_catalog,
      plugin_catalog::plugin_catalog_refresh,
      plugin_market::plugin_github_release,
      plugin_market::plugin_install,
      plugin_market::plugins_installed_list,
      plugin_market::plugin_uninstall,
      plugin_files::plugin_pick_file,
      skill_scan::skills_scan,
      skill_scan::skills_pick_folder,
      git_track::git_track_update,
      git_track::git_track_pick_folder,
      activity::activity_supported,
      activity::activity_apps,
      activity::activity_update,
      activity::activity_suggestions,
      activity::activity_consume,
      activity::activity_forget,
      skill_scan::skills_read_files,
      skill_library::skill_library_read,
      skill_library::skill_library_write,
      skill_library::skill_library_export,
      skill_library::skill_library_import_pick,
      skill_library::skill_library_migrate_local,
      plugin_windows::plugin_page_put,
      plugin_windows::plugin_window_open,
      plugin_windows::plugin_window_call,
      plugin_windows::plugin_window_reply,
      plugin_windows::plugin_windows_close,
      local_export::local_export_write,
      local_export::local_reveal,
      persona_cache::persona_cache_put,
      persona_cache::persona_cache_get,
      persona_cache::persona_cache_clear_for_user,
      persona_cache::persona_cache_migrate_local,
      persona_llm::llm_config_set,
      persona_llm::llm_config_get,
      persona_llm::llm_chat,
      persona_llm::llm_cancel,
      persona_llm::oneshot::llm_detect,
      persona_llm::oneshot::llm_lan_confirm,
      persona_llm::oneshot::llm_models,
      persona_llm::oneshot::llm_test,
      persona_llm::oneshot::llm_complete,
      persona_llm::persona_llm_clear_for_user,
      persona_llm::persona_llm_migrate_local,
      agent_connect::agents_detect,
      agent_connect::agent_connect_run,
      local_access::local_token_issue,
      local_access::local_token_list,
      local_access::local_token_revoke,
      local_access::local_token_revoke_all,
      local_access::local_token_copy,
      local_access::local_access_status,
      local_access::local_access_set_enabled,
      local_access::local_access_ready,
      local_access::local_access_reply,
      local_access::local_access_event,
      runner::commands::runner_enabled,
      runner::commands::runner_allowed_list,
      runner::commands::runner_set_enabled,
      runner::commands::runner_status,
      runner::commands::runner_profiles,
      runner::commands::runner_sessions,
      runner::commands::runner_start_run,
      runner::commands::runner_project_folder,
      runner::commands::runner_pick_folder,
      runner::commands::runner_halt,
      runner::commands::runner_switch_agent,
      runner::commands::runner_auto_switch,
      runner::commands::runner_set_auto_switch,
      runner::commands::runner_autopilot_status,
      runner::commands::runner_autopilot_control,
      runner::commands::runner_open_terminal,
      runner::commands::runner_watch,
      runner::commands::runner_unwatch,
      runner::commands::runner_term_attach,
      runner::commands::runner_term_ack,
      runner::commands::runner_term_input,
      runner::commands::runner_term_resize,
      runner::commands::runner_term_scroll,
      runner::commands::runner_term_detach,
      runner::commands::runner_term_open_link,
      runner::commands::manager_pty_attach,
      runner::commands::manager_pty_ack,
      runner::commands::manager_pty_input,
      runner::commands::manager_pty_resize,
      runner::commands::manager_pty_scroll,
      runner::commands::manager_pty_detach,
      terminal::terminal_show,
      screens::screen_show,
      screens::screens_layout,
      screens::screens_suspend,
      screens::screens_set_background,
      screens::screens_trace,
      terminal::terminal_set_title,
      screens::screens_active,
      screens::screen_pop_out,
      screens::screen_dock_back,
      screens::screens_popped,
      screens::decisions_tabs_state,
      screens::decisions_tab_select,
      screen_header::outbox_header_state,
      screen_header::outbox_header_action,
      screen_header::terminal_header_state,
      screen_header::terminal_header_action,
      terminal::shell_machines,
      terminal::shell_caps,
      terminal::shell_list,
      terminal::shell_create,
      terminal::shell_attach,
      terminal::shell_input,
      terminal::shell_resize,
      terminal::shell_scroll,
      terminal::shell_ack,
      terminal::shell_detach,
      terminal::shell_kill,
      terminal::shell_open_link,
      terminal_llm::terminal_llm_suggest,
      terminal_llm::terminal_ai_generate,
      #[cfg(unix)]
      decisions::decisions_open_count,
      #[cfg(unix)]
      decisions::decisions_list,
      #[cfg(unix)]
      decisions::decisions_get,
      #[cfg(unix)]
      decisions::decisions_open_for_session,
      #[cfg(unix)]
      decisions::decisions_focus_card,
      #[cfg(unix)]
      decisions::decisions_answer,
      #[cfg(unix)]
      decisions::decisions_message,
      #[cfg(unix)]
      decisions::decisions_dismiss_all,
      #[cfg(unix)]
      decisions::decisions_move_card,
      #[cfg(unix)]
      decisions::decisions_diff,
      #[cfg(unix)]
      decisions::decisions_open_link,
      #[cfg(unix)]
      decisions::decisions_pending_task_comments,
      #[cfg(unix)]
      decisions::decisions_pending_actions,
      #[cfg(unix)]
      decisions::decisions_claim_action,
      #[cfg(unix)]
      decisions::decisions_finish_action,
      #[cfg(unix)]
      decisions::decisions_mark_task_comment,
      #[cfg(unix)]
      decisions::decisions_skip_task_comment,
      #[cfg(unix)]
      decisions::phone::phones_begin_pairing,
      #[cfg(unix)]
      decisions::phone::phones_open_window,
      #[cfg(unix)]
      decisions::phone::phones_list,
      #[cfg(unix)]
      decisions::phone::phones_pairing,
      #[cfg(unix)]
      decisions::phone::phones_confirm,
      #[cfg(unix)]
      decisions::phone::phones_cancel,
      #[cfg(unix)]
      decisions::phone::phones_revoke,
      #[cfg(unix)]
      outbox::outbox_list,
      #[cfg(unix)]
      outbox::outbox_pending_count,
      #[cfg(unix)]
      outbox::outbox_create,
      #[cfg(unix)]
      outbox::outbox_update_draft,
      #[cfg(unix)]
      outbox::outbox_mark_done,
      #[cfg(unix)]
      outbox::outbox_snooze,
      #[cfg(unix)]
      outbox::outbox_restore,
      #[cfg(unix)]
      outbox::outbox_delete,
      #[cfg(unix)]
      outbox::outbox_open_link,
      manager::manager_rooms,
      manager::audit::manager_audit,
      manager::manager_open_chat_window,
      manager::manager_popout_rooms,
      manager::manager_focus_room,
      manager::manager_take_focus_room,
      manager::manager_stage_draft,
      manager::manager_take_staged_draft,
      manager::manager_activity_snapshot,
      manager::manager_history,
      manager::manager_send,
      manager::manager_put_blob,
      manager::manager_get_blob,
      manager::manager_search,
      manager::manager_commands,
      manager::manager_queued,
      manager::manager_queued_why,
      manager::manager_cancel,
      manager::manager_submit_draft,
      manager::manager_clear_draft,
      manager::manager_dismiss_question,
      manager::manager_dismiss_all_questions,
      manager::manager_resolve_dialog,
      manager::manager_allow_capture,
      manager::manager_artifact_list,
      manager::manager_artifact_read,
      manager::manager_artifact_write,
      manager::manager_artifact_versions,
      manager::manager_artifact_rollback,
      manager::files::manager_session_list_files,
      manager::files::manager_session_read_file,
      manager::files::manager_session_write_file,
      manager::manager_folder_projects,
      manager::manager_folder_browse,
      manager::manager_folder_worktrees,
      manager::manager_folder_pin,
      manager::manager_folder_unpin,
      manager::manager_folder_mkdir,
      manager::manager_folder_create_worktree,
      manager::manager_mention_inject,
      manager::manager_agent_models,
      manager::manager_switch_agent,
      manager::alarms::manager_alarms_list,
      manager::alarms::manager_alarms_delete,
      manager::alarms::manager_alarms_clear,
      manager::tts::tts_status,
      manager::tts::tts_install,
      manager::tts::tts_cancel_install,
      manager::tts::tts_remove,
      manager::tts::tts_check,
      manager::tts::tts_synthesize,
      manager::tts::tts_stop,
      manager::tts::external::tts_settings_get,
      manager::tts::external::tts_settings_set,
      manager::tts::external::tts_external_synthesize,
      manager::tts::external::tts_external_test,
      manager::tts::external::tts_external_health,
      manager::stt::manager_stt_models,
      manager::stt::manager_stt_install,
      manager::stt::manager_stt_cancel_install,
      manager::stt::manager_stt_remove,
      manager::stt::manager_stt_denoiser_status,
      manager::stt::manager_stt_denoiser_install,
      manager::stt::manager_stt_denoiser_cancel_install,
      manager::stt::manager_stt_denoiser_remove,
      manager::stt::manager_stt_settings_get,
      manager::stt::manager_stt_settings_set,
      manager::stt::manager_stt_llm_chat,
      manager::stt::manager_stt_transcribe,
      manager::voice_call::manager_voice_call_auth_token,
      manager::voice_call::manager_voice_call_connect,
      manager::voice_call::manager_voice_call_send,
      manager::voice_call::manager_voice_call_close,
      screen_assist::screen_assist_set_mode,
      screen_assist::screen_assist_capture_frame,
      screen_assist::screen_assist_highlight,
      screen_assist::screen_assist_execute_action,
      screen_assist::screen_assist_cancel,
      screen_assist::screen_assist_kill,
      screen_assist::screen_assist_try_local_command,
      recorder::recorder_status,
      recorder::recorder_start,
      recorder::recorder_stop,
      recorder::recorder_list,
      recorder::recorder_get,
      recorder::recorder_transcribe,
      recorder::recorder_set_muted,
      recorder::recorder_note_add,
      recorder::recorder_notes_list,
      recorder::recorder_live_captions,
      recorder::recorder_set_live_captions,
      recorder::recorder_export,
      recorder::playback::recorder_prepare_audio,
      recorder::playback::recorder_reveal_folder,
      recorder::recorder_cancel,
      recorder::recorder_delete,
      recorder::recorder_selftest,
      recorder::process::recorder_llm_status,
      recorder::process::recorder_process,
      recorder::process::recorder_process_cancel,
      #[cfg(unix)]
      decisions::recorder_send_decision,
      manager::recorder_manager_rooms,
      manager::recorder_manager_send,
      recorder::call_detect::recorder_call_detect_get,
      recorder::call_detect::recorder_call_detect_set,
      recorder::call_detect::recorder_call_detect_dismiss,
      recorder_overlay::recorder_set_consent,
      recorder_overlay::recorder_hotkey_get,
      recorder_overlay::recorder_hotkey_set,
      recorder_overlay::recorder_overlay_stop,
      recorder_overlay::recorder_overlay_hide,
      recorder_overlay::recorder_overlay_resize,
      recorder_overlay::recorder_overlay_set_expanded,
      recorder_overlay::recorder_overlay_list_sessions,
      recorder_overlay::recorder_overlay_send_to_chat,
      recorder_overlay::recorder_overlay_focus_note,
      recorder_overlay::recorder_overlay_open,
      system_voice::system_voice_apply,
      system_voice::system_voice_status,
      system_voice::system_voice_request_permission,
      system_voice::system_voice_input_devices,
      system_voice::system_voice_stats,
      system_voice::system_voice_history_clear,
      system_voice::system_voice_set_in_app_voice_active,
      system_voice::system_voice_retry_last,
      system_voice::system_voice_action_result,
      manager::stt::llm_runtime::manager_llm_catalog,
      manager::stt::llm_runtime::manager_llm_download,
      manager::stt::llm_runtime::manager_llm_cancel_download,
      manager::stt::llm_runtime::manager_llm_remove,
      manager::stt::llm_runtime::manager_llm_status,
      manager::stt::llm_runtime::manager_llm_start,
      manager::stt::llm_runtime::manager_llm_stop,
      manager::manager_stop,
      manager::manager_remove,
      manager::manager_rename,
      manager::manager_interrupt,
      manager::manager_lifecycle,
      manager::manager_available_agents,
      manager::manager_start,
      manager::manager_spawn_profiles,
      manager::manager_spawn_session,
      manager::spawn_pairing::manager_spawn_targets,
      manager::spawn_pairing::manager_machine_show,
      manager::spawn_pairing::manager_machine_add,
      manager::manager_spawn_card,
      manager::manager_spawn_decide,
      manager::manager_spawn_sign,
      manager::manager_trust_state,
      manager::manager_permit_answer,
      manager::manager_permit_refresh,
      manager::manager_poll_answer,
      manager::manager_presence_status,
      manager::manager_presence_setup,
      manager::manager_presence_publish,
      manager::manager_presence_lock,
      manager::secret_drop::manager_secret_create,
      manager::secret_drop::manager_secret_drop_status,
      manager::secret_drop::manager_secret_drop_reveal,
      manager::secret_drop::manager_secret_drop_reauth,
      manager::secret_drop::manager_secret_drop_retry_save,
      manager::manager_join_decide,
      manager::manager_revoke_decide,
      manager::manager_revoke,
      manager::manager_confirm_device_kind,
      manager::manager_reset_identity,
      manager::manager_open_join_code,
      manager::manager_close_join_code,
      manager::manager_join_with_code,
      manager::manager_pair_local_runner,
      manager::manager_machines,
      manager::manager_session_subagents,
      manager::manager_connect_followers,
      manager::manager_followers,
      manager::manager_remote_policy,
      manager::manager_remote_policy_set,
      manager::manager_permit_policy,
      manager::manager_permit_policy_set,
      manager::manager_open_external_url,
      manager::manager_open_app_link,
      manager::open_in_app::manager_open_apps,
      manager::open_in_app::manager_open_url_in,
      manager::open_in_app::manager_open_path,
      manager::manager_set_relay_auth,
      manager::manager_clear_relay_auth,
      cli_install::cli_install_status,
      cli_install::cli_install
    ])
    .on_window_event(|window, event| {
      runner::commands::on_window_event(window, event);
      terminal::on_window_event(window, event);
      persona_llm::on_window_event(window.label(), event);
      #[cfg(unix)]
      if window.label() == decisions::LABEL {
        match event {
          WindowEvent::CloseRequested { .. } => {
            log::info!("[decisions] window close requested")
          }
          WindowEvent::Destroyed => log::info!("[decisions] window destroyed"),
          _ => {}
        }
      }
      if window.label() == "main" && matches!(event, WindowEvent::Resized(_)) {
        screens::relayout(window.app_handle());
      }
      if window.label() == manager::LABEL && matches!(event, WindowEvent::Destroyed) {
        walk::on_manager_destroyed(window.app_handle());
      }
      screens::on_window_event(window, event);
      if window.label() == popover::LABEL {
        popover::on_window_event(window.app_handle(), event);
      }
      if let WindowEvent::Focused(false) = event {
        if window.label() == quick_add::LABEL {
          let _ = window.hide();
        }
      }
      if let WindowEvent::CloseRequested { api, .. } = event {
        if window.label() == "main" {
          api.prevent_close();
          let _ = window.hide();
          log::info!("[window] hidden on close");
        }
      }
    })
    .plugin(tauri_plugin_opener::init())
    .plugin(tauri_plugin_dialog::init())
    .plugin(tauri_plugin_process::init());
  let builder = if updater_enabled() { builder.plugin(tauri_plugin_updater::Builder::new().build()) } else { builder };
  #[cfg(target_os = "macos")]
  let builder = builder.menu(app_menu::build).on_menu_event(|app, event| app_menu::on_menu_event(app, event.id().as_ref()));
  builder
    .setup(|app| {
      app.handle().plugin(tauri_plugin_log::Builder::default().level(log::LevelFilter::Info).build())?;

      #[cfg(feature = "isolation-selftest")]
      if let Some(report) = plugin_selftest::requested() {
        plugin_selftest::start(app.handle(), report)?;
        return Ok(());
      }

      let config = app.config().app.windows.iter().find(|w| w.label == "main").expect("main window config").clone();
      let window = with_app_webview_handlers(WebviewWindowBuilder::from_config(app.handle(), &config)?, app.handle()).build()?;

      #[cfg(target_os = "macos")]
      hide_traffic_lights(&window);
      let marker_age = update_relaunch::consume_marker(app.handle());
      if !update_relaunch::start_visible(std::env::args().any(|arg| arg == "--hidden"), marker_age) {
        log::info!("[window] started hidden (launch at login)");
      } else if update_relaunch::is_fresh(marker_age) {
        log::info!("[window] shown after update");
        tray::show_main_keep_docked(app.handle());
      } else {
        window.show()?;
      }

      #[cfg(any(windows, target_os = "linux"))]
      {
        use tauri_plugin_deep_link::DeepLinkExt;
        if let Err(error) = app.deep_link().register_all() {
          log::error!("[deep-link] registration failed: {error}");
        }
      }

      if let Err(error) = tray::setup(app.handle()) {
        log::error!("[tray] unavailable: {error}");
      }
      #[cfg(any(target_os = "macos", windows))]
      if let Err(error) = popover::setup(app.handle()) {
        log::error!("[popover] unavailable: {error}");
      }
      #[cfg(any(target_os = "macos", windows))]
      if let Err(error) = toast::setup(app.handle()) {
        log::error!("[toast] unavailable: {error}");
      }
      if let Err(error) = recorder_overlay::setup(app.handle()) {
        log::error!("[recorder-overlay] unavailable: {error}");
      }
      idle::start(app.handle());
      walk::start(app.handle());
      git_track::start(app.handle());
      activity::start(app.handle());
      local_backups::start(app.handle());
      plugin_tick::start(app.handle());
      local_watch::start(app.handle());
      runner::commands::setup(app.handle());
      cli_install::startup(app.handle());
      plugin_dev::init_safe_mode(app.handle());
      if let Err(error) = local_access::setup(app.handle()) {
        log::error!("[local-access] failed to start: {error}");
      }
      #[cfg(unix)]
      if let Err(error) = decisions::setup(app.handle()) {
        log::error!("[decisions] failed to start: {error}");
      }
      #[cfg(unix)]
      if let Err(error) = outbox::setup(app.handle()) {
        log::error!("[outbox] failed to start: {error}");
      }
      #[cfg(unix)]
      if let Err(error) = manager::stt::ipc::setup(app.handle()) {
        log::error!("[stt-ipc] failed to start: {error}");
      }
      screens::restore_popped(app.handle());
      manager::setup(app.handle());
      if let Ok(dir) = app.path().app_data_dir() {
        recorder::recover(&dir);
      }
      manager::stt::llm_runtime::setup(app.handle());
      system_voice::setup(app.handle());
      Ok(())
    })
    .build(tauri::generate_context!())
    .expect("error while building tauri application")
    .run(|app, event| {
      if matches!(event, RunEvent::ExitRequested { .. } | RunEvent::Exit) {
        screens::mark_exiting(app);
      }
      if let RunEvent::Exit = &event {
        if let Some(remote) = app.try_state::<runner::remote_shell::RemoteShells>() {
          remote.shutdown();
        }
        manager::stt::llm_runtime::stop_on_exit(app);
      }
      #[cfg(target_os = "macos")]
      if let RunEvent::Reopen { .. } = event {
        tray::show_main_keep_docked(app);
      }
      #[cfg(target_os = "macos")]
      if let RunEvent::Exit = event {
        update_relaunch::open_pending_bundle(app);
      }
    });
}

#[cfg(test)]
mod tests {
  use super::{is_app_url_with_dev, is_external_url_with_dev};
  use tauri::Url;

  #[test]
  fn arbitrary_localhost_ports_are_external_not_app_urls() {
    let dev = Url::parse("http://localhost:5173").unwrap();
    let local_dev = Url::parse("http://localhost:3000/dashboard").unwrap();
    assert!(!is_app_url_with_dev(&local_dev, None));
    assert!(!is_app_url_with_dev(&local_dev, Some(&dev)));
    assert!(is_external_url_with_dev(&local_dev, None));
    assert!(is_external_url_with_dev(&local_dev, Some(&dev)));

    let app_dev = Url::parse("http://localhost:5173/manager.html").unwrap();
    assert!(is_app_url_with_dev(&app_dev, Some(&dev)));
    assert!(!is_app_url_with_dev(&app_dev, None));
    assert!(is_external_url_with_dev(&app_dev, None));

    for app_url in ["tauri://localhost/index.html", "http://tauri.localhost/", "https://tauri.localhost/manager.html", "about:blank", "blob:https://tauri.localhost/1"] {
      assert!(is_app_url_with_dev(&Url::parse(app_url).unwrap(), None), "{app_url}");
    }
    for non_app in ["http://tauri.localhost:9999/", "http://user@tauri.localhost/", "https://localhost:5173/", "http://localhost/"] {
      let parsed = Url::parse(non_app).unwrap();
      assert!(!is_app_url_with_dev(&parsed, Some(&dev)), "{non_app}");
      assert!(is_external_url_with_dev(&parsed, Some(&dev)), "{non_app}");
    }
    for not_external in ["javascript:alert(1)", "file:///etc/passwd", "data:text/html,hi", "tmgr://task/1"] {
      assert!(!is_external_url_with_dev(&Url::parse(not_external).unwrap(), None), "{not_external}");
    }
  }
}
