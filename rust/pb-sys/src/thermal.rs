//! Rootless macOS thermal, fan, power, per-core CPU, DVFS frequency, memory, and disk I/O monitor.
//!
//! Uses direct Mach, `sysctl`, IOKit (`AppleSMC`, `AppleSmartBattery`, `IOBlockStorageDriver`,
//! `pmgr`), and dynamically loaded `libIOReport.dylib`. Zero subprocesses, zero root privileges,
//! and zero wakeups while idle (demand-driven via `tokio::sync::Notify`).

use std::collections::VecDeque;
use std::ffi::{CStr, c_char, c_void};
use std::ptr;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::sync::Notify;

use crate::cpu_mem::{self, MemoryBreakdown, round1};
use crate::disks::{self, DiskInfo};
use crate::gpu;
use crate::net::NetworkRateSampler;
use crate::procs::ProcessMonitor;
use crate::smc::{AppleSmc, FanReading, SmcThermalReading};

const SAMPLE_INTERVAL_SECS: u64 = 2;
const IDLE_SLEEP_WINDOW_MS: i64 = 25_000;
const MAX_HISTORY_POINTS: usize = 1800; // 1800 * 2s = 60 minutes (1h)
const SERIES_TARGET_POINTS: usize = 60;
const NET_MATRIX_LEN: usize = 24;
const GPU_SPARK_LEN: usize = 48;
const DISK_WAVE_LEN: usize = 32;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CF_NUMBER_SINT64_TYPE: isize = 4;
const K_CF_NUMBER_FLOAT64_TYPE: isize = 13;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> u32;
    fn IOServiceGetMatchingServices(
        main_port: u32,
        matching: *mut c_void,
        existing: *mut u32,
    ) -> i32;
    fn IOIteratorNext(iterator: u32) -> u32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IORegistryEntryGetName(entry: u32, name: *mut c_char) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: *const c_void,
        allocator: *const c_void,
        options: u32,
    ) -> *const c_void;
    fn IORegistryEntryCreateCFProperties(
        entry: u32,
        properties: *mut *const c_void,
        allocator: *const c_void,
        options: u32,
    ) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const c_char,
        encoding: u32,
    ) -> *const c_void;
    fn CFStringGetCString(
        the_string: *const c_void,
        buffer: *mut u8,
        buffer_size: isize,
        encoding: u32,
    ) -> u8;
    fn CFGetTypeID(cf: *const c_void) -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFBooleanGetValue(boolean: *const c_void) -> u8;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberIsFloatType(number: *const c_void) -> u8;
    fn CFNumberGetValue(number: *const c_void, the_type: isize, value_ptr: *mut c_void) -> u8;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFDictionaryGetValue(the_dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFDictionaryCreateMutableCopy(
        alloc: *const c_void,
        capacity: isize,
        the_dict: *const c_void,
    ) -> *mut c_void;
    fn CFDataGetTypeID() -> usize;
    fn CFDataGetLength(the_data: *const c_void) -> isize;
    fn CFDataGetBytePtr(the_data: *const c_void) -> *const u8;
    fn CFArrayGetCount(the_array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(the_array: *const c_void, idx: isize) -> *const c_void;
    fn CFRelease(cf: *const c_void);
}

struct CfOwned(*const c_void);

impl CfOwned {
    fn new(ptr: *const c_void) -> Option<Self> {
        (!ptr.is_null()).then_some(Self(ptr))
    }
    fn as_ptr(&self) -> *const c_void {
        self.0
    }
}

impl Drop for CfOwned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: owns a retained CoreFoundation object.
            unsafe { CFRelease(self.0) };
        }
    }
}

struct IoOwned(u32);

impl IoOwned {
    fn new(handle: u32) -> Option<Self> {
        (handle != 0).then_some(Self(handle))
    }
    fn raw(&self) -> u32 {
        self.0
    }
}

impl Drop for IoOwned {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: owns an `io_object_t` reference from IOKit.
            unsafe { IOObjectRelease(self.0) };
        }
    }
}

fn cf_str(s: &CStr) -> Option<CfOwned> {
    // SAFETY: `s` is a valid NUL-terminated UTF-8 string.
    CfOwned::new(unsafe {
        CFStringCreateWithCString(ptr::null(), s.as_ptr(), K_CF_STRING_ENCODING_UTF8)
    })
}

fn cf_to_string(ptr: *const c_void) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut buf = [0u8; 256];
    // SAFETY: `buf` has 256 writable bytes; `ptr` is a non-null CFString.
    let ok = unsafe {
        CFStringGetCString(
            ptr,
            buf.as_mut_ptr(),
            buf.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
        )
    };
    if ok == 0 {
        return None;
    }
    Some(crate::cpu_mem::c_str_from_bytes(&buf))
}

fn cf_num_i64(ptr: *const c_void) -> Option<i64> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: checks CoreFoundation runtime type before reading `i64`.
    unsafe {
        if CFGetTypeID(ptr) != CFNumberGetTypeID() {
            return None;
        }
        let mut v: i64 = 0;
        if CFNumberGetValue(ptr, K_CF_NUMBER_SINT64_TYPE, (&mut v as *mut i64).cast()) != 0 {
            Some(v)
        } else {
            None
        }
    }
}

fn cf_num_f64(ptr: *const c_void) -> Option<f64> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: checks CoreFoundation runtime type before reading numeric value.
    unsafe {
        if CFGetTypeID(ptr) != CFNumberGetTypeID() {
            return None;
        }
        if CFNumberIsFloatType(ptr) != 0 {
            let mut v: f64 = 0.0;
            if CFNumberGetValue(ptr, K_CF_NUMBER_FLOAT64_TYPE, (&mut v as *mut f64).cast()) != 0 {
                return Some(v);
            }
        }
        cf_num_i64(ptr).map(|v| v as f64)
    }
}

fn cf_bool(ptr: *const c_void) -> Option<bool> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: checks CoreFoundation runtime type before calling `CFBooleanGetValue`.
    unsafe {
        if CFGetTypeID(ptr) == CFBooleanGetTypeID() {
            Some(CFBooleanGetValue(ptr) != 0)
        } else {
            cf_num_i64(ptr).map(|v| v != 0)
        }
    }
}

struct ThermalCfKeys {
    battery_installed: usize,
    current_capacity: usize,
    max_capacity: usize,
    external_connected: usize,
    is_charging: usize,
    fully_charged: usize,
    temperature: usize,
    adapter_details: usize,
    watts: usize,
    power_telemetry_data: usize,
    system_power_in: usize,
    system_load: usize,
    battery_power: usize,
    statistics: usize,
    bytes_read: usize,
    bytes_write: usize,
    ioreport_channels: usize,
}

fn static_cf_key(s: &CStr) -> usize {
    // SAFETY: static immutable CFString cached for process lifetime.
    unsafe {
        CFStringCreateWithCString(ptr::null(), s.as_ptr(), K_CF_STRING_ENCODING_UTF8) as usize
    }
}

fn cf_keys() -> &'static ThermalCfKeys {
    static KEYS: OnceLock<ThermalCfKeys> = OnceLock::new();
    KEYS.get_or_init(|| ThermalCfKeys {
        battery_installed: static_cf_key(c"BatteryInstalled"),
        current_capacity: static_cf_key(c"CurrentCapacity"),
        max_capacity: static_cf_key(c"MaxCapacity"),
        external_connected: static_cf_key(c"ExternalConnected"),
        is_charging: static_cf_key(c"IsCharging"),
        fully_charged: static_cf_key(c"FullyCharged"),
        temperature: static_cf_key(c"Temperature"),
        adapter_details: static_cf_key(c"AdapterDetails"),
        watts: static_cf_key(c"Watts"),
        power_telemetry_data: static_cf_key(c"PowerTelemetryData"),
        system_power_in: static_cf_key(c"SystemPowerIn"),
        system_load: static_cf_key(c"SystemLoad"),
        battery_power: static_cf_key(c"BatteryPower"),
        statistics: static_cf_key(c"Statistics"),
        bytes_read: static_cf_key(c"Bytes (Read)"),
        bytes_write: static_cf_key(c"Bytes (Write)"),
        ioreport_channels: static_cf_key(c"IOReportChannels"),
    })
}

fn cf_dict_val_key(dict: *const c_void, key: usize) -> *const c_void {
    if dict.is_null() || key == 0 {
        return ptr::null();
    }
    // SAFETY: checks `dict` is a CFDictionary before querying cached static CFString key.
    unsafe {
        if CFGetTypeID(dict) != CFDictionaryGetTypeID() {
            return ptr::null();
        }
        CFDictionaryGetValue(dict, key as *const c_void)
    }
}

fn io_prop_key(entry: u32, key: usize) -> Option<CfOwned> {
    if key == 0 {
        return None;
    }
    // SAFETY: `entry` is a valid IOKit registry entry and `key` is a static CFString.
    CfOwned::new(unsafe {
        IORegistryEntryCreateCFProperty(entry, key as *const c_void, ptr::null(), 0)
    })
}

fn io_prop(entry: u32, key: &CStr) -> Option<CfOwned> {
    let k = cf_str(key)?;
    // SAFETY: `entry` is a valid IOKit registry entry and `k` is a CFString.
    CfOwned::new(unsafe { IORegistryEntryCreateCFProperty(entry, k.as_ptr(), ptr::null(), 0) })
}

fn io_all_props(entry: u32) -> Option<CfOwned> {
    let mut dict: *const c_void = ptr::null();
    // SAFETY: populates `dict` with a retained CFMutableDictionary on `KERN_SUCCESS` (0).
    let rc = unsafe { IORegistryEntryCreateCFProperties(entry, &mut dict, ptr::null(), 0) };
    if rc != 0 {
        return None;
    }
    CfOwned::new(dict)
}

// ---------------------------------------------------------------------------
// Battery & Power (IOKit `AppleSmartBattery`, single-IPC property snapshot)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default)]
struct BatteryPowerSample {
    has_battery: bool,
    battery_pct: Option<f64>,
    external_connected: bool,
    is_charging: bool,
    fully_charged: bool,
    battery_temp_c: Option<f64>,
    system_power_in_w: Option<f64>,
    system_load_w: Option<f64>,
    battery_power_w: Option<f64>,
    adapter_rated_w: Option<f64>,
}

#[derive(Default)]
struct BatteryPowerReader {
    service: Option<IoOwned>,
    unavailable: bool,
}

impl BatteryPowerReader {
    fn open_service() -> Option<IoOwned> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        // SAFETY: `IOServiceMatching` dictionary is consumed by `IOServiceGetMatchingService`.
        let matching = unsafe { IOServiceMatching(c"AppleSmartBattery".as_ptr()) };
        if matching.is_null() {
            return None;
        }
        IoOwned::new(unsafe { IOServiceGetMatchingService(0, matching) })
    }

    fn read(&mut self) -> BatteryPowerSample {
        if !cfg!(target_os = "macos") || self.unavailable {
            return BatteryPowerSample::default();
        }
        if self.service.is_none() {
            self.service = Self::open_service();
            if self.service.is_none() {
                self.unavailable = true;
                return BatteryPowerSample::default();
            }
        }
        let props = match self.service.as_ref().and_then(|s| io_all_props(s.raw())) {
            Some(p) => p,
            None => {
                // Reopen once in case the IOKit service entry was refreshed across sleep/wake.
                self.service = Self::open_service();
                match self.service.as_ref().and_then(|s| io_all_props(s.raw())) {
                    Some(p) => p,
                    None => return BatteryPowerSample::default(),
                }
            }
        };
        parse_battery_props(props.as_ptr())
    }
}

fn parse_battery_props(dict: *const c_void) -> BatteryPowerSample {
    let k = cf_keys();
    let installed = cf_bool(cf_dict_val_key(dict, k.battery_installed)).unwrap_or(true);
    if !installed {
        return BatteryPowerSample::default();
    }
    let current = cf_num_f64(cf_dict_val_key(dict, k.current_capacity));
    let max_cap = cf_num_f64(cf_dict_val_key(dict, k.max_capacity)).unwrap_or(100.0);
    let battery_pct = current.map(|c| {
        if max_cap > 0.0 {
            round1(((c / max_cap) * 100.0).clamp(0.0, 100.0))
        } else {
            round1(c.clamp(0.0, 100.0))
        }
    });
    let external_connected = cf_bool(cf_dict_val_key(dict, k.external_connected)).unwrap_or(false);
    let is_charging = cf_bool(cf_dict_val_key(dict, k.is_charging)).unwrap_or(false);
    let fully_charged = cf_bool(cf_dict_val_key(dict, k.fully_charged)).unwrap_or(false);
    let battery_temp_c = cf_num_f64(cf_dict_val_key(dict, k.temperature)).and_then(|raw| {
        // AppleSmartBattery reports centi-Celsius (e.g. 2620 => 26.2°C) on Apple Silicon.
        let c = if raw > 2000.0 && raw < 4500.0 {
            raw / 100.0
        } else if raw > 10.0 && raw < 90.0 {
            raw
        } else {
            return None;
        };
        (c > 5.0 && c < 85.0).then(|| round1(c))
    });

    let adapter_dict = cf_dict_val_key(dict, k.adapter_details);
    let adapter_rated_w = cf_num_f64(cf_dict_val_key(adapter_dict, k.watts))
        .filter(|w| w.is_finite() && *w > 0.0 && *w <= 500.0)
        .map(round1);

    let mut system_power_in_w = None;
    let mut system_load_w = None;
    let mut battery_power_w = None;
    let telem = cf_dict_val_key(dict, k.power_telemetry_data);
    if !telem.is_null() {
        system_power_in_w = cf_num_i64(cf_dict_val_key(telem, k.system_power_in))
            .filter(|&mw| (0..=500_000).contains(&mw))
            .map(|mw| round1((mw as f64) / 1000.0));
        system_load_w = cf_num_i64(cf_dict_val_key(telem, k.system_load))
            .filter(|&mw| (0..=500_000).contains(&mw))
            .map(|mw| round1((mw as f64) / 1000.0));
        battery_power_w = cf_num_i64(cf_dict_val_key(telem, k.battery_power))
            .filter(|&mw| (-300_000..=300_000).contains(&mw))
            .map(|mw| round1((mw as f64) / 1000.0));
    }

    BatteryPowerSample {
        has_battery: true,
        battery_pct,
        external_connected,
        is_charging,
        fully_charged,
        battery_temp_c,
        system_power_in_w,
        system_load_w,
        battery_power_w,
        adapter_rated_w,
    }
}

// ---------------------------------------------------------------------------
// Disk I/O (`IOBlockStorageDriver` Statistics)
// ---------------------------------------------------------------------------

fn read_disk_io_totals() -> (u64, u64) {
    if !cfg!(target_os = "macos") {
        return (0, 0);
    }
    // SAFETY: `IOServiceMatching` dictionary is consumed by `IOServiceGetMatchingServices`.
    let matching = unsafe { IOServiceMatching(c"IOBlockStorageDriver".as_ptr()) };
    if matching.is_null() {
        return (0, 0);
    }
    let mut iter: u32 = 0;
    let rc = unsafe { IOServiceGetMatchingServices(0, matching, &mut iter) };
    if rc != 0 || iter == 0 {
        return (0, 0);
    }
    let Some(iter_guard) = IoOwned::new(iter) else {
        return (0, 0);
    };
    let k = cf_keys();
    let mut read_total: u64 = 0;
    let mut write_total: u64 = 0;
    loop {
        // SAFETY: advances valid IOKit iterator.
        let entry = unsafe { IOIteratorNext(iter_guard.raw()) };
        let Some(entry_guard) = IoOwned::new(entry) else {
            break;
        };
        if let Some(stats) = io_prop_key(entry_guard.raw(), k.statistics) {
            let d = stats.as_ptr();
            if let Some(r) = cf_num_i64(cf_dict_val_key(d, k.bytes_read))
                && r > 0
            {
                read_total = read_total.saturating_add(r as u64);
            }
            if let Some(w) = cf_num_i64(cf_dict_val_key(d, k.bytes_write))
                && w > 0
            {
                write_total = write_total.saturating_add(w as u64);
            }
        }
    }
    (read_total, write_total)
}

#[derive(Default)]
struct DiskIoSampler {
    prev: Option<(u64, u64, Instant)>,
}

impl DiskIoSampler {
    fn sample(&mut self, now: Instant) -> (f64, f64) {
        let (r, w) = read_disk_io_totals();
        let rates = if let Some((pr, pw, pt)) = self.prev {
            let dt = now.duration_since(pt).as_secs_f64();
            if dt > 0.1 {
                let dr = r.saturating_sub(pr) as f64 / dt;
                let dw = w.saturating_sub(pw) as f64 / dt;
                (dr.max(0.0), dw.max(0.0))
            } else {
                (0.0, 0.0)
            }
        } else {
            (0.0, 0.0)
        };
        self.prev = Some((r, w, now));
        rates
    }
}

// ---------------------------------------------------------------------------
// Apple Silicon Rootless CPU Frequency (`pmgr` DVFS + `libIOReport.dylib`)
// ---------------------------------------------------------------------------

/// Normalizes a raw `pmgr` voltage-state frequency field (Hz on M1–M4, kHz on M5 Pro, or MHz) to GHz.
pub fn normalize_dvfs_freq_ghz(raw: u32) -> Option<f64> {
    if raw == 0 {
        return None;
    }
    let ghz = if raw >= 100_000_000 {
        f64::from(raw) / 1_000_000_000.0
    } else if raw >= 100_000 {
        f64::from(raw) / 1_000_000.0
    } else if raw >= 100 {
        f64::from(raw) / 1_000.0
    } else {
        return None;
    };
    (0.2..=8.0).contains(&ghz).then_some(ghz)
}

#[derive(Clone, Default)]
struct DvfsTables {
    p_ghz: Vec<f64>,
    e_ghz: Vec<f64>,
    max_ghz: Option<f64>,
}

fn parse_dvfs_bytes(bytes: &[u8]) -> Vec<f64> {
    let mut freqs = Vec::new();
    for chunk in bytes.as_chunks::<8>().0 {
        let raw = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if let Some(ghz) = normalize_dvfs_freq_ghz(raw) {
            freqs.push(ghz);
        }
    }
    freqs
}

fn read_pmgr_dvfs() -> DvfsTables {
    static TABLES: OnceLock<DvfsTables> = OnceLock::new();
    TABLES
        .get_or_init(|| {
            if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
                return DvfsTables::default();
            }
            // SAFETY: matching dictionary consumed by `IOServiceGetMatchingServices`.
            let matching = unsafe { IOServiceMatching(c"AppleARMIODevice".as_ptr()) };
            if matching.is_null() {
                return DvfsTables::default();
            }
            let mut iter: u32 = 0;
            if unsafe { IOServiceGetMatchingServices(0, matching, &mut iter) } != 0 || iter == 0 {
                return DvfsTables::default();
            }
            let Some(iter_guard) = IoOwned::new(iter) else {
                return DvfsTables::default();
            };
            let mut pmgr_entry: Option<IoOwned> = None;
            let mut name_buf = [0i8; 128];
            loop {
                let entry = unsafe { IOIteratorNext(iter_guard.raw()) };
                let Some(guard) = IoOwned::new(entry) else {
                    break;
                };
                if unsafe { IORegistryEntryGetName(guard.raw(), name_buf.as_mut_ptr()) } == 0 {
                    // SAFETY: `IORegistryEntryGetName` writes a NUL-terminated `io_name_t`.
                    let name = unsafe { CStr::from_ptr(name_buf.as_ptr()) }.to_string_lossy();
                    if name == "pmgr" {
                        pmgr_entry = Some(guard);
                        break;
                    }
                }
            }
            let Some(pmgr) = pmgr_entry else {
                return DvfsTables::default();
            };
            let read_table = |key: &CStr| -> Vec<f64> {
                let Some(prop) = io_prop(pmgr.raw(), key) else {
                    return Vec::new();
                };
                // SAFETY: checks `CFData` type before slicing bytes.
                unsafe {
                    if CFGetTypeID(prop.as_ptr()) != CFDataGetTypeID() {
                        return Vec::new();
                    }
                    let len = CFDataGetLength(prop.as_ptr());
                    let ptr = CFDataGetBytePtr(prop.as_ptr());
                    if len <= 0 || ptr.is_null() {
                        return Vec::new();
                    }
                    parse_dvfs_bytes(std::slice::from_raw_parts(ptr, len as usize))
                }
            };
            let p_ghz = read_table(c"voltage-states5-sram");
            let e_candidates = [
                read_table(c"voltage-states1-sram"),
                read_table(c"voltage-states22-sram"),
                read_table(c"voltage-states23-sram"),
            ];
            let e_ghz = e_candidates
                .into_iter()
                .find(|v| !v.is_empty())
                .unwrap_or_default();
            let max_ghz = p_ghz
                .iter()
                .chain(e_ghz.iter())
                .copied()
                .fold(None::<f64>, |acc, v| Some(acc.map_or(v, |m| m.max(v))));
            DvfsTables {
                p_ghz,
                e_ghz,
                max_ghz,
            }
        })
        .clone()
}

type FnCopyChannels =
    unsafe extern "C" fn(*const c_void, *const c_void, u64, u64, u64) -> *const c_void;
type FnCreateSub = unsafe extern "C" fn(
    *const c_void,
    *mut c_void,
    *mut *const c_void,
    u64,
    *const c_void,
) -> *const c_void;
type FnCreateSamples =
    unsafe extern "C" fn(*const c_void, *const c_void, *const c_void) -> *const c_void;
type FnCreateDelta =
    unsafe extern "C" fn(*const c_void, *const c_void, *const c_void) -> *const c_void;
type FnChannelName = unsafe extern "C" fn(*const c_void) -> *const c_void;
type FnStateCount = unsafe extern "C" fn(*const c_void) -> i32;
type FnStateName = unsafe extern "C" fn(*const c_void, i32) -> *const c_void;
type FnStateResidency = unsafe extern "C" fn(*const c_void, i32) -> i64;

struct IoReportApi {
    copy_channels: FnCopyChannels,
    create_sub: FnCreateSub,
    create_samples: FnCreateSamples,
    create_delta: FnCreateDelta,
    channel_name: FnChannelName,
    state_count: FnStateCount,
    state_name: FnStateName,
    state_residency: FnStateResidency,
}

fn load_ioreport() -> Option<&'static IoReportApi> {
    static API: OnceLock<Option<IoReportApi>> = OnceLock::new();
    API.get_or_init(|| {
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            return None;
        }
        // SAFETY: loads macOS system library once and resolves stable C symbols.
        unsafe {
            let handle = libc::dlopen(c"/usr/lib/libIOReport.dylib".as_ptr(), libc::RTLD_LAZY);
            if handle.is_null() {
                return None;
            }
            macro_rules! sym {
                ($name:expr, $ty:ty) => {{
                    let p = libc::dlsym(handle, $name.as_ptr());
                    if p.is_null() {
                        return None;
                    }
                    std::mem::transmute::<*mut c_void, $ty>(p)
                }};
            }
            Some(IoReportApi {
                copy_channels: sym!(c"IOReportCopyChannelsInGroup", FnCopyChannels),
                create_sub: sym!(c"IOReportCreateSubscription", FnCreateSub),
                create_samples: sym!(c"IOReportCreateSamples", FnCreateSamples),
                create_delta: sym!(c"IOReportCreateSamplesDelta", FnCreateDelta),
                channel_name: sym!(c"IOReportChannelGetChannelName", FnChannelName),
                state_count: sym!(c"IOReportStateGetCount", FnStateCount),
                state_name: sym!(c"IOReportStateGetNameForIndex", FnStateName),
                state_residency: sym!(c"IOReportStateGetResidency", FnStateResidency),
            })
        }
    })
    .as_ref()
}

struct CachedIoReportChannel {
    is_p: bool,
    state_count: i32,
    active_states: Vec<(i32, f64)>,
    idle_states: Vec<i32>,
}

struct CpuFreqSampler {
    api: &'static IoReportApi,
    subscription: CfOwned,
    subscribed_channels: CfOwned,
    prev_sample: Option<CfOwned>,
    dvfs: DvfsTables,
    channels_meta: Option<Vec<CachedIoReportChannel>>,
}

// SAFETY: `CpuFreqSampler` is only ever held inside a single-threaded `SamplerState` moved across
// `spawn_blocking` turns (never accessed concurrently from multiple threads).
unsafe impl Send for CpuFreqSampler {}

impl CpuFreqSampler {
    fn open() -> Option<Self> {
        let api = load_ioreport()?;
        let dvfs = read_pmgr_dvfs();
        if dvfs.p_ghz.is_empty() && dvfs.e_ghz.is_empty() {
            return None;
        }
        let grp = cf_str(c"CPU Stats")?;
        let sub = cf_str(c"CPU Core Performance States")?;
        // SAFETY: valid CFString arguments to `IOReportCopyChannelsInGroup`.
        let channels =
            CfOwned::new(unsafe { (api.copy_channels)(grp.as_ptr(), sub.as_ptr(), 0, 0, 0) })?;
        // SAFETY: creates a mutable CFDictionary copy for `IOReportCreateSubscription`.
        let mutable = unsafe { CFDictionaryCreateMutableCopy(ptr::null(), 0, channels.as_ptr()) };
        if mutable.is_null() {
            return None;
        }
        let _mutable_guard = CfOwned(mutable.cast_const());
        let mut sub_out: *const c_void = ptr::null();
        // SAFETY: `mutable` is a valid mutable CFDictionary and `sub_out` receives retained channels.
        let subscription = CfOwned::new(unsafe {
            (api.create_sub)(ptr::null(), mutable, &mut sub_out, 0, ptr::null())
        })?;
        let subscribed_channels = CfOwned::new(sub_out)?;
        // SAFETY: takes an initial baseline sample.
        let prev_sample = CfOwned::new(unsafe {
            (api.create_samples)(
                subscription.as_ptr(),
                subscribed_channels.as_ptr(),
                ptr::null(),
            )
        });
        Some(Self {
            api,
            subscription,
            subscribed_channels,
            prev_sample,
            dvfs,
            channels_meta: None,
        })
    }

    fn max_freq_ghz(&self) -> Option<f64> {
        self.dvfs.max_ghz.map(|v| (v * 100.0).round() / 100.0)
    }

    fn build_channels_meta(
        &self,
        arr_ptr: *const c_void,
        count: isize,
    ) -> Vec<CachedIoReportChannel> {
        let mut out = Vec::with_capacity(count.max(0) as usize);
        for i in 0..count {
            let item = unsafe { CFArrayGetValueAtIndex(arr_ptr, i) };
            if item.is_null() {
                out.push(CachedIoReportChannel {
                    is_p: false,
                    state_count: 0,
                    active_states: Vec::new(),
                    idle_states: Vec::new(),
                });
                continue;
            }
            let name = cf_to_string(unsafe { (self.api.channel_name)(item) }).unwrap_or_default();
            let is_p = name.starts_with("PCPU") || name.contains("PCPU");
            let scnt = unsafe { (self.api.state_count)(item) };
            if scnt <= 0 {
                out.push(CachedIoReportChannel {
                    is_p,
                    state_count: scnt,
                    active_states: Vec::new(),
                    idle_states: Vec::new(),
                });
                continue;
            }
            let mut active_indices: Vec<i32> = Vec::new();
            let mut idle_states: Vec<i32> = Vec::new();
            for j in 0..scnt {
                let sname =
                    cf_to_string(unsafe { (self.api.state_name)(item, j) }).unwrap_or_default();
                if matches!(sname.as_str(), "IDLE" | "DOWN" | "OFF") {
                    idle_states.push(j);
                } else {
                    active_indices.push(j);
                }
            }
            let table: &[f64] = if is_p && !self.dvfs.p_ghz.is_empty() {
                &self.dvfs.p_ghz
            } else if !is_p && !self.dvfs.e_ghz.is_empty() {
                &self.dvfs.e_ghz
            } else if active_indices.len() == self.dvfs.p_ghz.len() {
                &self.dvfs.p_ghz
            } else if active_indices.len() == self.dvfs.e_ghz.len() {
                &self.dvfs.e_ghz
            } else if !self.dvfs.p_ghz.is_empty() {
                &self.dvfs.p_ghz
            } else {
                &self.dvfs.e_ghz
            };
            let active_states = if table.is_empty() {
                Vec::new()
            } else {
                active_indices
                    .iter()
                    .enumerate()
                    .map(|(idx, &state_idx)| {
                        let t_idx = if active_indices.len() == table.len() {
                            idx
                        } else {
                            (idx * table.len()) / active_indices.len().max(1)
                        }
                        .min(table.len() - 1);
                        (state_idx, table[t_idx])
                    })
                    .collect()
            };
            out.push(CachedIoReportChannel {
                is_p,
                state_count: scnt,
                active_states,
                idle_states,
            });
        }
        out
    }

    fn sample_ghz(&mut self) -> Option<f64> {
        // SAFETY: creates a new sample from our owned subscription.
        let curr = CfOwned::new(unsafe {
            (self.api.create_samples)(
                self.subscription.as_ptr(),
                self.subscribed_channels.as_ptr(),
                ptr::null(),
            )
        })?;
        let prev = self.prev_sample.replace(curr)?;
        let curr_ptr = self.prev_sample.as_ref()?.as_ptr();
        // SAFETY: `prev` and `curr_ptr` are valid samples from the same subscription.
        let delta =
            CfOwned::new(unsafe { (self.api.create_delta)(prev.as_ptr(), curr_ptr, ptr::null()) })?;
        let arr_ptr = cf_dict_val_key(delta.as_ptr(), cf_keys().ioreport_channels);
        if arr_ptr.is_null() {
            return None;
        }
        // SAFETY: `IOReportChannels` is a CFArray of channel dictionaries.
        let count = unsafe { CFArrayGetCount(arr_ptr) };
        let need_rebuild = match self.channels_meta.as_ref() {
            Some(meta) if meta.len() == count.max(0) as usize => (0..count).any(|i| {
                let item = unsafe { CFArrayGetValueAtIndex(arr_ptr, i) };
                if item.is_null() {
                    meta[i as usize].state_count != 0
                } else {
                    let scnt = unsafe { (self.api.state_count)(item) };
                    scnt != meta[i as usize].state_count
                }
            }),
            _ => true,
        };
        if need_rebuild {
            self.channels_meta = Some(self.build_channels_meta(arr_ptr, count));
        }
        let meta_list = self.channels_meta.as_ref()?;

        let mut p_weighted = 0.0f64;
        let mut p_res_total = 0.0f64;
        let mut p_all_total = 0.0f64;
        let mut all_weighted = 0.0f64;
        let mut all_res_total = 0.0f64;

        for (i, meta) in meta_list.iter().enumerate() {
            if meta.active_states.is_empty() {
                continue;
            }
            let item = unsafe { CFArrayGetValueAtIndex(arr_ptr, i as isize) };
            if item.is_null() {
                continue;
            }
            let mut idle_res = 0i64;
            for &j in &meta.idle_states {
                let res = unsafe { (self.api.state_residency)(item, j) }.max(0);
                idle_res = idle_res.saturating_add(res);
            }
            let mut core_active = 0.0f64;
            let mut core_weighted = 0.0f64;
            for &(j, ghz) in &meta.active_states {
                let res = unsafe { (self.api.state_residency)(item, j) }.max(0);
                if res > 0 {
                    let r = res as f64;
                    core_active += r;
                    core_weighted += r * ghz;
                }
            }
            let core_total = core_active + (idle_res as f64);
            if meta.is_p {
                p_all_total += core_total;
                p_res_total += core_active;
                p_weighted += core_weighted;
            }
            all_res_total += core_active;
            all_weighted += core_weighted;
        }

        let ghz = if p_res_total > 0.0 && (p_res_total / p_all_total.max(1.0)) >= 0.02 {
            Some(p_weighted / p_res_total)
        } else if all_res_total > 0.0 {
            Some(all_weighted / all_res_total)
        } else {
            self.dvfs
                .e_ghz
                .first()
                .or_else(|| self.dvfs.p_ghz.first())
                .copied()
        };
        ghz.map(|v| (v * 100.0).round() / 100.0)
    }
}

// ---------------------------------------------------------------------------
// JSON API Contract (`GET /api/thermal`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalHost {
    pub model: String,
    pub chip: String,
    pub read_only: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalFan {
    pub id: String,
    pub name: String,
    pub rpm: f64,
    pub min_rpm: f64,
    pub max_rpm: f64,
    pub target_rpm: f64,
    pub mode: String,
    pub pct: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalTemps {
    pub cpu: Option<f64>,
    pub gpu: Option<f64>,
    pub ssd: Option<f64>,
    pub battery: Option<f64>,
    pub peak: Option<f64>,
    pub status: String,
    pub dominant_sensor: String,
    pub dominant_temp: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalCore {
    pub index: usize,
    pub kind: String,
    pub load: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalCpu {
    pub pct: f64,
    pub freq_ghz: Option<f64>,
    pub max_freq_ghz: Option<f64>,
    pub p_core_count: usize,
    pub e_core_count: usize,
    pub cores: Vec<ThermalCore>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalMemory {
    pub used_gb: f64,
    pub total_gb: f64,
    pub active_gb: f64,
    pub wired_gb: f64,
    pub compressed_gb: f64,
    pub cached_gb: f64,
    pub free_gb: f64,
    pub pressure_pct: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalNetwork {
    pub down_bps: f64,
    pub up_bps: f64,
    pub history_down: Vec<f64>,
    pub history_up: Vec<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalGpu {
    pub name: String,
    pub pct: f64,
    pub temp: Option<f64>,
    pub history: Vec<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalStorage {
    pub name: String,
    pub used_gb: f64,
    pub total_gb: f64,
    pub read_bps: f64,
    pub write_bps: f64,
    pub history_read: Vec<f64>,
    pub history_write: Vec<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalPower {
    pub has_battery: bool,
    pub battery_pct: Option<f64>,
    pub external_connected: bool,
    pub is_charging: bool,
    pub fully_charged: bool,
    pub adapter_watts: f64,
    pub system_watts: f64,
    pub battery_watts: f64,
    pub adapter_rated_watts: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalApp {
    pub name: String,
    pub title: String,
    pub cpu: f64,
    pub mem_mb: f64,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalTopApps {
    pub app_count: usize,
    pub total_cpu_pct: f64,
    pub apps: Vec<ThermalApp>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalPoint {
    pub t: i64,
    pub cpu: Option<f64>,
    pub gpu: Option<f64>,
    pub ssd: Option<f64>,
    pub battery: Option<f64>,
    pub fan_rpm: f64,
    pub fan_pct: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalSeries {
    #[serde(rename = "10m")]
    pub m10: Vec<ThermalPoint>,
    #[serde(rename = "30m")]
    pub m30: Vec<ThermalPoint>,
    #[serde(rename = "1h")]
    pub h1: Vec<ThermalPoint>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalSnapshot {
    pub updated_at: i64,
    pub host: ThermalHost,
    pub fan_mode: String,
    pub fans: Vec<ThermalFan>,
    pub temps: ThermalTemps,
    pub cpu: ThermalCpu,
    pub memory: ThermalMemory,
    pub network: ThermalNetwork,
    pub gpu: ThermalGpu,
    pub storage: ThermalStorage,
    pub power: ThermalPower,
    pub top_apps: ThermalTopApps,
    pub uptime_sec: i64,
    pub series: ThermalSeries,
}

// ---------------------------------------------------------------------------
// Classification & Window Aggregation Helpers
// ---------------------------------------------------------------------------

pub fn classify_temp_status(temp: Option<f64>) -> &'static str {
    match temp {
        Some(t) if t >= 88.0 => "hot",
        Some(t) if t >= 72.0 => "warm",
        Some(t) if t >= 45.0 => "normal",
        Some(_) => "cool",
        None => "normal",
    }
}

fn dominant_temp_sensor(cpu: Option<f64>, gpu: Option<f64>) -> (&'static str, Option<f64>) {
    match (cpu, gpu) {
        (Some(c), Some(g)) if g > c => ("gpu", Some(g)),
        (Some(c), Some(_)) => ("cpu", Some(c)),
        (Some(c), None) => ("cpu", Some(c)),
        (None, Some(g)) => ("gpu", Some(g)),
        (None, None) => ("cpu", None),
    }
}

fn opt_avg(iter: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    let mut sum = 0.0f64;
    let mut cnt = 0usize;
    for v in iter.flatten() {
        if v.is_finite() {
            sum += v;
            cnt += 1;
        }
    }
    (cnt > 0).then(|| round1(sum / (cnt as f64)))
}

/// Downsamples points within the last `window_secs` into at most `target` buckets.
pub fn bucket_series(
    history: &VecDeque<ThermalPoint>,
    now_ts: i64,
    window_secs: i64,
    target: usize,
) -> Vec<ThermalPoint> {
    let cutoff = now_ts - window_secs;
    let slice: Vec<&ThermalPoint> = history.iter().filter(|p| p.t >= cutoff).collect();
    if slice.is_empty() {
        return Vec::new();
    }
    if slice.len() <= target || target == 0 {
        return slice.into_iter().cloned().collect();
    }
    let bucket_size = (slice.len() as f64) / (target as f64);
    let mut out = Vec::with_capacity(target);
    for b in 0..target {
        let start = ((b as f64) * bucket_size).floor() as usize;
        let end = (((b + 1) as f64) * bucket_size)
            .ceil()
            .min(slice.len() as f64) as usize;
        let chunk = &slice[start.min(slice.len() - 1)..end.max(start + 1).min(slice.len())];
        if chunk.is_empty() {
            continue;
        }
        let last = chunk[chunk.len() - 1];
        let fan_rpm = (chunk.iter().map(|p| p.fan_rpm).sum::<f64>() / (chunk.len() as f64)).round();
        let fan_pct = round1(chunk.iter().map(|p| p.fan_pct).sum::<f64>() / (chunk.len() as f64));
        out.push(ThermalPoint {
            t: last.t,
            cpu: opt_avg(chunk.iter().map(|p| p.cpu)),
            gpu: opt_avg(chunk.iter().map(|p| p.gpu)),
            ssd: opt_avg(chunk.iter().map(|p| p.ssd)),
            battery: opt_avg(chunk.iter().map(|p| p.battery)),
            fan_rpm,
            fan_pct,
        });
    }
    out
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn chosen_adapters(live: &serde_json::Map<String, serde_json::Value>) -> Vec<String> {
    live.get("ping")
        .and_then(serde_json::Value::as_object)
        .and_then(|p| p.get("adapters"))
        .and_then(serde_json::Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn primary_storage(disks: &[DiskInfo]) -> (String, f64, f64) {
    if let Some(root) = disks.iter().find(|d| d.name == "/") {
        return ("Macintosh HD".to_string(), root.used_gb, root.total_gb);
    }
    if let Some(first) = disks.first() {
        return (first.name.clone(), first.used_gb, first.total_gb);
    }
    ("Storage".to_string(), 0.0, 0.0)
}

fn push_capped<T>(q: &mut VecDeque<T>, item: T, cap: usize) {
    if q.len() >= cap {
        q.pop_front();
    }
    q.push_back(item);
}

// ---------------------------------------------------------------------------
// Demand-Driven `ThermalMonitor`
// ---------------------------------------------------------------------------

struct ThermalHistory {
    points: VecDeque<ThermalPoint>,
    net_down: VecDeque<f64>,
    net_up: VecDeque<f64>,
    gpu_pct: VecDeque<f64>,
    disk_read: VecDeque<f64>,
    disk_write: VecDeque<f64>,
}

impl ThermalHistory {
    fn new() -> Self {
        Self {
            points: VecDeque::with_capacity(MAX_HISTORY_POINTS),
            net_down: VecDeque::with_capacity(NET_MATRIX_LEN),
            net_up: VecDeque::with_capacity(NET_MATRIX_LEN),
            gpu_pct: VecDeque::with_capacity(GPU_SPARK_LEN),
            disk_read: VecDeque::with_capacity(DISK_WAVE_LEN),
            disk_write: VecDeque::with_capacity(DISK_WAVE_LEN),
        }
    }
}

struct SamplerState {
    smc: Option<AppleSmc>,
    smc_unavailable: bool,
    battery: BatteryPowerReader,
    freq: Option<CpuFreqSampler>,
    freq_unavailable: bool,
    net: NetworkRateSampler,
    disk_io: DiskIoSampler,
    prev_cpu: (u64, u64),
    prev_cores: Vec<(u64, u64)>,
    cached_disks: Vec<DiskInfo>,
    cached_top_apps: Option<(usize, Vec<ThermalApp>)>,
    tick: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThermalWindow {
    M10,
    M30,
    H1,
}

impl ThermalWindow {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "10m" => Some(Self::M10),
            "30m" => Some(Self::M30),
            "1h" | "60m" => Some(Self::H1),
            _ => None,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BorrowedSeries<'a> {
    #[serde(rename = "10m")]
    m10: &'a [ThermalPoint],
    #[serde(rename = "30m")]
    m30: &'a [ThermalPoint],
    #[serde(rename = "1h")]
    h1: &'a [ThermalPoint],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WindowedThermalSnapshot<'a> {
    updated_at: i64,
    host: &'a ThermalHost,
    fan_mode: &'a str,
    fans: &'a [ThermalFan],
    temps: &'a ThermalTemps,
    cpu: &'a ThermalCpu,
    memory: &'a ThermalMemory,
    network: &'a ThermalNetwork,
    gpu: &'a ThermalGpu,
    storage: &'a ThermalStorage,
    power: &'a ThermalPower,
    top_apps: &'a ThermalTopApps,
    uptime_sec: i64,
    series: BorrowedSeries<'a>,
}

struct CachedThermalPayload {
    snap: Arc<ThermalSnapshot>,
    json_full: Arc<String>,
    json_m10: OnceLock<Arc<String>>,
    json_m30: OnceLock<Arc<String>>,
    json_h1: OnceLock<Arc<String>>,
}

impl CachedThermalPayload {
    fn new(snap: ThermalSnapshot) -> Arc<Self> {
        let json_full =
            Arc::new(serde_json::to_string(&snap).unwrap_or_else(|_| "null".to_string()));
        Arc::new(Self {
            snap: Arc::new(snap),
            json_full,
            json_m10: OnceLock::new(),
            json_m30: OnceLock::new(),
            json_h1: OnceLock::new(),
        })
    }

    fn serialize_window(&self, window: ThermalWindow) -> Arc<String> {
        let s = self.snap.as_ref();
        let series = match window {
            ThermalWindow::M10 => BorrowedSeries {
                m10: &s.series.m10,
                m30: &[],
                h1: &[],
            },
            ThermalWindow::M30 => BorrowedSeries {
                m10: &[],
                m30: &s.series.m30,
                h1: &[],
            },
            ThermalWindow::H1 => BorrowedSeries {
                m10: &[],
                m30: &[],
                h1: &s.series.h1,
            },
        };
        let view = WindowedThermalSnapshot {
            updated_at: s.updated_at,
            host: &s.host,
            fan_mode: &s.fan_mode,
            fans: &s.fans,
            temps: &s.temps,
            cpu: &s.cpu,
            memory: &s.memory,
            network: &s.network,
            gpu: &s.gpu,
            storage: &s.storage,
            power: &s.power,
            top_apps: &s.top_apps,
            uptime_sec: s.uptime_sec,
            series,
        };
        Arc::new(serde_json::to_string(&view).unwrap_or_else(|_| "null".to_string()))
    }

    fn json_for(&self, window: Option<ThermalWindow>) -> Arc<String> {
        match window {
            None => Arc::clone(&self.json_full),
            Some(ThermalWindow::M10) => Arc::clone(
                self.json_m10
                    .get_or_init(|| self.serialize_window(ThermalWindow::M10)),
            ),
            Some(ThermalWindow::M30) => Arc::clone(
                self.json_m30
                    .get_or_init(|| self.serialize_window(ThermalWindow::M30)),
            ),
            Some(ThermalWindow::H1) => Arc::clone(
                self.json_h1
                    .get_or_init(|| self.serialize_window(ThermalWindow::H1)),
            ),
        }
    }
}

pub struct ThermalMonitor {
    config: Arc<pb_config::ConfigStore>,
    procs: Arc<ProcessMonitor>,
    cache: Mutex<Option<Arc<CachedThermalPayload>>>,
    primed_sampler: Mutex<Option<SamplerState>>,
    cold_prime_lock: Mutex<()>,
    history: Mutex<ThermalHistory>,
    origin: Instant,
    last_read_ms: AtomicI64,
    wake: Notify,
}

impl ThermalMonitor {
    pub fn new(config: Arc<pb_config::ConfigStore>, procs: Arc<ProcessMonitor>) -> Arc<Self> {
        Arc::new(Self {
            config,
            procs,
            cache: Mutex::new(None),
            primed_sampler: Mutex::new(None),
            cold_prime_lock: Mutex::new(()),
            history: Mutex::new(ThermalHistory::new()),
            origin: Instant::now(),
            last_read_ms: AtomicI64::new(-IDLE_SLEEP_WINDOW_MS * 2),
            wake: Notify::new(),
        })
    }

    fn elapsed_ms(&self) -> i64 {
        self.origin.elapsed().as_millis() as i64
    }

    fn is_wanted(&self) -> bool {
        self.elapsed_ms() - self.last_read_ms.load(Ordering::Relaxed) < IDLE_SLEEP_WINDOW_MS
    }

    fn mark_wanted(&self) {
        self.last_read_ms
            .store(self.elapsed_ms(), Ordering::Relaxed);
        self.wake.notify_one();
    }

    /// Zero-blocking fast path for HTTP handlers: returns the pre-serialized JSON body when warm.
    pub fn try_read_cached_json(&self, window: Option<ThermalWindow>) -> Option<Arc<String>> {
        let existing = self
            .cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(Arc::clone)?;
        self.mark_wanted();
        Some(existing.json_for(window))
    }

    fn read_blocking_cache(&self) -> Arc<CachedThermalPayload> {
        if let Some(existing) = self
            .cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(Arc::clone)
        {
            self.mark_wanted();
            return existing;
        }
        let _cold_guard = self
            .cold_prime_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = self
            .cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(Arc::clone)
        {
            self.mark_wanted();
            return existing;
        }
        let mut st = self.init_sampler();
        st.freq = CpuFreqSampler::open();
        if st.freq.is_none() {
            st.freq_unavailable = true;
        }
        std::thread::sleep(Duration::from_millis(120));
        let snap = self.sample_step(&mut st, false);
        let payload = CachedThermalPayload::new(snap);
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&payload));
        *self
            .primed_sampler
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(st);
        self.mark_wanted();
        payload
    }

    /// Reads the pre-serialized JSON payload, priming once on cold start.
    pub fn read_blocking_json(&self, window: Option<ThermalWindow>) -> Arc<String> {
        self.read_blocking_cache().json_for(window)
    }

    /// Reads the latest cached snapshot and wakes demand sampling.
    /// If no sample exists yet, captures a quick primed sample so the first request has live rates & GHz.
    pub fn read_blocking(&self) -> Arc<ThermalSnapshot> {
        Arc::clone(&self.read_blocking_cache().snap)
    }

    fn init_sampler(&self) -> SamplerState {
        let (live, _) = self.config.get_cached();
        let mut net = NetworkRateSampler::default();
        net.sample(&chosen_adapters(&live), Instant::now());
        let mut disk_io = DiskIoSampler::default();
        disk_io.sample(Instant::now());
        self.procs.prime_if_cold();
        SamplerState {
            smc: None,
            smc_unavailable: false,
            battery: BatteryPowerReader::default(),
            freq: None,
            freq_unavailable: false,
            net,
            disk_io,
            prev_cpu: cpu_mem::cpu_times(),
            prev_cores: cpu_mem::per_core_cpu_times(),
            cached_disks: disks::read_disks(),
            cached_top_apps: None,
            tick: 0,
        }
    }

    fn sample_step(&self, st: &mut SamplerState, initial: bool) -> ThermalSnapshot {
        let now_inst = Instant::now();
        let now_ts = unix_now();
        let (live, _) = self.config.get_cached();

        // 1. Overall CPU + Per-core CPU loads
        let (idle1, total1) = cpu_mem::cpu_times();
        let dt_total = total1.saturating_sub(st.prev_cpu.1);
        let dt_idle = idle1.saturating_sub(st.prev_cpu.0);
        let cpu_pct = if !initial && dt_total > 0 {
            let busy = dt_total.saturating_sub(dt_idle);
            round1(((busy as f64) * 100.0 / (dt_total as f64)).clamp(0.0, 100.0))
        } else {
            0.0
        };
        st.prev_cpu = (idle1, total1);

        let cores_now = cpu_mem::per_core_cpu_times();
        let (p_cnt, e_cnt) = cpu_mem::perf_core_counts();
        let mut cores = Vec::with_capacity(cores_now.len());
        for (idx, &(c_idle1, c_tot1)) in cores_now.iter().enumerate() {
            let load = if !initial && let Some(&(c_idle0, c_tot0)) = st.prev_cores.get(idx) {
                let d_tot = c_tot1.saturating_sub(c_tot0);
                let d_idle = c_idle1.saturating_sub(c_idle0);
                if d_tot > 0 {
                    round1(
                        (((d_tot.saturating_sub(d_idle)) as f64) * 100.0 / (d_tot as f64))
                            .clamp(0.0, 100.0),
                    )
                } else {
                    0.0
                }
            } else {
                0.0
            };
            let kind = if e_cnt > 0 && idx < e_cnt { "e" } else { "p" };
            cores.push(ThermalCore {
                index: idx,
                kind: kind.to_string(),
                load,
            });
        }
        st.prev_cores = cores_now;

        // 2. Rootless CPU Frequency via IOReport + pmgr
        if !st.freq_unavailable && st.freq.is_none() {
            st.freq = CpuFreqSampler::open();
            if st.freq.is_none() {
                st.freq_unavailable = true;
            }
        }
        let freq_ghz = st.freq.as_mut().and_then(CpuFreqSampler::sample_ghz);
        let max_freq_ghz = st.freq.as_ref().and_then(CpuFreqSampler::max_freq_ghz);

        // 3. SMC Temperatures, Fans, Power
        let mut smc_reading = SmcThermalReading::default();
        if !st.smc_unavailable {
            if st.smc.is_none() {
                st.smc = AppleSmc::open();
                if st.smc.is_none() {
                    st.smc_unavailable = true;
                }
            }
            if let Some(smc) = st.smc.as_ref() {
                if let Some(r) = smc.read_thermal() {
                    smc_reading = r;
                } else {
                    st.smc = None;
                }
            }
        }

        // 4. Battery & Power Telemetry (single IORegistryEntryCreateCFProperties IPC)
        let bat = st.battery.read();
        let battery_temp = smc_reading.battery_temp.or(bat.battery_temp_c);
        let system_watts = smc_reading
            .power
            .system_w
            .or(bat.system_load_w)
            .unwrap_or(0.0);
        let adapter_watts = if bat.has_battery {
            if bat.external_connected {
                bat.system_power_in_w
                    .or(smc_reading.power.adapter_w)
                    .unwrap_or(0.0)
            } else {
                0.0
            }
        } else {
            smc_reading.power.adapter_w.unwrap_or(system_watts)
        };
        let battery_watts = if bat.has_battery {
            bat.battery_power_w
                .or(smc_reading.power.battery_w)
                .unwrap_or(0.0)
        } else {
            0.0
        };

        // 5. GPU, Memory, Network, Storage & Disk I/O
        let mem: MemoryBreakdown = cpu_mem::memory_breakdown();
        let accel = gpu::read_accelerators();
        let gpus = gpu::build_apple_gpus(
            &accel,
            cpu_mem::total_memory_bytes() as f64,
            smc_reading.gpu_temp,
        );
        let gpu_name = gpus
            .first()
            .map(|g| g.name.clone())
            .unwrap_or_else(|| cpu_mem::cpu_name().to_string());
        let gpu_pct = gpus
            .first()
            .and_then(|g| g.util)
            .map(|u| round1(u.clamp(0.0, 100.0)))
            .unwrap_or(0.0);

        let (net_down_bps, net_up_bps) = st.net.sample(&chosen_adapters(&live), now_inst);
        let (disk_read_bps, disk_write_bps) = st.disk_io.sample(now_inst);
        if st.tick.is_multiple_of(8) || st.cached_disks.is_empty() {
            st.cached_disks = disks::read_disks();
        }
        let (storage_name, storage_used_gb, storage_total_gb) = primary_storage(&st.cached_disks);

        // 6. Fans & Mode
        let fans: Vec<ThermalFan> = smc_reading
            .fans
            .iter()
            .map(|f: &FanReading| ThermalFan {
                id: format!("fan{}", f.index),
                name: f.name.clone(),
                rpm: f.rpm,
                min_rpm: f.min_rpm,
                max_rpm: f.max_rpm,
                target_rpm: f.target_rpm,
                mode: if f.manual {
                    "manual".to_string()
                } else {
                    "auto".to_string()
                },
                pct: f.pct,
            })
            .collect();
        let fan_mode = if fans.iter().any(|f| f.mode == "manual") {
            "manual".to_string()
        } else {
            "auto".to_string()
        };
        let fan_avg_rpm = if fans.is_empty() {
            0.0
        } else {
            (fans.iter().map(|f| f.rpm).sum::<f64>() / (fans.len() as f64)).round()
        };
        let fan_avg_pct = if fans.is_empty() {
            0.0
        } else {
            round1(fans.iter().map(|f| f.pct).sum::<f64>() / (fans.len() as f64))
        };

        // 7. Push into history ring & extract series
        let point = ThermalPoint {
            t: now_ts,
            cpu: smc_reading.cpu_temp,
            gpu: smc_reading.gpu_temp,
            ssd: smc_reading.ssd_temp,
            battery: battery_temp,
            fan_rpm: fan_avg_rpm,
            fan_pct: fan_avg_pct,
        };
        let (series, net_hist_d, net_hist_u, gpu_hist, disk_hist_r, disk_hist_w, peak_temp) = {
            let mut h = self.history.lock().unwrap_or_else(|e| e.into_inner());
            push_capped(&mut h.points, point, MAX_HISTORY_POINTS);
            push_capped(&mut h.net_down, net_down_bps.round(), NET_MATRIX_LEN);
            push_capped(&mut h.net_up, net_up_bps.round(), NET_MATRIX_LEN);
            push_capped(&mut h.gpu_pct, gpu_pct, GPU_SPARK_LEN);
            push_capped(&mut h.disk_read, disk_read_bps.round(), DISK_WAVE_LEN);
            push_capped(&mut h.disk_write, disk_write_bps.round(), DISK_WAVE_LEN);

            let m10 = bucket_series(&h.points, now_ts, 600, SERIES_TARGET_POINTS);
            let m30 = bucket_series(&h.points, now_ts, 1800, SERIES_TARGET_POINTS);
            let h1 = bucket_series(&h.points, now_ts, 3600, SERIES_TARGET_POINTS);

            let peak = h
                .points
                .iter()
                .filter(|p| p.t >= now_ts - 600)
                .flat_map(|p| [p.cpu, p.gpu, p.ssd, p.battery])
                .flatten()
                .fold(None::<f64>, |acc, v| Some(acc.map_or(v, |m| m.max(v))));

            (
                ThermalSeries { m10, m30, h1 },
                h.net_down.iter().copied().collect(),
                h.net_up.iter().copied().collect(),
                h.gpu_pct.iter().copied().collect(),
                h.disk_read.iter().copied().collect(),
                h.disk_write.iter().copied().collect(),
                peak.map(round1),
            )
        };

        // 8. Top CPU Apps — refreshed every 4s (every 2 ticks) without waking ProcessMonitor's 2s loop
        if st.tick.is_multiple_of(2) || st.cached_top_apps.is_none() {
            let mut all_procs = if st.cached_top_apps.is_none() {
                // Cold first sample after the 120ms prime sleep: capture fresh CPU% deltas once.
                self.procs.sample_now();
                self.procs
                    .snapshot_or_sample_with_ttl(Duration::from_secs(10))
            } else {
                self.procs
                    .snapshot_or_sample_with_ttl(Duration::from_millis(3500))
            };
            let active_app_count = all_procs.iter().filter(|g| g.cpu >= 0.5).count();
            all_procs.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
            let top_apps_list: Vec<ThermalApp> = all_procs
                .into_iter()
                .take(12)
                .map(|g| ThermalApp {
                    name: g.name,
                    title: g.title,
                    cpu: round1(g.cpu),
                    mem_mb: g.mem_mb,
                    count: g.count,
                })
                .collect();
            let app_count = if active_app_count > 0 {
                active_app_count
            } else {
                top_apps_list.len()
            };
            st.cached_top_apps = Some((app_count, top_apps_list));
        }
        let (app_count, top_apps_list) = st.cached_top_apps.clone().unwrap_or_default();

        // 9. Dominant sensor & status
        let (dominant_sensor, dominant_temp) =
            dominant_temp_sensor(smc_reading.cpu_temp, smc_reading.gpu_temp);
        let status = classify_temp_status(dominant_temp.or(peak_temp)).to_string();

        st.tick = st.tick.wrapping_add(1);

        ThermalSnapshot {
            updated_at: now_ts,
            host: ThermalHost {
                model: cpu_mem::host_model().to_string(),
                chip: cpu_mem::cpu_name().to_string(),
                read_only: true,
            },
            fan_mode,
            fans,
            temps: ThermalTemps {
                cpu: smc_reading.cpu_temp,
                gpu: smc_reading.gpu_temp,
                ssd: smc_reading.ssd_temp,
                battery: battery_temp,
                peak: peak_temp.or(dominant_temp),
                status,
                dominant_sensor: dominant_sensor.to_string(),
                dominant_temp,
            },
            cpu: ThermalCpu {
                pct: cpu_pct,
                freq_ghz,
                max_freq_ghz,
                p_core_count: p_cnt,
                e_core_count: e_cnt,
                cores,
            },
            memory: ThermalMemory {
                used_gb: mem.used_gb,
                total_gb: mem.total_gb,
                active_gb: mem.active_gb,
                wired_gb: mem.wired_gb,
                compressed_gb: mem.compressed_gb,
                cached_gb: mem.cached_gb,
                free_gb: mem.free_gb,
                pressure_pct: mem.pressure_pct,
            },
            network: ThermalNetwork {
                down_bps: net_down_bps.round(),
                up_bps: net_up_bps.round(),
                history_down: net_hist_d,
                history_up: net_hist_u,
            },
            gpu: ThermalGpu {
                name: gpu_name,
                pct: gpu_pct,
                temp: smc_reading.gpu_temp,
                history: gpu_hist,
            },
            storage: ThermalStorage {
                name: storage_name,
                used_gb: storage_used_gb,
                total_gb: storage_total_gb,
                read_bps: disk_read_bps.round(),
                write_bps: disk_write_bps.round(),
                history_read: disk_hist_r,
                history_write: disk_hist_w,
            },
            power: ThermalPower {
                has_battery: bat.has_battery,
                battery_pct: bat.battery_pct,
                external_connected: if bat.has_battery {
                    bat.external_connected
                } else {
                    true
                },
                is_charging: bat.is_charging,
                fully_charged: bat.fully_charged,
                adapter_watts: round1(adapter_watts),
                system_watts: round1(system_watts),
                battery_watts: round1(battery_watts),
                adapter_rated_watts: bat.adapter_rated_w,
            },
            top_apps: ThermalTopApps {
                app_count,
                total_cpu_pct: cpu_pct,
                apps: top_apps_list,
            },
            uptime_sec: cpu_mem::uptime_seconds(),
            series,
        }
    }

    /// Spawns the coalesced demand-driven 0.5 Hz sampling loop (0 wakeups/s while idle).
    pub fn spawn(self: &Arc<Self>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if !me.is_wanted() {
                    let notified = me.wake.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    if !me.is_wanted() {
                        notified.await;
                    }
                    continue;
                }

                let handed_off = me
                    .primed_sampler
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take();
                let mut st_opt = match handed_off {
                    Some(st) => Some(st),
                    None => {
                        let me_init = Arc::clone(&me);
                        let Ok(primed) =
                            tokio::task::spawn_blocking(move || me_init.init_sampler()).await
                        else {
                            break;
                        };
                        Some(primed)
                    }
                };

                while me.is_wanted() {
                    tokio::time::sleep(Duration::from_secs(SAMPLE_INTERVAL_SECS)).await;
                    if !me.is_wanted() {
                        break;
                    }
                    let Some(mut st) = st_opt.take() else {
                        break;
                    };
                    let me_step = Arc::clone(&me);
                    let Ok((next_st, payload)) = tokio::task::spawn_blocking(move || {
                        let snap = me_step.sample_step(&mut st, false);
                        let payload = CachedThermalPayload::new(snap);
                        (st, payload)
                    })
                    .await
                    else {
                        break;
                    };
                    *me.cache.lock().unwrap_or_else(|e| e.into_inner()) = Some(payload);
                    st_opt = Some(next_st);
                }
                // Drop `st_opt` and any unused primed handle to release SMC, Battery & IOReport while idle.
                drop(st_opt);
                *me.primed_sampler.lock().unwrap_or_else(|e| e.into_inner()) = None;
                me.procs.release_if_idle();
            }
        });
    }
}
