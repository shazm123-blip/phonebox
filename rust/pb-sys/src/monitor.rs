//! Coalesced, demand-driven macOS `SystemMonitor` (`agent/PhoneBox.Agent/SystemMonitor.cs`).
//!
//! Zero background wakeups while idle (no active panel/SSE clients and no metric rules).
//! When a panel calls `read()` (or a rule requires CPU/temp telemetry), wakes via `tokio::sync::Notify`
//! and coalesces CPU, RAM, Swap, Network, Disks (15 s), IOKit GPU (2 s), and AppleSMC temps (2 s)
//! onto a single 1 Hz timer.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use tokio::sync::{Notify, watch};

use crate::cpu_mem::{self, bytes_to_gb_round1, round1};
use crate::disks::{self, DiskInfo};
use crate::gpu::{self, GpuInfo};
use crate::net::NetworkRateSampler;
use crate::smc::AppleSmc;

const IDLE_SLEEP_WINDOW_MS: i64 = 15_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuCoreReading {
    pub number: i32,
    pub temperature: Option<f64>,
    pub clock_mhz: Option<f64>,
    pub load: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PcSnapshot {
    pub cpu: Option<f64>,
    pub cpu_temp: Option<f64>,
    pub cpu_name: String,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub gpu: Option<GpuInfo>,
    pub net_down_bps: f64,
    pub net_up_bps: f64,
    pub disks: Vec<DiskInfo>,
    pub uptime_sec: i64,
    pub gpus: Option<Vec<GpuInfo>>,
    pub cpu_power: Option<f64>,
    pub seq: i64,
    pub run_id: Option<String>,
    pub cpu_cores: Option<Vec<CpuCoreReading>>,
    pub cpu_core_max_load: Option<f64>,
    pub cpu_core_voltage: Option<f64>,
    pub cpu_cores_power: Option<f64>,
    pub swap_used_gb: Option<f64>,
    pub swap_total_gb: Option<f64>,
}

fn new_run_id() -> String {
    let mut bytes = [0u8; 16];
    // SAFETY: `arc4random_buf` fills any valid buffer on macOS with CSPRNG bytes.
    unsafe { libc::arc4random_buf(bytes.as_mut_ptr().cast(), bytes.len()) };
    let mut out = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn temp_wanted(live: &serde_json::Map<String, Value>) -> bool {
    const TEMP_WIDGETS: &[&str] = &["stat", "gauge", "chart", "meters", "gpu", "pet", "html"];
    if let Some(rules) = live.get("rules").and_then(Value::as_array) {
        for r in rules {
            if r.get("enabled").and_then(Value::as_bool) == Some(true)
                && r.get("when").and_then(Value::as_str) == Some("cpu-temp-above")
            {
                return true;
            }
        }
    }
    if let Some(pages) = live.get("pages").and_then(Value::as_array) {
        for p in pages {
            if p.get("enabled").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            if let Some(widgets) = p.get("widgets").and_then(Value::as_array) {
                for w in widgets {
                    if let Some(t) = w.get("type").and_then(Value::as_str)
                        && TEMP_WIDGETS.contains(&t)
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn chosen_adapters(live: &serde_json::Map<String, Value>) -> Vec<String> {
    live.get("ping")
        .and_then(Value::as_object)
        .and_then(|p| p.get("adapters"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn has_active_metric_rule(live: &serde_json::Map<String, Value>) -> bool {
    const METRIC_WHENS: &[&str] = &[
        "cpu-above",
        "cpu-temp-above",
        "ram-above",
        "gpu-above",
        "gpu-temp-above",
    ];
    live.get("rules")
        .and_then(Value::as_array)
        .map(|rules| {
            rules.iter().any(|r| {
                r.get("enabled").and_then(Value::as_bool) == Some(true)
                    && r.get("when")
                        .and_then(Value::as_str)
                        .is_some_and(|w| METRIC_WHENS.contains(&w))
            })
        })
        .unwrap_or(false)
}

pub struct SystemMonitor {
    config: Arc<pb_config::ConfigStore>,
    snap: Mutex<Option<PcSnapshot>>,
    seq: AtomicU64,
    run_id: String,
    origin: Instant,
    last_read_ms: AtomicI64,
    wake: Notify,
    first_sample: watch::Sender<i64>,
}

impl SystemMonitor {
    pub fn new(config: Arc<pb_config::ConfigStore>) -> Arc<Self> {
        Arc::new(Self {
            config,
            snap: Mutex::new(None),
            seq: AtomicU64::new(0),
            run_id: new_run_id(),
            origin: Instant::now(),
            last_read_ms: AtomicI64::new(-IDLE_SLEEP_WINDOW_MS * 2),
            wake: Notify::new(),
            first_sample: watch::channel(0).0,
        })
    }

    fn elapsed_ms(&self) -> i64 {
        self.origin.elapsed().as_millis() as i64
    }

    /// Reads the latest cached snapshot without triggering a wake (`SystemMonitor.Snapshot()`).
    pub fn snapshot(&self) -> Option<PcSnapshot> {
        self.snap.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Reads the latest snapshot for a panel/client and wakes demand sampling (`SystemMonitor.Read()`).
    pub fn read(&self) -> Option<PcSnapshot> {
        self.last_read_ms
            .store(self.elapsed_ms(), Ordering::Relaxed);
        self.wake.notify_one();
        self.snapshot()
    }

    /// Subscribe before reading, so a sample published during frame encoding is not lost.
    pub fn first_sample(&self) -> watch::Receiver<i64> {
        self.first_sample.subscribe()
    }

    fn is_wanted(&self) -> bool {
        let recent =
            self.elapsed_ms() - self.last_read_ms.load(Ordering::Relaxed) < IDLE_SLEEP_WINDOW_MS;
        if recent {
            return true;
        }
        let (live, _) = self.config.get_cached();
        has_active_metric_rule(&live)
    }

    /// Runs one immediate synchronous sample (useful for unit tests and verification).
    pub fn sample_once_blocking(&self) -> PcSnapshot {
        let (live, _) = self.config.get_cached();
        let (mem_used, mem_total) = cpu_mem::memory_bytes();
        let (swap_used, swap_total) = cpu_mem::swap_bytes();
        let (swap_u, swap_t) = cpu_mem::swap_gb(swap_used, swap_total);
        let smc_temps = if temp_wanted(&live) {
            AppleSmc::open().and_then(|s| s.read())
        } else {
            None
        };
        let (cpu_temp, gpu_temp) = smc_temps.unwrap_or((None, None));
        let accel = gpu::read_accelerators();
        let gpus = gpu::build_apple_gpus(&accel, mem_total, gpu_temp);
        let disks = disks::read_disks();
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) as i64 + 1;
        let snap = PcSnapshot {
            cpu: None,
            cpu_temp,
            cpu_name: cpu_mem::cpu_name().to_string(),
            ram_used_gb: bytes_to_gb_round1(mem_used),
            ram_total_gb: bytes_to_gb_round1(mem_total),
            gpu: gpus.first().cloned(),
            net_down_bps: 0.0,
            net_up_bps: 0.0,
            disks,
            uptime_sec: cpu_mem::uptime_seconds(),
            gpus: Some(gpus),
            cpu_power: None,
            seq,
            run_id: Some(self.run_id.clone()),
            cpu_cores: None,
            cpu_core_max_load: None,
            cpu_core_voltage: None,
            cpu_cores_power: None,
            swap_used_gb: swap_u,
            swap_total_gb: swap_t,
        };
        *self.snap.lock().unwrap_or_else(|e| e.into_inner()) = Some(snap.clone());
        snap
    }

    /// Spawns the single coalesced demand-driven sampling loop (0 wakeups/s while idle).
    pub fn spawn(self: &Arc<Self>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let mut smc: Option<AppleSmc> = None;
            let mut smc_unavailable = false;
            let mut net = NetworkRateSampler::default();

            loop {
                if !me.is_wanted() {
                    // Release SMC handle & reset deltas while idle so zero kernel resources are held
                    smc = None;
                    net.reset();
                    *me.snap.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    me.wake.notified().await;
                    continue;
                }

                // Active window: prime CPU & network baselines, then sample at 1 Hz until idle
                let (mut idle0, mut total0) = cpu_mem::cpu_times();
                let (live0, _) = me.config.get_cached();
                net.sample(&chosen_adapters(&live0), Instant::now());
                let mut cached_disks: Vec<DiskInfo> = Vec::new();
                let mut cached_gpus: Vec<GpuInfo> = Vec::new();
                let mut cached_cpu_temp: Option<f64> = None;
                let mut cached_gpu_temp: Option<f64> = None;
                let mut tick: u64 = 0;
                let mut priming = true;

                while me.is_wanted() {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    if !me.is_wanted() {
                        break;
                    }
                    let (idle1, total1) = cpu_mem::cpu_times();
                    let delta_total = total1.saturating_sub(total0);
                    let delta_idle = idle1.saturating_sub(idle0);
                    let cpu = if delta_total > 0 {
                        let busy = delta_total.saturating_sub(delta_idle);
                        Some(round1(
                            ((busy as f64) * 100.0 / (delta_total as f64)).clamp(0.0, 100.0),
                        ))
                    } else {
                        None
                    };
                    idle0 = idle1;
                    total0 = total1;

                    let (live, _) = me.config.get_cached();
                    let (down, up) = net.sample(&chosen_adapters(&live), Instant::now());
                    let (mem_used, mem_total) = cpu_mem::memory_bytes();
                    let (swap_used, swap_total) = cpu_mem::swap_bytes();
                    let (swap_u, swap_t) = cpu_mem::swap_gb(swap_used, swap_total);

                    if tick.is_multiple_of(15) {
                        cached_disks = disks::read_disks();
                    }
                    if tick.is_multiple_of(2) {
                        if !smc_unavailable && temp_wanted(&live) {
                            if smc.is_none() {
                                smc = AppleSmc::open();
                                if smc.is_none() {
                                    smc_unavailable = true;
                                }
                            }
                            if let Some(ref s) = smc {
                                match s.read() {
                                    Some((ct, gt)) => {
                                        cached_cpu_temp = ct;
                                        cached_gpu_temp = gt;
                                    }
                                    None => {
                                        cached_cpu_temp = None;
                                        cached_gpu_temp = None;
                                        smc = None;
                                    }
                                }
                            }
                        }
                        let accel = gpu::read_accelerators();
                        cached_gpus = gpu::build_apple_gpus(&accel, mem_total, cached_gpu_temp);
                    }
                    tick += 1;

                    let seq = me.seq.fetch_add(1, Ordering::Relaxed) as i64 + 1;
                    let sample = PcSnapshot {
                        cpu,
                        cpu_temp: cached_cpu_temp,
                        cpu_name: cpu_mem::cpu_name().to_string(),
                        ram_used_gb: bytes_to_gb_round1(mem_used),
                        ram_total_gb: bytes_to_gb_round1(mem_total),
                        gpu: cached_gpus.first().cloned(),
                        net_down_bps: down.round(),
                        net_up_bps: up.round(),
                        disks: cached_disks.clone(),
                        uptime_sec: cpu_mem::uptime_seconds(),
                        gpus: Some(cached_gpus.clone()),
                        cpu_power: None,
                        seq,
                        run_id: Some(me.run_id.clone()),
                        cpu_cores: None,
                        cpu_core_max_load: None,
                        cpu_core_voltage: None,
                        cpu_cores_power: None,
                        swap_used_gb: swap_u,
                        swap_total_gb: swap_t,
                    };
                    *me.snap.lock().unwrap_or_else(|e| e.into_inner()) = Some(sample);
                    if priming && cpu.is_some() {
                        priming = false;
                        me.first_sample.send_replace(seq);
                    }
                }
            }
        });
    }
}
