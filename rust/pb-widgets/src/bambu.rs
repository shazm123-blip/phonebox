//! Bambu Lab local MQTTS monitor (port 8883, pinned SHA-256 cert, TOFU test)
//! and dual-transport local camera proxy (port 6000 TLS binary JPEG vs port 322 RTSPS via ffmpeg).
//! Exact port of `BambuConfig.cs`, `BambuMonitor.cs`, and `BambuCamera.cs`.

type PrinterTls = (TlsConnector, Arc<Mutex<Option<String>>>);

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pb_config::ConfigStore;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use serde::Serialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Mutex as AsyncMutex, watch};
use tokio_rustls::TlsConnector;

use crate::klipper::{
    MAX_PRINTERS, clean_printer_name, clean_text_max, field_ci, host_authority, now_epoch_ms,
    percent_encode_query, printer_wanted, round1, wanted_printer_names,
};
use crate::mail::clean_host;
use crate::net::is_public_address;

const BAMBU_MQTT_PORT: u16 = 8883;
const BAMBU_JPEG_PORT: u16 = 6000;
const BAMBU_RTSPS_PORT: u16 = 322;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DISCONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const SUPERVISOR_TICK: Duration = Duration::from_secs(2);
const FIRST_RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(60);
const STABLE_AFTER: Duration = Duration::from_secs(60);
const MAX_REPORT_BYTES: usize = 1 << 20;

const CAM_MAX_RUNNING: usize = 2;
const CAM_MAX_JPEG: usize = 4 * 1024 * 1024;
const CAM_KEEP_MS: i64 = 30_000;
const CAM_FIRST_FRAME_MS: i64 = 15_000;
const CAM_STALL_MS: i64 = 20_000;
const CAM_FRESH_MS: i64 = 10_000;
const CAM_MAX_BACKOFF_MS: i64 = 60_000;
const BAMBU_JPEG_REFUSED_MAGIC: u32 = 0x0003_013f;

// ---------------------------------------------------------------------------
// Shared JPEG Splitter & ffmpeg Discovery (reused by camera.rs)
// ---------------------------------------------------------------------------

pub struct JpegSplitter {
    buf: Vec<u8>,
    max_frame: usize,
}

impl JpegSplitter {
    pub fn new(max_frame: usize) -> Self {
        Self {
            buf: Vec::with_capacity(64 * 1024),
            max_frame,
        }
    }

    pub fn push(&mut self, chunk: &[u8], mut on_frame: impl FnMut(Vec<u8>)) {
        if self.buf.len() + chunk.len() > self.max_frame * 2 {
            self.buf.clear();
        }
        self.buf.extend_from_slice(chunk);
        loop {
            let Some(soi) = self.buf.windows(2).position(|w| w == [0xFF, 0xD8]) else {
                if self.buf.len() > 1 {
                    let last = *self.buf.last().unwrap();
                    self.buf.clear();
                    if last == 0xFF {
                        self.buf.push(0xFF);
                    }
                }
                break;
            };
            if soi > 0 {
                self.buf.drain(..soi);
            }
            if self.buf.len() < 4 {
                break;
            }
            let Some(rel_eoi) = self.buf[2..].windows(2).position(|w| w == [0xFF, 0xD9]) else {
                if self.buf.len() > self.max_frame {
                    self.buf.clear();
                }
                break;
            };
            let end = 2 + rel_eoi + 2;
            let frame: Vec<u8> = self.buf.drain(..end).collect();
            if frame.len() <= self.max_frame {
                on_frame(frame);
            }
        }
    }
}

pub fn find_ffmpeg(custom_path: Option<&str>) -> Option<PathBuf> {
    if let Some(raw) = custom_path
        .map(str::trim)
        .map(|s| s.trim_matches('"').trim_matches('\''))
        .filter(|s| !s.is_empty())
    {
        let p = PathBuf::from(raw);
        return p.is_file().then_some(p);
    }
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let cand = dir.join("ffmpeg");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
        let cand = PathBuf::from(dir).join("ffmpeg");
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Bambu Config, Validation, DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BambuJob {
    pub status: Option<String>,
    pub percent: Option<i64>,
    pub remaining_min: Option<f64>,
    pub remaining_at: Option<i64>,
    pub layer: Option<i64>,
    pub layers: Option<i64>,
    pub file: Option<String>,
    pub nozzle: Option<f64>,
    pub nozzle_target: Option<f64>,
    pub bed: Option<f64>,
    pub bed_target: Option<f64>,
    pub chamber: Option<f64>,
    pub error_code: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BambuPrinterStatus {
    pub name: String,
    pub state: String, // "off" | "connecting" | "connected" | "error"
    pub error_kind: Option<String>,
    pub updated: Option<i64>,
    pub job: Option<BambuJob>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BambuTestResult {
    pub ok: bool,
    pub error_kind: Option<String>,
    pub fingerprint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BambuPrinter {
    pub name: String,
    pub host: String,
    pub serial: String,
    pub access_code: Option<String>,
    pub fingerprint: Option<String>,
}

impl BambuPrinter {
    pub fn signature(&self) -> String {
        format!(
            "{}|{}|{}|{}",
            self.host,
            self.serial,
            self.access_code.as_deref().unwrap_or(""),
            self.fingerprint.as_deref().unwrap_or("")
        )
    }
}

pub fn clean_serial(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim().to_ascii_uppercase();
    if (4..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Some(s)
    } else {
        None
    }
}

pub fn clean_fingerprint(raw: Option<&str>) -> Option<String> {
    let hex: String = raw?
        .chars()
        .filter(|&c| c != ':' && c != ' ' && c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex)
    } else {
        None
    }
}

fn clean_access_code(raw: Option<&str>) -> Option<String> {
    let t = raw?.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.chars().take(64).collect())
    }
}

pub fn parse_bambu_config(cfg: &Map<String, Value>) -> (bool, Vec<BambuPrinter>) {
    let Some(obj) = field_ci(cfg, "bambu").and_then(Value::as_object) else {
        return (false, Vec::new());
    };
    let enabled = field_ci(obj, "enabled").and_then(Value::as_bool) == Some(true);
    let mut printers = Vec::new();
    let mut seen_serials = HashSet::new();
    let mut used_names = HashSet::new();

    if let Some(arr) = field_ci(obj, "printers").and_then(Value::as_array) {
        for item in arr {
            if printers.len() >= MAX_PRINTERS {
                break;
            }
            let Some(po) = item.as_object() else {
                continue;
            };
            let Some(host) = clean_host(field_ci(po, "host").and_then(Value::as_str)) else {
                continue;
            };
            if let Ok(ip) = host.parse::<IpAddr>()
                && is_public_address(ip)
            {
                continue;
            }
            let Some(serial) = clean_serial(field_ci(po, "serial").and_then(Value::as_str)) else {
                continue;
            };
            if !seen_serials.insert(serial.clone()) {
                continue;
            }
            let base_name = clean_printer_name(field_ci(po, "name").and_then(Value::as_str));
            let mut final_name = base_name.clone();
            if !used_names.insert(final_name.to_ascii_lowercase()) {
                let mut i = 2usize;
                loop {
                    let cand = format!("{base_name} {i}");
                    if used_names.insert(cand.to_ascii_lowercase()) {
                        final_name = cand;
                        break;
                    }
                    i += 1;
                }
            }
            let access_code = clean_access_code(field_ci(po, "accessCode").and_then(Value::as_str));
            let fingerprint =
                clean_fingerprint(field_ci(po, "fingerprint").and_then(Value::as_str));
            printers.push(BambuPrinter {
                name: final_name,
                host,
                serial,
                access_code,
                fingerprint,
            });
        }
    }
    (enabled, printers)
}

pub fn resolve_bambu_local_sync(host: &str, port: u16) -> Result<IpAddr, &'static str> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return if is_public_address(ip) {
            Err("notLocal")
        } else {
            Ok(ip)
        };
    }
    let addrs: Vec<SocketAddr> = (host, port).to_socket_addrs().map_err(|_| "dns")?.collect();
    if addrs.is_empty() {
        return Err("dns");
    }
    if addrs.iter().any(|a| is_public_address(a.ip())) {
        return Err("notLocal");
    }
    Ok(addrs[0].ip())
}

// ---------------------------------------------------------------------------
// TLS Certificate Pinning & Minimal Async MQTTS 3.1.1 Client
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct BambuPinVerifier {
    expected: Option<[u8; 32]>,
    seen: Arc<Mutex<Option<String>>>,
}

impl ServerCertVerifier for BambuPinVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let digest = Sha256::digest(end_entity.as_ref());
        let hex_fp = hex::encode(digest);
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(hex_fp);
        if let Some(pin) = self.expected
            && !bool::from(digest.as_slice().ct_eq(&pin))
        {
            return Err(rustls::Error::General("bambu-pin-mismatch".to_string()));
        }
        Ok(ServerCertVerified::assertion())
    }

    #[allow(deprecated)]
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }

    #[allow(deprecated)]
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![
            SignatureScheme::RSA_PKCS1_SHA256,
            SignatureScheme::RSA_PKCS1_SHA384,
            SignatureScheme::RSA_PKCS1_SHA512,
            SignatureScheme::ECDSA_NISTP256_SHA256,
            SignatureScheme::ECDSA_NISTP384_SHA384,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::RSA_PSS_SHA384,
            SignatureScheme::RSA_PSS_SHA512,
            SignatureScheme::ED25519,
        ]
    }
}

#[allow(deprecated)]
fn bambu_tls_connector(pin_hex: Option<&str>) -> Result<PrinterTls, &'static str> {
    let expected = match pin_hex {
        Some(h) => {
            let b = hex::decode(h).map_err(|_| "config")?;
            let arr: [u8; 32] = b.try_into().map_err(|_| "config")?;
            Some(arr)
        }
        None => None,
    };
    let seen = Arc::new(Mutex::new(None));
    let verifier = Arc::new(BambuPinVerifier {
        expected,
        seen: Arc::clone(&seen),
    });
    let cfg =
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|_| "tls")?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();
    Ok((TlsConnector::from(Arc::new(cfg)), seen))
}

fn server_name_for(s: &str) -> ServerName<'static> {
    ServerName::try_from(s.to_string())
        .unwrap_or_else(|_| ServerName::try_from("bambu.local".to_string()).unwrap())
}

fn encode_rem_len(mut len: usize, out: &mut Vec<u8>) {
    loop {
        let mut b = (len % 128) as u8;
        len /= 128;
        if len > 0 {
            b |= 0x80;
        }
        out.push(b);
        if len == 0 {
            break;
        }
    }
}

fn put_str(s: &str, out: &mut Vec<u8>) {
    let b = s.as_bytes();
    out.extend_from_slice(&(b.len() as u16).to_be_bytes());
    out.extend_from_slice(b);
}

fn build_connect_pkt(client_id: &str, username: &str, password: &str, keepalive: u16) -> Vec<u8> {
    let mut var = Vec::new();
    put_str("MQTT", &mut var);
    var.push(4); // MQTT 3.1.1
    var.push(0xC2); // clean_session | username | password
    var.extend_from_slice(&keepalive.to_be_bytes());
    put_str(client_id, &mut var);
    put_str(username, &mut var);
    put_str(password, &mut var);
    let mut pkt = Vec::with_capacity(5 + var.len());
    pkt.push(0x10);
    encode_rem_len(var.len(), &mut pkt);
    pkt.extend_from_slice(&var);
    pkt
}

fn build_subscribe_pkt(packet_id: u16, topic: &str) -> Vec<u8> {
    let mut var = Vec::new();
    var.extend_from_slice(&packet_id.to_be_bytes());
    put_str(topic, &mut var);
    var.push(0); // QoS 0
    let mut pkt = Vec::with_capacity(5 + var.len());
    pkt.push(0x82);
    encode_rem_len(var.len(), &mut pkt);
    pkt.extend_from_slice(&var);
    pkt
}

fn build_publish_qos0(topic: &str, payload: &[u8]) -> Vec<u8> {
    let mut var = Vec::new();
    put_str(topic, &mut var);
    var.extend_from_slice(payload);
    let mut pkt = Vec::with_capacity(5 + var.len());
    pkt.push(0x30);
    encode_rem_len(var.len(), &mut pkt);
    pkt.extend_from_slice(&var);
    pkt
}

fn try_parse_mqtt_packet(buf: &mut Vec<u8>) -> std::io::Result<Option<(u8, Vec<u8>)>> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let header = buf[0];
    let mut mult = 1usize;
    let mut rem_len = 0usize;
    let mut idx = 1usize;
    loop {
        if idx >= buf.len() {
            return Ok(None);
        }
        let b = buf[idx];
        idx += 1;
        rem_len += ((b & 0x7F) as usize) * mult;
        if rem_len > MAX_REPORT_BYTES + 4096 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "mqtt packet too large",
            ));
        }
        if (b & 0x80) == 0 {
            break;
        }
        if idx >= 5 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid mqtt remaining length",
            ));
        }
        mult *= 128;
    }
    if buf.len() < idx + rem_len {
        return Ok(None);
    }
    let body = buf[idx..idx + rem_len].to_vec();
    buf.drain(..idx + rem_len);
    Ok(Some((header, body)))
}

/// Cancel-safe MQTT packet reader backed by a persistent caller buffer.
async fn read_mqtt_packet_buf<R: tokio::io::AsyncRead + Unpin>(
    r: &mut R,
    rx_buf: &mut Vec<u8>,
) -> std::io::Result<(u8, Vec<u8>)> {
    loop {
        if let Some(pkt) = try_parse_mqtt_packet(rx_buf)? {
            return Ok(pkt);
        }
        let mut tmp = [0u8; 4096];
        let n = r.read(&mut tmp).await?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "mqtt eof",
            ));
        }
        rx_buf.extend_from_slice(&tmp[..n]);
    }
}

async fn read_mqtt_packet<R: tokio::io::AsyncRead + Unpin>(
    r: &mut R,
) -> std::io::Result<(u8, Vec<u8>)> {
    let mut buf = Vec::new();
    read_mqtt_packet_buf(r, &mut buf).await
}

fn local_hostname() -> String {
    let mut buf = [0u8; 256];
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
    if rc == 0 {
        let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        let s = String::from_utf8_lossy(&buf[..len]).trim().to_string();
        if !s.is_empty() {
            return s;
        }
    }
    "phonebox".to_string()
}

fn bambu_client_id(serial: &str, is_test: bool) -> String {
    let host = local_hostname();
    let digest = Sha256::digest(format!("{host}/{serial}").as_bytes());
    let short = &hex::encode(digest)[..12];
    if is_test {
        format!("phonebox-{short}-test")
    } else {
        format!("phonebox-{short}")
    }
}

// ---------------------------------------------------------------------------
// Bambu Report Delta Merging
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct BambuReport {
    pub any: bool,
    pub status: Option<String>,
    pub percent: Option<i64>,
    pub remaining_min: Option<f64>,
    pub remaining_at: Option<i64>,
    pub layer: Option<i64>,
    pub layers: Option<i64>,
    pub file: Option<String>,
    pub nozzle: Option<f64>,
    pub nozzle_target: Option<f64>,
    pub bed: Option<f64>,
    pub bed_target: Option<f64>,
    pub chamber: Option<f64>,
    pub error_code: Option<i64>,
    pub rtsp_url: Option<String>,
}

fn has_chamber_sensor(serial: &str) -> bool {
    serial.starts_with("00M") || serial.starts_with("03W")
}

fn parse_bambu_num(v: Option<&Value>) -> Option<f64> {
    let val = v?;
    let d = val
        .as_f64()
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<f64>().ok()))?;
    if d.is_finite() && d.abs() < 1e12 {
        Some(d)
    } else {
        None
    }
}

fn parse_bambu_i64(v: Option<&Value>) -> Option<i64> {
    let val = v?;
    val.as_i64().or_else(|| {
        val.as_str()
            .and_then(|s| s.trim().parse::<i64>().ok())
            .or_else(|| {
                val.as_f64()
                    .filter(|d| d.is_finite())
                    .map(|d| d.round() as i64)
            })
    })
}

fn unpack_h2_temp(packed: i64) -> (f64, f64) {
    let cur = (packed & 0xFFFF) as f64;
    let tgt = ((packed >> 16) & 0xFFFF) as f64;
    (cur, tgt)
}

impl BambuReport {
    pub fn merge(&mut self, root: &Value, serial: &str, now_ms: i64) -> bool {
        let Some(p) = root.get("print").and_then(Value::as_object) else {
            return false;
        };
        self.any = true;

        if let Some(gs) = p
            .get("gcode_state")
            .and_then(Value::as_str)
            .and_then(|s| clean_text_max(Some(s), 16))
        {
            let next = gs.to_ascii_uppercase();
            if self.status.as_deref() != Some(next.as_str()) {
                if let (Some(rem), Some(at)) = (self.remaining_min, self.remaining_at) {
                    if self.status.as_deref() == Some("RUNNING") && now_ms > at {
                        let elapsed_min = ((now_ms - at) as f64) / 60_000.0;
                        self.remaining_min = Some((rem - elapsed_min).max(0.0));
                    }
                    self.remaining_at = Some(now_ms);
                }
                self.status = Some(next);
            }
        }
        if let Some(sub) = p.get("subtask_name").and_then(Value::as_str) {
            self.file = clean_text_max(Some(sub), 120);
        }
        if let Some(pct) = parse_bambu_i64(p.get("mc_percent")) {
            self.percent = Some(pct.clamp(0, 100));
        }
        if let Some(rem) = parse_bambu_i64(p.get("mc_remaining_time")).filter(|&r| r >= 0) {
            self.remaining_min = Some(rem as f64);
            self.remaining_at = Some(now_ms);
        }
        if let Some(l) = parse_bambu_i64(p.get("layer_num")).filter(|&n| n >= 0) {
            self.layer = Some(l);
        }
        if let Some(tl) = parse_bambu_i64(p.get("total_layer_num")).filter(|&n| n >= 0) {
            self.layers = Some(tl);
        }
        if let Some(ec) = parse_bambu_i64(p.get("print_error")) {
            self.error_code = if ec == 0 { None } else { Some(ec) };
        }
        if let Some(v) = parse_bambu_num(p.get("nozzle_temper")).and_then(round1) {
            self.nozzle = Some(v);
        }
        if let Some(v) = parse_bambu_num(p.get("nozzle_target_temper")).and_then(round1) {
            self.nozzle_target = Some(v);
        }
        if let Some(v) = parse_bambu_num(p.get("bed_temper")).and_then(round1) {
            self.bed = Some(v);
        }
        if let Some(v) = parse_bambu_num(p.get("bed_target_temper")).and_then(round1) {
            self.bed_target = Some(v);
        }
        if has_chamber_sensor(serial)
            && let Some(v) = parse_bambu_num(p.get("chamber_temper")).and_then(round1)
        {
            self.chamber = Some(v);
        }

        // H2 / X2D packed `device` temps
        if let Some(dev) = p.get("device").and_then(Value::as_object) {
            if let Some(ext) = dev.get("extruder").and_then(Value::as_object)
                && let Some(info_arr) = ext.get("info").and_then(Value::as_array)
            {
                let active_id = parse_bambu_i64(ext.get("state")).map(|s| (s >> 4) & 0xF);
                let chosen = active_id
                    .and_then(|aid| {
                        info_arr
                            .iter()
                            .find(|it| parse_bambu_i64(it.get("id")) == Some(aid))
                    })
                    .or_else(|| info_arr.first());
                if let Some(packed) = chosen.and_then(|it| parse_bambu_i64(it.get("temp"))) {
                    let (cur, tgt) = unpack_h2_temp(packed);
                    self.nozzle = round1(cur);
                    self.nozzle_target = round1(tgt);
                }
            }
            if let Some(packed) = dev
                .get("bed")
                .and_then(|b| b.get("info"))
                .and_then(|i| parse_bambu_i64(i.get("temp")))
            {
                let (cur, tgt) = unpack_h2_temp(packed);
                self.bed = round1(cur);
                self.bed_target = round1(tgt);
            }
            if let Some(packed) = dev
                .get("ctc")
                .and_then(|b| b.get("info"))
                .and_then(|i| parse_bambu_i64(i.get("temp")))
            {
                let (cur, _) = unpack_h2_temp(packed);
                self.chamber = round1(cur);
            }
        }

        if let Some(url) = p
            .get("ipcam")
            .and_then(|i| i.get("rtsp_url"))
            .and_then(Value::as_str)
            .and_then(|s| clean_text_max(Some(s), 200))
        {
            self.rtsp_url = Some(url);
        }
        true
    }

    pub fn to_job(&self) -> Option<BambuJob> {
        if !self.any {
            return None;
        }
        Some(BambuJob {
            status: self.status.clone(),
            percent: self.percent,
            remaining_min: self.remaining_min.map(|m| (m * 100.0).round() / 100.0),
            remaining_at: self.remaining_at,
            layer: self.layer,
            layers: self.layers,
            file: self.file.clone(),
            nozzle: self.nozzle,
            nozzle_target: self.nozzle_target,
            bed: self.bed,
            bed_target: self.bed_target,
            chamber: self.chamber,
            error_code: self.error_code,
        })
    }
}

// ---------------------------------------------------------------------------
// BambuMonitor
// ---------------------------------------------------------------------------

struct BambuLink {
    signature: String,
    state: String,
    error_kind: Option<String>,
    updated: Option<i64>,
    report: BambuReport,
    cancel_tx: watch::Sender<bool>,
}

pub struct BambuMonitor {
    cfg: Arc<ConfigStore>,
    links: Arc<Mutex<HashMap<String, BambuLink>>>,
    test_gate: AsyncMutex<()>,
}

impl BambuMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            links: Arc::new(Mutex::new(HashMap::new())),
            test_gate: AsyncMutex::new(()),
        }
    }

    /// `GET /api/bambu`.
    pub fn snapshot_json(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let (enabled, printers) = parse_bambu_config(&live);
        let guard = self.links.lock().unwrap_or_else(|e| e.into_inner());
        let list: Vec<BambuPrinterStatus> = printers
            .into_iter()
            .map(|p| {
                if !enabled {
                    return BambuPrinterStatus {
                        name: p.name,
                        state: "off".to_string(),
                        error_kind: None,
                        updated: None,
                        job: None,
                    };
                }
                let sig = p.signature();
                match guard.get(&p.name) {
                    Some(link) if link.signature == sig => BambuPrinterStatus {
                        name: p.name,
                        state: link.state.clone(),
                        error_kind: link.error_kind.clone(),
                        updated: link.updated,
                        job: link.report.to_job(),
                    },
                    Some(_) => BambuPrinterStatus {
                        name: p.name,
                        state: "connecting".to_string(),
                        error_kind: None,
                        updated: None,
                        job: None,
                    },
                    None => BambuPrinterStatus {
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

    pub fn camera_stream_hint(&self, printer_name: &str) -> Option<String> {
        let g = self.links.lock().unwrap_or_else(|e| e.into_inner());
        let link = g
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(printer_name))
            .map(|(_, v)| v)?;
        if link.state == "connected" {
            link.report.rtsp_url.clone()
        } else {
            None
        }
    }

    /// `POST /api/bambu/test` (local-only, serialized via `test_gate`, TOFU two-step pin).
    pub async fn test_printer(&self, sent: &Map<String, Value>) -> BambuTestResult {
        let _guard = self.test_gate.lock().await;
        let (live, _) = self.cfg.get_cached();
        let (_, stored) = parse_bambu_config(&live);

        let raw_host = field_ci(sent, "host").and_then(Value::as_str);
        let Some(host) = clean_host(raw_host) else {
            return BambuTestResult {
                ok: false,
                error_kind: Some("config".to_string()),
                fingerprint: None,
            };
        };
        if let Ok(ip) = host.parse::<IpAddr>()
            && is_public_address(ip)
        {
            return BambuTestResult {
                ok: false,
                error_kind: Some("notLocal".to_string()),
                fingerprint: None,
            };
        }
        let Some(serial) = clean_serial(field_ci(sent, "serial").and_then(Value::as_str)) else {
            return BambuTestResult {
                ok: false,
                error_kind: Some("config".to_string()),
                fingerprint: None,
            };
        };

        let typed_code = matches!(field_ci(sent, "accessCode"), Some(Value::String(_)));
        let mut access_code = if typed_code {
            clean_access_code(field_ci(sent, "accessCode").and_then(Value::as_str))
        } else {
            None
        };
        let mut fingerprint =
            clean_fingerprint(field_ci(sent, "fingerprint").and_then(Value::as_str));

        // Cross-cert pin rule: omitted accessCode only reuses stored code when stored printer ALSO has a pin!
        if !typed_code
            && let Some(sp) = stored
                .iter()
                .find(|p| p.serial == serial && p.host.eq_ignore_ascii_case(&host))
            && let (Some(sc), Some(sf)) = (sp.access_code.as_ref(), sp.fingerprint.as_ref())
        {
            access_code = Some(sc.clone());
            if fingerprint.is_none() {
                fingerprint = Some(sf.clone());
            }
        }

        let h_clone = host.clone();
        let ip = match tokio::task::spawn_blocking(move || {
            resolve_bambu_local_sync(&h_clone, BAMBU_MQTT_PORT)
        })
        .await
        {
            Ok(Ok(ip)) => ip,
            Ok(Err(ek)) => {
                return BambuTestResult {
                    ok: false,
                    error_kind: Some(ek.to_string()),
                    fingerprint: None,
                };
            }
            Err(_) => {
                return BambuTestResult {
                    ok: false,
                    error_kind: Some("other".to_string()),
                    fingerprint: None,
                };
            }
        };

        // Step 1: Unpinned -> raw TLS handshake ONLY (no MQTT login, no accessCode sent!)
        let Some(pin) = fingerprint else {
            let Ok((connector, seen_arc)) = bambu_tls_connector(None) else {
                return BambuTestResult {
                    ok: false,
                    error_kind: Some("config".to_string()),
                    fingerprint: None,
                };
            };
            let res = tokio::time::timeout(CONNECT_TIMEOUT, async {
                let tcp = TcpStream::connect(SocketAddr::new(ip, BAMBU_MQTT_PORT))
                    .await
                    .map_err(classify_io_err)?;
                let _tls = connector
                    .connect(server_name_for(&serial), tcp)
                    .await
                    .map_err(|_| "tls")?;
                Ok::<(), &'static str>(())
            })
            .await;
            let seen = seen_arc.lock().unwrap_or_else(|e| e.into_inner()).clone();
            return match res {
                Ok(Ok(())) if seen.is_some() => BambuTestResult {
                    ok: false,
                    error_kind: Some("unpinned".to_string()),
                    fingerprint: seen,
                },
                Ok(Err(ek)) => BambuTestResult {
                    ok: false,
                    error_kind: Some(ek.to_string()),
                    fingerprint: None,
                },
                Err(_) => BambuTestResult {
                    ok: false,
                    error_kind: Some("timeout".to_string()),
                    fingerprint: None,
                },
                _ => BambuTestResult {
                    ok: false,
                    error_kind: Some("tls".to_string()),
                    fingerprint: None,
                },
            };
        };

        // Step 2: Pinned -> require accessCode, open pinned MQTTS, verify CONNACK, disconnect cleanly
        let Some(code) = access_code else {
            return BambuTestResult {
                ok: false,
                error_kind: Some("auth".to_string()),
                fingerprint: None,
            };
        };
        let Ok((connector, seen_arc)) = bambu_tls_connector(Some(&pin)) else {
            return BambuTestResult {
                ok: false,
                error_kind: Some("config".to_string()),
                fingerprint: None,
            };
        };

        let res = tokio::time::timeout(CONNECT_TIMEOUT, async {
            let tcp = TcpStream::connect(SocketAddr::new(ip, BAMBU_MQTT_PORT))
                .await
                .map_err(classify_io_err)?;
            let mut tls = connector
                .connect(server_name_for(&serial), tcp)
                .await
                .map_err(|_| "tls")?;
            let cid = bambu_client_id(&serial, true);
            let pkt = build_connect_pkt(&cid, "bblp", &code, 30);
            tls.write_all(&pkt).await.map_err(|_| "protocol")?;
            tls.flush().await.map_err(|_| "protocol")?;
            let (hdr, body) = read_mqtt_packet(&mut tls).await.map_err(|_| "protocol")?;
            if (hdr & 0xF0) != 0x20 || body.len() < 2 {
                return Err("protocol");
            }
            match body[1] {
                0 => {
                    let _ = tokio::time::timeout(DISCONNECT_TIMEOUT, tls.write_all(&[0xE0, 0x00]))
                        .await;
                    Ok(())
                }
                4 | 5 => Err("auth"),
                _ => Err("protocol"),
            }
        })
        .await;

        let seen = seen_arc.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match res {
            Ok(Ok(())) => BambuTestResult {
                ok: true,
                error_kind: None,
                fingerprint: seen.or(Some(pin)),
            },
            Ok(Err("tls")) => {
                if let Some(ref s) = seen
                    && s != &pin
                {
                    BambuTestResult {
                        ok: false,
                        error_kind: Some("pinChanged".to_string()),
                        fingerprint: seen,
                    }
                } else {
                    BambuTestResult {
                        ok: false,
                        error_kind: Some("tls".to_string()),
                        fingerprint: None,
                    }
                }
            }
            Ok(Err(ek)) => BambuTestResult {
                ok: false,
                error_kind: Some(ek.to_string()),
                fingerprint: None,
            },
            Err(_) => BambuTestResult {
                ok: false,
                error_kind: Some("timeout".to_string()),
                fingerprint: None,
            },
        }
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
                    _ = tokio::time::sleep(SUPERVISOR_TICK) => {}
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
        let (enabled, printers) = parse_bambu_config(&live);
        let wanted = if enabled {
            wanted_printer_names(&live, "bambu")
        } else {
            None
        };

        let mut desired: HashMap<String, BambuPrinter> = HashMap::new();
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
                BambuLink {
                    signature: sig.clone(),
                    state: "connecting".to_string(),
                    error_kind: None,
                    updated: None,
                    report: BambuReport::default(),
                    cancel_tx,
                },
            );
            let links = Arc::clone(&self.links);
            let mut global_sd = shutdown.clone();
            tokio::spawn(async move {
                run_bambu_worker(printer, sig, links, cancel_rx, &mut global_sd).await;
            });
        }
    }
}

fn classify_io_err(e: std::io::Error) -> &'static str {
    match e.kind() {
        std::io::ErrorKind::ConnectionRefused => "refused",
        std::io::ErrorKind::TimedOut => "timeout",
        _ => "other",
    }
}

async fn run_bambu_worker(
    printer: BambuPrinter,
    sig: String,
    links: Arc<Mutex<HashMap<String, BambuLink>>>,
    mut cancel_rx: watch::Receiver<bool>,
    global_sd: &mut watch::Receiver<bool>,
) {
    let mut backoff = FIRST_RETRY;
    loop {
        if *cancel_rx.borrow() || *global_sd.borrow() {
            break;
        }
        let (Some(code), Some(pin)) = (
            printer.access_code.as_deref(),
            printer.fingerprint.as_deref(),
        ) else {
            {
                let mut g = links.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(link) = g.get_mut(&printer.name)
                    && link.signature == sig
                {
                    link.state = "error".to_string();
                    link.error_kind = Some("config".to_string());
                }
            }
            tokio::select! {
                _ = tokio::time::sleep(MAX_RETRY) => {}
                _ = cancel_rx.changed() => { break; }
                _ = global_sd.changed() => { break; }
            }
            continue;
        };

        let started_up = Instant::now();
        let (err_kind, was_connected) =
            run_bambu_mqtt_session(&printer, &sig, code, pin, &links, &mut cancel_rx, global_sd)
                .await;

        if *cancel_rx.borrow() || *global_sd.borrow() {
            break;
        }
        if was_connected && started_up.elapsed() >= STABLE_AFTER {
            backoff = FIRST_RETRY;
        }
        {
            let mut g = links.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(link) = g.get_mut(&printer.name)
                && link.signature == sig
            {
                link.state = "error".to_string();
                link.error_kind = Some(err_kind.to_string());
            }
        }
        let wait = backoff;
        backoff = (backoff * 2).min(MAX_RETRY);
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = cancel_rx.changed() => { break; }
            _ = global_sd.changed() => { break; }
        }
    }
}

async fn run_bambu_mqtt_session(
    printer: &BambuPrinter,
    sig: &str,
    code: &str,
    pin: &str,
    links: &Arc<Mutex<HashMap<String, BambuLink>>>,
    cancel_rx: &mut watch::Receiver<bool>,
    global_sd: &mut watch::Receiver<bool>,
) -> (&'static str, bool) {
    let h = printer.host.clone();
    let ip =
        match tokio::task::spawn_blocking(move || resolve_bambu_local_sync(&h, BAMBU_MQTT_PORT))
            .await
        {
            Ok(Ok(ip)) => ip,
            Ok(Err(ek)) => return (ek, false),
            Err(_) => return ("other", false),
        };

    let Ok((connector, seen_arc)) = bambu_tls_connector(Some(pin)) else {
        return ("config", false);
    };

    let mut tls = match tokio::time::timeout(CONNECT_TIMEOUT, async {
        let tcp = TcpStream::connect(SocketAddr::new(ip, BAMBU_MQTT_PORT))
            .await
            .map_err(classify_io_err)?;
        connector
            .connect(server_name_for(&printer.serial), tcp)
            .await
            .map_err(|_| "tls")
    })
    .await
    {
        Ok(Ok(s)) => s,
        Ok(Err("tls")) => {
            let seen = seen_arc.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if seen.as_deref().is_some_and(|s| s != pin) {
                return ("pinChanged", false);
            }
            return ("tls", false);
        }
        Ok(Err(ek)) => return (ek, false),
        Err(_) => return ("timeout", false),
    };

    let cid = bambu_client_id(&printer.serial, false);
    let conn_pkt = build_connect_pkt(&cid, "bblp", code, 30);
    let report_topic = format!("device/{}/report", printer.serial);
    let req_topic = format!("device/{}/request", printer.serial);

    let handshake = tokio::time::timeout(CONNECT_TIMEOUT, async {
        tls.write_all(&conn_pkt).await.map_err(|_| "protocol")?;
        tls.flush().await.map_err(|_| "protocol")?;
        let (hdr, body) = read_mqtt_packet(&mut tls).await.map_err(|_| "protocol")?;
        if (hdr & 0xF0) != 0x20 || body.len() < 2 {
            return Err("protocol");
        }
        match body[1] {
            0 => {}
            4 | 5 => return Err("auth"),
            _ => return Err("protocol"),
        }
        let sub_pkt = build_subscribe_pkt(1, &report_topic);
        tls.write_all(&sub_pkt).await.map_err(|_| "protocol")?;
        tls.flush().await.map_err(|_| "protocol")?;
        let (shdr, sbody) = read_mqtt_packet(&mut tls).await.map_err(|_| "protocol")?;
        if (shdr & 0xF0) != 0x90 || sbody.len() < 3 || sbody[2] >= 0x80 {
            return Err("config");
        }
        let pushall =
            br#"{"pushing":{"sequence_id":"0","command":"pushall","version":1,"push_target":1}}"#;
        let pub_pkt = build_publish_qos0(&req_topic, pushall);
        tls.write_all(&pub_pkt).await.map_err(|_| "protocol")?;
        tls.flush().await.map_err(|_| "protocol")?;
        Ok(())
    })
    .await;

    match handshake {
        Ok(Ok(())) => {}
        Ok(Err(ek)) => return (ek, false),
        Err(_) => return ("timeout", false),
    }

    {
        let mut g = links.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(link) = g.get_mut(&printer.name)
            && link.signature == sig
        {
            link.state = "connected".to_string();
            link.error_kind = None;
        }
    }

    let mut ping_iv = tokio::time::interval(Duration::from_secs(20));
    ping_iv.tick().await;
    let mut rx_buf = Vec::with_capacity(8192);
    loop {
        tokio::select! {
            _ = cancel_rx.changed() => {
                let _ = tokio::time::timeout(DISCONNECT_TIMEOUT, tls.write_all(&[0xE0, 0x00])).await;
                return ("other", true);
            }
            _ = global_sd.changed() => {
                let _ = tokio::time::timeout(DISCONNECT_TIMEOUT, tls.write_all(&[0xE0, 0x00])).await;
                return ("other", true);
            }
            _ = ping_iv.tick() => {
                if tls.write_all(&[0xC0, 0x00]).await.is_err() || tls.flush().await.is_err() {
                    return ("other", true);
                }
            }
            pkt = read_mqtt_packet_buf(&mut tls, &mut rx_buf) => {
                let Ok((hdr, body)) = pkt else {
                    return ("other", true);
                };
                if (hdr & 0xF0) == 0x30 && body.len() >= 2 {
                    let tlen = u16::from_be_bytes([body[0], body[1]]) as usize;
                    let qos = (hdr >> 1) & 0x03;
                    let payload_off = 2 + tlen + if qos > 0 { 2 } else { 0 };
                    if payload_off <= body.len() {
                        let topic = std::str::from_utf8(&body[2..2 + tlen]).unwrap_or("");
                        let payload = &body[payload_off..];
                        if topic == report_topic
                            && payload.len() <= MAX_REPORT_BYTES
                            && let Ok(val) = serde_json::from_slice::<Value>(payload)
                        {
                            let now = now_epoch_ms();
                            let mut g = links.lock().unwrap_or_else(|e| e.into_inner());
                            if let Some(link) = g.get_mut(&printer.name)
                                && link.signature == sig
                                && link.report.merge(&val, &printer.serial, now)
                            {
                                link.updated = Some(now);
                            }
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// BambuCamera (Dual-transport race: Port 6000 TLS JPEG vs Port 322 RTSPS)
// ---------------------------------------------------------------------------

pub enum BambuCameraReply {
    Jpeg(Vec<u8>),
    NoContent,
    Error(u16, &'static str),
}

struct CamFeed {
    host: String,
    serial: String,
    access_code: String,
    generation: u64,
    wanted_until: i64,
    started_at: i64,
    frame: Option<Vec<u8>>,
    frame_at: i64,
    frame_seq: u64,
    got_frame: bool,
    jpeg_state: Option<&'static str>,
    rtsp_state: Option<&'static str>,
    dns_state: Option<&'static str>,
    last_hint: Option<String>,
    retry_at: i64,
    backoff_ms: i64,
    served: HashMap<String, u64>,
    cancel_tx: watch::Sender<bool>,
}

impl CamFeed {
    fn best_error(&self) -> &'static str {
        if let Some(d) = self.dns_state {
            return d;
        }
        let weight = |s: &str| match s {
            "auth" => 5,
            "liveview" => 4,
            "no-picture" => 3,
            "no-ffmpeg" => 2,
            _ => 1,
        };
        let mut best: Option<&'static str> = None;
        for cand in [self.jpeg_state, self.rtsp_state].into_iter().flatten() {
            if cand == "unsupported" {
                continue;
            }
            if best.is_none_or(|b| weight(cand) > weight(b)) {
                best = Some(cand);
            }
        }
        best.unwrap_or("starting")
    }
}

pub struct BambuCamera {
    cfg: Arc<ConfigStore>,
    monitor: Arc<BambuMonitor>,
    feeds: Arc<Mutex<HashMap<String, CamFeed>>>,
}

impl BambuCamera {
    pub fn new(cfg: Arc<ConfigStore>, monitor: Arc<BambuMonitor>) -> Self {
        Self {
            cfg,
            monitor,
            feeds: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {
                        me.tick();
                    }
                    _ = shutdown.changed() => { break; }
                }
            }
            let mut g = me.feeds.lock().unwrap_or_else(|e| e.into_inner());
            for (_, f) in g.drain() {
                let _ = f.cancel_tx.send(true);
            }
        });
    }

    fn tick(&self) {
        let now = now_epoch_ms();
        let mut restart: Vec<(String, String, String, String, u64, watch::Receiver<bool>)> =
            Vec::new();
        {
            let mut g = self.feeds.lock().unwrap_or_else(|e| e.into_inner());
            let mut drop_keys = Vec::new();
            for (k, f) in g.iter_mut() {
                if now >= f.wanted_until {
                    drop_keys.push(k.clone());
                    continue;
                }
                let hint = self.monitor.camera_stream_hint(k);
                if hint != f.last_hint {
                    f.last_hint = hint;
                    f.backoff_ms = 0;
                    f.retry_at = now;
                }
                let stalled = if f.got_frame {
                    now - f.frame_at > CAM_STALL_MS
                } else {
                    now - f.started_at > CAM_FIRST_FRAME_MS
                };
                if stalled && now >= f.retry_at {
                    let _ = f.cancel_tx.send(true);
                    f.generation = f.generation.wrapping_add(1);
                    let next_b = if f.backoff_ms == 0 {
                        2_000
                    } else {
                        (f.backoff_ms * 2).min(CAM_MAX_BACKOFF_MS)
                    };
                    f.backoff_ms = next_b;
                    f.retry_at = now + next_b;
                    f.started_at = now;
                    f.got_frame = false;
                    f.frame = None;
                    let (tx, rx) = watch::channel(false);
                    f.cancel_tx = tx;
                    restart.push((
                        k.clone(),
                        f.host.clone(),
                        f.serial.clone(),
                        f.access_code.clone(),
                        f.generation,
                        rx,
                    ));
                }
            }
            for k in drop_keys {
                if let Some(f) = g.remove(&k) {
                    let _ = f.cancel_tx.send(true);
                }
            }
        }

        let ffmpeg_cfg = self.ffmpeg_cfg_path();
        for (name, host, serial, code, gen_id, rx) in restart {
            spawn_bambu_camera_race(
                Arc::clone(&self.feeds),
                name,
                CameraSource {
                    host,
                    serial,
                    access_code: code,
                },
                gen_id,
                ffmpeg_cfg.clone(),
                rx,
            );
        }
    }

    fn ffmpeg_cfg_path(&self) -> Option<String> {
        let (live, _) = self.cfg.get_cached();
        live.get("cameras")
            .and_then(Value::as_object)
            .and_then(|c| c.get("ffmpeg"))
            .and_then(Value::as_str)
            .map(str::to_string)
    }

    /// `GET /api/bambu/camera?widget=&printer=&fresh=`.
    pub fn frame(
        &self,
        device_id: Option<&str>,
        widget_key: Option<&str>,
        printer_q: Option<&str>,
        fresh: bool,
    ) -> BambuCameraReply {
        let (live, _) = self.cfg.get_cached();
        let (enabled, printers) = parse_bambu_config(&live);
        if !enabled {
            return BambuCameraReply::Error(404, "off");
        }
        let Some(wkey) = widget_key.map(str::trim).filter(|s| !s.is_empty()) else {
            return BambuCameraReply::Error(404, "unknown");
        };
        let Some(opts) = pb_config::widget_edits::find_panel_widget_options(
            &live,
            device_id,
            Some(wkey),
            "bambu",
        ) else {
            return BambuCameraReply::Error(404, "unknown");
        };
        let cam_mode = opts
            .get("camera")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        if cam_mode != "snapshot" && cam_mode != "live" {
            return BambuCameraReply::Error(404, "off");
        }
        let widget_printer = opts
            .get("printer")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if widget_printer.is_empty() {
            return BambuCameraReply::Error(404, "notFound");
        }
        if let Some(pq) = printer_q.map(str::trim).filter(|s| !s.is_empty())
            && !pq.eq_ignore_ascii_case(widget_printer)
        {
            return BambuCameraReply::Error(404, "notFound");
        }
        let Some(printer) = printers
            .into_iter()
            .find(|p| p.name.eq_ignore_ascii_case(widget_printer))
        else {
            return BambuCameraReply::Error(404, "notFound");
        };
        let Some(code) = printer.access_code.filter(|s| !s.is_empty()) else {
            return BambuCameraReply::Error(404, "config");
        };

        let now = now_epoch_ms();
        let key = printer.name.to_ascii_lowercase();
        let ffmpeg_cfg = self.ffmpeg_cfg_path();
        let mut to_spawn: Option<(String, String, String, u64, watch::Receiver<bool>)> = None;

        let reply = {
            let mut g = self.feeds.lock().unwrap_or_else(|e| e.into_inner());
            let needs_create = match g.get(&key) {
                Some(f) if f.host == printer.host && f.access_code == code => false,
                Some(_) => {
                    if let Some(old) = g.remove(&key) {
                        let _ = old.cancel_tx.send(true);
                    }
                    true
                }
                None => true,
            };
            if needs_create {
                if g.len() >= CAM_MAX_RUNNING {
                    return BambuCameraReply::Error(503, "busy");
                }
                let (tx, rx) = watch::channel(false);
                let hint = self.monitor.camera_stream_hint(&printer.name);
                g.insert(
                    key.clone(),
                    CamFeed {
                        host: printer.host.clone(),
                        serial: printer.serial.clone(),
                        access_code: code.clone(),
                        generation: 1,
                        wanted_until: now + CAM_KEEP_MS,
                        started_at: now,
                        frame: None,
                        frame_at: 0,
                        frame_seq: 0,
                        got_frame: false,
                        jpeg_state: None,
                        rtsp_state: None,
                        dns_state: None,
                        last_hint: hint,
                        retry_at: now + CAM_FIRST_FRAME_MS,
                        backoff_ms: 0,
                        served: HashMap::new(),
                        cancel_tx: tx,
                    },
                );
                to_spawn = Some((printer.host, printer.serial, code, 1, rx));
            }
            let f = g.get_mut(&key).unwrap();
            f.wanted_until = now + CAM_KEEP_MS;
            if let Some(ref jpeg) = f.frame {
                if now - f.frame_at > CAM_FRESH_MS {
                    BambuCameraReply::Error(503, "no-picture")
                } else {
                    let dev = device_id.map(str::trim).unwrap_or("");
                    if !dev.is_empty() && !fresh {
                        let asker = format!("{dev}\n{wkey}\n{}", printer.name);
                        if f.served.get(&asker) == Some(&f.frame_seq) {
                            return BambuCameraReply::NoContent;
                        }
                        if f.served.len() > 64 {
                            f.served.clear();
                        }
                        f.served.insert(asker, f.frame_seq);
                    }
                    BambuCameraReply::Jpeg(jpeg.clone())
                }
            } else {
                BambuCameraReply::Error(503, f.best_error())
            }
        };

        if let Some((host, serial, code, gen_id, rx)) = to_spawn {
            spawn_bambu_camera_race(
                Arc::clone(&self.feeds),
                key,
                CameraSource {
                    host,
                    serial,
                    access_code: code,
                },
                gen_id,
                ffmpeg_cfg,
                rx,
            );
        }
        reply
    }
}

struct CameraSource {
    host: String,
    serial: String,
    access_code: String,
}

fn spawn_bambu_camera_race(
    feeds: Arc<Mutex<HashMap<String, CamFeed>>>,
    key: String,
    CameraSource {
        host,
        serial,
        access_code,
    }: CameraSource,
    gen_id: u64,
    ffmpeg_cfg: Option<String>,
    mut cancel_rx: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        let h_dns = host.clone();
        let ip = match tokio::time::timeout(
            Duration::from_millis(CAM_FIRST_FRAME_MS as u64),
            tokio::task::spawn_blocking(move || resolve_bambu_local_sync(&h_dns, BAMBU_JPEG_PORT)),
        )
        .await
        {
            Ok(Ok(Ok(ip))) => ip,
            Ok(Ok(Err(ek))) => {
                let mut g = feeds.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(f) = g.get_mut(&key)
                    && f.generation == gen_id
                {
                    f.dns_state = Some(ek);
                }
                return;
            }
            _ => {
                let mut g = feeds.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(f) = g.get_mut(&key)
                    && f.generation == gen_id
                {
                    f.dns_state = Some("unreachable");
                }
                return;
            }
        };

        let (win_jpeg_tx, mut win_jpeg_rx) = watch::channel(false);
        let (win_rtsp_tx, mut win_rtsp_rx) = watch::channel(false);

        // Transport 1: Port 6000 TLS Binary JPEG
        let f1 = Arc::clone(&feeds);
        let k1 = key.clone();
        let s1 = serial.clone();
        let c1 = access_code.clone();
        let mut sd1 = cancel_rx.clone();
        let j_win = win_rtsp_tx.clone();
        let t_jpeg = tokio::spawn(async move {
            let err = run_bambu_jpeg_stream(
                ip,
                &s1,
                &c1,
                CameraTarget {
                    feeds: &f1,
                    key: &k1,
                    gen_id,
                },
                &j_win,
                &mut sd1,
                &mut win_jpeg_rx,
            )
            .await;
            let mut g = f1.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(f) = g.get_mut(&k1)
                && f.generation == gen_id
            {
                f.jpeg_state = Some(err);
            }
        });

        // Transport 2: Port 322 RTSPS via ffmpeg
        let f2 = Arc::clone(&feeds);
        let k2 = key.clone();
        let c2 = access_code.clone();
        let mut sd2 = cancel_rx.clone();
        let r_win = win_jpeg_tx.clone();
        let t_rtsp = tokio::spawn(async move {
            let err = run_bambu_rtsps_stream(
                ip,
                &c2,
                ffmpeg_cfg.as_deref(),
                CameraTarget {
                    feeds: &f2,
                    key: &k2,
                    gen_id,
                },
                &r_win,
                &mut sd2,
                &mut win_rtsp_rx,
            )
            .await;
            let mut g = f2.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(f) = g.get_mut(&k2)
                && f.generation == gen_id
            {
                f.rtsp_state = Some(err);
            }
        });

        let _ = cancel_rx.changed().await;
        let _ = win_jpeg_tx.send(true);
        let _ = win_rtsp_tx.send(true);
        let _ = tokio::join!(t_jpeg, t_rtsp);
    });
}

fn build_bambu_jpeg_login_packet(access_code: &str) -> [u8; 80] {
    let mut pkt = [0u8; 80];
    pkt[0..4].copy_from_slice(&0x40u32.to_le_bytes());
    pkt[4..8].copy_from_slice(&0x3000u32.to_le_bytes());
    let user = b"bblp";
    pkt[16..16 + user.len()].copy_from_slice(user);
    let code = access_code.as_bytes();
    let clen = code.len().min(32);
    pkt[48..48 + clen].copy_from_slice(&code[..clen]);
    pkt
}

struct CameraTarget<'a> {
    feeds: &'a Arc<Mutex<HashMap<String, CamFeed>>>,
    key: &'a str,
    gen_id: u64,
}

async fn run_bambu_jpeg_stream(
    ip: IpAddr,
    serial: &str,
    access_code: &str,
    CameraTarget { feeds, key, gen_id }: CameraTarget<'_>,
    cancel_other: &watch::Sender<bool>,
    cancel_rx: &mut watch::Receiver<bool>,
    lost_rx: &mut watch::Receiver<bool>,
) -> &'static str {
    let Ok((connector, _)) = bambu_tls_connector(None) else {
        return "unreachable";
    };
    let mut tls = match tokio::time::timeout(CONNECT_TIMEOUT, async {
        let tcp = TcpStream::connect(SocketAddr::new(ip, BAMBU_JPEG_PORT))
            .await
            .map_err(|_| "unreachable")?;
        connector
            .connect(server_name_for(serial), tcp)
            .await
            .map_err(|_| "auth")
    })
    .await
    {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return e,
        Err(_) => return "unreachable",
    };

    let login = build_bambu_jpeg_login_packet(access_code);
    if tls.write_all(&login).await.is_err() || tls.flush().await.is_err() {
        return "unreachable";
    }

    let mut dropped_first = false;
    let mut odd = 0u8;
    let mut hdr = [0u8; 16];
    loop {
        tokio::select! {
            _ = cancel_rx.changed() => return "no-picture",
            _ = lost_rx.changed() => return "no-picture",
            rd = tls.read_exact(&mut hdr) => {
                if rd.is_err() {
                    return "unreachable";
                }
            }
        }
        let size = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
        let magic = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
        if magic == BAMBU_JPEG_REFUSED_MAGIC {
            return "unsupported";
        }
        if size == 0 || size > CAM_MAX_JPEG {
            return "no-picture";
        }
        let mut buf = vec![0u8; size];
        tokio::select! {
            _ = cancel_rx.changed() => return "no-picture",
            _ = lost_rx.changed() => return "no-picture",
            rd = tls.read_exact(&mut buf) => {
                if rd.is_err() {
                    return "unreachable";
                }
            }
        }
        if buf.len() < 4 || buf[0] != 0xFF || buf[1] != 0xD8 {
            odd += 1;
            if odd > 3 {
                return "no-picture";
            }
            continue;
        }
        odd = 0;
        if !dropped_first {
            dropped_first = true;
            continue;
        }
        let _ = cancel_other.send(true);
        let now = now_epoch_ms();
        let mut g = feeds.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = g.get_mut(key)
            && f.generation == gen_id
        {
            f.frame = Some(buf);
            f.frame_at = now;
            f.frame_seq = f.frame_seq.wrapping_add(1);
            f.got_frame = true;
            f.backoff_ms = 0;
        } else {
            return "no-picture";
        }
    }
}

async fn run_bambu_rtsps_stream(
    ip: IpAddr,
    access_code: &str,
    ffmpeg_cfg: Option<&str>,
    CameraTarget { feeds, key, gen_id }: CameraTarget<'_>,
    cancel_other: &watch::Sender<bool>,
    cancel_rx: &mut watch::Receiver<bool>,
    lost_rx: &mut watch::Receiver<bool>,
) -> &'static str {
    let Some(ffmpeg) = find_ffmpeg(ffmpeg_cfg) else {
        return "no-ffmpeg";
    };
    let host_s = host_authority(&ip.to_string());
    let url = format!(
        "rtsps://bblp:{}@{host_s}:{BAMBU_RTSPS_PORT}/streaming/live/1",
        percent_encode_query(access_code)
    );
    let mut cmd = tokio::process::Command::new(ffmpeg);
    cmd.args([
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-rtsp_transport",
        "tcp",
        "-tls_verify",
        "0",
        "-i",
        &url,
        "-an",
        "-sn",
        "-dn",
        "-vf",
        "fps=3,scale='min(1280,iw)':-2",
        "-f",
        "image2pipe",
        "-c:v",
        "mjpeg",
        "-q:v",
        "6",
        "pipe:1",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true);

    let Ok(mut child) = cmd.spawn() else {
        return "no-ffmpeg";
    };
    let mut stdout = match child.stdout.take() {
        Some(s) => s,
        None => return "no-ffmpeg",
    };
    let stderr_handle = child.stderr.take().map(|mut se| {
        tokio::spawn(async move {
            let mut err_buf = Vec::new();
            let mut tmp = [0u8; 1024];
            while let Ok(n) = se.read(&mut tmp).await {
                if n == 0 {
                    break;
                }
                if err_buf.len() < 8192 {
                    let take = (8192 - err_buf.len()).min(n);
                    err_buf.extend_from_slice(&tmp[..take]);
                }
            }
            String::from_utf8_lossy(&err_buf).to_ascii_lowercase()
        })
    });

    let mut splitter = JpegSplitter::new(CAM_MAX_JPEG);
    let mut chunk = [0u8; 16 * 1024];
    loop {
        tokio::select! {
            _ = cancel_rx.changed() => {
                let _ = child.kill().await;
                return "no-picture";
            }
            _ = lost_rx.changed() => {
                let _ = child.kill().await;
                return "no-picture";
            }
            rd = stdout.read(&mut chunk) => {
                match rd {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        splitter.push(&chunk[..n], |jpeg| {
                            let _ = cancel_other.send(true);
                            let now = now_epoch_ms();
                            let mut g = feeds.lock().unwrap_or_else(|e| e.into_inner());
                            if let Some(f) = g.get_mut(key)
                                && f.generation == gen_id
                            {
                                f.frame = Some(jpeg);
                                f.frame_at = now;
                                f.frame_seq = f.frame_seq.wrapping_add(1);
                                f.got_frame = true;
                                f.backoff_ms = 0;
                            }
                        });
                    }
                }
            }
        }
    }
    let _ = child.kill().await;
    let stderr = match stderr_handle {
        Some(h) => h.await.unwrap_or_default(),
        None => String::new(),
    };
    if stderr.contains("401") || stderr.contains("unauthorized") || stderr.contains("403") {
        "auth"
    } else if stderr.contains("404")
        || stderr.contains("405")
        || stderr.contains("501")
        || stderr.contains("not found")
    {
        "liveview"
    } else if stderr.contains("refused")
        || stderr.contains("timed out")
        || stderr.contains("unreachable")
        || stderr.contains("reset")
    {
        "unreachable"
    } else {
        "no-picture"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_bambu_reports_h2_packed_temps_and_splits_jpegs() {
        assert_eq!(
            clean_serial(Some(" 01p00a1234 ")).as_deref(),
            Some("01P00A1234")
        );
        assert!(clean_serial(Some("01P/BAD#")).is_none());
        assert_eq!(
            clean_fingerprint(Some("AA:BB-cc 00".repeat(8).as_str())).map(|s| s.len()),
            Some(64)
        );

        // X1C serial ("00M...") reads chamber_temper; A1 ("039...") ignores it
        let mut rep_x1 = BambuReport::default();
        let msg = json!({
            "print": {
                "gcode_state": "running",
                "subtask_name": "Gearbox.3mf",
                "mc_percent": "42",
                "mc_remaining_time": 100,
                "layer_num": 10,
                "total_layer_num": 200,
                "print_error": 0,
                "nozzle_temper": "219.94",
                "nozzle_target_temper": 220,
                "bed_temper": 59.5,
                "bed_target_temper": 60,
                "chamber_temper": 31.2
            }
        });
        assert!(rep_x1.merge(&msg, "00M00A0001", 100_000));
        let job = rep_x1.to_job().unwrap();
        assert_eq!(job.status.as_deref(), Some("RUNNING"));
        assert_eq!(job.percent, Some(42));
        assert_eq!(job.remaining_min, Some(100.0));
        assert_eq!(job.chamber, Some(31.2));
        assert_eq!(job.error_code, None);

        // Leaving RUNNING deducts elapsed time cleanly
        assert!(rep_x1.merge(
            &json!({"print": {"gcode_state": "PAUSE"}}),
            "00M00A0001",
            190_000
        ));
        let job2 = rep_x1.to_job().unwrap();
        assert_eq!(job2.status.as_deref(), Some("PAUSE"));
        assert_eq!(job2.remaining_min, Some(98.5));

        // H2 packed temps: cur = 215, tgt = 220 -> (220 << 16) | 215
        let mut rep_h2 = BambuReport::default();
        let packed_noz = (220i64 << 16) | 215;
        let packed_bed = (65i64 << 16) | 64;
        assert!(rep_h2.merge(
            &json!({
                "print": {
                    "chamber_temper": 5,
                    "device": {
                        "extruder": { "state": 16, "info": [{"id": 0, "temp": 0}, {"id": 1, "temp": packed_noz}] },
                        "bed": { "info": { "temp": packed_bed } },
                        "ctc": { "info": { "temp": 40 } }
                    }
                }
            }),
            "094800001",
            200_000
        ));
        let jh2 = rep_h2.to_job().unwrap();
        assert_eq!(jh2.nozzle, Some(215.0));
        assert_eq!(jh2.nozzle_target, Some(220.0));
        assert_eq!(jh2.bed, Some(64.0));
        assert_eq!(jh2.bed_target, Some(65.0));
        assert_eq!(jh2.chamber, Some(40.0));

        // JPEG splitter + 80-byte login packet
        let login = build_bambu_jpeg_login_packet("12345678");
        assert_eq!(u32::from_le_bytes(login[0..4].try_into().unwrap()), 0x40);
        assert_eq!(u32::from_le_bytes(login[4..8].try_into().unwrap()), 0x3000);
        assert_eq!(&login[16..20], b"bblp");
        assert_eq!(&login[48..56], b"12345678");

        let mut sp = JpegSplitter::new(1024);
        let mut frames = Vec::new();
        sp.push(
            &[0x00, 0xFF, 0xD8, 0x11, 0x22, 0xFF, 0xD9, 0xFF, 0xD8, 0x33],
            |f| frames.push(f),
        );
        sp.push(&[0xFF, 0xD9], |f| frames.push(f));
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0], vec![0xFF, 0xD8, 0x11, 0x22, 0xFF, 0xD9]);
        assert_eq!(frames[1], vec![0xFF, 0xD8, 0x33, 0xFF, 0xD9]);
    }
}
