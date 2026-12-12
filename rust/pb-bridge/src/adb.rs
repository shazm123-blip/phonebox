//! Native async Tokio ADB smart-socket (`127.0.0.1:5037`) tracker and tunnel controller.
//!
//! Replaces periodic `adb devices` / `adb reverse --list` subprocess polling with a single
//! persistent `host:track-devices` TCP stream and direct socket commands (`reverse:forward`, `shell:`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Notify;

pub const ADB_SERVER_ADDR: &str = "127.0.0.1:5037";
pub const PHONE_REVERSE_RULE: &str = "tcp:8765";

fn adb_server_addr() -> String {
    let host = std::env::var("ANDROID_ADB_SERVER_ADDRESS")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let port = std::env::var("ANDROID_ADB_SERVER_PORT")
        .ok()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(5037);
    format!("{host}:{port}")
}

/// Exact macOS/Unix port of `AdbReverse.FindAdb` (`AdbReverse.cs:1573-1585`).
pub fn find_adb(configured: Option<&str>) -> Option<PathBuf> {
    if let Some(cfg) = configured.filter(|s| !s.is_empty()) {
        let p = PathBuf::from(cfg);
        if p.is_file() {
            return Some(p);
        }
    }
    let mut candidates = Vec::new();
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in path_env.split(':').filter(|d| !d.is_empty()) {
            candidates.push(Path::new(dir).join("adb"));
        }
    }
    let home = pb_config::paths::home_dir();
    candidates.push(home.join("Android/Sdk/platform-tools/adb"));
    candidates.push(home.join("Library/Android/sdk/platform-tools/adb"));
    candidates.push(PathBuf::from("/opt/homebrew/bin/adb"));
    candidates.push(PathBuf::from("/usr/local/bin/adb"));
    candidates.push(PathBuf::from("/usr/bin/adb"));
    candidates.push(PathBuf::from("/usr/lib/android-sdk/platform-tools/adb"));

    candidates.into_iter().find(|p| p.is_file())
}

/// Encodes an ADB smart-socket request frame: 4 lowercase hex length digits + ASCII payload.
pub fn encode_request(cmd: &str) -> Vec<u8> {
    format!("{:04x}{cmd}", cmd.len()).into_bytes()
}

/// Reads the 4-byte `OKAY`/`FAIL` status from an ADB socket.
pub async fn read_status<R: AsyncRead + Unpin>(reader: &mut R) -> Result<(), String> {
    let mut status = [0u8; 4];
    reader
        .read_exact(&mut status)
        .await
        .map_err(|e| format!("adb status read: {e}"))?;
    match &status {
        b"OKAY" => Ok(()),
        b"FAIL" => {
            let msg = read_length_prefixed(reader)
                .await
                .unwrap_or_else(|_| "unknown adb error".to_string());
            Err(format!("adb FAIL: {msg}"))
        }
        other => Err(format!(
            "unexpected adb status: {:?}",
            String::from_utf8_lossy(other)
        )),
    }
}

/// Reads a 4-hex-digit length-prefixed UTF-8 payload from an ADB socket.
pub async fn read_length_prefixed<R: AsyncRead + Unpin>(reader: &mut R) -> Result<String, String> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .await
        .map_err(|e| format!("adb len read: {e}"))?;
    let len_str = std::str::from_utf8(&len_buf).map_err(|_| "non-utf8 adb len".to_string())?;
    let len =
        usize::from_str_radix(len_str, 16).map_err(|_| format!("bad adb hex len: {len_str}"))?;
    if len > 1024 * 1024 {
        return Err(format!("adb payload too large: {len}"));
    }
    let mut data = vec![0u8; len];
    if len > 0 {
        reader
            .read_exact(&mut data)
            .await
            .map_err(|e| format!("adb payload read: {e}"))?;
    }
    Ok(String::from_utf8_lossy(&data).into_owned())
}

pub async fn send_command<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    cmd: &str,
) -> Result<(), String> {
    let frame = encode_request(cmd);
    stream
        .write_all(&frame)
        .await
        .map_err(|e| format!("adb write: {e}"))?;
    read_status(stream).await
}

/// Parses `host:track-devices` payload (`<serial>\t<state>\n`) into `(authorized, unauthorized)` serials.
pub fn parse_devices_payload(payload: &str) -> (Vec<String>, Vec<String>) {
    let mut devices = Vec::new();
    let mut unauthorized = Vec::new();
    for line in payload.lines() {
        let mut parts = line.split_whitespace();
        let Some(serial) = parts.next() else {
            continue;
        };
        let Some(state) = parts.next() else {
            continue;
        };
        match state {
            "device" => devices.push(serial.to_string()),
            "unauthorized" => unauthorized.push(serial.to_string()),
            _ => {}
        }
    }
    (devices, unauthorized)
}

/// Sends a transport-scoped ADB command (`reverse:forward:...` or `reverse:list-forward`) directly over TCP 5037.
pub async fn transport_request(serial: &str, sub_cmd: &str) -> Result<String, String> {
    let addr = adb_server_addr();
    let mut stream = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(&addr))
        .await
        .map_err(|_| "adb connect timeout".to_string())?
        .map_err(|e| format!("adb connect: {e}"))?;
    let _ = stream.set_nodelay(true);
    send_command(&mut stream, &format!("host:transport:{serial}")).await?;
    send_command(&mut stream, sub_cmd).await?;
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut out)).await;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// Sets `adb reverse tcp:8765 tcp:<usb_port>` over native ADB socket (zero `adb` subprocesses).
pub async fn set_reverse_forward(serial: &str, usb_port: u16) -> Result<(), String> {
    let addr = adb_server_addr();
    let mut stream = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(&addr))
        .await
        .map_err(|_| "adb connect timeout".to_string())?
        .map_err(|e| format!("adb connect: {e}"))?;
    let _ = stream.set_nodelay(true);
    send_command(&mut stream, &format!("host:transport:{serial}")).await?;
    send_command(
        &mut stream,
        &format!("reverse:forward:{PHONE_REVERSE_RULE};tcp:{usb_port}"),
    )
    .await?;
    // Second OKAY comes from adbd confirming the reverse rule
    tokio::time::timeout(Duration::from_secs(2), read_status(&mut stream))
        .await
        .map_err(|_| "adb reverse status timeout".to_string())??;
    Ok(())
}

/// Runs an ADB shell command directly over the ADB smart socket (zero `adb` subprocesses).
pub async fn shell_command(serial: &str, cmd: &str) -> Result<String, String> {
    transport_request(serial, &format!("shell:{cmd}")).await
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdbSnapshot {
    pub adb: Option<String>,
    pub connected: bool,
    pub devices: Vec<String>,
    pub unauthorized: Vec<String>,
    pub app_missing: Vec<String>,
}

const ADB_CACHE_TTL: Duration = Duration::from_secs(15);

struct CachedAdb {
    configured: Option<String>,
    found: Option<PathBuf>,
    found_str: Option<String>,
    checked_at: Option<Instant>,
}

/// Event-driven ADB tracker maintaining `AdbSnapshot` with zero periodic subprocesses.
pub struct AdbTracker {
    config: Arc<pb_config::ConfigStore>,
    usb: Arc<pb_tls::usb::UsbLink>,
    snapshot: Mutex<AdbSnapshot>,
    cached_adb: Mutex<CachedAdb>,
    recheck: Notify,
}

impl AdbTracker {
    pub fn new(config: Arc<pb_config::ConfigStore>, usb: Arc<pb_tls::usb::UsbLink>) -> Arc<Self> {
        let tracker = Arc::new(Self {
            config,
            usb,
            snapshot: Mutex::new(AdbSnapshot::default()),
            cached_adb: Mutex::new(CachedAdb {
                configured: None,
                found: None,
                found_str: None,
                checked_at: None,
            }),
            recheck: Notify::new(),
        });
        // Prime cached adb path once without spawning any process
        let adb = tracker.resolve_adb();
        tracker
            .snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .adb = adb;
        tracker
    }

    pub fn resolve_adb(&self) -> Option<String> {
        let (live, _) = self.config.get_cached();
        let configured = live
            .get("adbPath")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let now = Instant::now();
        {
            let cache = self.cached_adb.lock().unwrap_or_else(|e| e.into_inner());
            if cache.configured == configured
                && let Some(at) = cache.checked_at
                && now.saturating_duration_since(at) < ADB_CACHE_TTL
            {
                return cache.found_str.clone();
            }
        }
        let found = find_adb(configured.as_deref());
        let res = found.as_ref().map(|p| p.to_string_lossy().into_owned());
        let mut cache = self.cached_adb.lock().unwrap_or_else(|e| e.into_inner());
        cache.configured = configured;
        cache.found = found;
        cache.found_str = res.clone();
        cache.checked_at = Some(now);
        res
    }

    pub fn is_connected(&self) -> bool {
        self.snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .connected
    }

    pub fn snapshot(&self) -> AdbSnapshot {
        let adb = self.resolve_adb();
        let mut snap = self
            .snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        snap.adb = adb;
        snap
    }

    pub fn trigger_recheck(&self) {
        self.cached_adb
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .checked_at = None;
        self.recheck.notify_one();
    }

    /// Spawns the low-power event-driven `host:track-devices` background loop.
    /// When no ADB daemon is running on `127.0.0.1:5037`, sleeps with exponential backoff up to 30s
    /// (zero subprocesses, near-zero idle wakeups).
    pub fn spawn(self: &Arc<Self>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let mut backoff_secs = 2u64;
            loop {
                let addr = adb_server_addr();
                match TcpStream::connect(&addr).await {
                    Ok(mut stream) => {
                        let _ = stream.set_nodelay(true);
                        backoff_secs = 2;
                        if send_command(&mut stream, "host:track-devices")
                            .await
                            .is_ok()
                        {
                            loop {
                                tokio::select! {
                                    payload = read_length_prefixed(&mut stream) => match payload {
                                        Ok(payload) => me.handle_device_update(&payload).await,
                                        Err(_) => break,
                                    },
                                    _ = me.recheck.notified() => break,
                                }
                            }
                        }
                        // Stream dropped: clear active devices and wait briefly before reconnecting
                        me.clear_devices();
                        tokio::select! {
                            _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                            _ = me.recheck.notified() => {}
                        }
                    }
                    Err(_) => {
                        me.clear_devices();
                        tokio::select! {
                            _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                            _ = me.recheck.notified() => { backoff_secs = 2; }
                        }
                        backoff_secs = (backoff_secs * 2).min(30);
                    }
                }
            }
        });
    }

    fn clear_devices(&self) {
        let had_any = {
            let mut snap = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
            let changed = snap.connected
                || !snap.devices.is_empty()
                || !snap.unauthorized.is_empty()
                || !snap.app_missing.is_empty();
            if changed {
                snap.connected = false;
                snap.devices.clear();
                snap.unauthorized.clear();
                snap.app_missing.clear();
            }
            changed
        };
        if had_any {
            let empty = HashSet::new();
            self.usb.retain(&empty);
            self.usb.attached(&empty);
        }
    }

    async fn handle_device_update(&self, payload: &str) {
        let (all_devices, unauthorized) = parse_devices_payload(payload);
        let (live, _) = self.config.get_cached();
        let pinned_serial = live
            .get("deviceSerial")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let ignored: HashSet<String> = live
            .get("ignoredDeviceSerials")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();

        let active_devices: Vec<String> = all_devices
            .iter()
            .filter(|s| {
                !ignored.contains(s.as_str())
                    && pinned_serial.as_deref().is_none_or(|pin| pin == s.as_str())
            })
            .cloned()
            .collect();

        let all_set: HashSet<String> = all_devices.iter().cloned().collect();
        let active_set: HashSet<String> = active_devices.iter().cloned().collect();
        self.usb.attached(&all_set);
        self.usb.retain(&active_set);

        let mut app_missing = Vec::new();
        let usb_port = self.usb.port();
        let pin = self.usb.pin().to_string();
        let force_refresh_key = self.usb.take_unknown_key();

        for serial in &active_devices {
            if self.usb.is_serial_blocked(serial) {
                continue;
            }
            if usb_port > 0 {
                let _ = set_reverse_forward(serial, usb_port).await;
            }
            if (force_refresh_key || !self.usb.has_key(serial))
                && let Ok(dumpsys) =
                    shell_command(serial, &format!("dumpsys package {}", pb_tls::usb::PACKAGE))
                        .await
            {
                if pb_tls::usb::owns_key_provider(&dumpsys) {
                    if !pin.is_empty() {
                        let _ = shell_command(
                            serial,
                            &format!(
                                "content insert --uri {} --bind fp:s:{}",
                                pb_tls::usb::PIN_URI,
                                pin
                            ),
                        )
                        .await;
                    }
                    if let Ok(key_out) = shell_command(
                        serial,
                        &format!("content query --uri {}", pb_tls::usb::KEY_URI),
                    )
                    .await
                        && let Some(key) = pb_tls::usb::parse_key(&key_out)
                    {
                        self.usb.set_key(serial, &key);
                    }
                } else if pb_tls::usb::parse_version_name(&dumpsys).is_none() {
                    app_missing.push(serial.clone());
                }
            }
        }

        let mut snap = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        snap.connected = !active_devices.is_empty();
        snap.devices = all_devices;
        snap.unauthorized = unauthorized;
        snap.app_missing = app_missing;
    }

    /// Wakes each active Android ADB device and opens PhoneBox `MainActivity` (`AdbReverse.OpenPanelAsync`).
    pub async fn open_panel(&self) -> Result<(), String> {
        let Some(adb) = self.resolve_adb() else {
            return Ok(());
        };
        let devices = {
            let snap = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
            let (live, _) = self.config.get_cached();
            let pinned = live
                .get("deviceSerial")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty());
            let ignored: HashSet<&str> = live
                .get("ignoredDeviceSerials")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
                .unwrap_or_default();
            snap.devices
                .iter()
                .filter(|d| !ignored.contains(d.as_str()) && pinned.is_none_or(|p| p == d.as_str()))
                .cloned()
                .collect::<Vec<_>>()
        };

        for d in devices {
            for args in [
                [
                    "-s",
                    d.as_str(),
                    "shell",
                    "input",
                    "keyevent",
                    "KEYCODE_WAKEUP",
                ]
                .as_slice(),
                [
                    "-s",
                    d.as_str(),
                    "shell",
                    "am",
                    "start",
                    "-n",
                    "net.oxog.phonebox.deskpanel/.MainActivity",
                ]
                .as_slice(),
            ] {
                let mut cmd = tokio::process::Command::new(&adb);
                cmd.args(args)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .stdin(std::process::Stdio::null())
                    .kill_on_drop(true);
                let out = tokio::time::timeout(Duration::from_secs(8), cmd.status())
                    .await
                    .map_err(|_| "adb open panel timed out".to_string())?
                    .map_err(|e| format!("adb open panel failed: {e}"))?;
                if !out.success() {
                    return Err(format!("adb exited with status {out}"));
                }
            }
        }
        Ok(())
    }
}
