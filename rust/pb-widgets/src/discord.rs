//! Discord local IPC Unix domain socket monitor, OAuth2 token persistence, voice/chat/share/
//! soundboard controllers, CDN image proxy, and widget favorites (`DiscordMonitor*.cs`,
//! `DiscordFavorites.cs`).

type OAuthTokens = (String, String, i64, Vec<String>);

type PendingReplies = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value, (i64, String)>>>>>;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pb_config::ConfigStore;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::{mpsc, oneshot, watch};

use crate::net::{CurlOptions, curl_fetch};
use crate::photos::sniff_image_and_dims;

const MAX_IPC_FRAME: usize = 1024 * 1024;
const RPC_TIMEOUT: Duration = Duration::from_secs(5);
const AUTH_TIMEOUT: Duration = Duration::from_secs(120);
const OAUTH_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_EVERY: Duration = Duration::from_secs(2);
const DISABLED_SLEEP: Duration = Duration::from_secs(2);
const MAX_NOTIFICATIONS: usize = 20;
const MAX_CHAT_MESSAGES: usize = 30;
const MAX_WATCHED_GUILDS: usize = 10;
const WATCH_TTL: Duration = Duration::from_secs(30);
const SOUNDS_MAX: usize = 300;
const SOUNDS_CACHE_TTL: Duration = Duration::from_secs(30);
const IMG_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_IMG_BYTES: usize = 512 * 1024;
const IMG_CACHE_LIMIT: usize = 8 * 1024 * 1024;
const MAX_FAVORITES_EACH: usize = 30;
const REDIRECT_URI: &str = "http://127.0.0.1";

const BASE_SCOPES: &[&str] = &[
    "rpc",
    "rpc.voice.read",
    "rpc.voice.write",
    "rpc.notifications.read",
];
const SHARE_SCOPES: &[&str] = &["rpc.screenshare.read", "rpc.screenshare.write"];
const CHAT_SCOPES: &[&str] = &["messages.read"];

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DiscordMember {
    pub id: String,
    pub name: String,
    pub muted: bool,
    pub deafened: bool,
    pub avatar: Option<String>,
    pub speaking: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DiscordChannel {
    pub id: String,
    pub name: String,
    pub guild: String,
    pub guild_id: String,
    pub guild_icon: Option<String>,
    pub people: Option<Vec<String>>,
    pub count: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordNotification {
    pub ts: i64,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DiscordSnapshot {
    pub connected: bool,
    pub error: Option<String>,
    pub user: Option<String>,
    pub muted: bool,
    pub deafened: bool,
    pub channel_id: Option<String>,
    pub channel_name: Option<String>,
    pub channel_kind: Option<String>,
    pub members: Vec<DiscordMember>,
    pub channels: Vec<DiscordChannel>,
    pub notifications: Vec<DiscordNotification>,
    pub input_mode: Option<String>,
    pub ptt_key: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordChatMessage {
    pub id: String,
    pub author: String,
    pub author_id: String,
    pub avatar: Option<String>,
    pub color: Option<String>,
    pub bot: bool,
    pub text: String,
    pub ts: i64,
    pub attachments: usize,
    pub embed: Option<String>,
    pub self_msg: bool,
    pub mention: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordSound {
    pub id: String,
    pub name: String,
    pub emoji: Option<String>,
    pub guild_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedDiscordToken {
    #[serde(rename = "ClientId")]
    client_id: String,
    #[serde(rename = "Access")]
    access: String,
    #[serde(rename = "Refresh")]
    refresh: String,
    #[serde(rename = "Expires")]
    expires: i64,
    #[serde(rename = "Scope")]
    scope: Vec<String>,
}

#[derive(Debug, Clone)]
struct TextChannelMeta {
    id: String,
    name: String,
    guild_id: String,
    guild_name: String,
}

#[derive(Debug, Clone)]
pub struct DiscordImage {
    pub data: Vec<u8>,
    pub content_type: &'static str,
}

struct IpcCmd {
    cmd: String,
    args: Value,
    evt: Option<String>,
    reply: oneshot::Sender<Result<Value, (i64, String)>>,
}

struct DiscordShared {
    snap: DiscordSnapshot,
    me_id: Option<String>,
    granted: HashSet<String>,
    declined: HashSet<String>,
    refused_creds: Option<(String, String)>,
    live_tx: Option<mpsc::Sender<IpcCmd>>,
    speaking_ids: HashSet<String>,
    // Guilds & channels
    guilds: Vec<(String, String, Option<String>)>, // (id, name, icon_hash)
    text_channels: HashMap<String, TextChannelMeta>,
    watched_guilds: HashMap<String, Instant>,
    // Chat
    chosen_channel: Option<String>, // None => follow voice channel
    chat_messages: HashMap<String, Vec<DiscordChatMessage>>,
    unread_channels: HashSet<String>,
    // Screen share
    share_active: Option<bool>,
    share_name: Option<String>,
    // Soundboard
    sounds_at: Option<Instant>,
    sounds: Vec<DiscordSound>,
    sounds_err: Option<String>,
    // CDN image cache
    img_cache: HashMap<String, DiscordImage>,
    img_bytes: usize,
}

impl DiscordShared {
    fn new() -> Self {
        Self {
            snap: DiscordSnapshot::default(),
            me_id: None,
            granted: HashSet::new(),
            declined: HashSet::new(),
            refused_creds: None,
            live_tx: None,
            speaking_ids: HashSet::new(),
            guilds: Vec::new(),
            text_channels: HashMap::new(),
            watched_guilds: HashMap::new(),
            chosen_channel: None,
            chat_messages: HashMap::new(),
            unread_channels: HashSet::new(),
            share_active: None,
            share_name: None,
            sounds_at: None,
            sounds: Vec::new(),
            sounds_err: None,
            img_cache: HashMap::new(),
            img_bytes: 0,
        }
    }
}

pub struct DiscordMonitor {
    cfg: Arc<ConfigStore>,
    token_path: PathBuf,
    shared: Mutex<DiscordShared>,
    nonce_seq: AtomicU64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DiscordCfg {
    enabled: bool,
    client_id: Option<String>,
    client_secret: Option<String>,
    allow_control: bool,
    screen_share: bool,
    chat: bool,
}

fn read_discord_cfg(cfg: &serde_json::Map<String, Value>) -> DiscordCfg {
    let Some(o) = cfg.get("discord").and_then(Value::as_object) else {
        return DiscordCfg {
            enabled: false,
            client_id: None,
            client_secret: None,
            allow_control: false,
            screen_share: false,
            chat: false,
        };
    };
    let clean = |k: &str| {
        o.get(k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    DiscordCfg {
        enabled: o.get("enabled").and_then(Value::as_bool) == Some(true),
        client_id: clean("clientId"),
        client_secret: clean("clientSecret"),
        allow_control: o.get("allowControl").and_then(Value::as_bool) == Some(true),
        screen_share: o.get("screenShare").and_then(Value::as_bool) == Some(true),
        chat: o.get("chat").and_then(Value::as_bool) == Some(true),
    }
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn now_epoch_sec() -> i64 {
    now_epoch_ms() / 1000
}

pub fn is_discord_id(s: &str) -> bool {
    (1..=24).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

pub fn is_discord_hash(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn widget_control(cfg: &serde_json::Map<String, Value>) -> bool {
    pb_ai::http_client::enabled_widgets(cfg)
        .into_iter()
        .any(|w| w.wtype == "discord" && w.opt_bool("control") == Some(true))
}

fn bar_control(cfg: &serde_json::Map<String, Value>) -> bool {
    pb_ai::http_client::enabled_widgets(cfg)
        .into_iter()
        .any(|w| w.wtype == "discord-bar" && w.opt_bool("control") == Some(true))
}

fn control_allowed(
    cfg: &serde_json::Map<String, Value>,
    dcfg: &DiscordCfg,
    action: Option<&str>,
) -> bool {
    let basic_ok = action.is_none() || matches!(action, Some("mute" | "deafen" | "leave"));
    dcfg.allow_control || widget_control(cfg) || (basic_ok && bar_control(cfg))
}

fn chat_open_control(cfg: &serde_json::Map<String, Value>) -> bool {
    widget_control(cfg)
        || pb_ai::http_client::enabled_widgets(cfg)
            .into_iter()
            .any(|w| w.wtype == "discord-chat" && w.opt_bool("control") == Some(true))
}

fn share_wanted(cfg: &serde_json::Map<String, Value>, dcfg: &DiscordCfg) -> bool {
    dcfg.enabled && dcfg.screen_share && widget_control(cfg)
}

fn share_state_wanted(cfg: &serde_json::Map<String, Value>, dcfg: &DiscordCfg) -> bool {
    dcfg.enabled && dcfg.screen_share && (widget_control(cfg) || bar_control(cfg))
}

fn chat_wanted(cfg: &serde_json::Map<String, Value>, dcfg: &DiscordCfg) -> bool {
    dcfg.enabled
        && dcfg.chat
        && pb_ai::http_client::enabled_widgets(cfg)
            .into_iter()
            .any(|w| w.wtype == "discord" || w.wtype == "discord-chat")
}

fn chat_tab_wanted(cfg: &serde_json::Map<String, Value>, dcfg: &DiscordCfg) -> bool {
    chat_wanted(cfg, dcfg)
        && pb_ai::http_client::enabled_widgets(cfg)
            .into_iter()
            .any(|w| w.wtype == "discord")
}

fn sounds_wanted(cfg: &serde_json::Map<String, Value>, dcfg: &DiscordCfg) -> bool {
    dcfg.enabled
        && pb_ai::http_client::enabled_widgets(cfg)
            .into_iter()
            .any(|w| w.wtype == "discord")
}

fn notification_text_wanted(cfg: &serde_json::Map<String, Value>) -> bool {
    pb_ai::http_client::enabled_widgets(cfg)
        .into_iter()
        .any(|w| {
            (w.wtype == "discord" && w.opt_bool("notifications") != Some(false))
                || (w.wtype == "discord-pings" && w.opt_bool("text") == Some(true))
        })
}

fn notifications_wanted(cfg: &serde_json::Map<String, Value>) -> bool {
    pb_ai::http_client::enabled_widgets(cfg)
        .into_iter()
        .any(|w| {
            (w.wtype == "discord" && w.opt_bool("notifications") != Some(false))
                || w.wtype == "discord-pings"
        })
}

// ---------------------------------------------------------------------------
// macOS Local Discord IPC Socket Discovery & Wire Framing
// ---------------------------------------------------------------------------

pub fn encode_ipc_frame(op: i32, payload: &str) -> Vec<u8> {
    let b = payload.as_bytes();
    let mut out = Vec::with_capacity(8 + b.len());
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&(b.len() as i32).to_le_bytes());
    out.extend_from_slice(b);
    out
}

async fn read_ipc_frame(s: &mut UnixStream) -> std::io::Result<(i32, Value)> {
    let mut hdr = [0u8; 8];
    s.read_exact(&mut hdr).await?;
    let op = i32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let len = i32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
    if len < 0 || (len as usize) > MAX_IPC_FRAME {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid ipc frame length",
        ));
    }
    let mut body = vec![0u8; len as usize];
    if len > 0 {
        s.read_exact(&mut body).await?;
    }
    let val = serde_json::from_slice(&body).unwrap_or(Value::Null);
    Ok((op, val))
}

fn find_macos_discord_sockets() -> Vec<PathBuf> {
    let base = std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("TMPDIR").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "/tmp".to_string());
    let dir = PathBuf::from(base);
    let my_uid = unsafe { libc::geteuid() };
    let mut found = Vec::new();
    for i in 0..10 {
        let p = dir.join(format!("discord-ipc-{i}"));
        if let Ok(meta) = fs::metadata(&p)
            && meta.uid() == my_uid
        {
            found.push(p);
        }
    }
    found
}

fn sanitize_sound_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    cleaned.trim().chars().take(32).collect()
}

fn extract_guild_icon_hash(icon_url: Option<&str>) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"/icons/\d+/([A-Za-z0-9_]{1,64})\.").unwrap());
    let u = icon_url?;
    re.captures(u)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

fn form_encode(pairs: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (i, (k, v)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push('&');
        }
        out.push_str(k);
        out.push('=');
        for b in v.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    out.push(b as char);
                }
                _ => out.push_str(&format!("%{b:02X}")),
            }
        }
    }
    out
}

fn oauth_token_exchange_sync(params: &[(&str, &str)]) -> Result<Option<OAuthTokens>, String> {
    let body = form_encode(params);
    let headers = [("Content-Type", "application/x-www-form-urlencoded")];
    let mut opts = CurlOptions::get("https://discord.com/api/oauth2/token");
    opts.method = "POST";
    opts.headers = &headers;
    opts.body = Some(body.as_bytes());
    opts.user_agent = "";
    opts.timeout = OAUTH_TIMEOUT;
    opts.connect_timeout = OAUTH_TIMEOUT;
    opts.max_body_bytes = 256 * 1024;
    let resp = curl_fetch(&opts).map_err(|e| e.to_string())?;
    if resp.status == 400 || resp.status == 401 {
        return Ok(None);
    }
    if !(200..300).contains(&resp.status) {
        return Err(format!(
            "Discord's token service answered HTTP {}",
            resp.status
        ));
    }
    let val: Value = serde_json::from_slice(&resp.body).map_err(|e| e.to_string())?;
    let access = val
        .get("access_token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let refresh = val
        .get("refresh_token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let expires_in = val
        .get("expires_in")
        .and_then(Value::as_i64)
        .unwrap_or(3600);
    let scopes: Vec<String> = val
        .get("scope")
        .and_then(Value::as_str)
        .map(|s| s.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default();
    if access.is_empty() {
        return Ok(None);
    }
    Ok(Some((
        access,
        refresh,
        now_epoch_sec() + expires_in,
        scopes,
    )))
}

fn token_file_path(config_path: &Path) -> PathBuf {
    let dir = config_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(pb_config::paths::config_dir);
    if config_path
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("discord-token.json"))
    {
        PathBuf::from(format!("{}.discord-token.json", config_path.display()))
    } else {
        dir.join("discord-token.json")
    }
}

impl DiscordMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        let token_path = token_file_path(cfg.path());
        Self {
            cfg,
            token_path,
            shared: Mutex::new(DiscordShared::new()),
            nonce_seq: AtomicU64::new(0),
        }
    }

    fn load_saved_token(&self, client_id: &str) -> Option<SavedDiscordToken> {
        let raw = fs::read_to_string(&self.token_path).ok()?;
        let tok: SavedDiscordToken = serde_json::from_str(&raw).ok()?;
        if tok.client_id == client_id && !tok.access.is_empty() {
            Some(tok)
        } else {
            None
        }
    }

    fn save_token(&self, tok: &SavedDiscordToken) {
        if let Ok(text) = serde_json::to_string_pretty(tok) {
            let _ = pb_config::paths::write_all_private(&self.token_path, text.as_bytes());
        }
    }

    async fn rpc(
        &self,
        cmd: &str,
        args: Value,
        evt: Option<&str>,
        timeout: Duration,
    ) -> Result<Value, (i64, String)> {
        let tx = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.live_tx.clone()
        }
        .ok_or_else(|| (0, "Discord is not connected".to_string()))?;

        let (rtx, rrx) = oneshot::channel();
        tx.send(IpcCmd {
            cmd: cmd.to_string(),
            args,
            evt: evt.map(str::to_string),
            reply: rtx,
        })
        .await
        .map_err(|_| (0, "Discord is not connected".to_string()))?;

        match tokio::time::timeout(timeout, rrx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err((0, "Discord is not connected".to_string())),
            Err(_) => Err((0, "Discord did not answer".to_string())),
        }
    }

    /// `GET /api/discord`.
    pub fn snapshot_json(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let dcfg = read_discord_cfg(&live);
        let text_ok = notification_text_wanted(&live);
        let ctl = control_allowed(&live, &dcfg, None);
        let join_ctl = control_allowed(&live, &dcfg, Some("join"));
        let w_ctl = widget_control(&live);
        let c_ctl = chat_open_control(&live);
        let share = share_wanted(&live, &dcfg);
        let share_st = share_state_wanted(&live, &dcfg);
        let chat = chat_wanted(&live, &dcfg);
        let chat_tab = chat_tab_wanted(&live, &dcfg);

        let (mut snap, unread) = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            (g.snap.clone(), !g.unread_channels.is_empty())
        };
        if !text_ok {
            for n in &mut snap.notifications {
                n.body.clear();
            }
        }
        json!({
            "enabled": dcfg.enabled,
            "snapshot": snap,
            "control": ctl,
            "share": share,
            "shareState": share_st,
            "joinControl": join_ctl,
            "widgetControl": w_ctl,
            "chatControl": c_ctl,
            "chat": chat,
            "chatTab": chat_tab,
            "chatUnread": chat && unread,
        })
    }

    /// `POST /api/discord/{action}?channel=...`.
    pub async fn act(&self, action: &str, channel: Option<&str>) -> Result<(), String> {
        let (live, _) = self.cfg.get_cached();
        let dcfg = read_discord_cfg(&live);
        if !control_allowed(&live, &dcfg, Some(action)) {
            return Err(
                "controlling Discord is turned off in the widget's settings and in Settings › General › Discord"
                    .to_string(),
            );
        }
        let snap = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.snap.clone()
        };
        if !snap.connected {
            return Err("Discord is not connected".to_string());
        }

        match action {
            "mute" => {
                self.rpc(
                    "SET_VOICE_SETTINGS",
                    json!({ "mute": !snap.muted }),
                    None,
                    RPC_TIMEOUT,
                )
                .await
                .map_err(|(_, m)| m)?;
            }
            "deafen" => {
                self.rpc(
                    "SET_VOICE_SETTINGS",
                    json!({ "deaf": !snap.deafened }),
                    None,
                    RPC_TIMEOUT,
                )
                .await
                .map_err(|(_, m)| m)?;
            }
            "inputmode" => {
                let Some(cur) = snap.input_mode.as_deref() else {
                    return Err("Discord has not reported its input mode yet".to_string());
                };
                let next = if cur == "PUSH_TO_TALK" {
                    "VOICE_ACTIVITY"
                } else {
                    "PUSH_TO_TALK"
                };
                self.rpc(
                    "SET_VOICE_SETTINGS",
                    json!({ "mode": { "type": next } }),
                    None,
                    RPC_TIMEOUT,
                )
                .await
                .map_err(|(_, m)| m)?;
            }
            "leave" => {
                self.rpc(
                    "SELECT_VOICE_CHANNEL",
                    json!({ "channel_id": Value::Null }),
                    None,
                    RPC_TIMEOUT,
                )
                .await
                .map_err(|(_, m)| m)?;
            }
            "join" => {
                let cid = channel.map(str::trim).unwrap_or("");
                if !snap.channels.iter().any(|c| c.id == cid) {
                    return Err("unknown channel".to_string());
                }
                self.rpc(
                    "SELECT_VOICE_CHANNEL",
                    json!({ "channel_id": cid, "force": true }),
                    None,
                    RPC_TIMEOUT,
                )
                .await
                .map_err(|(_, m)| m)?;
            }
            _ => return Err("unknown action".to_string()),
        }
        Ok(())
    }

    /// `GET /api/discord/share?apps=bool`.
    pub fn share_json(&self, include_apps: bool) -> Value {
        let (live, _) = self.cfg.get_cached();
        let dcfg = read_discord_cfg(&live);
        let sw = share_wanted(&live, &dcfg);
        let ssw = share_state_wanted(&live, &dcfg);
        if !ssw {
            return json!({ "enabled": false });
        }
        let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let has_scope = SHARE_SCOPES.iter().all(|s| g.granted.contains(*s));
        let refused = SHARE_SCOPES.iter().any(|s| g.declined.contains(*s));
        if !g.snap.connected || !has_scope {
            return json!({
                "enabled": true,
                "ready": false,
                "refused": refused,
                "error": g.snap.error,
            });
        }
        let in_call = g.snap.channel_id.is_some();
        json!({
            "enabled": true,
            "ready": true,
            "inCall": in_call,
            "active": g.share_active,
            "name": if include_apps && sw { g.share_name.clone() } else { None },
            // RunningApps() is Windows-only in PhoneBox; macOS returns [] when requested
            "apps": if include_apps && sw { Some(Vec::<Value>::new()) } else { None },
        })
    }

    /// `POST /api/discord/share/{action}?pid=...`.
    pub async fn share_act(
        &self,
        action: &str,
        pid: Option<i64>,
    ) -> Result<(), (&'static str, String)> {
        let (live, _) = self.cfg.get_cached();
        let dcfg = read_discord_cfg(&live);
        if !widget_control(&live) {
            return Err((
                "control",
                "controlling Discord is turned off in the widget's settings".to_string(),
            ));
        }
        if !share_wanted(&live, &dcfg) {
            return Err((
                "off",
                "screen sharing is turned off in Settings › General › Discord".to_string(),
            ));
        }
        let (connected, in_call, has_scope) = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            (
                g.snap.connected,
                g.snap.channel_id.is_some(),
                SHARE_SCOPES.iter().all(|s| g.granted.contains(*s)),
            )
        };
        if !connected || !has_scope {
            return Err((
                "notAllowed",
                "Discord screen sharing is not ready".to_string(),
            ));
        }
        if !in_call {
            return Err(("noCall", "Join a Discord voice channel first".to_string()));
        }
        match action {
            "stop" => {
                self.rpc("TOGGLE_SCREENSHARE", json!({}), None, RPC_TIMEOUT)
                    .await
                    .map_err(|(_, m)| ("failed", m))?;
                tokio::time::sleep(Duration::from_millis(600)).await;
                Ok(())
            }
            "pick" => {
                self.rpc("TOGGLE_SCREENSHARE", json!({}), None, RPC_TIMEOUT)
                    .await
                    .map_err(|(_, m)| ("failed", m))?;
                Ok(())
            }
            "app" => {
                let Some(p) = pid.filter(|&n| n > 0) else {
                    return Err(("gone", "That app is no longer running".to_string()));
                };
                self.rpc("TOGGLE_SCREENSHARE", json!({ "pid": p }), None, RPC_TIMEOUT)
                    .await
                    .map_err(|(_, m)| ("failed", m))?;
                Ok(())
            }
            _ => Err(("unknown", "unknown action".to_string())),
        }
    }

    /// `GET /api/discord/chat?guild=&picker=&peek=`.
    pub fn chat_json(&self, guild: Option<&str>, picker: bool, peek: bool) -> Value {
        let (live, _) = self.cfg.get_cached();
        let dcfg = read_discord_cfg(&live);
        if !chat_wanted(&live, &dcfg) {
            return json!({ "enabled": false });
        }
        let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let has_scope = g.granted.contains("messages.read");
        if !g.snap.connected || !has_scope {
            return json!({
                "enabled": true,
                "ready": false,
                "error": g.snap.error,
            });
        }
        let target_id = g
            .chosen_channel
            .clone()
            .or_else(|| g.snap.channel_id.clone());
        if !peek && let Some(ref cid) = target_id {
            g.unread_channels.remove(cid);
        }
        let channel_info = target_id.as_ref().map(|cid| {
            if let Some(meta) = g.text_channels.get(cid) {
                json!({
                    "id": meta.id,
                    "name": meta.name,
                    "guild": meta.guild_name,
                    "voice": false,
                })
            } else {
                json!({
                    "id": cid,
                    "name": g.snap.channel_name.clone().unwrap_or_else(|| "Voice".to_string()),
                    "guild": Value::Null,
                    "voice": true,
                })
            }
        });
        let messages = target_id
            .as_ref()
            .and_then(|cid| g.chat_messages.get(cid))
            .cloned()
            .unwrap_or_default();
        let servers: Vec<Value> = g
            .guilds
            .iter()
            .map(|(gid, gname, icon)| {
                let u = g
                    .text_channels
                    .values()
                    .any(|tc| tc.guild_id == *gid && g.unread_channels.contains(&tc.id));
                json!({ "id": gid, "name": gname, "icon": icon, "unread": u })
            })
            .collect();
        let channels = guild.map(|gid| {
            g.text_channels
                .values()
                .filter(|tc| tc.guild_id == gid)
                .map(|tc| {
                    json!({
                        "id": tc.id,
                        "name": tc.name,
                        "unread": g.unread_channels.contains(&tc.id),
                    })
                })
                .collect::<Vec<_>>()
        });
        let msgs_json: Vec<Value> = messages
            .into_iter()
            .map(|m| {
                json!({
                    "id": m.id,
                    "author": m.author,
                    "authorId": m.author_id,
                    "avatar": m.avatar,
                    "color": m.color,
                    "bot": m.bot,
                    "text": m.text,
                    "ts": m.ts,
                    "attachments": m.attachments,
                    "embed": m.embed,
                    "self": m.self_msg,
                    "mention": m.mention,
                })
            })
            .collect();

        json!({
            "enabled": true,
            "ready": true,
            "picker": picker,
            "channel": channel_info,
            "voice": g.chosen_channel.is_none(),
            "callName": g.snap.channel_name,
            "messages": msgs_json,
            "servers": servers,
            "channels": channels,
        })
    }

    /// `POST /api/discord/chat/choose?channel=...`.
    pub fn chat_choose(&self, channel: Option<&str>) -> Result<(), &'static str> {
        let (live, _) = self.cfg.get_cached();
        let dcfg = read_discord_cfg(&live);
        if !chat_wanted(&live, &dcfg) {
            return Err("the chat is turned off");
        }
        let cid = channel.map(str::trim).unwrap_or("");
        let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if cid == "voice" {
            g.chosen_channel = None;
            return Ok(());
        }
        if g.text_channels.contains_key(cid) {
            g.chosen_channel = Some(cid.to_string());
            g.unread_channels.remove(cid);
            return Ok(());
        }
        Err("unknown channel")
    }

    /// `POST /api/discord/chat/open`.
    pub async fn chat_open(&self) -> Result<(), String> {
        let (live, _) = self.cfg.get_cached();
        let dcfg = read_discord_cfg(&live);
        if !chat_open_control(&live) {
            return Err("controlling Discord is turned off in the widget's settings".to_string());
        }
        if !chat_wanted(&live, &dcfg) {
            return Err("the chat is turned off".to_string());
        }
        let cid = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.chosen_channel
                .clone()
                .or_else(|| g.snap.channel_id.clone())
        };
        let Some(ch) = cid else {
            return Err("no channel".to_string());
        };
        self.rpc(
            "SELECT_TEXT_CHANNEL",
            json!({ "channel_id": ch }),
            None,
            RPC_TIMEOUT,
        )
        .await
        .map_err(|(_, m)| m)?;
        Ok(())
    }

    /// `GET /api/discord/sounds`.
    pub async fn sounds_json(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let dcfg = read_discord_cfg(&live);
        if !sounds_wanted(&live, &dcfg) {
            return json!({ "ready": false, "code": "off" });
        }
        let ctl = widget_control(&live);
        let (connected, in_call, err, cached) = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let c = g
                .sounds_at
                .filter(|t| t.elapsed() < SOUNDS_CACHE_TTL)
                .map(|_| (g.sounds.clone(), g.sounds_err.clone()));
            (
                g.snap.connected,
                g.snap.channel_id.is_some(),
                g.snap.error.clone(),
                c,
            )
        };
        if !connected {
            return json!({ "ready": false, "code": "notConnected", "error": err });
        }
        if !in_call {
            return json!({ "ready": false, "code": "noCall", "control": ctl });
        }
        if let Some((sounds, serr)) = cached {
            if let Some(e) = serr {
                return json!({ "ready": false, "code": "unavailable", "error": e, "control": ctl });
            }
            return json!({ "ready": true, "sounds": sounds, "control": ctl });
        }

        match self
            .rpc("GET_SOUNDBOARD_SOUNDS", json!({}), None, RPC_TIMEOUT)
            .await
        {
            Ok(val) => {
                let mut list = Vec::new();
                let arr = val
                    .get("items")
                    .or_else(|| val.get("sounds"))
                    .and_then(Value::as_array);
                if let Some(items) = arr {
                    for it in items.iter().take(SOUNDS_MAX) {
                        let Some(id) = it.get("sound_id").and_then(Value::as_str) else {
                            continue;
                        };
                        let name = sanitize_sound_name(
                            it.get("name").and_then(Value::as_str).unwrap_or(""),
                        );
                        let emoji = if it
                            .get("emoji_id")
                            .and_then(Value::as_str)
                            .is_some_and(|s| !s.is_empty())
                        {
                            None
                        } else {
                            it.get("emoji_name")
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty() && s.chars().count() <= 16)
                                .map(str::to_string)
                        };
                        let guild_id = it
                            .get("guild_id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string);
                        list.push(DiscordSound {
                            id: id.to_string(),
                            name,
                            emoji,
                            guild_id,
                        });
                    }
                }
                let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                g.sounds = list.clone();
                g.sounds_err = None;
                g.sounds_at = Some(Instant::now());
                json!({ "ready": true, "sounds": list, "control": ctl })
            }
            Err((_, msg)) => {
                let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                g.sounds_err = Some(msg.clone());
                g.sounds_at = Some(Instant::now());
                json!({ "ready": false, "code": "unavailable", "error": msg, "control": ctl })
            }
        }
    }

    /// `POST /api/discord/sound?id=...&guild=...`.
    pub async fn play_sound(
        &self,
        id: Option<&str>,
        guild: Option<&str>,
    ) -> Result<(), (&'static str, String)> {
        let (live, _) = self.cfg.get_cached();
        let dcfg = read_discord_cfg(&live);
        if !sounds_wanted(&live, &dcfg) || !widget_control(&live) {
            return Err(("off", "Soundboard is turned off".to_string()));
        }
        let sid = id.map(str::trim).unwrap_or("");
        let (connected, in_call, found) = {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let m = g.sounds.iter().find(|s| {
                s.id == sid
                    && guild
                        .filter(|x| !x.is_empty())
                        .is_none_or(|gx| s.guild_id.as_deref() == Some(gx))
            });
            (g.snap.connected, g.snap.channel_id.is_some(), m.cloned())
        };
        if !connected {
            return Err(("notConnected", "Discord is not connected".to_string()));
        }
        if !in_call {
            return Err(("noCall", "Join a Discord voice channel first".to_string()));
        }
        let Some(snd) = found else {
            return Err(("unknown", "Unknown soundboard sound".to_string()));
        };
        self.rpc(
            "PLAY_SOUNDBOARD_SOUND",
            json!({
                "sound_id": snd.id,
                "guild_id": snd.guild_id.unwrap_or_else(|| "0".to_string()),
            }),
            None,
            RPC_TIMEOUT,
        )
        .await
        .map_err(|(_, m)| ("refused", m))?;
        Ok(())
    }

    /// `GET /api/discord/img?kind=guild|user&id=...&hash=...`.
    pub async fn image(
        &self,
        kind: Option<&str>,
        id: Option<&str>,
        hash: Option<&str>,
    ) -> Option<DiscordImage> {
        let (live, _) = self.cfg.get_cached();
        let dcfg = read_discord_cfg(&live);
        if !dcfg.enabled {
            return None;
        }
        let k = kind?;
        if k != "guild" && k != "user" {
            return None;
        }
        let id = id.map(str::trim).filter(|s| is_discord_id(s))?;
        let hash = hash.map(str::trim).filter(|s| is_discord_hash(s))?;

        let cache_key = format!("{k}/{id}/{hash}");
        {
            let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let known = if k == "guild" {
                g.snap
                    .channels
                    .iter()
                    .any(|c| c.guild_id == id && c.guild_icon.as_deref() == Some(hash))
                    || g.guilds
                        .iter()
                        .any(|(gid, _, ic)| gid == id && ic.as_deref() == Some(hash))
            } else {
                g.snap
                    .members
                    .iter()
                    .any(|m| m.id == id && m.avatar.as_deref() == Some(hash))
                    || g.chat_messages.values().any(|msgs| {
                        msgs.iter()
                            .any(|m| m.author_id == id && m.avatar.as_deref() == Some(hash))
                    })
            };
            if !known {
                return None;
            }
            if let Some(hit) = g.img_cache.get(&cache_key) {
                return Some(hit.clone());
            }
        }

        let seg = if k == "guild" { "icons" } else { "avatars" };
        let url = format!("https://cdn.discordapp.com/{seg}/{id}/{hash}.png?size=64");
        let fetched = tokio::task::spawn_blocking(move || {
            let mut opts = CurlOptions::get(&url);
            opts.user_agent = "";
            opts.timeout = IMG_TIMEOUT;
            opts.connect_timeout = IMG_TIMEOUT;
            opts.max_body_bytes = MAX_IMG_BYTES;
            opts.allow_redirects = None;
            let resp = curl_fetch(&opts).ok()?;
            if !(200..300).contains(&resp.status) || resp.body.is_empty() {
                return None;
            }
            let (mime, _) = sniff_image_and_dims(&resp.body)?;
            Some(DiscordImage {
                data: resp.body,
                content_type: mime,
            })
        })
        .await
        .ok()??;

        let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if g.img_bytes + fetched.data.len() > IMG_CACHE_LIMIT {
            g.img_cache.clear();
            g.img_bytes = 0;
        }
        g.img_bytes += fetched.data.len();
        g.img_cache.insert(cache_key, fetched.clone());
        Some(fetched)
    }

    /// `POST /api/discord/watch?guilds=id1,id2`.
    pub fn watch_guilds(&self, guilds_csv: Option<&str>) -> Value {
        let (live, _) = self.cfg.get_cached();
        let dcfg = read_discord_cfg(&live);
        if !dcfg.enabled {
            return json!({ "watched": [] });
        }
        let now = Instant::now();
        let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        g.watched_guilds
            .retain(|_, t| now.saturating_duration_since(*t) < WATCH_TTL);
        let known: HashSet<String> = g.guilds.iter().map(|(id, _, _)| id.clone()).collect();
        let mut out = Vec::new();
        if let Some(csv) = guilds_csv {
            for raw in csv.split(',').map(str::trim) {
                if out.len() >= MAX_WATCHED_GUILDS {
                    break;
                }
                if (15..=21).contains(&raw.len())
                    && raw.bytes().all(|b| b.is_ascii_digit())
                    && known.contains(raw)
                    && !out.iter().any(|x| x == raw)
                {
                    g.watched_guilds.insert(raw.to_string(), now);
                    out.push(raw.to_string());
                }
            }
        }
        json!({ "watched": out })
    }

    pub fn knows(&self, kind: &str, id: &str) -> bool {
        let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if kind == "guild" {
            g.guilds.iter().any(|(gid, _, _)| gid == id)
                || g.snap.channels.iter().any(|c| c.guild_id == id)
        } else {
            g.snap.channels.iter().any(|c| c.id == id)
        }
    }

    /// `POST /api/widget/{pageId}/{widgetId}/discord-favorite?kind=&id=&on=&version=`.
    pub fn edit_favorite(
        &self,
        (page_id, widget_id): (&str, &str),
        kind: Option<&str>,
        id: Option<&str>,
        on: bool,
        version: Option<i64>,
        our_ports: &[u16],
    ) -> (u16, Value) {
        let Some(expected) = version else {
            return (400, json!({ "error": "version is missing" }));
        };
        let Some(k) = kind.filter(|&k| k == "guild" || k == "channel") else {
            return (400, json!({ "error": "kind must be guild or channel" }));
        };
        let Some(target_id) = id.map(str::trim).filter(|s| is_discord_id(s)) else {
            return (400, json!({ "error": "not a Discord id" }));
        };
        if on && !self.knows(k, target_id) {
            return (400, json!({ "error": "unknown server or channel" }));
        }

        let _guard = self.cfg.lock_commit();
        let (mut live, cur_ver) = self.cfg.get_live();
        if cur_ver != expected {
            return (409, json!({ "error": pb_config::CONFLICT_ERROR }));
        }

        let opt_key = if k == "guild" {
            "favGuilds"
        } else {
            "favChannels"
        };
        let mut found_widget = false;
        let mut wrong_type = false;
        let mut already = false;
        let mut too_many = false;

        if let Some(pages) = live.get_mut("pages").and_then(Value::as_array_mut) {
            for p in pages {
                if p.get("id").and_then(Value::as_str) != Some(page_id) {
                    continue;
                }
                if let Some(ws) = p.get_mut("widgets").and_then(Value::as_array_mut) {
                    for w in ws {
                        if w.get("id").and_then(Value::as_str) != Some(widget_id) {
                            continue;
                        }
                        found_widget = true;
                        if w.get("type").and_then(Value::as_str) != Some("discord") {
                            wrong_type = true;
                            break;
                        }
                        let opts = w
                            .as_object_mut()
                            .unwrap()
                            .entry("options".to_string())
                            .or_insert_with(|| json!({}));
                        let Some(om) = opts.as_object_mut() else {
                            break;
                        };
                        let mut list: Vec<String> = om
                            .get(opt_key)
                            .and_then(Value::as_str)
                            .map(|s| {
                                s.split(',')
                                    .map(str::trim)
                                    .filter(|x| !x.is_empty())
                                    .map(str::to_string)
                                    .collect()
                            })
                            .unwrap_or_default();
                        let present = list.iter().any(|x| x == target_id);
                        if on == present {
                            already = true;
                            break;
                        }
                        if on {
                            if list.len() >= MAX_FAVORITES_EACH {
                                too_many = true;
                                break;
                            }
                            list.push(target_id.to_string());
                        } else {
                            list.retain(|x| x != target_id);
                        }
                        om.insert(opt_key.to_string(), json!(list.join(",")));
                        break;
                    }
                }
            }
        }

        if !found_widget {
            return (404, json!({ "error": "widget not found" }));
        }
        if wrong_type {
            return (400, json!({ "error": "option not allowed" }));
        }
        if already {
            return (200, json!({ "version": cur_ver.to_string() }));
        }
        if too_many {
            return (400, json!({ "error": "too many favourites" }));
        }

        let body = Value::Object(live).to_string();
        match self.cfg.save_settings(&body, Some(expected), our_ports) {
            Ok(ver) => (200, json!({ "version": ver.to_string() })),
            Err((code, msg)) => (code, json!({ "error": msg })),
        }
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let mut failures: u32 = 0;
            loop {
                if *shutdown.borrow() {
                    break;
                }
                let dcfg = {
                    let (live, _) = me.cfg.get_cached();
                    read_discord_cfg(&live)
                };
                if !dcfg.enabled {
                    failures = 0;
                    {
                        let mut g = me.shared.lock().unwrap_or_else(|e| e.into_inner());
                        g.snap = DiscordSnapshot::default();
                        g.live_tx = None;
                        g.declined.clear();
                        g.refused_creds = None;
                        g.chat_messages.clear();
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(DISABLED_SLEEP) => {}
                        _ = shutdown.changed() => { break; }
                    }
                    continue;
                }

                let (Some(cid), Some(csec)) = (dcfg.client_id.clone(), dcfg.client_secret.clone())
                else {
                    {
                        let mut g = me.shared.lock().unwrap_or_else(|e| e.into_inner());
                        g.snap.connected = false;
                        g.snap.error = Some(
                            "Enter the application's client ID and secret (Settings › General › Discord)"
                                .to_string(),
                        );
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(DISABLED_SLEEP) => {}
                        _ = shutdown.changed() => { break; }
                    }
                    continue;
                };

                let paused_refusal = {
                    let g = me.shared.lock().unwrap_or_else(|e| e.into_inner());
                    g.refused_creds.as_ref() == Some(&(cid.clone(), csec.clone()))
                };
                if paused_refusal {
                    tokio::select! {
                        _ = tokio::time::sleep(DISABLED_SLEEP) => {}
                        _ = shutdown.changed() => { break; }
                    }
                    continue;
                }

                let (err, logged_in) = me.run_ipc_session(&cid, &csec, &mut shutdown).await;
                if *shutdown.borrow() {
                    break;
                }
                {
                    let mut g = me.shared.lock().unwrap_or_else(|e| e.into_inner());
                    g.snap.connected = false;
                    g.snap.error = err;
                    g.live_tx = None;
                    g.chat_messages.clear();
                }
                if logged_in {
                    failures = 0;
                } else {
                    failures = failures.saturating_add(1);
                }
                let backoff = (5u64 * (1u64 << failures.saturating_sub(1).min(3))).min(30);
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(backoff)) => {}
                    _ = shutdown.changed() => { break; }
                }
            }
        });
    }

    async fn run_ipc_session(
        self: &Arc<Self>,
        client_id: &str,
        client_secret: &str,
        shutdown: &mut watch::Receiver<bool>,
    ) -> (Option<String>, bool) {
        let sockets = find_macos_discord_sockets();
        let mut sock_opt = None;
        for p in sockets {
            if let Ok(Ok(s)) =
                tokio::time::timeout(Duration::from_secs(2), UnixStream::connect(&p)).await
            {
                sock_opt = Some(s);
                break;
            }
        }
        let Some(mut sock) = sock_opt else {
            return (Some("Discord is not running".to_string()), false);
        };

        // 1) HANDSHAKE
        let hs = encode_ipc_frame(0, &json!({ "v": 1, "client_id": client_id }).to_string());
        if sock.write_all(&hs).await.is_err() {
            return (Some("Discord is not running".to_string()), false);
        }
        let Ok(Ok((_, ready))) = tokio::time::timeout(RPC_TIMEOUT, read_ipc_frame(&mut sock)).await
        else {
            return (Some("Discord is not running".to_string()), false);
        };
        if ready.get("evt").and_then(Value::as_str) != Some("READY") {
            let msg = ready
                .get("data")
                .and_then(|d| d.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("Discord refused the client ID");
            return (Some(msg.to_string()), false);
        }

        // 2) Authenticate via saved token or OAuth2 IPC AUTHORIZE
        let mut access_tok: Option<SavedDiscordToken> = self.load_saved_token(client_id);
        if let Some(ref tok) = access_tok
            && tok.expires < now_epoch_sec() + 300
            && !tok.refresh.is_empty()
        {
            let cid_s = client_id.to_string();
            let csec_s = client_secret.to_string();
            let ref_s = tok.refresh.clone();
            let refreshed = tokio::task::spawn_blocking(move || {
                oauth_token_exchange_sync(&[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", ref_s.as_str()),
                    ("client_id", cid_s.as_str()),
                    ("client_secret", csec_s.as_str()),
                ])
            })
            .await
            .ok();
            match refreshed {
                Some(Ok(Some((acc, ref_new, exp, sc)))) => {
                    let saved = SavedDiscordToken {
                        client_id: client_id.to_string(),
                        access: acc,
                        refresh: if ref_new.is_empty() {
                            tok.refresh.clone()
                        } else {
                            ref_new
                        },
                        expires: exp,
                        scope: sc,
                    };
                    self.save_token(&saved);
                    access_tok = Some(saved);
                }
                Some(Ok(None)) => {
                    access_tok = None;
                }
                Some(Err(e)) => return (Some(e), false),
                None => return (Some("Discord token refresh failed".to_string()), false),
            }
        }

        let (mut rd_half, mut wr_half) = sock.into_split();
        let (cmd_tx, mut cmd_rx) = mpsc::channel::<IpcCmd>(32);
        let pending: PendingReplies = Arc::new(Mutex::new(HashMap::new()));
        let pend_w = Arc::clone(&pending);
        let pend_r = Arc::clone(&pending);
        let me_ev = Arc::clone(self);
        let nonce_base = self.nonce_seq.fetch_add(1, Ordering::SeqCst);

        let (pong_tx, mut pong_rx) = mpsc::channel::<String>(8);

        let writer = tokio::spawn(async move {
            let mut n = 0u64;
            loop {
                tokio::select! {
                    Some(p_json) = pong_rx.recv() => {
                        let frame = encode_ipc_frame(4, &p_json);
                        if wr_half.write_all(&frame).await.is_err() {
                            break;
                        }
                    }
                    Some(cmd) = cmd_rx.recv() => {
                        n += 1;
                        let nonce = format!("{nonce_base:08x}{n:08x}");
                        let mut body = json!({
                            "cmd": cmd.cmd,
                            "nonce": nonce,
                            "args": cmd.args,
                        });
                        if let Some(ev) = cmd.evt {
                            body["evt"] = json!(ev);
                        }
                        pend_w.lock().unwrap_or_else(|e| e.into_inner()).insert(nonce, cmd.reply);
                        let frame = encode_ipc_frame(1, &body.to_string());
                        if wr_half.write_all(&frame).await.is_err() {
                            break;
                        }
                    }
                    else => break,
                }
            }
        });

        let reader = tokio::spawn(async move {
            loop {
                let mut hdr = [0u8; 8];
                if rd_half.read_exact(&mut hdr).await.is_err() {
                    break;
                }
                let op = i32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
                let len = i32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
                if len < 0 || (len as usize) > MAX_IPC_FRAME {
                    break;
                }
                let mut buf = vec![0u8; len as usize];
                if len > 0 && rd_half.read_exact(&mut buf).await.is_err() {
                    break;
                }
                if op == 2 {
                    break;
                }
                if op == 3 {
                    let s = String::from_utf8_lossy(&buf).into_owned();
                    let _ = pong_tx.try_send(s);
                    continue;
                }
                if op != 1 {
                    continue;
                }
                let Ok(val) = serde_json::from_slice::<Value>(&buf) else {
                    continue;
                };
                if let Some(nonce) = val.get("nonce").and_then(Value::as_str)
                    && let Some(ch) = pend_r
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(nonce)
                {
                    if val.get("evt").and_then(Value::as_str) == Some("ERROR") {
                        let code = val
                            .get("data")
                            .and_then(|d| d.get("code"))
                            .and_then(Value::as_i64)
                            .unwrap_or(0);
                        let msg = val
                            .get("data")
                            .and_then(|d| d.get("message"))
                            .and_then(Value::as_str)
                            .unwrap_or("Discord refused the request")
                            .to_string();
                        let _ = ch.send(Err((code, msg)));
                    } else {
                        let _ = ch.send(Ok(val.get("data").cloned().unwrap_or(Value::Null)));
                    }
                    continue;
                }
                me_ev.handle_ipc_event(&val);
            }
            for (_, ch) in pend_r.lock().unwrap_or_else(|e| e.into_inner()).drain() {
                let _ = ch.send(Err((0, "Discord disconnected".to_string())));
            }
        });

        {
            let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.live_tx = Some(cmd_tx);
        }

        // Try authenticating with saved token first; else perform interactive IPC AUTHORIZE
        let mut authed_data: Option<Value> = None;
        if let Some(ref tok) = access_tok
            && let Ok(data) = self
                .rpc(
                    "AUTHENTICATE",
                    json!({ "access_token": tok.access }),
                    None,
                    RPC_TIMEOUT,
                )
                .await
        {
            authed_data = Some(data);
        }

        if authed_data.is_none() {
            {
                let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                g.snap.error = Some("Waiting for you to approve PhoneBox in Discord…".to_string());
            }
            let (live, _) = self.cfg.get_cached();
            let dcfg = read_discord_cfg(&live);
            let mut scopes: Vec<&str> = BASE_SCOPES.to_vec();
            if dcfg.screen_share {
                scopes.extend_from_slice(SHARE_SCOPES);
            }
            if dcfg.chat {
                scopes.extend_from_slice(CHAT_SCOPES);
            }
            let auth_res = self
                .rpc(
                    "AUTHORIZE",
                    json!({
                        "client_id": client_id,
                        "response_type": "code",
                        "scopes": scopes,
                    }),
                    None,
                    AUTH_TIMEOUT,
                )
                .await;
            let code = match auth_res {
                Ok(v) => v
                    .get("code")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_default(),
                Err((_, msg)) => {
                    writer.abort();
                    reader.abort();
                    let full = format!(
                        "Discord login was refused ({msg}). PhoneBox will not ask again until you change the Discord settings (or turn Discord off and save, wait a few seconds, then turn it on and save again)."
                    );
                    let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                    g.refused_creds = Some((client_id.to_string(), client_secret.to_string()));
                    return (Some(full), false);
                }
            };
            let cid_s = client_id.to_string();
            let csec_s = client_secret.to_string();
            let exch = tokio::task::spawn_blocking(move || {
                oauth_token_exchange_sync(&[
                    ("grant_type", "authorization_code"),
                    ("code", code.as_str()),
                    ("redirect_uri", REDIRECT_URI),
                    ("client_id", cid_s.as_str()),
                    ("client_secret", csec_s.as_str()),
                ])
            })
            .await
            .ok();
            let Some(Ok(Some((acc, ref_tok, exp, sc)))) = exch else {
                writer.abort();
                reader.abort();
                return (
                    Some("Discord login failed during token exchange.".to_string()),
                    false,
                );
            };
            let saved = SavedDiscordToken {
                client_id: client_id.to_string(),
                access: acc.clone(),
                refresh: ref_tok,
                expires: exp,
                scope: sc,
            };
            self.save_token(&saved);
            match self
                .rpc(
                    "AUTHENTICATE",
                    json!({ "access_token": acc }),
                    None,
                    RPC_TIMEOUT,
                )
                .await
            {
                Ok(d) => authed_data = Some(d),
                Err((_, m)) => {
                    writer.abort();
                    reader.abort();
                    return (Some(m), false);
                }
            }
        }

        if let Some(d) = authed_data {
            let user = d.get("user");
            let uid = user
                .and_then(|u| u.get("id"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let uname = user
                .and_then(|u| u.get("global_name").or_else(|| u.get("username")))
                .and_then(Value::as_str)
                .unwrap_or("Discord")
                .to_string();
            let scopes: HashSet<String> = d
                .get("scopes")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.me_id = uid;
            g.granted = scopes;
            g.snap.connected = true;
            g.snap.error = None;
            g.snap.user = Some(uname);
        }

        // Subscribe to notifications & screen share state if wanted
        let (live0, _) = self.cfg.get_cached();
        if notifications_wanted(&live0) {
            let _ = self
                .rpc(
                    "SUBSCRIBE",
                    json!({}),
                    Some("NOTIFICATION_CREATE"),
                    RPC_TIMEOUT,
                )
                .await;
        }
        if read_discord_cfg(&live0).screen_share {
            let _ = self
                .rpc(
                    "SUBSCRIBE",
                    json!({}),
                    Some("SCREENSHARE_STATE_UPDATE"),
                    RPC_TIMEOUT,
                )
                .await;
        }

        // 3) 2s poll loop while connected
        let mut last_guilds = Instant::now() - Duration::from_secs(120);
        let mut sub_voice_ch: Option<String> = None;
        let mut exit_err = None;
        loop {
            if *shutdown.borrow() || reader.is_finished() {
                exit_err = Some("Discord is not running".to_string());
                break;
            }
            let (live, _) = self.cfg.get_cached();
            let dcfg = read_discord_cfg(&live);
            if !dcfg.enabled
                || dcfg.client_id.as_deref() != Some(client_id)
                || dcfg.client_secret.as_deref() != Some(client_secret)
            {
                break;
            }

            // Voice settings + selected voice channel
            let Ok(vs) = self
                .rpc("GET_VOICE_SETTINGS", json!({}), None, RPC_TIMEOUT)
                .await
            else {
                exit_err = Some("Discord is not running".to_string());
                break;
            };
            let Ok(vc) = self
                .rpc("GET_SELECTED_VOICE_CHANNEL", json!({}), None, RPC_TIMEOUT)
                .await
            else {
                exit_err = Some("Discord is not running".to_string());
                break;
            };

            // Refresh guilds/channels every 60s
            if last_guilds.elapsed() >= Duration::from_secs(60) {
                last_guilds = Instant::now();
                self.refresh_guilds_and_channels().await;
            }

            let muted = vs.get("mute").and_then(Value::as_bool).unwrap_or(false);
            let deafened = vs.get("deaf").and_then(Value::as_bool).unwrap_or(false);
            let mode_obj = vs.get("mode").and_then(Value::as_object);
            let input_mode = mode_obj
                .and_then(|m| m.get("type"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let ptt_key = mode_obj
                .and_then(|m| m.get("shortcut"))
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());

            let (ch_id, ch_name, ch_kind, members) = if let Some(vco) = vc.as_object() {
                let cid = vco.get("id").and_then(Value::as_str).map(str::to_string);
                let typ = vco.get("type").and_then(Value::as_i64).unwrap_or(2);
                let kind = match typ {
                    1 => "call",
                    3 => "group call",
                    2 => "voice",
                    13 => "stage",
                    _ => "voice",
                };
                let cname = vco
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        if kind == "call" {
                            "Direct call".to_string()
                        } else {
                            "Call".to_string()
                        }
                    });
                let speaking = {
                    let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                    g.speaking_ids.clone()
                };
                let mut mems = Vec::new();
                if let Some(arr) = vco.get("voice_states").and_then(Value::as_array) {
                    for st in arr {
                        let u = st.get("user");
                        let Some(uid) = u.and_then(|x| x.get("id")).and_then(Value::as_str) else {
                            continue;
                        };
                        let name = st
                            .get("nick")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                u.and_then(|x| x.get("global_name").or_else(|| x.get("username")))
                                    .and_then(Value::as_str)
                            })
                            .unwrap_or("User")
                            .to_string();
                        let av = u
                            .and_then(|x| x.get("avatar"))
                            .and_then(Value::as_str)
                            .filter(|h| is_discord_hash(h))
                            .map(str::to_string);
                        let vs_obj = st.get("voice_state");
                        let m_mute = vs_obj.is_some_and(|x| {
                            x.get("self_mute").and_then(Value::as_bool) == Some(true)
                                || x.get("mute").and_then(Value::as_bool) == Some(true)
                        });
                        let m_deaf = vs_obj.is_some_and(|x| {
                            x.get("self_deaf").and_then(Value::as_bool) == Some(true)
                                || x.get("deaf").and_then(Value::as_bool) == Some(true)
                        });
                        mems.push(DiscordMember {
                            id: uid.to_string(),
                            name,
                            muted: m_mute,
                            deafened: m_deaf,
                            avatar: av,
                            speaking: speaking.contains(uid),
                        });
                    }
                }
                (cid, Some(cname), Some(kind.to_string()), mems)
            } else {
                (None, None, None, Vec::new())
            };

            if ch_id != sub_voice_ch {
                if let Some(ref old_cid) = sub_voice_ch {
                    let _ = self
                        .rpc(
                            "UNSUBSCRIBE",
                            json!({ "channel_id": old_cid }),
                            Some("SPEAKING_START"),
                            RPC_TIMEOUT,
                        )
                        .await;
                    let _ = self
                        .rpc(
                            "UNSUBSCRIBE",
                            json!({ "channel_id": old_cid }),
                            Some("SPEAKING_STOP"),
                            RPC_TIMEOUT,
                        )
                        .await;
                    let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                    g.speaking_ids.clear();
                }
                if let Some(ref new_cid) = ch_id {
                    let _ = self
                        .rpc(
                            "SUBSCRIBE",
                            json!({ "channel_id": new_cid }),
                            Some("SPEAKING_START"),
                            RPC_TIMEOUT,
                        )
                        .await;
                    let _ = self
                        .rpc(
                            "SUBSCRIBE",
                            json!({ "channel_id": new_cid }),
                            Some("SPEAKING_STOP"),
                            RPC_TIMEOUT,
                        )
                        .await;
                }
                sub_voice_ch = ch_id.clone();
            }

            {
                let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                g.snap.muted = muted;
                g.snap.deafened = deafened;
                g.snap.input_mode = input_mode;
                g.snap.ptt_key = ptt_key;
                g.snap.channel_id = ch_id;
                g.snap.channel_name = ch_name;
                g.snap.channel_kind = ch_kind;
                g.snap.members = members;
            }

            tokio::select! {
                _ = tokio::time::sleep(POLL_EVERY) => {}
                _ = shutdown.changed() => { break; }
            }
        }

        writer.abort();
        reader.abort();
        (exit_err, true)
    }

    async fn refresh_guilds_and_channels(&self) {
        let Ok(g_val) = self.rpc("GET_GUILDS", json!({}), None, RPC_TIMEOUT).await else {
            return;
        };
        let Some(arr) = g_val.get("guilds").and_then(Value::as_array) else {
            return;
        };
        let mut guilds = Vec::new();
        let mut voice_channels = Vec::new();
        let mut text_channels = HashMap::new();

        for g in arr.iter() {
            let Some(gid) = g.get("id").and_then(Value::as_str) else {
                continue;
            };
            let gname = g
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let icon = self
                .rpc("GET_GUILD", json!({ "guild_id": gid }), None, RPC_TIMEOUT)
                .await
                .ok()
                .and_then(|d| extract_guild_icon_hash(d.get("icon_url").and_then(Value::as_str)));
            guilds.push((gid.to_string(), gname.clone(), icon.clone()));

            if let Ok(ch_val) = self
                .rpc(
                    "GET_CHANNELS",
                    json!({ "guild_id": gid }),
                    None,
                    RPC_TIMEOUT,
                )
                .await
                && let Some(chs) = ch_val.get("channels").and_then(Value::as_array)
            {
                for c in chs {
                    let Some(cid) = c.get("id").and_then(Value::as_str) else {
                        continue;
                    };
                    let cname = c
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let typ = c.get("type").and_then(Value::as_i64).unwrap_or(-1);
                    if typ == 2 || typ == 13 {
                        voice_channels.push(DiscordChannel {
                            id: cid.to_string(),
                            name: cname,
                            guild: gname.clone(),
                            guild_id: gid.to_string(),
                            guild_icon: icon.clone(),
                            people: None,
                            count: None,
                        });
                    } else if typ == 0 || typ == 5 {
                        text_channels.insert(
                            cid.to_string(),
                            TextChannelMeta {
                                id: cid.to_string(),
                                name: cname,
                                guild_id: gid.to_string(),
                                guild_name: gname.clone(),
                            },
                        );
                    }
                }
            }
        }

        let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        st.guilds = guilds;
        st.snap.channels = voice_channels;
        st.text_channels = text_channels;
    }

    fn handle_ipc_event(&self, val: &Value) {
        let Some(evt) = val.get("evt").and_then(Value::as_str) else {
            return;
        };
        let data = val.get("data");
        match evt {
            "NOTIFICATION_CREATE" => {
                if let Some(d) = data {
                    let title = d
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let body = d
                        .get("body")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                    g.snap.notifications.insert(
                        0,
                        DiscordNotification {
                            ts: now_epoch_ms(),
                            title,
                            body,
                        },
                    );
                    g.snap.notifications.truncate(MAX_NOTIFICATIONS);
                }
            }
            "SPEAKING_START" => {
                if let Some(uid) = data.and_then(|d| d.get("user_id")).and_then(Value::as_str) {
                    let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                    g.speaking_ids.insert(uid.to_string());
                }
            }
            "SPEAKING_STOP" => {
                if let Some(uid) = data.and_then(|d| d.get("user_id")).and_then(Value::as_str) {
                    let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                    g.speaking_ids.remove(uid);
                }
            }
            "SCREENSHARE_STATE_UPDATE" => {
                if let Some(d) = data {
                    let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                    g.share_active = d.get("active").and_then(Value::as_bool);
                    g.share_name = d
                        .get("application")
                        .and_then(|a| a.get("name"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
            }
            "MESSAGE_CREATE" => {
                if let Some(d) = data
                    && let Some(cid) = d.get("channel_id").and_then(Value::as_str)
                    && let Some(m) = d.get("message")
                {
                    let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                    let me_id = g.me_id.clone();
                    let author = m.get("author");
                    let aid = author
                        .and_then(|a| a.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let msg = DiscordChatMessage {
                        id: m
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        author: author
                            .and_then(|a| a.get("global_name").or_else(|| a.get("username")))
                            .and_then(Value::as_str)
                            .unwrap_or("User")
                            .to_string(),
                        author_id: aid.clone(),
                        avatar: author
                            .and_then(|a| a.get("avatar"))
                            .and_then(Value::as_str)
                            .filter(|h| is_discord_hash(h))
                            .map(str::to_string),
                        color: m
                            .get("author_color")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        bot: author
                            .and_then(|a| a.get("bot"))
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        text: m
                            .get("content")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .chars()
                            .take(2000)
                            .collect(),
                        ts: now_epoch_ms(),
                        attachments: m
                            .get("attachments")
                            .and_then(Value::as_array)
                            .map(|a| a.len())
                            .unwrap_or(0),
                        embed: None,
                        self_msg: me_id.as_deref() == Some(aid.as_str()),
                        mention: false,
                    };
                    let list = g.chat_messages.entry(cid.to_string()).or_default();
                    list.push(msg);
                    if list.len() > MAX_CHAT_MESSAGES {
                        let excess = list.len() - MAX_CHAT_MESSAGES;
                        list.drain(0..excess);
                    }
                    g.unread_channels.insert(cid.to_string());
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_ipc_frames_and_validates_discord_ids_and_favorites() {
        let frame = encode_ipc_frame(0, r#"{"v":1}"#);
        assert_eq!(&frame[0..4], &0i32.to_le_bytes());
        assert_eq!(&frame[4..8], &7i32.to_le_bytes());
        assert_eq!(&frame[8..], br#"{"v":1}"#);

        assert!(is_discord_id("123456789012345678"));
        assert!(!is_discord_id("abc"));
        assert!(is_discord_hash("a_1234abcd"));
        assert!(!is_discord_hash("../bad"));
        assert_eq!(
            extract_guild_icon_hash(Some(
                "https://cdn.discordapp.com/icons/12345/a_deadbeef99.webp?size=128"
            ))
            .as_deref(),
            Some("a_deadbeef99")
        );
        assert_eq!(sanitize_sound_name("  Air\nHorn  "), "Air Horn");
    }
}
