use std::sync::{Arc, Mutex};

use super::policy::{AppExclusionPolicy, AxElement, CaptureMetadata, RevisionGuard};
use super::{ActionResult, CapturedFrame, ScreenActionRequest};

pub fn capture_frontmost_frame(
    _policy: &AppExclusionPolicy,
    _capture_rev: u64,
) -> Result<(CapturedFrame, CaptureMetadata), String> {
    Err("screen_assist_unsupported_platform".to_owned())
}

#[allow(clippy::too_many_arguments)]
pub fn execute_action(
    req: &ScreenActionRequest,
    guard: &RevisionGuard,
    _policy: &AppExclusionPolicy,
    _elements: &[AxElement],
    _prev_luma: &[u8],
    _last_capture: Option<CaptureMetadata>,
    action_lock: &Mutex<()>,
    _bump_revision_on_success: bool,
) -> ActionResult {
    let _serialized = action_lock.lock().unwrap_or_else(|e| e.into_inner());
    let revision = match guard.validate_action(req.revision) {
        Ok(rev) => rev,
        Err(err) => {
            return ActionResult {
                ok: false,
                screen_changed: false,
                error: Some(err),
                revision: guard.current_revision(),
            };
        }
    };
    ActionResult {
        ok: false,
        screen_changed: false,
        error: Some("screen_assist_unsupported_platform".to_owned()),
        revision,
    }
}

pub fn spawn_escape_kill_monitor(
    _guard: Arc<RevisionGuard>,
    _on_kill: Arc<dyn Fn(u64) + Send + Sync>,
) {
}

pub fn configure_overlay_window<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) {
    let _ = window.set_content_protected(true);
    let _ = window.set_ignore_cursor_events(true);
}
