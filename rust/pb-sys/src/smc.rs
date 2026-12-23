//! Rootless Apple Silicon SMC CPU & GPU die temperature reader (`agent/PhoneBox.Agent/Unix/AppleSmc.cs`).

use std::ffi::{c_char, c_void};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::cpu_mem::round1;

const STRUCT_SIZE: usize = 80; // SMCKeyData_t
const HANDLE_YPC_EVENT: u32 = 2; // kSMCHandleYPCEvent
const CMD_READ_KEY: u8 = 5;
const CMD_READ_INDEX: u8 = 8;
const CMD_READ_KEY_INFO: u8 = 9;
const FLOAT_TYPE: u32 = 0x666C_7420; // "flt "
const FPE2_TYPE: u32 = 0x6670_6532; // "fpe2"
const SP78_TYPE: u32 = 0x7370_3738; // "sp78"
const UI8_TYPE: u32 = 0x7569_3820; // "ui8 "
const MAX_KEYS: u32 = 4096;
const MAX_FANS: usize = 4;
const MAX_CPU_KEYS: usize = 10;
const MAX_GPU_KEYS: usize = 8;
const MAX_SSD_KEYS: usize = 4;
const MAX_BATTERY_KEYS: usize = 3;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> u32;
    fn IOServiceOpen(service: u32, owning_task: u32, kind: u32, connect: *mut u32) -> i32;
    fn IOServiceClose(connect: u32) -> i32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IOConnectCallStructMethod(
        connection: u32,
        selector: u32,
        input_struct: *const u8,
        input_struct_cnt: usize,
        output_struct: *mut u8,
        output_struct_cnt: *mut usize,
    ) -> i32;
}

unsafe extern "C" {
    fn mach_task_self() -> u32;
}

pub fn four_cc(key: &str) -> u32 {
    let b = key.as_bytes();
    if b.len() != 4 {
        return 0;
    }
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

pub fn key_name(key: u32) -> String {
    let b = key.to_be_bytes();
    String::from_utf8_lossy(&b).into_owned()
}

/// `"Tp*"`, `"Te*"`, or `"Ts*"` excluding `"Ts*P"` (`AppleSmc.IsCpuKey`).
pub fn is_cpu_key(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() == 4
        && (name.starts_with("Tp")
            || name.starts_with("Te")
            || (name.starts_with("Ts") && b[3] != b'P'))
}

/// `"Tg*"` (`AppleSmc.IsGpuKey`).
pub fn is_gpu_key(name: &str) -> bool {
    name.len() == 4 && name.starts_with("Tg")
}

/// Apple Silicon SSD / NAND thermal sensors (`TH0a`, `TH0b`, `TH0x`, `TN00`..`TN09`).
pub fn is_ssd_key(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() == 4 && is_ssd_key_bytes([b[0], b[1], b[2], b[3]])
}

/// Battery thermal sensors (`TB0T`, `TB1T`, `TB2T`).
pub fn is_battery_key(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() == 4 && is_battery_key_bytes([b[0], b[1], b[2], b[3]])
}

#[derive(Debug, Clone, PartialEq)]
pub struct FanReading {
    pub index: usize,
    pub name: String,
    pub rpm: f64,
    pub min_rpm: f64,
    pub max_rpm: f64,
    pub target_rpm: f64,
    pub manual: bool,
    pub pct: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SmcPowerReading {
    pub system_w: Option<f64>,
    pub adapter_w: Option<f64>,
    pub battery_w: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SmcThermalReading {
    pub cpu_temp: Option<f64>,
    pub gpu_temp: Option<f64>,
    pub ssd_temp: Option<f64>,
    pub battery_temp: Option<f64>,
    pub fans: Vec<FanReading>,
    pub power: SmcPowerReading,
}

/// Average of finite readings in `(10.0, 150.0]` °C rounded to 0.1°C (`AppleSmc.Average`).
pub fn average_temps(values: &[Option<f64>]) -> Option<f64> {
    let mut sum = 0.0f64;
    let mut count = 0usize;
    for &v in values.iter().flatten() {
        if v.is_finite() && v > 10.0 && v <= 150.0 {
            sum += v;
            count += 1;
        }
    }
    (count > 0).then(|| round1(sum / (count as f64)))
}

/// Picks up to `max_len` evenly spaced representative keys from a sorted SMC sensor list.
/// Cuts per-sample `IOConnectCallStructMethod` Mach traps (~200 us each) while keeping die average within ~0.1 C.
pub fn select_representative_keys(keys: &[u32], max_len: usize) -> Vec<u32> {
    if max_len == 0 || keys.len() <= max_len {
        return keys.to_vec();
    }
    let mut out = Vec::with_capacity(max_len);
    for i in 0..max_len {
        let idx = (i * keys.len()) / max_len;
        out.push(keys[idx]);
    }
    out
}

#[derive(Clone, Copy)]
struct SharedTemps {
    cpu: Option<f64>,
    gpu: Option<f64>,
    at: Instant,
}

static SHARED_TEMPS: OnceLock<Mutex<Option<SharedTemps>>> = OnceLock::new();

/// Publishes the latest SMC `(cpu_temp, gpu_temp)` reading so `SystemMonitor` and `ThermalMonitor`
/// share a single SMC poll instead of reading duplicate keys across two IOKit connections.
pub fn publish_shared_temps(cpu: Option<f64>, gpu: Option<f64>) {
    if cpu.is_none() && gpu.is_none() {
        return;
    }
    let slot = SHARED_TEMPS.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = slot.lock() {
        *g = Some(SharedTemps {
            cpu,
            gpu,
            at: Instant::now(),
        });
    }
}

/// Returns a recently published SMC `(cpu_temp, gpu_temp)` if captured within `max_age`.
pub fn recent_shared_temps(max_age: Duration) -> Option<(Option<f64>, Option<f64>)> {
    let slot = SHARED_TEMPS.get()?;
    let g = slot.lock().ok()?;
    let entry = (*g)?;
    (entry.at.elapsed() <= max_age).then_some((entry.cpu, entry.gpu))
}

#[cfg(test)]
pub fn clear_shared_temps() {
    if let Some(slot) = SHARED_TEMPS.get()
        && let Ok(mut g) = slot.lock()
    {
        *g = None;
    }
}

#[derive(Clone, Copy)]
struct CachedKey {
    key: u32,
    size: u8,
    data_type: u32,
}

#[derive(Clone)]
struct DiscoveredFan {
    index: usize,
    name: String,
    min_rpm: f64,
    max_rpm: f64,
    ac_key: Option<CachedKey>,
    tg_key: Option<CachedKey>,
    md_key: Option<CachedKey>,
}

#[derive(Clone)]
struct DiscoveredKeys {
    cpu_keys: Vec<u32>,
    gpu_keys: Vec<u32>,
    ssd_keys: Vec<u32>,
    battery_keys: Vec<u32>,
    fans: Vec<DiscoveredFan>,
    has_pstr: bool,
    has_pdtr: bool,
    has_ppbr: bool,
}

pub struct AppleSmc {
    conn: u32,
    keys: DiscoveredKeys,
}

static DISCOVERED_KEYS: OnceLock<DiscoveredKeys> = OnceLock::new();

fn is_cpu_key_bytes(b: [u8; 4]) -> bool {
    (b[0] == b'T' && (b[1] == b'p' || b[1] == b'e'))
        || (b[0] == b'T' && b[1] == b's' && b[3] != b'P')
}

fn is_gpu_key_bytes(b: [u8; 4]) -> bool {
    b[0] == b'T' && b[1] == b'g'
}

fn is_ssd_key_bytes(b: [u8; 4]) -> bool {
    (b[0] == b'T' && b[1] == b'H' && b[2] == b'0' && b[3].is_ascii_lowercase())
        || (b[0] == b'T' && b[1] == b'N' && b[2] == b'0' && b[3].is_ascii_digit())
}

fn is_battery_key_bytes(b: [u8; 4]) -> bool {
    b[0] == b'T' && b[1] == b'B' && b[2].is_ascii_digit() && b[3] == b'T'
}

fn fan_label(index: usize, total: usize) -> String {
    match (total, index) {
        (1, 0) => "Main fan".to_string(),
        (2, 0) => "Left fan".to_string(),
        (2, 1) => "Right fan".to_string(),
        _ => format!("Fan {}", index + 1),
    }
}

impl AppleSmc {
    /// Opens `AppleSMC` and discovers readable `"flt "` CPU/GPU/SSD/battery temperature, fan, and power keys (`aarch64` macOS only).
    /// Hardware key tables are discovered once per process and reused across idle close/reopen cycles.
    pub fn open() -> Option<Self> {
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            return None;
        }
        // SAFETY: `IOServiceMatching` dict is consumed by `IOServiceGetMatchingService`.
        let matching = unsafe { IOServiceMatching(c"AppleSMC".as_ptr()) };
        if matching.is_null() {
            return None;
        }
        let service = unsafe { IOServiceGetMatchingService(0, matching) };
        if service == 0 {
            return None;
        }
        let mut conn: u32 = 0;
        let rc = unsafe { IOServiceOpen(service, mach_task_self(), 0, &mut conn) };
        unsafe { IOObjectRelease(service) };
        if rc != 0 || conn == 0 {
            return None;
        }
        if let Some(keys) = DISCOVERED_KEYS.get() {
            return Some(Self {
                conn,
                keys: keys.clone(),
            });
        }
        let mut smc = Self {
            conn,
            keys: DiscoveredKeys {
                cpu_keys: Vec::new(),
                gpu_keys: Vec::new(),
                ssd_keys: Vec::new(),
                battery_keys: Vec::new(),
                fans: Vec::new(),
                has_pstr: false,
                has_pdtr: false,
                has_ppbr: false,
            },
        };
        if !smc.find_keys() {
            return None;
        }
        let _ = DISCOVERED_KEYS.set(smc.keys.clone());
        Some(smc)
    }

    fn avg_group(&self, keys: &[u32], max_c: f64) -> (bool, Option<f64>) {
        let mut any_ok = false;
        let mut sum = 0.0f64;
        let mut cnt = 0usize;
        for &k in keys {
            if let Some(v) = self.read_float_cached(k) {
                any_ok = true;
                if v.is_finite() && v > 10.0 && v <= max_c {
                    sum += v;
                    cnt += 1;
                }
            }
        }
        (any_ok, (cnt > 0).then(|| round1(sum / (cnt as f64))))
    }

    /// Reads `(cpu_temp_c, gpu_temp_c)`. Returns `None` if all keys stopped answering (reconnect needed).
    /// Intentionally does not publish into `SHARED_TEMPS` so `SystemMonitor` never feeds its own cache.
    pub fn read(&self) -> Option<(Option<f64>, Option<f64>)> {
        let (c_ok, cpu_avg) = self.avg_group(&self.keys.cpu_keys, 150.0);
        let (g_ok, gpu_avg) = self.avg_group(&self.keys.gpu_keys, 150.0);
        if !c_ok && !g_ok {
            return None;
        }
        Some((cpu_avg, gpu_avg))
    }

    /// Reads full thermal, fan, and power telemetry in a single rootless SMC session.
    /// Uses single-trap cached key descriptors and static fan limits discovered once at open.
    pub fn read_thermal(&self) -> Option<SmcThermalReading> {
        let (c_ok, cpu_temp) = self.avg_group(&self.keys.cpu_keys, 150.0);
        let (g_ok, gpu_temp) = self.avg_group(&self.keys.gpu_keys, 150.0);
        let (s_ok, ssd_temp) = self.avg_group(&self.keys.ssd_keys, 120.0);
        let (b_ok, battery_temp) = self.avg_group(&self.keys.battery_keys, 90.0);

        let mut fans = Vec::with_capacity(self.keys.fans.len());
        for fan in &self.keys.fans {
            let rpm = fan
                .ac_key
                .and_then(|k| self.read_cached_number(k))
                .unwrap_or(0.0)
                .max(0.0);
            let min_rpm = fan.min_rpm;
            let max_rpm = fan.max_rpm;
            let target_rpm = fan
                .tg_key
                .and_then(|k| self.read_cached_number(k))
                .unwrap_or(rpm)
                .max(0.0);
            let mode_raw = fan.md_key.and_then(|k| self.read_cached_u8(k)).unwrap_or(0);
            let pct = if max_rpm > 0.0 && rpm > 0.0 {
                ((rpm / max_rpm) * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            fans.push(FanReading {
                index: fan.index,
                name: fan.name.clone(),
                rpm: rpm.round(),
                min_rpm,
                max_rpm,
                target_rpm: target_rpm.round(),
                manual: mode_raw != 0,
                pct: round1(pct),
            });
        }

        let system_w = self
            .keys
            .has_pstr
            .then(|| self.read_float_cached(four_cc("PSTR")))
            .flatten()
            .filter(|v| v.is_finite() && *v >= 0.0 && *v <= 500.0)
            .map(round1);
        let adapter_w = self
            .keys
            .has_pdtr
            .then(|| self.read_float_cached(four_cc("PDTR")))
            .flatten()
            .filter(|v| v.is_finite() && *v >= 0.0 && *v <= 500.0)
            .map(round1);
        let battery_w = self
            .keys
            .has_ppbr
            .then(|| self.read_float_cached(four_cc("PPBR")))
            .flatten()
            .filter(|v| v.is_finite() && (-300.0..=300.0).contains(v))
            .map(round1);

        if !c_ok && !g_ok && !s_ok && !b_ok && fans.is_empty() && system_w.is_none() {
            return None;
        }
        publish_shared_temps(cpu_temp, gpu_temp);
        Some(SmcThermalReading {
            cpu_temp,
            gpu_temp,
            ssd_temp,
            battery_temp,
            fans,
            power: SmcPowerReading {
                system_w,
                adapter_w,
                battery_w,
            },
        })
    }

    pub fn key_counts(&self) -> (usize, usize) {
        (self.keys.cpu_keys.len(), self.keys.gpu_keys.len())
    }

    fn find_keys(&mut self) -> bool {
        let count = match self.read_raw(four_cc("#KEY"), None) {
            Some(data) if data.len() == 4 => {
                u32::from_be_bytes([data[0], data[1], data[2], data[3]])
            }
            _ => 0,
        };
        let mut cpu_valid = Vec::new();
        let mut cpu_all = Vec::new();
        let mut gpu_valid = Vec::new();
        let mut gpu_all = Vec::new();
        let mut ssd_valid = Vec::new();
        let mut ssd_all = Vec::new();
        let mut bat_valid = Vec::new();
        let mut bat_all = Vec::new();
        let limit = count.min(MAX_KEYS);
        for i in 0..limit {
            let mut input = [0u8; STRUCT_SIZE];
            input[42] = CMD_READ_INDEX;
            input[44..48].copy_from_slice(&i.to_le_bytes());
            let Some(output) = self.call(&input) else {
                continue;
            };
            let key = u32::from_le_bytes([output[0], output[1], output[2], output[3]]);
            let bytes = key.to_be_bytes();
            let is_cpu = is_cpu_key_bytes(bytes);
            let is_gpu = !is_cpu && is_gpu_key_bytes(bytes);
            let is_ssd = !is_cpu && !is_gpu && is_ssd_key_bytes(bytes);
            let is_bat = !is_cpu && !is_gpu && !is_ssd && is_battery_key_bytes(bytes);
            if !is_cpu && !is_gpu && !is_ssd && !is_bat {
                continue;
            }
            let Some(val) = self.read_float(key) else {
                continue;
            };
            let plausible = val.is_finite() && val > 5.0 && val <= 150.0;
            if is_cpu {
                cpu_all.push(key);
                if plausible {
                    cpu_valid.push(key);
                }
            } else if is_gpu {
                gpu_all.push(key);
                if plausible {
                    gpu_valid.push(key);
                }
            } else if is_ssd {
                ssd_all.push(key);
                if plausible {
                    ssd_valid.push(key);
                }
            } else {
                bat_all.push(key);
                if plausible {
                    bat_valid.push(key);
                }
            }
        }
        let pick = |valid: Vec<u32>, all: Vec<u32>, max_len: usize| -> Vec<u32> {
            let src = if !valid.is_empty() { valid } else { all };
            select_representative_keys(&src, max_len)
        };
        self.keys.cpu_keys = pick(cpu_valid, cpu_all, MAX_CPU_KEYS);
        self.keys.gpu_keys = pick(gpu_valid, gpu_all, MAX_GPU_KEYS);
        self.keys.ssd_keys = pick(ssd_valid, ssd_all, MAX_SSD_KEYS);
        self.keys.battery_keys = pick(bat_valid, bat_all, MAX_BATTERY_KEYS);

        let fan_count = self
            .read_u8(four_cc("FNum"))
            .map(|n| usize::from(n).min(MAX_FANS))
            .unwrap_or(0);
        self.keys.fans.clear();
        for i in 0..fan_count {
            let d = char::from_digit(i as u32, 10).unwrap_or('0');
            let min_rpm = self
                .read_number(four_cc(&format!("F{d}Mn")))
                .unwrap_or(0.0)
                .max(0.0)
                .round();
            let max_rpm = self
                .read_number(four_cc(&format!("F{d}Mx")))
                .unwrap_or(0.0)
                .max(min_rpm)
                .round();
            let ac_key = self.probe_key_info(four_cc(&format!("F{d}Ac")));
            let tg_key = self.probe_key_info(four_cc(&format!("F{d}Tg")));
            let md_key = self
                .probe_key_info(four_cc(&format!("F{d}md")))
                .filter(|k| k.data_type == UI8_TYPE && k.size == 1)
                .or_else(|| {
                    self.probe_key_info(four_cc(&format!("F{d}Md")))
                        .filter(|k| k.data_type == UI8_TYPE && k.size == 1)
                });
            self.keys.fans.push(DiscoveredFan {
                index: i,
                name: fan_label(i, fan_count),
                min_rpm,
                max_rpm,
                ac_key,
                tg_key,
                md_key,
            });
        }
        self.keys.has_pstr = self.read_float(four_cc("PSTR")).is_some();
        self.keys.has_pdtr = self.read_float(four_cc("PDTR")).is_some();
        self.keys.has_ppbr = self.read_float(four_cc("PPBR")).is_some();

        !self.keys.cpu_keys.is_empty()
            || !self.keys.gpu_keys.is_empty()
            || !self.keys.fans.is_empty()
            || !self.keys.ssd_keys.is_empty()
    }

    fn probe_key_info(&self, key: u32) -> Option<CachedKey> {
        let mut input = [0u8; STRUCT_SIZE];
        input[0..4].copy_from_slice(&key.to_le_bytes());
        input[42] = CMD_READ_KEY_INFO;
        let info = self.call(&input)?;
        if info[40] != 0 {
            return None;
        }
        let size = u32::from_le_bytes([info[28], info[29], info[30], info[31]]) as usize;
        let data_type = u32::from_le_bytes([info[32], info[33], info[34], info[35]]);
        if size == 0 || size > 32 {
            return None;
        }
        Some(CachedKey {
            key,
            size: size as u8,
            data_type,
        })
    }

    fn read_cached_number(&self, spec: CachedKey) -> Option<f64> {
        let size = usize::from(spec.size);
        let mut input = [0u8; STRUCT_SIZE];
        input[0..4].copy_from_slice(&spec.key.to_le_bytes());
        input[28..32].copy_from_slice(&u32::from(spec.size).to_le_bytes());
        input[42] = CMD_READ_KEY;
        let output = self.call(&input)?;
        if output[40] != 0 {
            return None;
        }
        let d = &output[48..48 + size];
        match (spec.data_type, size) {
            (FLOAT_TYPE, 4) => Some(f64::from(f32::from_le_bytes([d[0], d[1], d[2], d[3]]))),
            (FPE2_TYPE, 2) => Some(f64::from(u16::from_be_bytes([d[0], d[1]])) / 4.0),
            (SP78_TYPE, 2) => Some(f64::from(i16::from_be_bytes([d[0], d[1]])) / 256.0),
            (UI8_TYPE, 1) => Some(f64::from(d[0])),
            _ => None,
        }
    }

    fn read_cached_u8(&self, spec: CachedKey) -> Option<u8> {
        if spec.data_type != UI8_TYPE || spec.size != 1 {
            return None;
        }
        let mut input = [0u8; STRUCT_SIZE];
        input[0..4].copy_from_slice(&spec.key.to_le_bytes());
        input[28..32].copy_from_slice(&1u32.to_le_bytes());
        input[42] = CMD_READ_KEY;
        let output = self.call(&input)?;
        if output[40] != 0 {
            return None;
        }
        Some(output[48])
    }

    fn read_u8(&self, key: u32) -> Option<u8> {
        let data = self.read_raw(key, Some(UI8_TYPE))?;
        data.first().copied()
    }

    fn read_number(&self, key: u32) -> Option<f64> {
        let mut input = [0u8; STRUCT_SIZE];
        input[0..4].copy_from_slice(&key.to_le_bytes());
        input[42] = CMD_READ_KEY_INFO;
        let info = self.call(&input)?;
        if info[40] != 0 {
            return None;
        }
        let size = u32::from_le_bytes([info[28], info[29], info[30], info[31]]) as usize;
        let data_type = u32::from_le_bytes([info[32], info[33], info[34], info[35]]);
        if size == 0 || size > 32 {
            return None;
        }
        input[42] = CMD_READ_KEY;
        input[28..32].copy_from_slice(&(size as u32).to_le_bytes());
        let output = self.call(&input)?;
        if output[40] != 0 {
            return None;
        }
        let d = &output[48..48 + size];
        match (data_type, size) {
            (FLOAT_TYPE, 4) => Some(f64::from(f32::from_le_bytes([d[0], d[1], d[2], d[3]]))),
            (FPE2_TYPE, 2) => Some(f64::from(u16::from_be_bytes([d[0], d[1]])) / 4.0),
            (SP78_TYPE, 2) => Some(f64::from(i16::from_be_bytes([d[0], d[1]])) / 256.0),
            (UI8_TYPE, 1) => Some(f64::from(d[0])),
            _ => None,
        }
    }

    /// Single-trap stack-only float read for keys already verified as 4-byte `"flt "` during discovery.
    fn read_float_cached(&self, key: u32) -> Option<f64> {
        let mut input = [0u8; STRUCT_SIZE];
        input[0..4].copy_from_slice(&key.to_le_bytes());
        input[28..32].copy_from_slice(&4u32.to_le_bytes());
        input[42] = CMD_READ_KEY;
        let output = self.call(&input)?;
        if output[40] != 0 {
            return None;
        }
        Some(f64::from(f32::from_le_bytes([
            output[48], output[49], output[50], output[51],
        ])))
    }

    fn read_float(&self, key: u32) -> Option<f64> {
        let data = self.read_raw(key, Some(FLOAT_TYPE))?;
        if data.len() != 4 {
            return None;
        }
        Some(f64::from(f32::from_le_bytes([
            data[0], data[1], data[2], data[3],
        ])))
    }

    fn read_raw(&self, key: u32, expected_type: Option<u32>) -> Option<Vec<u8>> {
        let mut input = [0u8; STRUCT_SIZE];
        input[0..4].copy_from_slice(&key.to_le_bytes());
        input[42] = CMD_READ_KEY_INFO;
        let info = self.call(&input)?;
        if info[40] != 0 {
            return None;
        }
        let size = u32::from_le_bytes([info[28], info[29], info[30], info[31]]) as usize;
        let data_type = u32::from_le_bytes([info[32], info[33], info[34], info[35]]);
        if size == 0 || size > 32 || expected_type.is_some_and(|t| data_type != t) {
            return None;
        }
        input[42] = CMD_READ_KEY;
        input[28..32].copy_from_slice(&(size as u32).to_le_bytes());
        let output = self.call(&input)?;
        if output[40] != 0 {
            return None;
        }
        Some(output[48..48 + size].to_vec())
    }

    fn call(&self, input: &[u8; STRUCT_SIZE]) -> Option<[u8; STRUCT_SIZE]> {
        if self.conn == 0 {
            return None;
        }
        let mut output = [0u8; STRUCT_SIZE];
        let mut out_size = STRUCT_SIZE;
        // SAFETY: both buffers are 80 bytes matching `SMCKeyData_t`.
        let rc = unsafe {
            IOConnectCallStructMethod(
                self.conn,
                HANDLE_YPC_EVENT,
                input.as_ptr(),
                STRUCT_SIZE,
                output.as_mut_ptr(),
                &mut out_size,
            )
        };
        (rc == 0).then_some(output)
    }
}

impl Drop for AppleSmc {
    fn drop(&mut self) {
        if self.conn != 0 {
            // SAFETY: closes owned IOKit user-client connection.
            unsafe { IOServiceClose(self.conn) };
            self.conn = 0;
        }
    }
}
