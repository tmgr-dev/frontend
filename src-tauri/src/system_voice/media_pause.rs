pub trait MediaPause: Send + Sync {
  fn pause_if_playing(&self) -> bool;
  fn resume(&self);
}

#[cfg(target_os = "macos")]
mod macos {
  use std::ffi::{c_void, CString};
  use std::process::{Command, Stdio};
  use std::sync::mpsc;
  use std::sync::Mutex;
  use std::time::{Duration, Instant};

  use block2::RcBlock;
  use objc2_app_kit::NSWorkspace;

  use super::MediaPause;

  const SPOTIFY_BUNDLE: &str = "com.spotify.client";
  const MUSIC_BUNDLE: &str = "com.apple.Music";
  const OSASCRIPT_TIMEOUT: Duration = Duration::from_millis(250);
  const MEDIA_REMOTE_TIMEOUT: Duration = Duration::from_millis(150);
  const MR_PLAY: u32 = 0;
  const MR_PAUSE: u32 = 1;

  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  enum PausedTarget {
    Spotify,
    Music,
    MediaRemote,
  }

  #[derive(Default)]
  pub struct RealMediaPause {
    paused: Mutex<Option<PausedTarget>>,
  }

  impl MediaPause for RealMediaPause {
    fn pause_if_playing(&self) -> bool {
      let target = detect_and_pause();
      *self.paused.lock().unwrap_or_else(|e| e.into_inner()) = target;
      target.is_some()
    }

    fn resume(&self) {
      let Some(target) = self.paused.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return;
      };
      std::thread::spawn(move || resume_target(target));
    }
  }

  fn is_bundle_running(bundle_id: &str) -> bool {
    let workspace = NSWorkspace::sharedWorkspace();
    let apps = workspace.runningApplications();
    for app in apps {
      if let Some(id) = app.bundleIdentifier() {
        if id.to_string() == bundle_id {
          return true;
        }
      }
    }
    false
  }

  fn run_osascript(script: &str, timeout: Duration) -> Option<String> {
    let mut child = Command::new("/usr/bin/osascript")
      .args(["-e", script])
      .stdin(Stdio::null())
      .stdout(Stdio::piped())
      .stderr(Stdio::null())
      .spawn()
      .ok()?;
    let deadline = Instant::now() + timeout;
    loop {
      match child.try_wait() {
        Ok(Some(status)) => {
          if !status.success() {
            return None;
          }
          let output = child.wait_with_output().ok()?;
          return Some(String::from_utf8_lossy(&output.stdout).trim().to_owned());
        }
        Ok(None) => {
          if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
          }
          std::thread::sleep(Duration::from_millis(10));
        }
        Err(_) => return None,
      }
    }
  }

  fn try_pause_app(bundle_id: &str, app_name: &str) -> bool {
    if !is_bundle_running(bundle_id) {
      return false;
    }
    let query = format!("tell application \"{app_name}\" to get player state");
    let Some(state) = run_osascript(&query, OSASCRIPT_TIMEOUT) else {
      return false;
    };
    if !super::is_playing_state(&state) {
      return false;
    }
    let pause = format!("tell application \"{app_name}\" to pause");
    run_osascript(&pause, OSASCRIPT_TIMEOUT).is_some()
  }

  fn detect_and_pause() -> Option<PausedTarget> {
    if try_pause_app(SPOTIFY_BUNDLE, "Spotify") {
      return Some(PausedTarget::Spotify);
    }
    if try_pause_app(MUSIC_BUNDLE, "Music") {
      return Some(PausedTarget::Music);
    }
    if media_remote_is_playing() && media_remote_send(MR_PAUSE) {
      return Some(PausedTarget::MediaRemote);
    }
    None
  }

  fn resume_target(target: PausedTarget) {
    match target {
      PausedTarget::Spotify => {
        if is_bundle_running(SPOTIFY_BUNDLE) {
          let _ = run_osascript("tell application \"Spotify\" to play", OSASCRIPT_TIMEOUT);
        }
      }
      PausedTarget::Music => {
        if is_bundle_running(MUSIC_BUNDLE) {
          let _ = run_osascript("tell application \"Music\" to play", OSASCRIPT_TIMEOUT);
        }
      }
      PausedTarget::MediaRemote => {
        let _ = media_remote_send(MR_PLAY);
      }
    }
  }

  extern "C" {
    fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
  }

  fn open_media_remote() -> Option<*mut c_void> {
    let path = CString::new("/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote").ok()?;
    let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
    if handle.is_null() { None } else { Some(handle) }
  }

  fn media_remote_is_playing() -> bool {
    let Some(handle) = open_media_remote() else { return false };
    let sym_name = CString::new("MRMediaRemoteGetNowPlayingApplicationIsPlaying").unwrap();
    let sym = unsafe { libc::dlsym(handle, sym_name.as_ptr()) };
    if sym.is_null() {
      return false;
    }
    type GetIsPlayingFn = unsafe extern "C" fn(*mut c_void, *const c_void);
    let get_is_playing: GetIsPlayingFn = unsafe { std::mem::transmute(sym) };
    let (tx, rx) = mpsc::channel::<bool>();
    let block = RcBlock::new(move |playing: u8| {
      let _ = tx.send(playing != 0);
    });
    let queue = unsafe { dispatch_get_global_queue(0, 0) };
    unsafe { get_is_playing(queue, (&*block as *const block2::Block<dyn Fn(u8)>).cast()) };
    rx.recv_timeout(MEDIA_REMOTE_TIMEOUT).unwrap_or(false)
  }

  fn media_remote_send(command: u32) -> bool {
    let Some(handle) = open_media_remote() else { return false };
    let sym_name = CString::new("MRMediaRemoteSendCommand").unwrap();
    let sym = unsafe { libc::dlsym(handle, sym_name.as_ptr()) };
    if sym.is_null() {
      return false;
    }
    type SendCmdFn = unsafe extern "C" fn(u32, *const c_void) -> u8;
    let send_cmd: SendCmdFn = unsafe { std::mem::transmute(sym) };
    unsafe { send_cmd(command, std::ptr::null()) != 0 }
  }
}

#[cfg(not(target_os = "macos"))]
mod stub {
  use super::MediaPause;

  #[derive(Default)]
  pub struct RealMediaPause;

  impl MediaPause for RealMediaPause {
    fn pause_if_playing(&self) -> bool {
      false
    }

    fn resume(&self) {}
  }
}

#[cfg(target_os = "macos")]
pub use macos::RealMediaPause;
#[cfg(not(target_os = "macos"))]
pub use stub::RealMediaPause;

pub fn is_playing_state(raw: &str) -> bool {
  raw.trim().eq_ignore_ascii_case("playing")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn recognizes_playing_state_case_insensitively() {
    assert!(is_playing_state("playing"));
    assert!(is_playing_state("  Playing\n"));
    assert!(!is_playing_state("paused"));
    assert!(!is_playing_state("stopped"));
    assert!(!is_playing_state(""));
  }
}
