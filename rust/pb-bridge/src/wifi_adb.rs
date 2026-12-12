//! Android 11+ Wireless Debugging (Wi-Fi ADB) pairing, connection, remembered phone storage,
//! mDNS discovery, identity verification, and auto-reconnect (`WifiAdb.cs`, `AdbAutoConnect.cs`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::{Semaphore, watch};

use crate::adb::AdbTracker;

const MAX_REMEMBERED: usize = 20;
const MANUAL_TIMEOUT: Duration = Duration::from_secs(15);
const SHORT_TIMEOUT: Duration = Duration::from_secs(8);
const FIRST_RETRY_MS: i64 = 5_000;
const MAX_RETRY_MS: i64 = 300_000;

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn error_message(kind: &str) -> &'static str {
    match kind {
        "address" => {
            "Enter the IP address and port shown on the phone, such as 192.168.1.20:37000."
        }
        "code" => "Enter the six-digit pairing code shown on the phone.",
        "adb" => "ADB is unavailable. Check the path to Android Platform Tools.",
        "busy" => "Another Wi-Fi ADB request is still running.",
        "wrongCode" => {
            "Wrong pairing code, or the phone closed the pairing dialog. Open a new code on the phone and try again."
        }
        "unreachable" => {
            "The phone did not answer at that address. Check the address and port, and that both are on the same network."
        }
        "notPaired" => "The phone refused the connection. Pair this computer first.",
        "pairFailed" => {
            "ADB pairing failed. Open a new pairing code on the phone and check the pairing port."
        }
        "connectFailed" => {
            "ADB connection failed. Check the address and port on the main Wireless debugging screen."
        }
        "identityMismatch" => {
            "Another device answered at the remembered address. Connect to the phone again."
        }
        "saveFailed" => {
            "The change could not be saved, so nothing changed. Check that the PhoneBox settings folder can be written."
        }
        _ => {
            "ADB connection failed. Check the address and port on the main Wireless debugging screen."
        }
    }
}

fn err_body(kind: &str) -> Value {
    json!({
        "ok": false,
        "errorKind": kind,
        "error": error_message(kind),
    })
}

fn is_local_or_tailscale(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_local_or_tailscale_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local_or_tailscale_v4(v4);
            }
            if v6.is_loopback() {
                return true;
            }
            let seg0 = v6.segments()[0];
            // fe80::/10 link-local or fc00::/7 ULA
            (seg0 & 0xffc0) == 0xfe80 || (seg0 & 0xfe00) == 0xfc00
        }
    }
}

fn is_local_or_tailscale_v4(v4: Ipv4Addr) -> bool {
    let b = v4.octets();
    b[0] == 127
        || b[0] == 10
        || (b[0] == 172 && (16..=31).contains(&b[1]))
        || (b[0] == 192 && b[1] == 168)
        || (b[0] == 169 && b[1] == 254)
        || (b[0] == 100 && (64..=127).contains(&b[1])) // Tailscale 100.64.0.0/10
}

/// Exact port of `WifiAdb.TryEndpoint` (`WifiAdb.cs:175-200`).
pub fn try_endpoint(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    if s.is_empty() || s.len() > 64 {
        return None;
    }
    let (host, port_str, is_v6) = if let Some(rest) = s.strip_prefix('[') {
        let close = rest.find(']')?;
        let host = &rest[..close];
        let after = &rest[close + 1..];
        let port_str = after.strip_prefix(':')?;
        if host.is_empty()
            || !host
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        {
            return None;
        }
        (host, port_str, true)
    } else {
        let colon = s.rfind(':')?;
        let host = &s[..colon];
        let port_str = &s[colon + 1..];
        if host.is_empty() || host.contains(':') {
            return None;
        }
        // Strict dotted quad ASCII digits only
        let parts: Vec<&str> = host.split('.').collect();
        if parts.len() != 4
            || !parts
                .iter()
                .all(|p| (1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        (host, port_str, false)
    };

    if !(1..=5).contains(&port_str.len()) || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port: u16 = port_str.parse().ok()?;
    if port == 0 {
        return None;
    }

    let ip = if is_v6 {
        let v6: Ipv6Addr = host.parse().ok()?;
        IpAddr::V6(v6)
    } else {
        let v4: Ipv4Addr = host.parse().ok()?;
        // Reject leading zeros / non-canonical IPv4 forms
        if v4.to_string() != host {
            return None;
        }
        IpAddr::V4(v4)
    };

    if !is_local_or_tailscale(ip) {
        return None;
    }
    Some(SocketAddr::new(ip, port).to_string())
}

/// Exact port of `WifiAdb.IsCode` (6 ASCII digits, untrimmed).
pub fn is_code(raw: Option<&str>) -> bool {
    raw.is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_digit()))
}

/// Exact port of `AdbAutoConnect.IsHwSerial`.
pub fn is_hw_serial(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub fn clean_name(raw: Option<&str>) -> Option<String> {
    let s = raw?;
    let cleaned: String = s.chars().filter(|c| !c.is_control()).collect::<String>();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else if trimmed.chars().count() > 60 {
        Some(trimmed.chars().take(60).collect())
    } else {
        Some(trimmed.to_string())
    }
}

pub fn normalize_prefer(raw: &str) -> &'static str {
    if raw.eq_ignore_ascii_case("usb") {
        "usb"
    } else if raw.eq_ignore_ascii_case("wifi") {
        "wifi"
    } else {
        "auto"
    }
}

fn default_true() -> bool {
    true
}

fn default_prefer() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RememberedPhone {
    pub hw_serial: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub endpoint: String,
    #[serde(default = "default_true")]
    pub auto_connect: bool,
    #[serde(default = "default_prefer")]
    pub prefer: String,
    #[serde(default)]
    pub disconnected: bool,
}

#[derive(Debug, Clone, Default)]
struct LivePhoneState {
    state: &'static str,
    via: Option<&'static str>,
    error_kind: Option<&'static str>,
    failures: u32,
    next_at: i64,
    ever_connected: bool,
    bad_endpoint: Option<String>,
    in_flight: bool,
}

impl LivePhoneState {
    fn new_off() -> Self {
        Self {
            state: "off",
            ..Self::default()
        }
    }
}

struct Storage {
    phones: Vec<RememberedPhone>,
    live: HashMap<String, LivePhoneState>,
    hw_by_serial: HashMap<String, String>,
    mdns_cache: (i64, u32, HashMap<String, Vec<String>>),
}

pub struct WifiAdbManager {
    config: Arc<pb_config::ConfigStore>,
    adb: Arc<AdbTracker>,
    phones_path: PathBuf,
    storage: Mutex<Storage>,
    gate: Arc<Semaphore>,
    auto_held: AtomicBool,
    auto_cancel: Mutex<Option<watch::Sender<bool>>>,
    wake: tokio::sync::Notify,
}

/// Parses `adb mdns services` output (`adb-<hw>-<suffix>\t_adb-tls-connect._tcp.\t<ip>:<port>`).
pub fn parse_mdns_services(output: &str) -> HashMap<String, Vec<String>> {
    let mut found: HashMap<String, Vec<String>> = HashMap::new();
    for line in output.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 3 {
            continue;
        }
        let svc_name = parts[0];
        let svc_type = parts[1].trim_end_matches('.');
        let raw_ep = parts[2];
        if svc_type != "_adb-tls-connect._tcp" {
            continue;
        }
        let Some(rest) = svc_name.strip_prefix("adb-") else {
            continue;
        };
        let Some((hw, suffix)) = rest.rsplit_once('-') else {
            continue;
        };
        if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_alphanumeric()) {
            continue;
        }
        if !is_hw_serial(hw) {
            continue;
        }
        let Some(ep) = try_endpoint(Some(raw_ep)) else {
            continue;
        };
        let list = found.entry(hw.to_string()).or_default();
        if !list.contains(&ep) {
            list.push(ep);
        }
    }
    found
}

fn is_network_serial(serial: &str) -> bool {
    pb_tls::usb::is_network_serial(serial)
}

async fn run_adb_cli_ex(
    adb: &str,
    args: &[&str],
    stdin_text: Option<&str>,
    timeout: Duration,
    mut cancel_rx: Option<watch::Receiver<bool>>,
) -> Result<(String, String), &'static str> {
    if let Some(ref rx) = cancel_rx
        && *rx.borrow()
    {
        return Err("cancelled");
    }
    let mut cmd = Command::new(adb);
    cmd.args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if stdin_text.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|_| "adb")?;
    if let Some(input) = stdin_text
        && let Some(mut stdin) = child.stdin.take()
    {
        let _ = stdin.write_all(input.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }

    let output = match cancel_rx.as_mut() {
        Some(rx) => {
            let wait_cancel = async {
                if *rx.borrow() {
                    return;
                }
                while rx.changed().await.is_ok() {
                    if *rx.borrow() {
                        return;
                    }
                }
                std::future::pending::<()>().await;
            };
            tokio::select! {
                res = tokio::time::timeout(timeout, child.wait_with_output()) => {
                    res.map_err(|_| "unreachable")?.map_err(|_| "adb")?
                }
                _ = wait_cancel => {
                    return Err("cancelled");
                }
            }
        }
        None => tokio::time::timeout(timeout, child.wait_with_output())
            .await
            .map_err(|_| "unreachable")?
            .map_err(|_| "adb")?,
    };

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    Ok((stdout, stderr))
}

async fn run_adb_cli(
    adb: &str,
    args: &[&str],
    stdin_text: Option<&str>,
    timeout: Duration,
) -> Result<String, &'static str> {
    let (out, err) = run_adb_cli_ex(adb, args, stdin_text, timeout, None).await?;
    Ok(format!("{out}\n{err}"))
}

fn classify_pair_output(out: &str) -> Result<(), &'static str> {
    if out.contains("Successfully paired to ") {
        Ok(())
    } else if out.contains("Wrong password") {
        Err("wrongCode")
    } else if out.contains("Unable to start pairing client") {
        Err("unreachable")
    } else {
        Err("pairFailed")
    }
}

fn classify_connect_output(out: &str) -> Result<(), &'static str> {
    for line in out.lines() {
        let t = line.trim();
        if t.starts_with("connected to ") || t.starts_with("already connected to ") {
            return Ok(());
        }
    }
    if out.contains("failed to authenticate") {
        Err("notPaired")
    } else if out.contains("failed to connect") || out.contains("cannot connect") {
        Err("unreachable")
    } else {
        Err("connectFailed")
    }
}

fn load_phones_file(path: &PathBuf) -> Vec<RememberedPhone> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(items) = serde_json::from_str::<Vec<RememberedPhone>>(&raw) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in items {
        if !is_hw_serial(&p.hw_serial) {
            continue;
        }
        let Some(ep) = try_endpoint(Some(&p.endpoint)) else {
            continue;
        };
        if !seen.insert(p.hw_serial.clone()) {
            continue;
        }
        out.push(RememberedPhone {
            hw_serial: p.hw_serial,
            name: clean_name(p.name.as_deref()),
            endpoint: ep,
            auto_connect: p.auto_connect,
            prefer: normalize_prefer(&p.prefer).to_string(),
            disconnected: p.disconnected,
        });
        if out.len() >= MAX_REMEMBERED {
            break;
        }
    }
    out
}

fn save_phones_atomic(path: &PathBuf, phones: &[RememberedPhone]) -> Result<(), String> {
    let json = serde_json::to_string_pretty(phones).map_err(|e| e.to_string())?;
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    pb_config::paths::write_all_private(&tmp, json.as_bytes()).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

fn jitter_backoff_ms(failures: u32) -> i64 {
    let shift = failures.saturating_sub(1).min(8);
    let base = (FIRST_RETRY_MS << shift).min(MAX_RETRY_MS);
    let mut b = [0u8; 2];
    // SAFETY: `arc4random_buf` fills any valid buffer on macOS.
    unsafe { libc::arc4random_buf(b.as_mut_ptr().cast(), b.len()) };
    let r = f64::from(u16::from_le_bytes(b)) / f64::from(u16::MAX); // 0..1
    let factor = 0.75 + r * 0.5; // 0.75..1.25 (±25% jitter)
    ((base as f64) * factor).round() as i64
}

impl WifiAdbManager {
    pub fn new(
        config: Arc<pb_config::ConfigStore>,
        adb: Arc<AdbTracker>,
        config_dir: PathBuf,
    ) -> Arc<Self> {
        let phones_path = config_dir.join("wifi-adb-phones.json");
        let phones = load_phones_file(&phones_path);
        let mut live = HashMap::new();
        for p in &phones {
            live.insert(p.hw_serial.clone(), LivePhoneState::new_off());
        }
        Arc::new(Self {
            config,
            adb,
            phones_path,
            storage: Mutex::new(Storage {
                phones,
                live,
                hw_by_serial: HashMap::new(),
                mdns_cache: (0, 0, HashMap::new()),
            }),
            gate: Arc::new(Semaphore::new(1)),
            auto_held: AtomicBool::new(false),
            auto_cancel: Mutex::new(None),
            wake: tokio::sync::Notify::new(),
        })
    }

    pub fn has_phones(&self) -> bool {
        !self
            .storage
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .phones
            .is_empty()
    }

    fn global_auto_connect(&self) -> bool {
        let (live, _) = self.config.get_cached();
        live.get("wifiAdb")
            .and_then(Value::as_object)
            .and_then(|m| m.get("autoConnect"))
            == Some(&Value::Bool(true))
    }

    async fn acquire_manual_gate(&self) -> Result<tokio::sync::OwnedSemaphorePermit, &'static str> {
        if let Ok(permit) = Arc::clone(&self.gate).try_acquire_owned() {
            return Ok(permit);
        }
        if self.auto_held.load(Ordering::Acquire) {
            if let Some(tx) = self
                .auto_cancel
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
            {
                let _ = tx.send(true);
            }
            tokio::time::timeout(MANUAL_TIMEOUT, Arc::clone(&self.gate).acquire_owned())
                .await
                .map_err(|_| "busy")?
                .map_err(|_| "busy")
        } else {
            Err("busy")
        }
    }

    /// `POST /api/adb/wifi/pair` (`WifiAdb.cs:58-59`).
    pub async fn pair(&self, address: Option<&str>, code: Option<&str>) -> (u16, Value) {
        let Some(ep) = try_endpoint(address) else {
            return (400, err_body("address"));
        };
        if !is_code(code) {
            return (400, err_body("code"));
        }
        let code_str = code.unwrap_or("");
        let Some(adb) = self.adb.resolve_adb() else {
            return (400, err_body("adb"));
        };
        let _permit = match self.acquire_manual_gate().await {
            Ok(p) => p,
            Err(k) => return (400, err_body(k)),
        };

        let stdin_payload = format!("{code_str}\n");
        let output =
            match run_adb_cli(&adb, &["pair", &ep], Some(&stdin_payload), MANUAL_TIMEOUT).await {
                Ok(o) => o,
                Err(k) => return (400, err_body(k)),
            };
        match classify_pair_output(&output) {
            Ok(()) => (200, json!({ "ok": true, "remembered": false })),
            Err(k) => (400, err_body(k)),
        }
    }

    /// `POST /api/adb/wifi/connect` (`WifiAdb.cs:60-61`).
    pub async fn connect(&self, address: Option<&str>, remember: bool) -> (u16, Value) {
        let Some(ep) = try_endpoint(address) else {
            return (400, err_body("address"));
        };
        let Some(adb) = self.adb.resolve_adb() else {
            return (400, err_body("adb"));
        };
        let _permit = match self.acquire_manual_gate().await {
            Ok(p) => p,
            Err(k) => return (400, err_body(k)),
        };

        let output = match run_adb_cli(&adb, &["connect", &ep], None, MANUAL_TIMEOUT).await {
            Ok(o) => o,
            Err(k) => return (400, err_body(k)),
        };
        if let Err(k) = classify_connect_output(&output) {
            return (400, err_body(k));
        }

        let mut remembered = false;
        if (remember || self.has_phones())
            && let Ok((raw_hw, _)) = run_adb_cli_ex(
                &adb,
                &["-s", &ep, "shell", "getprop", "ro.serialno"],
                None,
                SHORT_TIMEOUT,
                None,
            )
            .await
        {
            let hw = raw_hw.lines().next().unwrap_or("").trim().to_string();
            if is_hw_serial(&hw) {
                if !remember {
                    remembered = self.mark_reconnected(&hw, &ep);
                } else {
                    let model = run_adb_cli_ex(
                        &adb,
                        &["-s", &ep, "shell", "getprop", "ro.product.model"],
                        None,
                        SHORT_TIMEOUT,
                        None,
                    )
                    .await
                    .ok()
                    .and_then(|(out, _)| clean_name(out.lines().next()));
                    remembered = self.remember_phone(&hw, model, &ep);
                }
            }
        }
        self.adb.trigger_recheck();
        (200, json!({ "ok": true, "remembered": remembered }))
    }

    fn mark_reconnected(&self, hw: &str, ep: &str) -> bool {
        let mut st = self.storage.lock().unwrap_or_else(|e| e.into_inner());
        let Some(idx) = st.phones.iter().position(|p| p.hw_serial == hw) else {
            return false;
        };
        if st.phones[idx].disconnected || st.phones[idx].endpoint != ep {
            let mut next = st.phones.clone();
            next[idx].disconnected = false;
            if try_endpoint(Some(ep)).is_some() {
                next[idx].endpoint = ep.to_string();
            }
            if save_phones_atomic(&self.phones_path, &next).is_ok() {
                st.phones = next;
            }
        }
        let live = st
            .live
            .entry(hw.to_string())
            .or_insert_with(LivePhoneState::new_off);
        live.failures = 0;
        live.next_at = 0;
        live.error_kind = None;
        live.bad_endpoint = None;
        live.ever_connected = true;
        live.state = "connected";
        live.via = Some("Wi-Fi");
        st.hw_by_serial.insert(ep.to_string(), hw.to_string());
        true
    }

    fn remember_phone(&self, hw: &str, model: Option<String>, ep: &str) -> bool {
        if !is_hw_serial(hw) {
            return false;
        }
        let Some(canon_ep) = try_endpoint(Some(ep)) else {
            return false;
        };
        let mut st = self.storage.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = st.phones.clone();
        if let Some(existing) = next.iter_mut().find(|p| p.hw_serial == hw) {
            existing.endpoint = canon_ep.clone();
            if model.is_some() {
                existing.name = model;
            }
            existing.disconnected = false;
        } else {
            while next.len() >= MAX_REMEMBERED {
                next.remove(0);
            }
            next.push(RememberedPhone {
                hw_serial: hw.to_string(),
                name: model,
                endpoint: canon_ep.clone(),
                auto_connect: true,
                prefer: "auto".to_string(),
                disconnected: false,
            });
        }
        if save_phones_atomic(&self.phones_path, &next).is_err() {
            return st.phones.iter().any(|p| p.hw_serial == hw);
        }
        st.phones = next;
        let live = st
            .live
            .entry(hw.to_string())
            .or_insert_with(LivePhoneState::new_off);
        live.failures = 0;
        live.next_at = 0;
        live.error_kind = None;
        live.bad_endpoint = None;
        live.ever_connected = true;
        live.state = "connected";
        live.via = Some("Wi-Fi");
        st.hw_by_serial.insert(canon_ep, hw.to_string());
        drop(st);
        self.wake.notify_waiters();
        true
    }

    /// `POST /api/adb/wifi/phone` (`WifiAdb.cs:63-64`).
    pub fn update_phone(
        &self,
        hw_serial: Option<&str>,
        auto_connect: Option<bool>,
        prefer: Option<&str>,
    ) -> (u16, Option<Value>) {
        let Some(hw) = hw_serial.filter(|s| !s.is_empty()) else {
            return (404, None);
        };
        let mut st = self.storage.lock().unwrap_or_else(|e| e.into_inner());
        let Some(idx) = st.phones.iter().position(|p| p.hw_serial == hw) else {
            return (404, None);
        };
        let mut next = st.phones.clone();
        if let Some(ac) = auto_connect {
            next[idx].auto_connect = ac;
        }
        if let Some(pref) = prefer {
            next[idx].prefer = normalize_prefer(pref).to_string();
        }
        next[idx].disconnected = false;
        if save_phones_atomic(&self.phones_path, &next).is_err() {
            return (500, Some(err_body("saveFailed")));
        }
        st.phones = next;
        let live = st
            .live
            .entry(hw.to_string())
            .or_insert_with(LivePhoneState::new_off);
        live.failures = 0;
        live.next_at = 0;
        live.error_kind = None;
        if auto_connect == Some(false)
            && let Some(tx) = self
                .auto_cancel
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
        {
            let _ = tx.send(true);
        }
        drop(st);
        self.wake.notify_waiters();
        (200, Some(json!({ "ok": true })))
    }

    /// `POST /api/adb/wifi/forget` (`WifiAdb.cs:65-66`).
    pub fn forget(&self, hw_serial: Option<&str>) -> (u16, Option<Value>) {
        let Some(hw) = hw_serial.filter(|s| !s.is_empty()) else {
            return (404, None);
        };
        let mut st = self.storage.lock().unwrap_or_else(|e| e.into_inner());
        let Some(idx) = st.phones.iter().position(|p| p.hw_serial == hw) else {
            return (404, None);
        };
        let mut next = st.phones.clone();
        next.remove(idx);
        if save_phones_atomic(&self.phones_path, &next).is_err() {
            return (500, Some(err_body("saveFailed")));
        }
        st.phones = next;
        st.live.remove(hw);
        st.hw_by_serial.retain(|_, v| v != hw);
        drop(st);
        if let Some(tx) = self
            .auto_cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            let _ = tx.send(true);
        }
        (200, Some(json!({ "ok": true })))
    }

    /// `POST /api/adb/wifi/disconnect` (`WifiAdb.cs:67-74`).
    pub async fn disconnect(&self, hw_serial: Option<&str>) -> (u16, Option<Value>) {
        let Some(hw) = hw_serial.filter(|s| !s.is_empty()) else {
            return (404, None);
        };
        let Some(adb) = self.adb.resolve_adb() else {
            return (400, Some(err_body("adb")));
        };

        let targets: Vec<String> = {
            let mut st = self.storage.lock().unwrap_or_else(|e| e.into_inner());
            let Some(idx) = st.phones.iter().position(|p| p.hw_serial == hw) else {
                return (404, None);
            };
            let mut next = st.phones.clone();
            next[idx].disconnected = true;
            if save_phones_atomic(&self.phones_path, &next).is_err() {
                return (500, Some(err_body("saveFailed")));
            }
            let ep = next[idx].endpoint.clone();
            st.phones = next;
            if let Some(live) = st.live.get_mut(hw) {
                live.state = "off";
                live.via = None;
                live.next_at = 0;
                live.in_flight = false;
            }
            let mut list: Vec<String> = st
                .hw_by_serial
                .iter()
                .filter(|(serial, owner)| owner.as_str() == hw && is_network_serial(serial))
                .map(|(serial, _)| serial.clone())
                .collect();
            if !list.contains(&ep) {
                list.push(ep);
            }
            list
        };

        if let Some(tx) = self
            .auto_cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            let _ = tx.send(true);
        }

        let mut adb_failed = false;
        for serial in targets {
            if run_adb_cli(&adb, &["disconnect", &serial], None, SHORT_TIMEOUT)
                .await
                .is_err()
            {
                adb_failed = true;
            }
        }
        self.adb.trigger_recheck();

        if adb_failed {
            (400, Some(err_body("adb")))
        } else {
            (200, Some(json!({ "ok": true })))
        }
    }

    /// Builds the `wifiAdb` section for `GET /api/info` (`AdbAutoConnect.cs:527-567`).
    pub fn info_json(&self) -> Value {
        let snap = self.adb.snapshot();
        self.info_json_with(&snap)
    }

    pub fn info_json_with(&self, snap: &crate::adb::AdbSnapshot) -> Value {
        let auto_connect = self.global_auto_connect();
        let now = now_epoch_ms();
        let st = self.storage.lock().unwrap_or_else(|e| e.into_inner());

        let phones: Vec<Value> = st
            .phones
            .iter()
            .map(|p| {
                let live = st.live.get(&p.hw_serial);
                let over_usb = snap.devices.iter().any(|d| {
                    !is_network_serial(d)
                        && (d == &p.hw_serial
                            || st.hw_by_serial.get(d).is_some_and(|h| h == &p.hw_serial))
                });
                let over_wifi = snap.devices.iter().any(|d| {
                    is_network_serial(d)
                        && (d == &p.endpoint
                            || st.hw_by_serial.get(d).is_some_and(|h| h == &p.hw_serial))
                });
                let unauth_wifi = snap.unauthorized.iter().any(|d| d == &p.endpoint);

                let (state, via, error_kind, next_at) = if over_wifi {
                    ("connected", Some("Wi-Fi"), None, 0)
                } else if unauth_wifi {
                    (
                        "authFailed",
                        if over_usb { Some("USB") } else { None },
                        Some("notPaired"),
                        live.map_or(0, |l| l.next_at),
                    )
                } else if over_usb
                    && (!auto_connect || !p.auto_connect || p.disconnected || p.prefer != "wifi")
                {
                    ("connected", Some("USB"), None, 0)
                } else if let Some(l) = live {
                    let s = if l.state.is_empty() { "off" } else { l.state };
                    (s, l.via, l.error_kind, l.next_at)
                } else {
                    ("off", None, None, 0)
                };

                let retry_in_seconds = if next_at > now && state != "connected" && state != "off" {
                    (next_at - now + 999) / 1000
                } else {
                    0
                };

                let mut obj = serde_json::Map::new();
                obj.insert("hwSerial".to_string(), json!(p.hw_serial));
                obj.insert("name".to_string(), json!(p.name));
                obj.insert("endpoint".to_string(), json!(p.endpoint));
                obj.insert("autoConnect".to_string(), json!(p.auto_connect));
                obj.insert("prefer".to_string(), json!(p.prefer));
                obj.insert("state".to_string(), json!(state));
                obj.insert("via".to_string(), json!(via));
                obj.insert("suppressed".to_string(), json!(p.disconnected));
                obj.insert("errorKind".to_string(), json!(error_kind));
                obj.insert("retryInSeconds".to_string(), json!(retry_in_seconds));
                Value::Object(obj)
            })
            .collect();

        json!({
            "autoConnect": auto_connect,
            "phones": phones,
        })
    }

    /// Spawns a zero-overhead auto-connect monitor that sleeps indefinitely (0 Hz wakeups)
    /// when `wifiAdb.autoConnect` is disabled or no phones are remembered (`AdbAutoConnect.Tick`).
    pub fn spawn_auto_connect(self: &Arc<Self>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let wake_ref = Arc::clone(&me);
            let hook: Arc<dyn Fn() + Send + Sync> = Arc::new(move || wake_ref.wake.notify_one());
            me.config.add_change_hook(Arc::downgrade(&hook));
            let _keep_hook = hook;
            loop {
                let seen = me.config.change_seq();
                if !me.global_auto_connect() || !me.has_phones() {
                    let notified = me.wake.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    if me.config.change_seq() == seen
                        && (!me.global_auto_connect() || !me.has_phones())
                    {
                        notified.await;
                    }
                    continue;
                }
                me.auto_tick().await;
                let notified = me.wake.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if me.config.change_seq() == seen {
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(6)) => {}
                        _ = notified => {}
                    }
                }
            }
        });
    }

    async fn auto_tick(self: &Arc<Self>) {
        let snap = self.adb.snapshot();
        let Some(adb) = snap.adb.clone() else {
            return;
        };
        let (live_cfg, _) = self.config.get_cached();
        let ignored: HashSet<String> = live_cfg
            .get("ignoredDeviceSerials")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let pinned = live_cfg
            .get("deviceSerial")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let now = now_epoch_ms();
        let candidate: Option<RememberedPhone> = {
            let mut st = self.storage.lock().unwrap_or_else(|e| e.into_inner());
            let mut pick = None;
            let phones_snapshot = st.phones.clone();
            for p in &phones_snapshot {
                let over_usb = snap.devices.iter().any(|d| {
                    !is_network_serial(d)
                        && (d == &p.hw_serial
                            || st.hw_by_serial.get(d).is_some_and(|h| h == &p.hw_serial))
                });
                let over_wifi = snap.devices.iter().any(|d| {
                    is_network_serial(d)
                        && (d == &p.endpoint
                            || st.hw_by_serial.get(d).is_some_and(|h| h == &p.hw_serial))
                });
                let unauth_wifi = snap.unauthorized.iter().any(|d| d == &p.endpoint);
                let live = st
                    .live
                    .entry(p.hw_serial.clone())
                    .or_insert_with(LivePhoneState::new_off);

                if over_wifi {
                    live.state = "connected";
                    live.via = Some("Wi-Fi");
                    live.error_kind = None;
                    live.failures = 0;
                    live.next_at = 0;
                    live.ever_connected = true;
                    continue;
                }
                if unauth_wifi {
                    live.state = "authFailed";
                    live.via = if over_usb { Some("USB") } else { None };
                    live.error_kind = Some("notPaired");
                    continue;
                }
                let wanted = !ignored.contains(&p.hw_serial)
                    && pinned
                        .as_deref()
                        .is_none_or(|pin| pin == p.hw_serial || pin == p.endpoint);
                if !p.auto_connect
                    || p.disconnected
                    || p.prefer == "usb"
                    || (over_usb && p.prefer == "auto")
                    || !wanted
                {
                    live.state = if over_usb { "connected" } else { "off" };
                    live.via = if over_usb { Some("USB") } else { None };
                    continue;
                }
                if !live.in_flight && now >= live.next_at && pick.is_none() {
                    live.in_flight = true;
                    live.state = if live.ever_connected {
                        "reconnecting"
                    } else {
                        "connecting"
                    };
                    pick = Some(p.clone());
                }
            }
            pick
        };

        let Some(phone) = candidate else {
            return;
        };

        let Ok(_permit) = Arc::clone(&self.gate).try_acquire_owned() else {
            let mut st = self.storage.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(l) = st.live.get_mut(&phone.hw_serial) {
                l.in_flight = false;
                l.state = "off";
            }
            return;
        };
        let (cancel_tx, cancel_rx) = watch::channel(false);
        self.auto_held.store(true, Ordering::Release);
        *self.auto_cancel.lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel_tx);

        let result = self.attempt_auto(&adb, &phone, cancel_rx).await;

        *self.auto_cancel.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.auto_held.store(false, Ordering::Release);

        let now_after = now_epoch_ms();
        let mut st = self.storage.lock().unwrap_or_else(|e| e.into_inner());
        if !st.phones.iter().any(|p| p.hw_serial == phone.hw_serial) {
            return;
        }
        let live = st
            .live
            .entry(phone.hw_serial.clone())
            .or_insert_with(LivePhoneState::new_off);
        live.in_flight = false;
        match result {
            Ok(connected_ep) => {
                live.state = "connected";
                live.via = Some("Wi-Fi");
                live.error_kind = None;
                live.failures = 0;
                live.next_at = 0;
                live.ever_connected = true;
                live.bad_endpoint = None;
                st.hw_by_serial
                    .insert(connected_ep.clone(), phone.hw_serial.clone());
                if connected_ep != phone.endpoint
                    && let Some(idx) = st
                        .phones
                        .iter()
                        .position(|p| p.hw_serial == phone.hw_serial)
                {
                    let mut next = st.phones.clone();
                    next[idx].endpoint = connected_ep;
                    if save_phones_atomic(&self.phones_path, &next).is_ok() {
                        st.phones = next;
                    }
                }
                self.adb.trigger_recheck();
            }
            Err("cancelled") => {
                // Cancellation from disconnect/forget/manual yield must not count as failure or overwrite state.
            }
            Err(kind) => {
                live.failures = live.failures.saturating_add(1);
                if kind == "notPaired" {
                    live.state = "authFailed";
                    live.error_kind = Some("notPaired");
                    live.next_at = now_after + jitter_backoff_ms(10);
                } else if kind == "identityMismatch" {
                    live.state = "identityMismatch";
                    live.error_kind = Some("identityMismatch");
                    live.bad_endpoint = Some(phone.endpoint.clone());
                    live.next_at = now_after + jitter_backoff_ms(live.failures);
                } else {
                    live.state = "reconnecting";
                    live.error_kind = Some(kind);
                    live.next_at = now_after + jitter_backoff_ms(live.failures);
                }
            }
        }
    }

    async fn connect_and_verify(
        &self,
        adb: &str,
        ep: &str,
        expected_hw: &str,
        cancel_rx: watch::Receiver<bool>,
    ) -> Result<(), &'static str> {
        let (out, err) = run_adb_cli_ex(
            adb,
            &["connect", ep],
            None,
            MANUAL_TIMEOUT,
            Some(cancel_rx.clone()),
        )
        .await?;
        classify_connect_output(&format!("{out}\n{err}"))?;
        let (hw_out, _) = run_adb_cli_ex(
            adb,
            &["-s", ep, "shell", "getprop", "ro.serialno"],
            None,
            SHORT_TIMEOUT,
            Some(cancel_rx),
        )
        .await?;
        let actual_hw = hw_out.lines().next().unwrap_or("").trim();
        if actual_hw != expected_hw {
            let _ = run_adb_cli(adb, &["disconnect", ep], None, SHORT_TIMEOUT).await;
            return Err("identityMismatch");
        }
        Ok(())
    }

    async fn attempt_auto(
        &self,
        adb: &str,
        phone: &RememberedPhone,
        cancel_rx: watch::Receiver<bool>,
    ) -> Result<String, &'static str> {
        let bad_ep = {
            let st = self.storage.lock().unwrap_or_else(|e| e.into_inner());
            st.live
                .get(&phone.hw_serial)
                .and_then(|l| l.bad_endpoint.clone())
        };
        let skip_primary = bad_ep.as_deref() == Some(phone.endpoint.as_str());
        let mut saw_mismatch = skip_primary;
        if !skip_primary {
            match self
                .connect_and_verify(adb, &phone.endpoint, &phone.hw_serial, cancel_rx.clone())
                .await
            {
                Ok(()) => return Ok(phone.endpoint.clone()),
                Err("cancelled") => return Err("cancelled"),
                Err("notPaired") => return Err("notPaired"),
                Err("identityMismatch") => saw_mismatch = true,
                Err(_) => {}
            }
        }
        if *cancel_rx.borrow() {
            return Err("cancelled");
        }

        // Fall back to `adb mdns services`
        {
            let mut st = self.storage.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(l) = st.live.get_mut(&phone.hw_serial) {
                l.state = "discovering";
            }
        }
        let discovered = self
            .discover_mdns(adb, &phone.hw_serial, cancel_rx.clone())
            .await?;
        for ep in discovered {
            if ep == phone.endpoint || bad_ep.as_deref() == Some(ep.as_str()) {
                continue;
            }
            match self
                .connect_and_verify(adb, &ep, &phone.hw_serial, cancel_rx.clone())
                .await
            {
                Ok(()) => return Ok(ep),
                Err("cancelled") => return Err("cancelled"),
                Err("notPaired") => return Err("notPaired"),
                Err("identityMismatch") => saw_mismatch = true,
                Err(_) => {}
            }
        }
        Err(if saw_mismatch {
            "identityMismatch"
        } else {
            "unreachable"
        })
    }

    async fn discover_mdns(
        &self,
        adb: &str,
        hw: &str,
        cancel_rx: watch::Receiver<bool>,
    ) -> Result<Vec<String>, &'static str> {
        let now = now_epoch_ms();
        {
            let st = self.storage.lock().unwrap_or_else(|e| e.into_inner());
            let (next_at, _, ref map) = st.mdns_cache;
            if now < next_at {
                return Ok(map.get(hw).cloned().unwrap_or_default());
            }
        }
        let out = run_adb_cli_ex(
            adb,
            &["mdns", "services"],
            None,
            SHORT_TIMEOUT,
            Some(cancel_rx),
        )
        .await;
        let mut st = self.storage.lock().unwrap_or_else(|e| e.into_inner());
        match out {
            Ok((stdout, _)) => {
                let parsed = parse_mdns_services(&stdout);
                let result = parsed.get(hw).cloned().unwrap_or_default();
                if result.is_empty() {
                    let fails = st.mdns_cache.1.saturating_add(1).min(6);
                    let wait_ms = (5_000i64 << fails).min(MAX_RETRY_MS);
                    st.mdns_cache = (now_epoch_ms() + wait_ms, fails, parsed);
                } else {
                    st.mdns_cache = (now_epoch_ms() + 5_000, 0, parsed);
                }
                Ok(result)
            }
            Err("cancelled") => Err("cancelled"),
            Err(_) => {
                let fails = st.mdns_cache.1.saturating_add(1).min(6);
                let wait_ms = (5_000i64 << fails).min(MAX_RETRY_MS);
                st.mdns_cache.0 = now_epoch_ms() + wait_ms;
                st.mdns_cache.1 = fails;
                Ok(Vec::new())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_code_serial_and_mdns_validation() {
        assert_eq!(
            try_endpoint(Some("192.168.1.20:37000")).as_deref(),
            Some("192.168.1.20:37000")
        );
        assert_eq!(
            try_endpoint(Some("100.80.1.5:41000")).as_deref(),
            Some("100.80.1.5:41000")
        );
        assert_eq!(
            try_endpoint(Some("[fd00::1]:5555")).as_deref(),
            Some("[fd00::1]:5555")
        );
        assert_eq!(try_endpoint(Some("8.8.8.8:5555")), None); // public IP rejected
        assert_eq!(try_endpoint(Some("192.168.01.20:5555")), None); // leading zero rejected
        assert_eq!(try_endpoint(Some("phone.local:5555")), None); // hostname rejected
        assert_eq!(try_endpoint(Some("192.168.1.20:0")), None);

        assert!(is_code(Some("123456")));
        assert!(!is_code(Some(" 123456")));
        assert!(!is_code(Some("12345")));
        assert!(!is_code(Some("12345a")));

        assert!(is_hw_serial("R58M12345"));
        assert!(!is_hw_serial("-bad"));
        assert!(!is_hw_serial("bad/serial"));

        assert!(
            classify_pair_output("Successfully paired to 192.168.1.20:37000 [guid=abc]").is_ok()
        );
        assert_eq!(
            classify_pair_output("Failed: Wrong password or connection was dropped."),
            Err("wrongCode")
        );
        assert!(classify_connect_output("connected to 192.168.1.20:41000").is_ok());
        assert_eq!(
            classify_connect_output("failed to authenticate to 192.168.1.20:41000"),
            Err("notPaired")
        );

        let mdns = parse_mdns_services(
            "List of discovered mdns services\nadb-R58M12345-xyz123\t_adb-tls-connect._tcp.\t192.168.1.20:41234\nadb-R58M12345-abc\t_adb-tls-pairing._tcp.\t192.168.1.20:37000\n",
        );
        assert_eq!(
            mdns.get("R58M12345").cloned(),
            Some(vec!["192.168.1.20:41234".to_string()])
        );
    }

    #[test]
    fn remembered_phone_persistence_update_and_forget() {
        let tmp = std::env::temp_dir().join(format!("pb-wifi-adb-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("mkdir");
        let cfg = Arc::new(pb_config::ConfigStore::new(tmp.join("config.json")));
        let usb = Arc::new(pb_tls::usb::UsbLink::new(0, String::new()));
        let adb = AdbTracker::new(Arc::clone(&cfg), usb);
        let mgr = WifiAdbManager::new(Arc::clone(&cfg), adb, tmp.clone());

        assert!(mgr.remember_phone("R58M1", Some("Pixel 8".to_string()), "192.168.1.20:41000"));
        let info = mgr.info_json();
        assert_eq!(info["autoConnect"], false);
        assert_eq!(info["phones"].as_array().unwrap().len(), 1);
        assert_eq!(info["phones"][0]["name"], "Pixel 8");

        let (st, _) = mgr.update_phone(Some("R58M1"), Some(false), Some("WIFI"));
        assert_eq!(st, 200);
        assert_eq!(mgr.info_json()["phones"][0]["prefer"], "wifi");
        assert_eq!(mgr.info_json()["phones"][0]["autoConnect"], false);

        assert_eq!(mgr.forget(Some("MISSING")).0, 404);
        assert_eq!(mgr.forget(Some("R58M1")).0, 200);
        assert!(mgr.info_json()["phones"].as_array().unwrap().is_empty());

        let _ = fs::remove_dir_all(&tmp);
    }
}
