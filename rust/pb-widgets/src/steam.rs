//! Steam Friends/Presence monitor (`SteamMonitor.cs`) and macOS local Steam Library scanner,
//! cover server, and game launcher (`SteamLibrary.cs`, `OtherGames.cs`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pb_config::ConfigStore;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, watch};
use url::Url;

use crate::net::{CurlOptions, FetchError, RawHttpResponse, curl_fetch};

const STEAM_API_BASE: &str = "https://api.steampowered.com/";
const API_TIMEOUT: Duration = Duration::from_secs(20);
const AVATAR_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_API_BYTES: usize = 2 * 1024 * 1024;
const MAX_AVATAR_BYTES: usize = 512 * 1024;
const AVATAR_CACHE_LIMIT: usize = 8 * 1024 * 1024;
const POLL_EVERY: Duration = Duration::from_secs(60);
const FRIENDS_EVERY: Duration = Duration::from_secs(15 * 60);
const ERR_RETRY: Duration = Duration::from_secs(120);
const LOOP_TICK: Duration = Duration::from_secs(5);
const SUMMARY_BATCH: usize = 100;
const MAX_ONLINE_FRIENDS: usize = 100;
const MAX_OFFLINE_FRIENDS: usize = 50;
const MAX_ACTIVITY: usize = 20;

const ROOT_CACHE_MS: u128 = 60_000;
const MIN_SCAN_MS: u128 = 2_000;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_LOCALCONFIG_BYTES: u64 = 32 * 1024 * 1024;
const MAX_REGISTRY_BYTES: u64 = 4 * 1024 * 1024;
const MAX_COVER_BYTES: u64 = 4 * 1024 * 1024;
const HAS_COVER_TTL: Duration = Duration::from_secs(300);

const TOOL_APP_IDS: &[&str] = &[
    "228980", "1007", "1070560", "1391110", "1628350", "1493710", "2180100", "2348590", "250820",
    "1826330",
];
const EXCLUDED_NAME_PREFIXES: &[&str] = &["proton ", "steam linux runtime", "steamworks "];
const COVER_CANDIDATES: &[&str] = &[
    "library_600x900.jpg",
    "library_600x900_2x.jpg",
    "library_capsule.jpg",
    "header.jpg",
];

// ---------------------------------------------------------------------------
// Steam Profile Reference Parsing & Vanity URL Resolution
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileRef {
    SteamId(String),
    Vanity(String),
}

pub fn is_steam_id64(s: &str) -> bool {
    s.len() == 17 && s.bytes().all(|b| b.is_ascii_digit())
}

pub fn parse_profile_reference(raw: &str) -> Result<ProfileRef, String> {
    let t = raw.trim();
    if is_steam_id64(t) {
        return Ok(ProfileRef::SteamId(t.to_string()));
    }
    if t.contains("://") {
        let u = Url::parse(t)
            .map_err(|_| "Enter a SteamID64 or a steamcommunity.com profile link".to_string())?;
        let scheme = u.scheme();
        let host = u.host_str().unwrap_or("");
        let default_port = u.port().is_none()
            || (scheme == "https" && u.port() == Some(443))
            || (scheme == "http" && u.port() == Some(80));
        if (scheme != "http" && scheme != "https")
            || !default_port
            || !u.username().is_empty()
            || u.password().is_some()
            || (!host.eq_ignore_ascii_case("steamcommunity.com")
                && !host.eq_ignore_ascii_case("www.steamcommunity.com"))
        {
            return Err("Enter a SteamID64 or a steamcommunity.com profile link".to_string());
        }
        let segs: Vec<&str> = u.path().split('/').filter(|s| !s.is_empty()).collect();
        if segs.len() >= 2 && segs[0].eq_ignore_ascii_case("profiles") {
            if is_steam_id64(segs[1]) {
                return Ok(ProfileRef::SteamId(segs[1].to_string()));
            }
            return Err("That Steam profile link does not contain a public profile ID".to_string());
        }
        if segs.len() >= 2 && segs[0].eq_ignore_ascii_case("id") {
            let decoded = percent_decode(segs[1])
                .map_err(|_| "Enter a valid Steam custom profile link".to_string())?;
            if decoded.is_empty()
                || decoded.contains('/')
                || decoded.chars().any(char::is_whitespace)
            {
                return Err("Enter a SteamID64 or a Steam custom profile link".to_string());
            }
            return Ok(ProfileRef::Vanity(decoded));
        }
        return Err("That Steam profile link does not contain a public profile ID".to_string());
    }

    if t.is_empty() || t.contains('/') || t.chars().any(char::is_whitespace) {
        return Err("Enter a SteamID64 or a Steam custom profile link".to_string());
    }
    Ok(ProfileRef::Vanity(t.to_string()))
}

fn percent_encode(s: &str) -> String {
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

fn percent_decode(s: &str) -> Result<String, ()> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(());
            }
            let h = std::str::from_utf8(&bytes[i + 1..i + 3]).map_err(|_| ())?;
            let val = u8::from_str_radix(h, 16).map_err(|_| ())?;
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ())
}

pub fn redact_api_key(msg: &str, api_key: &str) -> String {
    if api_key.is_empty() {
        msg.to_string()
    } else {
        msg.replace(api_key, "[redacted]")
    }
}

pub fn steam_widget_wanted(cfg: &serde_json::Map<String, Value>) -> bool {
    pb_ai::http_client::enabled_widgets(cfg)
        .into_iter()
        .any(|w| w.wtype == "steam" || w.wtype == "steam-activity")
}

/// Resolves a Steam profile URL / vanity name into a 17-digit SteamID64 (`SteamMonitor.ResolveAccountId`).
pub fn resolve_account_id_sync(profile: &str, api_key: &str) -> Result<String, String> {
    match parse_profile_reference(profile)? {
        ProfileRef::SteamId(id) => Ok(id),
        ProfileRef::Vanity(vanity) => {
            let (val, _) = steam_api_get(
                api_key,
                "ISteamUser/ResolveVanityURL/v1/",
                &format!("vanityurl={}", percent_encode(&vanity)),
                false,
            )
            .map_err(|e| redact_api_key(&e.message(), api_key))?;
            let resp = val.get("response").and_then(Value::as_object);
            let ok = resp.and_then(|r| r.get("success")).and_then(Value::as_i64) == Some(1);
            let sid = resp
                .and_then(|r| r.get("steamid"))
                .and_then(Value::as_str)
                .filter(|s| is_steam_id64(s));
            if ok && let Some(id) = sid {
                Ok(id.to_string())
            } else {
                Err("Steam could not find that custom profile URL".to_string())
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Steam Friends & Presence Monitor (`SteamMonitor.cs`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamFriend {
    pub id: String,
    pub name: String,
    pub state: i32,
    pub game: Option<String>,
    pub last_logoff: Option<i64>,
    pub has_avatar: bool,
    #[serde(skip)]
    pub game_id: Option<String>,
    #[serde(skip)]
    pub avatar: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamActivityEvent {
    pub id: String,
    pub name: String,
    pub kind: String, // "playing" | "online" | "offline"
    pub game: Option<String>,
    pub at: i64,
    pub has_avatar: bool,
    #[serde(skip)]
    pub avatar: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamSnapshot {
    pub connected: bool,
    pub error: Option<String>,
    pub total_friends: usize,
    pub online_count: usize,
    pub updated: Option<i64>,
    pub friends: Vec<SteamFriend>,
    pub activity: Vec<SteamActivityEvent>,
}

#[derive(Debug, Clone)]
struct PresencePrev {
    state: i32,
    game: Option<String>,
    game_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AvatarPayload {
    pub data: Arc<[u8]>,
    pub content_type: String,
}

struct SteamState {
    creds: Option<(String, String)>,
    friend_ids: Vec<String>,
    friends_at: Option<Instant>,
    last_presence: HashMap<String, PresencePrev>,
    seeded_presence: bool,
    activity: Vec<SteamActivityEvent>,
    next_poll: Instant,
    failures: u32,
    published_creds: (String, String),
    published: SteamSnapshot,
    avatars: HashMap<String, AvatarPayload>,
    avatar_bytes: usize,
}

impl SteamState {
    fn new() -> Self {
        Self {
            creds: None,
            friend_ids: Vec::new(),
            friends_at: None,
            last_presence: HashMap::new(),
            seeded_presence: false,
            activity: Vec::new(),
            next_poll: Instant::now(),
            failures: 0,
            published_creds: (String::new(), String::new()),
            published: empty_steam_snapshot(None),
            avatars: HashMap::new(),
            avatar_bytes: 0,
        }
    }

    fn reset(&mut self, creds: Option<(String, String)>, error: Option<String>) {
        self.creds = creds.clone();
        self.friend_ids.clear();
        self.friends_at = None;
        self.last_presence.clear();
        self.seeded_presence = false;
        self.activity.clear();
        self.next_poll = Instant::now();
        self.failures = 0;
        self.published_creds = creds.unwrap_or_default();
        self.published = empty_steam_snapshot(error);
        self.avatars.clear();
        self.avatar_bytes = 0;
    }
}

pub struct SteamMonitor {
    cfg: Arc<ConfigStore>,
    state: Mutex<SteamState>,
    avatar_gen: AtomicU64,
}

fn empty_steam_snapshot(error: Option<String>) -> SteamSnapshot {
    SteamSnapshot {
        connected: false,
        error,
        total_friends: 0,
        online_count: 0,
        updated: None,
        friends: Vec::new(),
        activity: Vec::new(),
    }
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn is_safe_avatar_url(raw: &str) -> bool {
    let Ok(u) = Url::parse(raw.trim()) else {
        return false;
    };
    if u.scheme() != "https" {
        return false;
    }
    if u.port().is_some_and(|p| p != 443) {
        return false;
    }
    if !u.username().is_empty() || u.password().is_some() {
        return false;
    }
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    host.ends_with(".steamstatic.com") || host == "steamcdn-a.akamaihd.net"
}

fn read_steam_cfg(cfg: &serde_json::Map<String, Value>) -> (bool, Option<String>, Option<String>) {
    let Some(obj) = cfg.get("steam").and_then(Value::as_object) else {
        return (false, None, None);
    };
    let enabled = obj.get("enabled").and_then(Value::as_bool) == Some(true);
    let sid = obj
        .get("steamId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let key = obj
        .get("apiKey")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    (enabled, sid, key)
}

fn steam_widget_flags(cfg: &serde_json::Map<String, Value>) -> (bool, bool, bool) {
    let mut friends = false;
    let mut offline = false;
    let mut activity = false;
    for w in pb_ai::http_client::enabled_widgets(cfg) {
        if w.wtype == "steam" {
            friends = true;
            if w.opt_bool("offline") == Some(true) {
                offline = true;
            }
        } else if w.wtype == "steam-activity" {
            activity = true;
        }
    }
    (friends, offline, activity)
}

#[derive(Debug)]
enum SteamApiErr {
    UnauthorizedFriends,
    RejectedKey,
    RateLimited(Option<Duration>),
    HttpStatus(u16),
    Empty,
    BadJson,
    Network,
    Timeout,
}

impl SteamApiErr {
    fn message(&self) -> String {
        match self {
            SteamApiErr::UnauthorizedFriends => "Steam could not read the friend list. Check the API key and profile, and set your Steam friend list to Public.".to_string(),
            SteamApiErr::RejectedKey => "Steam rejected the Web API key. Check it in Settings › General › Steam.".to_string(),
            SteamApiErr::RateLimited(_) => "Steam is rate limiting requests. The agent will retry automatically.".to_string(),
            SteamApiErr::HttpStatus(c) => format!("Steam Web API is temporarily unavailable (HTTP {c})."),
            SteamApiErr::Empty => "Steam returned an empty response.".to_string(),
            SteamApiErr::BadJson => "Steam returned an unreadable response.".to_string(),
            SteamApiErr::Network => "Could not reach Steam. Check the internet connection and try again.".to_string(),
            SteamApiErr::Timeout => "Steam did not respond in time. Try again later.".to_string(),
        }
    }
}

fn parse_retry_after_secs(resp: &RawHttpResponse) -> Option<Duration> {
    let s = resp.header("retry-after")?.trim().parse::<u64>().ok()?;
    Some(Duration::from_secs(s.clamp(1, 900)))
}

fn steam_api_get(
    api_key: &str,
    method: &str,
    query: &str,
    is_friends_list: bool,
) -> Result<(Value, RawHttpResponse), SteamApiErr> {
    let url = format!("{STEAM_API_BASE}{method}?{query}");
    let headers = [("x-webapi-key", api_key)];
    let mut opts = CurlOptions::get(&url);
    opts.headers = &headers;
    opts.user_agent = "";
    opts.timeout = API_TIMEOUT;
    opts.connect_timeout = API_TIMEOUT;
    opts.max_body_bytes = MAX_API_BYTES;
    opts.allow_redirects = None;
    opts.compressed = true;

    let resp = curl_fetch(&opts).map_err(|e| match e {
        FetchError::Timeout => SteamApiErr::Timeout,
        _ => SteamApiErr::Network,
    })?;
    match resp.status {
        200..=299 => {
            if resp.body.is_empty() {
                return Err(SteamApiErr::Empty);
            }
            let val: Value =
                serde_json::from_slice(&resp.body).map_err(|_| SteamApiErr::BadJson)?;
            Ok((val, resp))
        }
        401 if is_friends_list => Err(SteamApiErr::UnauthorizedFriends),
        401 | 403 => Err(SteamApiErr::RejectedKey),
        429 => Err(SteamApiErr::RateLimited(parse_retry_after_secs(&resp))),
        c => Err(SteamApiErr::HttpStatus(c)),
    }
}

fn rate_limit_delay(failures: u32, retry_after: Option<Duration>) -> Duration {
    let shift = failures.saturating_sub(1).min(4);
    let base = Duration::from_secs(((1u64 << shift).min(15)) * 60);
    match retry_after {
        Some(ra) if ra > base => ra.min(Duration::from_secs(15 * 60)),
        _ => base,
    }
}

impl SteamMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            state: Mutex::new(SteamState::new()),
            avatar_gen: AtomicU64::new(0),
        }
    }

    /// `GET /api/steam` (`Program.cs`).
    pub fn snapshot_json(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let (enabled, sid_opt, key_opt) = read_steam_cfg(&live);
        let (inc_friends, inc_offline, inc_activity) = steam_widget_flags(&live);
        let wanted = inc_friends || inc_activity;
        let creds = (sid_opt.unwrap_or_default(), key_opt.unwrap_or_default());

        let snap = if !enabled || !wanted {
            empty_steam_snapshot(None)
        } else {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.published_creds != creds {
                empty_steam_snapshot(None)
            } else {
                let mut online = Vec::new();
                let mut offline = Vec::new();
                if inc_friends {
                    for f in &g.published.friends {
                        if f.state > 0 {
                            if online.len() < MAX_ONLINE_FRIENDS {
                                online.push(f.clone());
                            }
                        } else if inc_offline && offline.len() < MAX_OFFLINE_FRIENDS {
                            offline.push(f.clone());
                        }
                    }
                }
                online.extend(offline);
                SteamSnapshot {
                    connected: g.published.connected,
                    error: g.published.error.clone(),
                    total_friends: if inc_friends {
                        g.published.total_friends
                    } else {
                        0
                    },
                    online_count: if inc_friends {
                        g.published.online_count
                    } else {
                        0
                    },
                    updated: None,
                    friends: online,
                    activity: if inc_activity {
                        g.published.activity.clone()
                    } else {
                        Vec::new()
                    },
                }
            }
        };

        json!({
            "enabled": enabled,
            "snapshot": snap,
        })
    }

    /// `GET /api/steam/avatar?id=...`.
    pub async fn avatar(&self, id: Option<&str>) -> Option<AvatarPayload> {
        let sid = id.map(str::trim).filter(|s| is_steam_id64(s))?;
        let (live, _) = self.cfg.get_cached();
        let (enabled, cfg_sid, cfg_key) = read_steam_cfg(&live);
        if !enabled || !steam_widget_wanted(&live) {
            return None;
        }
        let creds = (cfg_sid.unwrap_or_default(), cfg_key.unwrap_or_default());
        let generation = self.avatar_gen.load(Ordering::SeqCst);

        let url = {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.published_creds != creds {
                return None;
            }
            let found_url = g
                .published
                .friends
                .iter()
                .find(|f| f.id == sid)
                .and_then(|f| f.avatar.clone())
                .or_else(|| {
                    g.published
                        .activity
                        .iter()
                        .find(|a| a.id == sid)
                        .and_then(|a| a.avatar.clone())
                })?;
            if !is_safe_avatar_url(&found_url) {
                return None;
            }
            if let Some(hit) = g.avatars.get(&found_url) {
                return Some(hit.clone());
            }
            found_url
        };

        let u_clone = url.clone();
        let fetched = tokio::task::spawn_blocking(move || {
            let mut opts = CurlOptions::get(&u_clone);
            opts.user_agent = "";
            opts.timeout = AVATAR_TIMEOUT;
            opts.connect_timeout = AVATAR_TIMEOUT;
            opts.max_body_bytes = MAX_AVATAR_BYTES;
            opts.allow_redirects = None;
            let resp = curl_fetch(&opts).ok()?;
            if !(200..300).contains(&resp.status) || resp.body.is_empty() {
                return None;
            }
            let mime = resp
                .content_type()
                .and_then(|ct| ct.split(';').next())
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_default();
            if !matches!(
                mime.as_str(),
                "image/jpeg" | "image/png" | "image/webp" | "image/gif"
            ) {
                return None;
            }
            Some(AvatarPayload {
                data: Arc::from(resp.body),
                content_type: mime,
            })
        })
        .await
        .ok()??;

        if self.avatar_gen.load(Ordering::SeqCst) == generation {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let existing_len = g.avatars.get(&url).map_or(0, |v| v.data.len());
            if g.avatar_bytes.saturating_sub(existing_len) + fetched.data.len() > AVATAR_CACHE_LIMIT
            {
                g.avatars.clear();
                g.avatar_bytes = 0;
            }
            g.avatar_bytes += fetched.data.len();
            if let Some(old) = g.avatars.insert(url, fetched.clone()) {
                g.avatar_bytes = g.avatar_bytes.saturating_sub(old.data.len());
            }
        }
        Some(fetched)
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let mut cfg_wake = crate::ConfigWake::new(Arc::clone(&me.cfg));
            loop {
                if *shutdown.borrow() {
                    break;
                }
                cfg_wake.mark();
                let active = me.tick().await;
                let cont = if active {
                    cfg_wake.sleep_or_changed(LOOP_TICK, &mut shutdown).await
                } else {
                    cfg_wake.wait(&mut shutdown).await
                };
                if !cont {
                    break;
                }
            }
        });
    }

    async fn tick(self: &Arc<Self>) -> bool {
        let (live, _) = self.cfg.get_cached();
        let (enabled, sid_opt, key_opt) = read_steam_cfg(&live);
        let wanted = steam_widget_wanted(&live);

        if !enabled || !wanted {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.creds.is_some() || g.published.connected || g.published.error.is_some() {
                g.reset(None, None);
                self.avatar_gen.fetch_add(1, Ordering::SeqCst);
            }
            return false;
        }

        let creds = (
            sid_opt.clone().unwrap_or_default(),
            key_opt.clone().unwrap_or_default(),
        );
        let (Some(sid), Some(api_key)) = (sid_opt, key_opt) else {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.reset(
                Some(creds),
                Some(
                    "Add your SteamID64 and Web API key in Settings › General › Steam".to_string(),
                ),
            );
            return false;
        };
        if !is_steam_id64(&sid) {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.reset(
                Some(creds),
                Some(
                    "Save the Steam profile URL in Settings to resolve it to a SteamID64"
                        .to_string(),
                ),
            );
            return false;
        }

        let should_poll = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.creds.as_ref() != Some(&creds) {
                g.reset(Some(creds.clone()), None);
                self.avatar_gen.fetch_add(1, Ordering::SeqCst);
            }
            Instant::now() >= g.next_poll
        };
        if !should_poll {
            return true;
        }

        let me = Arc::clone(self);
        let _ = tokio::task::spawn_blocking(move || me.poll_sync(&sid, &api_key)).await;
        true
    }

    fn poll_sync(&self, sid: &str, api_key: &str) {
        let need_friends = {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.friends_at
                .map(|t| t.elapsed() >= FRIENDS_EVERY)
                .unwrap_or(true)
        };

        let mut friend_ids = {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.friend_ids.clone()
        };

        let res: Result<Vec<SteamFriend>, SteamApiErr> = (|| {
            if need_friends {
                let (val, _) = steam_api_get(
                    api_key,
                    "ISteamUser/GetFriendList/v1/",
                    &format!("steamid={}&relationship=friend", percent_encode(sid)),
                    true,
                )?;
                let mut seen = HashSet::new();
                let mut ids = Vec::new();
                if let Some(arr) = val
                    .get("friendslist")
                    .and_then(|f| f.get("friends"))
                    .and_then(Value::as_array)
                {
                    for item in arr {
                        if let Some(id) = item
                            .get("steamid")
                            .and_then(Value::as_str)
                            .filter(|s| is_steam_id64(s))
                            && seen.insert(id.to_string())
                        {
                            ids.push(id.to_string());
                        }
                    }
                }
                friend_ids = ids;
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                g.friend_ids = friend_ids.clone();
                g.friends_at = Some(Instant::now());
                let keep: HashSet<&str> = friend_ids.iter().map(String::as_str).collect();
                g.last_presence.retain(|k, _| keep.contains(k.as_str()));
            }

            let mut players = Vec::new();
            for chunk in friend_ids.chunks(SUMMARY_BATCH) {
                let joined = chunk.join(",");
                let (val, _) = steam_api_get(
                    api_key,
                    "ISteamUser/GetPlayerSummaries/v2/",
                    &format!("steamids={joined}"),
                    false,
                )?;
                if let Some(arr) = val
                    .get("response")
                    .and_then(|r| r.get("players"))
                    .and_then(Value::as_array)
                {
                    for p in arr {
                        let Some(id) = p
                            .get("steamid")
                            .and_then(Value::as_str)
                            .filter(|s| is_steam_id64(s))
                        else {
                            continue;
                        };
                        let name = p
                            .get("personaname")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let state =
                            p.get("personastate").and_then(Value::as_i64).unwrap_or(-1) as i32;
                        let game = p
                            .get("gameextrainfo")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string);
                        let game_id = p
                            .get("gameid")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string);
                        let last_logoff = p
                            .get("lastlogoff")
                            .and_then(Value::as_i64)
                            .filter(|&n| n > 0);
                        let avatar = ["avatarfull", "avatarmedium", "avatar"]
                            .into_iter()
                            .find_map(|k| p.get(k).and_then(Value::as_str))
                            .filter(|u| is_safe_avatar_url(u))
                            .map(str::to_string);
                        players.push(SteamFriend {
                            id: id.to_string(),
                            name,
                            state,
                            game,
                            last_logoff,
                            has_avatar: avatar.is_some(),
                            game_id,
                            avatar,
                        });
                    }
                }
            }
            Ok(players)
        })();

        let creds = (sid.to_string(), api_key.to_string());
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if g.creds.as_ref() != Some(&creds) {
            return;
        }
        let now = Instant::now();
        match res {
            Ok(mut friends) => {
                g.failures = 0;
                g.next_poll = now + POLL_EVERY;

                // Record presence transitions after initial baseline poll
                let now_ms = now_epoch_ms();
                if g.seeded_presence {
                    for f in &friends {
                        if f.state < 0 {
                            continue;
                        }
                        if let Some(prev) = g.last_presence.get(&f.id) {
                            let kind = if f.game.is_some()
                                && (f.game != prev.game || f.game_id != prev.game_id)
                            {
                                Some("playing")
                            } else if prev.state == 0 && f.state > 0 {
                                Some("online")
                            } else if prev.state > 0 && f.state == 0 {
                                Some("offline")
                            } else {
                                None
                            };
                            if let Some(k) = kind {
                                g.activity.insert(
                                    0,
                                    SteamActivityEvent {
                                        id: f.id.clone(),
                                        name: f.name.clone(),
                                        kind: k.to_string(),
                                        game: f.game.clone(),
                                        at: now_ms,
                                        has_avatar: f.has_avatar,
                                        avatar: f.avatar.clone(),
                                    },
                                );
                                g.activity.truncate(MAX_ACTIVITY);
                            }
                        }
                    }
                }
                for f in &friends {
                    if f.state >= 0 {
                        g.last_presence.insert(
                            f.id.clone(),
                            PresencePrev {
                                state: f.state,
                                game: f.game.clone(),
                                game_id: f.game_id.clone(),
                            },
                        );
                    }
                }
                g.seeded_presence = true;

                // Normalize unknown state (-1) to 0 for JSON display
                for f in &mut friends {
                    if f.state < 0 {
                        f.state = 0;
                    }
                }
                friends.sort_by(|a, b| {
                    let oa = a.state > 0;
                    let ob = b.state > 0;
                    ob.cmp(&oa)
                        .then_with(|| b.game.is_some().cmp(&a.game.is_some()))
                        .then_with(|| {
                            a.name
                                .to_ascii_lowercase()
                                .cmp(&b.name.to_ascii_lowercase())
                        })
                });
                let total_friends = friends.len();
                let online_count = friends.iter().filter(|f| f.state > 0).count();
                let act = g.activity.clone();
                g.published_creds = creds;
                g.published = SteamSnapshot {
                    connected: true,
                    error: None,
                    total_friends,
                    online_count,
                    updated: None,
                    friends,
                    activity: act,
                };
            }
            Err(err) => {
                let msg = redact_api_key(&err.message(), api_key);
                if let SteamApiErr::RateLimited(ra) = err {
                    g.failures = g.failures.saturating_add(1);
                    g.next_poll = now + rate_limit_delay(g.failures, ra);
                } else {
                    g.next_poll = now + ERR_RETRY;
                }
                let mut prev = if g.published_creds == creds {
                    g.published.clone()
                } else {
                    empty_steam_snapshot(None)
                };
                prev.connected = false;
                prev.error = Some(msg);
                g.published_creds = creds;
                g.published = prev;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Local Steam Library (VDF/ACF parser, Covers, Launch on macOS)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum VdfValue {
    Str(String),
    Map(HashMap<String, VdfValue>),
}

impl VdfValue {
    pub fn as_map(&self) -> Option<&HashMap<String, VdfValue>> {
        match self {
            VdfValue::Map(m) => Some(m),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            VdfValue::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn get_ci(&self, key: &str) -> Option<&VdfValue> {
        self.as_map()?.get(&key.to_ascii_lowercase())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum VdfTok {
    Str(String),
    LBrace,
    RBrace,
}

fn tokenize_vdf(input: &str) -> Option<Vec<VdfTok>> {
    let mut toks = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '{' {
            toks.push(VdfTok::LBrace);
            i += 1;
            continue;
        }
        if c == '}' {
            toks.push(VdfTok::RBrace);
            i += 1;
            continue;
        }
        if c == '[' {
            // Skip `[condition]` directives
            while i < chars.len() && chars[i] != ']' {
                i += 1;
            }
            if i >= chars.len() {
                return None;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            i += 1;
            let mut s = String::new();
            let mut closed = false;
            while i < chars.len() {
                let ch = chars[i];
                if ch == '\\' && i + 1 < chars.len() {
                    i += 1;
                    match chars[i] {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        '\\' => s.push('\\'),
                        '"' => s.push('"'),
                        other => s.push(other),
                    }
                    i += 1;
                } else if ch == '"' {
                    closed = true;
                    i += 1;
                    break;
                } else {
                    s.push(ch);
                    i += 1;
                }
            }
            if !closed {
                return None;
            }
            toks.push(VdfTok::Str(s));
            continue;
        }
        // Bare token
        let mut s = String::new();
        while i < chars.len()
            && !chars[i].is_whitespace()
            && !matches!(chars[i], '{' | '}' | '"' | '[')
        {
            s.push(chars[i]);
            i += 1;
        }
        if !s.is_empty() {
            toks.push(VdfTok::Str(s));
        }
    }
    Some(toks)
}

pub fn parse_vdf(text: &str) -> Option<VdfValue> {
    let toks = tokenize_vdf(text)?;
    let mut pos = 0usize;
    let map = parse_vdf_block(&toks, &mut pos, false)?;
    if pos != toks.len() {
        return None;
    }
    Some(VdfValue::Map(map))
}

fn parse_vdf_block(
    toks: &[VdfTok],
    pos: &mut usize,
    expect_rbrace: bool,
) -> Option<HashMap<String, VdfValue>> {
    let mut map = HashMap::new();
    while *pos < toks.len() {
        match &toks[*pos] {
            VdfTok::RBrace => {
                if !expect_rbrace {
                    return None;
                }
                *pos += 1;
                return Some(map);
            }
            VdfTok::LBrace => return None, // keyless block
            VdfTok::Str(k) => {
                let key = k.to_ascii_lowercase();
                *pos += 1;
                if *pos >= toks.len() {
                    return None; // dangling key
                }
                match &toks[*pos] {
                    VdfTok::Str(v) => {
                        map.insert(key, VdfValue::Str(v.clone()));
                        *pos += 1;
                    }
                    VdfTok::LBrace => {
                        *pos += 1;
                        let child = parse_vdf_block(toks, pos, true)?;
                        map.insert(key, VdfValue::Map(child));
                    }
                    VdfTok::RBrace => return None,
                }
            }
        }
    }
    if expect_rbrace { None } else { Some(map) }
}

pub fn is_app_id(s: &str) -> bool {
    (1..=10).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

pub fn decode_state_flags(
    flags: u64,
    downloaded: u64,
    to_download: u64,
) -> (&'static str, Option<f64>) {
    let progress = if to_download > 0 {
        let p = ((downloaded as f64) / (to_download as f64)).clamp(0.0, 1.0);
        Some((p * 1000.0).round() / 1000.0)
    } else {
        None
    };
    if (flags & ((1 << 9) | (1 << 23))) != 0 {
        ("paused", progress)
    } else if (flags
        & ((1 << 8)
            | (1 << 10)
            | (1 << 16)
            | (1 << 17)
            | (1 << 18)
            | (1 << 19)
            | (1 << 20)
            | (1 << 21)
            | (1 << 22)))
        != 0
    {
        ("updating", progress)
    } else if (flags & (1 << 1)) != 0 || (flags & (1 << 2)) == 0 {
        ("update", progress)
    } else {
        ("ready", None)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamGame {
    pub id: String,
    pub name: String,
    pub last_played: i64,
    pub size_gb: f64,
    pub state: String,
    pub progress: Option<f64>,
    pub cover: bool,
}

struct LibraryCache {
    root_checked: Option<Instant>,
    root: Option<PathBuf>,
    last_scan: Option<Instant>,
    games: Vec<SteamGame>,
    cover_cache_at: Option<Instant>,
    cover_cache: HashMap<String, Option<PathBuf>>,
}

pub struct SteamLibrary {
    cfg: Arc<ConfigStore>,
    scan_gate: AsyncMutex<()>,
    cache: Mutex<LibraryCache>,
}

fn find_macos_steam_root() -> Option<PathBuf> {
    let root = pb_config::paths::home_dir()
        .join("Library")
        .join("Application Support")
        .join("Steam");
    if root.join("steamapps").is_dir() {
        Some(root)
    } else {
        None
    }
}

fn read_bounded_text(p: &Path, max_bytes: u64) -> Option<String> {
    let meta = fs::metadata(p).ok()?;
    if !meta.is_file() || meta.len() > max_bytes {
        return None;
    }
    fs::read_to_string(p).ok()
}

fn safe_cover_under(cache_root: &Path, candidate: &Path) -> Option<PathBuf> {
    let canon_root = fs::canonicalize(cache_root).ok()?;
    let meta = fs::symlink_metadata(candidate).ok()?;
    if meta.file_type().is_symlink()
        || !meta.is_file()
        || meta.len() == 0
        || meta.len() > MAX_COVER_BYTES
    {
        return None;
    }
    // Verify no symlink along path from candidate up to cache_root
    let mut cur = candidate.parent();
    while let Some(dir) = cur {
        if let Ok(dm) = fs::symlink_metadata(dir)
            && dm.file_type().is_symlink()
        {
            return None;
        }
        if dir == cache_root {
            break;
        }
        cur = dir.parent();
    }
    let canon_file = fs::canonicalize(candidate).ok()?;
    if canon_file.starts_with(&canon_root) {
        Some(canon_file)
    } else {
        None
    }
}

fn find_cover_in_dir(cache_root: &Path, app_id: &str) -> Option<PathBuf> {
    let app_dir = cache_root.join(app_id);
    for &name in COVER_CANDIDATES {
        let direct = app_dir.join(name);
        if let Some(p) = safe_cover_under(cache_root, &direct) {
            return Some(p);
        }
    }
    // Depth <= 2 recursive search inside <cache>/<app_id>
    if app_dir.is_dir()
        && fs::symlink_metadata(&app_dir)
            .ok()
            .is_some_and(|m| !m.file_type().is_symlink())
    {
        let mut stack = vec![(app_dir, 0usize)];
        let mut found_by_rank: HashMap<usize, PathBuf> = HashMap::new();
        while let Some((dir, depth)) = stack.pop() {
            if let Ok(rd) = fs::read_dir(&dir) {
                for ent in rd.flatten() {
                    let p = ent.path();
                    let Ok(ft) = ent.file_type() else { continue };
                    if ft.is_symlink() {
                        continue;
                    }
                    if ft.is_dir() && depth < 2 {
                        stack.push((p, depth + 1));
                    } else if ft.is_file()
                        && let Some(fname) = p.file_name().and_then(|s| s.to_str())
                        && let Some(rank) = COVER_CANDIDATES
                            .iter()
                            .position(|c| c.eq_ignore_ascii_case(fname))
                        && !found_by_rank.contains_key(&rank)
                        && let Some(safe) = safe_cover_under(cache_root, &p)
                    {
                        found_by_rank.insert(rank, safe);
                    }
                }
            }
        }
        for rank in 0..COVER_CANDIDATES.len() {
            if let Some(p) = found_by_rank.remove(&rank) {
                return Some(p);
            }
        }
    }
    for &name in COVER_CANDIDATES {
        let flat = cache_root.join(format!("{app_id}_{name}"));
        if let Some(p) = safe_cover_under(cache_root, &flat) {
            return Some(p);
        }
    }
    None
}

fn read_running_app_id(root: &Path) -> Option<String> {
    let candidates = [
        pb_config::paths::home_dir()
            .join(".steam")
            .join("registry.vdf"),
        root.join("registry.vdf"),
    ];
    for p in candidates {
        if let Some(txt) = read_bounded_text(&p, MAX_REGISTRY_BYTES)
            && let Some(vdf) = parse_vdf(&txt)
            && let Some(id_str) = vdf
                .get_ci("registry")
                .and_then(|v| v.get_ci("hkcu"))
                .and_then(|v| v.get_ci("software"))
                .and_then(|v| v.get_ci("valve"))
                .and_then(|v| v.get_ci("steam"))
                .and_then(|v| v.get_ci("runningappid"))
                .and_then(VdfValue::as_str)
            && let Ok(n) = id_str.trim().parse::<u64>()
            && n > 0
        {
            return Some(n.to_string());
        }
    }
    None
}

fn read_localconfig_last_played(root: &Path) -> HashMap<String, i64> {
    let mut map = HashMap::new();
    let userdata = root.join("userdata");
    let Ok(rd) = fs::read_dir(&userdata) else {
        return map;
    };
    let mut newest: Option<(SystemTime, PathBuf)> = None;
    for ent in rd.flatten() {
        let cfg = ent.path().join("config").join("localconfig.vdf");
        if let Ok(meta) = fs::metadata(&cfg)
            && meta.is_file()
            && meta.len() <= MAX_LOCALCONFIG_BYTES
            && let Ok(mt) = meta.modified()
            && newest.as_ref().is_none_or(|(t, _)| mt > *t)
        {
            newest = Some((mt, cfg));
        }
    }
    let Some((_, path)) = newest else {
        return map;
    };
    let Some(txt) = read_bounded_text(&path, MAX_LOCALCONFIG_BYTES) else {
        return map;
    };
    let Some(vdf) = parse_vdf(&txt) else {
        return map;
    };
    let Some(apps) = vdf
        .get_ci("userlocalconfigstore")
        .and_then(|v| v.get_ci("software"))
        .and_then(|v| v.get_ci("valve"))
        .and_then(|v| v.get_ci("steam"))
        .and_then(|v| v.get_ci("apps"))
        .and_then(VdfValue::as_map)
    else {
        return map;
    };
    for (id, node) in apps {
        if is_app_id(id)
            && let Some(lp) = node
                .get_ci("lastplayed")
                .and_then(VdfValue::as_str)
                .and_then(|s| s.parse::<i64>().ok())
                .filter(|&n| n > 0)
        {
            map.insert(id.clone(), lp);
        }
    }
    map
}

fn scan_steam_library_sync(root: &Path) -> Vec<SteamGame> {
    let mut folders = vec![root.to_path_buf()];
    let mut seen_folders: HashSet<String> = HashSet::new();
    seen_folders.insert(
        root.to_string_lossy()
            .trim_end_matches('/')
            .to_ascii_lowercase(),
    );

    for vdf_path in [
        root.join("steamapps").join("libraryfolders.vdf"),
        root.join("config").join("libraryfolders.vdf"),
    ] {
        if let Some(txt) = read_bounded_text(&vdf_path, MAX_MANIFEST_BYTES)
            && let Some(vdf) = parse_vdf(&txt)
            && let Some(lf) = vdf.get_ci("libraryfolders").and_then(VdfValue::as_map)
        {
            for (k, val) in lf {
                if !k.bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                let raw_p = val
                    .as_str()
                    .or_else(|| val.get_ci("path").and_then(VdfValue::as_str));
                if let Some(p) = raw_p.map(|s| s.trim().trim_end_matches('/'))
                    && !p.is_empty()
                    && seen_folders.insert(p.to_ascii_lowercase())
                {
                    folders.push(PathBuf::from(p));
                }
            }
            break;
        }
    }

    let local_played = read_localconfig_last_played(root);
    let cache_root = root.join("appcache").join("librarycache");
    let mut by_id: HashMap<String, SteamGame> = HashMap::new();

    for folder in folders {
        let sa = folder.join("steamapps");
        let Ok(rd) = fs::read_dir(&sa) else {
            continue;
        };
        for ent in rd.flatten() {
            let fname = ent.file_name();
            let fstr = fname.to_string_lossy();
            if !fstr.starts_with("appmanifest_") || !fstr.ends_with(".acf") {
                continue;
            }
            let Some(txt) = read_bounded_text(&ent.path(), MAX_MANIFEST_BYTES) else {
                continue;
            };
            let Some(vdf) = parse_vdf(&txt) else {
                continue;
            };
            let Some(app) = vdf.get_ci("appstate") else {
                continue;
            };
            let Some(id) = app
                .get_ci("appid")
                .and_then(VdfValue::as_str)
                .map(str::trim)
                .filter(|s| is_app_id(s) && !TOOL_APP_IDS.contains(s))
            else {
                continue;
            };
            let name = app
                .get_ci("name")
                .and_then(VdfValue::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("App {id}"));
            let name_lower = name.to_ascii_lowercase();
            if EXCLUDED_NAME_PREFIXES
                .iter()
                .any(|p| name_lower.starts_with(p))
            {
                continue;
            }
            let size_bytes = app
                .get_ci("sizeondisk")
                .and_then(VdfValue::as_str)
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let size_gb = ((size_bytes as f64 / 1e9) * 10.0).round() / 10.0;
            let flags = app
                .get_ci("stateflags")
                .and_then(VdfValue::as_str)
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let downloaded = app
                .get_ci("bytesdownloaded")
                .and_then(VdfValue::as_str)
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let to_download = app
                .get_ci("bytestodownload")
                .and_then(VdfValue::as_str)
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let (state, progress) = decode_state_flags(flags, downloaded, to_download);
            let manifest_lp = app
                .get_ci("lastplayed")
                .and_then(VdfValue::as_str)
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            let last_played = manifest_lp.max(*local_played.get(id).unwrap_or(&0));
            let cover = find_cover_in_dir(&cache_root, id).is_some();

            let cand = SteamGame {
                id: id.to_string(),
                name,
                last_played,
                size_gb,
                state: state.to_string(),
                progress,
                cover,
            };
            match by_id.get(id) {
                Some(prev) if prev.state == "ready" && cand.state != "ready" => {}
                _ => {
                    by_id.insert(id.to_string(), cand);
                }
            }
        }
    }

    let mut list: Vec<SteamGame> = by_id.into_values().collect();
    list.sort_by(|a, b| {
        b.last_played.cmp(&a.last_played).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
    list
}

fn find_steam_library_widget(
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
            cfg.get("phones")?
                .as_array()?
                .iter()
                .find(|p| p.get("id").and_then(Value::as_str) == Some(dev))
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
        if wid == widget_id && wt == "steam-library" {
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
                if c_enabled && ctype == "steam-library" && format!("{wid}:{cid}") == widget_id {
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

impl SteamLibrary {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            scan_gate: AsyncMutex::new(()),
            cache: Mutex::new(LibraryCache {
                root_checked: None,
                root: None,
                last_scan: None,
                games: Vec::new(),
                cover_cache_at: None,
                cover_cache: HashMap::new(),
            }),
        }
    }

    pub fn wanted(&self) -> bool {
        let (live, _) = self.cfg.get_cached();
        pb_ai::http_client::enabled_widgets(&live)
            .into_iter()
            .any(|w| w.wtype == "steam-library")
    }

    fn steam_root(&self) -> Option<PathBuf> {
        let mut g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = g.root_checked
            && at.elapsed().as_millis() < ROOT_CACHE_MS
        {
            return g.root.clone();
        }
        let r = find_macos_steam_root();
        g.root = r.clone();
        g.root_checked = Some(Instant::now());
        r
    }

    async fn scan_if_needed(&self, force: bool) -> (Option<PathBuf>, Vec<SteamGame>) {
        let Some(root) = self.steam_root() else {
            return (None, Vec::new());
        };
        if !force {
            let g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(at) = g.last_scan
                && at.elapsed().as_millis() < MIN_SCAN_MS
            {
                return (Some(root), g.games.clone());
            }
        }

        let guard = if force {
            Some(self.scan_gate.lock().await)
        } else {
            self.scan_gate.try_lock().ok()
        };
        let Some(_guard) = guard else {
            let g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            return (Some(root), g.games.clone());
        };

        let r_clone = root.clone();
        let games = tokio::task::spawn_blocking(move || scan_steam_library_sync(&r_clone))
            .await
            .unwrap_or_default();
        let mut g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        g.games = games.clone();
        g.last_scan = Some(Instant::now());
        (Some(root), games)
    }

    /// `GET /api/steam/library`.
    pub async fn library_json(&self) -> Value {
        if !self.wanted() {
            return json!({
                "enabled": false,
                "found": false,
                "error": Value::Null,
                "running": Value::Null,
                "games": [],
                "others": [],
            });
        }
        let (root_opt, games) = self.scan_if_needed(false).await;
        let Some(root) = root_opt else {
            return json!({
                "enabled": true,
                "found": false,
                "error": "Steam was not found on this computer",
                "running": Value::Null,
                "games": [],
                "others": [],
            });
        };
        let running = tokio::task::spawn_blocking(move || read_running_app_id(&root))
            .await
            .ok()
            .flatten();
        json!({
            "enabled": true,
            "found": true,
            "error": Value::Null,
            "running": running,
            "games": games,
            "others": [],
        })
    }

    /// `GET /api/steam/games` (local-only, Settings favorites picker).
    pub async fn games_picker_json(&self) -> Value {
        let (_, mut games) = self.scan_if_needed(false).await;
        games.sort_by_key(|a| a.name.to_ascii_lowercase());
        let rows: Vec<Value> = games
            .into_iter()
            .map(|g| json!({ "id": g.id, "name": g.name }))
            .collect();
        Value::Array(rows)
    }

    /// `GET /api/steam/cover?id=...`.
    pub async fn cover(&self, id: Option<&str>) -> Option<(Vec<u8>, &'static str)> {
        let app_id = id.map(str::trim).filter(|s| is_app_id(s))?;
        if !self.wanted() {
            return None;
        }
        let root = self.steam_root()?;
        let installed = {
            let g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            g.games.iter().any(|x| x.id == app_id)
        };
        if !installed {
            return None;
        }

        let path = {
            let mut g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if g.cover_cache_at
                .is_none_or(|t| t.elapsed() >= HAS_COVER_TTL)
            {
                g.cover_cache.clear();
                g.cover_cache_at = Some(Instant::now());
            }
            if let Some(hit) = g.cover_cache.get(app_id) {
                hit.clone()?
            } else {
                let cache_dir = root.join("appcache").join("librarycache");
                let found = find_cover_in_dir(&cache_dir, app_id);
                g.cover_cache.insert(app_id.to_string(), found.clone());
                found?
            }
        };

        let bytes = fs::read(&path).ok()?;
        if bytes.is_empty() || bytes.len() as u64 > MAX_COVER_BYTES {
            return None;
        }
        let ct = if path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("png"))
        {
            "image/png"
        } else {
            "image/jpeg"
        };
        Some((bytes, ct))
    }

    /// `POST /api/steam/launch?id=...&widget=...`.
    pub async fn launch(
        &self,
        id: Option<&str>,
        device_id: Option<&str>,
        widget: Option<&str>,
    ) -> Result<(), (&'static str, &'static str)> {
        let raw_id = id.map(str::trim).unwrap_or("");
        let (live, _) = self.cfg.get_cached();
        let opts = find_steam_library_widget(&live, device_id, widget);
        let allow_launch = opts
            .as_ref()
            .and_then(|o| o.get("allowLaunch"))
            .and_then(Value::as_bool)
            == Some(true);

        if raw_id.starts_with("x:") {
            if !allow_launch {
                return Err((
                    "off",
                    "Turn on \"Let the phone start games\" in this Game library widget's settings",
                ));
            }
            let allow_others = opts
                .as_ref()
                .and_then(|o| o.get("allowLaunchOthers"))
                .and_then(Value::as_bool)
                == Some(true);
            if !allow_others {
                return Err((
                    "othersoff",
                    "Turn on \"Let the phone start the games found outside Steam\" in this Game library widget's settings",
                ));
            }
            return Err(("notinstalled", "That game is not installed"));
        }

        if !allow_launch {
            return Err((
                "off",
                "Turn on \"Let the phone start games\" in this Steam library widget's settings",
            ));
        }
        if !is_app_id(raw_id) {
            return Err(("notinstalled", "That game is not installed"));
        }
        if self.steam_root().is_none() {
            return Err(("nosteam", "Steam was not found on this computer"));
        }
        let (_, games) = self.scan_if_needed(true).await;
        // Re-check permission after forced rescan
        let (now_live, _) = self.cfg.get_cached();
        let still_allowed = find_steam_library_widget(&now_live, device_id, widget)
            .and_then(|o| o.get("allowLaunch").and_then(Value::as_bool))
            == Some(true);
        if !still_allowed {
            return Err((
                "off",
                "Turn on \"Let the phone start games\" in this Steam library widget's settings",
            ));
        }
        if !games.iter().any(|g| g.id == raw_id) {
            return Err(("notinstalled", "That game is not installed"));
        }
        let num: u64 = raw_id
            .parse()
            .map_err(|_| ("notinstalled", "That game is not installed"))?;
        let uri = format!("steam://rungameid/{num}");
        Command::new("/usr/bin/open")
            .arg(&uri)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| ("failed", "Steam could not be started"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_steam_profiles_vdf_and_state_flags() {
        assert_eq!(
            parse_profile_reference("76561198000000001").unwrap(),
            ProfileRef::SteamId("76561198000000001".to_string())
        );
        assert_eq!(
            parse_profile_reference("https://steamcommunity.com/profiles/76561198000000001/")
                .unwrap(),
            ProfileRef::SteamId("76561198000000001".to_string())
        );
        assert_eq!(
            parse_profile_reference("https://steamcommunity.com/id/gabelogannewell").unwrap(),
            ProfileRef::Vanity("gabelogannewell".to_string())
        );
        assert!(parse_profile_reference("https://evil.example/id/foo").is_err());

        assert!(is_safe_avatar_url(
            "https://avatars.steamstatic.com/abc_full.jpg"
        ));
        assert!(!is_safe_avatar_url(
            "http://avatars.steamstatic.com/abc_full.jpg"
        ));

        let vdf_txt = r#"
        // comment
        "AppState"
        {
            "appid"     "730"
            "name"      "Counter-Strike 2"
            "StateFlags" "4"
            "SizeOnDisk" "35000000000"
        }"#;
        let parsed = parse_vdf(vdf_txt).unwrap();
        assert_eq!(
            parsed
                .get_ci("appstate")
                .and_then(|a| a.get_ci("name"))
                .and_then(VdfValue::as_str),
            Some("Counter-Strike 2")
        );
        // Incomplete VDF is rejected
        assert!(parse_vdf(r#""AppState" { "appid" "730""#).is_none());

        assert_eq!(decode_state_flags(4, 0, 0), ("ready", None));
        assert_eq!(
            decode_state_flags(1 << 10, 500, 1000),
            ("updating", Some(0.5))
        );
        assert_eq!(
            decode_state_flags(1 << 9, 250, 1000),
            ("paused", Some(0.25))
        );
    }
}
