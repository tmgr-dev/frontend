use serde::Serialize;

#[cfg(target_os = "macos")]
pub const LABEL: &str = "system-voice-pill";
#[cfg(target_os = "macos")]
pub const PILL_EVENT: &str = "system-voice://pill";
#[cfg(target_os = "macos")]
pub const LEVEL_EVENT: &str = "system-voice://level";

#[cfg(target_os = "macos")]
const PILL_WIDTH: f64 = 276.0;
#[cfg(target_os = "macos")]
const PILL_HEIGHT: f64 = 64.0;
const MARGIN_BOTTOM: i32 = 48;
#[cfg(target_os = "macos")]
const DONE_HIDE_MS: u64 = 700;
#[cfg(target_os = "macos")]
const DONE_ACTION_HIDE_MS: u64 = 1_600;
#[cfg(target_os = "macos")]
const ERROR_HIDE_MS: u64 = 1_200;

pub type Rect = (i32, i32, i32, i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillPhase {
  Hidden,
  Listening,
  Transcribing,
  Done,
  Error,
}

impl PillPhase {
  pub fn code(self) -> &'static str {
    match self {
      PillPhase::Hidden => "hidden",
      PillPhase::Listening => "listening",
      PillPhase::Transcribing => "transcribing",
      PillPhase::Done => "done",
      PillPhase::Error => "error",
    }
  }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PillPayload {
  pub phase: &'static str,
  pub locale: &'static str,
  pub message: Option<String>,
}

pub fn pill_position(area: Rect, size: (i32, i32)) -> (i32, i32) {
  let fit = |value: i32, start: i32, extent: i32, len: i32| value.min(start + extent - len).max(start);
  let x = fit(area.0 + (area.2 - size.0) / 2, area.0, area.2, size.0);
  let y = fit(area.1 + area.3 - size.1 - MARGIN_BOTTOM, area.1, area.3, size.1);
  (x, y)
}

#[cfg(target_os = "macos")]
mod macos {
  use std::sync::atomic::{AtomicU64, Ordering};
  use std::time::Duration;

  use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};
  use tauri::utils::config::BackgroundThrottlingPolicy;
  use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

  use super::{
    pill_position, PillPayload, PillPhase, Rect, DONE_ACTION_HIDE_MS, DONE_HIDE_MS, ERROR_HIDE_MS, LABEL, LEVEL_EVENT, PILL_EVENT,
    PILL_HEIGHT, PILL_WIDTH,
  };

  const FLOATING_WINDOW_LEVEL: isize = 25;

  #[derive(Default)]
  pub struct PillState {
    generation: AtomicU64,
  }

  fn configure_non_activating_window<R: Runtime>(window: &WebviewWindow<R>) {
    let _ = window.set_ignore_cursor_events(true);
    let Ok(raw) = window.ns_window() else { return };
    let ns_window = unsafe { &*(raw as *const NSWindow) };
    ns_window.setCollectionBehavior(
      NSWindowCollectionBehavior::CanJoinAllSpaces
        | NSWindowCollectionBehavior::Stationary
        | NSWindowCollectionBehavior::FullScreenAuxiliary
        | NSWindowCollectionBehavior::IgnoresCycle,
    );
    ns_window.setLevel(FLOATING_WINDOW_LEVEL);
  }

  fn primary_area<R: Runtime>(app: &AppHandle<R>) -> Option<Rect> {
    let monitor = app
      .primary_monitor()
      .ok()
      .flatten()
      .or_else(|| app.available_monitors().ok()?.into_iter().next())?;
    let work = monitor.work_area();
    Some((work.position.x, work.position.y, work.size.width as i32, work.size.height as i32))
  }

  fn place<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>) {
    let Some(area) = primary_area(app) else { return };
    let size = window
      .outer_size()
      .map(|s| (s.width as i32, s.height as i32))
      .unwrap_or((PILL_WIDTH as i32, PILL_HEIGHT as i32));
    let (x, y) = pill_position(area, size);
    let _ = window.set_position(PhysicalPosition::new(x, y));
  }

  fn show_non_activating<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
      let Some(window) = handle.get_webview_window(LABEL) else { return };
      place(&handle, &window);
      let _ = window.show();
      if let Ok(raw) = window.ns_window() {
        let ns_window = unsafe { &*(raw as *const NSWindow) };
        ns_window.orderFrontRegardless();
      }
    });
  }

  fn hide_window<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
      if let Some(window) = handle.get_webview_window(LABEL) {
        let _ = window.hide();
      }
    });
  }

  pub fn setup<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    app.manage(PillState::default());
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("system-voice-pill.html".into()))
      .title("TMGR")
      .inner_size(PILL_WIDTH, PILL_HEIGHT)
      .resizable(false)
      .decorations(false)
      .transparent(true)
      .shadow(false)
      .always_on_top(true)
      .skip_taskbar(true)
      .visible(false)
      .focused(false)
      .focusable(false)
      .visible_on_all_workspaces(true)
      .background_throttling(BackgroundThrottlingPolicy::Disabled)
      .on_navigation(crate::is_app_url_filter(app))
      .build()?;
    configure_non_activating_window(&window);
    Ok(())
  }

  pub fn show_phase<R: Runtime>(app: &AppHandle<R>, phase: PillPhase, message: Option<String>) {
    let generation = app
      .try_state::<PillState>()
      .map(|s| s.generation.fetch_add(1, Ordering::SeqCst) + 1)
      .unwrap_or(0);
    let has_message = message.as_deref().is_some_and(|m| !m.trim().is_empty());
    let payload = PillPayload {
      phase: phase.code(),
      locale: crate::native_i18n::current().tag(),
      message,
    };
    let _ = app.emit_to(LABEL, PILL_EVENT, &payload);
    match phase {
      PillPhase::Hidden => hide_window(app),
      PillPhase::Listening | PillPhase::Transcribing => show_non_activating(app),
      PillPhase::Done | PillPhase::Error => {
        show_non_activating(app);
        let delay = if phase == PillPhase::Done {
          if has_message {
            DONE_ACTION_HIDE_MS
          } else {
            DONE_HIDE_MS
          }
        } else {
          ERROR_HIDE_MS
        };
        let handle = app.clone();
        std::thread::spawn(move || {
          std::thread::sleep(Duration::from_millis(delay));
          let still_current = handle
            .try_state::<PillState>()
            .is_some_and(|s| s.generation.load(Ordering::SeqCst) == generation);
          if still_current {
            let hidden = PillPayload {
              phase: PillPhase::Hidden.code(),
              locale: crate::native_i18n::current().tag(),
              message: None,
            };
            let _ = handle.emit_to(LABEL, PILL_EVENT, &hidden);
            hide_window(&handle);
          }
        });
      }
    }
  }

  pub fn emit_level<R: Runtime>(app: &AppHandle<R>, level: f32) {
    let _ = app.emit_to(LABEL, LEVEL_EVENT, level.clamp(0.0, 1.0));
  }
}

#[cfg(not(target_os = "macos"))]
mod stub {
  use tauri::{AppHandle, Runtime};

  use super::PillPhase;

  pub fn setup<R: Runtime>(_app: &AppHandle<R>) -> tauri::Result<()> {
    Ok(())
  }

  pub fn show_phase<R: Runtime>(_app: &AppHandle<R>, _phase: PillPhase, _message: Option<String>) {}

  pub fn emit_level<R: Runtime>(_app: &AppHandle<R>, _level: f32) {}
}

#[cfg(target_os = "macos")]
pub use macos::{emit_level, setup, show_phase};
#[cfg(not(target_os = "macos"))]
pub use stub::{emit_level, setup, show_phase};

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn pill_anchors_at_bottom_center_of_work_area() {
    let area: Rect = (0, 25, 1920, 1055);
    assert_eq!(pill_position(area, (276, 64)), (822, 968));
  }

  #[test]
  fn pill_clamps_within_small_work_area() {
    let tiny: Rect = (100, 50, 200, 80);
    assert_eq!(pill_position(tiny, (276, 64)), (100, 50));
  }

  #[test]
  fn phase_codes_match_frontend_contract() {
    assert_eq!(PillPhase::Hidden.code(), "hidden");
    assert_eq!(PillPhase::Listening.code(), "listening");
    assert_eq!(PillPhase::Transcribing.code(), "transcribing");
    assert_eq!(PillPhase::Done.code(), "done");
    assert_eq!(PillPhase::Error.code(), "error");
  }
}
