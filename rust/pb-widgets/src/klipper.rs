//! Klipper / Moonraker 3D printer monitor (`KlipperConfig.cs`, `KlipperMonitor.cs`).
//! Also exports shared local-only HTTP transport, printer status/job DTOs, and helpers
//! reused by `octoprint.rs`.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pb_config::ConfigStore;
use serde::Serialize;
use serde_json::{Map, Value, json};
use tokio::sync::watch;

use crate::jellyfin::is_local_ip;
use crate::mail::clean_host;
use crate::net::{CurlOptions, FetchError, PHONEBOX_UA, curl_fetch, resolve_filtered};

pub const MAX_PRINTERS: usize = 4;
pub const MAX_NAME: usize = 40;
pub const MAX_API_KEY: usize = 128;
pub const KLIPPER_DEFAULT_PORT: u16 = 7125;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_BODY_BYTES: usize = 1024 * 1024;
const CONFIG_CHECK: Duration = Duration::from_secs(1);
const POLL_EVERY: Duration = Duration::from_secs(5);
const FIRST_RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(60);
const METADATA_RETRY: Duration = Duration::from_secs(30);
const METADATA_RETRY_MAX: Duration = Duration::from_secs(300);

// ---------------------------------------------------------------------------
// Shared DTOs (used by both /api/klipper and /api/octoprint)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KlipperTool {
    pub index: usize,
    pub temp: f64,
    pub target: Option<f64>,
    pub color: Option<String>,
    pub material: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KlipperJob {
    pub status: String,
    pub percent: Option<i64>,
    pub remaining_sec: Option<i64>,
    pub remaining_at: Option<i64>,
    pub elapsed_sec: Option<i64>,
    pub layer: Option<i64>,
    pub layers: Option<i64>,
    pub file: Option<String>,
    pub message: Option<String>,
    pub bed: Option<f64>,
    pub bed_target: Option<f64>,
    pub chamber: Option<f64>,
    pub tools: Vec<KlipperTool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KlipperPrinterStatus {
    pub name: String,
    pub state: String, // "off" | "connecting" | "connected" | "error"
    pub error_kind: Option<String>,
    pub updated: Option<i64>,
    pub job: Option<KlipperJob>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KlipperTestResult {
    pub ok: bool,
    pub error_kind: Option<String>,
    pub klippy_state: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KlipperPrinter {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub api_key: Option<String>,
}

impl KlipperPrinter {
    pub fn signature(&self) -> String {
        format!(
            "{}|{}|{}",
            self.host,
            self.port,
            self.api_key.as_deref().unwrap_or("")
        )
    }
}

// ---------------------------------------------------------------------------
// Shared Helpers (config normalization, local-only HTTP, text cleaning)
// ---------------------------------------------------------------------------

pub(crate) fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub(crate) fn field_ci<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    obj.get(key).or_else(|| {
        obj.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    })
}

pub(crate) fn clean_text_max(raw: Option<&str>, max_len: usize) -> Option<String> {
    let cleaned: String = raw?.chars().filter(|c| !c.is_control()).collect();
    let t = cleaned.trim();
    if t.is_empty() {
        return None;
    }
    let cut: String = t.chars().take(max_len).collect();
    let out = cut.trim_end();
    if out.is_empty() {
        None
    } else {
        Some(out.to_string())
    }
}

pub(crate) fn clean_printer_name(raw: Option<&str>) -> String {
    clean_text_max(raw, MAX_NAME).unwrap_or_else(|| "Printer".to_string())
}

pub(crate) fn clean_api_key(raw: Option<&str>) -> Option<String> {
    let t = raw?.trim();
    if t.is_empty() || t.chars().any(char::is_control) {
        return None;
    }
    let cut: String = t.chars().take(MAX_API_KEY).collect();
    if cut.is_empty() { None } else { Some(cut) }
}

pub(crate) fn is_public_literal(raw_host: Option<&str>) -> bool {
    let Some(h) = clean_host(raw_host) else {
        return false;
    };
    h.parse::<IpAddr>().is_ok_and(|ip| !is_local_ip(ip))
}

pub(crate) fn clean_local_host(raw_host: Option<&str>) -> Option<String> {
    let h = clean_host(raw_host)?;
    if let Ok(ip) = h.parse::<IpAddr>()
        && !is_local_ip(ip)
    {
        return None;
    }
    Some(h)
}

pub(crate) fn clean_port(v: Option<&Value>, default_port: u16) -> u16 {
    let n = v.and_then(|val| {
        val.as_i64()
            .or_else(|| val.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
    });
    match n {
        Some(p) if (1..=65535).contains(&p) => p as u16,
        _ => default_port,
    }
}

/// Exact duplicate name numbering matching `KlipperConfig.Normalized` & `OctoPrintConfig.Normalized`.
pub(crate) fn dedup_printer_names(names: &mut [String]) {
    let mut reserved: HashSet<String> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
    let mut used: HashSet<String> = HashSet::new();
    for name in names.iter_mut() {
        let lc = name.to_ascii_lowercase();
        if used.insert(lc) {
            continue;
        }
        let stem = name.clone();
        let mut idx = 2usize;
        loop {
            let suffix = format!(" {idx}");
            let max_stem = MAX_NAME.saturating_sub(suffix.len());
            let base: String = stem.chars().take(max_stem).collect();
            let cand = format!("{}{}", base.trim_end(), suffix);
            let cand_lc = cand.to_ascii_lowercase();
            if !reserved.contains(&cand_lc) && !used.contains(&cand_lc) {
                reserved.insert(cand_lc.clone());
                used.insert(cand_lc);
                *name = cand;
                break;
            }
            idx += 1;
        }
    }
}

pub(crate) fn clean_gcode_filename(raw: Option<&str>) -> Option<String> {
    let s = raw?;
    let base = s.rsplit(['/', '\\']).next().unwrap_or(s);
    let cleaned: String = base.chars().filter(|c| !c.is_control()).collect();
    let mut t = cleaned.trim();
    if t.len() >= 6 && t[t.len() - 6..].eq_ignore_ascii_case(".gcode") {
        t = &t[..t.len() - 6];
    }
    let t = t.trim();
    if t.is_empty() {
        return None;
    }
    let cut: String = t.chars().take(120).collect();
    let out = cut.trim_end();
    if out.is_empty() {
        None
    } else {
        Some(out.to_string())
    }
}

pub(crate) fn round1(v: f64) -> Option<f64> {
    if v.is_finite() && v.abs() < 1e9 {
        Some((v * 10.0).round() / 10.0)
    } else {
        None
    }
}

pub(crate) fn json_f64(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64).filter(|d| d.is_finite())
}

pub(crate) fn json_i64(v: Option<&Value>) -> Option<i64> {
    v.and_then(|x| {
        x.as_i64().or_else(|| {
            x.as_f64()
                .filter(|d| d.is_finite())
                .map(|d| d.round() as i64)
        })
    })
}

pub(crate) fn percent_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub(crate) fn host_authority(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

/// Local-only plain HTTP GET returning `(status, body_bytes)`.
pub(crate) fn local_http_get_raw(
    host: &str,
    port: u16,
    api_key: Option<&str>,
    path_and_query: &str,
) -> Result<(u16, Vec<u8>), &'static str> {
    let ips = resolve_filtered(host, port, is_local_ip).map_err(|e| match e {
        FetchError::BlockedIp => "notLocal",
        FetchError::Dns(_) => "dns",
        _ => "other",
    })?;
    let auth_host = host_authority(host);
    let url = format!("http://{auth_host}:{port}{path_and_query}");

    let mut last_err: &'static str = "other";
    for ip in ips.into_iter().take(4) {
        let mut hdrs: Vec<(&str, &str)> = Vec::new();
        if let Some(k) = api_key.filter(|s| !s.is_empty()) {
            hdrs.push(("X-Api-Key", k));
        }
        let mut opts = CurlOptions::get(&url);
        opts.headers = &hdrs;
        opts.user_agent = PHONEBOX_UA;
        opts.timeout = REQUEST_TIMEOUT;
        opts.connect_timeout = CONNECT_TIMEOUT;
        opts.max_body_bytes = MAX_BODY_BYTES;
        opts.allow_redirects = None;
        opts.no_proxy = true;
        opts.compressed = true;
        opts.resolve_ip = Some((host.to_string(), port, ip));

        match curl_fetch(&opts) {
            Ok(resp) => return Ok((resp.status, resp.body)),
            Err(e) => {
                last_err = match e {
                    FetchError::Timeout => "timeout",
                    FetchError::Dns(_) => "dns",
                    FetchError::Refused(_) => "refused",
                    FetchError::BlockedIp => "notLocal",
                    FetchError::TooLarge | FetchError::Tls(_) | FetchError::Other(_) => "other",
                };
            }
        }
    }
    Err(last_err)
}

pub(crate) fn local_http_get_json(
    host: &str,
    port: u16,
    api_key: Option<&str>,
    path_and_query: &str,
    not_app_err: &'static str,
) -> Result<Value, &'static str> {
    let (status, body) = local_http_get_raw(host, port, api_key, path_and_query)?;
    match status {
        200..=299 => {
            let val: Value = serde_json::from_slice(&body).map_err(|_| not_app_err)?;
            if !val.is_object() {
                return Err(not_app_err);
            }
            Ok(val)
        }
        401 | 403 => Err("auth"),
        _ => Err("http"),
    }
}

/// Parses `klipper` config section with opt-in strict bool and local-only host filter.
pub fn parse_klipper_config(
    cfg: &Map<String, Value>,
    section: &str,
    default_port: u16,
) -> (bool, Vec<KlipperPrinter>) {
    let Some(obj) = field_ci(cfg, section).and_then(Value::as_object) else {
        return (false, Vec::new());
    };
    let enabled = matches!(field_ci(obj, "enabled"), Some(Value::Bool(true)));
    let mut printers = Vec::new();
    if let Some(arr) = field_ci(obj, "printers").and_then(Value::as_array) {
        for item in arr {
            if printers.len() >= MAX_PRINTERS {
                break;
            }
            let Some(po) = item.as_object() else {
                continue;
            };
            let Some(host) = clean_local_host(field_ci(po, "host").and_then(Value::as_str)) else {
                continue;
            };
            let name = clean_printer_name(field_ci(po, "name").and_then(Value::as_str));
            let port = clean_port(field_ci(po, "port"), default_port);
            let api_key = clean_api_key(field_ci(po, "apiKey").and_then(Value::as_str));
            printers.push(KlipperPrinter {
                name,
                host,
                port,
                api_key,
            });
        }
    }
    let mut names: Vec<String> = printers.iter().map(|p| p.name.clone()).collect();
    dedup_printer_names(&mut names);
    for (p, n) in printers.iter_mut().zip(names) {
        p.name = n;
    }
    (enabled, printers)
}

/// Determines which configured printer names are requested by enabled widgets of `widget_type`.
pub(crate) fn wanted_printer_names(
    cfg: &Map<String, Value>,
    widget_type: &str,
) -> Option<HashSet<String>> {
    let mut any = false;
    let mut all = false;
    let mut names = HashSet::new();
    for w in pb_ai::http_client::enabled_widgets(cfg) {
        if w.wtype != widget_type {
            continue;
        }
        any = true;
        let pname = w.opt_str("printer").unwrap_or("").trim();
        if pname.is_empty() {
            all = true;
        } else {
            names.insert(pname.to_ascii_lowercase());
        }
    }
    if !any {
        None
    } else if all {
        Some(HashSet::new()) // empty set = all configured printers
    } else {
        Some(names)
    }
}

pub(crate) fn printer_wanted(wanted: &Option<HashSet<String>>, printer_name: &str) -> bool {
    match wanted {
        None => false,
        Some(set) if set.is_empty() => true,
        Some(set) => set.contains(&printer_name.to_ascii_lowercase()),
    }
}

/// Resolves a single printer input for `POST /api/klipper/test` or `/api/octoprint/test`.
pub(crate) fn resolve_test_printer(
    sent: &Map<String, Value>,
    stored: &[KlipperPrinter],
    default_port: u16,
) -> Result<KlipperPrinter, &'static str> {
    let raw_host = field_ci(sent, "host").and_then(Value::as_str);
    let Some(host) = clean_local_host(raw_host) else {
        return Err(if is_public_literal(raw_host) {
            "notLocal"
        } else {
            "config"
        });
    };
    let name = clean_printer_name(field_ci(sent, "name").and_then(Value::as_str));
    let port = clean_port(field_ci(sent, "port"), default_port);

    let key_val = field_ci(sent, "apiKey");
    let typed = matches!(key_val, Some(Value::String(_)));
    let api_key = if typed {
        clean_api_key(key_val.and_then(Value::as_str))
    } else {
        let same_dest: Vec<&KlipperPrinter> = stored
            .iter()
            .filter(|p| p.host.eq_ignore_ascii_case(&host) && p.port == port)
            .collect();
        same_dest
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(&name))
            .or_else(|| same_dest.first())
            .and_then(|p| p.api_key.clone())
    };
    Ok(KlipperPrinter {
        name,
        host,
        port,
        api_key,
    })
}

// ---------------------------------------------------------------------------
// Moonraker Object Parsing & Report Construction
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct FileMeta {
    pub estimated_sec: Option<f64>,
    pub layers: Option<i64>,
}

fn tool_number(name: &str) -> Option<usize> {
    if name == "extruder" {
        return Some(0);
    }
    let rest = name.strip_prefix("extruder")?;
    if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
        rest.parse::<usize>().ok()
    } else {
        None
    }
}

fn discover_objects(val: &Value) -> Result<(Vec<String>, Option<String>), &'static str> {
    let arr = val
        .get("result")
        .and_then(|r| r.get("objects"))
        .and_then(Value::as_array)
        .ok_or("notMoonraker")?;
    let mut extruders: Vec<(usize, String)> = Vec::new();
    let mut cavity: Option<String> = None;
    let mut chamber: Option<String> = None;
    for item in arr {
        let Some(s) = item.as_str() else {
            continue;
        };
        if let Some(idx) = tool_number(s) {
            extruders.push((idx, s.to_string()));
        } else if s == "temperature_sensor cavity" {
            if cavity.is_none() {
                cavity = Some(s.to_string());
            }
        } else if chamber.is_none()
            && (s.starts_with("temperature_sensor ") || s.starts_with("heater_generic "))
            && s.to_ascii_lowercase().contains("chamber")
        {
            chamber = Some(s.to_string());
        }
    }
    extruders.sort_by_key(|(idx, _)| *idx);
    extruders.dedup_by_key(|(idx, _)| *idx);
    let ext_names: Vec<String> = extruders.into_iter().take(8).map(|(_, s)| s).collect();
    Ok((ext_names, cavity.or(chamber)))
}

fn build_query_string(extruders: &[String], chamber: Option<&str>) -> String {
    let mut objs: Vec<&str> = vec![
        "webhooks",
        "print_stats",
        "display_status",
        "virtual_sdcard",
        "heater_bed",
        "toolhead",
        "print_task_config",
    ];
    for e in extruders {
        objs.push(e.as_str());
    }
    if let Some(c) = chamber {
        objs.push(c);
    }
    objs.into_iter()
        .map(percent_encode_query)
        .collect::<Vec<_>>()
        .join("&")
}

fn parse_rgba_hex(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim().trim_start_matches('#');
    if s.len() < 6 || !s[..6].bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!("#{}", s[..6].to_ascii_uppercase()))
}

pub fn parse_klipper_report(
    val: &Value,
    extruders: &[String],
    chamber_obj: Option<&str>,
    meta: Option<&FileMeta>,
    seen_ms: i64,
) -> Result<(KlipperJob, Option<String>), &'static str> {
    let st = val
        .get("result")
        .and_then(|r| r.get("status"))
        .and_then(Value::as_object)
        .ok_or("notMoonraker")?;

    let webhooks = st.get("webhooks").and_then(Value::as_object);
    let print_stats = st.get("print_stats").and_then(Value::as_object);
    let display_status = st.get("display_status").and_then(Value::as_object);
    let virtual_sdcard = st.get("virtual_sdcard").and_then(Value::as_object);
    let heater_bed = st.get("heater_bed").and_then(Value::as_object);
    let toolhead = st.get("toolhead").and_then(Value::as_object);
    let task_cfg = st.get("print_task_config").and_then(Value::as_object);

    let wh_state = webhooks
        .and_then(|o| o.get("state"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let ps_state = print_stats
        .and_then(|o| o.get("state"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());

    let status = match wh_state {
        Some(w) if w != "ready" => w.to_string(),
        _ => ps_state.unwrap_or("standby").to_string(),
    };

    // display_status.progress == 0 is valid and preserved
    let raw_progress = display_status
        .and_then(|o| json_f64(o.get("progress")))
        .or_else(|| virtual_sdcard.and_then(|o| json_f64(o.get("progress"))));
    let p = raw_progress.map(|v| v.clamp(0.0, 1.0));
    let percent = p.map(|v| (v * 100.0).floor() as i64);

    let elapsed_raw = print_stats.and_then(|o| json_f64(o.get("print_duration")));
    let elapsed_sec = elapsed_raw.filter(|&e| e >= 0.0).map(|e| e.round() as i64);

    let remaining_sec = if status == "printing" || status == "paused" {
        let slicer = meta
            .and_then(|m| m.estimated_sec)
            .filter(|&est| est > 0.0)
            .and_then(|est| elapsed_raw.map(|el| (est - el).max(0.0)));
        let pace = match (p, elapsed_raw) {
            (Some(pv), Some(el)) if pv > 0.01 && pv < 1.0 && el > 0.0 => Some(el * (1.0 - pv) / pv),
            _ => None,
        };
        let blended = match (slicer, pace, p) {
            (Some(s), Some(pc), Some(pv)) => Some((1.0 - pv) * s + pv * pc),
            (Some(s), _, _) => Some(s),
            (_, Some(pc), _) => Some(pc),
            _ => None,
        };
        blended.map(|l| l.max(0.0).round() as i64)
    } else {
        None
    };
    let remaining_at = remaining_sec.map(|_| seen_ms);

    let info = print_stats
        .and_then(|o| o.get("info"))
        .and_then(Value::as_object);
    let layer = info
        .and_then(|o| json_i64(o.get("current_layer")))
        .filter(|&n| n >= 0);
    let layers = info
        .and_then(|o| json_i64(o.get("total_layer")))
        .filter(|&n| n >= 0)
        .or_else(|| meta.and_then(|m| m.layers).filter(|&n| n >= 0));

    let raw_filename = print_stats
        .and_then(|o| o.get("filename"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let file = clean_gcode_filename(raw_filename.as_deref());

    let message = if matches!(status.as_str(), "error" | "shutdown" | "startup") {
        let raw_msg = print_stats
            .and_then(|o| o.get("message"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                webhooks
                    .and_then(|o| o.get("state_message"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
            });
        clean_text_max(raw_msg, 160)
    } else {
        None
    };

    let bed = heater_bed
        .and_then(|o| json_f64(o.get("temperature")))
        .and_then(round1);
    let bed_target = heater_bed
        .and_then(|o| json_f64(o.get("target")))
        .and_then(round1);
    let chamber = chamber_obj
        .and_then(|c| st.get(c))
        .and_then(Value::as_object)
        .and_then(|o| json_f64(o.get("temperature")))
        .and_then(round1);

    let active_extruder = toolhead
        .and_then(|o| o.get("extruder"))
        .and_then(Value::as_str);
    let fil_exist = task_cfg
        .and_then(|o| o.get("filament_exist"))
        .and_then(Value::as_array);
    let fil_rgba = task_cfg
        .and_then(|o| o.get("filament_color_rgba"))
        .and_then(Value::as_array);
    let fil_type = task_cfg
        .and_then(|o| o.get("filament_type"))
        .and_then(Value::as_array);

    let mut tools = Vec::new();
    for ename in extruders {
        let Some(idx) = tool_number(ename) else {
            continue;
        };
        let Some(eo) = st.get(ename).and_then(Value::as_object) else {
            continue;
        };
        let Some(temp) = json_f64(eo.get("temperature")).and_then(round1) else {
            continue;
        };
        let target = json_f64(eo.get("target")).and_then(round1);
        let loaded = fil_exist.and_then(|a| a.get(idx)).and_then(Value::as_bool) != Some(false);
        let color = if loaded {
            parse_rgba_hex(fil_rgba.and_then(|a| a.get(idx)).and_then(Value::as_str))
        } else {
            None
        };
        let material = if loaded {
            clean_text_max(
                fil_type.and_then(|a| a.get(idx)).and_then(Value::as_str),
                12,
            )
        } else {
            None
        };
        tools.push(KlipperTool {
            index: idx,
            temp,
            target,
            color,
            material,
            active: active_extruder == Some(ename.as_str()),
        });
    }

    Ok((
        KlipperJob {
            status,
            percent,
            remaining_sec,
            remaining_at,
            elapsed_sec,
            layer,
            layers,
            file,
            message,
            bed,
            bed_target,
            chamber,
            tools,
        },
        raw_filename,
    ))
}

// ---------------------------------------------------------------------------
// KlipperMonitor (Background Supervisor & Per-Printer Pollers)
// ---------------------------------------------------------------------------

struct PrinterLink {
    signature: String,
    state: String,
    error_kind: Option<String>,
    updated: Option<i64>,
    job: Option<KlipperJob>,
    cancel_tx: watch::Sender<bool>,
}

pub struct KlipperMonitor {
    cfg: Arc<ConfigStore>,
    links: Arc<Mutex<HashMap<String, PrinterLink>>>,
}

impl KlipperMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            links: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// `GET /api/klipper`.
    pub fn snapshot_json(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let (enabled, printers) = parse_klipper_config(&live, "klipper", KLIPPER_DEFAULT_PORT);
        let guard = self.links.lock().unwrap_or_else(|e| e.into_inner());
        let list: Vec<KlipperPrinterStatus> = printers
            .into_iter()
            .map(|p| {
                if !enabled {
                    return KlipperPrinterStatus {
                        name: p.name,
                        state: "off".to_string(),
                        error_kind: None,
                        updated: None,
                        job: None,
                    };
                }
                let sig = p.signature();
                match guard.get(&p.name) {
                    Some(link) if link.signature == sig => KlipperPrinterStatus {
                        name: p.name,
                        state: link.state.clone(),
                        error_kind: link.error_kind.clone(),
                        updated: link.updated,
                        job: link.job.clone(),
                    },
                    Some(_) => KlipperPrinterStatus {
                        name: p.name,
                        state: "connecting".to_string(),
                        error_kind: None,
                        updated: None,
                        job: None,
                    },
                    None => KlipperPrinterStatus {
                        name: p.name,
                        state: "off".to_string(),
                        error_kind: None,
                        updated: None,
                        job: None,
                    },
                }
            })
            .collect();
        json!({ "enabled": enabled, "printers": list })
    }

    /// `POST /api/klipper/test` (local-only).
    pub async fn test_printer(&self, sent: &Map<String, Value>) -> KlipperTestResult {
        let (live, _) = self.cfg.get_cached();
        let (_, stored) = parse_klipper_config(&live, "klipper", KLIPPER_DEFAULT_PORT);
        let printer = match resolve_test_printer(sent, &stored, KLIPPER_DEFAULT_PORT) {
            Ok(p) => p,
            Err(ek) => {
                return KlipperTestResult {
                    ok: false,
                    error_kind: Some(ek.to_string()),
                    klippy_state: None,
                    version: None,
                };
            }
        };

        tokio::task::spawn_blocking(move || {
            match local_http_get_json(
                &printer.host,
                printer.port,
                printer.api_key.as_deref(),
                "/server/info",
                "notMoonraker",
            ) {
                Ok(val) => {
                    let res = val.get("result").and_then(Value::as_object);
                    let ks = res
                        .and_then(|r| r.get("klippy_state"))
                        .and_then(Value::as_str)
                        .and_then(|s| clean_text_max(Some(s), 32));
                    let ver = res
                        .and_then(|r| r.get("moonraker_version"))
                        .and_then(Value::as_str)
                        .and_then(|s| clean_text_max(Some(s), 64));
                    if ks.is_some() && ver.is_some() {
                        KlipperTestResult {
                            ok: true,
                            error_kind: None,
                            klippy_state: ks,
                            version: ver,
                        }
                    } else {
                        KlipperTestResult {
                            ok: false,
                            error_kind: Some("notMoonraker".to_string()),
                            klippy_state: None,
                            version: None,
                        }
                    }
                }
                Err(ek) => KlipperTestResult {
                    ok: false,
                    error_kind: Some(ek.to_string()),
                    klippy_state: None,
                    version: None,
                },
            }
        })
        .await
        .unwrap_or(KlipperTestResult {
            ok: false,
            error_kind: Some("other".to_string()),
            klippy_state: None,
            version: None,
        })
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if *shutdown.borrow() {
                    break;
                }
                me.reconcile(&shutdown);
                tokio::select! {
                    _ = tokio::time::sleep(CONFIG_CHECK) => {}
                    _ = shutdown.changed() => { break; }
                }
            }
            let mut g = me.links.lock().unwrap_or_else(|e| e.into_inner());
            for (_, link) in g.drain() {
                let _ = link.cancel_tx.send(true);
            }
        });
    }

    fn reconcile(&self, shutdown: &watch::Receiver<bool>) {
        let (live, _) = self.cfg.get_cached();
        let (enabled, printers) = parse_klipper_config(&live, "klipper", KLIPPER_DEFAULT_PORT);
        let wanted = if enabled {
            wanted_printer_names(&live, "klipper")
        } else {
            None
        };

        let mut desired: HashMap<String, KlipperPrinter> = HashMap::new();
        for p in printers {
            if printer_wanted(&wanted, &p.name) {
                desired.insert(p.name.clone(), p);
            }
        }

        let mut g = self.links.lock().unwrap_or_else(|e| e.into_inner());
        let drop_keys: Vec<String> = g
            .iter()
            .filter(|(name, link)| {
                desired
                    .get(*name)
                    .is_none_or(|p| p.signature() != link.signature)
            })
            .map(|(k, _)| k.clone())
            .collect();
        for k in drop_keys {
            if let Some(old) = g.remove(&k) {
                let _ = old.cancel_tx.send(true);
            }
        }

        for (name, printer) in desired {
            if g.contains_key(&name) {
                continue;
            }
            let sig = printer.signature();
            let (cancel_tx, cancel_rx) = watch::channel(false);
            g.insert(
                name.clone(),
                PrinterLink {
                    signature: sig.clone(),
                    state: "connecting".to_string(),
                    error_kind: None,
                    updated: None,
                    job: None,
                    cancel_tx,
                },
            );
            let links = Arc::clone(&self.links);
            let mut global_sd = shutdown.clone();
            tokio::spawn(async move {
                run_klipper_worker(printer, sig, links, cancel_rx, &mut global_sd).await;
            });
        }
    }
}

async fn run_klipper_worker(
    printer: KlipperPrinter,
    sig: String,
    links: Arc<Mutex<HashMap<String, PrinterLink>>>,
    mut cancel_rx: watch::Receiver<bool>,
    global_sd: &mut watch::Receiver<bool>,
) {
    let mut backoff = FIRST_RETRY;
    let mut extruders: Option<Vec<String>> = None;
    let mut chamber: Option<String> = None;
    let mut query_str: Option<String> = None;
    let mut last_file: Option<String> = None;
    let mut file_meta: Option<FileMeta> = None;
    let mut meta_final = false;
    let mut meta_retry_at: Option<Instant> = None;
    let mut meta_retry_wait = METADATA_RETRY;

    loop {
        if *cancel_rx.borrow() || *global_sd.borrow() {
            break;
        }
        let host = printer.host.clone();
        let port = printer.port;
        let key = printer.api_key.clone();
        let need_discover = query_str.is_none();
        let cur_ext = extruders.clone().unwrap_or_default();
        let cur_chamber = chamber.clone();
        let cur_query = query_str.clone();
        let cur_last_file = last_file.clone();
        let cur_meta = file_meta.clone();
        let should_try_meta = !meta_final && meta_retry_at.is_none_or(|t| Instant::now() >= t);

        let poll_res = tokio::task::spawn_blocking(move || {
            let (exts, ch, q) = if need_discover {
                let list_val = local_http_get_json(
                    &host,
                    port,
                    key.as_deref(),
                    "/printer/objects/list",
                    "notMoonraker",
                )?;
                let (e, c) = discover_objects(&list_val)?;
                let qs = build_query_string(&e, c.as_deref());
                (e, c, qs)
            } else {
                (cur_ext, cur_chamber, cur_query.unwrap_or_default())
            };

            let status_val = local_http_get_json(
                &host,
                port,
                key.as_deref(),
                &format!("/printer/objects/query?{q}"),
                "notMoonraker",
            )?;
            let seen = now_epoch_ms();
            let (_, fname_opt) =
                parse_klipper_report(&status_val, &exts, ch.as_deref(), None, seen)?;

            // Metadata fetch when filename changed or retry elapsed
            let (new_meta, meta_outcome) = match fname_opt.as_deref() {
                None => (None, 0u8), // 0 = no file
                Some(fname) if cur_last_file.as_deref() != Some(fname) || should_try_meta => {
                    let mpath = format!(
                        "/server/files/metadata?filename={}",
                        percent_encode_query(fname)
                    );
                    match local_http_get_raw(&host, port, key.as_deref(), &mpath) {
                        Ok((200..=299, bytes)) => {
                            match serde_json::from_slice::<Value>(&bytes) {
                                Ok(mv) => {
                                    let r = mv.get("result").and_then(Value::as_object);
                                    let est = r.and_then(|o| json_f64(o.get("estimated_time")));
                                    let lay = r.and_then(|o| json_i64(o.get("layer_count")));
                                    (
                                        Some(FileMeta {
                                            estimated_sec: est,
                                            layers: lay,
                                        }),
                                        1u8, // 1 = ok/final
                                    )
                                }
                                Err(_) => (None, 1u8), // JSON error is final
                            }
                        }
                        Ok((404, _)) => (None, 1u8), // 404 is final
                        _ => (cur_meta, 2u8),        // 2 = transient retry
                    }
                }
                _ => (cur_meta, 3u8), // 3 = keep cached
            };

            let (job, _) =
                parse_klipper_report(&status_val, &exts, ch.as_deref(), new_meta.as_ref(), seen)?;
            Ok::<_, &'static str>((exts, ch, q, fname_opt, new_meta, meta_outcome, job, seen))
        })
        .await;

        let sleep_dur = match poll_res {
            Ok(Ok((exts, ch, q, fname_opt, new_meta, meta_outcome, job, seen))) => {
                backoff = FIRST_RETRY;
                extruders = Some(exts);
                chamber = ch;
                query_str = Some(q);
                if last_file != fname_opt {
                    last_file = fname_opt;
                    meta_retry_wait = METADATA_RETRY;
                }
                file_meta = new_meta;
                match meta_outcome {
                    0 | 1 => {
                        meta_final = true;
                        meta_retry_at = None;
                    }
                    2 => {
                        meta_final = false;
                        meta_retry_at = Some(Instant::now() + meta_retry_wait);
                        meta_retry_wait = (meta_retry_wait * 2).min(METADATA_RETRY_MAX);
                    }
                    _ => {}
                }
                let mut g = links.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(link) = g.get_mut(&printer.name)
                    && link.signature == sig
                {
                    link.state = "connected".to_string();
                    link.error_kind = None;
                    link.updated = Some(seen);
                    link.job = Some(job);
                }
                POLL_EVERY
            }
            Ok(Err(ek)) => {
                extruders = None;
                chamber = None;
                query_str = None;
                last_file = None;
                file_meta = None;
                meta_final = false;
                meta_retry_at = None;
                meta_retry_wait = METADATA_RETRY;
                {
                    let mut g = links.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(link) = g.get_mut(&printer.name)
                        && link.signature == sig
                    {
                        link.state = "error".to_string();
                        link.error_kind = Some(ek.to_string());
                        link.job = None;
                    }
                }
                let wait = backoff;
                backoff = (backoff * 2).min(MAX_RETRY);
                wait
            }
            Err(_) => {
                let wait = backoff;
                backoff = (backoff * 2).min(MAX_RETRY);
                wait
            }
        };

        tokio::select! {
            _ = tokio::time::sleep(sleep_dur) => {}
            _ = cancel_rx.changed() => { break; }
            _ = global_sd.changed() => { break; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedups_names_and_parses_klipper_report_with_blended_eta() {
        let mut names = vec!["Desk".to_string(), "Desk".to_string(), "Desk 2".to_string()];
        dedup_printer_names(&mut names);
        assert_eq!(names, vec!["Desk", "Desk 3", "Desk 2"]);

        assert_eq!(
            clean_gcode_filename(Some("dir/sub/Benchy.GCODE")).as_deref(),
            Some("Benchy")
        );
        assert!(is_public_literal(Some("8.8.8.8")));
        assert!(!is_public_literal(Some("192.168.1.40")));

        let status = json!({
            "result": {
                "status": {
                    "webhooks": { "state": "ready" },
                    "print_stats": {
                        "state": "printing",
                        "filename": "folder/Benchy.gcode",
                        "print_duration": 1000.0,
                        "info": { "current_layer": 18, "total_layer": 200 }
                    },
                    "display_status": { "progress": 0.25 },
                    "heater_bed": { "temperature": 60.04, "target": 60.0 },
                    "toolhead": { "extruder": "extruder" },
                    "extruder": { "temperature": 219.96, "target": 220.0 },
                    "temperature_sensor cavity": { "temperature": 34.2 },
                    "print_task_config": {
                        "filament_exist": [true],
                        "filament_color_rgba": ["39ff14ff"],
                        "filament_type": ["PLA"]
                    }
                }
            }
        });
        let meta = FileMeta {
            estimated_sec: Some(3000.0),
            layers: Some(200),
        };
        let (job, fname) = parse_klipper_report(
            &status,
            &["extruder".to_string()],
            Some("temperature_sensor cavity"),
            Some(&meta),
            1_700_000_000_000,
        )
        .unwrap();
        assert_eq!(fname.as_deref(), Some("folder/Benchy.gcode"));
        assert_eq!(job.status, "printing");
        assert_eq!(job.percent, Some(25));
        assert_eq!(job.file.as_deref(), Some("Benchy"));
        // slicer = 3000 - 1000 = 2000; pace = 1000 * 0.75 / 0.25 = 3000; blend = 0.75*2000 + 0.25*3000 = 2250
        assert_eq!(job.remaining_sec, Some(2250));
        assert_eq!(job.chamber, Some(34.2));
        assert_eq!(job.tools.len(), 1);
        assert_eq!(job.tools[0].color.as_deref(), Some("#39FF14"));
        assert_eq!(job.tools[0].material.as_deref(), Some("PLA"));
        assert!(job.tools[0].active);
    }
}
