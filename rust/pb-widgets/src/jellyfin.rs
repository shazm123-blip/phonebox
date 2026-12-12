//! Demand-gated Jellyfin monitor & poster proxy (`JellyfinConfig.cs`, `JellyfinMonitor.cs`).
//! Zero background polling: only queries Jellyfin when `/api/jellyfin` is called and an enabled
//! page displays a `jellyfin` widget. Enforces local-network-only addresses for plain `http://`.

type UserLists = (Vec<JellyfinItem>, Vec<JellyfinItem>, Option<String>);

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pb_config::ConfigStore;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::{Mutex as AsyncMutex, Semaphore};
use url::Url;

use crate::net::{CurlOptions, FetchError, PHONEBOX_UA, curl_fetch, resolve_filtered};

const MAX_URL: usize = 2048;
const MAX_KEY: usize = 128;
const MAX_USER_NAME: usize = 200;
const OP_LIMIT: Duration = Duration::from_secs(8);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_JSON_BYTES: usize = 8 * 1024 * 1024;
const MAX_POSTER_BYTES: usize = 2 * 1024 * 1024;
const PLAYING_TTL: Duration = Duration::from_secs(8);
const LISTS_TTL: Duration = Duration::from_secs(60);
const MAX_PLAYING: usize = 6;
const MAX_ITEMS: usize = 12;
const LATEST_FIRST: usize = 100;
const LATEST_MORE: usize = 400;
const MAX_USERS: usize = 200;
const MAX_CACHED_POSTERS: usize = 64;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JellyfinItem {
    pub id: String,
    pub title: String,
    pub name: Option<String>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub year: Option<i64>,
    pub progress: Option<f64>,
    pub poster: Option<String>,
    pub tag: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JellyfinPlaying {
    pub item: JellyfinItem,
    pub user: Option<String>,
    pub device: Option<String>,
    pub paused: bool,
    pub position: Option<i64>,
    pub duration: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JellyfinSnapshot {
    pub state: String, // "off" | "setup" | "ok" | "error"
    pub error_kind: Option<String>,
    pub user_error: Option<String>,
    pub playing: Vec<JellyfinPlaying>,
    pub resume: Vec<JellyfinItem>,
    pub latest: Vec<JellyfinItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JellyfinUser {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JellyfinTestResult {
    pub ok: bool,
    pub error_kind: Option<String>,
    pub users: Vec<JellyfinUser>,
}

const MAX_POSTER_CACHE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct PosterBytes {
    pub data: Arc<[u8]>,
    pub content_type: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SettingsKey {
    server: String,
    api_key: String,
    user_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sections {
    playing: bool,
    resume: bool,
    latest: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct JobKey {
    settings: SettingsKey,
    sections: Sections,
}

struct CachedLists {
    settings: SettingsKey,
    at: Instant,
    resume: Vec<JellyfinItem>,
    latest: Vec<JellyfinItem>,
    user_error: Option<String>,
}

struct CachedSnap {
    job: JobKey,
    at: Instant,
    value: JellyfinSnapshot,
}

struct JellyfinCache {
    last: Option<CachedSnap>,
    lists: Option<CachedLists>,
    posters: HashMap<(SettingsKey, String, String), PosterBytes>,
    poster_bytes: usize,
}

pub struct JellyfinMonitor {
    cfg: Arc<ConfigStore>,
    gate: AsyncMutex<()>,
    poster_gate: Arc<Semaphore>,
    cache: Mutex<JellyfinCache>,
}

/// Local IP predicate matching `KlipperConfig.IsLocal` (loopback, RFC1918, 169.254/16, fe80::/10, fc00::/7).
pub fn is_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback()
                || o[0] == 10
                || (o[0] == 172 && (16..=31).contains(&o[1]))
                || (o[0] == 192 && o[1] == 168)
                || (o[0] == 169 && o[1] == 254)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local_ip(IpAddr::V4(v4));
            }
            let s = v6.segments()[0];
            v6.is_loopback() || (s & 0xffc0) == 0xfe80 || (s & 0xfe00) == 0xfc00
        }
    }
}

pub fn parse_server(raw: Option<&str>) -> Option<Url> {
    let t = raw?.trim();
    if t.is_empty()
        || t.len() > MAX_URL
        || t.chars().any(|c| c <= ' ' || matches!(c, '?' | '#' | '\\'))
    {
        return None;
    }
    let with_slash = format!("{}/", t.trim_end_matches('/'));
    let u = Url::parse(&with_slash).ok()?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return None;
    }
    let host = u.host_str().filter(|h| !h.is_empty())?;
    if !u.username().is_empty() || u.password().is_some() {
        return None;
    }
    if u.scheme() == "http" {
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        if let Ok(ip) = bare.parse::<IpAddr>()
            && !is_local_ip(ip)
        {
            return None;
        }
    }
    Some(u)
}

pub fn usable_key(raw: Option<&str>) -> bool {
    let Some(k) = raw.map(str::trim) else {
        return false;
    };
    (1..=MAX_KEY).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub fn clean_guid_id(raw: Option<&str>) -> Option<String> {
    let s: String = raw?
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .chars()
        .filter(|&c| c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(s)
    } else {
        None
    }
}

fn clean_text(raw: Option<&str>, max_len: usize) -> Option<String> {
    let s: String = raw?.chars().filter(|c| !c.is_control()).collect();
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let trunc: String = trimmed.chars().take(max_len).collect();
    let out = trunc.trim_end();
    if out.is_empty() {
        None
    } else {
        Some(out.to_string())
    }
}

fn clean_tag(raw: Option<&str>) -> Option<String> {
    let t = raw?.trim();
    if (1..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Some(t.to_string())
    } else {
        None
    }
}

pub fn same_address(a: Option<&str>, b: Option<&str>) -> bool {
    let ta = a.map(str::trim).unwrap_or("");
    let tb = b.map(str::trim).unwrap_or("");
    match (Url::parse(ta), Url::parse(tb)) {
        (Ok(ua), Ok(ub)) => {
            ua.scheme().eq_ignore_ascii_case(ub.scheme())
                && ua
                    .host_str()
                    .unwrap_or("")
                    .eq_ignore_ascii_case(ub.host_str().unwrap_or(""))
                && ua.port_or_known_default() == ub.port_or_known_default()
                && ua.username() == ub.username()
                && ua.password() == ub.password()
                && ua.path().trim_end_matches('/') == ub.path().trim_end_matches('/')
                && ua.query() == ub.query()
        }
        _ => ta.trim_end_matches('/') == tb.trim_end_matches('/'),
    }
}

/// Exact port of `JellyfinConfig.Invalid(proposed, stored)` for `PUT /api/settings`.
pub fn validate_jellyfin_settings(
    proposed: &serde_json::Map<String, Value>,
    stored: &serde_json::Map<String, Value>,
) -> Option<&'static str> {
    let p = proposed.get("jellyfin").and_then(Value::as_object)?;
    let s = stored.get("jellyfin").and_then(Value::as_object);
    let p_enabled = matches!(p.get("enabled"), Some(Value::Bool(true)));
    let s_enabled = s.is_some_and(|o| matches!(o.get("enabled"), Some(Value::Bool(true))));
    let turned_on = p_enabled && !s_enabled;

    fn trim_field<'a>(o: Option<&'a serde_json::Map<String, Value>>, k: &str) -> Option<&'a str> {
        o.and_then(|m| m.get(k))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
    }
    let p_url = trim_field(Some(p), "url");
    let s_url = trim_field(s, "url");
    if let Some(u) = p_url
        && (turned_on || p_url != s_url)
        && parse_server(Some(u)).is_none()
    {
        return Some(
            "The Jellyfin address must start with https://, or with http:// for a server on your local network",
        );
    }
    let p_key = trim_field(Some(p), "apiKey");
    let s_key = trim_field(s, "apiKey");
    if let Some(k) = p_key
        && (turned_on || p_key != s_key)
        && !usable_key(Some(k))
    {
        return Some("The Jellyfin API key can only have letters and digits");
    }
    None
}

fn read_jellyfin_state(
    cfg: &serde_json::Map<String, Value>,
) -> (
    bool,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<Sections>,
) {
    let obj = cfg.get("jellyfin").and_then(Value::as_object);
    let enabled = obj.is_some_and(|o| matches!(o.get("enabled"), Some(Value::Bool(true))));
    let url = obj
        .and_then(|o| o.get("url"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let key = obj
        .and_then(|o| o.get("apiKey"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let user_id = obj
        .and_then(|o| o.get("userId"))
        .and_then(Value::as_str)
        .and_then(|s| clean_guid_id(Some(s)));

    let mut any = false;
    let mut playing = false;
    let mut resume = false;
    let mut latest = false;
    for w in pb_ai::http_client::enabled_widgets(cfg) {
        if w.wtype == "jellyfin" {
            any = true;
            if w.opt_bool("playing") != Some(false) {
                playing = true;
            }
            if w.opt_bool("resume") != Some(false) {
                resume = true;
            }
            if w.opt_bool("latest") != Some(false) {
                latest = true;
            }
        }
    }
    let sections = if any {
        Some(Sections {
            playing,
            resume,
            latest,
        })
    } else {
        None
    };
    (enabled, url, key, user_id, sections)
}

fn empty_snap(state: &str, error_kind: Option<&str>) -> JellyfinSnapshot {
    JellyfinSnapshot {
        state: state.to_string(),
        error_kind: error_kind.map(str::to_string),
        user_error: None,
        playing: Vec::new(),
        resume: Vec::new(),
        latest: Vec::new(),
    }
}

fn jellyfin_fetch(
    server: &Url,
    api_key: &str,
    rel_path: &str,
    user_id: Option<&str>,
    max_bytes: usize,
) -> Result<(Vec<u8>, Option<String>), &'static str> {
    let target = server.join(rel_path).map_err(|_| "config")?;
    let host = target.host_str().ok_or("config")?;
    let port = target
        .port_or_known_default()
        .unwrap_or(if target.scheme() == "https" { 443 } else { 80 });

    let resolve_pin = if target.scheme() == "http" {
        let ips = resolve_filtered(host, port, is_local_ip).map_err(|e| match e {
            FetchError::BlockedIp => "notLocal",
            FetchError::Dns(_) => "dns",
            _ => "other",
        })?;
        Some((host.to_string(), port, ips[0]))
    } else {
        None
    };

    let url_s = target.to_string();
    let auth = format!("MediaBrowser Token=\"{api_key}\"");
    let headers = [("Authorization", auth.as_str())];
    let mut opts = CurlOptions::get(&url_s);
    opts.headers = &headers;
    opts.user_agent = PHONEBOX_UA;
    opts.timeout = OP_LIMIT;
    opts.connect_timeout = CONNECT_TIMEOUT;
    opts.max_body_bytes = max_bytes;
    opts.allow_redirects = None;
    opts.no_proxy = true;
    opts.compressed = true;
    opts.resolve_ip = resolve_pin;

    let resp = curl_fetch(&opts).map_err(|e| match e {
        FetchError::Timeout => "timeout",
        FetchError::Dns(_) => "dns",
        FetchError::Refused(_) => "refused",
        FetchError::Tls(_) => "tls",
        FetchError::BlockedIp => "notLocal",
        FetchError::TooLarge | FetchError::Other(_) => "other",
    })?;

    match resp.status {
        200..=299 => {
            let ct = resp.content_type().map(str::to_string);
            Ok((resp.body, ct))
        }
        401 | 403 => Err("auth"),
        400 | 404 => {
            if user_id.is_some_and(|u| rel_path.contains(u)) {
                Err("noUser")
            } else {
                Err("notJellyfin")
            }
        }
        300..=399 => Err("redirect"),
        _ => Err("server"),
    }
}

fn jellyfin_get_json(
    server: &Url,
    api_key: &str,
    rel_path: &str,
    user_id: Option<&str>,
) -> Result<Value, &'static str> {
    let (bytes, _) = jellyfin_fetch(server, api_key, rel_path, user_id, MAX_JSON_BYTES)?;
    serde_json::from_slice(&bytes).map_err(|_| "notJellyfin")
}

fn parse_item(v: &Value) -> Option<(JellyfinItem, Option<String>)> {
    let obj = v.as_object()?;
    let id = clean_guid_id(obj.get("Id").and_then(Value::as_str))?;
    let series_id = clean_guid_id(obj.get("SeriesId").and_then(Value::as_str));
    let album_id = clean_guid_id(obj.get("AlbumId").and_then(Value::as_str));

    let (poster, tag) = if let (Some(sid), Some(st)) = (
        series_id.clone(),
        clean_tag(obj.get("SeriesPrimaryImageTag").and_then(Value::as_str)),
    ) {
        (Some(sid), Some(st))
    } else if let Some(pt) = clean_tag(
        obj.get("ImageTags")
            .and_then(|t| t.get("Primary"))
            .and_then(Value::as_str),
    ) {
        (Some(id.clone()), Some(pt))
    } else if let (Some(aid), Some(at)) = (
        album_id,
        clean_tag(obj.get("AlbumPrimaryImageTag").and_then(Value::as_str)),
    ) {
        (Some(aid), Some(at))
    } else {
        (None, None)
    };

    let progress = obj
        .get("UserData")
        .and_then(|u| u.get("PlayedPercentage"))
        .and_then(Value::as_f64)
        .filter(|p| p.is_finite() && *p > 0.0)
        .map(|p| p.min(100.0));

    let series_name = clean_text(obj.get("SeriesName").and_then(Value::as_str), 200);
    let item_type = obj.get("Type").and_then(Value::as_str).unwrap_or("");
    let (title, name, season, episode, year) = if let Some(sn) = series_name {
        (
            sn,
            clean_text(obj.get("Name").and_then(Value::as_str), 200),
            obj.get("ParentIndexNumber").and_then(Value::as_i64),
            obj.get("IndexNumber").and_then(Value::as_i64),
            None,
        )
    } else {
        let is_audio = item_type == "Audio";
        (
            clean_text(obj.get("Name").and_then(Value::as_str), 200)
                .unwrap_or_else(|| "?".to_string()),
            if is_audio {
                clean_text(obj.get("AlbumArtist").and_then(Value::as_str), 200)
            } else {
                None
            },
            None,
            None,
            if is_audio {
                None
            } else {
                obj.get("ProductionYear").and_then(Value::as_i64)
            },
        )
    };

    Some((
        JellyfinItem {
            id,
            title,
            name,
            season,
            episode,
            year,
            progress,
            poster,
            tag,
        },
        series_id,
    ))
}

fn fetch_playing_sync(server: &Url, key: &str) -> Result<Vec<JellyfinPlaying>, &'static str> {
    let val = jellyfin_get_json(server, key, "Sessions", None)?;
    let arr = val.as_array().ok_or("notJellyfin")?;
    let mut out = Vec::new();
    for s in arr {
        if out.len() >= MAX_PLAYING {
            break;
        }
        let Some(now_playing) = s.get("NowPlayingItem") else {
            continue;
        };
        let Some((mut item, _)) = parse_item(now_playing) else {
            continue;
        };
        let duration = now_playing
            .get("RunTimeTicks")
            .and_then(Value::as_i64)
            .filter(|&t| t > 0)
            .map(|t| t / 10_000_000);
        let play_state = s.get("PlayState");
        let position = play_state
            .and_then(|p| p.get("PositionTicks"))
            .and_then(Value::as_i64)
            .filter(|&t| t >= 0)
            .map(|t| t / 10_000_000);
        if let (Some(pos), Some(dur)) = (position, duration)
            && dur > 0
        {
            item.progress = Some((100.0 * (pos as f64) / (dur as f64)).min(100.0));
        }
        let paused = play_state
            .and_then(|p| p.get("IsPaused"))
            .and_then(Value::as_bool)
            == Some(true);
        out.push(JellyfinPlaying {
            item,
            user: clean_text(s.get("UserName").and_then(Value::as_str), 60),
            device: clean_text(s.get("DeviceName").and_then(Value::as_str), 60),
            paused,
            position,
            duration,
        });
    }
    Ok(out)
}

fn extract_items_list(val: &Value) -> Vec<(JellyfinItem, Option<String>)> {
    let Some(arr) = val.get("Items").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for raw in arr {
        if raw.get("LocationType").and_then(Value::as_str) == Some("Virtual") {
            continue;
        }
        if let Some(parsed) = parse_item(raw) {
            out.push(parsed);
        }
    }
    out
}

fn fetch_lists_sync(
    server: &Url,
    key: &str,
    user_id: &str,
    want_resume: bool,
    want_latest: bool,
) -> Result<UserLists, &'static str> {
    let mut resume = Vec::new();
    if want_resume {
        let started_res = jellyfin_get_json(
            server,
            key,
            &format!("Users/{user_id}/Items/Resume?MediaTypes=Video&Limit={MAX_ITEMS}"),
            Some(user_id),
        );
        let started_val = match started_res {
            Ok(v) => v,
            Err("noUser") => return Ok((Vec::new(), Vec::new(), Some("unknown".to_string()))),
            Err(e) => return Err(e),
        };
        let next_res = jellyfin_get_json(
            server,
            key,
            &format!("Shows/NextUp?UserId={user_id}&Limit={MAX_ITEMS}"),
            Some(user_id),
        );
        let next_val = match next_res {
            Ok(v) => v,
            Err("noUser") => return Ok((Vec::new(), Vec::new(), Some("unknown".to_string()))),
            Err(e) => return Err(e),
        };

        let started = extract_items_list(&started_val);
        let mut seen_ids = HashSet::new();
        let mut seen_series = HashSet::new();
        for (it, sid) in started {
            seen_ids.insert(it.id.clone());
            if let Some(s) = sid {
                seen_series.insert(s);
            }
            resume.push(it);
            if resume.len() >= MAX_ITEMS {
                break;
            }
        }
        if resume.len() < MAX_ITEMS {
            for (it, sid) in extract_items_list(&next_val) {
                if seen_ids.contains(&it.id)
                    || sid.as_ref().is_some_and(|s| seen_series.contains(s))
                {
                    continue;
                }
                seen_ids.insert(it.id.clone());
                if let Some(s) = sid {
                    seen_series.insert(s);
                }
                resume.push(it);
                if resume.len() >= MAX_ITEMS {
                    break;
                }
            }
        }
    }

    let mut latest = Vec::new();
    if want_latest {
        let first_path = format!(
            "Users/{user_id}/Items?Recursive=true&SortBy=DateCreated&SortOrder=Descending&IncludeItemTypes=Movie,Episode&StartIndex=0&Limit={LATEST_FIRST}"
        );
        let first_val = match jellyfin_get_json(server, key, &first_path, Some(user_id)) {
            Ok(v) => v,
            Err("noUser") => return Ok((Vec::new(), Vec::new(), Some("unknown".to_string()))),
            Err(e) => return Err(e),
        };
        let first_raw_len = first_val
            .get("Items")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        let mut seen_group = HashSet::new();
        for (mut it, sid) in extract_items_list(&first_val) {
            let gk = sid.unwrap_or_else(|| it.id.clone());
            if seen_group.insert(gk) {
                it.progress = None;
                latest.push(it);
                if latest.len() >= MAX_ITEMS {
                    break;
                }
            }
        }
        if first_raw_len >= LATEST_FIRST && latest.len() < MAX_ITEMS {
            let more_path = format!(
                "Users/{user_id}/Items?Recursive=true&SortBy=DateCreated&SortOrder=Descending&IncludeItemTypes=Movie,Episode&StartIndex={LATEST_FIRST}&Limit={LATEST_MORE}"
            );
            if let Ok(more_val) = jellyfin_get_json(server, key, &more_path, Some(user_id)) {
                for (mut it, sid) in extract_items_list(&more_val) {
                    let gk = sid.unwrap_or_else(|| it.id.clone());
                    if seen_group.insert(gk) {
                        it.progress = None;
                        latest.push(it);
                        if latest.len() >= MAX_ITEMS {
                            break;
                        }
                    }
                }
            }
        }
    }

    Ok((resume, latest, None))
}

impl JellyfinMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            gate: AsyncMutex::new(()),
            poster_gate: Arc::new(Semaphore::new(3)),
            cache: Mutex::new(JellyfinCache {
                last: None,
                lists: None,
                posters: HashMap::new(),
                poster_bytes: 0,
            }),
        }
    }

    fn current_job(&self) -> Result<(JobKey, Url), &'static str> {
        let (live, _) = self.cfg.get_cached();
        let (enabled, url_opt, key_opt, user_id, sections_opt) = read_jellyfin_state(&live);
        let Some(sections) = sections_opt else {
            self.clear_caches();
            return Err("off");
        };
        if !enabled {
            self.clear_caches();
            return Err("off");
        }
        let (Some(server), Some(key)) = (
            parse_server(url_opt.as_deref()),
            key_opt.filter(|k| usable_key(Some(k))),
        ) else {
            self.clear_caches();
            return Err("setup");
        };
        Ok((
            JobKey {
                settings: SettingsKey {
                    server: server.to_string(),
                    api_key: key,
                    user_id,
                },
                sections,
            },
            server,
        ))
    }

    fn clear_caches(&self) {
        let mut g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        g.last = None;
        g.lists = None;
        g.posters.clear();
        g.poster_bytes = 0;
    }

    /// `GET /api/jellyfin` (`Program.cs:1018`).
    pub async fn snapshot(&self) -> JellyfinSnapshot {
        let (job0, _) = match self.current_job() {
            Ok(v) => v,
            Err(state) => return empty_snap(state, None),
        };
        {
            let g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ref last) = g.last
                && last.job == job0
                && last.at.elapsed() <= PLAYING_TTL
            {
                return last.value.clone();
            }
        }

        let _guard = self.gate.lock().await;
        for _ in 0..2 {
            let (job, server) = match self.current_job() {
                Ok(v) => v,
                Err(state) => return empty_snap(state, None),
            };
            {
                let g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(ref last) = g.last
                    && last.job == job
                    && last.at.elapsed() <= PLAYING_TTL
                {
                    return last.value.clone();
                }
            }

            let want_playing = job.sections.playing;
            let want_resume = job.sections.resume;
            let want_latest = job.sections.latest;
            let key = job.settings.api_key.clone();
            let uid = job.settings.user_id.clone();

            let cached_lists = {
                let g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
                g.lists
                    .as_ref()
                    .filter(|l| l.settings == job.settings && l.at.elapsed() <= LISTS_TTL)
                    .map(|l| (l.resume.clone(), l.latest.clone(), l.user_error.clone()))
            };

            let srv_c = server.clone();
            let key_c = key.clone();
            let uid_c = uid.clone();
            let fetched = tokio::task::spawn_blocking(move || {
                let playing = if want_playing {
                    fetch_playing_sync(&srv_c, &key_c)?
                } else {
                    Vec::new()
                };
                let (resume, latest, user_error, refreshed_lists) = if !want_resume && !want_latest
                {
                    (Vec::new(), Vec::new(), None, false)
                } else if let Some((r, l, ue)) = cached_lists {
                    (r, l, ue, false)
                } else if let Some(ref u) = uid_c {
                    let (r, l, ue) = fetch_lists_sync(&srv_c, &key_c, u, want_resume, want_latest)?;
                    (r, l, ue, true)
                } else {
                    (Vec::new(), Vec::new(), Some("none".to_string()), false)
                };
                Ok::<_, &'static str>((playing, resume, latest, user_error, refreshed_lists))
            })
            .await;

            // Verify settings did not change mid-flight
            match self.current_job() {
                Ok((now_job, _)) if now_job == job => {}
                Ok(_) => continue,
                Err(state) => return empty_snap(state, None),
            }

            let snap = match fetched {
                Ok(Ok((playing, resume, latest, user_error, refreshed_lists))) => {
                    let s = JellyfinSnapshot {
                        state: "ok".to_string(),
                        error_kind: None,
                        user_error: user_error.clone(),
                        playing,
                        resume: resume.clone(),
                        latest: latest.clone(),
                    };
                    let mut g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
                    if refreshed_lists {
                        g.lists = Some(CachedLists {
                            settings: job.settings.clone(),
                            at: Instant::now(),
                            resume,
                            latest,
                            user_error,
                        });
                    }
                    g.last = Some(CachedSnap {
                        job,
                        at: Instant::now(),
                        value: s.clone(),
                    });
                    s
                }
                Ok(Err(kind)) => {
                    let s = empty_snap("error", Some(kind));
                    let mut g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
                    g.last = Some(CachedSnap {
                        job,
                        at: Instant::now(),
                        value: s.clone(),
                    });
                    s
                }
                Err(_) => empty_snap("error", Some("other")),
            };
            return snap;
        }
        empty_snap("error", Some("other"))
    }

    /// `GET /api/jellyfin/poster?id=...` (`Program.cs:1024`).
    pub async fn poster(&self, id: Option<&str>) -> Option<PosterBytes> {
        let poster_id = clean_guid_id(id)?;
        let (job, server) = self.current_job().ok()?;

        // Verify requested poster_id exists in the latest snapshot (strict allowlist)
        let tag = {
            let g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let last = g.last.as_ref().filter(|l| l.job == job)?;
            let found_tag = last
                .value
                .playing
                .iter()
                .map(|p| &p.item)
                .chain(last.value.resume.iter())
                .chain(last.value.latest.iter())
                .find(|it| it.poster.as_deref() == Some(poster_id.as_str()))
                .and_then(|it| it.tag.clone())?;
            let ck = (job.settings.clone(), poster_id.clone(), found_tag.clone());
            if let Some(hit) = g.posters.get(&ck) {
                return Some(hit.clone());
            }
            found_tag
        };

        let _permit = self.poster_gate.clone().acquire_owned().await.ok()?;
        let (now_job, _) = self.current_job().ok()?;
        if now_job.settings != job.settings {
            return None;
        }

        let rel = format!("Items/{poster_id}/Images/Primary?maxHeight=360&quality=85&tag={tag}");
        let api_key = job.settings.api_key.clone();
        let fetched = tokio::task::spawn_blocking(move || {
            jellyfin_fetch(&server, &api_key, &rel, None, MAX_POSTER_BYTES)
        })
        .await
        .ok()?
        .ok()?;

        let mime = fetched
            .1
            .as_deref()
            .and_then(|ct| ct.split(';').next())
            .map(str::trim)
            .unwrap_or("");
        let content_type: &'static str = if mime.eq_ignore_ascii_case("image/jpeg") {
            "image/jpeg"
        } else if mime.eq_ignore_ascii_case("image/png") {
            "image/png"
        } else if mime.eq_ignore_ascii_case("image/webp") {
            "image/webp"
        } else {
            return None;
        };

        let (after_job, _) = self.current_job().ok()?;
        if after_job.settings != job.settings {
            return None;
        }
        let out = PosterBytes {
            data: Arc::from(fetched.0),
            content_type,
        };
        {
            let mut g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let ck = (job.settings, poster_id, tag);
            let existing_len = g.posters.get(&ck).map_or(0, |v| v.data.len());
            if g.posters.len() >= MAX_CACHED_POSTERS
                || g.poster_bytes.saturating_sub(existing_len) + out.data.len()
                    > MAX_POSTER_CACHE_BYTES
            {
                g.posters.clear();
                g.poster_bytes = 0;
            }
            g.poster_bytes += out.data.len();
            if let Some(old) = g.posters.insert(ck, out.clone()) {
                g.poster_bytes = g.poster_bytes.saturating_sub(old.data.len());
            }
        }
        Some(out)
    }

    /// `POST /api/jellyfin/test` (local-only, `Program.cs:1029`).
    pub async fn test_connection(
        &self,
        sent_url: Option<&str>,
        sent_key: Option<&str>,
    ) -> JellyfinTestResult {
        let Some(server) = parse_server(sent_url) else {
            return JellyfinTestResult {
                ok: false,
                error_kind: Some("config".to_string()),
                users: Vec::new(),
            };
        };
        let (live, _) = self.cfg.get_cached();
        let (_, stored_url, stored_key, _, _) = read_jellyfin_state(&live);
        let resolved_key = match sent_key {
            Some(k) => {
                let t = k.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_string())
                }
            }
            None => {
                if same_address(sent_url, stored_url.as_deref()) {
                    stored_key
                } else {
                    None
                }
            }
        };
        let Some(key) = resolved_key else {
            return JellyfinTestResult {
                ok: false,
                error_kind: Some("noKey".to_string()),
                users: Vec::new(),
            };
        };
        if !usable_key(Some(&key)) {
            return JellyfinTestResult {
                ok: false,
                error_kind: Some("auth".to_string()),
                users: Vec::new(),
            };
        }

        let res =
            tokio::task::spawn_blocking(move || jellyfin_get_json(&server, &key, "Users", None))
                .await
                .unwrap_or(Err("other"));
        match res {
            Ok(val) => {
                let Some(arr) = val.as_array() else {
                    return JellyfinTestResult {
                        ok: false,
                        error_kind: Some("notJellyfin".to_string()),
                        users: Vec::new(),
                    };
                };
                let mut users = Vec::new();
                for u in arr.iter().take(MAX_USERS) {
                    if let (Some(id), Some(name)) = (
                        clean_guid_id(u.get("Id").and_then(Value::as_str)),
                        clean_text(u.get("Name").and_then(Value::as_str), MAX_USER_NAME),
                    ) {
                        users.push(JellyfinUser { id, name });
                    }
                }
                JellyfinTestResult {
                    ok: true,
                    error_kind: None,
                    users,
                }
            }
            Err(kind) => JellyfinTestResult {
                ok: false,
                error_kind: Some(kind.to_string()),
                users: Vec::new(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_jellyfin_urls_keys_and_parses_episode_items() {
        assert!(parse_server(Some("http://192.168.1.10:8096")).is_some());
        assert!(parse_server(Some("http://127.0.0.1:8096")).is_some());
        assert!(parse_server(Some("http://8.8.8.8:8096")).is_none());
        assert!(parse_server(Some("https://media.example.com")).is_some());
        assert!(usable_key(Some("abcdef0123456789")));
        assert!(!usable_key(Some("bad-key!")));
        assert_eq!(
            clean_guid_id(Some("12345678-1234-1234-1234-123456789abc")).as_deref(),
            Some("12345678123412341234123456789abc")
        );

        let ep = json!({
            "Id": "11111111111111111111111111111111",
            "SeriesId": "22222222222222222222222222222222",
            "SeriesName": "Andor",
            "SeriesPrimaryImageTag": "tag123",
            "Name": "One Way Out",
            "ParentIndexNumber": 1,
            "IndexNumber": 10,
            "UserData": { "PlayedPercentage": 42.5 }
        });
        let (item, sid) = parse_item(&ep).unwrap();
        assert_eq!(item.title, "Andor");
        assert_eq!(item.name.as_deref(), Some("One Way Out"));
        assert_eq!(item.season, Some(1));
        assert_eq!(item.episode, Some(10));
        assert_eq!(
            item.poster.as_deref(),
            Some("22222222222222222222222222222222")
        );
        assert_eq!(item.tag.as_deref(), Some("tag123"));
        assert_eq!(item.progress, Some(42.5));
        assert_eq!(sid.as_deref(), Some("22222222222222222222222222222222"));
    }
}
