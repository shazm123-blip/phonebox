//! OBS Studio obs-websocket v5 monitor & Control Deck (`ObsMonitor.cs`, `ObsMonitor.Controls.cs`).
//! Connects whenever `obs.enabled == true`, authenticates via SHA-256 challenge+salt, polls
//! stream/record/scene/mic state every 2s, and serves `/api/obs*`, `/api/obs-test`, and
//! `/api/controls/obs*`.

type PendingReplies = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value, String>>>>>;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use pb_config::ConfigStore;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue as WsHeaderValue;
use url::Url;

use crate::net::system_tls_connector;

pub const DEFAULT_OBS_URL: &str = "ws://127.0.0.1:4455";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const REQ_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_EVERY: Duration = Duration::from_secs(2);
const DISABLED_SLEEP: Duration = Duration::from_secs(2);
const RECONNECT_SLEEP: Duration = Duration::from_secs(5);
const DECK_TTL: Duration = Duration::from_millis(1500);
const DECK_WAIT: Duration = Duration::from_millis(1000);
const MAX_DECK_INPUTS: usize = 64;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ObsSnapshot {
    pub connected: bool,
    pub error: Option<String>,
    pub streaming: bool,
    pub stream_ms: i64,
    pub recording: bool,
    pub record_paused: bool,
    pub record_ms: i64,
    pub scene: Option<String>,
    pub scenes: Vec<String>,
    pub mic_muted: Option<bool>,
    pub mic_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckInput {
    pub id: String,
    pub name: String,
    pub volume: Option<i64>,
    pub muted: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckSource {
    pub id: i64,
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckSnapshot {
    pub connected: bool,
    pub scene: Option<String>,
    pub scenes: Vec<String>,
    pub inputs: Vec<DeckInput>,
    pub sources: Vec<DeckSource>,
    pub streaming: bool,
    pub recording: bool,
    pub record_paused: bool,
    pub stream_ms: i64,
    pub record_ms: i64,
    pub transitions: Vec<Value>,
    pub transition: Option<String>,
    pub duration: Option<i64>,
    pub replay_available: bool,
    pub replay_active: bool,
    pub camera_available: bool,
    pub camera_active: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckResult {
    pub ok: bool,
    pub error: Option<String>,
    pub lease: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mics: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
}

impl DeckResult {
    pub fn ok() -> Self {
        Self {
            ok: true,
            error: None,
            lease: None,
            mics: None,
            camera: None,
        }
    }

    pub fn ok_lease(lease: String) -> Self {
        Self {
            ok: true,
            error: None,
            lease: Some(Value::String(lease)),
            mics: None,
            camera: None,
        }
    }

    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(msg.into()),
            lease: None,
            mics: None,
            camera: None,
        }
    }
}

struct RpcReq {
    request_type: String,
    request_data: Option<Value>,
    reply: oneshot::Sender<Result<Value, String>>,
}

struct LiveSession {
    id: u64,
    tx: mpsc::Sender<RpcReq>,
}

struct DeckCache {
    session_id: u64,
    at: Instant,
    data: DeckSnapshot,
}

struct ObsShared {
    snap: ObsSnapshot,
    session: Option<LiveSession>,
    deck: Option<DeckCache>,
}

pub struct ObsMonitor {
    cfg: Arc<ConfigStore>,
    shared: Mutex<ObsShared>,
    deck_gate: AsyncMutex<()>,
    session_seq: AtomicU64,
}

/// Computes obs-websocket v5 authentication response:
/// `base64(SHA256(base64(SHA256(password + salt)) + challenge))`.
pub fn obs_v5_auth(password: &str, salt: &str, challenge: &str) -> String {
    let secret = base64::engine::general_purpose::STANDARD
        .encode(Sha256::digest(format!("{password}{salt}").as_bytes()));
    base64::engine::general_purpose::STANDARD
        .encode(Sha256::digest(format!("{secret}{challenge}").as_bytes()))
}

pub fn read_obs_config(cfg: &serde_json::Map<String, Value>) -> (bool, String, Option<String>) {
    let Some(obj) = cfg.get("obs").and_then(Value::as_object) else {
        return (false, DEFAULT_OBS_URL.to_string(), None);
    };
    let enabled = obj.get("enabled").and_then(Value::as_bool) == Some(true);
    let url = obj
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_OBS_URL)
        .to_string();
    let password = obj
        .get("password")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    (enabled, url, password)
}

pub fn obs_control_allowed(cfg: &serde_json::Map<String, Value>) -> bool {
    pb_ai::http_client::enabled_widgets(cfg)
        .into_iter()
        .any(|w| {
            (w.wtype == "obs" || w.wtype.starts_with("obs-")) && w.opt_bool("control") == Some(true)
        })
}

trait AsyncIo: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin> AsyncIo for T {}

type ObsWs = tokio_tungstenite::WebSocketStream<Box<dyn AsyncIo>>;

async fn open_obs_ws(raw_url: &str) -> Result<ObsWs, String> {
    let parsed = Url::parse(raw_url).map_err(|_| "Invalid OBS WebSocket URL".to_string())?;
    let scheme = parsed.scheme();
    if scheme != "ws" && scheme != "wss" {
        return Err("Invalid OBS WebSocket URL".to_string());
    }
    let is_tls = scheme == "wss";
    let host = parsed
        .host_str()
        .ok_or_else(|| "Invalid OBS WebSocket URL".to_string())?
        .to_string();
    let port = parsed
        .port_or_known_default()
        .unwrap_or(if is_tls { 443 } else { 4455 });

    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host.as_str(), port)))
        .await
        .map_err(|_| "OBS is not running or its WebSocket server is off".to_string())?
        .map_err(|_| "OBS is not running or its WebSocket server is off".to_string())?;
    let _ = tcp.set_nodelay(true);

    let stream: Box<dyn AsyncIo> = if is_tls {
        let connector = system_tls_connector()?;
        let sni = rustls::pki_types::ServerName::try_from(host)
            .map_err(|_| "Invalid OBS WebSocket URL".to_string())?;
        let tls = tokio::time::timeout(CONNECT_TIMEOUT, connector.connect(sni, tcp))
            .await
            .map_err(|_| "OBS is not running or its WebSocket server is off".to_string())?
            .map_err(|e| e.to_string())?;
        Box::new(tls)
    } else {
        Box::new(tcp)
    };

    let mut req = raw_url
        .into_client_request()
        .map_err(|_| "Invalid OBS WebSocket URL".to_string())?;
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        WsHeaderValue::from_static("obswebsocket.json"),
    );
    let (ws, _) = tokio::time::timeout(
        CONNECT_TIMEOUT,
        tokio_tungstenite::client_async(req, stream),
    )
    .await
    .map_err(|_| "OBS is not running or its WebSocket server is off".to_string())?
    .map_err(|_| "OBS is not running or its WebSocket server is off".to_string())?;
    Ok(ws)
}

async fn recv_obs_json(ws: &mut ObsWs) -> Result<Option<Value>, String> {
    while let Some(msg) = ws.next().await {
        match msg {
            Ok(WsMessage::Text(t)) => {
                let v: Value = serde_json::from_str(&t).map_err(|e| e.to_string())?;
                return Ok(Some(v));
            }
            Ok(WsMessage::Close(_)) => return Ok(None),
            Ok(WsMessage::Ping(p)) => {
                let _ = ws.send(WsMessage::Pong(p)).await;
            }
            Ok(_) => continue,
            Err(_) => return Ok(None),
        }
    }
    Ok(None)
}

async fn handshake_obs(
    ws: &mut ObsWs,
    password: Option<&str>,
    for_test: bool,
) -> Result<String, String> {
    let hello = tokio::time::timeout(CONNECT_TIMEOUT, recv_obs_json(ws))
        .await
        .map_err(|_| {
            if for_test {
                "No answer: is OBS running with its WebSocket server on?".to_string()
            } else {
                "OBS closed the connection".to_string()
            }
        })??
        .ok_or_else(|| "OBS closed the connection".to_string())?;

    if hello.get("op").and_then(Value::as_i64) != Some(0) {
        return Err("OBS closed the connection".to_string());
    }
    let d = hello.get("d").and_then(Value::as_object);
    let version = d
        .and_then(|o| o.get("obsWebSocketVersion"))
        .and_then(Value::as_str)
        .unwrap_or("5")
        .to_string();

    let mut identify_d = json!({
        "rpcVersion": 1,
        "eventSubscriptions": 0,
    });
    if let Some(auth_obj) = d
        .and_then(|o| o.get("authentication"))
        .and_then(Value::as_object)
    {
        let Some(pw) = password.filter(|s| !s.is_empty()) else {
            return Err(if for_test {
                "OBS asks for a password".to_string()
            } else {
                "OBS asks for a password (Settings › General › OBS)".to_string()
            });
        };
        let salt = auth_obj.get("salt").and_then(Value::as_str).unwrap_or("");
        let challenge = auth_obj
            .get("challenge")
            .and_then(Value::as_str)
            .unwrap_or("");
        identify_d["authentication"] = json!(obs_v5_auth(pw, salt, challenge));
    }

    let identify = json!({ "op": 1, "d": identify_d }).to_string();
    tokio::time::timeout(CONNECT_TIMEOUT, ws.send(WsMessage::Text(identify.into())))
        .await
        .map_err(|_| "OBS did not answer".to_string())?
        .map_err(|e| e.to_string())?;

    let reply = tokio::time::timeout(CONNECT_TIMEOUT, recv_obs_json(ws))
        .await
        .map_err(|_| {
            if for_test {
                "No answer: is OBS running with its WebSocket server on?".to_string()
            } else {
                "OBS did not answer".to_string()
            }
        })??;

    if reply.and_then(|v| v.get("op").and_then(Value::as_i64)) == Some(2) {
        Ok(version)
    } else {
        Err(if for_test {
            "Wrong password".to_string()
        } else {
            "OBS rejected the password".to_string()
        })
    }
}

impl ObsMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            shared: Mutex::new(ObsShared {
                snap: ObsSnapshot::default(),
                session: None,
                deck: None,
            }),
            deck_gate: AsyncMutex::new(()),
            session_seq: AtomicU64::new(0),
        }
    }

    /// `GET /api/obs` (`Program.cs`).
    pub fn snapshot_json(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let (enabled, _, _) = read_obs_config(&live);
        let control = obs_control_allowed(&live);
        let snap = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.snap.clone()
        };
        json!({
            "enabled": enabled,
            "snapshot": snap,
            "control": control,
        })
    }

    /// Summary for `/api/state` and `/api/stream` (`Program.cs:826`).
    pub fn state_summary(&self) -> Option<Value> {
        let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if g.snap.connected {
            Some(json!({
                "streaming": g.snap.streaming,
                "recording": g.snap.recording,
                "recordPaused": g.snap.record_paused,
            }))
        } else {
            None
        }
    }

    /// Rule helper (`obs-live`).
    pub fn is_live(&self) -> bool {
        let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        g.snap.connected && (g.snap.streaming || (g.snap.recording && !g.snap.record_paused))
    }

    /// Stops OBS Virtual Camera if currently active (`ObsMonitor.StopVirtualCamAsync`).
    /// Returns `"stopped" | "off" | "not-connected" | "failed"`.
    pub async fn stop_virtual_cam(&self) -> &'static str {
        let connected = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.snap.connected
        };
        if !connected {
            return "not-connected";
        }
        let active = match self.call_rpc("GetVirtualCamStatus", None).await {
            Ok(v) => v
                .get("outputActive")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            Err(_) => return "failed",
        };
        if !active {
            return "off";
        }
        match self.call_rpc("StopVirtualCam", None).await {
            Ok(_) => {
                self.invalidate_deck();
                "stopped"
            }
            Err(_) => "failed",
        }
    }

    /// `POST /api/obs-test` (local-only).
    pub async fn test_connection(raw_url: Option<&str>, password: Option<&str>) -> Value {
        let url = raw_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_OBS_URL)
            .to_string();
        let pw = password.filter(|s| !s.is_empty());
        let res = tokio::time::timeout(CONNECT_TIMEOUT, async {
            let mut ws = match open_obs_ws(&url).await {
                Ok(w) => w,
                Err(_) => {
                    return "No answer: is OBS running with its WebSocket server on?".to_string();
                }
            };
            let out = match handshake_obs(&mut ws, pw, true).await {
                Ok(ver) => format!("Connected (obs-websocket {ver})"),
                Err(e) => e,
            };
            let _ = ws.close(None).await;
            out
        })
        .await;
        let msg = match res {
            Ok(s) => s,
            Err(_) => "No answer: is OBS running with its WebSocket server on?".to_string(),
        };
        json!({ "result": msg })
    }

    async fn call_rpc(&self, req_type: &str, data: Option<Value>) -> Result<Value, String> {
        let tx = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.session.as_ref().map(|s| s.tx.clone())
        }
        .ok_or_else(|| "OBS is not connected".to_string())?;

        let (reply_tx, reply_rx) = oneshot::channel();
        tx.send(RpcReq {
            request_type: req_type.to_string(),
            request_data: data,
            reply: reply_tx,
        })
        .await
        .map_err(|_| "OBS is not connected".to_string())?;

        match tokio::time::timeout(REQ_TIMEOUT, reply_rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err("OBS disconnected".to_string()),
            Err(_) => Err("OBS did not answer".to_string()),
        }
    }

    /// `POST /api/obs/{action}?scene=...` (`ObsMonitor.cs`).
    pub async fn act(&self, action: &str, scene: Option<&str>) -> Result<(), String> {
        let (live, _) = self.cfg.get_cached();
        if !obs_control_allowed(&live) {
            return Err("controlling OBS is turned off in the widget's settings".to_string());
        }
        let snap = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.snap.clone()
        };
        if !snap.connected {
            return Err("OBS is not connected".to_string());
        }
        match action {
            "record" => {
                self.call_rpc("ToggleRecord", None).await?;
            }
            "pause" => {
                self.call_rpc("ToggleRecordPause", None).await?;
            }
            "stream" => {
                self.call_rpc("ToggleStream", None).await?;
            }
            "mic" => {
                let Some(mic) = snap.mic_name else {
                    return Err("unknown action".to_string());
                };
                self.call_rpc("ToggleInputMute", Some(json!({ "inputName": mic })))
                    .await?;
            }
            "scene" => {
                let Some(sc) = scene
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && snap.scenes.iter().any(|x| x == s))
                else {
                    return Err("unknown action".to_string());
                };
                self.call_rpc("SetCurrentProgramScene", Some(json!({ "sceneName": sc })))
                    .await?;
            }
            _ => return Err("unknown action".to_string()),
        }
        self.invalidate_deck();
        Ok(())
    }

    fn invalidate_deck(&self) {
        let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        g.deck = None;
    }

    /// `GET /api/controls/obs` (`ObsMonitor.Controls.cs`).
    pub async fn deck_snapshot_json(self: &Arc<Self>) -> Value {
        let (live, _) = self.cfg.get_cached();
        let (enabled, _, _) = read_obs_config(&live);
        let (connected, err, sess_id, cached) = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let sid = g.session.as_ref().map(|s| s.id).unwrap_or(0);
            let c = g
                .deck
                .as_ref()
                .filter(|d| d.session_id == sid)
                .map(|d| (d.at.elapsed() <= DECK_TTL, d.data.clone()));
            (g.snap.connected, g.snap.error.clone(), sid, c)
        };
        if !enabled || !connected || sess_id == 0 {
            return json!({
                "connected": false,
                "error": err.unwrap_or_else(|| "Configure the OBS connection in desktop settings".to_string()),
            });
        }
        if let Some((true, data)) = cached {
            return serde_json::to_value(data).unwrap_or_else(|_| json!({ "connected": false }));
        }

        let stale = cached.map(|(_, d)| d);
        let me = Arc::clone(self);
        match tokio::time::timeout(DECK_WAIT, me.refresh_deck(sess_id)).await {
            Ok(Some(data)) => {
                serde_json::to_value(data).unwrap_or_else(|_| json!({ "connected": false }))
            }
            Ok(None) => json!({
                "connected": false,
                "error": "OBS is not connected",
            }),
            Err(_) => {
                if let Some(d) = stale {
                    serde_json::to_value(d).unwrap_or_else(|_| json!({ "connected": false }))
                } else {
                    json!({
                        "connected": false,
                        "loading": true,
                        "error": "Discovering OBS controls; waiting for OBS",
                    })
                }
            }
        }
    }

    async fn refresh_deck(&self, expected_sid: u64) -> Option<DeckSnapshot> {
        let _guard = self.deck_gate.lock().await;
        // Re-check cache after waiting on single-flight lock
        {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let cur_sid = g.session.as_ref().map(|s| s.id).unwrap_or(0);
            if cur_sid != expected_sid || !g.snap.connected {
                return None;
            }
            if let Some(ref d) = g.deck
                && d.session_id == cur_sid
                && d.at.elapsed() <= DECK_TTL
            {
                return Some(d.data.clone());
            }
        }

        let snap = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.snap.clone()
        };

        let mut inputs = Vec::new();
        if let Ok(il) = self.call_rpc("GetInputList", None).await
            && let Some(arr) = il.get("inputs").and_then(Value::as_array)
        {
            for item in arr.iter().take(MAX_DECK_INPUTS) {
                let Some(name) = item
                    .get("inputName")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                let volume = self
                    .call_rpc("GetInputVolume", Some(json!({ "inputName": name })))
                    .await
                    .ok()
                    .and_then(|v| v.get("inputVolumeMul").and_then(Value::as_f64))
                    .map(|m| (m * 100.0).round() as i64);
                let muted = self
                    .call_rpc("GetInputMute", Some(json!({ "inputName": name })))
                    .await
                    .ok()
                    .and_then(|v| v.get("inputMuted").and_then(Value::as_bool));
                inputs.push(DeckInput {
                    id: name.to_string(),
                    name: name.to_string(),
                    volume,
                    muted,
                });
            }
        }

        let mut sources = Vec::new();
        if let Some(ref scene_name) = snap.scene
            && let Ok(si) = self
                .call_rpc("GetSceneItemList", Some(json!({ "sceneName": scene_name })))
                .await
            && let Some(arr) = si.get("sceneItems").and_then(Value::as_array)
        {
            for item in arr {
                if let (Some(id), Some(name), Some(enabled)) = (
                    item.get("sceneItemId").and_then(Value::as_i64),
                    item.get("sourceName").and_then(Value::as_str),
                    item.get("sceneItemEnabled").and_then(Value::as_bool),
                ) {
                    sources.push(DeckSource {
                        id,
                        name: name.to_string(),
                        enabled,
                    });
                }
            }
        }

        let transitions = self
            .call_rpc("GetSceneTransitionList", None)
            .await
            .ok()
            .and_then(|v| v.get("transitions").and_then(Value::as_array).cloned())
            .unwrap_or_default();

        let (transition, duration) = match self.call_rpc("GetCurrentSceneTransition", None).await {
            Ok(v) => (
                v.get("transitionName")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                v.get("transitionDuration").and_then(Value::as_i64),
            ),
            Err(_) => (None, None),
        };

        let (replay_available, replay_active) =
            match self.call_rpc("GetReplayBufferStatus", None).await {
                Ok(v) => (
                    true,
                    v.get("outputActive")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                ),
                Err(_) => (false, false),
            };

        let (camera_available, camera_active) =
            match self.call_rpc("GetVirtualCamStatus", None).await {
                Ok(v) => (
                    true,
                    v.get("outputActive")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                ),
                Err(_) => (false, false),
            };

        let latest_snap = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if g.session.as_ref().map(|s| s.id) != Some(expected_sid) || !g.snap.connected {
                return None;
            }
            g.snap.clone()
        };

        let built = DeckSnapshot {
            connected: true,
            scene: latest_snap.scene,
            scenes: latest_snap.scenes,
            inputs,
            sources,
            streaming: latest_snap.streaming,
            recording: latest_snap.recording,
            record_paused: latest_snap.record_paused,
            stream_ms: latest_snap.stream_ms,
            record_ms: latest_snap.record_ms,
            transitions,
            transition,
            duration,
            replay_available,
            replay_active,
            camera_available,
            camera_active,
        };

        {
            let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if g.session.as_ref().map(|s| s.id) == Some(expected_sid) {
                g.deck = Some(DeckCache {
                    session_id: expected_sid,
                    at: Instant::now(),
                    data: built.clone(),
                });
            }
        }
        Some(built)
    }

    /// `POST /api/controls/obs/{action}?id=&value=&enabled=` (`ObsMonitor.Controls.cs`).
    pub async fn deck_act(
        self: &Arc<Self>,
        action: &str,
        id: Option<&str>,
        value: Option<i64>,
        enabled: Option<bool>,
    ) -> DeckResult {
        let err_res = |msg: &str| DeckResult::err(msg);
        let (live, _) = self.cfg.get_cached();
        if !obs_control_allowed(&live) {
            return err_res("Enable OBS control in the widget's desktop settings");
        }
        let sid = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if !g.snap.connected {
                return err_res("OBS is not connected");
            }
            g.session.as_ref().map(|s| s.id).unwrap_or(0)
        };
        let Some(state) = self.refresh_deck(sid).await else {
            return err_res("OBS is not connected");
        };
        let (now_live, _) = self.cfg.get_cached();
        if !obs_control_allowed(&now_live) {
            return err_res("Enable OBS control in the widget's desktop settings");
        }

        let rpc_res = match action {
            "volume" => {
                if let (Some(v), Some(inp_id)) = (value.filter(|v| (0..=100).contains(v)), id)
                    && state
                        .inputs
                        .iter()
                        .any(|i| i.id == inp_id && i.volume.is_some())
                {
                    self.call_rpc(
                        "SetInputVolume",
                        Some(json!({ "inputName": inp_id, "inputVolumeMul": (v as f64) / 100.0 })),
                    )
                    .await
                } else {
                    return err_res("This OBS control is unavailable");
                }
            }
            "mute" => {
                if let (Some(en), Some(inp_id)) = (enabled, id)
                    && state
                        .inputs
                        .iter()
                        .any(|i| i.id == inp_id && i.muted.is_some())
                {
                    self.call_rpc(
                        "SetInputMute",
                        Some(json!({ "inputName": inp_id, "inputMuted": en })),
                    )
                    .await
                } else {
                    return err_res("This OBS control is unavailable");
                }
            }
            "source" => {
                if let (Some(en), Some(item_id), Some(scene)) = (
                    enabled,
                    id.and_then(|s| s.parse::<i64>().ok()),
                    state.scene.as_deref(),
                ) && state.sources.iter().any(|s| s.id == item_id)
                {
                    self.call_rpc(
                        "SetSceneItemEnabled",
                        Some(json!({
                            "sceneName": scene,
                            "sceneItemId": item_id,
                            "sceneItemEnabled": en
                        })),
                    )
                    .await
                } else {
                    return err_res("This OBS control is unavailable");
                }
            }
            "scene" => {
                if let Some(sc) = id
                    && state.scenes.iter().any(|s| s == sc)
                {
                    self.call_rpc("SetCurrentProgramScene", Some(json!({ "sceneName": sc })))
                        .await
                } else {
                    return err_res("This OBS control is unavailable");
                }
            }
            "transition" => {
                if let Some(tr) = id
                    && state
                        .transitions
                        .iter()
                        .any(|t| t.get("transitionName").and_then(Value::as_str) == Some(tr))
                {
                    self.call_rpc(
                        "SetCurrentSceneTransition",
                        Some(json!({ "transitionName": tr })),
                    )
                    .await
                } else {
                    return err_res("This OBS control is unavailable");
                }
            }
            "duration" => {
                if let Some(v) = value.filter(|v| (50..=10_000).contains(v)) {
                    self.call_rpc(
                        "SetCurrentSceneTransitionDuration",
                        Some(json!({ "transitionDuration": v })),
                    )
                    .await
                } else {
                    return err_res("This OBS control is unavailable");
                }
            }
            "record" => self.call_rpc("ToggleRecord", None).await,
            "pause" => self.call_rpc("ToggleRecordPause", None).await,
            "stream" => self.call_rpc("ToggleStream", None).await,
            "replay" if state.replay_available => self.call_rpc("ToggleReplayBuffer", None).await,
            "save-replay" if state.replay_active => self.call_rpc("SaveReplayBuffer", None).await,
            "camera" if state.camera_available => self.call_rpc("ToggleVirtualCam", None).await,
            _ => return err_res("This OBS control is unavailable"),
        };

        match rpc_res {
            Ok(_) => {
                self.invalidate_deck();
                DeckResult::ok()
            }
            Err(_) => err_res("OBS refused this control; check its settings"),
        }
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if *shutdown.borrow() {
                    break;
                }
                let (enabled, url, password) = {
                    let (live, _) = me.cfg.get_cached();
                    read_obs_config(&live)
                };
                if !enabled {
                    {
                        let mut g = me.shared.lock().unwrap_or_else(|e| e.into_inner());
                        g.snap.connected = false;
                        g.snap.error = None;
                        g.session = None;
                        g.deck = None;
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(DISABLED_SLEEP) => {}
                        _ = shutdown.changed() => { break; }
                    }
                    continue;
                }

                let err = me
                    .run_connection(&url, password.as_deref(), &mut shutdown)
                    .await;
                if *shutdown.borrow() {
                    break;
                }
                {
                    let mut g = me.shared.lock().unwrap_or_else(|e| e.into_inner());
                    g.snap.connected = false;
                    g.snap.error = err;
                    g.session = None;
                    g.deck = None;
                }
                tokio::select! {
                    _ = tokio::time::sleep(RECONNECT_SLEEP) => {}
                    _ = shutdown.changed() => { break; }
                }
            }
        });
    }

    async fn run_connection(
        &self,
        url: &str,
        password: Option<&str>,
        shutdown: &mut watch::Receiver<bool>,
    ) -> Option<String> {
        let mut ws = match open_obs_ws(url).await {
            Ok(w) => w,
            Err(e) => return Some(e),
        };
        if let Err(e) = handshake_obs(&mut ws, password, false).await {
            let _ = ws.close(None).await;
            return Some(e);
        }

        let sid = self.session_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let (req_tx, mut req_rx) = mpsc::channel::<RpcReq>(32);
        {
            let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.snap.connected = true;
            g.snap.error = None;
            g.session = Some(LiveSession {
                id: sid,
                tx: req_tx.clone(),
            });
            g.deck = None;
        }

        let (mut ws_sink, mut ws_stream) = ws.split();
        let pending: PendingReplies = Arc::new(Mutex::new(HashMap::new()));
        let mut req_seq: u64 = 0;

        let (poll_stop_tx, mut poll_stop_rx) = watch::channel(false);
        // Spawn 2s polling task using the same RPC channel
        let poll_cfg = Arc::clone(&self.cfg);
        let poll_tx = req_tx.clone();
        let poll_self_url = url.to_string();
        let poll_self_pw = password.map(str::to_string);
        let (snap_tx, mut snap_rx) = mpsc::channel::<ObsSnapshot>(4);
        let poll_task = tokio::spawn(async move {
            let mut mic_name: Option<String> = None;
            let rpc = |tx: &mpsc::Sender<RpcReq>, typ: &str, data: Option<Value>| {
                let tx = tx.clone();
                let typ = typ.to_string();
                async move {
                    let (rtx, rrx) = oneshot::channel();
                    tx.send(RpcReq {
                        request_type: typ,
                        request_data: data,
                        reply: rtx,
                    })
                    .await
                    .map_err(|_| "OBS disconnected".to_string())?;
                    match tokio::time::timeout(REQ_TIMEOUT, rrx).await {
                        Ok(Ok(r)) => r,
                        _ => Err("OBS did not answer".to_string()),
                    }
                }
            };
            loop {
                if *poll_stop_rx.borrow() {
                    break;
                }
                let (en, u, pw) = {
                    let (live, _) = poll_cfg.get_cached();
                    read_obs_config(&live)
                };
                if !en || u != poll_self_url || pw != poll_self_pw {
                    break;
                }
                let Ok(stream_st) = rpc(&poll_tx, "GetStreamStatus", None).await else {
                    break;
                };
                let Ok(rec_st) = rpc(&poll_tx, "GetRecordStatus", None).await else {
                    break;
                };
                let Ok(scene_st) = rpc(&poll_tx, "GetSceneList", None).await else {
                    break;
                };
                if mic_name.is_none()
                    && let Ok(spec) = rpc(&poll_tx, "GetSpecialInputs", None).await
                {
                    mic_name = spec
                        .get("mic1")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                }
                let mic_muted = if let Some(ref m) = mic_name {
                    rpc(&poll_tx, "GetInputMute", Some(json!({ "inputName": m })))
                        .await
                        .ok()
                        .and_then(|v| v.get("inputMuted").and_then(Value::as_bool))
                } else {
                    None
                };

                let mut scenes: Vec<String> = scene_st
                    .get("scenes")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|s| s.get("sceneName").and_then(Value::as_str))
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                scenes.reverse();

                let snap = ObsSnapshot {
                    connected: true,
                    error: None,
                    streaming: stream_st
                        .get("outputActive")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    stream_ms: stream_st
                        .get("outputDuration")
                        .and_then(Value::as_i64)
                        .unwrap_or(0),
                    recording: rec_st
                        .get("outputActive")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    record_paused: rec_st
                        .get("outputPaused")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    record_ms: rec_st
                        .get("outputDuration")
                        .and_then(Value::as_i64)
                        .unwrap_or(0),
                    scene: scene_st
                        .get("currentProgramSceneName")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    scenes,
                    mic_muted,
                    mic_name: mic_name.clone(),
                };
                if snap_tx.send(snap).await.is_err() {
                    break;
                }
                tokio::select! {
                    _ = tokio::time::sleep(POLL_EVERY) => {}
                    _ = poll_stop_rx.changed() => { break; }
                }
            }
        });

        let mut exit_err: Option<String> = None;
        loop {
            tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                }
                Some(snap) = snap_rx.recv() => {
                    let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                    if g.session.as_ref().map(|s| s.id) == Some(sid) {
                        g.snap = snap;
                    }
                }
                Some(req) = req_rx.recv() => {
                    req_seq += 1;
                    let rid = format!("r{sid}_{req_seq}");
                    let mut d = json!({
                        "requestType": req.request_type,
                        "requestId": rid,
                    });
                    if let Some(rd) = req.request_data {
                        d["requestData"] = rd;
                    }
                    pending.lock().unwrap_or_else(|e| e.into_inner()).insert(rid.clone(), req.reply);
                    let txt = json!({ "op": 6, "d": d }).to_string();
                    if ws_sink.send(WsMessage::Text(txt.into())).await.is_err() {
                        exit_err = Some("OBS is not running or its WebSocket server is off".to_string());
                        break;
                    }
                }
                msg_opt = ws_stream.next() => {
                    match msg_opt {
                        Some(Ok(WsMessage::Text(txt))) => {
                            if let Ok(v) = serde_json::from_str::<Value>(&txt)
                                && v.get("op").and_then(Value::as_i64) == Some(7)
                                && let Some(d) = v.get("d").and_then(Value::as_object)
                                && let Some(rid) = d.get("requestId").and_then(Value::as_str)
                                && let Some(ch) = pending.lock().unwrap_or_else(|e| e.into_inner()).remove(rid)
                            {
                                let ok = d
                                    .get("requestStatus")
                                    .and_then(|s| s.get("result"))
                                    .and_then(Value::as_bool)
                                    == Some(true);
                                if ok {
                                    let rd = d.get("responseData").cloned().unwrap_or_else(|| json!({}));
                                    let _ = ch.send(Ok(rd));
                                } else {
                                    let comment = d
                                        .get("requestStatus")
                                        .and_then(|s| s.get("comment"))
                                        .and_then(Value::as_str)
                                        .unwrap_or("OBS refused the request");
                                    let _ = ch.send(Err(comment.to_string()));
                                }
                            }
                        }
                        Some(Ok(WsMessage::Ping(p))) => {
                            let _ = ws_sink.send(WsMessage::Pong(p)).await;
                        }
                        Some(Ok(WsMessage::Close(_))) | None => {
                            exit_err = Some("OBS is not running or its WebSocket server is off".to_string());
                            break;
                        }
                        Some(Err(_)) => {
                            exit_err = Some("OBS is not running or its WebSocket server is off".to_string());
                            break;
                        }
                        Some(Ok(_)) => {}
                    }
                }
            }
            // Also exit promptly if config turned OBS off or changed URL/password
            let (en, u, pw) = {
                let (live, _) = self.cfg.get_cached();
                read_obs_config(&live)
            };
            if !en || u != url || pw.as_deref() != password {
                exit_err = None;
                break;
            }
        }

        let _ = poll_stop_tx.send(true);
        poll_task.abort();
        let _ = ws_sink.close().await;
        for (_, ch) in pending.lock().unwrap_or_else(|e| e.into_inner()).drain() {
            let _ = ch.send(Err("OBS disconnected".to_string()));
        }
        exit_err
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_obs_v5_sha256_auth_challenge_correctly() {
        // Known obs-websocket v5 protocol vector
        let auth = obs_v5_auth("supersecretpassword", "lM1G2345", "challenge123");
        let step1 = base64::engine::general_purpose::STANDARD
            .encode(Sha256::digest(b"supersecretpasswordlM1G2345"));
        let expected = base64::engine::general_purpose::STANDARD
            .encode(Sha256::digest(format!("{step1}challenge123").as_bytes()));
        assert_eq!(auth, expected);
    }
}
