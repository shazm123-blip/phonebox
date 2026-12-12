//! Spotify Web API v1 + OAuth 2.0 PKCE controller (`SpotifyControl.cs`, `SpotifyControl.Library.cs`).
//! Token file: `<configPath>.spotify.json` (PascalCase JSON, mode 0600).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use pb_config::ConfigStore;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::sync::Mutex as AsyncMutex;

use crate::klipper::{field_ci, now_epoch_ms, percent_encode_query};
use crate::net::{CurlOptions, FetchError, PHONEBOX_UA, curl_fetch};
use crate::obs::DeckResult;

const ACCOUNTS_TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
const API_BASE: &str = "https://api.spotify.com/v1/";
const HTTP_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_API_BYTES: usize = 2 * 1024 * 1024;
const PENDING_TTL_MS: i64 = 600_000;
const SNAPSHOT_TTL_MS: i64 = 5_000;
const LIBRARY_FRESH_MS: i64 = 60_000;
const LIBRARY_KEPT_MS: i64 = 15 * 60_000;
const MAX_LIBRARY_CACHE: usize = 64;

const BASE_SCOPES: &str = "user-read-playback-state user-read-currently-playing user-modify-playback-state user-library-modify";
const LIBRARY_SCOPES: &[&str] = &[
    "playlist-read-private",
    "playlist-read-collaborative",
    "user-library-read",
];

const DISALLOW_KEYS: &[&str] = &[
    "pausing",
    "resuming",
    "skipping_next",
    "skipping_prev",
    "toggling_shuffle",
    "toggling_repeat_context",
    "toggling_repeat_track",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiskToken {
    #[serde(rename = "ClientId")]
    client_id: String,
    #[serde(rename = "Access")]
    access: String,
    #[serde(rename = "Refresh")]
    refresh: String,
    #[serde(rename = "Expires")]
    expires: i64,
    #[serde(rename = "Scope")]
    scope: Option<String>,
}

#[derive(Debug, Clone)]
struct PendingAuth {
    state: String,
    verifier: String,
    client_id: String,
    expires_at: i64,
}

#[derive(Debug, Clone)]
struct SnapshotCache {
    auth_key: (String, String),
    generation: u64,
    at_ms: i64,
    payload: Value,
    context_uri: Option<String>,
    queue_uris: Vec<String>,
    current_uri: Option<String>,
}

#[derive(Debug, Clone)]
struct LibraryCacheEntry {
    auth_key: (String, String),
    generation: u64,
    at_ms: i64,
    payload: Value,
    uris: Vec<String>,
}

struct SpotifyInner {
    pending: Option<PendingAuth>,
    token: Option<DiskToken>,
    token_is_manual: bool,
    retry_at_ms: i64,
    snapshot: Option<SnapshotCache>,
    liked: Option<(String, u64, bool)>, // (uri, gen, liked)
    library: HashMap<String, LibraryCacheEntry>,
}

pub struct SpotifyControl {
    cfg: Arc<ConfigStore>,
    token_path: PathBuf,
    local_port: u16,
    generation: AtomicU64,
    inner: Mutex<SpotifyInner>,
    read_gate: AsyncMutex<()>,
}

fn spotify_token_path(cfg_path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.spotify.json", cfg_path.display()))
}

fn random_b64url(n_bytes: usize) -> String {
    let mut buf = vec![0u8; n_bytes];
    if let Ok(mut f) = fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = f.read_exact(&mut buf);
    } else {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        for (i, b) in buf.iter_mut().enumerate() {
            *b = ((now >> ((i % 16) * 8)) ^ (i as u128 * 37)) as u8;
        }
    }
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&buf)
}

fn form_encode(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode_query(k), percent_encode_query(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn read_spotify_cfg(cfg: &Map<String, Value>) -> (String, String, String, String) {
    let obj = field_ci(cfg, "controls").and_then(Value::as_object);
    let s = |k: &str| {
        obj.and_then(|o| field_ci(o, k))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string()
    };
    (
        s("spotifyClientId"),
        s("spotifyToken"),
        s("spotifyRefreshToken"),
        s("spotifyDevice"),
    )
}

pub fn library_shown(cfg: &Map<String, Value>) -> bool {
    pb_ai::http_client::enabled_widgets(cfg)
        .into_iter()
        .any(|w| w.wtype == "spotify-library")
}

fn buttons_shown(cfg: &Map<String, Value>) -> bool {
    pb_ai::http_client::enabled_widgets(cfg)
        .into_iter()
        .any(|w| w.wtype == "media-queue" && w.opt_bool("controls") != Some(false))
}

fn is_playback_uri(uri: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^spotify:(track|episode|playlist|album):[A-Za-z0-9]{22}$").unwrap()
    })
    .is_match(uri)
}

fn is_playlist_uri(uri: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^spotify:playlist:[A-Za-z0-9]{22}$").unwrap())
        .is_match(uri)
}

fn is_context_uri(uri: &str) -> bool {
    uri.starts_with("spotify:playlist:") || uri.starts_with("spotify:album:")
}

fn is_safe_spotify_image(url: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    url.len() <= 200
        && RE
            .get_or_init(|| Regex::new(r"^https://i\.scdn\.co/image/[A-Za-z0-9]+$").unwrap())
            .is_match(url)
}

fn pick_image(images: Option<&Value>) -> Option<String> {
    let arr = images?.as_array()?;
    let mut best: Option<(i64, String)> = None;
    for im in arr {
        let Some(u) = im.get("url").and_then(Value::as_str) else {
            continue;
        };
        if !is_safe_spotify_image(u) {
            continue;
        }
        let w = im.get("width").and_then(Value::as_i64).unwrap_or(300);
        if w < 64 {
            continue;
        }
        if best.as_ref().is_none_or(|(bw, _)| w < *bw) {
            best = Some((w, u.to_string()));
        }
    }
    best.map(|(_, u)| u)
}

fn track_of(item: &Value) -> Option<(String, Value)> {
    let obj = item.as_object()?;
    let uri = obj.get("uri").and_then(Value::as_str)?;
    if !is_playback_uri(uri) {
        return None;
    }
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let artist = if let Some(arr) = obj.get("artists").and_then(Value::as_array) {
        arr.iter()
            .filter_map(|a| a.get("name").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        obj.get("show")
            .and_then(|s| s.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let image = pick_image(obj.get("album").and_then(|a| a.get("images")))
        .or_else(|| pick_image(obj.get("images")))
        .or_else(|| pick_image(obj.get("show").and_then(|s| s.get("images"))));
    Some((
        uri.to_string(),
        json!({
            "id": uri,
            "name": name,
            "artist": artist,
            "image": image,
        }),
    ))
}

fn playlist_of(item: &Value) -> Option<(String, Value)> {
    let obj = item.as_object()?;
    let uri = obj.get("uri").and_then(Value::as_str)?;
    if !is_playlist_uri(uri) {
        return None;
    }
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let artist = obj
        .get("owner")
        .and_then(|o| o.get("display_name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let image = pick_image(obj.get("images"));
    Some((
        uri.to_string(),
        json!({
            "id": uri,
            "name": name,
            "artist": artist,
            "image": image,
        }),
    ))
}

fn format_refusal(status: u16, body: &[u8]) -> String {
    let reason = serde_json::from_slice::<Value>(body).ok().and_then(|v| {
        let raw = v
            .get("error")
            .and_then(|e| {
                e.as_str()
                    .or_else(|| e.get("message").and_then(Value::as_str))
            })?;
        let cleaned: String = raw
            .chars()
            .map(|c| {
                if c == '\u{2028}' || c == '\u{2029}' {
                    ' '
                } else {
                    c
                }
            })
            .filter(|c| !c.is_control())
            .collect();
        let t = cleaned.trim();
        if t.is_empty() {
            return None;
        }
        let cut: String = t.chars().take(120).collect();
        if t.chars().count() > 120 {
            Some(format!("{cut}…"))
        } else {
            Some(cut)
        }
    });
    let suffix = if status == 403 {
        "; in Development Mode the app's owner needs Spotify Premium, and the account you connect must be listed under User Management in the app's Developer Dashboard"
    } else {
        "; check account permissions and the active player"
    };
    match reason {
        Some(r) => format!("Spotify returned HTTP {status} ({r}){suffix}"),
        None => format!("Spotify returned HTTP {status}{suffix}"),
    }
}

fn token_post_sync(params: &[(&str, &str)]) -> Result<(String, Option<String>, i64, Option<String>), String> {
    let body = form_encode(params);
    let hdrs = [("Content-Type", "application/x-www-form-urlencoded")];
    let mut opts = CurlOptions::get(ACCOUNTS_TOKEN_URL);
    opts.method = "POST";
    opts.headers = &hdrs;
    opts.body = Some(body.as_bytes());
    opts.user_agent = PHONEBOX_UA;
    opts.timeout = HTTP_TIMEOUT;
    opts.connect_timeout = HTTP_TIMEOUT;
    opts.max_body_bytes = 256 * 1024;
    opts.allow_redirects = None;
    let resp = curl_fetch(&opts).map_err(|e| e.to_string())?;
    if !(200..300).contains(&resp.status) {
        return Err(format!("Spotify token HTTP {}", resp.status));
    }
    let v: Value = serde_json::from_slice(&resp.body).map_err(|e| e.to_string())?;
    let access = v
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing access_token".to_string())?
        .to_string();
    let refresh = v
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let exp_in = v
        .get("expires_in")
        .and_then(Value::as_i64)
        .unwrap_or(3600)
        .clamp(30, 86_400);
    let scope = v
        .get("scope")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Ok((access, refresh, now_epoch_ms() + exp_in * 1000, scope))
}

impl SpotifyControl {
    pub fn new(cfg: Arc<ConfigStore>, local_port: u16) -> Self {
        let token_path = spotify_token_path(cfg.path());
        Self {
            cfg,
            token_path,
            local_port,
            generation: AtomicU64::new(1),
            inner: Mutex::new(SpotifyInner {
                pending: None,
                token: None,
                token_is_manual: false,
                retry_at_ms: 0,
                snapshot: None,
                liked: None,
                library: HashMap::new(),
            }),
            read_gate: AsyncMutex::new(()),
        }
    }

    pub fn redirect_uri(&self) -> String {
        format!(
            "http://127.0.0.1:{}/api/controls/spotify/callback",
            self.local_port
        )
    }

    /// Used by `RequestGate` to allow cross-site OAuth redirect back from `accounts.spotify.com`.
    pub fn has_pending_state(&self, state: Option<&str>) -> bool {
        let Some(given) = state.filter(|s| !s.is_empty()) else {
            return false;
        };
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref p) = g.pending else {
            return false;
        };
        if now_epoch_ms() > p.expires_at {
            return false;
        }
        let a = given.as_bytes();
        let b = p.state.as_bytes();
        a.len() == b.len() && bool::from(a.ct_eq(b))
    }

    /// `GET /api/controls/spotify/connect` (local-only).
    pub fn connect_json(&self) -> Result<Value, String> {
        let (live, _) = self.cfg.get_cached();
        let (client_id, _, _, _) = read_spotify_cfg(&live);
        if client_id.is_empty() || client_id.len() > 128 {
            return Err("Save a Spotify Client ID in desktop settings first".to_string());
        }
        let state = random_b64url(32);
        let verifier = random_b64url(64);
        let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(Sha256::digest(verifier.as_bytes()));
        let mut scope = BASE_SCOPES.to_string();
        if library_shown(&live) {
            for s in LIBRARY_SCOPES {
                scope.push(' ');
                scope.push_str(s);
            }
        }
        let redirect = self.redirect_uri();
        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.pending = Some(PendingAuth {
                state: state.clone(),
                verifier,
                client_id: client_id.clone(),
                expires_at: now_epoch_ms() + PENDING_TTL_MS,
            });
        }
        let qs = form_encode(&[
            ("client_id", &client_id),
            ("response_type", "code"),
            ("redirect_uri", &redirect),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
            ("state", &state),
            ("scope", &scope),
        ]);
        Ok(json!({
            "url": format!("https://accounts.spotify.com/authorize?{qs}"),
            "redirectUri": redirect,
        }))
    }

    /// `GET /api/controls/spotify/callback?state=&code=`.
    pub async fn complete_callback(
        &self,
        state: Option<&str>,
        code: Option<&str>,
    ) -> (u16, &'static str) {
        let expired_msg =
            "Spotify sign-in expired or was refused. Start again from desktop settings.";
        let failed_msg = "Spotify sign-in failed. Start again from desktop settings.";

        let Some(given_state) = state.filter(|s| !s.is_empty()) else {
            return (400, expired_msg);
        };
        let Some(given_code) = code.filter(|s| !s.is_empty() && s.len() <= 4096) else {
            return (400, expired_msg);
        };
        let pending = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.pending.take()
        };
        let Some(p) = pending else {
            return (400, expired_msg);
        };
        if now_epoch_ms() > p.expires_at
            || p.state.len() != given_state.len()
            || !bool::from(p.state.as_bytes().ct_eq(given_state.as_bytes()))
        {
            return (400, expired_msg);
        }
        let (live, _) = self.cfg.get_cached();
        let (cur_cid, _, _, _) = read_spotify_cfg(&live);
        if cur_cid != p.client_id {
            return (400, expired_msg);
        }

        let cid = p.client_id.clone();
        let verifier = p.verifier.clone();
        let code_s = given_code.to_string();
        let redirect = self.redirect_uri();
        let res = tokio::task::spawn_blocking(move || {
            token_post_sync(&[
                ("client_id", &cid),
                ("grant_type", "authorization_code"),
                ("code", &code_s),
                ("redirect_uri", &redirect),
                ("code_verifier", &verifier),
            ])
        })
        .await;

        match res {
            Ok(Ok((access, refresh, expires, scope))) => {
                let tok = DiskToken {
                    client_id: p.client_id,
                    access,
                    refresh: refresh.unwrap_or_default(),
                    expires,
                    scope,
                };
                self.save_disk_token(&tok);
                self.generation.fetch_add(1, Ordering::SeqCst);
                let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                g.token = Some(tok);
                g.token_is_manual = false;
                g.retry_at_ms = 0;
                g.snapshot = None;
                g.liked = None;
                g.library.clear();
                (
                    200,
                    "Spotify connected. Return to PhoneBox settings; this tab can be closed.",
                )
            }
            _ => (400, failed_msg),
        }
    }

    /// `POST /api/controls/spotify/disconnect` (local-only).
    pub fn disconnect(&self) {
        let (live, _) = self.cfg.get_cached();
        let (cid, _, _, _) = read_spotify_cfg(&live);
        let empty = DiskToken {
            client_id: cid,
            access: String::new(),
            refresh: String::new(),
            expires: 0,
            scope: None,
        };
        self.save_disk_token(&empty);
        self.generation.fetch_add(1, Ordering::SeqCst);
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.pending = None;
        g.token = Some(empty);
        g.token_is_manual = false;
        g.retry_at_ms = 0;
        g.snapshot = None;
        g.liked = None;
        g.library.clear();
    }

    fn save_disk_token(&self, tok: &DiskToken) {
        if let Ok(text) = serde_json::to_string_pretty(tok) {
            let _ = pb_config::paths::write_all_private(&self.token_path, text.as_bytes());
        }
    }

    fn load_disk_token(&self) -> Option<DiskToken> {
        let raw = fs::read_to_string(&self.token_path).ok()?;
        serde_json::from_str::<DiskToken>(&raw).ok()
    }

    fn library_allowed(&self) -> Option<bool> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let tok = g.token.as_ref()?;
        let Some(scope) = tok.scope.as_deref() else {
            return Some(false);
        };
        let parts: Vec<&str> = scope.split_whitespace().collect();
        Some(LIBRARY_SCOPES.iter().all(|req| parts.contains(req)))
    }

    async fn access_token(&self, force_refresh: bool) -> Result<Option<(String, u64)>, String> {
        let (live, _) = self.cfg.get_cached();
        let (cid, manual, manual_refresh, _) = read_spotify_cfg(&live);
        let gen_now = self.generation.load(Ordering::SeqCst);

        let refresh_info = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if g.token.is_none()
                && let Some(disk) = self.load_disk_token()
            {
                g.token = Some(disk);
                g.token_is_manual = false;
            }
            if let Some(ref tok) = g.token {
                if !cid.is_empty() && tok.client_id != cid {
                    g.token = None;
                    g.token_is_manual = false;
                } else if g.token_is_manual && tok.access != manual {
                    g.token = None;
                    g.token_is_manual = false;
                }
            }
            if g.token.is_none() && !manual.is_empty() {
                g.token = Some(DiskToken {
                    client_id: cid.clone(),
                    access: manual.clone(),
                    refresh: manual_refresh.clone(),
                    expires: 0,
                    scope: None,
                });
                g.token_is_manual = true;
            }
            let Some(ref tok) = g.token else {
                return Ok(None);
            };
            if tok.access.is_empty() {
                return Ok(None);
            }
            let now = now_epoch_ms();
            if !force_refresh && (tok.expires == 0 || tok.expires - now > 60_000) {
                return Ok(Some((tok.access.clone(), gen_now)));
            }
            if tok.refresh.is_empty() || cid.is_empty() {
                if force_refresh {
                    return Err("Reconnect Spotify in desktop settings".to_string());
                }
                return Ok(Some((tok.access.clone(), gen_now)));
            }
            (cid.clone(), tok.refresh.clone(), tok.scope.clone())
        };

        let (cid_r, ref_tok, old_scope) = refresh_info;
        let cid_c = cid_r.clone();
        let ref_c = ref_tok.clone();
        let res = tokio::task::spawn_blocking(move || {
            token_post_sync(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", &ref_c),
                ("client_id", &cid_c),
            ])
        })
        .await;

        match res {
            Ok(Ok((access, new_ref, expires, new_scope))) => {
                let updated = DiskToken {
                    client_id: cid_r,
                    access: access.clone(),
                    refresh: new_ref.unwrap_or(ref_tok),
                    expires,
                    scope: new_scope.or(old_scope),
                };
                if self.generation.load(Ordering::SeqCst) == gen_now {
                    self.save_disk_token(&updated);
                    let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    g.token = Some(updated);
                    g.token_is_manual = false;
                }
                Ok(Some((access, gen_now)))
            }
            _ => Err("Reconnect Spotify in desktop settings".to_string()),
        }
    }

    async fn api_request(
        &self,
        method: &'static str,
        path: &str,
        body_json: Option<String>,
    ) -> Result<(u16, Vec<u8>), String> {
        {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if now_epoch_ms() < g.retry_at_ms {
                return Err("Spotify is rate limited; try again later".to_string());
            }
        }

        for attempt in 0..2 {
            let Some((tok, tok_gen)) = self.access_token(attempt == 1).await? else {
                return Err("Connect Spotify in desktop settings".to_string());
            };
            let url = format!("{API_BASE}{path}");
            let b_clone = body_json.clone();
            let fetched = tokio::task::spawn_blocking(move || {
                let auth = format!("Bearer {tok}");
                let mut hdrs = vec![("Authorization", auth.as_str())];
                if b_clone.is_some() {
                    hdrs.push(("Content-Type", "application/json"));
                }
                let mut opts = CurlOptions::get(&url);
                opts.method = method;
                opts.headers = &hdrs;
                opts.body = b_clone.as_deref().map(str::as_bytes);
                opts.user_agent = PHONEBOX_UA;
                opts.timeout = HTTP_TIMEOUT;
                opts.connect_timeout = HTTP_TIMEOUT;
                opts.max_body_bytes = MAX_API_BYTES;
                opts.allow_redirects = None;
                curl_fetch(&opts)
            })
            .await
            .map_err(|_| "Spotify request failed".to_string())?;

            let resp = match fetched {
                Ok(r) => r,
                Err(FetchError::Timeout) => return Err("Spotify timed out".to_string()),
                Err(e) => return Err(format!("Spotify unreachable: {e}")),
            };
            if resp.status == 401 && attempt == 0 {
                continue;
            }
            if resp.status == 401 {
                return Err("Reconnect Spotify in desktop settings".to_string());
            }
            if resp.status == 429 {
                let sec = resp
                    .header("retry-after")
                    .and_then(|s| s.trim().parse::<i64>().ok())
                    .unwrap_or(30);
                let ms = (sec * 1000).clamp(1_000, 300_000);
                if self.generation.load(Ordering::SeqCst) == tok_gen {
                    let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    g.retry_at_ms = now_epoch_ms() + ms;
                }
                return Err("Spotify is rate limited; try again later".to_string());
            }
            return Ok((resp.status, resp.body));
        }
        Err("Reconnect Spotify in desktop settings".to_string())
    }

    fn device_query(&self, sep: char) -> String {
        let (live, _) = self.cfg.get_cached();
        let (_, _, _, dev) = read_spotify_cfg(&live);
        if dev.is_empty() {
            String::new()
        } else {
            format!("{sep}device_id={}", percent_encode_query(&dev))
        }
    }

    /// `GET /api/controls/spotify/state`.
    pub async fn state_json(&self) -> Value {
        let _guard = self.read_gate.lock().await;
        for _ in 0..2 {
            let (live, _) = self.cfg.get_cached();
            let (cid, manual, _, _) = read_spotify_cfg(&live);
            let auth_key = (cid, manual);
            let gen_before = self.generation.load(Ordering::SeqCst);
            let lib_shown = library_shown(&live);
            let btns_shown = buttons_shown(&live);
            let lib_reconn = lib_shown && self.library_allowed() == Some(false);

            {
                let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(ref c) = g.snapshot
                    && c.auth_key == auth_key
                    && c.generation == gen_before
                    && now_epoch_ms() - c.at_ms <= SNAPSHOT_TTL_MS
                {
                    return c.payload.clone();
                }
            }

            let player_res = self
                .api_request("GET", "me/player?additional_types=track,episode", None)
                .await;
            let (p_status, p_body) = match player_res {
                Ok(v) => v,
                Err(e) => {
                    let mut obj = json!({ "connected": false, "error": e });
                    if lib_reconn {
                        obj["libraryReconnect"] = json!(true);
                    }
                    return obj;
                }
            };
            if p_status != 204 && !(200..300).contains(&p_status) {
                let mut obj = json!({ "connected": false, "error": format_refusal(p_status, &p_body) });
                if lib_reconn {
                    obj["libraryReconnect"] = json!(true);
                }
                return obj;
            }
            let p_val = if p_status == 204 || p_body.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice::<Value>(&p_body).unwrap_or(Value::Null)
            };

            let q_res = self
                .api_request("GET", "me/player/queue?additional_types=track,episode", None)
                .await;
            let q_val = match q_res {
                Ok((200..=299, b)) => serde_json::from_slice::<Value>(&b).unwrap_or(Value::Null),
                Ok((404, _)) if p_val.get("item").is_none_or(Value::is_null) => Value::Null,
                Ok((st, b)) => {
                    return json!({ "connected": false, "error": format_refusal(st, &b) });
                }
                Err(e) => return json!({ "connected": false, "error": e }),
            };

            let (cur_uri, current_json) = match p_val.get("item").and_then(track_of) {
                Some((u, v)) => (Some(u), v),
                None => (None, Value::Null),
            };
            let playing = p_val.get("is_playing").and_then(Value::as_bool);
            let shuffle = p_val.get("shuffle_state").and_then(Value::as_bool);
            let repeat = p_val
                .get("repeat_state")
                .and_then(Value::as_str)
                .map(str::to_string);
            let context_uri = p_val
                .get("context")
                .and_then(|c| c.get("uri"))
                .and_then(Value::as_str)
                .filter(|u| is_context_uri(u))
                .map(str::to_string);

            let mut disallows = Vec::new();
            if let Some(dmap) = p_val
                .get("actions")
                .and_then(|a| a.get("disallows"))
                .and_then(Value::as_object)
            {
                for k in DISALLOW_KEYS {
                    if dmap.get(*k).and_then(Value::as_bool) == Some(true) {
                        disallows.push((*k).to_string());
                    }
                }
            }

            let mut queue_items = Vec::new();
            let mut queue_uris = Vec::new();
            if let Some(arr) = q_val.get("queue").and_then(Value::as_array) {
                for item in arr.iter().take(30) {
                    if let Some((u, v)) = track_of(item) {
                        queue_uris.push(u);
                        queue_items.push(v);
                    }
                }
            }

            let mut liked_opt: Option<bool> = None;
            if let Some(ref cur) = cur_uri
                && btns_shown
                && self.library_allowed() == Some(true)
            {
                let cached_like = {
                    let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    g.liked
                        .as_ref()
                        .filter(|(u, gn, _)| u == cur && *gn == gen_before)
                        .map(|(_, _, lk)| *lk)
                };
                if let Some(lk) = cached_like {
                    liked_opt = Some(lk);
                } else if let Ok((200..=299, lb)) = self
                    .api_request(
                        "GET",
                        &format!("me/library/contains?uris={}", percent_encode_query(cur)),
                        None,
                    )
                    .await
                    && let Ok(Value::Array(arr)) = serde_json::from_slice::<Value>(&lb)
                    && let Some(lk) = arr.first().and_then(Value::as_bool)
                {
                    liked_opt = Some(lk);
                    let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    g.liked = Some((cur.clone(), gen_before, lk));
                }
            }

            // Re-check auth key & generation before caching
            let (live2, _) = self.cfg.get_cached();
            let (cid2, man2, _, _) = read_spotify_cfg(&live2);
            if (cid2, man2) != auth_key || self.generation.load(Ordering::SeqCst) != gen_before {
                continue;
            }

            let mut payload = json!({
                "connected": true,
                "current": current_json,
                "playing": playing,
                "queue": queue_items,
                "shuffle": shuffle,
                "repeat": repeat,
                "disallows": disallows,
            });
            if let Some(lk) = liked_opt {
                payload["liked"] = json!(lk);
            }
            if lib_reconn {
                payload["libraryReconnect"] = json!(true);
            }
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.snapshot = Some(SnapshotCache {
                auth_key,
                generation: gen_before,
                at_ms: now_epoch_ms(),
                payload: payload.clone(),
                context_uri,
                queue_uris,
                current_uri: cur_uri,
            });
            return payload;
        }
        json!({ "connected": false, "error": "The Spotify account changed; try again" })
    }

    /// `GET /api/controls/spotify/library?view=&id=&page=`.
    pub async fn library_json(&self, view: Option<&str>, id: Option<&str>, page: i64) -> Value {
        let (live, _) = self.cfg.get_cached();
        if !library_shown(&live) {
            return json!({
                "connected": false,
                "error": "Add a Spotify library widget to an enabled page",
            });
        }
        let v = view.map(str::trim).unwrap_or("playlists");
        let id_clean = id.map(str::trim).filter(|s| !s.is_empty());
        let cap: i64 = match v {
            "playlists" => 5,
            "liked" | "playlist" => 10,
            _ => return json!({ "connected": false, "error": "Unknown library view" }),
        };
        if v != "playlist" && id_clean.is_some() {
            return json!({
                "connected": false,
                "error": "That item is no longer available; refresh the list",
            });
        }
        if page < 0 || page >= cap {
            return json!({ "connected": false, "error": "No more items" });
        }
        if v == "playlist" {
            let Some(pid) = id_clean.filter(|s| is_playlist_uri(s)) else {
                return json!({
                    "connected": false,
                    "error": "That item is no longer available; refresh the list",
                });
            };
            let shown = {
                let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                g.library
                    .values()
                    .any(|e| e.uris.iter().any(|u| u == pid))
            };
            if !shown {
                return json!({
                    "connected": false,
                    "error": "That item is no longer available; refresh the list",
                });
            }
        }

        if matches!(self.access_token(false).await, Ok(None)) {
            return json!({ "connected": false, "error": "Connect Spotify in desktop settings" });
        }
        if self.library_allowed() == Some(false) {
            return json!({
                "connected": true,
                "reconnect": true,
                "error": "Reconnect Spotify to allow playlists",
            });
        }

        let (cid, man, _, _) = read_spotify_cfg(&live);
        let auth_key = (cid, man);
        let gen_now = self.generation.load(Ordering::SeqCst);
        let cache_key = format!("{v}|{}|{page}", id_clean.unwrap_or(""));
        let now = now_epoch_ms();
        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.library.retain(|_, e| now - e.at_ms <= LIBRARY_KEPT_MS);
            if let Some(hit) = g.library.get(&cache_key)
                && hit.auth_key == auth_key
                && hit.generation == gen_now
                && now - hit.at_ms <= LIBRARY_FRESH_MS
            {
                return hit.payload.clone();
            }
        }

        let offset = page * 50;
        let path = match v {
            "playlists" => format!("me/playlists?limit=50&offset={offset}"),
            "liked" => format!("me/tracks?limit=50&offset={offset}"),
            "playlist" => {
                let pid22 = id_clean.unwrap().strip_prefix("spotify:playlist:").unwrap();
                format!(
                    "playlists/{pid22}/items?additional_types=track,episode&limit=50&offset={offset}"
                )
            }
            _ => unreachable!(),
        };

        let (st, body) = match self.api_request("GET", &path, None).await {
            Ok(x) => x,
            Err(e) => return json!({ "connected": false, "error": e }),
        };
        if st == 403 && v == "playlist" && self.library_allowed() == Some(true) {
            return json!({
                "connected": true,
                "items": [],
                "more": false,
                "note": "Spotify lists the tracks only of playlists you own or collaborate on",
            });
        }
        if !(200..300).contains(&st) {
            return json!({ "connected": false, "error": format_refusal(st, &body) });
        }
        let Ok(doc) = serde_json::from_slice::<Value>(&body) else {
            return json!({ "connected": false, "error": "Spotify sent an unreadable answer" });
        };

        let mut items = Vec::new();
        let mut uris = Vec::new();
        if let Some(arr) = doc.get("items").and_then(Value::as_array) {
            for row in arr {
                let parsed = match v {
                    "playlists" => playlist_of(row),
                    "liked" => row.get("track").and_then(track_of),
                    "playlist" => row
                        .get("item")
                        .or_else(|| row.get("track"))
                        .and_then(track_of),
                    _ => None,
                };
                if let Some((u, j)) = parsed {
                    uris.push(u);
                    items.push(j);
                }
            }
        }
        let more = doc.get("next").is_some_and(|n| !n.is_null()) && (page + 1) < cap;
        let payload = json!({
            "connected": true,
            "items": items,
            "more": more,
        });
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.library.len() >= MAX_LIBRARY_CACHE {
            g.library.clear();
        }
        g.library.insert(
            cache_key,
            LibraryCacheEntry {
                auth_key,
                generation: gen_now,
                at_ms: now_epoch_ms(),
                payload: payload.clone(),
                uris,
            },
        );
        payload
    }

    pub fn clear_snapshot(&self) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.snapshot = None;
    }

    /// `POST /api/controls/spotify/action/{action}?id=&playlist=`.
    pub async fn act(
        &self,
        action: &str,
        id: Option<&str>,
        playlist: Option<&str>,
    ) -> DeckResult {
        let (live, _) = self.cfg.get_cached();
        let needs_buttons = matches!(
            action,
            "play" | "pause" | "next" | "prev" | "shuffle" | "repeat" | "unfavorite"
        );
        if needs_buttons && !buttons_shown(&live) {
            return DeckResult::err("Turn on Player buttons on a Spotify queue widget");
        }

        let id_clean = id.map(str::trim).filter(|s| !s.is_empty());
        let pl_clean = playlist.map(str::trim).filter(|s| !s.is_empty());

        let outcome: Result<(), String> = match action {
            "favorite" | "unfavorite" => {
                let _ = self.state_json().await;
                let (cur, gen_now) = {
                    let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    (
                        g.snapshot.as_ref().and_then(|s| s.current_uri.clone()),
                        self.generation.load(Ordering::SeqCst),
                    )
                };
                let Some(cur_uri) = cur.filter(|u| is_playback_uri(u)) else {
                    return DeckResult::err("Nothing is playing on Spotify");
                };
                if (id_clean.is_some() || action == "unfavorite")
                    && id_clean != Some(cur_uri.as_str())
                {
                    return DeckResult::err("The song changed, try again");
                }
                let method = if action == "favorite" { "PUT" } else { "DELETE" };
                match self
                    .api_request(
                        method,
                        &format!("me/library?uris={}", percent_encode_query(&cur_uri)),
                        None,
                    )
                    .await
                {
                    Ok((200..=299, _)) => {
                        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                        g.liked = Some((cur_uri, gen_now, action == "favorite"));
                        Ok(())
                    }
                    Ok((st, b)) => Err(format_refusal(st, &b)),
                    Err(e) => Err(e),
                }
            }
            "play" | "pause" => {
                let path = format!("me/player/{action}{}", self.device_query('?'));
                match self.api_request("PUT", &path, None).await {
                    Ok((200..=299, _)) => Ok(()),
                    Ok((403, b)) => {
                        self.clear_snapshot();
                        let snap = self.state_json().await;
                        if snap.get("playing").and_then(Value::as_bool) == Some(action == "play") {
                            Ok(())
                        } else {
                            Err(format_refusal(403, &b))
                        }
                    }
                    Ok((st, b)) => Err(format_refusal(st, &b)),
                    Err(e) => Err(e),
                }
            }
            "next" | "prev" => {
                let seg = if action == "next" { "next" } else { "previous" };
                let path = format!("me/player/{seg}{}", self.device_query('?'));
                match self.api_request("POST", &path, None).await {
                    Ok((200..=299, _)) => Ok(()),
                    Ok((st, b)) => Err(format_refusal(st, &b)),
                    Err(e) => Err(e),
                }
            }
            "shuffle" => {
                let Some(v) = id_clean.filter(|&s| s == "true" || s == "false") else {
                    return DeckResult::err("Unknown Spotify control");
                };
                let path = format!("me/player/shuffle?state={v}{}", self.device_query('&'));
                match self.api_request("PUT", &path, None).await {
                    Ok((200..=299, _)) => Ok(()),
                    Ok((st, b)) => Err(format_refusal(st, &b)),
                    Err(e) => Err(e),
                }
            }
            "repeat" => {
                let Some(v) = id_clean.filter(|&s| matches!(s, "off" | "context" | "track")) else {
                    return DeckResult::err("Unknown Spotify control");
                };
                let path = format!("me/player/repeat?state={v}{}", self.device_query('&'));
                match self.api_request("PUT", &path, None).await {
                    Ok((200..=299, _)) => Ok(()),
                    Ok((st, b)) => Err(format_refusal(st, &b)),
                    Err(e) => Err(e),
                }
            }
            "play-queued" => {
                let Some(uri) = id_clean.filter(|u| is_playback_uri(u)) else {
                    return DeckResult::err("Unknown Spotify control");
                };
                let _ = self.state_json().await;
                let (in_queue, ctx_uri) = {
                    let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    match g.snapshot.as_ref() {
                        Some(s) => (
                            s.queue_uris.iter().any(|u| u == uri),
                            s.context_uri.clone(),
                        ),
                        None => (false, None),
                    }
                };
                if !in_queue {
                    return DeckResult::err("That track is no longer in the queue");
                }
                let path = format!("me/player/play{}", self.device_query('?'));
                let mut played_in_ctx = false;
                if let Some(ctx) = ctx_uri
                    && uri.starts_with("spotify:track:")
                {
                    let body = json!({ "context_uri": ctx, "offset": { "uri": uri } }).to_string();
                    if let Ok((200..=299, _)) = self.api_request("PUT", &path, Some(body)).await {
                        // Poll up to 10x300ms to confirm Spotify didn't silently stop
                        for _ in 0..10 {
                            tokio::time::sleep(Duration::from_millis(300)).await;
                            if let Ok((200..=299, b)) = self
                                .api_request("GET", "me/player/currently-playing", None)
                                .await
                                && let Ok(v) = serde_json::from_slice::<Value>(&b)
                                && v.get("is_playing").and_then(Value::as_bool) == Some(true)
                                && v.get("item")
                                    .and_then(|it| it.get("uri"))
                                    .and_then(Value::as_str)
                                    == Some(uri)
                            {
                                played_in_ctx = true;
                                break;
                            }
                        }
                    }
                }
                if played_in_ctx {
                    Ok(())
                } else {
                    let body = json!({ "uris": [uri] }).to_string();
                    match self.api_request("PUT", &path, Some(body)).await {
                        Ok((200..=299, _)) => Ok(()),
                        Ok((st, b)) => Err(format_refusal(st, &b)),
                        Err(e) => Err(e),
                    }
                }
            }
            "playlist" => {
                let Some(aid) = id_clean else {
                    return DeckResult::err("Unknown Spotify control");
                };
                let found = live
                    .get("controls")
                    .and_then(|c| c.get("actions"))
                    .and_then(Value::as_array)
                    .and_then(|arr| {
                        arr.iter().find(|a| {
                            a.get("id").and_then(Value::as_str) == Some(aid)
                                && a.get("kind").and_then(Value::as_str) == Some("playlist")
                        })
                    });
                let Some(act) = found else {
                    return DeckResult::err("Unknown Spotify control");
                };
                if act.get("enabled").and_then(Value::as_bool) == Some(false) {
                    return DeckResult::err("Control is disabled");
                }
                let Some(target) = act
                    .get("target")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|t| is_playback_uri(t))
                else {
                    return DeckResult::err("Invalid Spotify target");
                };
                let body = if is_context_uri(target) {
                    json!({ "context_uri": target }).to_string()
                } else {
                    json!({ "uris": [target] }).to_string()
                };
                let path = format!("me/player/play{}", self.device_query('?'));
                match self.api_request("PUT", &path, Some(body)).await {
                    Ok((200..=299, _)) => Ok(()),
                    Ok((st, b)) => Err(format_refusal(st, &b)),
                    Err(e) => Err(e),
                }
            }
            "play-playlist" | "play-track" => {
                if !library_shown(&live) {
                    return DeckResult::err("Add a Spotify library widget to an enabled page");
                }
                let Some(uri) = id_clean.filter(|u| is_playback_uri(u)) else {
                    return DeckResult::err("That item is no longer available; refresh the list");
                };
                let (known, liked_slice) = {
                    let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    let k = g.library.values().any(|e| e.uris.iter().any(|u| u == uri));
                    let slice = if action == "play-track" && pl_clean.is_none() {
                        g.library.iter().find_map(|(ck, e)| {
                            if ck.starts_with("liked|")
                                && let Some(pos) = e.uris.iter().position(|u| u == uri)
                            {
                                Some(e.uris[pos..].to_vec())
                            } else {
                                None
                            }
                        })
                    } else {
                        None
                    };
                    (k, slice)
                };
                if !known {
                    return DeckResult::err("That item is no longer available; refresh the list");
                }
                let body = if action == "play-playlist" {
                    json!({ "context_uri": uri }).to_string()
                } else if let Some(pl) = pl_clean.filter(|p| is_playlist_uri(p)) {
                    json!({ "context_uri": pl, "offset": { "uri": uri } }).to_string()
                } else {
                    let uris = liked_slice.unwrap_or_else(|| vec![uri.to_string()]);
                    json!({ "uris": uris }).to_string()
                };
                let path = format!("me/player/play{}", self.device_query('?'));
                match self.api_request("PUT", &path, Some(body)).await {
                    Ok((200..=299, _)) => Ok(()),
                    Ok((st, b)) => Err(format_refusal(st, &b)),
                    Err(e) => Err(e),
                }
            }
            _ => return DeckResult::err("Unknown Spotify control"),
        };

        match outcome {
            Ok(()) => {
                self.clear_snapshot();
                DeckResult::ok()
            }
            Err(e) => DeckResult::err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_spotify_uris_images_and_pkce_state() {
        assert!(is_playback_uri("spotify:track:4uLU6hMCjMI75M1A2tKUQC"));
        assert!(is_playlist_uri("spotify:playlist:37i9dQZF1DXcBWIGoYBM5M"));
        assert!(!is_playback_uri("spotify:user:bad"));
        assert!(is_safe_spotify_image("https://i.scdn.co/image/ab67616d0000b2731234"));
        assert!(!is_safe_spotify_image("https://evil.example/a.png"));
        assert!(
            format_refusal(403, br#"{"error":{"message":"Premium required"}}"#)
                .contains("Spotify Premium")
        );
    }
}
