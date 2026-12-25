#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
#[cfg(target_os = "macos")]
use tauri::Emitter;
use tauri::{AppHandle, Manager, Runtime};

pub const CALL_DETECTED_EVENT: &str = "recorder://call-detected";
pub const SNOOZE_DURATION: Duration = Duration::from_secs(30 * 60);
#[cfg(target_os = "macos")]
const POLL_INTERVAL: Duration = Duration::from_secs(5);
const IDLE_TICKS_TO_CLEAR: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallDetectedEvent {
  pub app_name: String,
  pub call_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedCall {
  pub app_name: String,
  pub call_id: String,
}

pub struct CallDetectorTracker {
  snoozed: HashMap<String, Instant>,
  active_call_id: Option<String>,
  idle_ticks: u8,
}

impl Default for CallDetectorTracker {
  fn default() -> Self {
    Self::new()
  }
}

impl CallDetectorTracker {
  pub fn new() -> Self {
    Self {
      snoozed: HashMap::new(),
      active_call_id: None,
      idle_ticks: 0,
    }
  }

  fn prune(&mut self, now: Instant) {
    self.snoozed.retain(|_, until| *until > now);
  }

  pub fn dismiss(&mut self, call_id: &str, now: Instant) {
    let id = call_id.trim();
    if id.is_empty() {
      return;
    }
    self.prune(now);
    self.snoozed.insert(id.to_owned(), now + SNOOZE_DURATION);
    if self.active_call_id.as_deref() == Some(id) {
      self.active_call_id = None;
      self.idle_ticks = 0;
    }
  }

  pub fn reset_active(&mut self) {
    self.active_call_id = None;
    self.idle_ticks = 0;
  }

  pub fn poll(&mut self, detected: Option<DetectedCall>, now: Instant) -> Option<CallDetectedEvent> {
    self.prune(now);
    let Some(call) = detected else {
      if self.active_call_id.is_some() {
        self.idle_ticks = self.idle_ticks.saturating_add(1);
        if self.idle_ticks >= IDLE_TICKS_TO_CLEAR {
          self.active_call_id = None;
          self.idle_ticks = 0;
        }
      }
      return None;
    };

    self.idle_ticks = 0;
    if self.snoozed.get(&call.call_id).is_some_and(|&until| until > now) {
      return None;
    }
    if self.active_call_id.as_deref() == Some(call.call_id.as_str()) {
      return None;
    }
    self.active_call_id = Some(call.call_id.clone());
    Some(CallDetectedEvent {
      app_name: call.app_name,
      call_id: call.call_id,
    })
  }
}

pub struct CallDetectState {
  enabled: AtomicBool,
  tracker: Mutex<CallDetectorTracker>,
  wake_lock: Mutex<()>,
  wake_cvar: Condvar,
}

impl CallDetectState {
  pub fn new(enabled: bool) -> Self {
    Self {
      enabled: AtomicBool::new(enabled),
      tracker: Mutex::new(CallDetectorTracker::new()),
      wake_lock: Mutex::new(()),
      wake_cvar: Condvar::new(),
    }
  }

  pub fn is_enabled(&self) -> bool {
    self.enabled.load(Ordering::Relaxed)
  }

  pub fn set_enabled(&self, enabled: bool) {
    self.enabled.store(enabled, Ordering::Relaxed);
    if !enabled {
      self.reset_active();
    }
    let _guard = self.wake_lock.lock().unwrap_or_else(|e| e.into_inner());
    self.wake_cvar.notify_all();
  }

  #[cfg(target_os = "macos")]
  fn wait_until_enabled(&self) {
    let mut guard = self.wake_lock.lock().unwrap_or_else(|e| e.into_inner());
    while !self.enabled.load(Ordering::Relaxed) {
      guard = self.wake_cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
    }
  }

  pub fn dismiss(&self, call_id: &str) {
    let mut guard = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
    guard.dismiss(call_id, Instant::now());
  }

  pub fn reset_active(&self) {
    let mut guard = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
    guard.reset_active();
  }

  #[cfg(target_os = "macos")]
  fn poll(&self, detected: Option<DetectedCall>) -> Option<CallDetectedEvent> {
    let mut guard = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
    guard.poll(detected, Instant::now())
  }
}

fn normalized_room_suffix(path: &str) -> String {
  let clean = path.trim_matches('/');
  if clean.is_empty() {
    String::new()
  } else {
    format!("/{clean}")
  }
}

pub fn classify_browser_url(raw_url: &str) -> Option<DetectedCall> {
  let trimmed = raw_url.trim();
  if trimmed.is_empty() {
    return None;
  }
  let parsed = url::Url::parse(trimmed).ok()?;
  let host = parsed.host_str()?.to_ascii_lowercase();
  let path = parsed.path().to_ascii_lowercase();
  let suffix = normalized_room_suffix(&path);

  if host == "meet.google.com" {
    return Some(DetectedCall {
      app_name: "Google Meet".to_owned(),
      call_id: format!("browser:meet.google.com{suffix}"),
    });
  }
  if host == "zoom.us" || host.ends_with(".zoom.us") {
    return Some(DetectedCall {
      app_name: "Zoom".to_owned(),
      call_id: format!("browser:zoom.us{suffix}"),
    });
  }
  if host == "teams.microsoft.com" || host == "teams.live.com" {
    return Some(DetectedCall {
      app_name: "Microsoft Teams".to_owned(),
      call_id: format!("browser:teams.microsoft.com{suffix}"),
    });
  }
  if host == "app.gather.town" {
    return Some(DetectedCall {
      app_name: "Gather".to_owned(),
      call_id: format!("browser:app.gather.town{suffix}"),
    });
  }
  if (host == "discord.com" || host == "ptb.discord.com" || host == "canary.discord.com")
    && path.starts_with("/channels")
  {
    return Some(DetectedCall {
      app_name: "Discord".to_owned(),
      call_id: format!("browser:discord.com{suffix}"),
    });
  }
  None
}

fn classify_native_app(bundle_id: &str, app_name: &str) -> Option<DetectedCall> {
  let bid = bundle_id.trim().to_ascii_lowercase();
  let name = app_name.trim().to_ascii_lowercase();

  if bid == "us.zoom.xos" || name == "zoom.us" || name == "zoom workplace" || name == "zoom" {
    return Some(DetectedCall {
      app_name: "Zoom".to_owned(),
      call_id: "app:zoom".to_owned(),
    });
  }
  if bid == "com.microsoft.teams"
    || bid == "com.microsoft.teams2"
    || name == "microsoft teams"
    || name == "microsoft teams classic"
  {
    return Some(DetectedCall {
      app_name: "Microsoft Teams".to_owned(),
      call_id: "app:teams".to_owned(),
    });
  }
  if bid == "com.apple.facetime" || name == "facetime" {
    return Some(DetectedCall {
      app_name: "FaceTime".to_owned(),
      call_id: "app:facetime".to_owned(),
    });
  }
  if bid == "com.tinyspeck.slackmacgap" || name == "slack" {
    return Some(DetectedCall {
      app_name: "Slack".to_owned(),
      call_id: "app:slack".to_owned(),
    });
  }
  if bid == "ru.keepcoder.telegram" || bid == "org.telegram.desktop" || name == "telegram" {
    return Some(DetectedCall {
      app_name: "Telegram".to_owned(),
      call_id: "app:telegram".to_owned(),
    });
  }
  if bid == "com.hnc.discord" || name == "discord" {
    return Some(DetectedCall {
      app_name: "Discord".to_owned(),
      call_id: "app:discord".to_owned(),
    });
  }
  None
}

fn classify_background_call_app(running_bundle_ids: &[String]) -> Option<DetectedCall> {
  for raw in running_bundle_ids {
    let bid = raw.trim().to_ascii_lowercase();
    if bid == "us.zoom.xos" {
      return Some(DetectedCall {
        app_name: "Zoom".to_owned(),
        call_id: "app:zoom".to_owned(),
      });
    }
    if bid == "com.apple.facetime" {
      return Some(DetectedCall {
        app_name: "FaceTime".to_owned(),
        call_id: "app:facetime".to_owned(),
      });
    }
  }
  None
}

pub fn classify_call(
  front_bundle_id: &str,
  front_app_name: &str,
  browser_url: Option<&str>,
  running_bundle_ids: &[String],
  mic_active: bool,
) -> Option<DetectedCall> {
  if !mic_active {
    return None;
  }
  if let Some(url) = browser_url {
    if let Some(found) = classify_browser_url(url) {
      return Some(found);
    }
  }
  if let Some(found) = classify_native_app(front_bundle_id, front_app_name) {
    return Some(found);
  }
  classify_background_call_app(running_bundle_ids)
}

#[cfg(target_os = "macos")]
mod macos {
  use std::ffi::c_void;
  use std::ptr::NonNull;

  use objc2_app_kit::NSWorkspace;
  use objc2_core_audio::{
    kAudioDevicePropertyDeviceIsRunningSomewhere, kAudioHardwarePropertyDefaultInputDevice,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeInput,
    kAudioObjectSystemObject, AudioObjectGetPropertyData, AudioObjectID, AudioObjectPropertyAddress,
  };

  use super::{classify_call, DetectedCall};

  const UNKNOWN_AUDIO_OBJECT: AudioObjectID = 0;

  fn is_mic_active() -> bool {
    let mut device_id: AudioObjectID = UNKNOWN_AUDIO_OBJECT;
    let mut size = std::mem::size_of::<AudioObjectID>() as u32;
    let addr = AudioObjectPropertyAddress {
      mSelector: kAudioHardwarePropertyDefaultInputDevice,
      mScope: kAudioObjectPropertyScopeGlobal,
      mElement: kAudioObjectPropertyElementMain,
    };
    let status = unsafe {
      AudioObjectGetPropertyData(
        kAudioObjectSystemObject as AudioObjectID,
        NonNull::from(&addr),
        0,
        std::ptr::null(),
        NonNull::from(&mut size),
        NonNull::from(&mut device_id).cast::<c_void>(),
      )
    };
    if status != 0 || device_id == UNKNOWN_AUDIO_OBJECT {
      return false;
    }

    let mut running: u32 = 0;
    let mut running_size = std::mem::size_of::<u32>() as u32;
    let running_addr = AudioObjectPropertyAddress {
      mSelector: kAudioDevicePropertyDeviceIsRunningSomewhere,
      mScope: kAudioObjectPropertyScopeInput,
      mElement: kAudioObjectPropertyElementMain,
    };
    let status = unsafe {
      AudioObjectGetPropertyData(
        device_id,
        NonNull::from(&running_addr),
        0,
        std::ptr::null(),
        NonNull::from(&mut running_size),
        NonNull::from(&mut running).cast::<c_void>(),
      )
    };
    status == 0 && running != 0
  }

  fn running_bundle_ids() -> Vec<String> {
    let apps = NSWorkspace::sharedWorkspace().runningApplications();
    apps
      .iter()
      .filter_map(|app| app.bundleIdentifier().map(|b| b.to_string()))
      .collect()
  }

  pub fn probe_active_call() -> Option<DetectedCall> {
    if !is_mic_active() {
      return None;
    }
    let front = crate::system_voice::insert::frontmost();
    let (front_bid, front_name, browser_url) = match &front {
      Some(f) => {
        let url = crate::system_voice::insert::active_browser_url(f);
        (f.bundle_id.as_str(), f.app_name.as_str(), url)
      }
      None => ("", "", None),
    };
    let running = running_bundle_ids();
    classify_call(front_bid, front_name, browser_url.as_deref(), &running, true)
  }
}

pub fn setup<R: Runtime>(app: &AppHandle<R>, enabled: bool) {
  app.manage(CallDetectState::new(enabled));
  #[cfg(target_os = "macos")]
  {
    let handle = app.clone();
    let _ = std::thread::Builder::new()
      .name("recorder-call-detect".into())
      .spawn(move || loop {
        if let Some(state) = handle.try_state::<CallDetectState>() {
          state.wait_until_enabled();
        }
        std::thread::sleep(POLL_INTERVAL);
        let Some(state) = handle.try_state::<CallDetectState>() else {
          continue;
        };
        if !state.is_enabled() {
          continue;
        }
        if crate::recorder::live(&handle).is_some() {
          state.reset_active();
          continue;
        }
        let detected = macos::probe_active_call();
        if let Some(event) = state.poll(detected) {
          let _ = handle.emit(CALL_DETECTED_EVENT, event);
        }
      });
  }
}

#[tauri::command]
pub fn recorder_call_detect_get<R: Runtime>(app: AppHandle<R>) -> bool {
  if let Some(state) = app.try_state::<CallDetectState>() {
    return state.is_enabled();
  }
  crate::recorder_overlay::call_detect_enabled(&app)
}

#[tauri::command]
pub fn recorder_call_detect_set<R: Runtime>(app: AppHandle<R>, enabled: bool) -> Result<bool, String> {
  crate::recorder_overlay::set_call_detect_enabled(&app, enabled)?;
  if let Some(state) = app.try_state::<CallDetectState>() {
    state.set_enabled(enabled);
  }
  Ok(enabled)
}

#[tauri::command]
pub fn recorder_call_detect_dismiss<R: Runtime>(app: AppHandle<R>, call_id: String) -> Result<(), String> {
  if let Some(state) = app.try_state::<CallDetectState>() {
    state.dismiss(&call_id);
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn requires_active_microphone_before_detecting_any_call() {
    assert_eq!(
      classify_call("us.zoom.xos", "zoom.us", None, &["us.zoom.xos".into()], false),
      None
    );
    assert_eq!(
      classify_call(
        "com.google.Chrome",
        "Google Chrome",
        Some("https://meet.google.com/abc-defg-hij"),
        &[],
        false
      ),
      None
    );
  }

  #[test]
  fn detects_browser_call_urls_when_mic_is_active() {
    let cases = [
      ("https://meet.google.com/abc-defg-hij", "Google Meet", "browser:meet.google.com/abc-defg-hij"),
      ("https://us02web.zoom.us/j/123456789", "Zoom", "browser:zoom.us/j/123456789"),
      ("https://teams.microsoft.com/l/meetup-join/xyz", "Microsoft Teams", "browser:teams.microsoft.com/l/meetup-join/xyz"),
      ("https://app.gather.town/app/room", "Gather", "browser:app.gather.town/app/room"),
      ("https://discord.com/channels/123/456", "Discord", "browser:discord.com/channels/123/456"),
    ];
    for (url, expected_name, expected_id) in cases {
      let detected = classify_call("com.google.Chrome", "Google Chrome", Some(url), &[], true);
      assert_eq!(
        detected,
        Some(DetectedCall {
          app_name: expected_name.to_owned(),
          call_id: expected_id.to_owned(),
        }),
        "url={url}"
      );
    }
    assert_eq!(
      classify_call("com.google.Chrome", "Google Chrome", Some("https://discord.com/login"), &[], true),
      None
    );
    assert_eq!(
      classify_call("com.google.Chrome", "Google Chrome", Some("https://github.com/tmgr-dev"), &[], true),
      None
    );
  }

  #[test]
  fn detects_native_call_apps_and_dedicated_background_call_apps() {
    assert_eq!(
      classify_call("com.tinyspeck.slackmacgap", "Slack", None, &[], true),
      Some(DetectedCall {
        app_name: "Slack".to_owned(),
        call_id: "app:slack".to_owned(),
      })
    );
    assert_eq!(
      classify_call("ru.keepcoder.Telegram", "Telegram", None, &[], true),
      Some(DetectedCall {
        app_name: "Telegram".to_owned(),
        call_id: "app:telegram".to_owned(),
      })
    );
    assert_eq!(
      classify_call("com.microsoft.VSCode", "Code", None, &["us.zoom.xos".into()], true),
      Some(DetectedCall {
        app_name: "Zoom".to_owned(),
        call_id: "app:zoom".to_owned(),
      })
    );
    // Slack running in the background while another app uses mic should not false-positive
    assert_eq!(
      classify_call("com.microsoft.VSCode", "Code", None, &["com.tinyspeck.slackmacgap".into()], true),
      None
    );
  }

  #[test]
  fn tracker_dedupes_active_call_and_snoozes_for_thirty_minutes_on_dismiss() {
    let mut tracker = CallDetectorTracker::new();
    let t0 = Instant::now();
    let call = DetectedCall {
      app_name: "Google Meet".to_owned(),
      call_id: "browser:meet.google.com".to_owned(),
    };

    // First detection emits once
    let first = tracker.poll(Some(call.clone()), t0);
    assert_eq!(
      first,
      Some(CallDetectedEvent {
        app_name: "Google Meet".to_owned(),
        call_id: "browser:meet.google.com".to_owned(),
      })
    );
    // Subsequent poll for the same active call does not nag
    assert_eq!(tracker.poll(Some(call.clone()), t0 + Duration::from_secs(5)), None);
    // Single idle hiccup does not clear active state
    assert_eq!(tracker.poll(None, t0 + Duration::from_secs(10)), None);
    assert_eq!(tracker.poll(Some(call.clone()), t0 + Duration::from_secs(15)), None);

    // Dismiss snoozes for 30 minutes
    tracker.dismiss(&call.call_id, t0 + Duration::from_secs(20));
    assert_eq!(tracker.poll(Some(call.clone()), t0 + Duration::from_secs(25)), None);
    assert_eq!(
      tracker.poll(Some(call.clone()), t0 + Duration::from_secs(20) + SNOOZE_DURATION - Duration::from_secs(1)),
      None
    );
    // Different call is not blocked by Google Meet snooze
    let zoom = DetectedCall {
      app_name: "Zoom".to_owned(),
      call_id: "app:zoom".to_owned(),
    };
    assert!(tracker.poll(Some(zoom), t0 + Duration::from_secs(30)).is_some());

    // After 30 minutes, the original call can prompt again
    assert!(tracker
      .poll(Some(call), t0 + Duration::from_secs(20) + SNOOZE_DURATION + Duration::from_secs(1))
      .is_some());
  }
}
