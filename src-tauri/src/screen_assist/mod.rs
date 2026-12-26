#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

pub mod policy;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;

#[cfg(not(target_os = "macos"))]
mod stub;
#[cfg(not(target_os = "macos"))]
use stub as platform;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Runtime, WebviewUrl,
    WebviewWindowBuilder,
};

use policy::{
    resolve_ax_element, scale_image_point_to_display, try_local_fast_path, AppExclusionPolicy,
    AxElement, CaptureMetadata, LocalFastAction, RevisionGuard, ScreenShareMode,
};

pub const OVERLAY_LABEL: &str = "screen-assist-overlay";
pub const KILLED_EVENT: &str = "screen-assist:killed";
const HIGHLIGHT_TTL_MS: u64 = 4_500;
const OVERLAY_PAD: f64 = 24.0;
const OVERLAY_LABEL_SPACE: f64 = 36.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapturedFrame {
    pub data_b64: String,
    pub width: u32,
    pub height: u32,
    pub app_name: String,
    pub window_title: String,
    pub luma_thumb: Vec<u8>,
    pub ax_elements: Vec<AxElement>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenActionRequest {
    pub action: String,
    #[serde(default)]
    pub element_id: Option<String>,
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub modifiers: Option<Vec<String>>,
    #[serde(default)]
    pub dx: Option<i32>,
    #[serde(default)]
    pub dy: Option<i32>,
    #[serde(default)]
    pub app_name: Option<String>,
    #[serde(default)]
    pub revision: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionResult {
    pub ok: bool,
    pub screen_changed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenAssistStatus {
    pub mode: ScreenShareMode,
    pub revision: u64,
    pub killed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HighlightResult {
    pub ok: bool,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalCommandOutcome {
    pub matched: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<LocalFastAction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<ActionResult>,
}

#[derive(Debug, Clone, Serialize)]
struct KilledPayload {
    revision: u64,
}

pub struct ScreenAssistState {
    pub guard: Arc<RevisionGuard>,
    pub policy: Arc<RwLock<AppExclusionPolicy>>,
    pub last_elements: Arc<RwLock<Vec<AxElement>>>,
    pub last_luma: Arc<RwLock<Vec<u8>>>,
    pub last_capture: Arc<RwLock<Option<CaptureMetadata>>>,
    action_lock: Arc<Mutex<()>>,
    overlay_gen: Arc<AtomicU64>,
    kill_monitor_started: AtomicBool,
}

impl Default for ScreenAssistState {
    fn default() -> Self {
        Self {
            guard: Arc::new(RevisionGuard::new()),
            policy: Arc::new(RwLock::new(AppExclusionPolicy::default())),
            last_elements: Arc::new(RwLock::new(Vec::new())),
            last_luma: Arc::new(RwLock::new(Vec::new())),
            last_capture: Arc::new(RwLock::new(None)),
            action_lock: Arc::new(Mutex::new(())),
            overlay_gen: Arc::new(AtomicU64::new(0)),
            kill_monitor_started: AtomicBool::new(false),
        }
    }
}

impl ScreenAssistState {
    fn status(&self) -> ScreenAssistStatus {
        let (mode, revision, killed) = self.guard.snapshot();
        ScreenAssistStatus {
            mode,
            revision,
            killed,
        }
    }

    fn clear_cached_capture(&self) {
        self.last_elements
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.last_luma
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        *self.last_capture.write().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn set_mode_and_reset(&self, mode: ScreenShareMode) -> ScreenAssistStatus {
        let prev = self.guard.mode();
        self.guard.set_mode(mode);
        if prev != mode {
            self.clear_cached_capture();
        }
        self.status()
    }

    fn ensure_kill_monitor<R: Runtime>(&self, app: &AppHandle<R>) {
        if self
            .kill_monitor_started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let handle = app.clone();
        let guard = self.guard.clone();
        platform::spawn_escape_kill_monitor(
            guard,
            Arc::new(move |revision| {
                hide_overlay(&handle);
                let _ = handle.emit(KILLED_EVENT, KilledPayload { revision });
            }),
        );
    }
}

fn state_of<R: Runtime>(app: &AppHandle<R>) -> Result<&ScreenAssistState, String> {
    app.try_state::<ScreenAssistState>()
        .map(|s| s.inner())
        .ok_or_else(|| "screen assist state is not initialized".to_owned())
}

fn hide_overlay<R: Runtime>(app: &AppHandle<R>) {
    if let Some(state) = app.try_state::<ScreenAssistState>() {
        state.overlay_gen.fetch_add(1, Ordering::SeqCst);
    }
    if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
        let _ = win.hide();
    }
}

fn ensure_overlay_window<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<tauri::WebviewWindow<R>, String> {
    if let Some(existing) = app.get_webview_window(OVERLAY_LABEL) {
        platform::configure_overlay_window(&existing);
        return Ok(existing);
    }
    let url = WebviewUrl::External("about:blank".parse().map_err(|e| format!("{e}"))?);
    let builder = WebviewWindowBuilder::new(app, OVERLAY_LABEL, url)
        .title("")
        .inner_size(200.0, 120.0)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .focused(false)
        .focusable(false);
    #[cfg(target_os = "macos")]
    let builder = builder.visible_on_all_workspaces(true);
    let window = builder.build().map_err(|e| e.to_string())?;
    platform::configure_overlay_window(&window);
    Ok(window)
}

fn ensure_manager_window<R: Runtime>(window: &tauri::Webview<R>) -> Result<(), String> {
    if !crate::manager::is_manager_label(window.label()) {
        return Err("not allowed from this window".to_owned());
    }
    Ok(())
}

fn compute_overlay_geometry(x: f64, y: f64, w: f64, h: f64) -> (f64, f64, f64, f64, f64, f64) {
    let box_w = w.max(24.0);
    let box_h = h.max(24.0);
    let win_x = x - OVERLAY_PAD;
    let win_y = y - OVERLAY_PAD - OVERLAY_LABEL_SPACE;
    let win_w = box_w + OVERLAY_PAD * 2.0;
    let win_h = box_h + OVERLAY_PAD * 2.0 + OVERLAY_LABEL_SPACE;
    let rel_x = OVERLAY_PAD;
    let rel_y = OVERLAY_PAD + OVERLAY_LABEL_SPACE;
    (win_x, win_y, win_w, win_h, rel_x, rel_y)
}

fn resolve_highlight_rect(
    rect: (f64, f64, f64, f64),
    element_id: Option<&str>,
    current_rev: u64,
    elements: &[AxElement],
    last_capture: Option<CaptureMetadata>,
) -> Result<(f64, f64, f64, f64), String> {
    let (ix, iy, iw, ih) = if let Some(id) = element_id.map(str::trim).filter(|s| !s.is_empty()) {
        let el = resolve_ax_element(id, current_rev, elements)?;
        (el.x, el.y, el.w, el.h)
    } else {
        rect
    };
    if let Some(meta) = last_capture {
        let (sx, sy) = scale_image_point_to_display(ix, iy, &meta);
        let (ex, ey) = scale_image_point_to_display(ix + iw, iy + ih, &meta);
        Ok((sx, sy, (ex - sx).max(24.0), (ey - sy).max(24.0)))
    } else {
        Ok((ix, iy, iw.max(24.0), ih.max(24.0)))
    }
}

fn show_highlight_overlay<R: Runtime>(
    app: &AppHandle<R>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    label: &str,
) -> Result<(), String> {
    let state = state_of(app)?;
    let gen = state.overlay_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let win = ensure_overlay_window(app)?;

    let box_w = w.max(24.0);
    let box_h = h.max(24.0);
    let (win_x, win_y, win_w, win_h, rel_x, rel_y) = compute_overlay_geometry(x, y, box_w, box_h);

    let _ = win.set_position(LogicalPosition::new(win_x, win_y));
    let _ = win.set_size(LogicalSize::new(win_w, win_h));
    platform::configure_overlay_window(&win);

    let label_json = serde_json::to_string(label).unwrap_or_else(|_| "\"\"".to_owned());
    let js = format!(
        r#"(function(){{
      document.documentElement.style.background='transparent';
      document.body.style.cssText='margin:0;padding:0;overflow:hidden;background:transparent;pointer-events:none;font-family:-apple-system,BlinkMacSystemFont,sans-serif;';
      document.body.innerHTML='';
      var ring=document.createElement('div');
      ring.style.cssText='position:fixed;left:{rel_x}px;top:{rel_y}px;width:{box_w}px;height:{box_h}px;border:3px solid #22c55e;border-radius:10px;box-shadow:0 0 0 2px rgba(0,0,0,0.35),0 0 18px rgba(34,197,94,0.65);box-sizing:border-box;pointer-events:none;';
      document.body.appendChild(ring);
      var lbl={label_json};
      if(lbl){{
        var pill=document.createElement('div');
        pill.textContent=lbl;
        pill.style.cssText='position:fixed;left:{rel_x}px;top:'+Math.max(4,{rel_y}-30)+'px;max-width:280px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;padding:4px 10px;border-radius:999px;background:rgba(15,23,42,0.92);color:#f8fafc;font-size:12px;font-weight:600;box-shadow:0 2px 8px rgba(0,0,0,0.35);pointer-events:none;';
        document.body.appendChild(pill);
      }}
    }})();"#
    );
    let _ = win.eval(&js);
    let _ = win.show();

    let handle = app.clone();
    let overlay_gen = state.overlay_gen.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(HIGHLIGHT_TTL_MS));
        if overlay_gen.load(Ordering::SeqCst) == gen {
            if let Some(w) = handle.get_webview_window(OVERLAY_LABEL) {
                let _ = w.hide();
            }
        }
    });

    Ok(())
}

#[tauri::command]
pub fn screen_assist_set_mode<R: Runtime>(
    window: tauri::Webview<R>,
    app: AppHandle<R>,
    mode: ScreenShareMode,
) -> Result<ScreenAssistStatus, String> {
    ensure_manager_window(&window)?;
    let state = state_of(&app)?;
    let status = state.set_mode_and_reset(mode);
    if mode == ScreenShareMode::Off {
        hide_overlay(&app);
    } else {
        state.ensure_kill_monitor(&app);
    }
    Ok(status)
}

#[tauri::command]
pub async fn screen_assist_capture_frame<R: Runtime>(
    window: tauri::Webview<R>,
    app: AppHandle<R>,
    trigger: String,
) -> Result<CapturedFrame, String> {
    ensure_manager_window(&window)?;
    let (guard, mode, capture_rev, policy, last_elements, last_luma, last_capture) = {
        let state = state_of(&app)?;
        let (mode, capture_rev, _) = state.guard.snapshot();
        (
            state.guard.clone(),
            mode,
            capture_rev,
            state
                .policy
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            state.last_elements.clone(),
            state.last_luma.clone(),
            state.last_capture.clone(),
        )
    };
    if mode == ScreenShareMode::Off {
        return Err("screen_share_off".to_owned());
    }
    log::debug!("[screen_assist] capture trigger={trigger}");
    let (frame, mut meta) = tauri::async_runtime::spawn_blocking(move || {
        platform::capture_frontmost_frame(&policy, capture_rev)
    })
    .await
    .map_err(|e| format!("capture_join_error:{e}"))??;

    if guard.current_revision() == capture_rev && guard.mode() != ScreenShareMode::Off {
        meta.revision = capture_rev;
        *last_elements.write().unwrap_or_else(|e| e.into_inner()) = frame.ax_elements.clone();
        *last_luma.write().unwrap_or_else(|e| e.into_inner()) = frame.luma_thumb.clone();
        *last_capture.write().unwrap_or_else(|e| e.into_inner()) = Some(meta);
    }
    Ok(frame)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn screen_assist_highlight<R: Runtime>(
    window: tauri::Webview<R>,
    app: AppHandle<R>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    label: String,
    element_id: Option<String>,
) -> Result<HighlightResult, String> {
    ensure_manager_window(&window)?;
    let state = state_of(&app)?;
    let (mode, current_rev, _) = state.guard.snapshot();
    if mode == ScreenShareMode::Off {
        return Err("screen_share_off".to_owned());
    }
    let elements = state
        .last_elements
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let last_capture = *state.last_capture.read().unwrap_or_else(|e| e.into_inner());
    let (rx, ry, rw, rh) = resolve_highlight_rect(
        (x, y, w, h),
        element_id.as_deref(),
        current_rev,
        &elements,
        last_capture,
    )?;

    show_highlight_overlay(&app, rx, ry, rw, rh, &label)?;
    Ok(HighlightResult {
        ok: true,
        x: rx,
        y: ry,
        w: rw,
        h: rh,
    })
}

#[tauri::command]
pub async fn screen_assist_execute_action<R: Runtime>(
    window: tauri::Webview<R>,
    app: AppHandle<R>,
    req: ScreenActionRequest,
) -> Result<ActionResult, String> {
    ensure_manager_window(&window)?;
    let (guard, policy, elements, prev_luma, last_capture, action_lock) = {
        let state = state_of(&app)?;
        (
            state.guard.clone(),
            state
                .policy
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            state
                .last_elements
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            state
                .last_luma
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            *state.last_capture.read().unwrap_or_else(|e| e.into_inner()),
            state.action_lock.clone(),
        )
    };

    let res = tauri::async_runtime::spawn_blocking(move || {
        platform::execute_action(
            &req,
            &guard,
            &policy,
            &elements,
            &prev_luma,
            last_capture,
            &action_lock,
            false,
        )
    })
    .await
    .map_err(|e| format!("action_join_error:{e}"))?;
    Ok(res)
}

#[tauri::command]
pub fn screen_assist_cancel<R: Runtime>(
    window: tauri::Webview<R>,
    app: AppHandle<R>,
    revision: Option<u64>,
) -> Result<ScreenAssistStatus, String> {
    ensure_manager_window(&window)?;
    let state = state_of(&app)?;
    state.guard.cancel(revision);
    hide_overlay(&app);
    Ok(state.status())
}

#[tauri::command]
pub fn screen_assist_kill<R: Runtime>(
    window: tauri::Webview<R>,
    app: AppHandle<R>,
) -> Result<ScreenAssistStatus, String> {
    ensure_manager_window(&window)?;
    let state = state_of(&app)?;
    let revision = state.guard.kill();
    hide_overlay(&app);
    let _ = app.emit(KILLED_EVENT, KilledPayload { revision });
    Ok(state.status())
}

#[tauri::command]
pub async fn screen_assist_try_local_command<R: Runtime>(
    window: tauri::Webview<R>,
    app: AppHandle<R>,
    transcript: String,
) -> Result<LocalCommandOutcome, String> {
    ensure_manager_window(&window)?;
    let (guard, policy, elements, prev_luma, last_capture, action_lock) = {
        let state = state_of(&app)?;
        if state.guard.mode() != ScreenShareMode::Do || state.guard.is_killed() {
            return Ok(LocalCommandOutcome {
                matched: false,
                action: None,
                result: None,
            });
        }
        (
            state.guard.clone(),
            state
                .policy
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            state
                .last_elements
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            state
                .last_luma
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            *state.last_capture.read().unwrap_or_else(|e| e.into_inner()),
            state.action_lock.clone(),
        )
    };

    let Some(fast_action) = try_local_fast_path(&transcript, &elements) else {
        return Ok(LocalCommandOutcome {
            matched: false,
            action: None,
            result: None,
        });
    };

    let rev = guard.current_revision();
    let req = match &fast_action {
        LocalFastAction::Click {
            element_id, x, y, ..
        } => ScreenActionRequest {
            action: "click".to_owned(),
            element_id: Some(element_id.clone()),
            x: Some(*x),
            y: Some(*y),
            text: None,
            key: None,
            modifiers: None,
            dx: None,
            dy: None,
            app_name: None,
            revision: Some(rev),
        },
        LocalFastAction::OpenApp { app_name } => ScreenActionRequest {
            action: "open_app".to_owned(),
            element_id: None,
            x: None,
            y: None,
            text: None,
            key: None,
            modifiers: None,
            dx: None,
            dy: None,
            app_name: Some(app_name.clone()),
            revision: Some(rev),
        },
        LocalFastAction::Scroll { dy } => ScreenActionRequest {
            action: "scroll".to_owned(),
            element_id: None,
            x: None,
            y: None,
            text: None,
            key: None,
            modifiers: None,
            dx: Some(0),
            dy: Some(*dy),
            app_name: None,
            revision: Some(rev),
        },
    };

    let result = tauri::async_runtime::spawn_blocking(move || {
        platform::execute_action(
            &req,
            &guard,
            &policy,
            &elements,
            &prev_luma,
            last_capture,
            &action_lock,
            true,
        )
    })
    .await
    .map_err(|e| format!("local_command_join_error:{e}"))?;

    Ok(LocalCommandOutcome {
        matched: true,
        action: Some(fast_action),
        result: Some(result),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_defaults_to_off_and_not_killed() {
        let st = ScreenAssistState::default();
        let status = st.status();
        assert_eq!(status.mode, ScreenShareMode::Off);
        assert!(!status.killed);
        assert_eq!(status.revision, 1);
    }

    #[test]
    fn mode_change_clears_stale_capture_and_increments_do_revision() {
        let st = ScreenAssistState::default();
        let s1 = st.set_mode_and_reset(ScreenShareMode::ShowMe);
        *st.last_elements.write().unwrap() = vec![AxElement {
            id: "e1".into(),
            role: "AXButton".into(),
            label: "Save".into(),
            x: 10.0,
            y: 10.0,
            w: 50.0,
            h: 20.0,
        }];
        *st.last_capture.write().unwrap() = Some(CaptureMetadata {
            revision: s1.revision,
            target_pid: 123,
            display_origin_x: 0.0,
            display_origin_y: 0.0,
            display_width: 1440.0,
            display_height: 900.0,
            image_width: 1280,
            image_height: 800,
        });

        let s2 = st.set_mode_and_reset(ScreenShareMode::Do);
        assert!(s2.revision > s1.revision);
        assert!(st.last_elements.read().unwrap().is_empty());
        assert!(st.last_capture.read().unwrap().is_none());
    }

    #[test]
    fn overlay_geometry_preserves_negative_coordinates_on_secondary_monitors() {
        let (win_x, win_y, win_w, win_h, rel_x, rel_y) =
            compute_overlay_geometry(-960.0, -100.0, 120.0, 48.0);
        assert_eq!(win_x, -960.0 - OVERLAY_PAD);
        assert_eq!(win_y, -100.0 - OVERLAY_PAD - OVERLAY_LABEL_SPACE);
        assert_eq!(win_w, 120.0 + OVERLAY_PAD * 2.0);
        assert_eq!(win_h, 48.0 + OVERLAY_PAD * 2.0 + OVERLAY_LABEL_SPACE);
        assert_eq!(rel_x, OVERLAY_PAD);
        assert_eq!(rel_y, OVERLAY_PAD + OVERLAY_LABEL_SPACE);
    }

    #[test]
    fn highlight_rejects_unresolved_or_stale_element_id_and_scales_retina_coords() {
        let meta = CaptureMetadata {
            revision: 3,
            target_pid: 42,
            display_origin_x: -1920.0,
            display_origin_y: 0.0,
            display_width: 1920.0,
            display_height: 1080.0,
            image_width: 1280,
            image_height: 720,
        };
        let els = vec![AxElement {
            id: "r3-e1".into(),
            role: "AXButton".into(),
            label: "Save".into(),
            x: 640.0,
            y: 360.0,
            w: 80.0,
            h: 32.0,
        }];

        assert_eq!(
            resolve_highlight_rect((0.0, 0.0, 0.0, 0.0), Some("r2-e1"), 3, &els, Some(meta)),
            Err("stale_revision".to_owned())
        );
        assert_eq!(
            resolve_highlight_rect((0.0, 0.0, 0.0, 0.0), Some("r3-e99"), 3, &els, Some(meta)),
            Err("element_not_found".to_owned())
        );
        assert_eq!(
            resolve_highlight_rect((0.0, 0.0, 0.0, 0.0), Some("r3-e1"), 3, &els, Some(meta)),
            Ok((-960.0, 540.0, 120.0, 48.0))
        );
    }

    #[test]
    fn action_request_deserializes_minimal_payloads() {
        let click: ScreenActionRequest =
            serde_json::from_str(r#"{"action":"click","element_id":"e1"}"#).unwrap();
        assert_eq!(click.action, "click");
        assert_eq!(click.element_id.as_deref(), Some("e1"));
        assert_eq!(click.revision, None);

        let scroll: ScreenActionRequest =
            serde_json::from_str(r#"{"action":"scroll","dy":-320}"#).unwrap();
        assert_eq!(scroll.dy, Some(-320));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn non_macos_stub_rejects_capture_and_enforces_guard() {
        let policy = AppExclusionPolicy::default();
        assert_eq!(
            platform::capture_frontmost_frame(&policy, 1).unwrap_err(),
            "screen_assist_unsupported_platform"
        );

        let guard = RevisionGuard::new();
        let lock = Mutex::new(());
        let req = ScreenActionRequest {
            action: "click".into(),
            element_id: None,
            x: Some(10.0),
            y: Some(20.0),
            text: None,
            key: None,
            modifiers: None,
            dx: None,
            dy: None,
            app_name: None,
            revision: Some(1),
        };
        let denied =
            platform::execute_action(&req, &guard, &policy, &[], &[], None, &lock, false);
        assert!(!denied.ok);
        assert_eq!(denied.error.as_deref(), Some("mode_not_do"));

        let rev = guard.set_mode(ScreenShareMode::Do);
        let mut req2 = req;
        req2.revision = Some(rev);
        let unsupported =
            platform::execute_action(&req2, &guard, &policy, &[], &[], None, &lock, false);
        assert!(!unsupported.ok);
        assert_eq!(
            unsupported.error.as_deref(),
            Some("screen_assist_unsupported_platform")
        );
    }
}
