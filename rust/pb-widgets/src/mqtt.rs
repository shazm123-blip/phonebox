//! Pure-Rust async MQTT 3.1.1 client, feed, and actions (`MqttConfig.cs`, `MqttConnection.cs`,
//! `MqttFeed.cs`, `MqttActions.cs`). Supports TCP & WebSocket (`ws://`/`wss://`) transports,
//! 3-tier TLS trust (pinned SHA-256 fingerprint, custom CA file, macOS system roots), QoS 0/1/2
//! publish, wildcard subscriptions -> `PushStore`, and rate-limited widget actions.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use pb_config::ConfigStore;
use pb_push::PushStore;
use regex::Regex;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Semaphore, mpsc, oneshot, watch};
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue as WsHeaderValue;

use crate::mail::clean_host;
use crate::net::system_tls_connector;

pub const MAX_SUBSCRIPTIONS: usize = 32;
pub const MAX_ACTIONS: usize = 32;
pub const MAX_ACTION_PAYLOAD: usize = 1024;
const MAX_CA_FILE_BYTES: u64 = 1024 * 1024;
const MAX_PUSH_BYTES: usize = 65_536;
const MAX_MQTT_PACKET: usize = 256 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DISCONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const FIRST_WAIT: Duration = Duration::from_secs(5);
const MAX_WAIT: Duration = Duration::from_secs(60);
const STABLE_AFTER: Duration = Duration::from_secs(60);
const FEED_INTERVAL_MS: u128 = 1000;
const RATE_MAX: usize = 4;
const RATE_WINDOW_MS: u128 = 1000;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutRange {
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MqttSubscription {
    pub topic: String,
    pub key: String,
    pub field: Option<String>,
    pub unit: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MqttAction {
    pub id: String,
    pub name: String,
    pub kind: String, // "button" | "toggle" | "slider"
    pub topic: String,
    pub payload: String,
    pub payload_off: Option<String>,
    pub state_key: Option<String>,
    pub range: Option<ShortcutRange>,
    pub qos: u8,
    pub retain: bool,
    pub ask_first: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MqttConfig {
    pub enabled: bool,
    pub host: Option<String>,
    pub port: u16,
    pub transport: String, // "tcp" | "websocket"
    pub web_socket_path: String,
    pub tls: bool,
    pub ca_file: Option<String>,
    pub pinned_fingerprint: Option<String>,
    pub client_id: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub keep_alive_sec: u16,
    pub clean_session: bool,
    pub will_topic: Option<String>,
    pub will_payload: Option<String>,
    pub will_qos: u8,
    pub will_retain: bool,
    pub subscriptions: Vec<MqttSubscription>,
    pub actions: Vec<MqttAction>,
}

impl MqttConfig {
    pub fn configured(&self) -> bool {
        self.enabled && self.host.as_deref().is_some_and(|h| !h.is_empty())
    }

    /// Signature excluding `actions`, so editing actions does not reconnect the broker.
    pub fn connection_signature(&self) -> String {
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Some(obj) = v.as_object_mut() {
            obj.remove("actions");
        }
        v.to_string()
    }

    fn session_key(&self) -> String {
        json!([
            self.host,
            self.port,
            self.transport,
            self.web_socket_path,
            self.tls,
            self.username,
            self.effective_client_id("")
        ])
        .to_string()
    }

    pub fn effective_client_id(&self, suffix: &str) -> String {
        let base = self
            .client_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(default_client_id);
        format!("{base}{suffix}")
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttStatus {
    pub state: String, // "off" | "connecting" | "connected" | "error"
    pub last_message_at: Option<i64>,
    pub error_kind: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttTestResult {
    pub ok: bool,
    pub error_kind: Option<String>,
}

fn default_client_id() -> String {
    let mut buf = [0u8; 256];
    let name = unsafe {
        if libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) == 0 {
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            String::from_utf8_lossy(&buf[..end]).into_owned()
        } else {
            "Mac".to_string()
        }
    };
    let h = hex::encode(Sha256::digest(name.as_bytes()));
    format!("phonebox-{}", &h[..8])
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn clean_opt(raw: Option<&str>, max_len: usize) -> Option<String> {
    let s: String = raw?.chars().filter(|c| !c.is_control()).collect();
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.chars().take(max_len).collect())
    }
}

pub fn clean_fingerprint(raw: Option<&str>) -> Option<String> {
    let s: String = raw?
        .chars()
        .filter(|&c| c != ':' && c != ' ' && c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(s)
    } else {
        None
    }
}

pub fn valid_key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

pub fn valid_filter(s: &str) -> bool {
    if s.is_empty()
        || s.len() > 256
        || s.chars().any(char::is_control)
        || s.starts_with("$share/")
    {
        return false;
    }
    let parts: Vec<&str> = s.split('/').collect();
    for (i, &seg) in parts.iter().enumerate() {
        if seg.contains('#') && (seg != "#" || i + 1 != parts.len()) {
            return false;
        }
        if seg.contains('+') && seg != "+" {
            return false;
        }
    }
    true
}

pub fn valid_publish_topic(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 256
        && !s.starts_with('$')
        && !s.chars().any(char::is_control)
        && !s.contains('+')
        && !s.contains('#')
}

fn bound_num(n: f64) -> f64 {
    let clamped = n.clamp(-1e12, 1e12);
    (clamped * 1_000_000.0).round() / 1_000_000.0
}

fn normalize_range(v: Option<&Value>) -> Option<ShortcutRange> {
    let obj = v?.as_object()?;
    let mut min = obj
        .get("min")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .map(bound_num)
        .unwrap_or(0.0);
    let mut max = obj
        .get("max")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .map(bound_num)
        .unwrap_or(100.0);
    if max < min {
        std::mem::swap(&mut min, &mut max);
    }
    let step = obj
        .get("step")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite() && *n > 0.0)
        .map(|s| bound_num(s.max(1e-6)))
        .unwrap_or(1.0);
    Some(ShortcutRange { min, max, step })
}

fn field_ci<'a>(obj: &'a serde_json::Map<String, Value>, key: &str) -> Option<&'a Value> {
    obj.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

pub fn normalize_mqtt_obj(obj: &serde_json::Map<String, Value>) -> MqttConfig {
    let enabled = field_ci(obj, "enabled").and_then(Value::as_bool) == Some(true);
    let host = field_ci(obj, "host")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(253).collect::<String>());
    let port = field_ci(obj, "port")
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        })
        .filter(|&p| (1..=65535).contains(&p))
        .map(|p| p as u16)
        .unwrap_or(1883);
    let transport = match field_ci(obj, "transport").and_then(Value::as_str) {
        Some(t) if t.trim().eq_ignore_ascii_case("websocket") => "websocket".to_string(),
        _ => "tcp".to_string(),
    };
    let web_socket_path = {
        let raw = field_ci(obj, "webSocketPath")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if raw.is_empty() {
            "/mqtt".to_string()
        } else {
            let p = if raw.starts_with('/') {
                raw.to_string()
            } else {
                format!("/{raw}")
            };
            if p.len() > 200
                || p.chars()
                    .any(|c| c.is_control() || matches!(c, ' ' | '?' | '#' | '\\'))
            {
                "/mqtt".to_string()
            } else {
                p
            }
        }
    };
    let tls = field_ci(obj, "tls").and_then(Value::as_bool) == Some(true);
    let ca_file = clean_opt(field_ci(obj, "caFile").and_then(Value::as_str), 1024);
    let pinned_fingerprint = clean_fingerprint(
        field_ci(obj, "pinnedFingerprint").and_then(Value::as_str),
    );
    let client_id = clean_opt(field_ci(obj, "clientId").and_then(Value::as_str), 128);
    let username = clean_opt(field_ci(obj, "username").and_then(Value::as_str), 256);
    let password = field_ci(obj, "password")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(1024).collect::<String>());
    let keep_alive_sec = match field_ci(obj, "keepAliveSec").and_then(Value::as_i64) {
        Some(k) if k > 0 => k.clamp(5, 600) as u16,
        _ => 60,
    };
    let clean_session = field_ci(obj, "cleanSession").and_then(Value::as_bool) != Some(false);
    let will_topic = clean_opt(field_ci(obj, "willTopic").and_then(Value::as_str), 256)
        .filter(|t| !t.contains('+') && !t.contains('#') && !t.contains('\0'));
    let will_payload = if will_topic.is_some() {
        field_ci(obj, "willPayload")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(1024).collect::<String>())
    } else {
        None
    };
    let will_qos = field_ci(obj, "willQos")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .clamp(0, 2) as u8;
    let will_retain = will_topic.is_some()
        && field_ci(obj, "willRetain").and_then(Value::as_bool) == Some(true);

    let mut subscriptions = Vec::new();
    let mut seen_keys = HashSet::new();
    if let Some(arr) = field_ci(obj, "subscriptions").and_then(Value::as_array) {
        for item in arr {
            if subscriptions.len() >= MAX_SUBSCRIPTIONS {
                break;
            }
            let Some(so) = item.as_object() else { continue };
            let topic = field_ci(so, "topic")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let key = field_ci(so, "key")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if !valid_filter(topic) || !valid_key(key) || !seen_keys.insert(key.to_string()) {
                continue;
            }
            subscriptions.push(MqttSubscription {
                topic: topic.to_string(),
                key: key.to_string(),
                field: clean_opt(field_ci(so, "field").and_then(Value::as_str), 128),
                unit: clean_opt(field_ci(so, "unit").and_then(Value::as_str), 16),
            });
        }
    }

    let mut actions = Vec::new();
    let mut seen_ids = HashSet::new();
    if let Some(arr) = field_ci(obj, "actions").and_then(Value::as_array) {
        for item in arr {
            if actions.len() >= MAX_ACTIONS {
                break;
            }
            let Some(ao) = item.as_object() else { continue };
            let id = field_ci(ao, "id")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if !valid_key(id) || !seen_ids.insert(id.to_string()) {
                continue;
            }
            let kind = field_ci(ao, "kind")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_else(|| "button".to_string());
            if !matches!(kind.as_str(), "button" | "toggle" | "slider") {
                continue;
            }
            let topic = field_ci(ao, "topic")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if !valid_publish_topic(topic) {
                continue;
            }
            let payload = field_ci(ao, "payload")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if payload.len() > MAX_ACTION_PAYLOAD {
                continue;
            }
            let payload_off_raw = field_ci(ao, "payloadOff").and_then(Value::as_str);
            if payload_off_raw.is_some_and(|p| p.len() > MAX_ACTION_PAYLOAD) {
                continue;
            }
            let state_key_raw = field_ci(ao, "stateKey")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if state_key_raw.is_some_and(|k| !valid_key(k)) {
                continue;
            }
            let range = if kind == "slider" {
                normalize_range(field_ci(ao, "range"))
            } else {
                None
            };
            match kind.as_str() {
                "toggle" => {
                    if payload.is_empty()
                        || payload_off_raw.is_none_or(str::is_empty)
                        || state_key_raw.is_none()
                    {
                        continue;
                    }
                }
                "slider" => {
                    if range.is_none() || !payload.contains("{value}") {
                        continue;
                    }
                }
                _ => {}
            }
            let name =
                clean_opt(field_ci(ao, "name").and_then(Value::as_str), 64).unwrap_or_else(|| id.to_string());
            let qos = field_ci(ao, "qos")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .clamp(0, 2) as u8;
            let retain = field_ci(ao, "retain").and_then(Value::as_bool) == Some(true);
            let ask_first = field_ci(ao, "askFirst").and_then(Value::as_bool) != Some(false);
            actions.push(MqttAction {
                id: id.to_string(),
                name,
                kind: kind.clone(),
                topic: topic.to_string(),
                payload,
                payload_off: if kind == "toggle" {
                    payload_off_raw.map(str::to_string)
                } else {
                    None
                },
                state_key: if kind == "button" {
                    None
                } else {
                    state_key_raw.map(str::to_string)
                },
                range,
                qos,
                retain,
                ask_first,
            });
        }
    }

    MqttConfig {
        enabled,
        host,
        port,
        transport,
        web_socket_path,
        tls,
        ca_file,
        pinned_fingerprint,
        client_id,
        username,
        password,
        keep_alive_sec,
        clean_session,
        will_topic,
        will_payload,
        will_qos,
        will_retain,
        subscriptions,
        actions,
    }
}

pub fn read_mqtt_config(cfg: &serde_json::Map<String, Value>) -> MqttConfig {
    match cfg.get("mqtt").and_then(Value::as_object) {
        Some(obj) => normalize_mqtt_obj(obj),
        None => normalize_mqtt_obj(&serde_json::Map::new()),
    }
}

pub fn same_broker(a: &MqttConfig, b: &MqttConfig) -> bool {
    a.host == b.host
        && a.port == b.port
        && a.username == b.username
        && a.transport == b.transport
        && a.web_socket_path == b.web_socket_path
        && a.tls == b.tls
}

pub fn config_for_test(sent_obj: &serde_json::Map<String, Value>, stored: &MqttConfig) -> MqttConfig {
    let typed = field_ci(sent_obj, "password").is_some_and(|v| !v.is_null());
    let mut cfg = normalize_mqtt_obj(sent_obj);
    if !typed && same_broker(&cfg, stored) {
        cfg.password = stored.password.clone();
    }
    cfg.enabled = true;
    cfg
}

// ---------------------------------------------------------------------------
// 3-Tier TLS Trust (Pinned SHA-256 -> CA file -> macOS System Roots)
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct PinnedSha256Verifier {
    expected: [u8; 32],
    rejected: Arc<AtomicBool>,
}

impl ServerCertVerifier for PinnedSha256Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let digest = Sha256::digest(end_entity.as_ref());
        if bool::from(digest.as_slice().ct_eq(&self.expected)) {
            Ok(ServerCertVerified::assertion())
        } else {
            self.rejected.store(true, Ordering::SeqCst);
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        #[allow(deprecated)]
        let algs = rustls::crypto::ring::default_provider().signature_verification_algorithms;
        rustls::crypto::verify_tls12_signature(message, cert, dss, &algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        #[allow(deprecated)]
        let algs = rustls::crypto::ring::default_provider().signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(message, cert, dss, &algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        #[allow(deprecated)]
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn load_ca_file_roots(path: &str) -> Result<RootCertStore, &'static str> {
    let p = Path::new(path);
    let meta = fs::metadata(p).map_err(|_| "config")?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_CA_FILE_BYTES {
        return Err("config");
    }
    let raw = fs::read(p).map_err(|_| "config")?;
    let mut store = RootCertStore::empty();
    let mut added = 0usize;
    if let Ok(text) = std::str::from_utf8(&raw)
        && text.contains("-----BEGIN CERTIFICATE-----")
    {
        let mut in_cert = false;
        let mut b64 = String::new();
        for line in text.lines() {
            let l = line.trim();
            if l == "-----BEGIN CERTIFICATE-----" {
                in_cert = true;
                b64.clear();
            } else if l == "-----END CERTIFICATE-----" {
                if in_cert {
                    if let Ok(der) = base64::engine::general_purpose::STANDARD.decode(&b64)
                        && store.add(CertificateDer::from(der)).is_ok()
                    {
                        added += 1;
                    }
                    in_cert = false;
                    b64.clear();
                }
            } else if in_cert {
                b64.push_str(l);
            }
        }
    }
    if added == 0 {
        // Fallback: single DER certificate
        store
            .add(CertificateDer::from(raw))
            .map_err(|_| "config")?;
        added = 1;
    }
    if added == 0 {
        Err("config")
    } else {
        Ok(store)
    }
}

pub fn build_mqtt_tls_connector(
    pinned_fp: Option<&str>,
    ca_file: Option<&str>,
) -> Result<(TlsConnector, Arc<AtomicBool>), &'static str> {
    let rejected = Arc::new(AtomicBool::new(false));
    if let Some(fp) = pinned_fp {
        let bytes = hex::decode(fp).map_err(|_| "config")?;
        let expected: [u8; 32] = bytes.try_into().map_err(|_| "config")?;
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verifier = Arc::new(PinnedSha256Verifier {
            expected,
            rejected: Arc::clone(&rejected),
        });
        let cfg = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|_| "tls")?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();
        return Ok((TlsConnector::from(Arc::new(cfg)), rejected));
    }
    if let Some(ca) = ca_file {
        let roots = load_ca_file_roots(ca)?;
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cfg = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|_| "tls")?
            .with_root_certificates(roots)
            .with_no_client_auth();
        return Ok((TlsConnector::from(Arc::new(cfg)), rejected));
    }
    let conn = system_tls_connector().map_err(|_| "tls")?;
    Ok((conn, rejected))
}

// ---------------------------------------------------------------------------
// Unified Async Byte Transport (TCP, TLS, WebSocket over TCP/TLS)
// ---------------------------------------------------------------------------

trait AsyncStream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> AsyncStream for T {}

enum Transport {
    Raw(Box<dyn AsyncStream>),
    Ws(Box<WsByteAdapter>),
}

struct WsByteAdapter {
    ws: tokio_tungstenite::WebSocketStream<Box<dyn AsyncStream>>,
    read_buf: VecDeque<u8>,
}

impl WsByteAdapter {
    async fn read_chunk(&mut self, dst: &mut Vec<u8>) -> std::io::Result<usize> {
        if !self.read_buf.is_empty() {
            let n = self.read_buf.len();
            dst.extend(self.read_buf.drain(..));
            return Ok(n);
        }
        loop {
            match self.ws.next().await {
                Some(Ok(WsMessage::Binary(data))) => {
                    if !data.is_empty() {
                        dst.extend_from_slice(&data);
                        return Ok(data.len());
                    }
                }
                Some(Ok(WsMessage::Ping(p))) => {
                    let _ = self.ws.send(WsMessage::Pong(p)).await;
                }
                Some(Ok(WsMessage::Pong(_))) => {}
                Some(Ok(WsMessage::Close(_))) | None => {
                    return Ok(0);
                }
                Some(Ok(_)) => {}
                Some(Err(e)) => {
                    return Err(std::io::Error::other(e.to_string()));
                }
            }
        }
    }

    async fn write_packet(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.ws
            .send(WsMessage::Binary(data.to_vec().into()))
            .await
            .map_err(|e| std::io::Error::other(e.to_string()))
    }

    async fn close_graceful(&mut self) {
        let _ = self.ws.close(None).await;
    }
}

impl Transport {
    /// Cancel-safe chunk read appending bytes into `dst` (never discards buffered data on drop).
    async fn read_chunk(&mut self, dst: &mut Vec<u8>) -> std::io::Result<usize> {
        match self {
            Transport::Raw(s) => {
                let mut tmp = [0u8; 4096];
                let n = s.read(&mut tmp).await?;
                if n > 0 {
                    dst.extend_from_slice(&tmp[..n]);
                }
                Ok(n)
            }
            Transport::Ws(w) => w.read_chunk(dst).await,
        }
    }

    async fn write_all_flush(&mut self, data: &[u8]) -> std::io::Result<()> {
        match self {
            Transport::Raw(s) => {
                s.write_all(data).await?;
                s.flush().await
            }
            Transport::Ws(w) => w.write_packet(data).await,
        }
    }

    async fn close(&mut self) {
        match self {
            Transport::Raw(s) => {
                let _ = s.shutdown().await;
            }
            Transport::Ws(w) => w.close_graceful().await,
        }
    }
}

// ---------------------------------------------------------------------------
// Pure-Rust MQTT 3.1.1 Packet Codec
// ---------------------------------------------------------------------------

fn encode_remaining_len(mut len: usize, out: &mut Vec<u8>) {
    loop {
        let mut byte = (len % 128) as u8;
        len /= 128;
        if len > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if len == 0 {
            break;
        }
    }
}

fn push_mqtt_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    out.extend_from_slice(&(b.len() as u16).to_be_bytes());
    out.extend_from_slice(b);
}

fn push_mqtt_bytes(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&(b.len() as u16).to_be_bytes());
    out.extend_from_slice(b);
}

fn build_connect_packet(cfg: &MqttConfig, client_id: &str) -> Vec<u8> {
    let mut vh_payload = Vec::with_capacity(128);
    // Protocol Name "MQTT", Level 4 (3.1.1)
    push_mqtt_str(&mut vh_payload, "MQTT");
    vh_payload.push(4);

    let mut flags: u8 = 0;
    if cfg.clean_session {
        flags |= 0x02;
    }
    if cfg.will_topic.is_some() {
        flags |= 0x04;
        flags |= (cfg.will_qos.min(2)) << 3;
        if cfg.will_retain {
            flags |= 0x20;
        }
    }
    if cfg.username.is_some() {
        flags |= 0x80;
        if cfg.password.is_some() {
            flags |= 0x40;
        }
    }
    vh_payload.push(flags);
    vh_payload.extend_from_slice(&cfg.keep_alive_sec.to_be_bytes());

    push_mqtt_str(&mut vh_payload, client_id);
    if let Some(ref wt) = cfg.will_topic {
        push_mqtt_str(&mut vh_payload, wt);
        push_mqtt_bytes(&mut vh_payload, cfg.will_payload.as_deref().unwrap_or("").as_bytes());
    }
    if let Some(ref u) = cfg.username {
        push_mqtt_str(&mut vh_payload, u);
        if let Some(ref p) = cfg.password {
            push_mqtt_bytes(&mut vh_payload, p.as_bytes());
        }
    }

    let mut pkt = Vec::with_capacity(5 + vh_payload.len());
    pkt.push(0x10); // CONNECT
    encode_remaining_len(vh_payload.len(), &mut pkt);
    pkt.extend_from_slice(&vh_payload);
    pkt
}

fn build_subscribe_packet(pid: u16, topics: &[String]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&pid.to_be_bytes());
    for t in topics {
        push_mqtt_str(&mut body, t);
        body.push(0); // QoS 0
    }
    let mut pkt = Vec::with_capacity(5 + body.len());
    pkt.push(0x82); // SUBSCRIBE
    encode_remaining_len(body.len(), &mut pkt);
    pkt.extend_from_slice(&body);
    pkt
}

fn build_unsubscribe_packet(pid: u16, topics: &[String]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&pid.to_be_bytes());
    for t in topics {
        push_mqtt_str(&mut body, t);
    }
    let mut pkt = Vec::with_capacity(5 + body.len());
    pkt.push(0xA2); // UNSUBSCRIBE
    encode_remaining_len(body.len(), &mut pkt);
    pkt.extend_from_slice(&body);
    pkt
}

fn build_publish_packet(topic: &str, payload: &[u8], qos: u8, retain: bool, pid: Option<u16>) -> Vec<u8> {
    let mut body = Vec::with_capacity(topic.len() + payload.len() + 4);
    push_mqtt_str(&mut body, topic);
    if qos > 0
        && let Some(id) = pid
    {
        body.extend_from_slice(&id.to_be_bytes());
    }
    body.extend_from_slice(payload);

    let mut hdr = 0x30 | ((qos.min(2)) << 1);
    if retain {
        hdr |= 0x01;
    }
    let mut pkt = Vec::with_capacity(5 + body.len());
    pkt.push(hdr);
    encode_remaining_len(body.len(), &mut pkt);
    pkt.extend_from_slice(&body);
    pkt
}

fn build_ack_packet(pkt_type_hdr: u8, pid: u16) -> [u8; 4] {
    let b = pid.to_be_bytes();
    [pkt_type_hdr, 2, b[0], b[1]]
}

#[derive(Debug)]
struct RawPacket {
    header: u8,
    body: Vec<u8>,
}

fn try_parse_mqtt_packet(buf: &mut Vec<u8>) -> Result<Option<RawPacket>, &'static str> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let header = buf[0];
    let mut mult: usize = 1;
    let mut rem_len: usize = 0;
    let mut idx: usize = 1;
    loop {
        if idx >= buf.len() {
            return Ok(None);
        }
        let b = buf[idx];
        idx += 1;
        rem_len += ((b & 0x7f) as usize) * mult;
        if rem_len > MAX_MQTT_PACKET {
            return Err("protocol");
        }
        if (b & 0x80) == 0 {
            break;
        }
        if idx >= 5 {
            return Err("protocol");
        }
        mult *= 128;
    }
    if buf.len() < idx + rem_len {
        return Ok(None);
    }
    let body = buf[idx..idx + rem_len].to_vec();
    buf.drain(..idx + rem_len);
    Ok(Some(RawPacket { header, body }))
}

/// Cancel-safe MQTT packet reader backed by a persistent caller buffer.
async fn read_mqtt_packet_buf(
    t: &mut Transport,
    rx_buf: &mut Vec<u8>,
) -> Result<RawPacket, &'static str> {
    loop {
        if let Some(pkt) = try_parse_mqtt_packet(rx_buf)? {
            return Ok(pkt);
        }
        let n = t.read_chunk(rx_buf).await.map_err(|_| "other")?;
        if n == 0 {
            return Err("other");
        }
    }
}

async fn read_mqtt_packet(t: &mut Transport) -> Result<RawPacket, &'static str> {
    let mut buf = Vec::new();
    read_mqtt_packet_buf(t, &mut buf).await
}

fn parse_publish_packet(pkt: &RawPacket) -> Option<(String, Vec<u8>, u8, Option<u16>)> {
    let qos = (pkt.header >> 1) & 0x03;
    if pkt.body.len() < 2 {
        return None;
    }
    let tlen = u16::from_be_bytes([pkt.body[0], pkt.body[1]]) as usize;
    if 2 + tlen > pkt.body.len() {
        return None;
    }
    let topic = std::str::from_utf8(&pkt.body[2..2 + tlen]).ok()?.to_string();
    let mut off = 2 + tlen;
    let pid = if qos > 0 {
        if off + 2 > pkt.body.len() {
            return None;
        }
        let id = u16::from_be_bytes([pkt.body[off], pkt.body[off + 1]]);
        off += 2;
        Some(id)
    } else {
        None
    };
    Some((topic, pkt.body[off..].to_vec(), qos, pid))
}

fn classify_connect_io(e: &std::io::Error) -> &'static str {
    use std::io::ErrorKind;
    match e.kind() {
        ErrorKind::ConnectionRefused => "refused",
        ErrorKind::TimedOut | ErrorKind::WouldBlock => "timeout",
        _ => {
            let s = e.to_string().to_ascii_lowercase();
            if s.contains("certificate") || s.contains("tls") || s.contains("handshake") {
                "tls"
            } else if s.contains("refused") {
                "refused"
            } else if s.contains("timed out") {
                "timeout"
            } else if s.contains("dns") || s.contains("lookup") || s.contains("nodename") {
                "dns"
            } else {
                "other"
            }
        }
    }
}

async fn open_mqtt_transport(
    cfg: &MqttConfig,
    id_suffix: &str,
) -> Result<Transport, &'static str> {
    let Some(host) = clean_host(cfg.host.as_deref()) else {
        return Err("config");
    };
    let tls_pair = if cfg.tls {
        Some(build_mqtt_tls_connector(
            cfg.pinned_fingerprint.as_deref(),
            cfg.ca_file.as_deref(),
        )?)
    } else {
        None
    };

    let addrs: Vec<std::net::SocketAddr> =
        tokio::time::timeout(CONNECT_TIMEOUT, tokio::net::lookup_host((host.as_str(), cfg.port)))
            .await
            .map_err(|_| "timeout")?
            .map_err(|_| "dns")?
            .collect();
    if addrs.is_empty() {
        return Err("dns");
    }

    let mut tcp_opt = None;
    let mut last_err = "refused";
    for sa in addrs {
        match tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(sa)).await {
            Ok(Ok(s)) => {
                let _ = s.set_nodelay(true);
                tcp_opt = Some(s);
                break;
            }
            Ok(Err(e)) => last_err = classify_connect_io(&e),
            Err(_) => last_err = "timeout",
        }
    }
    let tcp = tcp_opt.ok_or(last_err)?;

    let stream: Box<dyn AsyncStream> = if let Some((connector, rejected)) = tls_pair {
        let sni = ServerName::try_from(host.clone()).map_err(|_| "tls")?;
        let tls = tokio::time::timeout(CONNECT_TIMEOUT, connector.connect(sni, tcp))
            .await
            .map_err(|_| "timeout")?
            .map_err(|_| {
                if rejected.load(Ordering::SeqCst) {
                    "tls"
                } else {
                    "tls"
                }
            })?;
        Box::new(tls)
    } else {
        Box::new(tcp)
    };

    let mut transport = if cfg.transport == "websocket" {
        let scheme = if cfg.tls { "wss" } else { "ws" };
        let host_fmt = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.clone()
        };
        let uri = format!("{scheme}://{host_fmt}:{}{}", cfg.port, cfg.web_socket_path);
        let mut req = uri.into_client_request().map_err(|_| "config")?;
        req.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            WsHeaderValue::from_static("mqtt"),
        );
        let (ws, _) = tokio::time::timeout(
            CONNECT_TIMEOUT,
            tokio_tungstenite::client_async(req, stream),
        )
        .await
        .map_err(|_| "timeout")?
        .map_err(|_| "protocol")?;
        Transport::Ws(Box::new(WsByteAdapter {
            ws,
            read_buf: VecDeque::new(),
        }))
    } else {
        Transport::Raw(stream)
    };

    // Send MQTT 3.1.1 CONNECT and await CONNACK
    let cid = cfg.effective_client_id(id_suffix);
    let conn_pkt = build_connect_packet(cfg, &cid);
    tokio::time::timeout(CONNECT_TIMEOUT, transport.write_all_flush(&conn_pkt))
        .await
        .map_err(|_| "timeout")?
        .map_err(|e| classify_connect_io(&e))?;

    let ack = tokio::time::timeout(CONNECT_TIMEOUT, read_mqtt_packet(&mut transport))
        .await
        .map_err(|_| "timeout")??;
    if (ack.header >> 4) != 2 || ack.body.len() < 2 {
        return Err("protocol");
    }
    match ack.body[1] {
        0 => Ok(transport),
        4 | 5 => Err("auth"),
        3 => Err("other"),
        _ => Err("protocol"),
    }
}

// ---------------------------------------------------------------------------
// MQTT Topic Matcher & Feed Value Extraction (`MqttFeed.cs`)
// ---------------------------------------------------------------------------

pub fn mqtt_topic_matches(topic: &str, filter: &str) -> bool {
    if filter.is_empty() || topic.is_empty() {
        return false;
    }
    // MQTT 3.1.1 Section 4.7.2: wildcards at root never match $-prefixed broker topics
    if topic.starts_with('$') && (filter.starts_with('#') || filter.starts_with('+')) {
        return false;
    }
    let t_parts: Vec<&str> = topic.split('/').collect();
    let f_parts: Vec<&str> = filter.split('/').collect();
    let mut ti = 0usize;
    let mut fi = 0usize;
    while fi < f_parts.len() {
        let f = f_parts[fi];
        if f == "#" {
            return true;
        }
        if ti >= t_parts.len() {
            return false;
        }
        if f != "+" && f != t_parts[ti] {
            return false;
        }
        ti += 1;
        fi += 1;
    }
    if ti == t_parts.len() {
        return true;
    }
    // `a/b/#` matches `a/b`
    fi == f_parts.len() && false
}

fn parse_push_primitive(text: &str) -> Value {
    if text == "true" {
        return Value::Bool(true);
    }
    if text == "false" {
        return Value::Bool(false);
    }
    if let Ok(n) = text.parse::<f64>()
        && n.is_finite()
    {
        if let Ok(i) = text.parse::<i64>() {
            return json!(i);
        }
        if let Some(num) = serde_json::Number::from_f64(n) {
            return Value::Number(num);
        }
    }
    Value::String(text.to_string())
}

pub fn extract_feed_value(sub: &MqttSubscription, payload: &[u8]) -> Option<Value> {
    if payload.len() > MAX_PUSH_BYTES {
        return None;
    }
    let text = std::str::from_utf8(payload).ok()?.trim();
    if text.is_empty() {
        return None;
    }

    let extracted = if let Some(ref field) = sub.field {
        let root: Value = serde_json::from_str(text).ok()?;
        let mut cur = &root;
        for part in field.split('.') {
            match cur {
                Value::Object(map) => {
                    cur = map.get(part)?;
                }
                Value::Array(arr) => {
                    let idx = part.parse::<usize>().ok()?;
                    cur = arr.get(idx)?;
                }
                _ => return None,
            }
        }
        if cur.is_null() {
            return None;
        }
        cur.clone()
    } else if (text.starts_with('{') || text.starts_with('['))
        && let Ok(parsed) = serde_json::from_str::<Value>(text)
    {
        parsed
    } else {
        parse_push_primitive(text)
    };

    if let Some(ref unit) = sub.unit
        && matches!(extracted, Value::Number(_) | Value::String(_))
    {
        Some(json!({ "value": extracted, "unit": unit }))
    } else {
        Some(extracted)
    }
}

struct FeedSlot {
    last_written: Instant,
    waiting: Option<Value>,
}

struct MqttFeed {
    subs: Vec<MqttSubscription>,
    push: Arc<PushStore>,
    slots: HashMap<String, FeedSlot>,
    stopped: bool,
}

impl MqttFeed {
    fn new(subs: Vec<MqttSubscription>, push: Arc<PushStore>) -> Self {
        Self {
            subs,
            push,
            slots: HashMap::new(),
            stopped: false,
        }
    }

    fn ingest(&mut self, topic: &str, payload: &[u8]) {
        if self.stopped {
            return;
        }
        let now = Instant::now();
        for sub in &self.subs {
            if !mqtt_topic_matches(topic, &sub.topic) {
                continue;
            }
            let Some(val) = extract_feed_value(sub, payload) else {
                continue;
            };
            match self.slots.get_mut(&sub.key) {
                None => {
                    let _ = self.push.set(&sub.key, val, None);
                    self.slots.insert(
                        sub.key.clone(),
                        FeedSlot {
                            last_written: now,
                            waiting: None,
                        },
                    );
                }
                Some(slot) => {
                    if now.saturating_duration_since(slot.last_written).as_millis()
                        >= FEED_INTERVAL_MS
                    {
                        let _ = self.push.set(&sub.key, val, None);
                        slot.last_written = now;
                        slot.waiting = None;
                    } else {
                        slot.waiting = Some(val);
                    }
                }
            }
        }
    }

    fn flush(&mut self, all: bool) {
        if self.stopped {
            return;
        }
        let now = Instant::now();
        for (key, slot) in &mut self.slots {
            if slot.waiting.is_none() {
                continue;
            }
            if all
                || now.saturating_duration_since(slot.last_written).as_millis()
                    >= FEED_INTERVAL_MS
            {
                if let Some(v) = slot.waiting.take() {
                    let _ = self.push.set(key, v, None);
                    slot.last_written = now;
                }
            }
        }
    }

    fn stop(&mut self) {
        self.stopped = true;
    }
}

// ---------------------------------------------------------------------------
// Action Validation, Slider Clamping, Rate Limiter (`MqttActions.cs`)
// ---------------------------------------------------------------------------

pub fn clamp_slider_value(range: &ShortcutRange, raw: &str) -> Option<String> {
    static NUM_RE: OnceLock<Regex> = OnceLock::new();
    let re = NUM_RE.get_or_init(|| Regex::new(r"^-?[0-9]{1,15}(\.[0-9]{1,12})?$").unwrap());
    let trimmed = raw.trim();
    if !re.is_match(trimmed) {
        return None;
    }
    let parsed: f64 = trimmed.parse().ok()?;
    if !parsed.is_finite() {
        return None;
    }
    let clamped = parsed.clamp(range.min, range.max);
    let mut snapped = if range.step > 0.0 {
        let steps = ((clamped - range.min) / range.step).round();
        let mut s = range.min + steps * range.step;
        if s > range.max + 1e-9 {
            s -= range.step;
        }
        s.clamp(range.min, range.max)
    } else {
        clamped
    };
    snapped = (snapped * 1_000_000.0).round() / 1_000_000.0;
    if snapped == 0.0 {
        return Some("0".to_string());
    }
    let formatted = format!("{snapped:.6}");
    let trimmed_num = formatted.trim_end_matches('0').trim_end_matches('.');
    if trimmed_num == "-0" || trimmed_num.is_empty() {
        Some("0".to_string())
    } else {
        Some(trimmed_num.to_string())
    }
}

fn data_is_on(val: &Value) -> bool {
    let inner = match val {
        Value::Object(m) => m.get("value").unwrap_or(val),
        _ => val,
    };
    match inner {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => {
            let t = s.trim();
            !t.is_empty()
                && !matches!(
                    t.to_ascii_lowercase().as_str(),
                    "0" | "false" | "off" | "no"
                )
        }
        _ => false,
    }
}

fn find_mqtt_widget_options(
    cfg: &serde_json::Map<String, Value>,
    device_id: Option<&str>,
    widget: Option<&str>,
) -> Option<serde_json::Map<String, Value>> {
    let raw = widget?.trim();
    let (page_id, widget_id) = raw.split_once('/')?;
    if page_id.is_empty() || widget_id.is_empty() {
        return None;
    }
    let pages = cfg.get("pages")?.as_array()?;
    let selected: Option<HashSet<&str>> = device_id
        .filter(|d| !d.is_empty())
        .and_then(|dev| {
            cfg.get("phones")?.as_array()?.iter().find(|p| {
                p.get("id").and_then(Value::as_str) == Some(dev)
            })
        })
        .and_then(|p| p.get("pages").and_then(Value::as_array))
        .map(|arr| arr.iter().filter_map(Value::as_str).collect::<HashSet<_>>())
        .filter(|set| {
            pages.iter().any(|p| {
                p.get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| set.contains(id))
            })
        });

    let page = pages.iter().find(|p| {
        let pid = p.get("id").and_then(Value::as_str).unwrap_or("");
        pid == page_id
            && p.get("enabled").and_then(Value::as_bool) != Some(false)
            && selected.as_ref().is_none_or(|s| s.contains(pid))
    })?;

    for w in page.get("widgets")?.as_array()? {
        let wid = w.get("id").and_then(Value::as_str).unwrap_or("");
        let wt = w.get("type").and_then(Value::as_str).unwrap_or("");
        if wid == widget_id && wt == "mqtt" {
            return Some(
                w.get("options")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        if wt == "stack"
            && let Some(raw_children) = w
                .get("options")
                .and_then(|o| o.get("widgets"))
                .and_then(Value::as_str)
            && let Ok(Value::Array(children)) = serde_json::from_str::<Value>(raw_children)
        {
            for child in children {
                let cid = child.get("id").and_then(Value::as_str).unwrap_or("");
                let ctype = child.get("type").and_then(Value::as_str).unwrap_or("");
                let c_enabled = child.get("enabled").and_then(Value::as_bool) != Some(false);
                if c_enabled && ctype == "mqtt" && format!("{wid}:{cid}") == widget_id {
                    return Some(
                        child
                            .get("options")
                            .and_then(Value::as_object)
                            .cloned()
                            .unwrap_or_default(),
                    );
                }
            }
        }
    }
    None
}

struct RateGate {
    hits: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl RateGate {
    fn new() -> Self {
        Self {
            hits: Mutex::new(HashMap::new()),
        }
    }

    fn try_take(&self, key: &str) -> bool {
        let now = Instant::now();
        let mut g = self.hits.lock().unwrap_or_else(|e| e.into_inner());
        if g.len() > 32 {
            g.retain(|_, q| {
                q.back()
                    .is_some_and(|t| now.saturating_duration_since(*t).as_millis() < RATE_WINDOW_MS)
            });
        }
        let q = g.entry(key.to_string()).or_default();
        while q
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t).as_millis() >= RATE_WINDOW_MS)
        {
            q.pop_front();
        }
        if q.len() >= RATE_MAX {
            return false;
        }
        q.push_back(now);
        true
    }
}

// ---------------------------------------------------------------------------
// Live MqttService (Background Connection + Publish Channel + Test)
// ---------------------------------------------------------------------------

struct PublishReq {
    topic: String,
    payload: Vec<u8>,
    qos: u8,
    retain: bool,
    reply: oneshot::Sender<Result<(), &'static str>>,
}

struct LiveHandle {
    signature: String,
    tx: mpsc::Sender<PublishReq>,
}

struct MqttShared {
    state: String,
    error_kind: Option<String>,
    live: Option<LiveHandle>,
    prev_session_topics: HashMap<String, HashSet<String>>,
}

pub struct MqttService {
    cfg: Arc<ConfigStore>,
    push: Arc<PushStore>,
    shared: Mutex<MqttShared>,
    last_message_at: AtomicI64,
    test_gate: Arc<Semaphore>,
    rate_gate: RateGate,
}

impl MqttService {
    pub fn new(cfg: Arc<ConfigStore>, push: Arc<PushStore>) -> Self {
        Self {
            cfg,
            push,
            shared: Mutex::new(MqttShared {
                state: "off".to_string(),
                error_kind: None,
                live: None,
                prev_session_topics: HashMap::new(),
            }),
            last_message_at: AtomicI64::new(0),
            test_gate: Arc::new(Semaphore::new(1)),
            rate_gate: RateGate::new(),
        }
    }

    /// `GET /api/mqtt/status` (`Program.cs`).
    pub fn status(&self) -> MqttStatus {
        let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let last = self.last_message_at.load(Ordering::Relaxed);
        MqttStatus {
            state: g.state.clone(),
            last_message_at: if last > 0 { Some(last) } else { None },
            error_kind: g.error_kind.clone(),
        }
    }

    /// `POST /api/mqtt/test` (local-only, `Program.cs:1043`).
    pub async fn test_connection(&self, sent_obj: &serde_json::Map<String, Value>) -> MqttTestResult {
        let (live, _) = self.cfg.get_cached();
        let stored = read_mqtt_config(&live);
        let cfg = config_for_test(sent_obj, &stored);
        if cfg.host.is_none() {
            return MqttTestResult {
                ok: false,
                error_kind: Some("config".to_string()),
            };
        }
        let Ok(_permit) = self.test_gate.clone().acquire_owned().await else {
            return MqttTestResult {
                ok: false,
                error_kind: Some("other".to_string()),
            };
        };
        match open_mqtt_transport(&cfg, "-test").await {
            Ok(mut t) => {
                let _ = tokio::time::timeout(DISCONNECT_TIMEOUT, t.write_all_flush(&[0xE0, 0x00]))
                    .await;
                let _ = tokio::time::timeout(DISCONNECT_TIMEOUT, t.close()).await;
                MqttTestResult {
                    ok: true,
                    error_kind: None,
                }
            }
            Err(kind) => MqttTestResult {
                ok: false,
                error_kind: Some(kind.to_string()),
            },
        }
    }

    /// `POST /api/mqtt/action/{id}?widget=...&value=...` (`MqttActions.cs`).
    pub async fn run_action(
        &self,
        id: &str,
        device_id: Option<&str>,
        widget: Option<&str>,
        value: Option<&str>,
    ) -> Result<(), (u16, &'static str, &'static str)> {
        let (live, _) = self.cfg.get_cached();
        let cfg = read_mqtt_config(&live);

        // 1) Widget & action allowlist check
        let Some(opts) = find_mqtt_widget_options(&live, device_id, widget) else {
            return Err((
                403,
                "not-allowed",
                "This action is not on an MQTT widget that may control it.",
            ));
        };
        let control_on = opts.get("control").and_then(Value::as_bool) == Some(true);
        let listed = opts
            .get("actions")
            .and_then(Value::as_str)
            .is_some_and(|s| s.split(',').map(str::trim).any(|a| a == id));
        let action = cfg.actions.iter().find(|a| a.id == id);
        if !control_on || !listed || action.is_none() {
            return Err((
                403,
                "not-allowed",
                "This action is not on an MQTT widget that may control it.",
            ));
        }
        let action = action.unwrap();

        // 2) Payload resolution
        let payload_str = match action.kind.as_str() {
            "slider" => {
                let Some(raw_v) = value else {
                    return Err((400, "value", "This action needs a value."));
                };
                let Some(ref range) = action.range else {
                    return Err((400, "value", "This action needs a value."));
                };
                let Some(clamped) = clamp_slider_value(range, raw_v) else {
                    return Err((
                        400,
                        "value",
                        "The value must be a plain number, such as 37 or -2.5.",
                    ));
                };
                action.payload.replace("{value}", &clamped)
            }
            "toggle" => {
                if value.is_some() {
                    return Err((400, "value", "This action takes no value."));
                }
                let Some(ref sk) = action.state_key else {
                    return Err((409, "state-unknown", "The state of this toggle is not known yet."));
                };
                let Some(item) = self.push.get(sk) else {
                    return Err((409, "state-unknown", "The state of this toggle is not known yet."));
                };
                if data_is_on(&item.data) {
                    action.payload_off.clone().unwrap_or_default()
                } else {
                    action.payload.clone()
                }
            }
            _ => {
                if value.is_some() {
                    return Err((400, "value", "This action takes no value."));
                }
                action.payload.clone()
            }
        };

        // 3) Rate limiting (4/sec per action id)
        if !self.rate_gate.try_take(&format!("mqtt:{id}")) {
            return Err((429, "rate", "At most 4 messages a second for one action."));
        }

        // 4) Publish through live connection if connected & signature matches
        let cur_sig = cfg.connection_signature();
        let tx_opt = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.live
                .as_ref()
                .filter(|h| h.signature == cur_sig)
                .map(|h| h.tx.clone())
        };
        let Some(tx) = tx_opt else {
            return Err((409, "not-connected", "MQTT is not connected."));
        };

        let (reply_tx, reply_rx) = oneshot::channel();
        let req = PublishReq {
            topic: action.topic.clone(),
            payload: payload_str.into_bytes(),
            qos: action.qos,
            retain: action.retain,
            reply: reply_tx,
        };
        if tx.try_send(req).is_err() {
            return Err((409, "not-connected", "MQTT is not connected."));
        }
        match tokio::time::timeout(CONNECT_TIMEOUT, reply_rx).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err("not-connected"))) => Err((409, "not-connected", "MQTT is not connected.")),
            _ => Err((502, "refused", "The broker did not take the message.")),
        }
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let mut wait = FIRST_WAIT;
            loop {
                if *shutdown.borrow() {
                    break;
                }
                let cfg = {
                    let (live, _) = me.cfg.get_cached();
                    read_mqtt_config(&live)
                };
                if !cfg.configured() {
                    wait = FIRST_WAIT;
                    me.last_message_at.store(0, Ordering::Relaxed);
                    {
                        let mut g = me.shared.lock().unwrap_or_else(|e| e.into_inner());
                        g.state = "off".to_string();
                        g.error_kind = None;
                        g.live = None;
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                        _ = shutdown.changed() => { break; }
                    }
                    continue;
                }

                let sig = cfg.connection_signature();
                me.last_message_at.store(0, Ordering::Relaxed);
                {
                    let mut g = me.shared.lock().unwrap_or_else(|e| e.into_inner());
                    g.state = "connecting".to_string();
                    g.error_kind = None;
                    g.live = None;
                }

                let started = Instant::now();
                let outcome = me.run_session(&cfg, &sig, &mut shutdown).await;
                if *shutdown.borrow() {
                    break;
                }
                match outcome {
                    SessionExit::ConfigChanged => {
                        wait = FIRST_WAIT;
                        continue;
                    }
                    SessionExit::Error(kind, stable) => {
                        if stable || started.elapsed() >= STABLE_AFTER {
                            wait = FIRST_WAIT;
                        }
                        {
                            let mut g = me.shared.lock().unwrap_or_else(|e| e.into_inner());
                            g.state = "error".to_string();
                            g.error_kind = Some(kind.to_string());
                            g.live = None;
                        }
                        // Interruptible backoff polling config every 500ms
                        let pause_until = Instant::now() + wait;
                        let mut changed = false;
                        while Instant::now() < pause_until {
                            if *shutdown.borrow() {
                                break;
                            }
                            let cur_sig = {
                                let (live, _) = me.cfg.get_cached();
                                read_mqtt_config(&live).connection_signature()
                            };
                            if cur_sig != sig {
                                changed = true;
                                break;
                            }
                            tokio::select! {
                                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                                _ = shutdown.changed() => { break; }
                            }
                        }
                        if changed {
                            wait = FIRST_WAIT;
                        } else {
                            wait = (wait * 2).min(MAX_WAIT);
                        }
                    }
                }
            }
        });
    }

    async fn run_session(
        &self,
        cfg: &MqttConfig,
        sig: &str,
        shutdown: &mut watch::Receiver<bool>,
    ) -> SessionExit {
        let mut transport = match open_mqtt_transport(cfg, "").await {
            Ok(t) => t,
            Err(kind) => return SessionExit::Error(kind, false),
        };

        let mut next_pid: u16 = 1;
        let alloc_pid = |p: &mut u16| -> u16 {
            let id = *p;
            *p = p.wrapping_add(1);
            if *p == 0 {
                *p = 1;
            }
            id
        };

        // Persistent session: unsubscribe removed topics from previous run
        let session_key = cfg.session_key();
        let current_topics: HashSet<String> = cfg
            .subscriptions
            .iter()
            .map(|s| s.topic.clone())
            .collect();
        let mut rx_buf = Vec::with_capacity(8192);
        let mut early_publishes: Vec<RawPacket> = Vec::new();
        if !cfg.clean_session {
            let to_unsub: Vec<String> = {
                let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                g.prev_session_topics
                    .get(&session_key)
                    .map(|prev| prev.difference(&current_topics).cloned().collect())
                    .unwrap_or_default()
            };
            if !to_unsub.is_empty() {
                let pid = alloc_pid(&mut next_pid);
                let pkt = build_unsubscribe_packet(pid, &to_unsub);
                if tokio::time::timeout(CONNECT_TIMEOUT, transport.write_all_flush(&pkt))
                    .await
                    .is_ok_and(|r| r.is_ok())
                {
                    let _ = tokio::time::timeout(CONNECT_TIMEOUT, async {
                        while let Ok(p) = read_mqtt_packet_buf(&mut transport, &mut rx_buf).await {
                            match p.header >> 4 {
                                11 => break,
                                3 => early_publishes.push(p),
                                _ => {}
                            }
                        }
                    })
                    .await;
                }
            }
        }

        // Subscribe to all distinct topics at QoS 0
        let distinct_topics: Vec<String> = {
            let mut seen = HashSet::new();
            let mut v = Vec::new();
            for s in &cfg.subscriptions {
                if seen.insert(s.topic.clone()) {
                    v.push(s.topic.clone());
                }
            }
            v
        };
        if !distinct_topics.is_empty() {
            let pid = alloc_pid(&mut next_pid);
            let sub_pkt = build_subscribe_packet(pid, &distinct_topics);
            if tokio::time::timeout(CONNECT_TIMEOUT, transport.write_all_flush(&sub_pkt))
                .await
                .is_err()
            {
                let _ = transport.close().await;
                return SessionExit::Error("timeout", false);
            }
            // Wait for SUBACK while preserving early/retained PUBLISH packets and checking 0x80 refusal
            let sub_ok = tokio::time::timeout(CONNECT_TIMEOUT, async {
                loop {
                    let pkt = read_mqtt_packet_buf(&mut transport, &mut rx_buf).await?;
                    match pkt.header >> 4 {
                        9 => {
                            if pkt.body.len() >= 2 && pkt.body[2..].contains(&0x80) {
                                return Err("refused");
                            }
                            return Ok::<(), &'static str>(());
                        }
                        3 => early_publishes.push(pkt),
                        _ => {}
                    }
                }
            })
            .await;
            match sub_ok {
                Ok(Ok(())) => {}
                Ok(Err(ek)) => {
                    let _ = transport.close().await;
                    return SessionExit::Error(ek, false);
                }
                Err(_) => {
                    let _ = transport.close().await;
                    return SessionExit::Error("timeout", false);
                }
            }
        }

        if !cfg.clean_session {
            let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.prev_session_topics.insert(session_key, current_topics);
        }

        let (pub_tx, mut pub_rx) = mpsc::channel::<PublishReq>(32);
        {
            let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.state = "connected".to_string();
            g.error_kind = None;
            g.live = Some(LiveHandle {
                signature: sig.to_string(),
                tx: pub_tx,
            });
        }

        let connected_at = Instant::now();
        let mut feed = MqttFeed::new(cfg.subscriptions.clone(), Arc::clone(&self.push));
        for pkt in early_publishes {
            if let Some((topic, payload, qos, pid)) = parse_publish_packet(&pkt) {
                self.last_message_at.store(now_epoch_ms(), Ordering::Relaxed);
                feed.ingest(&topic, &payload);
                if qos == 1 && let Some(id) = pid {
                    let _ = transport.write_all_flush(&build_ack_packet(0x40, id)).await;
                }
            }
        }
        feed.flush(false);
        let mut pending_acks: HashMap<u16, (u8, oneshot::Sender<Result<(), &'static str>>)> =
            HashMap::new();
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let keepalive = Duration::from_secs(cfg.keep_alive_sec.max(5) as u64);
        let mut last_tx = Instant::now();

        let exit_reason = loop {
            tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break SessionExit::ConfigChanged;
                    }
                }
                _ = tick.tick() => {
                    feed.flush(false);
                    let cur_sig = {
                        let (live, _) = self.cfg.get_cached();
                        read_mqtt_config(&live).connection_signature()
                    };
                    if cur_sig != sig {
                        break SessionExit::ConfigChanged;
                    }
                    if last_tx.elapsed() >= keepalive / 2 {
                        if transport.write_all_flush(&[0xC0, 0x00]).await.is_err() {
                            break SessionExit::Error("other", connected_at.elapsed() >= STABLE_AFTER);
                        }
                        last_tx = Instant::now();
                    }
                }
                Some(req) = pub_rx.recv() => {
                    let pid = if req.qos > 0 { Some(alloc_pid(&mut next_pid)) } else { None };
                    let pkt = build_publish_packet(&req.topic, &req.payload, req.qos, req.retain, pid);
                    if transport.write_all_flush(&pkt).await.is_err() {
                        let _ = req.reply.send(Err("refused"));
                        break SessionExit::Error("other", connected_at.elapsed() >= STABLE_AFTER);
                    }
                    last_tx = Instant::now();
                    match (req.qos, pid) {
                        (0, _) => {
                            let _ = req.reply.send(Ok(()));
                        }
                        (q, Some(id)) => {
                            pending_acks.insert(id, (q, req.reply));
                        }
                        _ => {
                            let _ = req.reply.send(Ok(()));
                        }
                    }
                }
                pkt_res = read_mqtt_packet_buf(&mut transport, &mut rx_buf) => {
                    match pkt_res {
                        Ok(pkt) => {
                            match pkt.header >> 4 {
                                3 => {
                                    // Incoming PUBLISH
                                    if let Some((topic, payload, qos, pid)) = parse_publish_packet(&pkt) {
                                        self.last_message_at.store(now_epoch_ms(), Ordering::Relaxed);
                                        feed.ingest(&topic, &payload);
                                        if qos == 1 && let Some(id) = pid {
                                            let _ = transport.write_all_flush(&build_ack_packet(0x40, id)).await;
                                        } else if qos == 2 && let Some(id) = pid {
                                            let _ = transport.write_all_flush(&build_ack_packet(0x50, id)).await;
                                        }
                                    }
                                }
                                4 => {
                                    // PUBACK (QoS 1)
                                    if pkt.body.len() >= 2 {
                                        let id = u16::from_be_bytes([pkt.body[0], pkt.body[1]]);
                                        if let Some((_, ch)) = pending_acks.remove(&id) {
                                            let _ = ch.send(Ok(()));
                                        }
                                    }
                                }
                                5 => {
                                    // PUBREC (QoS 2) -> send PUBREL
                                    if pkt.body.len() >= 2 {
                                        let id = u16::from_be_bytes([pkt.body[0], pkt.body[1]]);
                                        let _ = transport.write_all_flush(&build_ack_packet(0x62, id)).await;
                                        last_tx = Instant::now();
                                    }
                                }
                                6 => {
                                    // Incoming PUBREL -> send PUBCOMP
                                    if pkt.body.len() >= 2 {
                                        let id = u16::from_be_bytes([pkt.body[0], pkt.body[1]]);
                                        let _ = transport.write_all_flush(&build_ack_packet(0x70, id)).await;
                                    }
                                }
                                7 => {
                                    // PUBCOMP (QoS 2 complete)
                                    if pkt.body.len() >= 2 {
                                        let id = u16::from_be_bytes([pkt.body[0], pkt.body[1]]);
                                        if let Some((_, ch)) = pending_acks.remove(&id) {
                                            let _ = ch.send(Ok(()));
                                        }
                                    }
                                }
                                13 => {} // PINGRESP
                                _ => {}
                            }
                        }
                        Err(kind) => {
                            break SessionExit::Error(kind, connected_at.elapsed() >= STABLE_AFTER);
                        }
                    }
                }
            }
        };

        // Immediately clear live handle so no publish targets a closing socket
        {
            let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.live = None;
        }
        for (_, (_, ch)) in pending_acks.drain() {
            let _ = ch.send(Err("not-connected"));
        }
        if matches!(exit_reason, SessionExit::Error(_, _)) {
            feed.flush(true);
        }
        feed.stop();
        let _ = tokio::time::timeout(DISCONNECT_TIMEOUT, transport.write_all_flush(&[0xE0, 0x00]))
            .await;
        let _ = tokio::time::timeout(DISCONNECT_TIMEOUT, transport.close()).await;
        exit_reason
    }
}

enum SessionExit {
    ConfigChanged,
    Error(&'static str, bool),
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn matches_mqtt_topics_extracts_feed_values_and_clamps_sliders() {
        assert!(mqtt_topic_matches("home/office/temp", "home/+/temp"));
        assert!(mqtt_topic_matches("home/office/desk/temp", "home/#"));
        assert!(!mqtt_topic_matches("$SYS/broker/load", "#"));
        assert!(!mqtt_topic_matches("$SYS/broker/load", "+/broker/load"));
        assert!(mqtt_topic_matches("$SYS/broker/load", "$SYS/+/load"));

        let sub_field = MqttSubscription {
            topic: "sensors/#".into(),
            key: "temp".into(),
            field: Some("readings.0.c".into()),
            unit: Some("°C".into()),
        };
        let v = extract_feed_value(&sub_field, br#"{"readings":[{"c":23.5}]}"#).unwrap();
        assert_eq!(v, json!({"value": 23.5, "unit": "°C"}));

        let sub_raw = MqttSubscription {
            topic: "flag".into(),
            key: "flag".into(),
            field: None,
            unit: Some("u".into()),
        };
        // Booleans are NOT wrapped with unit
        assert_eq!(extract_feed_value(&sub_raw, b"true"), Some(json!(true)));
        assert_eq!(extract_feed_value(&sub_raw, b"   "), None);

        let r = ShortcutRange {
            min: 0.0,
            max: 100.0,
            step: 5.0,
        };
        assert_eq!(clamp_slider_value(&r, "37").as_deref(), Some("35"));
        assert_eq!(clamp_slider_value(&r, "999").as_deref(), Some("100"));
        assert_eq!(clamp_slider_value(&r, "1e5"), None);
    }

    #[tokio::test]
    async fn live_mock_mqtt_broker_handles_connect_subscribe_ingest_and_qos1_action() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let received_pub = Arc::new(Mutex::new(None::<(String, String)>));
        let rec_clone = Arc::clone(&received_pub);

        let broker = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            let mut tr = Transport::Raw(Box::new(sock));
            // 1) Expect CONNECT
            let conn = read_mqtt_packet(&mut tr).await.unwrap();
            assert_eq!(conn.header >> 4, 1);
            // Send CONNACK (accepted)
            tr.write_all_flush(&[0x20, 0x02, 0x00, 0x00]).await.unwrap();
            // 2) Expect SUBSCRIBE
            let sub = read_mqtt_packet(&mut tr).await.unwrap();
            assert_eq!(sub.header >> 4, 8);
            let pid = u16::from_be_bytes([sub.body[0], sub.body[1]]);
            tr.write_all_flush(&[0x90, 0x03, (pid >> 8) as u8, pid as u8, 0x00])
                .await
                .unwrap();
            // 3) Push an incoming PUBLISH QoS 0 to the client
            let push_pkt = build_publish_packet("lab/temp", br#"{"c":24.2}"#, 0, false, None);
            tr.write_all_flush(&push_pkt).await.unwrap();
            // 4) Expect outgoing QoS 1 PUBLISH from client action
            let pub_pkt = read_mqtt_packet(&mut tr).await.unwrap();
            assert_eq!(pub_pkt.header >> 4, 3);
            let (t, payload, qos, pub_pid) = parse_publish_packet(&pub_pkt).unwrap();
            assert_eq!(qos, 1);
            *rec_clone.lock().unwrap() =
                Some((t, String::from_utf8(payload).unwrap()));
            tr.write_all_flush(&build_ack_packet(0x40, pub_pid.unwrap()))
                .await
                .unwrap();
            // Keep socket open briefly until test finishes
            tokio::time::sleep(Duration::from_millis(200)).await;
        });

        let dir = std::env::temp_dir().join(format!("pb-mqtt-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        let data_path = dir.join("data.json");
        fs::write(
            &cfg_path,
            json!({
                "mqtt": {
                    "enabled": true,
                    "host": "127.0.0.1",
                    "port": port,
                    "subscriptions": [{"topic": "lab/temp", "key": "lab.temp", "field": "c", "unit": "°C"}],
                    "actions": [{"id": "fan", "name": "Fan", "kind": "slider", "topic": "lab/fan/set", "payload": "{\"pct\":{value}}", "range": {"min": 0, "max": 100, "step": 10}, "qos": 1}]
                },
                "pages": [{
                    "id": "p1",
                    "enabled": true,
                    "widgets": [{"id": "w1", "type": "mqtt", "options": {"control": true, "actions": "fan"}}]
                }]
            })
            .to_string(),
        )
        .unwrap();

        let store = Arc::new(ConfigStore::new(cfg_path));
        let push = PushStore::new(data_path);
        let svc = Arc::new(MqttService::new(store, push.clone()));
        let (tx, rx) = watch::channel(false);
        svc.spawn(rx);

        // Wait for connection & feed ingestion
        for _ in 0..40 {
            if svc.status().state == "connected" && push.get("lab.temp").is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(svc.status().state, "connected");
        let item = push.get("lab.temp").expect("ingested mqtt temp");
        assert_eq!(item.data, json!({"value": 24.2, "unit": "°C"}));

        // Fire QoS 1 slider action
        svc.run_action("fan", None, Some("p1/w1"), Some("64"))
            .await
            .expect("mqtt slider action");
        assert_eq!(
            *received_pub.lock().unwrap(),
            Some(("lab/fan/set".to_string(), "{\"pct\":60}".to_string()))
        );

        let _ = tx.send(true);
        let _ = broker.await;
        let _ = fs::remove_dir_all(&dir);
    }
}
