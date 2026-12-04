use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, Message};
use objc2_core_audio::{
  kAudioAggregateDeviceIsPrivateKey, kAudioAggregateDeviceMainSubDeviceKey, kAudioAggregateDeviceNameKey,
  kAudioAggregateDeviceSubDeviceListKey, kAudioAggregateDeviceTapAutoStartKey, kAudioAggregateDeviceTapListKey,
  kAudioAggregateDeviceUIDKey, kAudioDevicePropertyDeviceUID, kAudioHardwarePropertyDefaultOutputDevice,
  kAudioHardwarePropertyTranslatePIDToProcessObject, kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal,
  kAudioObjectSystemObject, kAudioSubDeviceUIDKey, kAudioSubTapDriftCompensationKey, kAudioSubTapUIDKey,
  kAudioTapPropertyFormat, AudioDeviceCreateIOProcID, AudioDeviceDestroyIOProcID, AudioDeviceIOProcID,
  AudioDeviceStart, AudioDeviceStop, AudioHardwareCreateAggregateDevice, AudioHardwareDestroyAggregateDevice,
  AudioObjectGetPropertyData, AudioObjectID, AudioObjectPropertyAddress, CATapDescription,
};
use objc2_core_audio_types::{
  kAudioFormatFlagIsFloat, kAudioFormatFlagIsNonInterleaved, kAudioFormatFlagIsSignedInteger, AudioBuffer,
  AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp, AudioTimeStampFlags,
};
use objc2_core_foundation::{CFDictionary, CFRetained, CFString};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSOperatingSystemVersion, NSProcessInfo, NSString, NSUUID};

use super::super::clock::{ticks_to_ns, Clock};
use super::super::mix::{mix_interleaved, mix_planar, Sample32};
use super::super::pipeline::LaneTx;
use super::super::CaptureError;
use super::host_now_ns;

type OsStatus = i32;
type CreateTapFn = unsafe extern "C-unwind" fn(Option<&CATapDescription>, *mut AudioObjectID) -> OsStatus;
type DestroyTapFn = unsafe extern "C-unwind" fn(AudioObjectID) -> OsStatus;

const STALE_NS: u64 = 4_000_000_000;
const MAX_PLANES: usize = 8;
const SCRATCH_FRAMES: usize = 1 << 15;
const UNKNOWN: AudioObjectID = 0;

struct TapApi {
  create: CreateTapFn,
  destroy: DestroyTapFn,
}

fn api() -> Option<&'static TapApi> {
  static API: OnceLock<Option<TapApi>> = OnceLock::new();
  API
    .get_or_init(|| unsafe {
      let create = libc::dlsym(libc::RTLD_DEFAULT, c"AudioHardwareCreateProcessTap".as_ptr());
      let destroy = libc::dlsym(libc::RTLD_DEFAULT, c"AudioHardwareDestroyProcessTap".as_ptr());
      if create.is_null() || destroy.is_null() {
        return None;
      }
      Some(TapApi {
        create: std::mem::transmute::<*mut c_void, CreateTapFn>(create),
        destroy: std::mem::transmute::<*mut c_void, DestroyTapFn>(destroy),
      })
    })
    .as_ref()
}

pub fn supported() -> bool {
  let version = NSOperatingSystemVersion {
    majorVersion: 14,
    minorVersion: 2,
    patchVersion: 0,
  };
  NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(version) && api().is_some()
}

fn fourcc(status: OsStatus) -> String {
  let bytes = (status as u32).to_be_bytes();
  if bytes.iter().all(|b| b.is_ascii_graphic()) {
    format!("{status} '{}'", String::from_utf8_lossy(&bytes))
  } else {
    status.to_string()
  }
}

fn check(what: &str, status: OsStatus) -> Result<(), CaptureError> {
  if status == 0 {
    Ok(())
  } else {
    Err(CaptureError::Device(format!(
      "{what} failed (OSStatus {})",
      fourcc(status)
    )))
  }
}

fn address(selector: u32) -> AudioObjectPropertyAddress {
  AudioObjectPropertyAddress {
    mSelector: selector,
    mScope: kAudioObjectPropertyScopeGlobal,
    mElement: kAudioObjectPropertyElementMain,
  }
}

unsafe fn get_property<T: Copy>(
  object: AudioObjectID,
  selector: u32,
  qualifier: *const c_void,
  qualifier_size: u32,
) -> Result<T, OsStatus> {
  let mut addr = address(selector);
  let mut size = std::mem::size_of::<T>() as u32;
  let mut value: T = unsafe { std::mem::zeroed() };
  let status = unsafe {
    AudioObjectGetPropertyData(
      object,
      NonNull::from(&mut addr),
      qualifier_size,
      qualifier,
      NonNull::from(&mut size),
      NonNull::from(&mut value).cast(),
    )
  };
  if status == 0 {
    Ok(value)
  } else {
    Err(status)
  }
}

const SYSTEM_OBJECT: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;

fn default_output_device() -> Result<AudioObjectID, CaptureError> {
  let id = unsafe {
    get_property::<AudioObjectID>(
      SYSTEM_OBJECT,
      kAudioHardwarePropertyDefaultOutputDevice,
      std::ptr::null(),
      0,
    )
  }
  .map_err(|s| CaptureError::Device(format!("default output device unavailable (OSStatus {})", fourcc(s))))?;
  if id == UNKNOWN {
    return Err(CaptureError::Device("no output device".to_owned()));
  }
  Ok(id)
}

fn device_uid(device: AudioObjectID) -> Result<String, CaptureError> {
  let raw = unsafe { get_property::<*mut CFString>(device, kAudioDevicePropertyDeviceUID, std::ptr::null(), 0) }
    .map_err(|s| CaptureError::Device(format!("output device UID unavailable (OSStatus {})", fourcc(s))))?;
  let ptr = NonNull::new(raw).ok_or_else(|| CaptureError::Device("output device has no UID".to_owned()))?;
  let uid = unsafe { CFRetained::from_raw(ptr) };
  Ok(uid.to_string())
}

fn own_process_object() -> Option<AudioObjectID> {
  let pid = std::process::id() as i32;
  let object = unsafe {
    get_property::<AudioObjectID>(
      SYSTEM_OBJECT,
      kAudioHardwarePropertyTranslatePIDToProcessObject,
      (&pid as *const i32).cast(),
      std::mem::size_of::<i32>() as u32,
    )
  }
  .ok()?;
  (object != UNKNOWN).then_some(object)
}

#[derive(Clone, Copy)]
enum Kind {
  F32,
  I16,
  I32,
}

#[derive(Clone, Copy)]
struct Format {
  rate: u32,
  kind: Kind,
  interleaved: bool,
}

fn parse_format(asbd: &AudioStreamBasicDescription) -> Result<Format, CaptureError> {
  let float = asbd.mFormatFlags & kAudioFormatFlagIsFloat != 0;
  let signed = asbd.mFormatFlags & kAudioFormatFlagIsSignedInteger != 0;
  let kind = match (float, signed, asbd.mBitsPerChannel) {
    (true, _, 32) => Kind::F32,
    (false, true, 16) => Kind::I16,
    (false, true, 32) => Kind::I32,
    _ => {
      return Err(CaptureError::Device(format!(
        "unsupported tap format flags={:#x} bits={}",
        asbd.mFormatFlags, asbd.mBitsPerChannel
      )))
    }
  };
  let rate = asbd.mSampleRate.round();
  if !(8_000.0..=384_000.0).contains(&rate) {
    return Err(CaptureError::Device(format!(
      "unsupported tap sample rate {}",
      asbd.mSampleRate
    )));
  }
  Ok(Format {
    rate: rate as u32,
    kind,
    interleaved: asbd.mFormatFlags & kAudioFormatFlagIsNonInterleaved == 0,
  })
}

struct TapCtx {
  tx: LaneTx,
  clock: Clock,
  format: Format,
  scratch: Vec<f32>,
  timebase: (u32, u32),
  last_callback_ns: Arc<AtomicU64>,
}

fn buffer_slice<T>(buffer: &AudioBuffer) -> Option<&[T]> {
  if buffer.mData.is_null() || !(buffer.mData as usize).is_multiple_of(std::mem::align_of::<T>()) {
    return None;
  }
  let len = buffer.mDataByteSize as usize / std::mem::size_of::<T>();
  Some(unsafe { std::slice::from_raw_parts(buffer.mData as *const T, len) })
}

fn mix_buffers<T: Sample32>(buffers: &[AudioBuffer], interleaved: bool, out: &mut Vec<f32>) {
  if interleaved {
    if let Some(first) = buffers.first() {
      if let Some(data) = buffer_slice::<T>(first) {
        mix_interleaved(data, first.mNumberChannels.max(1) as usize, out);
      }
    }
    return;
  }
  let mut planes: [&[T]; MAX_PLANES] = [&[]; MAX_PLANES];
  let mut count = 0;
  for buffer in buffers.iter().take(MAX_PLANES) {
    if let Some(data) = buffer_slice::<T>(buffer) {
      planes[count] = data;
      count += 1;
    }
  }
  mix_planar(&planes[..count], out);
}

impl TapCtx {
  fn handle(&mut self, input: &AudioBufferList, time: &AudioTimeStamp) {
    self.last_callback_ns.store(host_now_ns(), Ordering::Relaxed);
    let host_ns = if time.mFlags.contains(AudioTimeStampFlags::HostTimeValid) {
      ticks_to_ns(time.mHostTime, self.timebase.0, self.timebase.1)
    } else {
      host_now_ns()
    };
    let buffers = unsafe { std::slice::from_raw_parts(input.mBuffers.as_ptr(), input.mNumberBuffers as usize) };
    self.scratch.clear();
    match self.format.kind {
      Kind::F32 => mix_buffers::<f32>(buffers, self.format.interleaved, &mut self.scratch),
      Kind::I16 => mix_buffers::<i16>(buffers, self.format.interleaved, &mut self.scratch),
      Kind::I32 => mix_buffers::<i32>(buffers, self.format.interleaved, &mut self.scratch),
    }
    self
      .tx
      .push(self.clock.rel_ns(host_ns), self.format.rate, &self.scratch);
  }
}

unsafe extern "C-unwind" fn io_proc(
  _device: AudioObjectID,
  _now: NonNull<AudioTimeStamp>,
  input: NonNull<AudioBufferList>,
  input_time: NonNull<AudioTimeStamp>,
  _output: NonNull<AudioBufferList>,
  _output_time: NonNull<AudioTimeStamp>,
  client: *mut c_void,
) -> OsStatus {
  let ctx = unsafe { &mut *client.cast::<TapCtx>() };
  let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
    ctx.handle(input.as_ref(), input_time.as_ref())
  }));
  0
}

pub struct TapCapture {
  tap: AudioObjectID,
  aggregate: AudioObjectID,
  io_proc: AudioDeviceIOProcID,
  ctx: *mut TapCtx,
  output_device: AudioObjectID,
  last_callback_ns: Arc<AtomicU64>,
}

fn as_object<T: Message>(value: &Retained<T>) -> &AnyObject {
  unsafe { &*Retained::as_ptr(value).cast::<AnyObject>() }
}

fn ns(value: &str) -> Retained<NSString> {
  NSString::from_str(value)
}

fn key(value: &std::ffi::CStr) -> Retained<NSString> {
  ns(value.to_str().unwrap_or_default())
}

impl TapCapture {
  pub fn start(clock: Clock, tx: LaneTx) -> Result<Self, CaptureError> {
    let api = api().ok_or_else(|| CaptureError::Unsupported("system audio capture needs macOS 14.2".to_owned()))?;
    let output_device = default_output_device()?;
    let output_uid = device_uid(output_device)?;

    let excluded: Vec<Retained<NSNumber>> = own_process_object().into_iter().map(NSNumber::new_u32).collect();
    let excluded = NSArray::from_retained_slice(&excluded);
    let description = unsafe {
      let description = CATapDescription::initMonoGlobalTapButExcludeProcesses(CATapDescription::alloc(), &excluded);
      description.setPrivate(true);
      description.setName(&ns("TMGR meeting recorder"));
      description
    };
    let tap_uuid = unsafe { description.UUID() }.UUIDString();

    let last_callback_ns = Arc::new(AtomicU64::new(0));
    let mut this = Self {
      tap: UNKNOWN,
      aggregate: UNKNOWN,
      io_proc: None,
      ctx: std::ptr::null_mut(),
      output_device,
      last_callback_ns: last_callback_ns.clone(),
    };

    let mut tap_id: AudioObjectID = UNKNOWN;
    check("create process tap", unsafe {
      (api.create)(Some(&description), &mut tap_id)
    })?;
    this.tap = tap_id;

    let asbd =
      unsafe { get_property::<AudioStreamBasicDescription>(tap_id, kAudioTapPropertyFormat, std::ptr::null(), 0) }
        .map_err(|s| CaptureError::Device(format!("tap format unavailable (OSStatus {})", fourcc(s))))?;
    let format = parse_format(&asbd)?;

    let tap_entry = NSDictionary::<NSString, AnyObject>::from_slices(
      &[&*key(kAudioSubTapUIDKey), &*key(kAudioSubTapDriftCompensationKey)],
      &[as_object(&tap_uuid), as_object(&NSNumber::new_bool(true))],
    );
    let sub_entry =
      NSDictionary::<NSString, AnyObject>::from_slices(&[&*key(kAudioSubDeviceUIDKey)], &[as_object(&ns(&output_uid))]);
    let taps = NSArray::<AnyObject>::from_slice(&[as_object(&tap_entry)]);
    let subs = NSArray::<AnyObject>::from_slice(&[as_object(&sub_entry)]);
    let aggregate_uid = NSUUID::UUID().UUIDString();
    let description_dict = NSDictionary::<NSString, AnyObject>::from_slices(
      &[
        &*key(kAudioAggregateDeviceUIDKey),
        &*key(kAudioAggregateDeviceNameKey),
        &*key(kAudioAggregateDeviceMainSubDeviceKey),
        &*key(kAudioAggregateDeviceIsPrivateKey),
        &*key(kAudioAggregateDeviceTapAutoStartKey),
        &*key(kAudioAggregateDeviceSubDeviceListKey),
        &*key(kAudioAggregateDeviceTapListKey),
      ],
      &[
        as_object(&aggregate_uid),
        as_object(&ns("TMGR meeting recorder tap")),
        as_object(&ns(&output_uid)),
        as_object(&NSNumber::new_bool(true)),
        as_object(&NSNumber::new_bool(true)),
        as_object(&subs),
        as_object(&taps),
      ],
    );
    let cf_dict = unsafe { &*Retained::as_ptr(&description_dict).cast::<CFDictionary>() };
    let mut aggregate_id: AudioObjectID = UNKNOWN;
    check("create aggregate device", unsafe {
      AudioHardwareCreateAggregateDevice(cf_dict, NonNull::from(&mut aggregate_id))
    })?;
    this.aggregate = aggregate_id;

    let ctx = Box::new(TapCtx {
      tx,
      clock,
      format,
      scratch: Vec::with_capacity(SCRATCH_FRAMES),
      timebase: super::timebase_pair(),
      last_callback_ns,
    });
    this.ctx = Box::into_raw(ctx);
    let mut proc_id: AudioDeviceIOProcID = None;
    check("create IO proc", unsafe {
      AudioDeviceCreateIOProcID(
        aggregate_id,
        Some(io_proc),
        this.ctx.cast(),
        NonNull::from(&mut proc_id),
      )
    })?;
    this.io_proc = proc_id;
    check("start aggregate device", unsafe {
      AudioDeviceStart(aggregate_id, proc_id)
    })?;
    log::info!(
      "[recorder] system audio tap started rate={} kind={} interleaved={}",
      format.rate,
      match format.kind {
        Kind::F32 => "f32",
        Kind::I16 => "i16",
        Kind::I32 => "i32",
      },
      format.interleaved
    );
    Ok(this)
  }

  pub fn output_changed(&self) -> bool {
    default_output_device().is_ok_and(|d| d != self.output_device)
  }

  pub fn has_audio(&self) -> bool {
    self.last_callback_ns.load(Ordering::Relaxed) != 0
  }

  pub fn stale(&self) -> bool {
    let last = self.last_callback_ns.load(Ordering::Relaxed);
    last != 0 && host_now_ns().saturating_sub(last) > STALE_NS
  }

  pub fn needs_restart(&self) -> bool {
    self.output_changed() || self.stale()
  }
}

impl Drop for TapCapture {
  fn drop(&mut self) {
    unsafe {
      if self.aggregate != UNKNOWN {
        if self.io_proc.is_some() {
          AudioDeviceStop(self.aggregate, self.io_proc);
          AudioDeviceDestroyIOProcID(self.aggregate, self.io_proc);
        }
        AudioHardwareDestroyAggregateDevice(self.aggregate);
      }
      if self.tap != UNKNOWN {
        if let Some(api) = api() {
          (api.destroy)(self.tap);
        }
      }
      if !self.ctx.is_null() {
        drop(Box::from_raw(self.ctx));
      }
    }
  }
}
