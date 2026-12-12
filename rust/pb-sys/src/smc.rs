//! Rootless Apple Silicon SMC CPU & GPU die temperature reader (`agent/PhoneBox.Agent/Unix/AppleSmc.cs`).

use std::ffi::{c_char, c_void};

use crate::cpu_mem::round1;

const STRUCT_SIZE: usize = 80; // SMCKeyData_t
const HANDLE_YPC_EVENT: u32 = 2; // kSMCHandleYPCEvent
const CMD_READ_KEY: u8 = 5;
const CMD_READ_INDEX: u8 = 8;
const CMD_READ_KEY_INFO: u8 = 9;
const FLOAT_TYPE: u32 = 0x666C_7420; // "flt "
const MAX_KEYS: u32 = 4096;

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

pub struct AppleSmc {
    conn: u32,
    cpu_keys: Vec<u32>,
    gpu_keys: Vec<u32>,
}

impl AppleSmc {
    /// Opens `AppleSMC` and discovers readable `"flt "` CPU/GPU temperature keys (`aarch64` macOS only).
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
        let mut smc = Self {
            conn,
            cpu_keys: Vec::new(),
            gpu_keys: Vec::new(),
        };
        if !smc.find_keys() {
            return None;
        }
        Some(smc)
    }

    /// Reads `(cpu_temp_c, gpu_temp_c)`. Returns `None` if all keys stopped answering (reconnect needed).
    pub fn read(&self) -> Option<(Option<f64>, Option<f64>)> {
        let cpu: Vec<Option<f64>> = self.cpu_keys.iter().map(|&k| self.read_float(k)).collect();
        let gpu: Vec<Option<f64>> = self.gpu_keys.iter().map(|&k| self.read_float(k)).collect();
        if cpu.iter().chain(gpu.iter()).all(Option::is_none) {
            return None;
        }
        Some((average_temps(&cpu), average_temps(&gpu)))
    }

    pub fn key_counts(&self) -> (usize, usize) {
        (self.cpu_keys.len(), self.gpu_keys.len())
    }

    fn find_keys(&mut self) -> bool {
        let count = match self.read_raw(four_cc("#KEY"), None) {
            Some(data) if data.len() == 4 => {
                u32::from_be_bytes([data[0], data[1], data[2], data[3]])
            }
            _ => 0,
        };
        let limit = count.min(MAX_KEYS);
        for i in 0..limit {
            let mut input = [0u8; STRUCT_SIZE];
            input[42] = CMD_READ_INDEX;
            input[44..48].copy_from_slice(&i.to_le_bytes());
            let Some(output) = self.call(&input) else {
                continue;
            };
            let key = u32::from_le_bytes([output[0], output[1], output[2], output[3]]);
            let name = key_name(key);
            let is_cpu = is_cpu_key(&name);
            if !is_cpu && !is_gpu_key(&name) {
                continue;
            }
            if self.read_float(key).is_none() {
                continue;
            }
            if is_cpu {
                self.cpu_keys.push(key);
            } else {
                self.gpu_keys.push(key);
            }
        }
        !self.cpu_keys.is_empty() || !self.gpu_keys.is_empty()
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
