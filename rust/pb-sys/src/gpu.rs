//! Native macOS IOKit `IOAccelerator` GPU reader (`agent/PhoneBox.Agent/Unix/AppleGpu.cs`).
//! Zero `ioreg` subprocesses.

use std::collections::HashSet;
use std::ffi::{CString, c_char, c_void};
use std::ptr;
use std::sync::OnceLock;

use serde::Serialize;

use crate::cpu_mem::{c_str_from_bytes, round1};

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CF_NUMBER_SINT64_TYPE: isize = 4;
const K_CF_NUMBER_FLOAT64_TYPE: isize = 13;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingServices(
        main_port: u32,
        matching: *mut c_void,
        existing: *mut u32,
    ) -> i32;
    fn IOIteratorNext(iterator: u32) -> u32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IOObjectGetClass(object: u32, class_name: *mut u8) -> i32;
    fn IORegistryEntryGetRegistryEntryID(entry: u32, entry_id: *mut u64) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: *const c_void,
        allocator: *const c_void,
        options: u32,
    ) -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const c_char,
        encoding: u32,
    ) -> *const c_void;
    fn CFGetTypeID(cf: *const c_void) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFDataGetTypeID() -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFDictionaryGetValue(the_dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFNumberIsFloatType(number: *const c_void) -> u8;
    fn CFNumberGetValue(number: *const c_void, the_type: isize, value_ptr: *mut c_void) -> u8;
    fn CFStringGetLength(the_string: *const c_void) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(
        the_string: *const c_void,
        buffer: *mut u8,
        buffer_size: isize,
        encoding: u32,
    ) -> u8;
    fn CFDataGetLength(the_data: *const c_void) -> isize;
    fn CFDataGetBytePtr(the_data: *const c_void) -> *const u8;
    fn CFRelease(cf: *const c_void);
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuInfo {
    pub name: String,
    pub util: Option<f64>,
    pub temp: Option<f64>,
    pub power: Option<f64>,
    pub power_limit: Option<f64>,
    pub vram_used: Option<f64>,
    pub vram_total: Option<f64>,
    pub fan: Option<f64>,
    pub clock: Option<f64>,
    pub vendor: Option<String>,
    pub source: Option<String>,
    pub integrated: bool,
    pub hot_spot: Option<f64>,
    pub mem_temp: Option<f64>,
    pub mem_clock: Option<f64>,
    pub shared_used: Option<f64>,
    pub shared_total: Option<f64>,
    pub power_pct: Option<f64>,
    pub fan_rpm: Option<f64>,
    pub temp_max: Option<f64>,
    pub driver: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AcceleratorReading {
    pub registry_id: String,
    pub io_class: String,
    pub model: String,
    pub util: f64,
    pub alloc_system_memory_bytes: Option<f64>,
    pub in_use_vid_memory_bytes: Option<f64>,
    pub temperature_c: Option<f64>,
    pub total_power_w: Option<f64>,
    pub fan_speed_pct: Option<f64>,
    pub core_clock_mhz: Option<f64>,
    pub mem_clock_mhz: Option<f64>,
    pub fan_speed_rpm: Option<f64>,
}

struct CfKeys {
    io_class: usize,
    model: usize,
    perf_stats: usize,
    device_util: usize,
    alloc_sys_mem: usize,
    in_use_vid_mem: usize,
    temperature: usize,
    total_power: usize,
    fan_speed_pct: usize,
    core_clock: usize,
    mem_clock: usize,
    fan_speed_rpm: usize,
}

fn cf_key(name: &str) -> usize {
    let Ok(cs) = CString::new(name) else {
        return 0;
    };
    // SAFETY: static immutable CFString cached for process lifetime.
    unsafe {
        CFStringCreateWithCString(ptr::null(), cs.as_ptr(), K_CF_STRING_ENCODING_UTF8) as usize
    }
}

fn keys() -> &'static CfKeys {
    static KEYS: OnceLock<CfKeys> = OnceLock::new();
    KEYS.get_or_init(|| CfKeys {
        io_class: cf_key("IOClass"),
        model: cf_key("model"),
        perf_stats: cf_key("PerformanceStatistics"),
        device_util: cf_key("Device Utilization %"),
        alloc_sys_mem: cf_key("Alloc system memory"),
        in_use_vid_mem: cf_key("inUseVidMemoryBytes"),
        temperature: cf_key("Temperature(C)"),
        total_power: cf_key("Total Power(W)"),
        fan_speed_pct: cf_key("Fan Speed(%)"),
        core_clock: cf_key("Core Clock(MHz)"),
        mem_clock: cf_key("Memory Clock(MHz)"),
        fan_speed_rpm: cf_key("Fan Speed(RPM)"),
    })
}

fn read_string_prop(entry: u32, key: usize) -> String {
    if key == 0 {
        return String::new();
    }
    // SAFETY: returns owned CFTypeRef or NULL; released before return.
    let val =
        unsafe { IORegistryEntryCreateCFProperty(entry, key as *const c_void, ptr::null(), 0) };
    if val.is_null() {
        return String::new();
    }
    let out = unsafe {
        let tid = CFGetTypeID(val);
        if tid == CFStringGetTypeID() {
            let cap = CFStringGetMaximumSizeForEncoding(
                CFStringGetLength(val),
                K_CF_STRING_ENCODING_UTF8,
            );
            if (0..65_536).contains(&cap) {
                let mut buf = vec![0u8; (cap as usize) + 1];
                if CFStringGetCString(
                    val,
                    buf.as_mut_ptr(),
                    buf.len() as isize,
                    K_CF_STRING_ENCODING_UTF8,
                ) != 0
                {
                    c_str_from_bytes(&buf)
                } else {
                    String::new()
                }
            } else {
                String::new()
            }
        } else if tid == CFDataGetTypeID() {
            let len = CFDataGetLength(val);
            let p = CFDataGetBytePtr(val);
            if len > 0 && len < 65_536 && !p.is_null() {
                let slice = std::slice::from_raw_parts(p, len as usize);
                c_str_from_bytes(slice)
            } else {
                String::new()
            }
        } else {
            String::new()
        }
    };
    // SAFETY: `val` is owned from `IORegistryEntryCreateCFProperty`.
    unsafe { CFRelease(val) };
    out
}

fn read_class(entry: u32, io_class_key: usize) -> String {
    let mut buf = [0u8; 128];
    // SAFETY: `io_name_t` is 128 bytes.
    if unsafe { IOObjectGetClass(entry, buf.as_mut_ptr()) } == 0 {
        return c_str_from_bytes(&buf);
    }
    read_string_prop(entry, io_class_key)
}

fn dict_number(dict: *const c_void, key: usize) -> Option<f64> {
    if key == 0 {
        return None;
    }
    // SAFETY: `CFDictionaryGetValue` returns a borrowed pointer (never CFRelease!).
    let val = unsafe { CFDictionaryGetValue(dict, key as *const c_void) };
    if val.is_null() || unsafe { CFGetTypeID(val) } != unsafe { CFNumberGetTypeID() } {
        return None;
    }
    if unsafe { CFNumberIsFloatType(val) } == 0 {
        let mut i: i64 = 0;
        if unsafe { CFNumberGetValue(val, K_CF_NUMBER_SINT64_TYPE, (&mut i as *mut i64).cast()) }
            != 0
        {
            return Some(i as f64);
        }
    }
    let mut d: f64 = 0.0;
    if unsafe { CFNumberGetValue(val, K_CF_NUMBER_FLOAT64_TYPE, (&mut d as *mut f64).cast()) } != 0
    {
        Some(d)
    } else {
        None
    }
}

/// Reads all active `IOAccelerator` entries via IOKit (`AppleGpu.TryReadAccelerators`).
pub fn read_accelerators() -> Vec<AcceleratorReading> {
    let k = keys();
    // SAFETY: `IOServiceMatching` creates a matching dict consumed by `IOServiceGetMatchingServices` even on error.
    let matching = unsafe { IOServiceMatching(c"IOAccelerator".as_ptr()) };
    if matching.is_null() {
        return Vec::new();
    }
    let mut iter: u32 = 0;
    let rc = unsafe { IOServiceGetMatchingServices(0, matching, &mut iter) };
    if rc != 0 || iter == 0 {
        return Vec::new();
    }

    let mut found = Vec::new();
    let mut ids = HashSet::new();
    loop {
        // SAFETY: `iter` is a valid IOKit iterator; each returned entry is owned and released below.
        let entry = unsafe { IOIteratorNext(iter) };
        if entry == 0 {
            break;
        }
        let mut reg_id_num: u64 = 0;
        let reg_id = if unsafe { IORegistryEntryGetRegistryEntryID(entry, &mut reg_id_num) } == 0 {
            format!("0x{reg_id_num:x}")
        } else {
            String::new()
        };
        let io_class = read_class(entry, k.io_class);
        let model = read_string_prop(entry, k.model);
        let stats = unsafe {
            IORegistryEntryCreateCFProperty(entry, k.perf_stats as *const c_void, ptr::null(), 0)
        };
        if !stats.is_null() {
            let is_dict = unsafe { CFGetTypeID(stats) == CFDictionaryGetTypeID() };
            if is_dict
                && let Some(util) = dict_number(stats, k.device_util)
                && (reg_id.is_empty() || ids.insert(reg_id.clone()))
            {
                found.push(AcceleratorReading {
                    registry_id: reg_id,
                    io_class,
                    model,
                    util,
                    alloc_system_memory_bytes: dict_number(stats, k.alloc_sys_mem),
                    in_use_vid_memory_bytes: dict_number(stats, k.in_use_vid_mem),
                    temperature_c: dict_number(stats, k.temperature),
                    total_power_w: dict_number(stats, k.total_power),
                    fan_speed_pct: dict_number(stats, k.fan_speed_pct),
                    core_clock_mhz: dict_number(stats, k.core_clock),
                    mem_clock_mhz: dict_number(stats, k.mem_clock),
                    fan_speed_rpm: dict_number(stats, k.fan_speed_rpm),
                });
            }
            // SAFETY: `stats` is owned from `IORegistryEntryCreateCFProperty`.
            unsafe { CFRelease(stats) };
        }
        // SAFETY: `entry` is owned from `IOIteratorNext`.
        unsafe { IOObjectRelease(entry) };
    }
    // SAFETY: `iter` is owned from `IOServiceGetMatchingServices`.
    unsafe { IOObjectRelease(iter) };
    found
}

/// Converts `AcceleratorReading`s into `GpuInfo` records, merging optional Apple Silicon SMC GPU temp.
pub fn build_apple_gpus(
    readings: &[AcceleratorReading],
    total_memory_bytes: f64,
    smc_gpu_temp: Option<f64>,
) -> Vec<GpuInfo> {
    let mut out = Vec::new();
    let mut ids = HashSet::new();
    for r in readings {
        if !r.registry_id.is_empty() && !ids.insert(r.registry_id.clone()) {
            continue;
        }
        if let Some(vid) = r.in_use_vid_memory_bytes {
            let vendor = if r.io_class.starts_with("AMD") {
                Some("amd".to_string())
            } else if r.io_class.starts_with("Intel") {
                Some("intel".to_string())
            } else {
                None
            };
            let pos = |v: Option<f64>| v.filter(|&x| x > 0.0);
            let integrated = vendor.as_deref() == Some("intel");
            out.push(GpuInfo {
                name: if !r.model.is_empty() {
                    r.model.clone()
                } else {
                    "GPU".to_string()
                },
                util: Some(r.util),
                temp: pos(r.temperature_c),
                power: pos(r.total_power_w),
                power_limit: None,
                vram_used: Some(round1(vid / GIB)),
                vram_total: None,
                fan: pos(r.fan_speed_pct),
                clock: pos(r.core_clock_mhz),
                vendor,
                source: Some("ioreg".to_string()),
                integrated,
                hot_spot: None,
                mem_temp: None,
                mem_clock: pos(r.mem_clock_mhz),
                shared_used: None,
                shared_total: None,
                power_pct: None,
                fan_rpm: pos(r.fan_speed_rpm),
                temp_max: None,
                driver: None,
            });
        } else {
            out.push(GpuInfo {
                name: if !r.model.is_empty() {
                    r.model.clone()
                } else {
                    "Apple GPU".to_string()
                },
                util: Some(r.util),
                temp: smc_gpu_temp,
                power: None,
                power_limit: None,
                vram_used: r.alloc_system_memory_bytes.map(|b| round1(b / GIB)),
                vram_total: (total_memory_bytes > 0.0).then(|| round1(total_memory_bytes / GIB)),
                fan: None,
                clock: None,
                vendor: Some("apple".to_string()),
                source: Some("ioreg".to_string()),
                integrated: true,
                hot_spot: None,
                mem_temp: None,
                mem_clock: None,
                shared_used: None,
                shared_total: None,
                power_pct: None,
                fan_rpm: None,
                temp_max: None,
                driver: None,
            });
        }
    }
    // Discrete first, then highest VRAM total (matches Gpus.Compose)
    out.sort_by(|a, b| {
        a.integrated.cmp(&b.integrated).then_with(|| {
            b.vram_total
                .unwrap_or(0.0)
                .total_cmp(&a.vram_total.unwrap_or(0.0))
        })
    });
    out
}
