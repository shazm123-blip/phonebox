//! Docker / Podman container monitor and action controller (`DockerMonitor.cs`).
//! Strictly demand-driven: polls only while `/api/docker` was requested within the last 30s.

use std::collections::HashMap;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pb_config::ConfigStore;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::{Semaphore, watch};

const CMD_TIMEOUT: Duration = Duration::from_secs(20);
const ACTIVE_WINDOW_MS: i64 = 30_000;
const POLL_ACTIVE: Duration = Duration::from_secs(4);
const STATS_EVERY: Duration = Duration::from_secs(15);
const COLD_WAIT: Duration = Duration::from_secs(2);
const ACT_REFRESH_WAIT: Duration = Duration::from_secs(25);
const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ContainerInfo {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub health: Option<String>,
    pub cpu: Option<f64>,
    pub mem: Option<String>,
    pub project: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DockerSnapshot {
    pub available: bool,
    pub error: Option<String>,
    pub containers: Vec<ContainerInfo>,
    pub updated: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DockerResponse {
    pub snapshot: DockerSnapshot,
    pub control: bool,
}

#[derive(Debug, Clone)]
pub struct ContainerStat {
    pub cpu: f64,
    pub mem: String,
}

struct InnerState {
    active_cli: Option<PathBuf>,
    snap: DockerSnapshot,
    stats: HashMap<String, ContainerStat>,
    stats_at: Option<Instant>,
}

pub struct DockerMonitor {
    cfg: Arc<ConfigStore>,
    gate: Arc<Semaphore>,
    last_request_ms: AtomicI64,
    wake: tokio::sync::Notify,
    inner: Mutex<InnerState>,
}

static ALL_CLIS: OnceLock<Vec<PathBuf>> = OnceLock::new();

fn all_clis() -> &'static [PathBuf] {
    ALL_CLIS.get_or_init(find_clis)
}

fn find_clis() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(path_env) = std::env::var("PATH") {
        for part in path_env.split(':') {
            let p = part.trim();
            if !p.is_empty() {
                dirs.push(PathBuf::from(p));
            }
        }
    }
    for extra in [
        "/usr/local/bin",
        "/opt/homebrew/bin",
        "/usr/bin",
        "/Applications/Docker.app/Contents/Resources/bin",
    ] {
        let ep = PathBuf::from(extra);
        if !dirs.iter().any(|d| d == &ep) {
            dirs.push(ep);
        }
    }

    let mut found = Vec::new();
    for bin in ["docker", "podman"] {
        for dir in &dirs {
            let cand = dir.join(bin);
            if cand.is_file() {
                found.push(cand);
                break;
            }
        }
    }
    found
}

fn format_arg(cli: &Path) -> &'static str {
    let is_podman = cli
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("podman"));
    if is_podman { "json" } else { "{{json .}}" }
}

fn augmented_path() -> String {
    let base = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
    let mut segs: Vec<String> = base
        .split(':')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    for extra in ["/opt/homebrew/bin", "/usr/local/bin"] {
        if !segs.iter().any(|s| s == extra) {
            segs.push(extra.to_string());
        }
    }
    segs.join(":")
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn monotonic_ms() -> i64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as i64
}

fn first_line(s: &str) -> Option<String> {
    s.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
}

fn read_bounded<R: Read>(mut r: R, cap: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let rem = cap.saturating_sub(out.len());
                if rem > 0 {
                    out.extend_from_slice(&buf[..n.min(rem)]);
                }
            }
            Err(_) => break,
        }
    }
    out
}

fn run_cli_sync(cli: &Path, args: &[&str], timeout: Duration) -> (i32, String, String) {
    let mut cmd = Command::new(cli);
    cmd.args(args)
        .current_dir(std::env::temp_dir())
        .env("PATH", augmented_path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Own process group so timeout kills the entire process tree.
    unsafe {
        cmd.pre_exec(|| {
            libc::setpgid(0, 0);
            Ok(())
        });
    }
    let Ok(mut child) = cmd.spawn() else {
        return (
            -1,
            String::new(),
            "failed to launch docker/podman".to_string(),
        );
    };
    let pid = child.id() as libc::pid_t;
    let out_pipe = child.stdout.take();
    let err_pipe = child.stderr.take();
    let t_out = std::thread::spawn(move || {
        out_pipe
            .map(|p| read_bounded(p, MAX_OUTPUT_BYTES))
            .unwrap_or_default()
    });
    let t_err = std::thread::spawn(move || {
        err_pipe
            .map(|p| read_bounded(p, 256 * 1024))
            .unwrap_or_default()
    });

    let deadline = Instant::now() + timeout;
    let code = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st.code().unwrap_or(-1),
            Ok(None) => {
                if Instant::now() >= deadline {
                    unsafe {
                        libc::kill(-pid, libc::SIGKILL);
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    break -1;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break -1,
        }
    };

    let stdout = String::from_utf8_lossy(&t_out.join().unwrap_or_default()).into_owned();
    let stderr = String::from_utf8_lossy(&t_err.join().unwrap_or_default()).into_owned();
    (code, stdout, stderr)
}

impl DockerMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            gate: Arc::new(Semaphore::new(1)),
            last_request_ms: AtomicI64::new(-ACTIVE_WINDOW_MS * 2),
            wake: tokio::sync::Notify::new(),
            inner: Mutex::new(InnerState {
                active_cli: None,
                snap: DockerSnapshot {
                    available: false,
                    error: None,
                    containers: Vec::new(),
                    updated: 0,
                },
                stats: HashMap::new(),
                stats_at: None,
            }),
        }
    }

    pub fn control_allowed(&self) -> bool {
        let (live, _) = self.cfg.get_cached();
        pb_ai::http_client::enabled_widgets(&live)
            .into_iter()
            .any(|w| w.wtype == "docker" && w.opt_bool("control") == Some(true))
    }

    pub async fn snapshot(self: &Arc<Self>) -> DockerResponse {
        self.last_request_ms
            .store(monotonic_ms(), Ordering::Relaxed);
        self.wake.notify_one();
        let updated = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.snap.updated
        };
        if updated == 0 {
            let me = Arc::clone(self);
            let _ = tokio::time::timeout(COLD_WAIT, me.refresh_cold_cache(true)).await;
        }
        let snap = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.snap.clone()
        };
        DockerResponse {
            snapshot: snap,
            control: self.control_allowed(),
        }
    }

    async fn refresh_cold_cache(self: Arc<Self>, with_stats: bool) {
        let Ok(permit) = tokio::time::timeout(COLD_WAIT, self.gate.clone().acquire_owned()).await
        else {
            return;
        };
        let Ok(_permit) = permit else { return };
        let still_cold = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.snap.updated == 0
        };
        if still_cold {
            let me = Arc::clone(&self);
            let _ = tokio::task::spawn_blocking(move || me.refresh_core_sync(with_stats)).await;
        }
    }

    pub async fn act(self: &Arc<Self>, id: &str, action: &str) -> Result<(), String> {
        const OFF_MSG: &str =
            "starting and stopping containers is turned off in the widget's settings";
        if !self.control_allowed() {
            return Err(OFF_MSG.to_string());
        }
        if !matches!(action, "start" | "stop" | "restart") {
            return Err("unknown action".to_string());
        }
        let updated = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.snap.updated
        };
        if updated == 0 {
            Arc::clone(self).refresh_cold_cache(false).await;
        }
        let (known, cli) = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let known = g.snap.containers.iter().any(|c| c.id == id);
            let cli = g.active_cli.clone().or_else(|| all_clis().first().cloned());
            (known, cli)
        };
        if !known {
            return Err("unknown container".to_string());
        }
        let Some(cli_path) = cli else {
            return Err("no docker or podman command found".to_string());
        };
        if !self.control_allowed() {
            return Err(OFF_MSG.to_string());
        }

        let act_s = action.to_string();
        let id_s = id.to_string();
        let (code, _out, err) = tokio::task::spawn_blocking(move || {
            run_cli_sync(&cli_path, &[act_s.as_str(), id_s.as_str()], CMD_TIMEOUT)
        })
        .await
        .unwrap_or((-1, String::new(), format!("docker {action} failed")));

        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.stats_at = None;
        }
        self.last_request_ms
            .store(monotonic_ms(), Ordering::Relaxed);
        if let Ok(Ok(_permit)) =
            tokio::time::timeout(ACT_REFRESH_WAIT, self.gate.clone().acquire_owned()).await
        {
            let me = Arc::clone(self);
            let _ = tokio::task::spawn_blocking(move || me.refresh_core_sync(true)).await;
        }

        if code == 0 {
            Ok(())
        } else {
            Err(first_line(&err).unwrap_or_else(|| format!("docker {action} failed")))
        }
    }

    fn refresh_core_sync(&self, with_stats: bool) {
        let clis = all_clis();
        let mut active = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.active_cli.clone().or_else(|| clis.first().cloned())
        };
        let Some(mut cli) = active.take() else {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.snap = DockerSnapshot {
                available: false,
                error: Some(
                    "Docker is not installed (no docker or podman command found)".to_string(),
                ),
                containers: Vec::new(),
                updated: now_epoch_ms(),
            };
            return;
        };

        let (mut code, mut stdout, mut stderr) = run_cli_sync(
            &cli,
            &["ps", "-a", "--format", format_arg(&cli)],
            CMD_TIMEOUT,
        );

        if code != 0 && clis.len() > 1 {
            for alt in clis {
                if alt == &cli {
                    continue;
                }
                let (c2, o2, e2) =
                    run_cli_sync(alt, &["ps", "-a", "--format", format_arg(alt)], CMD_TIMEOUT);
                if c2 == 0 {
                    cli = alt.clone();
                    code = c2;
                    stdout = o2;
                    stderr = e2;
                    let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    g.active_cli = Some(cli.clone());
                    break;
                }
            }
        }

        if code != 0 {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let prev = g.snap.containers.clone();
            g.snap = DockerSnapshot {
                available: true,
                error: Some(first_line(&stderr).unwrap_or_else(|| "docker ps failed".to_string())),
                containers: prev,
                updated: now_epoch_ms(),
            };
            return;
        }

        let stats_copy = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.stats.clone()
        };
        let mut list = parse_containers(&stdout, &stats_copy);

        if list.is_empty() && clis.len() > 1 {
            for alt in clis {
                if alt == &cli {
                    continue;
                }
                let (c2, o2, _) =
                    run_cli_sync(alt, &["ps", "-a", "--format", format_arg(alt)], CMD_TIMEOUT);
                if c2 == 0 {
                    let alt_list = parse_containers(&o2, &stats_copy);
                    if !alt_list.is_empty() {
                        cli = alt.clone();
                        stdout = o2;
                        list = alt_list;
                        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                        g.active_cli = Some(cli.clone());
                        break;
                    }
                }
            }
        }

        let should_fetch_stats = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.active_cli = Some(cli.clone());
            g.snap = DockerSnapshot {
                available: true,
                error: None,
                containers: list,
                updated: now_epoch_ms(),
            };
            if with_stats
                && g.stats_at
                    .map(|t| t.elapsed() > STATS_EVERY)
                    .unwrap_or(true)
            {
                g.stats_at = Some(Instant::now());
                true
            } else {
                false
            }
        };

        if should_fetch_stats {
            let (sc, so, _) = run_cli_sync(
                &cli,
                &["stats", "--no-stream", "--format", format_arg(&cli)],
                CMD_TIMEOUT,
            );
            if sc == 0 {
                let parsed_stats = parse_stats(&so);
                let updated_list = parse_containers(&stdout, &parsed_stats);
                let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                g.stats = parsed_stats;
                g.snap = DockerSnapshot {
                    available: true,
                    error: None,
                    containers: updated_list,
                    updated: now_epoch_ms(),
                };
            }
        }
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if *shutdown.borrow() {
                    break;
                }
                let last = me.last_request_ms.load(Ordering::Relaxed);
                let active = monotonic_ms() - last < ACTIVE_WINDOW_MS;
                if active {
                    if let Ok(_permit) = me.gate.clone().try_acquire_owned() {
                        let m = Arc::clone(&me);
                        let _ =
                            tokio::task::spawn_blocking(move || m.refresh_core_sync(true)).await;
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(POLL_ACTIVE) => {}
                        _ = shutdown.changed() => {}
                    }
                } else {
                    let notified = me.wake.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    if monotonic_ms() - me.last_request_ms.load(Ordering::Relaxed)
                        < ACTIVE_WINDOW_MS
                    {
                        continue;
                    }
                    tokio::select! {
                        _ = notified => {}
                        _ = shutdown.changed() => { break; }
                    }
                }
            }
        });
    }
}

fn enumerate_json(raw: &str) -> Vec<serde_json::Map<String, Value>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.starts_with('[') {
        if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(trimmed) {
            return arr
                .into_iter()
                .filter_map(|v| match v {
                    Value::Object(m) => Some(m),
                    _ => None,
                })
                .collect();
        }
        return Vec::new();
    }
    let mut out = Vec::new();
    for line in trimmed.lines() {
        let l = line.trim();
        if !l.starts_with('{') {
            continue;
        }
        if let Ok(Value::Object(m)) = serde_json::from_str::<Value>(l) {
            out.push(m);
        }
    }
    out
}

fn first_str<'a>(obj: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    for &k in keys {
        if let Some(s) = obj.get(k).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            return Some(s.trim());
        }
    }
    None
}

fn format_uptime(started_secs: i64) -> Option<String> {
    let now_secs = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    let diff = (now_secs - started_secs).max(0);
    if diff >= 86_400 {
        Some(format!("Up {} days", diff / 86_400))
    } else if diff >= 3_600 {
        Some(format!("Up {} hours", diff / 3_600))
    } else if diff >= 60 {
        Some(format!("Up {} minutes", diff / 60))
    } else {
        Some(format!("Up {diff} seconds"))
    }
}

fn parse_started_at(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_i64()
        && n > 0
    {
        return Some(n);
    }
    if let Some(s) = v.as_str() {
        let s = s.trim();
        if let Ok(ts) = s.parse::<jiff::Timestamp>() {
            let secs = ts.as_second();
            // year > 1970 (31536000 = 1971-01-01)
            if secs > 31_536_000 {
                return Some(secs);
            }
        }
    }
    None
}

fn extract_project(obj: &serde_json::Map<String, Value>) -> Option<String> {
    if let Some(labels) = obj.get("Labels") {
        match labels {
            Value::Object(m) => {
                for k in ["com.docker.compose.project", "io.podman.compose.project"] {
                    if let Some(s) = m.get(k).and_then(Value::as_str)
                        && !s.trim().is_empty()
                    {
                        return Some(s.trim().to_string());
                    }
                }
            }
            Value::String(s) => {
                for part in s.split(',') {
                    if let Some((k, v)) = part.split_once('=') {
                        let k = k.trim();
                        if (k == "com.docker.compose.project" || k == "io.podman.compose.project")
                            && !v.trim().is_empty()
                        {
                            return Some(v.trim().to_string());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    first_str(obj, &["PodName"]).map(str::to_string)
}

pub fn parse_containers(raw: &str, stats: &HashMap<String, ContainerStat>) -> Vec<ContainerInfo> {
    let mut out = Vec::new();
    for obj in enumerate_json(raw) {
        if obj.get("IsInfra").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let Some(raw_id) = first_str(&obj, &["ID", "Id", "id"]) else {
            continue;
        };
        let short_id: String = raw_id.chars().take(12).collect();
        if short_id.is_empty() {
            continue;
        }

        let raw_name = match obj.get("Names") {
            Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
            Some(Value::Array(arr)) => arr
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .find(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_default(),
            _ => String::new(),
        };
        let name_cand = if !raw_name.is_empty() {
            raw_name
        } else {
            first_str(&obj, &["Name"])
                .map(str::to_string)
                .unwrap_or_else(|| short_id.clone())
        };
        let name = name_cand.trim_start_matches('/').to_string();
        let name = if name.is_empty() {
            short_id.clone()
        } else {
            name
        };

        let raw_image = first_str(&obj, &["Image"]).unwrap_or("");
        let image = raw_image
            .strip_prefix("docker.io/library/")
            .or_else(|| raw_image.strip_prefix("docker.io/"))
            .unwrap_or(raw_image)
            .to_string();

        let state = obj
            .get("State")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();

        let status = if let Some(s) = first_str(&obj, &["Status"]) {
            s.to_string()
        } else if state == "running"
            && let Some(started) = obj.get("StartedAt").and_then(parse_started_at)
            && let Some(up) = format_uptime(started)
        {
            up
        } else if let Some(c) = first_str(&obj, &["CreatedAt"]) {
            c.to_string()
        } else {
            state.clone()
        };

        let project = extract_project(&obj);
        let health = first_str(&obj, &["HealthStatus", "Health", "Healthcheck"])
            .filter(|h| !h.eq_ignore_ascii_case("none"))
            .map(str::to_string);

        let stat = stats
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&short_id))
            .map(|(_, v)| v);
        let cpu = stat.map(|s| s.cpu);
        let mem = stat.map(|s| s.mem.clone());

        out.push(ContainerInfo {
            id: short_id,
            name,
            image,
            state,
            status,
            health,
            cpu,
            mem,
            project,
        });
    }

    out.sort_by(|a, b| {
        let ra = if a.state == "running" { 0u8 } else { 1u8 };
        let rb = if b.state == "running" { 0u8 } else { 1u8 };
        ra.cmp(&rb).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
    out
}

fn format_si_bytes(b: f64) -> String {
    if b >= 1e9 {
        let s = format!("{:.2}", b / 1e9);
        format!("{}GB", s.trim_end_matches('0').trim_end_matches('.'))
    } else if b >= 1e6 {
        let s = format!("{:.1}", b / 1e6);
        format!("{}MB", s.trim_end_matches('0').trim_end_matches('.'))
    } else if b >= 1e3 {
        format!("{}kB", (b / 1e3).round() as i64)
    } else {
        format!("{}B", b.round() as i64)
    }
}

pub fn parse_stats(raw: &str) -> HashMap<String, ContainerStat> {
    let mut map = HashMap::new();
    for obj in enumerate_json(raw) {
        let Some(raw_id) = first_str(&obj, &["ID", "id", "ContainerID", "Container"]) else {
            continue;
        };
        let short_id: String = raw_id.chars().take(12).collect();
        if short_id.is_empty() {
            continue;
        }

        let cpu = ["CPUPerc", "cpu_percent", "avg_cpu"]
            .into_iter()
            .find_map(|k| obj.get(k).and_then(Value::as_str))
            .and_then(|s| s.trim().trim_end_matches('%').trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .or_else(|| {
                ["CPU", "AvgCPU"]
                    .into_iter()
                    .find_map(|k| obj.get(k).and_then(Value::as_f64))
                    .filter(|v| v.is_finite())
            })
            .unwrap_or(0.0);

        let mem = match obj.get("MemUsage").or_else(|| obj.get("mem_usage")) {
            Some(Value::String(s)) => {
                let left = s.split('/').next().unwrap_or("").trim();
                if left == "--" || left == "0B" {
                    String::new()
                } else {
                    left.to_string()
                }
            }
            Some(v) => v
                .as_f64()
                .filter(|n| n.is_finite() && *n > 0.0)
                .map(format_si_bytes)
                .unwrap_or_default(),
            None => String::new(),
        };

        map.insert(short_id, ContainerStat { cpu, mem });
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_docker_ndjson_podman_array_and_stats() {
        let stats_raw = r#"{"ID":"a1b2c3d4e5f69999","CPUPerc":"1.25%","MemUsage":"24.5MiB / 8GiB"}
{"id":"deadbeef1234","CPU":0.5,"MemUsage":12500000}"#;
        let stats = parse_stats(stats_raw);
        assert_eq!(stats["a1b2c3d4e5f6"].cpu, 1.25);
        assert_eq!(stats["a1b2c3d4e5f6"].mem, "24.5MiB");
        assert_eq!(stats["deadbeef1234"].mem, "12.5MB");

        let docker_raw = r#"{"ID":"deadbeef123456","Names":"/redis","Image":"docker.io/library/redis:7","State":"exited","Status":"Exited (0) 1h ago","Labels":"com.docker.compose.project=cache","Health":"none"}
{"ID":"a1b2c3d4e5f67890","Names":"/nginx","Image":"docker.io/nginx:latest","State":"running","Status":"Up 2 hours","Labels":"com.docker.compose.project=web","Health":"healthy"}
{"ID":"infra00000000","Names":"pod-infra","Image":"pause","State":"running","IsInfra":true}"#;
        let list = parse_containers(docker_raw, &stats);
        assert_eq!(list.len(), 2);
        // Running sorted before exited
        assert_eq!(list[0].id, "a1b2c3d4e5f6");
        assert_eq!(list[0].name, "nginx");
        assert_eq!(list[0].image, "nginx:latest");
        assert_eq!(list[0].project.as_deref(), Some("web"));
        assert_eq!(list[0].health.as_deref(), Some("healthy"));
        assert_eq!(list[0].cpu, Some(1.25));
        assert_eq!(list[0].mem.as_deref(), Some("24.5MiB"));
        assert_eq!(list[1].name, "redis");
        assert_eq!(list[1].image, "redis:7");
        assert_eq!(list[1].health, None);

        let podman_raw = r#"[{"Id":"1122334455667788","Names":["/api"],"Image":"docker.io/library/alpine","State":"running","StartedAt":1700000000,"Labels":{"io.podman.compose.project":"podproj"}}]"#;
        let plist = parse_containers(podman_raw, &HashMap::new());
        assert_eq!(plist.len(), 1);
        assert_eq!(plist[0].name, "api");
        assert_eq!(plist[0].project.as_deref(), Some("podproj"));
        assert!(plist[0].status.starts_with("Up "));
    }
}
