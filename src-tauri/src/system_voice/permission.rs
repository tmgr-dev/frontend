use objc2::runtime::Bool;
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};

use super::insert;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mic {
  Granted,
  Denied,
  Undetermined,
}

impl Mic {
  pub fn code(self) -> &'static str {
    match self {
      Mic::Granted => "granted",
      Mic::Denied => "denied",
      Mic::Undetermined => "undetermined",
    }
  }
}

pub fn mic_status() -> Mic {
  let Some(audio) = (unsafe { AVMediaTypeAudio }) else { return Mic::Undetermined };
  match unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) } {
    AVAuthorizationStatus::Authorized => Mic::Granted,
    AVAuthorizationStatus::NotDetermined => Mic::Undetermined,
    _ => Mic::Denied,
  }
}

pub fn request_mic(on_done: impl Fn() + Send + Sync + 'static) {
  let Some(audio) = (unsafe { AVMediaTypeAudio }) else { return };
  let block = block2::RcBlock::new(move |_granted: Bool| on_done());
  unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &block) };
}

fn open_pane(pane: &str) {
  let _ = std::process::Command::new("/usr/bin/open")
    .arg(format!("x-apple.systempreferences:com.apple.preference.security?{pane}"))
    .spawn()
    .map(|mut child| std::thread::spawn(move || child.wait()));
}

pub fn request(kind: &str, on_done: impl Fn() + Send + Sync + 'static) -> Result<(), String> {
  match kind {
    "microphone" => match mic_status() {
      Mic::Undetermined => request_mic(on_done),
      Mic::Denied => open_pane("Privacy_Microphone"),
      Mic::Granted => {}
    },
    "accessibility" => {
      if !insert::request_accessibility() && !insert::accessibility_trusted() {
        open_pane("Privacy_Accessibility");
      }
    }
    other => return Err(format!("unknown permission: {other}")),
  }
  Ok(())
}
