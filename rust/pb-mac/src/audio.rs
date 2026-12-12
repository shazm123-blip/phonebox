//! Native macOS CoreAudio HAL master volume, mute, balance-preserving scaling, and demand-cached `AudioControl`.
//!
//! Direct port of `agent/PhoneBox.Agent/Unix/MacAudioProbe.cs` and `agent/PhoneBox.Agent/Unix/AudioControl.cs`
//! (macOS path) with zero `osascript` polling.

use std::collections::HashMap;
use std::ffi::CStr;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use serde::Serialize;

use crate::util::monotonic_ms;

// CoreAudio FourCC constants
const GLOBAL: u32 = 0x676c6f62; // 'glob'
const OUTPUT: u32 = 0x6f757470; // 'outp'
const DEFAULT_OUTPUT: u32 = 0x644f7574; // 'dOut'
const NAME: u32 = 0x6c6e616d; // 'lnam'
const VOLUME: u32 = 0x766f6c6d; // 'volm'
const MUTE: u32 = 0x6d757465; // 'mute'
const VIRTUAL_MAIN: u32 = 0x766d7663; // 'vmvc'
const AUDIO_SYSTEM_OBJECT: u32 = 1;
const CF_STRING_ENCODING_UTF8: u32 = 0x08000100;

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioObjectPropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

type AudioObjectPropertyListenerProc = unsafe extern "C" fn(
    in_object_id: u32,
    in_number_addresses: u32,
    in_addresses: *const AudioObjectPropertyAddress,
    in_client_data: *mut libc::c_void,
) -> i32;

unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        in_object_id: u32,
        in_address: *const AudioObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const libc::c_void,
        io_data_size: *mut u32,
        out_data: *mut libc::c_void,
    ) -> i32;

    fn AudioObjectSetPropertyData(
        in_object_id: u32,
        in_address: *const AudioObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const libc::c_void,
        in_data_size: u32,
        in_data: *const libc::c_void,
    ) -> i32;

    fn AudioObjectIsPropertySettable(
        in_object_id: u32,
        in_address: *const AudioObjectPropertyAddress,
        out_is_settable: *mut u8,
    ) -> i32;

    fn AudioObjectHasProperty(
        in_object_id: u32,
        in_address: *const AudioObjectPropertyAddress,
    ) -> u8;

    fn AudioObjectAddPropertyListener(
        in_object_id: u32,
        in_address: *const AudioObjectPropertyAddress,
        in_listener: AudioObjectPropertyListenerProc,
        in_client_data: *mut libc::c_void,
    ) -> i32;

    fn AudioObjectRemovePropertyListener(
        in_object_id: u32,
        in_address: *const AudioObjectPropertyAddress,
        in_listener: AudioObjectPropertyListenerProc,
        in_client_data: *mut libc::c_void,
    ) -> i32;

    fn CFStringGetCString(
        the_string: *const libc::c_void,
        buffer: *mut libc::c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> u8;

    fn CFRelease(cf: *const libc::c_void);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSnapshot {
    pub volume: i32,
    pub muted: bool,
    pub can_control: bool,
}

#[derive(Debug, Clone)]
pub struct SelectedOutputInfo {
    pub id: u32,
    pub name: String,
    pub volume: Option<i32>,
    pub muted: Option<bool>,
}

fn get_u32(id: u32, selector: u32, scope: u32, element: u32) -> Option<u32> {
    let addr = AudioObjectPropertyAddress {
        selector,
        scope,
        element,
    };
    let mut size = std::mem::size_of::<u32>() as u32;
    let mut val = 0u32;
    // SAFETY: `val` is a valid aligned u32 with matching `size`.
    let rc = unsafe {
        AudioObjectGetPropertyData(
            id,
            &addr,
            0,
            ptr::null(),
            &mut size,
            (&mut val as *mut u32).cast(),
        )
    };
    (rc == 0).then_some(val)
}

fn get_f32(id: u32, selector: u32, scope: u32, element: u32) -> Option<f32> {
    let addr = AudioObjectPropertyAddress {
        selector,
        scope,
        element,
    };
    let mut size = std::mem::size_of::<f32>() as u32;
    let mut val = 0.0f32;
    // SAFETY: `val` is a valid aligned f32 with matching `size`.
    let rc = unsafe {
        AudioObjectGetPropertyData(
            id,
            &addr,
            0,
            ptr::null(),
            &mut size,
            (&mut val as *mut f32).cast(),
        )
    };
    (rc == 0 && val.is_finite()).then_some(val)
}

fn set_f32(device: u32, selector: u32, element: u32, val: f32) -> bool {
    let addr = AudioObjectPropertyAddress {
        selector,
        scope: OUTPUT,
        element,
    };
    // SAFETY: `val` is valid for `size_of::<f32>()`.
    unsafe {
        AudioObjectSetPropertyData(
            device,
            &addr,
            0,
            ptr::null(),
            std::mem::size_of::<f32>() as u32,
            (&val as *const f32).cast(),
        ) == 0
    }
}

fn set_u32(device: u32, selector: u32, element: u32, val: u32) -> bool {
    let addr = AudioObjectPropertyAddress {
        selector,
        scope: OUTPUT,
        element,
    };
    // SAFETY: `val` is valid for `size_of::<u32>()`.
    unsafe {
        AudioObjectSetPropertyData(
            device,
            &addr,
            0,
            ptr::null(),
            std::mem::size_of::<u32>() as u32,
            (&val as *const u32).cast(),
        ) == 0
    }
}

fn has_property(device: u32, selector: u32, element: u32) -> bool {
    let addr = AudioObjectPropertyAddress {
        selector,
        scope: OUTPUT,
        element,
    };
    // SAFETY: CoreAudio checks property presence for valid address.
    unsafe { AudioObjectHasProperty(device, &addr) != 0 }
}

fn is_settable(device: u32, selector: u32, element: u32) -> bool {
    let addr = AudioObjectPropertyAddress {
        selector,
        scope: OUTPUT,
        element,
    };
    let mut settable = 0u8;
    // SAFETY: `settable` is valid 1-byte output.
    unsafe { AudioObjectIsPropertySettable(device, &addr, &mut settable) == 0 && settable != 0 }
}

fn device_name(device: u32) -> Option<String> {
    let addr = AudioObjectPropertyAddress {
        selector: NAME,
        scope: GLOBAL,
        element: 0,
    };
    let mut size = std::mem::size_of::<*const libc::c_void>() as u32;
    let mut cf_str: *const libc::c_void = ptr::null();
    // SAFETY: CoreAudio writes a retained CFStringRef into `cf_str`.
    let rc = unsafe {
        AudioObjectGetPropertyData(
            device,
            &addr,
            0,
            ptr::null(),
            &mut size,
            (&mut cf_str as *mut *const libc::c_void).cast(),
        )
    };
    if rc != 0 || cf_str.is_null() {
        return None;
    }
    let mut buf = [0u8; 512];
    // SAFETY: `cf_str` is a valid CFStringRef; released unconditionally right after reading.
    let ok = unsafe {
        let r = CFStringGetCString(
            cf_str,
            buf.as_mut_ptr().cast(),
            buf.len() as isize,
            CF_STRING_ENCODING_UTF8,
        );
        CFRelease(cf_str);
        r != 0
    };
    if !ok {
        return None;
    }
    CStr::from_bytes_until_nul(&buf)
        .ok()
        .and_then(|s| s.to_str().ok())
        .map(str::to_string)
}

/// The selected output's device id alone (one CoreAudio property read).
pub fn selected_output_id() -> Option<u32> {
    get_u32(AUDIO_SYSTEM_OBJECT, DEFAULT_OUTPUT, GLOBAL, 0).filter(|&id| id != 0)
}

/// Whether the device exposes writable volume + mute controls.
pub fn can_control(device: u32) -> bool {
    (is_settable(device, VOLUME, 0)
        || is_settable(device, VOLUME, 1)
        || is_settable(device, VOLUME, 2)
        || is_settable(device, VIRTUAL_MAIN, 0))
        && is_settable(device, MUTE, 0)
}

/// Reads the currently selected macOS audio output in-process via CoreAudio HAL.
pub fn selected_output() -> Option<SelectedOutputInfo> {
    let device = selected_output_id()?;
    let mut scalar =
        get_f32(device, VIRTUAL_MAIN, OUTPUT, 0).or_else(|| get_f32(device, VOLUME, OUTPUT, 0));
    if scalar.is_none() {
        let mut sum = 0.0f32;
        let mut count = 0u32;
        for ch in [1u32, 2u32] {
            if let Some(v) = get_f32(device, VOLUME, OUTPUT, ch) {
                sum += v;
                count += 1;
            }
        }
        if count > 0 {
            scalar = Some(sum / count as f32);
        }
    }
    let muted = get_u32(device, MUTE, OUTPUT, 0).map(|m| m != 0);
    let volume = scalar.map(|s| (s.clamp(0.0, 1.0) * 100.0).round() as i32);
    Some(SelectedOutputInfo {
        id: device,
        name: device_name(device).unwrap_or_default(),
        volume,
        muted,
    })
}

/// Balance-preserving per-channel scaling (`MacAudioProbe.ScaleChannels`).
pub fn scale_channels(current: &[f32], target: f32) -> Vec<f32> {
    if current.is_empty() {
        return Vec::new();
    }
    let avg = current.iter().copied().sum::<f32>() / current.len() as f32;
    if avg <= 0.0 {
        return vec![target; current.len()];
    }
    let factor = target / avg;
    let mut levels: Vec<f32> = current
        .iter()
        .map(|&c| (c * factor).clamp(0.0, 1.0))
        .collect();
    for _ in 0..levels.len() {
        let missing = target * levels.len() as f32 - levels.iter().copied().sum::<f32>();
        let open = levels.iter().filter(|&&l| l < 1.0).count();
        if missing <= 1e-6 || open == 0 {
            break;
        }
        let add = missing / open as f32;
        for l in &mut levels {
            if *l < 1.0 {
                *l = (*l + add).min(1.0);
            }
        }
    }
    levels
}

pub fn effective_level(written: &[f32]) -> i32 {
    if written.is_empty() {
        return 0;
    }
    let avg = (written.iter().copied().sum::<f32>() / written.len() as f32).clamp(0.0, 1.0);
    (avg * 100.0).round() as i32
}

pub fn unmuted(muted: Option<u32>, exists: Option<bool>, clear: impl FnOnce() -> bool) -> bool {
    match muted {
        Some(m) => m == 0 || clear(),
        None => exists == Some(false),
    }
}

/// Sets the selected output's volume (0–100) and unmutes it in-process via CoreAudio HAL.
pub fn set_volume_native(level: i32) -> Option<i32> {
    let device = selected_output_id()?;
    let clamped = level.clamp(0, 100);
    let value = clamped as f32 / 100.0;
    let mut ok = set_f32(device, VIRTUAL_MAIN, 0, value) || set_f32(device, VOLUME, 0, value);
    let mut reached = clamped;
    if !ok {
        let c1 = get_f32(device, VOLUME, OUTPUT, 1);
        let c2 = get_f32(device, VOLUME, OUTPUT, 2);
        let existing: Vec<f32> = [c1, c2].into_iter().flatten().collect();
        let targets = scale_channels(&existing, value);
        let mut idx = 0usize;
        let mut results = Vec::new();
        for (elem, cur) in [(1u32, c1), (2u32, c2)] {
            if cur.is_some() {
                results.push(set_f32(device, VOLUME, elem, targets[idx]));
                idx += 1;
            }
        }
        ok = !results.is_empty() && results.into_iter().all(|r| r);
        reached = effective_level(&targets);
    }
    if ok {
        let muted = get_u32(device, MUTE, OUTPUT, 0);
        let exists = Some(has_property(device, MUTE, 0));
        ok = unmuted(muted, exists, || set_u32(device, MUTE, 0, 0));
    }
    ok.then_some(reached)
}

/// Flips the selected output's mute in-process via CoreAudio HAL.
pub fn toggle_mute_native() -> bool {
    let Some(device) = selected_output_id() else {
        return false;
    };
    let Some(muted) = get_u32(device, MUTE, OUTPUT, 0) else {
        return false;
    };
    set_u32(device, MUTE, 0, if muted == 0 { 1 } else { 0 })
}

/// Reads the current master volume snapshot directly from CoreAudio HAL (0 subprocesses).
pub fn read_master_native() -> Option<AudioSnapshot> {
    let info = selected_output()?;
    let vol = info.volume?;
    Some(AudioSnapshot {
        volume: vol,
        muted: info.muted.unwrap_or(false),
        can_control: can_control(info.id),
    })
}

const MAX_AGE_MS: i64 = 900;
const EVENT_FALLBACK_MAX_AGE_MS: i64 = 30_000;
const SLOW_READ_MAX_AGE_MS: i64 = 10_000;
const FAILED_READ_CAP_MS: i64 = 300_000;

const DEVICE_LISTENER_ADDRS: [AudioObjectPropertyAddress; 5] = [
    AudioObjectPropertyAddress {
        selector: VIRTUAL_MAIN,
        scope: OUTPUT,
        element: 0,
    },
    AudioObjectPropertyAddress {
        selector: VOLUME,
        scope: OUTPUT,
        element: 0,
    },
    AudioObjectPropertyAddress {
        selector: VOLUME,
        scope: OUTPUT,
        element: 1,
    },
    AudioObjectPropertyAddress {
        selector: VOLUME,
        scope: OUTPUT,
        element: 2,
    },
    AudioObjectPropertyAddress {
        selector: MUTE,
        scope: OUTPUT,
        element: 0,
    },
];

const SYSTEM_DEFAULT_OUT_ADDR: AudioObjectPropertyAddress = AudioObjectPropertyAddress {
    selector: DEFAULT_OUTPUT,
    scope: GLOBAL,
    element: 0,
};

static AUDIO_LISTENERS: OnceLock<Mutex<HashMap<usize, Weak<AudioControl>>>> = OnceLock::new();
static NEXT_AUDIO_TOKEN: AtomicUsize = AtomicUsize::new(1);

fn listeners_registry() -> &'static Mutex<HashMap<usize, Weak<AudioControl>>> {
    AUDIO_LISTENERS.get_or_init(|| Mutex::new(HashMap::new()))
}

unsafe extern "C" fn coreaudio_property_listener(
    in_object_id: u32,
    _in_number_addresses: u32,
    _in_addresses: *const AudioObjectPropertyAddress,
    in_client_data: *mut libc::c_void,
) -> i32 {
    let token = in_client_data as usize;
    let target = listeners_registry()
        .lock()
        .ok()
        .and_then(|g| g.get(&token).and_then(Weak::upgrade));
    if let Some(ctrl) = target {
        ctrl.on_hal_event(in_object_id == AUDIO_SYSTEM_OBJECT);
    }
    0
}

/// Exponential backoff for uncontrollable outputs (`AudioControl.FailedReadMaxAgeMs`).
pub fn failed_read_max_age_ms(failures: i32) -> i64 {
    let shift = (failures - 1).clamp(0, 16) as u32;
    (SLOW_READ_MAX_AGE_MS << shift).min(FAILED_READ_CAP_MS)
}

struct AudioCache {
    last_output: Option<u32>,
    checked_at: Option<i64>,
    failures: i32,
    cached: Option<AudioSnapshot>,
    at: i64,
    generation: i64,
    seq: i64,
    written: i64,
    refreshing_gen: i64,
    registered_weak: bool,
    system_listener_ok: bool,
    attached_device: Option<u32>,
    device_listener_ok: bool,
}

impl Default for AudioCache {
    fn default() -> Self {
        Self {
            last_output: None,
            checked_at: None,
            failures: 0,
            cached: None,
            at: 0,
            generation: 0,
            seq: 0,
            written: 0,
            refreshing_gen: -1,
            registered_weak: false,
            system_listener_ok: false,
            attached_device: None,
            device_listener_ok: false,
        }
    }
}

/// Event-driven & demand-cached CoreAudio master volume controller (`Unix/AudioControl.cs`).
///
/// Never runs background timers while idle; on cold boot `snapshot()` returns `None` while triggering
/// a non-blocking CoreAudio refresh and attaching native `AudioObjectAddPropertyListener` callbacks
/// so volume/mute/output changes push immediately without per-second polling threads.
pub struct AudioControl {
    cache: Mutex<AudioCache>,
    control_gate: Mutex<()>,
    on_change: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    listener_token: usize,
    tokio_handle: Mutex<Option<tokio::runtime::Handle>>,
}

impl AudioControl {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            cache: Mutex::new(AudioCache::default()),
            control_gate: Mutex::new(()),
            on_change: Mutex::new(None),
            listener_token: NEXT_AUDIO_TOKEN.fetch_add(1, Ordering::Relaxed),
            tokio_handle: Mutex::new(None),
        })
    }

    pub fn set_on_change(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut slot) = self.on_change.lock() {
            *slot = Some(cb);
        }
    }

    fn capture_runtime_handle(&self) {
        if let Ok(handle) = tokio::runtime::Handle::try_current()
            && let Ok(mut slot) = self.tokio_handle.lock()
            && slot.is_none()
        {
            *slot = Some(handle);
        }
    }

    fn spawn_bg(&self, job: impl FnOnce() + Send + 'static) {
        let handle = tokio::runtime::Handle::try_current()
            .ok()
            .or_else(|| self.tokio_handle.lock().ok().and_then(|g| g.clone()));
        if let Some(h) = handle {
            h.spawn_blocking(job);
        } else {
            std::thread::spawn(job);
        }
    }

    fn sync_hal_listeners(self: &Arc<Self>, output: Option<u32>) {
        let token_ptr = self.listener_token as *mut libc::c_void;
        let (need_weak, need_sys, prev_dev) = {
            let mut st = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let need_weak = !st.registered_weak;
            if need_weak {
                st.registered_weak = true;
            }
            let need_sys = !st.system_listener_ok;
            let prev_dev = if st.attached_device != output {
                st.attached_device.take()
            } else {
                None
            };
            (need_weak, need_sys, prev_dev)
        };

        if need_weak && let Ok(mut reg) = listeners_registry().lock() {
            reg.insert(self.listener_token, Arc::downgrade(self));
        }

        if need_sys {
            // SAFETY: Registers process-safe token callback for default output device changes.
            let rc = unsafe {
                AudioObjectAddPropertyListener(
                    AUDIO_SYSTEM_OBJECT,
                    &SYSTEM_DEFAULT_OUT_ADDR,
                    coreaudio_property_listener,
                    token_ptr,
                )
            };
            if rc == 0 {
                let mut st = self.cache.lock().unwrap_or_else(|e| e.into_inner());
                st.system_listener_ok = true;
            }
        }

        if let Some(old_dev) = prev_dev {
            for addr in &DEVICE_LISTENER_ADDRS {
                // SAFETY: Removes previously registered property listener from old output device.
                unsafe {
                    let _ = AudioObjectRemovePropertyListener(
                        old_dev,
                        addr,
                        coreaudio_property_listener,
                        token_ptr,
                    );
                }
            }
            let mut st = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            st.device_listener_ok = false;
        }

        if let Some(dev) = output {
            let need_dev = {
                let st = self.cache.lock().unwrap_or_else(|e| e.into_inner());
                st.attached_device != Some(dev)
            };
            if need_dev {
                let mut any_ok = false;
                for addr in &DEVICE_LISTENER_ADDRS {
                    if has_property(dev, addr.selector, addr.element) {
                        // SAFETY: Registers token callback on valid output device property.
                        let rc = unsafe {
                            AudioObjectAddPropertyListener(
                                dev,
                                addr,
                                coreaudio_property_listener,
                                token_ptr,
                            )
                        };
                        if rc == 0 {
                            any_ok = true;
                        }
                    }
                }
                let mut st = self.cache.lock().unwrap_or_else(|e| e.into_inner());
                st.attached_device = Some(dev);
                st.device_listener_ok = any_ok;
            }
        }
    }

    fn on_hal_event(self: &Arc<Self>, default_output_changed: bool) {
        let now = monotonic_ms();
        let (ticket, generation) = {
            let mut st = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if st.refreshing_gen == st.generation && !default_output_changed {
                return;
            }
            st.checked_at = Some(now);
            st.refreshing_gen = st.generation;
            st.seq += 1;
            (st.seq, st.generation)
        };
        let this = Arc::clone(self);
        self.spawn_bg(move || {
            let output = selected_output_id();
            {
                let mut st = this.cache.lock().unwrap_or_else(|e| e.into_inner());
                if output != st.last_output {
                    st.last_output = output;
                    st.failures = 0;
                }
            }
            this.sync_hal_listeners(output);
            this.store(ticket, generation, read_master_native());
            let mut st = this.cache.lock().unwrap_or_else(|e| e.into_inner());
            if st.refreshing_gen == generation {
                st.refreshing_gen = -1;
            }
        });
    }

    fn notify_change(&self) {
        if let Ok(slot) = self.on_change.lock()
            && let Some(cb) = slot.as_ref()
        {
            cb();
        }
    }

    /// Returns the last cached reading without blocking, triggering a background refresh when stale.
    pub fn snapshot(self: &Arc<Self>) -> Option<AudioSnapshot> {
        self.capture_runtime_handle();
        let now = monotonic_ms();
        let (cached, ticket, generation) = {
            let mut st = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let max_age = if st.system_listener_ok
                && st.device_listener_ok
                && st.cached.is_some_and(|c| c.can_control)
            {
                EVENT_FALLBACK_MAX_AGE_MS
            } else {
                MAX_AGE_MS
            };
            if st.refreshing_gen == st.generation
                || st.checked_at.is_some_and(|at| now - at < max_age)
            {
                return st.cached;
            }
            st.checked_at = Some(now);
            st.refreshing_gen = st.generation;
            st.seq += 1;
            (st.cached, st.seq, st.generation)
        };
        // Even the first default-device lookup can block CoreAudio for tens of ms.
        let this = Arc::clone(self);
        self.spawn_bg(move || {
            let output = selected_output_id();
            this.sync_hal_listeners(output);
            {
                let mut st = this.cache.lock().unwrap_or_else(|e| e.into_inner());
                if st.generation != generation {
                    return;
                }
                let ttl = match st.cached {
                    Some(c) if c.can_control => 0,
                    Some(_) => SLOW_READ_MAX_AGE_MS,
                    None => failed_read_max_age_ms(st.failures),
                };
                if output == st.last_output && st.at != 0 && now - st.at < ttl {
                    st.refreshing_gen = -1;
                    return;
                }
                if output != st.last_output {
                    st.last_output = output;
                    st.failures = 0;
                }
            }
            this.store(ticket, generation, read_master_native());
            let mut st = this.cache.lock().unwrap_or_else(|e| e.into_inner());
            if st.refreshing_gen == generation {
                st.refreshing_gen = -1;
            }
        });
        cached
    }

    /// Returns a fresh reading synchronously (for `POST /api/volume` & `POST /api/media/volume`).
    pub fn current(&self) -> Option<AudioSnapshot> {
        let now = monotonic_ms();
        let (ticket, generation) = {
            let mut st = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if st.at != 0 && now - st.at < MAX_AGE_MS {
                return st.cached;
            }
            st.seq += 1;
            (st.seq, st.generation)
        };
        let s = read_master_native();
        self.store(ticket, generation, s);
        s
    }

    fn store(&self, ticket: i64, generation: i64, s: Option<AudioSnapshot>) {
        let changed = {
            let mut st = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if st.generation != generation || ticket <= st.written {
                return;
            }
            let changed = st.cached != s;
            st.written = ticket;
            st.cached = s;
            st.at = monotonic_ms();
            st.failures = if s.is_none() { st.failures + 1 } else { 0 };
            changed
        };
        if changed {
            self.notify_change();
        }
    }

    fn remember(&self, snap: AudioSnapshot) {
        let mut st = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        st.generation += 1;
        st.cached = Some(snap);
        st.at = monotonic_ms();
        st.failures = 0;
    }

    fn invalidate(&self) {
        let mut st = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        st.generation += 1;
        st.checked_at = None;
        st.at = 0;
    }

    pub fn can_control_now(&self) -> bool {
        selected_output_id().map(can_control).unwrap_or(false)
    }

    pub fn set_volume(&self, level: i32) -> bool {
        if !self.can_control_now() {
            return false;
        }
        let level = level.clamp(0, 100);
        let _guard = self.control_gate.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(reached) = set_volume_native(level) {
            self.remember(AudioSnapshot {
                volume: reached,
                muted: false,
                can_control: true,
            });
            self.notify_change();
            true
        } else {
            self.invalidate();
            false
        }
    }

    pub fn toggle_mute(&self) -> bool {
        if !self.can_control_now() {
            return false;
        }
        let _guard = self.control_gate.lock().unwrap_or_else(|e| e.into_inner());
        let before = self.current();
        if toggle_mute_native() {
            if let Some(prev) = before {
                self.remember(AudioSnapshot {
                    volume: prev.volume,
                    muted: !prev.muted,
                    can_control: true,
                });
            } else {
                self.invalidate();
            }
            self.notify_change();
            true
        } else {
            self.invalidate();
            false
        }
    }

    pub fn step(&self, delta: i32) -> bool {
        let Some(cur) = self.current() else {
            return false;
        };
        self.set_volume((cur.volume + delta).clamp(0, 100))
    }
}

impl Drop for AudioControl {
    fn drop(&mut self) {
        if let Ok(mut reg) = listeners_registry().lock() {
            reg.remove(&self.listener_token);
        }
        let token_ptr = self.listener_token as *mut libc::c_void;
        let (sys_ok, dev) = {
            let st = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            (st.system_listener_ok, st.attached_device)
        };
        if sys_ok {
            // SAFETY: Unregisters listener matching `AudioObjectAddPropertyListener`.
            unsafe {
                let _ = AudioObjectRemovePropertyListener(
                    AUDIO_SYSTEM_OBJECT,
                    &SYSTEM_DEFAULT_OUT_ADDR,
                    coreaudio_property_listener,
                    token_ptr,
                );
            }
        }
        if let Some(d) = dev {
            for addr in &DEVICE_LISTENER_ADDRS {
                // SAFETY: Unregisters listener from previously attached output device.
                unsafe {
                    let _ = AudioObjectRemovePropertyListener(
                        d,
                        addr,
                        coreaudio_property_listener,
                        token_ptr,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_channels_preserves_balance_and_redistributes_clip() {
        let scaled = scale_channels(&[0.2, 0.8], 0.5);
        assert!((scaled[0] - 0.2).abs() < 1e-4);
        assert!((scaled[1] - 0.8).abs() < 1e-4);

        let loud = scale_channels(&[0.2, 0.8], 0.9);
        assert!((loud[1] - 1.0).abs() < 1e-4);
        assert!((loud[0] - 0.8).abs() < 1e-4);
        assert_eq!(effective_level(&loud), 90);

        let from_zero = scale_channels(&[0.0, 0.0], 0.4);
        assert!((from_zero[0] - 0.4).abs() < 1e-4);
        assert!((from_zero[1] - 0.4).abs() < 1e-4);
    }

    #[test]
    fn unmuted_handles_existing_and_missing_mute_property() {
        assert!(unmuted(Some(0), Some(true), || panic!("should not clear")));
        assert!(unmuted(Some(1), Some(true), || true));
        assert!(!unmuted(Some(1), Some(true), || false));
        assert!(unmuted(None, Some(false), || false));
        assert!(!unmuted(None, Some(true), || true));
    }

    #[test]
    fn failed_read_backoff_matches_csharp() {
        assert_eq!(failed_read_max_age_ms(0), 10_000);
        assert_eq!(failed_read_max_age_ms(1), 10_000);
        assert_eq!(failed_read_max_age_ms(2), 20_000);
        assert_eq!(failed_read_max_age_ms(3), 40_000);
        assert_eq!(failed_read_max_age_ms(10), 300_000);
    }

    #[test]
    fn live_coreaudio_probe_runs_safely() {
        let _ = selected_output_id();
        let _ = selected_output();
        let ctrl = AudioControl::new();
        // Cold boot returns None without blocking (matches api-state-get.body)
        assert!(ctrl.snapshot().is_none());
    }
}
