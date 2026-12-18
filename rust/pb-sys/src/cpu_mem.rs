//! Native macOS CPU, RAM, Swap, Uptime, and CPU brand queries via Mach & `sysctl`.
//! Zero subprocesses (`sysctl` / `vm_stat` eliminated).

use std::ffi::CStr;
use std::mem::{MaybeUninit, size_of};
use std::ptr;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const HOST_CPU_LOAD_INFO: i32 = 3;
const PROCESSOR_CPU_LOAD_INFO: i32 = 2;
const CPU_STATE_MAX: usize = 4;
const HOST_VM_INFO64: i32 = 4;
const HOST_VM_INFO64_COUNT: u32 = 104;
const CACHE_TTL: Duration = Duration::from_secs(5);
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MemoryBreakdown {
    pub used_gb: f64,
    pub total_gb: f64,
    pub active_gb: f64,
    pub wired_gb: f64,
    pub compressed_gb: f64,
    pub cached_gb: f64,
    pub free_gb: f64,
    pub pressure_pct: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct XswUsage {
    pub total: u64,
    pub avail: u64,
    pub used: u64,
    pub page_size: u32,
    pub encrypted: i32,
}

const _: () = assert!(size_of::<XswUsage>() == 32);

unsafe extern "C" {
    fn mach_host_self() -> u32;
    fn mach_task_self() -> u32;
    fn host_statistics(host: u32, flavor: i32, info: *mut u32, count: *mut u32) -> i32;
    fn host_statistics64(host: u32, flavor: i32, info: *mut u32, count: *mut u32) -> i32;
    fn host_page_size(host: u32, out_page_size: *mut usize) -> i32;
    fn host_processor_info(
        host: u32,
        flavor: i32,
        out_processor_count: *mut u32,
        out_processor_info: *mut *mut i32,
        out_processor_info_cnt: *mut u32,
    ) -> i32;
    fn vm_deallocate(target_task: u32, address: usize, size: usize) -> i32;
}

fn mac_host() -> u32 {
    static HOST: OnceLock<u32> = OnceLock::new();
    *HOST.get_or_init(|| {
        // SAFETY: `mach_host_self()` returns the send right to the host port; safe to cache for process lifetime.
        unsafe { mach_host_self() }
    })
}

pub fn page_size() -> u64 {
    static PAGE_SIZE: OnceLock<u64> = OnceLock::new();
    *PAGE_SIZE.get_or_init(|| {
        let mut sz: usize = 0;
        // SAFETY: `out_page_size` points to valid `usize`.
        let rc = unsafe { host_page_size(mac_host(), &mut sz) };
        if rc == 0 && sz > 0 { sz as u64 } else { 4096 }
    })
}

/// Cumulative CPU ticks `(idle, total)` via Mach `HOST_CPU_LOAD_INFO`.
/// Matches `UnixSystem.CpuTimes` (`Unix/UnixSystem.cs:11-19`).
pub fn cpu_times() -> (u64, u64) {
    let mut ticks = [0u32; 4]; // user, system, idle, nice
    let mut count = 4u32;
    // SAFETY: `ticks` has room for 4 `u32` values matching `count = 4`.
    let rc = unsafe {
        host_statistics(
            mac_host(),
            HOST_CPU_LOAD_INFO,
            ticks.as_mut_ptr(),
            &mut count,
        )
    };
    if rc != 0 {
        return (0, 0);
    }
    let total =
        u64::from(ticks[0]) + u64::from(ticks[1]) + u64::from(ticks[2]) + u64::from(ticks[3]);
    (u64::from(ticks[2]), total)
}

/// Per-core cumulative CPU ticks `(idle, total)` via Mach `host_processor_info(PROCESSOR_CPU_LOAD_INFO)`.
pub fn per_core_cpu_times() -> Vec<(u64, u64)> {
    let mut cpu_count: u32 = 0;
    let mut info_ptr: *mut i32 = ptr::null_mut();
    let mut info_cnt: u32 = 0;
    // SAFETY: Mach fills `cpu_count`, `info_ptr`, and `info_cnt`; we deallocate `info_ptr` via `vm_deallocate`.
    let rc = unsafe {
        host_processor_info(
            mac_host(),
            PROCESSOR_CPU_LOAD_INFO,
            &mut cpu_count,
            &mut info_ptr,
            &mut info_cnt,
        )
    };
    if rc != 0 || info_ptr.is_null() || cpu_count == 0 {
        return Vec::new();
    }
    let count = (cpu_count as usize).min((info_cnt as usize) / CPU_STATE_MAX);
    let mut out = Vec::with_capacity(count);
    // SAFETY: `info_ptr` points to at least `count * CPU_STATE_MAX` `i32` ticks.
    let slice = unsafe { std::slice::from_raw_parts(info_ptr, count * CPU_STATE_MAX) };
    for core in 0..count {
        let base = core * CPU_STATE_MAX;
        let user = slice[base] as u32;
        let sys = slice[base + 1] as u32;
        let idle = slice[base + 2] as u32;
        let nice = slice[base + 3] as u32;
        let total = u64::from(user) + u64::from(sys) + u64::from(idle) + u64::from(nice);
        out.push((u64::from(idle), total));
    }
    // SAFETY: Mach allocated `info_cnt * sizeof(i32)` bytes at `info_ptr` in our task VM map.
    unsafe {
        vm_deallocate(
            mach_task_self(),
            info_ptr as usize,
            (info_cnt as usize) * size_of::<i32>(),
        );
    }
    out
}

fn sysctl_u32(key: &CStr) -> Option<u32> {
    let mut n: u32 = 0;
    let mut size = size_of::<u32>();
    // SAFETY: `n` is a 4-byte `u32` matching `size`.
    let rc = unsafe {
        libc::sysctlbyname(
            key.as_ptr(),
            (&mut n as *mut u32).cast(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    };
    (rc == 0 && size == size_of::<u32>()).then_some(n)
}

/// `(p_cores, e_cores)` via Apple Silicon `hw.perflevel{0,1}.logicalcpu` (falls back cleanly on Intel).
pub fn perf_core_counts() -> (usize, usize) {
    static COUNTS: OnceLock<(usize, usize)> = OnceLock::new();
    *COUNTS.get_or_init(|| {
        let total = logical_cpus();
        let p = sysctl_u32(c"hw.perflevel0.logicalcpu").unwrap_or(0) as usize;
        let e = sysctl_u32(c"hw.perflevel1.logicalcpu").unwrap_or(0) as usize;
        if p > 0 || e > 0 {
            (p.min(total), e.min(total.saturating_sub(p.min(total))))
        } else {
            (total, 0)
        }
    })
}

/// Hardware model identifier via `sysctlbyname("hw.model")` (e.g. `"Mac17,12"`).
pub fn host_model() -> &'static str {
    static MODEL: OnceLock<String> = OnceLock::new();
    MODEL.get_or_init(|| {
        let mut len: usize = 0;
        let key = c"hw.model";
        // SAFETY: querying length with NULL buffer.
        if unsafe {
            libc::sysctlbyname(key.as_ptr(), ptr::null_mut(), &mut len, ptr::null_mut(), 0)
        } != 0
            || len == 0
            || len > 256
        {
            return "Mac".to_string();
        }
        let mut buf = vec![0u8; len];
        // SAFETY: `buf` has `len` writable bytes.
        if unsafe {
            libc::sysctlbyname(
                key.as_ptr(),
                buf.as_mut_ptr().cast(),
                &mut len,
                ptr::null_mut(),
                0,
            )
        } != 0
        {
            return "Mac".to_string();
        }
        let end = buf
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(len.min(buf.len()));
        let s = std::str::from_utf8(&buf[..end]).unwrap_or("").trim();
        if s.is_empty() {
            "Mac".to_string()
        } else {
            s.to_string()
        }
    })
}

/// CPU brand string via `sysctlbyname("machdep.cpu.brand_string")` (cached once, zero subprocesses).
pub fn cpu_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        let mut len: usize = 0;
        let key = c"machdep.cpu.brand_string";
        // SAFETY: querying length with NULL buffer.
        if unsafe {
            libc::sysctlbyname(key.as_ptr(), ptr::null_mut(), &mut len, ptr::null_mut(), 0)
        } != 0
            || len == 0
            || len > 512
        {
            return "CPU".to_string();
        }
        let mut buf = vec![0u8; len];
        // SAFETY: `buf` has `len` writable bytes.
        if unsafe {
            libc::sysctlbyname(
                key.as_ptr(),
                buf.as_mut_ptr().cast(),
                &mut len,
                ptr::null_mut(),
                0,
            )
        } != 0
        {
            return "CPU".to_string();
        }
        let end = buf
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(len.min(buf.len()));
        let s = std::str::from_utf8(&buf[..end]).unwrap_or("").trim();
        if s.is_empty() {
            "CPU".to_string()
        } else {
            s.to_string()
        }
    })
}

/// Total physical memory in bytes via `sysctlbyname("hw.memsize")` (cached permanently).
pub fn total_memory_bytes() -> u64 {
    static TOTAL: OnceLock<u64> = OnceLock::new();
    *TOTAL.get_or_init(|| {
        let mut total: u64 = 0;
        let mut size = size_of::<u64>();
        // SAFETY: `total` is an 8-byte buffer matching `size`.
        let rc = unsafe {
            libc::sysctlbyname(
                c"hw.memsize".as_ptr(),
                (&mut total as *mut u64).cast(),
                &mut size,
                ptr::null_mut(),
                0,
            )
        };
        if rc == 0 && size == size_of::<u64>() {
            total
        } else {
            0
        }
    })
}

/// Activity Monitor RAM formula matching `UnixSystem.MacUsedMemoryBytes` (`UnixSystem.cs:122-128`).
pub fn mac_used_memory_bytes(
    internal_pages: u32,
    purgeable_pages: u32,
    active_pages: u32,
    wire_pages: u32,
    compressor_pages: u32,
    page_sz: u64,
) -> f64 {
    let app = if internal_pages > 0 {
        f64::from(internal_pages).saturating_sub_f64(f64::from(purgeable_pages))
    } else {
        f64::from(active_pages)
    };
    (app + f64::from(wire_pages) + f64::from(compressor_pages)) * (page_sz as f64)
}

trait NonNegSub {
    fn saturating_sub_f64(self, rhs: f64) -> f64;
}
impl NonNegSub for f64 {
    fn saturating_sub_f64(self, rhs: f64) -> f64 {
        (self - rhs).max(0.0)
    }
}

struct TimedCache<T> {
    at: Option<Instant>,
    val: T,
}

fn read_vm_stats64() -> Option<[u32; HOST_VM_INFO64_COUNT as usize]> {
    let mut info = [0u32; HOST_VM_INFO64_COUNT as usize];
    let mut count = HOST_VM_INFO64_COUNT;
    // SAFETY: `info` has `HOST_VM_INFO64_COUNT` `u32` elements.
    let rc =
        unsafe { host_statistics64(mac_host(), HOST_VM_INFO64, info.as_mut_ptr(), &mut count) };
    if rc == 0 && count > 35 {
        Some(info)
    } else {
        None
    }
}

/// `(used_bytes, total_bytes)` RAM, cached 5 s matching `UnixSystem.Memory()`.
pub fn memory_bytes() -> (f64, f64) {
    static CACHE: OnceLock<Mutex<TimedCache<(f64, f64)>>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| {
        Mutex::new(TimedCache {
            at: None,
            val: (0.0, 0.0),
        })
    });
    let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if let Some(at) = g.at
        && now.duration_since(at) < CACHE_TTL
        && g.val.1 > 0.0
    {
        return g.val;
    }
    let total = total_memory_bytes() as f64;
    let used = match read_vm_stats64() {
        Some(info) => mac_used_memory_bytes(
            info[35], // internal
            info[22], // purgeable
            info[1],  // active
            info[3],  // wire
            info[32], // compressor
            page_size(),
        ),
        None => 0.0,
    };
    g.at = Some(now);
    g.val = (used, total);
    g.val
}

/// Detailed memory composition (App/Active, Wired, Compressed, Cached, Free) for segmented memory HUDs.
pub fn memory_breakdown() -> MemoryBreakdown {
    let total_bytes = total_memory_bytes() as f64;
    if total_bytes <= 0.0 {
        return MemoryBreakdown::default();
    }
    let ps = page_size() as f64;
    let Some(info) = read_vm_stats64() else {
        return MemoryBreakdown {
            total_gb: bytes_to_gb_round1(total_bytes),
            free_gb: bytes_to_gb_round1(total_bytes),
            ..MemoryBreakdown::default()
        };
    };
    let app_pages = if info[35] > 0 {
        f64::from(info[35]).saturating_sub_f64(f64::from(info[22]))
    } else {
        f64::from(info[1])
    };
    let active_bytes = (app_pages * ps).min(total_bytes);
    let wired_bytes = (f64::from(info[3]) * ps).min(total_bytes);
    let compressed_bytes = (f64::from(info[32]) * ps).min(total_bytes);
    let used_bytes = (active_bytes + wired_bytes + compressed_bytes).min(total_bytes);
    let cached_raw = (f64::from(info[34]) + f64::from(info[22])) * ps;
    let cached_bytes = cached_raw.min((total_bytes - used_bytes).max(0.0));
    let free_bytes = (total_bytes - used_bytes - cached_bytes).max(0.0);
    let pressure_pct = round1(((used_bytes / total_bytes) * 100.0).clamp(0.0, 100.0));
    MemoryBreakdown {
        used_gb: bytes_to_gb_round1(used_bytes),
        total_gb: bytes_to_gb_round1(total_bytes),
        active_gb: bytes_to_gb_round1(active_bytes),
        wired_gb: bytes_to_gb_round1(wired_bytes),
        compressed_gb: bytes_to_gb_round1(compressed_bytes),
        cached_gb: bytes_to_gb_round1(cached_bytes),
        free_gb: bytes_to_gb_round1(free_bytes),
        pressure_pct,
    }
}

/// Wired kernel memory in bytes via Mach `HOST_VM_INFO64` (replaces `vm_stat` subprocess for PID 0).
pub fn kernel_wired_bytes() -> u64 {
    static CACHE: OnceLock<Mutex<TimedCache<u64>>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| Mutex::new(TimedCache { at: None, val: 0 }));
    let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if let Some(at) = g.at
        && now.duration_since(at) < Duration::from_secs(2)
    {
        return g.val;
    }
    let bytes = read_vm_stats64()
        .map(|info| u64::from(info[3]) * page_size())
        .unwrap_or(0);
    g.at = Some(now);
    g.val = bytes;
    bytes
}

/// `(used_bytes, total_bytes)` Swap via `sysctlbyname("vm.swapusage")`, cached 5 s.
pub fn swap_bytes() -> (f64, f64) {
    static CACHE: OnceLock<Mutex<TimedCache<(f64, f64)>>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| {
        Mutex::new(TimedCache {
            at: None,
            val: (0.0, 0.0),
        })
    });
    let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if let Some(at) = g.at
        && now.duration_since(at) < CACHE_TTL
    {
        return g.val;
    }
    let mut usage = MaybeUninit::<XswUsage>::zeroed();
    let mut size = size_of::<XswUsage>();
    // SAFETY: `usage` is a 32-byte `XswUsage` buffer matching `size`.
    let rc = unsafe {
        libc::sysctlbyname(
            c"vm.swapusage".as_ptr(),
            usage.as_mut_ptr().cast(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    };
    let val = if rc == 0 && size >= size_of::<XswUsage>() {
        // SAFETY: `sysctlbyname` succeeded and filled `size >= sizeof(XswUsage)`.
        let u = unsafe { usage.assume_init() };
        if u.total > 0 {
            ((u.used.min(u.total)) as f64, u.total as f64)
        } else {
            (0.0, 0.0)
        }
    } else {
        (0.0, 0.0)
    };
    g.at = Some(now);
    g.val = val;
    val
}

/// Swap in GB rounded to 0.01 GB (min total 0.01 GB), matching `SystemMonitor.SwapGb`.
pub fn swap_gb(used_bytes: f64, total_bytes: f64) -> (Option<f64>, Option<f64>) {
    if !total_bytes.is_finite() || total_bytes <= 0.0 {
        return (None, None);
    }
    let total = ((total_bytes / GIB) * 100.0).round() / 100.0;
    let total = total.max(0.01);
    let used = (((used_bytes / GIB) * 100.0).round() / 100.0).clamp(0.0, total);
    (Some(used), Some(total))
}

/// Seconds since boot INCLUDING sleep time (`CLOCK_MONOTONIC` on macOS, matching `uptime(1)`).
pub fn uptime_seconds() -> i64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid `libc::timespec`.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) } == 0 && ts.tv_sec > 0 {
        ts.tv_sec
    } else {
        0
    }
}

/// Logical CPU count via `sysctlbyname("hw.ncpu")`.
pub fn logical_cpus() -> usize {
    static NCPU: OnceLock<usize> = OnceLock::new();
    *NCPU.get_or_init(|| {
        let mut n: u32 = 0;
        let mut size = size_of::<u32>();
        // SAFETY: `n` is a 4-byte `u32` matching `size`.
        let rc = unsafe {
            libc::sysctlbyname(
                c"hw.ncpu".as_ptr(),
                (&mut n as *mut u32).cast(),
                &mut size,
                ptr::null_mut(),
                0,
            )
        };
        if rc == 0 && n > 0 { n as usize } else { 1 }
    })
}

/// Round to 1 decimal place (matching `Math.Round(x, 1)`).
pub fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

pub fn bytes_to_gb_round1(bytes: f64) -> f64 {
    round1(bytes / GIB)
}

/// Reads a C string from a fixed NUL-terminated `[c_char]` / `[u8]` slice.
pub fn c_str_from_bytes(buf: &[u8]) -> String {
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..len]).into_owned()
}

pub fn c_str_from_c_char(buf: &[libc::c_char]) -> String {
    // SAFETY: `buf` contains valid `c_char` bytes; we stop at NUL or slice end.
    let bytes: &[u8] = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast(), buf.len()) };
    if bytes.contains(&0)
        && let Ok(cs) = CStr::from_bytes_until_nul(bytes)
    {
        return cs.to_string_lossy().into_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}
