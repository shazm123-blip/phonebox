//! Plex Companion player + Plex Media Server controller (`PlexControl.cs`).
//! Strictly isolates `X-Plex-Token` to the configured server (never sent to the player or followed across redirects).

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pb_config::ConfigStore;
use quick_xml::Reader as XmlReader;
use quick_xml::events::Event as XmlEvent;
use regex::Regex;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex as AsyncMutex;
use url::Url;

use crate::klipper::{clean_text_max, field_ci, now_epoch_ms, percent_encode_query};
use crate::net::{CurlOptions, FetchError, PHONEBOX_UA, curl_fetch};
use crate::obs::DeckResult;

pub const DEFAULT_PLEX_PLAYER_URL: &str = "http://127.0.0.1:32500";
const HTTP_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_BODY_BYTES: usize = 1_000_000;
const SNAPSHOT_TTL_MS: i64 = 5_000;
const GOOD_FALLBACK_MS: i64 = 60_000;
const MAX_PLAYLISTS: usize = 500;
const MAX_QUEUE: usize = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
struct PlexSettings {
    url: String,
    token: String,
    player: String,
}

#[derive(Debug, Clone)]
struct CachedSnapshot {
    settings: PlexSettings,
    at_ms: i64,
    payload: Value,
    keys: HashMap<String, String>,
}

struct PlexInner {
    snapshot: Option<CachedSnapshot>,
    good: Option<CachedSnapshot>,
    identity: Option<(String, String)>, // (server_url, machineIdentifier)
}

pub struct PlexControl {
    cfg: Arc<ConfigStore>,
    client_id: String,
    cmd_seq: AtomicI64,
    inner: Mutex<PlexInner>,
    read_gate: AsyncMutex<()>,
}

pub fn normalize_plex_url(raw: Option<&str>) -> Option<String> {
    let t = raw?.trim().trim_end_matches('/');
    if t.is_empty() || t.len() > 2048 || t.chars().any(|c| c <= ' ' || matches!(c, '?' | '#')) {
        return None;
    }
    let u = Url::parse(t).ok()?;
    if (u.scheme() != "http" && u.scheme() != "https")
        || !u.username().is_empty()
        || u.password().is_some()
        || u.host_str().is_none_or(str::is_empty)
    {
        return None;
    }
    Some(t.to_string())
}

fn clean_plex_token(raw: Option<&str>) -> String {
    let Some(s) = raw else {
        return String::new();
    };
    let cleaned: String = s.chars().filter(|c| !c.is_control()).collect();
    cleaned.trim().chars().take(256).collect()
}

fn read_plex_settings(cfg: &Map<String, Value>) -> PlexSettings {
    let obj = field_ci(cfg, "controls").and_then(Value::as_object);
    let url = obj
        .and_then(|o| field_ci(o, "plexUrl"))
        .and_then(Value::as_str)
        .and_then(|s| normalize_plex_url(Some(s)))
        .unwrap_or_default();
    let token = clean_plex_token(
        obj.and_then(|o| field_ci(o, "plexToken"))
            .and_then(Value::as_str),
    );
    let player = obj
        .and_then(|o| field_ci(o, "plexPlayerUrl"))
        .and_then(Value::as_str)
        .and_then(|s| normalize_plex_url(Some(s)))
        .unwrap_or_else(|| DEFAULT_PLEX_PLAYER_URL.to_string());
    PlexSettings { url, token, player }
}

fn plex_shown(cfg: &Map<String, Value>) -> bool {
    pb_ai::http_client::enabled_widgets(cfg)
        .into_iter()
        .any(|w| w.wtype == "plex-queue" || w.wtype == "plex-playlists")
}

fn plex_playlist_shown(cfg: &Map<String, Value>, id: &str) -> bool {
    pb_ai::http_client::enabled_widgets(cfg)
        .into_iter()
        .any(|w| {
            if w.wtype != "plex-playlists" {
                return false;
            }
            match w.options.get("ids").and_then(Value::as_array) {
                None => true,
                Some(arr) if arr.is_empty() => true,
                Some(arr) => arr.iter().any(|v| v.as_str() == Some(id)),
            }
        })
}

fn is_digits(s: &str) -> bool {
    (1..=12).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

fn is_metadata_key(s: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^/library/metadata/\d{1,12}$").unwrap())
        .is_match(s)
}

#[derive(Debug)]
struct PlexErr {
    message: String,
    transient: bool,
}

#[derive(Debug, Default)]
struct MusicTimeline {
    state: String,
    machine_id: Option<String>,
    play_queue_id: Option<String>,
    play_queue_item_id: Option<String>,
}

fn parse_music_timeline(xml: &[u8]) -> Result<Option<MusicTimeline>, PlexErr> {
    let mut reader = XmlReader::from_reader(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(XmlEvent::Start(ref e)) | Ok(XmlEvent::Empty(ref e)) => {
                if e.name().as_ref().eq_ignore_ascii_case(b"Timeline") {
                    let mut ty = String::new();
                    let mut tl = MusicTimeline::default();
                    for attr in e.attributes().flatten() {
                        let k = std::str::from_utf8(attr.key.as_ref()).unwrap_or("");
                        let v = attr
                            .decoded_and_normalized_value(
                                quick_xml::XmlVersion::default(),
                                reader.decoder(),
                            )
                            .unwrap_or_default()
                            .into_owned();
                        match k {
                            "type" => ty = v,
                            "state" => tl.state = v,
                            "machineIdentifier" => tl.machine_id = Some(v),
                            "playQueueID" => tl.play_queue_id = Some(v),
                            "playQueueItemID" => tl.play_queue_item_id = Some(v),
                            _ => {}
                        }
                    }
                    if ty.eq_ignore_ascii_case("music") {
                        return Ok(Some(tl));
                    }
                }
            }
            Ok(XmlEvent::Eof) => return Ok(None),
            Err(_) => {
                return Err(PlexErr {
                    message: "Plex sent an answer that could not be read".to_string(),
                    transient: false,
                });
            }
            _ => {}
        }
        buf.clear();
    }
}

fn plex_http_sync(
    method: &'static str,
    url: &str,
    client_id: &str,
    server_token: Option<&str>,
) -> Result<(u16, Vec<u8>), PlexErr> {
    let is_server = server_token.is_some();
    let mut hdrs = vec![
        ("X-Plex-Client-Identifier", client_id),
        ("X-Plex-Product", "PhoneBox"),
    ];
    if let Some(tok) = server_token {
        hdrs.push(("Accept", "application/json"));
        hdrs.push(("X-Plex-Token", tok));
    }
    let mut opts = CurlOptions::get(url);
    opts.method = method;
    opts.headers = &hdrs;
    opts.user_agent = PHONEBOX_UA;
    opts.timeout = HTTP_TIMEOUT;
    opts.connect_timeout = HTTP_TIMEOUT;
    opts.max_body_bytes = MAX_BODY_BYTES;
    opts.allow_redirects = None;

    let resp = curl_fetch(&opts).map_err(|e| match e {
        FetchError::TooLarge => PlexErr {
            message: "Plex sent an answer that could not be read".to_string(),
            transient: false,
        },
        FetchError::Tls(_) if is_server => PlexErr {
            message: "The Plex server certificate is not trusted".to_string(),
            transient: false,
        },
        _ => PlexErr {
            message: if is_server {
                "The Plex server is unavailable".to_string()
            } else {
                "Start Caldera Amp (or another Plex player) on this computer".to_string()
            },
            transient: true,
        },
    })?;

    if is_server {
        match resp.status {
            200..=299 => Ok((resp.status, resp.body)),
            401 | 403 => Err(PlexErr {
                message: "Check the Plex token in desktop settings".to_string(),
                transient: false,
            }),
            300..=399 | 500..=599 => Err(PlexErr {
                message: "The Plex server is unavailable".to_string(),
                transient: true,
            }),
            _ => Err(PlexErr {
                message: "The Plex server is unavailable".to_string(),
                transient: false,
            }),
        }
    } else {
        Ok((resp.status, resp.body))
    }
}

fn plex_server_json_sync(
    method: &'static str,
    url: &str,
    client_id: &str,
    token: &str,
) -> Result<Value, PlexErr> {
    let (_, body) = plex_http_sync(method, url, client_id, Some(token))?;
    serde_json::from_slice::<Value>(&body).map_err(|_| PlexErr {
        message: "Plex sent an answer that could not be read".to_string(),
        transient: false,
    })
}

impl PlexControl {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        let seed = format!(
            "{}:{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let client_id = hex::encode(Sha256::digest(seed.as_bytes()))[..32].to_string();
        Self {
            cfg,
            client_id,
            cmd_seq: AtomicI64::new(1),
            inner: Mutex::new(PlexInner {
                snapshot: None,
                good: None,
                identity: None,
            }),
            read_gate: AsyncMutex::new(()),
        }
    }

    fn next_cmd(&self) -> i64 {
        self.cmd_seq.fetch_add(1, Ordering::Relaxed)
    }

    fn clear_snapshot(&self) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.snapshot = None;
    }

    async fn identity(&self, s: &PlexSettings, fresh: bool) -> Result<String, PlexErr> {
        if !fresh {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((ref u, ref m)) = g.identity
                && u == &s.url
            {
                return Ok(m.clone());
            }
        }
        let url = format!("{}/identity", s.url);
        let cid = self.client_id.clone();
        let tok = s.token.clone();
        let val =
            tokio::task::spawn_blocking(move || plex_server_json_sync("GET", &url, &cid, &tok))
                .await
                .map_err(|_| PlexErr {
                    message: "The Plex server is unavailable".to_string(),
                    transient: true,
                })??;
        let mid = val
            .get("MediaContainer")
            .and_then(|m| m.get("machineIdentifier"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|m| (1..=128).contains(&m.len()))
            .ok_or_else(|| PlexErr {
                message: "Plex sent an answer that could not be read".to_string(),
                transient: false,
            })?
            .to_string();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.identity = Some((s.url.clone(), mid.clone()));
        Ok(mid)
    }

    /// `GET /api/controls/plex/state` (`require_widget = true`) or `GET /api/controls/plex/check` (`false`).
    pub async fn state_json(&self, require_widget: bool) -> Value {
        let _guard = self.read_gate.lock().await;
        for _ in 0..2 {
            let (live, _) = self.cfg.get_cached();
            if require_widget && !plex_shown(&live) {
                return json!({ "connected": false, "error": "Add a Plex widget to an enabled page" });
            }
            let s = read_plex_settings(&live);
            if s.url.is_empty() || s.token.is_empty() {
                return json!({ "connected": false, "error": "Connect Plex in desktop settings" });
            }
            let now = now_epoch_ms();
            {
                let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(ref c) = g.snapshot
                    && c.settings == s
                    && now - c.at_ms <= SNAPSHOT_TTL_MS
                {
                    return c.payload.clone();
                }
            }

            let read_res = self.read_live(&s).await;
            let (live2, _) = self.cfg.get_cached();
            if read_plex_settings(&live2) != s {
                continue;
            }
            match read_res {
                Ok((payload, keys, connected)) => {
                    let entry = CachedSnapshot {
                        settings: s,
                        at_ms: now_epoch_ms(),
                        payload: payload.clone(),
                        keys,
                    };
                    let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    g.snapshot = Some(entry.clone());
                    if connected {
                        g.good = Some(entry);
                    }
                    return payload;
                }
                Err(err) => {
                    if err.transient {
                        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(ref good) = g.good
                            && good.settings == s
                            && now_epoch_ms() - good.at_ms <= GOOD_FALLBACK_MS
                        {
                            return good.payload.clone();
                        }
                    }
                    return json!({ "connected": false, "error": err.message });
                }
            }
        }
        json!({ "connected": false, "error": "The Plex settings changed; try again" })
    }

    async fn read_live(
        &self,
        s: &PlexSettings,
    ) -> Result<(Value, HashMap<String, String>, bool), PlexErr> {
        let cmd_id = self.next_cmd();
        let poll_url = format!(
            "{}/player/timeline/poll?wait=0&commandID={cmd_id}",
            s.player
        );
        let cid = self.client_id.clone();
        let (st, xml) =
            tokio::task::spawn_blocking(move || plex_http_sync("GET", &poll_url, &cid, None))
                .await
                .map_err(|_| PlexErr {
                    message: "Start Caldera Amp (or another Plex player) on this computer"
                        .to_string(),
                    transient: true,
                })??;
        if !(200..300).contains(&st) {
            return Err(PlexErr {
                message: "Start Caldera Amp (or another Plex player) on this computer".to_string(),
                transient: true,
            });
        }
        let tl_opt = parse_music_timeline(&xml)?;
        let active = tl_opt
            .as_ref()
            .is_some_and(|t| matches!(t.state.as_str(), "playing" | "paused" | "buffering"));
        let machine = self.identity(s, !active).await?;

        let Some(tl) = tl_opt.filter(|_| active) else {
            return Ok((
                json!({ "connected": true, "playing": false, "current": Value::Null, "queue": [] }),
                HashMap::new(),
                true,
            ));
        };
        let playing = tl.state == "playing";
        if tl.machine_id.as_deref() != Some(machine.as_str()) {
            return Ok((
                json!({
                    "connected": true,
                    "playing": playing,
                    "current": Value::Null,
                    "queue": [],
                    "error": "The player is playing from another Plex server",
                }),
                HashMap::new(),
                true,
            ));
        }
        let Some(qid) = tl.play_queue_id.as_deref().filter(|id| is_digits(id)) else {
            return Ok((
                json!({ "connected": true, "playing": playing, "current": Value::Null, "queue": [] }),
                HashMap::new(),
                true,
            ));
        };

        let qurl = format!("{}/playQueues/{qid}", s.url);
        let cid2 = self.client_id.clone();
        let tok = s.token.clone();
        let qdoc =
            tokio::task::spawn_blocking(move || plex_server_json_sync("GET", &qurl, &cid2, &tok))
                .await
                .map_err(|_| PlexErr {
                    message: "The Plex server is unavailable".to_string(),
                    transient: true,
                })??;

        let mut items: Vec<(String, String, Value)> = Vec::new();
        let mut keys = HashMap::new();
        if let Some(arr) = qdoc
            .get("MediaContainer")
            .and_then(|m| m.get("Metadata"))
            .and_then(Value::as_array)
        {
            for m in arr {
                let pq_id = m.get("playQueueItemID").and_then(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .or_else(|| v.as_i64().map(|n| n.to_string()))
                });
                let Some(pq_id) = pq_id.filter(|id| is_digits(id)) else {
                    continue;
                };
                let Some(key) = m
                    .get("key")
                    .and_then(Value::as_str)
                    .filter(|k| is_metadata_key(k))
                else {
                    continue;
                };
                let name =
                    clean_text_max(m.get("title").and_then(Value::as_str), 200).unwrap_or_default();
                let artist = clean_text_max(
                    m.get("grandparentTitle")
                        .and_then(Value::as_str)
                        .or_else(|| m.get("originalTitle").and_then(Value::as_str)),
                    200,
                )
                .unwrap_or_default();
                keys.insert(pq_id.clone(), key.to_string());
                items.push((
                    pq_id.clone(),
                    key.to_string(),
                    json!({ "id": pq_id, "name": name, "artist": artist }),
                ));
            }
        }

        let at = tl
            .play_queue_item_id
            .as_deref()
            .and_then(|cur_id| items.iter().position(|(id, _, _)| id == cur_id));
        let (current, queue) = match at {
            Some(idx) => {
                let cur = items[idx].2.clone();
                let q: Vec<Value> = items
                    .iter()
                    .skip(idx + 1)
                    .take(MAX_QUEUE)
                    .map(|(_, _, v)| v.clone())
                    .collect();
                (cur, q)
            }
            None => (
                Value::Null,
                items
                    .iter()
                    .take(MAX_QUEUE)
                    .map(|(_, _, v)| v.clone())
                    .collect(),
            ),
        };
        Ok((
            json!({
                "connected": true,
                "playing": playing,
                "current": current,
                "queue": queue,
            }),
            keys,
            true,
        ))
    }

    /// `GET /api/controls/plex/playlists` (local-only).
    pub async fn playlists_json(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let s = read_plex_settings(&live);
        if s.url.is_empty() || s.token.is_empty() {
            return Value::Array(Vec::new());
        }
        let url = format!("{}/playlists?playlistType=audio", s.url);
        let cid = self.client_id.clone();
        let tok = s.token.clone();
        match tokio::task::spawn_blocking(move || plex_server_json_sync("GET", &url, &cid, &tok))
            .await
        {
            Ok(Ok(doc)) => {
                let mut out = Vec::new();
                if let Some(arr) = doc
                    .get("MediaContainer")
                    .and_then(|m| m.get("Metadata"))
                    .and_then(Value::as_array)
                {
                    for p in arr.iter().take(MAX_PLAYLISTS) {
                        let id = p.get("ratingKey").and_then(|v| {
                            v.as_str()
                                .map(str::to_string)
                                .or_else(|| v.as_i64().map(|n| n.to_string()))
                        });
                        if let Some(id) = id.filter(|i| is_digits(i)) {
                            let name = clean_text_max(p.get("title").and_then(Value::as_str), 200)
                                .unwrap_or_else(|| id.clone());
                            out.push(json!({ "id": id, "name": name }));
                        }
                    }
                }
                Value::Array(out)
            }
            Ok(Err(e)) => json!({ "error": e.message }),
            Err(_) => json!({ "error": "The Plex server is unavailable" }),
        }
    }

    /// `POST /api/controls/plex/action/{action}?id=`.
    pub async fn act(&self, action: &str, id: Option<&str>) -> DeckResult {
        let res = self.act_inner(action, id).await;
        self.clear_snapshot();
        res
    }

    async fn act_inner(&self, action: &str, id: Option<&str>) -> DeckResult {
        let (live, _) = self.cfg.get_cached();
        let s = read_plex_settings(&live);
        let id_clean = id.map(str::trim).unwrap_or("");

        match action {
            "play-queued" => {
                if !plex_shown(&live) {
                    return DeckResult::err("Add a Plex widget to an enabled page");
                }
                if !is_digits(id_clean) {
                    return DeckResult::err("Unknown Plex control");
                }
                let snap = self.state_json(true).await;
                if snap.get("connected").and_then(Value::as_bool) != Some(true) {
                    let msg = snap
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("Connect Plex in desktop settings");
                    return DeckResult::err(msg);
                }
                let key = {
                    let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    g.snapshot
                        .as_ref()
                        .filter(|c| c.settings == s)
                        .and_then(|c| c.keys.get(id_clean).cloned())
                };
                let Some(meta_key) = key else {
                    return DeckResult::err("That track is no longer in the queue");
                };
                let cmd_id = self.next_cmd();
                let url = format!(
                    "{}/player/playback/skipTo?type=music&key={}&playQueueItemID={id_clean}&commandID={cmd_id}",
                    s.player,
                    percent_encode_query(&meta_key)
                );
                let cid = self.client_id.clone();
                match tokio::task::spawn_blocking(move || plex_http_sync("GET", &url, &cid, None))
                    .await
                {
                    Ok(Ok((200..=299, _))) => DeckResult::ok(),
                    Ok(Ok(_)) => DeckResult::err("The Plex player refused the command"),
                    Ok(Err(e)) => DeckResult::err(e.message),
                    Err(_) => DeckResult::err("The Plex player refused the command"),
                }
            }
            "playlist" => {
                if !plex_playlist_shown(&live, id_clean) {
                    return DeckResult::err("Add a Plex playlists widget to an enabled page");
                }
                if s.url.is_empty() || s.token.is_empty() {
                    return DeckResult::err("Connect Plex in desktop settings");
                }
                let act = live
                    .get("controls")
                    .and_then(|c| c.get("actions"))
                    .and_then(Value::as_array)
                    .and_then(|arr| {
                        arr.iter().find(|a| {
                            a.get("id").and_then(Value::as_str) == Some(id_clean)
                                && a.get("kind").and_then(Value::as_str) == Some("plex-playlist")
                        })
                    });
                let Some(act) = act else {
                    return DeckResult::err("Unknown Plex control");
                };
                if act.get("enabled").and_then(Value::as_bool) == Some(false) {
                    return DeckResult::err("Control is disabled");
                }
                let Some(target) = act
                    .get("target")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|t| is_digits(t))
                else {
                    return DeckResult::err("Invalid Plex playlist");
                };
                let machine = match self.identity(&s, false).await {
                    Ok(m) => m,
                    Err(e) => return DeckResult::err(e.message),
                };
                let pq_url = format!(
                    "{}/playQueues?type=audio&playlistID={target}&shuffle=0&continuous=0&repeat=0",
                    s.url
                );
                let cid = self.client_id.clone();
                let tok = s.token.clone();
                let qdoc = match tokio::task::spawn_blocking(move || {
                    plex_server_json_sync("POST", &pq_url, &cid, &tok)
                })
                .await
                {
                    Ok(Ok(d)) => d,
                    Ok(Err(e)) => return DeckResult::err(e.message),
                    Err(_) => return DeckResult::err("The Plex server is unavailable"),
                };
                let mc = qdoc.get("MediaContainer").and_then(Value::as_object);
                let queue_id = mc
                    .and_then(|m| m.get("playQueueID"))
                    .and_then(|v| {
                        v.as_i64()
                            .map(|n| n.to_string())
                            .or_else(|| v.as_str().map(str::to_string))
                    })
                    .filter(|q| is_digits(q));
                let key = mc
                    .and_then(|m| m.get("playQueueSelectedMetadataItemID"))
                    .and_then(|v| {
                        v.as_i64()
                            .map(|n| format!("/library/metadata/{n}"))
                            .or_else(|| {
                                v.as_str()
                                    .filter(|s| is_digits(s))
                                    .map(|s| format!("/library/metadata/{s}"))
                            })
                    })
                    .or_else(|| {
                        mc.and_then(|m| m.get("Metadata"))
                            .and_then(Value::as_array)
                            .and_then(|a| a.first())
                            .and_then(|it| it.get("key"))
                            .and_then(Value::as_str)
                            .filter(|k| is_metadata_key(k))
                            .map(str::to_string)
                    });
                let (Some(qid), Some(mkey)) = (queue_id, key) else {
                    return DeckResult::err("Plex sent an answer that could not be read");
                };
                let Ok(su) = Url::parse(&s.url) else {
                    return DeckResult::err("Connect Plex in desktop settings");
                };
                let scheme = su.scheme();
                let host = su.host_str().unwrap_or("127.0.0.1");
                let port =
                    su.port_or_known_default()
                        .unwrap_or(if scheme == "https" { 443 } else { 80 });
                let cmd_id = self.next_cmd();
                let play_url = format!(
                    "{}/player/playback/playMedia?type=music&machineIdentifier={}&protocol={}&address={}&port={}&key={}&containerKey=%2FplayQueues%2F{}%3Fown%3D1&offset=0&commandID={cmd_id}",
                    s.player,
                    percent_encode_query(&machine),
                    percent_encode_query(scheme),
                    percent_encode_query(host),
                    port,
                    percent_encode_query(&mkey),
                    qid,
                );
                let cid2 = self.client_id.clone();
                match tokio::task::spawn_blocking(move || {
                    plex_http_sync("GET", &play_url, &cid2, None)
                })
                .await
                {
                    Ok(Ok((200..=299, _))) => DeckResult::ok(),
                    Ok(Ok(_)) => DeckResult::err("The Plex player refused the command"),
                    Ok(Err(e)) => DeckResult::err(e.message),
                    Err(_) => DeckResult::err("The Plex player refused the command"),
                }
            }
            _ => DeckResult::err("Unknown Plex control"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_plex_urls_and_parses_music_timeline_xml() {
        assert_eq!(
            normalize_plex_url(Some("http://192.168.1.10:32400/")).as_deref(),
            Some("http://192.168.1.10:32400")
        );
        assert!(normalize_plex_url(Some("http://user:pass@192.168.1.10:32400")).is_none());
        let xml = br#"<MediaContainer><Timeline type="video" state="stopped"/><Timeline type="music" state="playing" machineIdentifier="abc123" playQueueID="42" playQueueItemID="99"/></MediaContainer>"#;
        let tl = parse_music_timeline(xml).unwrap().unwrap();
        assert_eq!(tl.state, "playing");
        assert_eq!(tl.machine_id.as_deref(), Some("abc123"));
        assert_eq!(tl.play_queue_id.as_deref(), Some("42"));
        assert_eq!(tl.play_queue_item_id.as_deref(), Some("99"));
    }
}
