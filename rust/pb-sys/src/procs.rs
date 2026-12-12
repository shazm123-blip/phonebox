//! Native macOS `libproc` + `KERN_PROC_ALL` + `KERN_PROCARGS2` ProcessMonitor.
//! Replaces all `ps` and `vm_stat` subprocesses (`ProcessMonitor.cs`, `Unix/UnixProc.cs`) and
//! replaces the 250 ms idle spin loop with `tokio::sync::Notify` (0 idle wakeups/s).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::Notify;

use crate::cpu_mem::{self, c_str_from_bytes, round1};
use crate::icons;

const PROC_PIDTASKALLINFO: libc::c_int = 2;
const PROC_TASKALLINFO_SIZE: usize = 232;
const PROC_PIDPATHINFO_MAXSIZE: usize = 4096;
const KINFO_PROC_SIZE: usize = 648;
const IDLE_WINDOW_MS: i64 = 15_000;

#[repr(C)]
struct MachTimebaseInfo {
    numer: u32,
    denom: u32,
}

unsafe extern "C" {
    fn proc_pidinfo(
        pid: libc::c_int,
        flavor: libc::c_int,
        arg: u64,
        buffer: *mut libc::c_void,
        buffersize: libc::c_int,
    ) -> libc::c_int;
    fn proc_pidpath(pid: libc::c_int, buffer: *mut libc::c_void, buffersize: u32) -> libc::c_int;
    fn mach_timebase_info(info: *mut MachTimebaseInfo) -> libc::c_int;
}

fn mach_timebase() -> (u64, u64) {
    static TB: OnceLock<(u64, u64)> = OnceLock::new();
    *TB.get_or_init(|| {
        let mut info = MachTimebaseInfo { numer: 1, denom: 1 };
        // SAFETY: `info` is a valid `MachTimebaseInfo`.
        if unsafe { mach_timebase_info(&mut info) } == 0 && info.denom > 0 {
            (u64::from(info.numer), u64::from(info.denom))
        } else {
            (1, 1)
        }
    })
}

fn mach_ticks_to_nanos(ticks: u64) -> u64 {
    let (numer, denom) = mach_timebase();
    ((u128::from(ticks) * u128::from(numer)) / u128::from(denom)) as u64
}

/// Exact case-insensitive protected set matching `UnixProc.Protected` (`Unix/UnixProc.cs:9-20`).
pub fn is_protected_name(name: &str) -> bool {
    const PROTECTED: &[&str] = &[
        "systemd",
        "init",
        "kthreadd",
        "xorg",
        "xwayland",
        "gnome-shell",
        "gnome-session-binary",
        "plasmashell",
        "kwin_x11",
        "kwin_wayland",
        "mutter",
        "pipewire",
        "pipewire-pulse",
        "wireplumber",
        "pulseaudio",
        "dbus-daemon",
        "dbus-broker",
        "sshd",
        "login",
        "gdm",
        "sddm",
        "lightdm",
        "networkmanager",
        "polkitd",
        "udisksd",
        "upowerd",
        "kernel_task",
        "launchd",
        "windowserver",
        "loginwindow",
        "dock",
        "finder",
        "systemuiserver",
        "coreaudiod",
        "mds",
        "mds_stores",
        "cfprefsd",
        "distnoted",
        "controlcenter",
        "notificationcenter",
        "phoneboxagent",
        "adb",
        "dotnet",
    ];
    let lower = name.to_ascii_lowercase();
    PROTECTED.contains(&lower.as_str())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcGroup {
    pub name: String,
    pub title: String,
    pub count: usize,
    pub cpu: f64,
    pub mem_mb: f64,
    pub locked: bool,
    pub has_icon: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcInstance {
    pub pid: i32,
    pub cpu: f64,
    pub mem_mb: f64,
    pub started_at: Option<i64>,
    pub session: Option<String>,
    pub window: Option<String>,
    pub args: Option<String>,
    pub locked: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcDetail {
    pub name: String,
    pub title: String,
    pub locked: bool,
    pub instances: Vec<ProcInstance>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KillResult {
    pub killed: usize,
    pub failed: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RawProc {
    pub pid: i32,
    pub ppid: i32,
    pub uid: u32,
    pub name: String,
    pub start_ms: i64,
    pub rss_bytes: u64,
    pub cpu_ns: Option<u64>,
}

/// Enumerates every process via `sysctl([CTL_KERN, KERN_PROC, KERN_PROC_ALL])` (rootless, includes PID 0/1)
/// and enriches readable processes with `proc_pidinfo(PROC_PIDTASKALLINFO)` in one pass (zero `ps` spawns).
pub fn read_all_procs() -> Vec<RawProc> {
    let mut mib: [libc::c_int; 3] = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL];
    let mut size: usize = 0;
    // SAFETY: querying buffer size for KERN_PROC_ALL.
    if unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            ptr::null_mut(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    } != 0
        || size < KINFO_PROC_SIZE
    {
        return Vec::new();
    }
    // Add headroom for processes spawned between size check and read
    let cap = size + KINFO_PROC_SIZE * 16;
    let mut buf = vec![0u8; cap];
    let mut actual = cap;
    // SAFETY: `buf` has `actual` writable bytes.
    if unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut actual,
            ptr::null_mut(),
            0,
        )
    } != 0
    {
        return Vec::new();
    }

    let count = actual / KINFO_PROC_SIZE;
    let mut out = Vec::with_capacity(count);
    let mut task_buf = [0u8; PROC_TASKALLINFO_SIZE];

    for i in 0..count {
        let base = i * KINFO_PROC_SIZE;
        let rec = &buf[base..base + KINFO_PROC_SIZE];
        // Offsets verified against macOS arm64 SDK:
        // p_starttime=0 (tv_sec i64, tv_usec i32), p_pid=40, p_comm=243 (17B), cr_uid=420, e_ppid=560
        let start_sec = i64::from_le_bytes(rec[0..8].try_into().expect("8B"));
        let start_usec = i32::from_le_bytes(rec[8..12].try_into().expect("4B"));
        let start_ms = start_sec.saturating_mul(1000) + i64::from(start_usec / 1000);
        let pid = i32::from_le_bytes(rec[40..44].try_into().expect("4B"));
        let comm = c_str_from_bytes(&rec[243..260]);
        let uid = u32::from_le_bytes(rec[420..424].try_into().expect("4B"));
        let ppid = i32::from_le_bytes(rec[560..564].try_into().expect("4B"));

        let mut name = if comm.is_empty() && pid == 0 {
            "kernel_task".to_string()
        } else {
            comm
        };
        let mut rss_bytes: u64 = 0;
        let mut cpu_ns: Option<u64> = None;

        // SAFETY: `task_buf` is 232 bytes matching `sizeof(struct proc_taskallinfo)`.
        let got = unsafe {
            proc_pidinfo(
                pid,
                PROC_PIDTASKALLINFO,
                0,
                task_buf.as_mut_ptr().cast(),
                PROC_TASKALLINFO_SIZE as libc::c_int,
            )
        };
        if got == PROC_TASKALLINFO_SIZE as libc::c_int {
            // pbi_name at offset 64 (32B) holds untruncated name up to 31 chars
            let full_name = c_str_from_bytes(&task_buf[64..96]);
            if !full_name.is_empty() {
                name = full_name;
            }
            // ptinfo starts at offset 136: resident_size=+8 (144), total_user=+16 (152), total_system=+24 (160)
            rss_bytes = u64::from_le_bytes(task_buf[144..152].try_into().expect("8B"));
            let user_ticks = u64::from_le_bytes(task_buf[152..160].try_into().expect("8B"));
            let sys_ticks = u64::from_le_bytes(task_buf[160..168].try_into().expect("8B"));
            cpu_ns = Some(mach_ticks_to_nanos(user_ticks.saturating_add(sys_ticks)));
        } else if pid == 0 {
            rss_bytes = cpu_mem::kernel_wired_bytes();
        }

        if !name.is_empty() {
            out.push(RawProc {
                pid,
                ppid,
                uid,
                name,
                start_ms,
                rss_bytes,
                cpu_ns,
            });
        }
    }

    out
}

/// Reads the full executable path of a PID via `libproc::proc_pidpath`.
pub fn proc_image_path(pid: i32) -> Option<String> {
    if pid <= 0 {
        return None;
    }
    let mut buf = [0u8; PROC_PIDPATHINFO_MAXSIZE];
    // SAFETY: `buf` has `PROC_PIDPATHINFO_MAXSIZE` writable bytes.
    let len = unsafe {
        proc_pidpath(
            pid,
            buf.as_mut_ptr().cast(),
            PROC_PIDPATHINFO_MAXSIZE as u32,
        )
    };
    if len > 0 {
        let s = c_str_from_bytes(&buf[..(len as usize).min(buf.len())]);
        (!s.is_empty()).then_some(s)
    } else {
        None
    }
}

/// Reads command-line arguments (excluding argv[0]) via `sysctl([CTL_KERN, KERN_PROCARGS2, pid])`.
pub fn proc_args(pid: i32) -> Option<String> {
    if pid <= 0 {
        return None;
    }
    let mut mib: [libc::c_int; 3] = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: usize = 0;
    // SAFETY: querying length for `KERN_PROCARGS2`.
    if unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            ptr::null_mut(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    } != 0
        || !(4..=256 * 1024).contains(&size)
    {
        return None;
    }
    let mut buf = vec![0u8; size];
    // SAFETY: `buf` has `size` writable bytes.
    if unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    } != 0
        || size < 4
    {
        return None;
    }
    let slice = &buf[..size];
    let argc = i32::from_le_bytes(slice[0..4].try_into().ok()?);
    if argc <= 1 {
        return None;
    }
    // Layout: [argc: i32][exec_path\0][\0...][argv[0]\0][argv[1]\0]...
    let mut pos = 4usize;
    while pos < slice.len() && slice[pos] != 0 {
        pos += 1;
    }
    while pos < slice.len() && slice[pos] == 0 {
        pos += 1;
    }
    let mut args = Vec::new();
    for idx in 0..argc {
        if pos >= slice.len() {
            break;
        }
        let start = pos;
        while pos < slice.len() && slice[pos] != 0 {
            pos += 1;
        }
        if idx > 0 {
            let s = String::from_utf8_lossy(&slice[start..pos]);
            if !s.is_empty() {
                args.push(s.into_owned());
            }
        }
        pos += 1; // skip NUL
    }
    let joined = args.join(" ");
    let trimmed = joined.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() > 140 {
        let short: String = trimmed.chars().take(137).collect();
        Some(format!("{short}…"))
    } else {
        Some(trimmed.to_string())
    }
}

/// `"Visual Studio Code"` for `/Applications/Visual Studio Code.app/...`, else `name` (`UnixProc.Title`).
pub fn bundle_title(name: &str, path: Option<&str>) -> String {
    if let Some(p) = path
        && let Some(idx) = p.find(".app/")
    {
        let app_base = &p[..idx];
        if let Some(fname) = Path::new(app_base).file_name().and_then(|s| s.to_str())
            && !fname.is_empty()
        {
            return fname.to_string();
        }
    }
    name.to_string()
}

/// Computes all descendant PIDs of `root`, guarding against PID reuse via start timestamps.
pub fn descendants(root: i32, all: &[RawProc]) -> Vec<i32> {
    let mut started: HashMap<i32, i64> = HashMap::with_capacity(all.len());
    let mut children: HashMap<i32, Vec<i32>> = HashMap::new();
    for p in all {
        started.insert(p.pid, p.start_ms);
        if p.ppid != p.pid {
            children.entry(p.ppid).or_default().push(p.pid);
        }
    }
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    seen.insert(root);
    let mut queue = VecDeque::new();
    queue.push_back(root);
    while let Some(parent) = queue.pop_front() {
        let Some(&parent_start) = started.get(&parent) else {
            continue;
        };
        if let Some(kids) = children.get(&parent) {
            for &kid in kids {
                if started.get(&kid).is_some_and(|&s| s >= parent_start) && seen.insert(kid) {
                    result.push(kid);
                    queue.push_back(kid);
                }
            }
        }
    }
    result
}

struct ProcState {
    groups: Vec<ProcGroup>,
    last_cpu: HashMap<i32, u64>,
    pid_cpu: HashMap<i32, f64>,
    last_ts: Option<Instant>,
    meta: HashMap<String, (String, Option<String>)>,
    icons: HashMap<String, Option<Vec<u8>>>,
}

/// Demand-driven native macOS `ProcessMonitor` (0 wakeups/s while idle).
pub struct ProcessMonitor {
    self_pid: i32,
    self_uid: u32,
    cores: f64,
    origin: Instant,
    last_request_ms: AtomicI64,
    wake: Notify,
    state: Mutex<ProcState>,
}

impl ProcessMonitor {
    pub fn new() -> Arc<Self> {
        let self_pid = std::process::id() as i32;
        // SAFETY: `geteuid()` has no failure mode.
        let self_uid = unsafe { libc::geteuid() };
        Arc::new(Self {
            self_pid,
            self_uid,
            cores: cpu_mem::logical_cpus().max(1) as f64,
            origin: Instant::now(),
            last_request_ms: AtomicI64::new(-IDLE_WINDOW_MS * 2),
            wake: Notify::new(),
            state: Mutex::new(ProcState {
                groups: Vec::new(),
                last_cpu: HashMap::new(),
                pid_cpu: HashMap::new(),
                last_ts: None,
                meta: HashMap::new(),
                icons: HashMap::new(),
            }),
        })
    }

    fn elapsed_ms(&self) -> i64 {
        self.origin.elapsed().as_millis() as i64
    }

    fn touch(&self) {
        self.last_request_ms
            .store(self.elapsed_ms(), Ordering::Relaxed);
        self.wake.notify_one();
    }

    fn active(&self) -> bool {
        self.elapsed_ms() - self.last_request_ms.load(Ordering::Relaxed) < IDLE_WINDOW_MS
    }

    /// Touches the demand timer and returns the current cached groups (`[]` on cold start, matching `.NET`).
    pub fn snapshot(&self) -> Vec<ProcGroup> {
        self.touch();
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .groups
            .clone()
    }

    /// Runs one synchronous sample pass (zero subprocesses).
    pub fn sample_now(&self) {
        let all = read_all_procs();
        let now = Instant::now();
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let elapsed = st
            .last_ts
            .map(|prev| now.saturating_duration_since(prev).as_secs_f64())
            .unwrap_or(0.0);
        st.last_ts = Some(now);

        let mut cpu_now: HashMap<i32, u64> = HashMap::with_capacity(all.len());
        let mut pid_cpu: HashMap<i32, f64> = HashMap::with_capacity(all.len());
        // key = lowercase name; value = (display_name, count, cpu, mem_bytes, locked, sample_pid)
        let mut acc: HashMap<String, (String, usize, f64, u64, bool, i32)> = HashMap::new();

        for p in &all {
            let mut cpu = 0.0f64;
            if let Some(ns) = p.cpu_ns {
                cpu_now.insert(p.pid, ns);
                if elapsed > 0.0
                    && let Some(&prev_ns) = st.last_cpu.get(&p.pid)
                {
                    let delta_sec = ns.saturating_sub(prev_ns) as f64 / 1e9;
                    cpu = (delta_sec / elapsed / self.cores * 100.0).max(0.0);
                }
            }
            pid_cpu.insert(p.pid, cpu);

            let locked = p.pid == 0
                || p.pid == self.self_pid
                || is_protected_name(&p.name)
                || p.uid != self.self_uid;
            let key = p.name.to_ascii_lowercase();
            acc.entry(key)
                .and_modify(|e| {
                    e.1 += 1;
                    e.2 += cpu;
                    e.3 = e.3.saturating_add(p.rss_bytes);
                    e.4 = e.4 || locked;
                })
                .or_insert_with(|| (p.name.clone(), 1, cpu, p.rss_bytes, locked, p.pid));
        }

        st.last_cpu = cpu_now;
        st.pid_cpu = pid_cpu;

        let mut groups: Vec<ProcGroup> = Vec::with_capacity(acc.len());
        for (key, (name, count, cpu, mem, locked, sample_pid)) in acc {
            let (title, has_icon) = match st.meta.get(&key) {
                Some((t, Some(_))) => (t.clone(), true),
                _ => {
                    let path = proc_image_path(sample_pid);
                    let title = bundle_title(&name, path.as_deref());
                    let has = path.is_some();
                    if has {
                        st.meta.insert(key, (title.clone(), path));
                    }
                    (title, has)
                }
            };
            groups.push(ProcGroup {
                name,
                title,
                count,
                cpu: round1(cpu),
                mem_mb: (mem as f64 / 1_048_576.0).round(),
                locked,
                has_icon,
            });
        }
        groups.sort_by(|a, b| {
            b.cpu
                .total_cmp(&a.cpu)
                .then_with(|| b.mem_mb.total_cmp(&a.mem_mb))
        });
        st.groups = groups;
    }

    /// Spawns the event-driven demand loop (blocks on `Notify` when idle: 0 wakeups/s).
    pub fn spawn(self: &Arc<Self>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if !me.active() {
                    {
                        let mut st = me.state.lock().unwrap_or_else(|e| e.into_inner());
                        if st.last_ts.is_some() {
                            st.last_cpu.clear();
                            st.pid_cpu.clear();
                            st.last_ts = None;
                            st.groups.clear();
                        }
                    }
                    me.wake.notified().await;
                    continue;
                }
                let cold = me
                    .state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .last_ts
                    .is_none();
                if cold {
                    me.sample_now();
                    tokio::time::sleep(Duration::from_millis(700)).await;
                }
                if me.active() {
                    me.sample_now();
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        });
    }

    /// Returns detailed instances for a process name (`GET /api/procs/detail?name=`).
    pub fn detail(&self, name: &str) -> ProcDetail {
        self.touch();
        let all = read_all_procs();
        let cpu_map = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pid_cpu
            .clone();
        let mut instances = Vec::new();
        let mut first_pid = None;
        for p in &all {
            if !p.name.eq_ignore_ascii_case(name) {
                continue;
            }
            if first_pid.is_none() {
                first_pid = Some(p.pid);
            }
            let locked = p.pid == 0
                || p.pid == self.self_pid
                || is_protected_name(&p.name)
                || p.uid != self.self_uid;
            let cpu = cpu_map.get(&p.pid).copied().unwrap_or(0.0);
            instances.push(ProcInstance {
                pid: p.pid,
                cpu: round1(cpu),
                mem_mb: (p.rss_bytes as f64 / 1_048_576.0).round(),
                started_at: (p.start_ms > 0).then_some(p.start_ms),
                session: None,
                window: None,
                args: proc_args(p.pid),
                locked,
            });
        }
        instances.sort_by(|a, b| {
            b.cpu
                .total_cmp(&a.cpu)
                .then_with(|| b.mem_mb.total_cmp(&a.mem_mb))
        });

        let key = name.to_ascii_lowercase();
        let title = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((t, Some(_))) = st.meta.get(&key) {
                t.clone()
            } else if let Some(pid) = first_pid {
                let path = proc_image_path(pid);
                let t = bundle_title(name, path.as_deref());
                if path.is_some() {
                    st.meta.insert(key, (t.clone(), path));
                }
                t
            } else {
                name.to_string()
            }
        };

        let group_locked = is_protected_name(name)
            || (!instances.is_empty() && instances.iter().all(|i| i.locked));
        ProcDetail {
            name: name.to_string(),
            title,
            locked: group_locked,
            instances,
        }
    }

    /// Terminates every unprotected user-owned instance of `name` (`POST /api/procs/kill?name=`).
    pub fn kill_name(&self, name: &str) -> KillResult {
        if name.trim().is_empty() {
            return KillResult {
                killed: 0,
                failed: 0,
                error: Some("no name given".to_string()),
            };
        }
        if is_protected_name(name) {
            return KillResult {
                killed: 0,
                failed: 0,
                error: Some(format!("{name} is protected and cannot be terminated")),
            };
        }
        let all = read_all_procs();
        let mut killed = 0usize;
        let mut failed = 0usize;
        for p in all {
            if !p.name.eq_ignore_ascii_case(name) {
                continue;
            }
            if p.pid == 0
                || p.pid == self.self_pid
                || is_protected_name(&p.name)
                || p.uid != self.self_uid
            {
                failed += 1;
                continue;
            }
            // SAFETY: sending SIGKILL to a validated user-owned non-protected PID.
            if unsafe { libc::kill(p.pid, libc::SIGKILL) } == 0 {
                killed += 1;
            } else {
                failed += 1;
            }
        }
        if killed == 0 && failed == 0 {
            return KillResult {
                killed: 0,
                failed: 0,
                error: Some("process not found".to_string()),
            };
        }
        KillResult {
            killed,
            failed,
            error: (killed == 0)
                .then(|| "access denied (it may be running as administrator)".to_string()),
        }
    }

    /// Terminates a single PID and its safe user-owned descendants (`POST /api/procs/kill?pid=`).
    pub fn kill_pid(&self, pid: i32) -> KillResult {
        if pid == 0 {
            return KillResult {
                killed: 0,
                failed: 0,
                error: Some("PID 0 is protected and cannot be terminated".to_string()),
            };
        }
        if pid == self.self_pid {
            return KillResult {
                killed: 0,
                failed: 0,
                error: Some("that is the PhoneBox agent itself".to_string()),
            };
        }
        let all = read_all_procs();
        let Some(target) = all.iter().find(|p| p.pid == pid) else {
            return KillResult {
                killed: 0,
                failed: 0,
                error: Some("process not found".to_string()),
            };
        };
        if is_protected_name(&target.name) {
            return KillResult {
                killed: 0,
                failed: 0,
                error: Some(format!(
                    "{} is protected and cannot be terminated",
                    target.name
                )),
            };
        }
        if target.uid != self.self_uid {
            return KillResult {
                killed: 0,
                failed: 0,
                error: Some("process belongs to another session or user".to_string()),
            };
        }
        let desc = descendants(pid, &all);
        // SAFETY: sending SIGKILL to validated user-owned target PID.
        if unsafe { libc::kill(pid, libc::SIGKILL) } != 0 {
            let err = std::io::Error::last_os_error();
            return KillResult {
                killed: 0,
                failed: 1,
                error: Some(format!("could not terminate: {err}")),
            };
        }
        let by_pid: HashMap<i32, &RawProc> = all.iter().map(|p| (p.pid, p)).collect();
        let mut killed = 1usize;
        let mut skipped = 0usize;
        for d in desc {
            let Some(child) = by_pid.get(&d) else {
                continue;
            };
            if d == self.self_pid || is_protected_name(&child.name) || child.uid != self.self_uid {
                skipped += 1;
                continue;
            }
            if unsafe { libc::kill(d, libc::SIGKILL) } == 0 {
                killed += 1;
            } else {
                skipped += 1;
            }
        }
        KillResult {
            killed,
            failed: skipped,
            error: None,
        }
    }

    /// Returns a 64px PNG icon for `name` (cached in-memory, native `ImageIO`, zero `sips`/`plutil`).
    pub fn icon(&self, name: &str) -> Option<Vec<u8>> {
        let key = name.to_ascii_lowercase();
        let path = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(cached) = st.icons.get(&key) {
                return cached.clone();
            }
            if let Some((_, Some(p))) = st.meta.get(&key) {
                Some(p.clone())
            } else {
                let all = read_all_procs();
                let found = all
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(name))
                    .and_then(|p| proc_image_path(p.pid));
                if let Some(ref p) = found {
                    let t = bundle_title(name, Some(p));
                    st.meta.insert(key.clone(), (t, Some(p.clone())));
                }
                found
            }
        };
        let bundle_path = path.as_deref().and_then(|p| {
            let idx = p.find(".app/")?;
            Some(Path::new(&p[..idx + 4]))
        })?;
        let png = icons::bundle_icon_png(bundle_path, 64, false);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if png.is_some() {
            st.icons.insert(key, png.clone());
        }
        png
    }
}
