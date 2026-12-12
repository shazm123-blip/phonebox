//! Camera feeds (RTSP via ffmpeg + browser tab JPEG push via `/cast` & Chrome extension).
//! Exact port of `CameraFeeds.cs` with macOS `desktopSupported = false` parity.

use std::collections::{HashMap, HashSet};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pb_config::ConfigStore;
use regex::Regex;
use serde_json::{Map, Value, json};
use tokio::io::AsyncReadExt;
use tokio::sync::watch;
use url::Url;

use crate::bambu::{JpegSplitter, find_ffmpeg};
use crate::klipper::{field_ci, now_epoch_ms};

pub const MAX_CAMERAS: usize = 8;
pub const MAX_EXTENSIONS: usize = 8;
pub const MAX_TAB_FRAME: usize = 4 * 1024 * 1024;
const MAX_RUNNING: usize = 4;
const MAX_RUNNING_TABS: usize = 4;
const DEFAULT_FPS: i64 = 5;
const MAX_FPS: i64 = 10;
const KEEP_MS: i64 = 10_000;
const STALL_MS: i64 = 20_000;
const FRESH_MS: i64 = 5_000;
const MAX_BACKOFF_MS: i64 = 60_000;

/// macOS does not support Windows `gdigrab` desktop capture (`CameraFeeds.cs`).
const DESKTOP_SUPPORTED: bool = false;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraRoute {
    Local,
    Usb,
    Wifi,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraSource {
    pub id: String,
    pub name: String,
    pub kind: String, // "rtsp" | "tab" | "desktop"
    pub url: String,
    pub transport: String, // "tcp" | "udp"
    pub fps: i64,
}

impl CameraSource {
    pub fn shows_computer(&self) -> bool {
        self.kind == "desktop" || self.kind == "tab"
    }

    pub fn same_capture(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.url == other.url
            && self.transport == other.transport
            && self.fps == other.fps
    }
}

#[derive(Debug, Clone, Default)]
pub struct CameraConfig {
    pub ffmpeg: String,
    pub sources: Vec<CameraSource>,
    pub desktop: bool,
    pub desktop_over_wifi: bool,
    pub extensions: Vec<String>,
}

pub fn normalize_extension_origin(raw: &str) -> Option<String> {
    let mut s = raw.trim().to_ascii_lowercase();
    if let Some(rest) = s.strip_prefix("chrome-extension://") {
        s = rest.to_string();
    }
    let s = s.trim_end_matches('/');
    if s.len() == 32 && s.bytes().all(|b| (b'a'..=b'p').contains(&b)) {
        Some(format!("chrome-extension://{s}"))
    } else {
        None
    }
}

pub fn valid_rtsp_url(raw: &str) -> bool {
    let t = raw.trim();
    if t.is_empty() || t.len() > 2048 || t.chars().any(char::is_control) {
        return false;
    }
    let Ok(u) = Url::parse(t) else {
        return false;
    };
    (u.scheme() == "rtsp" || u.scheme() == "rtsps") && u.host_str().is_some_and(|h| !h.is_empty())
}

pub fn parse_camera_config(cfg: &Map<String, Value>) -> CameraConfig {
    let Some(co) = field_ci(cfg, "cameras").and_then(Value::as_object) else {
        return CameraConfig::default();
    };
    let ffmpeg = field_ci(co, "ffmpeg")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .chars()
        .take(1024)
        .collect();
    let desktop = matches!(field_ci(co, "desktop"), Some(Value::Bool(true)));
    let desktop_over_wifi = matches!(field_ci(co, "desktopOverWifi"), Some(Value::Bool(true)));

    let mut sources = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut has_desktop = false;
    if let Some(arr) = field_ci(co, "sources").and_then(Value::as_array) {
        for item in arr.iter().take(100) {
            let Some(o) = item.as_object() else {
                continue;
            };
            let raw_kind = field_ci(o, "kind")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_else(|| "rtsp".to_string());
            let kind = match raw_kind.as_str() {
                "desktop" => "desktop",
                "tab" => "tab",
                _ => "rtsp",
            };
            if kind == "desktop" {
                if has_desktop {
                    continue;
                }
                has_desktop = true;
            }
            let raw_url = field_ci(o, "url")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let url: String = if kind == "rtsp" {
                if raw_url.is_empty() {
                    continue;
                }
                raw_url.chars().take(2048).collect()
            } else {
                String::new()
            };
            let raw_id = field_ci(o, "id")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_default();
            let id_valid = (6..=32).contains(&raw_id.len())
                && raw_id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
            let id = if id_valid && seen_ids.insert(raw_id.clone()) {
                raw_id
            } else {
                let mut n = sources.len() + 1;
                loop {
                    let cand = format!("cam{n:09}");
                    if seen_ids.insert(cand.clone()) {
                        break cand;
                    }
                    n += 1;
                }
            };
            let name: String = field_ci(o, "name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .chars()
                .take(60)
                .collect();
            let transport = if field_ci(o, "transport")
                .and_then(Value::as_str)
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("udp"))
            {
                "udp".to_string()
            } else {
                "tcp".to_string()
            };
            let fps_raw = field_ci(o, "fps")
                .and_then(Value::as_i64)
                .unwrap_or(DEFAULT_FPS);
            let fps = if (1..=MAX_FPS).contains(&fps_raw) {
                fps_raw
            } else {
                DEFAULT_FPS
            };
            sources.push(CameraSource {
                id,
                name,
                kind: kind.to_string(),
                url,
                transport,
                fps,
            });
        }
    }

    let mut extensions = Vec::new();
    let mut seen_ext = HashSet::new();
    if let Some(arr) = field_ci(co, "extensions").and_then(Value::as_array) {
        for item in arr.iter().take(100) {
            let Some(raw) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let norm =
                normalize_extension_origin(raw).unwrap_or_else(|| raw.chars().take(100).collect());
            if seen_ext.insert(norm.clone()) {
                extensions.push(norm);
            }
        }
    }

    CameraConfig {
        ffmpeg,
        sources,
        desktop,
        desktop_over_wifi,
        extensions,
    }
}

/// Exact port of `CameraConfig` save validation for `PUT /api/settings`.
pub fn validate_camera_settings(proposed: &Map<String, Value>) -> Option<String> {
    let cam = parse_camera_config(proposed);
    if cam.sources.len() > MAX_CAMERAS {
        return Some(format!("There are more than {MAX_CAMERAS} cameras"));
    }
    for s in &cam.sources {
        if s.kind == "rtsp" && !valid_rtsp_url(&s.url) {
            let label = if s.name.is_empty() {
                "(no name)"
            } else {
                s.name.as_str()
            };
            return Some(format!(
                "Camera '{label}': the address must start with rtsp:// or rtsps://"
            ));
        }
    }
    if cam.extensions.len() > MAX_EXTENSIONS {
        return Some(format!(
            "There are more than {MAX_EXTENSIONS} browser extensions"
        ));
    }
    for ext in &cam.extensions {
        if normalize_extension_origin(ext).is_none() {
            return Some(format!(
                "Browser extension '{ext}': an extension ID is 32 letters from a to p, as chrome://extensions shows it"
            ));
        }
    }
    None
}

/// Checks if a local HTTP `Origin` header matches a configured Chrome extension for `/api/camera/tab(s)`.
pub fn is_allowed_extension_origin(cfg: &Map<String, Value>, origin: &str) -> bool {
    if !origin.starts_with("chrome-extension://") {
        return false;
    }
    let cam = parse_camera_config(cfg);
    cam.extensions.iter().any(|e| e == origin)
}

/// Strict JPEG structural validator (`CameraFeeds.IsJpeg`) for untrusted browser tab uploads.
pub fn is_valid_jpeg(b: &[u8]) -> bool {
    if b.len() < 4 || b.len() > MAX_TAB_FRAME {
        return false;
    }
    if b[0] != 0xFF || b[1] != 0xD8 || b[b.len() - 2] != 0xFF || b[b.len() - 1] != 0xD9 {
        return false;
    }
    let end = b.len() - 2;
    let mut i = 2usize;
    let mut has_sof = false;
    while i < end {
        if b[i] != 0xFF {
            return false;
        }
        while i < end && b[i] == 0xFF {
            i += 1;
        }
        if i >= end {
            return false;
        }
        let marker = b[i];
        i += 1;
        // Standalone markers (RST0..7, SOI, EOI, TEM)
        if matches!(marker, 0xD0..=0xD9 | 0x01) {
            continue;
        }
        if i + 2 > end {
            return false;
        }
        let seg_len = u16::from_be_bytes([b[i], b[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > end {
            return false;
        }
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            if seg_len < 8 {
                return false;
            }
            let h = u16::from_be_bytes([b[i + 3], b[i + 4]]);
            let w = u16::from_be_bytes([b[i + 5], b[i + 6]]);
            if h == 0 || w == 0 {
                return false;
            }
            has_sof = true;
        }
        if marker == 0xDA {
            return has_sof && i + seg_len < end;
        }
        i += seg_len;
    }
    false
}

pub fn mask_camera_log(text: &str, url: &str) -> String {
    let mut out = if !url.is_empty() {
        text.replace(url, "<camera>")
    } else {
        text.to_string()
    };
    static USERINFO_RE: OnceLock<Regex> = OnceLock::new();
    out = USERINFO_RE
        .get_or_init(|| Regex::new(r"://[^/\s@?#]*@").unwrap())
        .replace_all(&out, "://***@")
        .into_owned();
    static SECRET_RE: OnceLock<Regex> = OnceLock::new();
    out = SECRET_RE
        .get_or_init(|| {
            Regex::new(r"(?i)(pass(?:word)?|pwd|token|key|auth|secret)=[^&\s]*").unwrap()
        })
        .replace_all(&out, "$1=***")
        .into_owned();
    if let Ok(u) = Url::parse(url)
        && let Some(h) = u.host_str().filter(|h| h.len() >= 3)
    {
        out = out.replace(h, "<host>");
    }
    out.chars().take(300).collect()
}

fn classify_ffmpeg_stderr(stderr: &str) -> &'static str {
    let lc = stderr.to_ascii_lowercase();
    if lc.contains("unauthorized")
        || lc.contains("authorization failed")
        || lc.contains("403 forbidden")
    {
        "login"
    } else if lc.contains("connection refused")
        || lc.contains("timed out")
        || lc.contains("no route to host")
        || lc.contains("unreachable")
        || lc.contains("could not resolve")
        || lc.contains("name or service not known")
        || lc.contains("no such host")
        || lc.contains("failed to resolve")
        || lc.contains("connection reset")
        || lc.contains("i/o error")
        || lc.contains("error number -138")
    {
        "unreachable"
    } else {
        "no-picture"
    }
}

// ---------------------------------------------------------------------------
// CameraFeeds Runtime
// ---------------------------------------------------------------------------

pub enum CameraReply {
    Jpeg(Arc<[u8]>),
    NoContent,
    Error(u16, &'static str),
}

struct ActiveFeed {
    source: CameraSource,
    generation: u64,
    wanted_until: i64,
    started_at: i64,
    frame: Option<Arc<[u8]>>,
    frame_at: i64,
    frame_seq: u64,
    got_frame: bool,
    state: &'static str,
    last_error: Option<String>,
    retry_at: i64,
    backoff_ms: i64,
    running: bool,
    served: HashMap<String, u64>,
    cancel_tx: Option<watch::Sender<bool>>,
}

pub struct CameraFeeds {
    cfg: Arc<ConfigStore>,
    feeds: Arc<Mutex<HashMap<String, ActiveFeed>>>,
    wake: tokio::sync::Notify,
}

impl CameraFeeds {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            feeds: Arc::new(Mutex::new(HashMap::new())),
            wake: tokio::sync::Notify::new(),
        }
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if *shutdown.borrow() {
                    break;
                }
                let empty = me
                    .feeds
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_empty();
                if empty {
                    let notified = me.wake.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    if !me
                        .feeds
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .is_empty()
                    {
                        continue;
                    }
                    tokio::select! {
                        _ = notified => {}
                        _ = shutdown.changed() => { break; }
                    }
                    continue;
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {
                        me.tick();
                    }
                    _ = shutdown.changed() => { break; }
                }
            }
            let mut g = me.feeds.lock().unwrap_or_else(|e| e.into_inner());
            for (_, f) in g.drain() {
                if let Some(tx) = f.cancel_tx {
                    let _ = tx.send(true);
                }
            }
        });
    }

    /// `PUT /api/settings` hook (`CameraFeeds.SettingsSaved`).
    pub fn settings_saved(&self) {
        let (live, _) = self.cfg.get_cached();
        let cam = parse_camera_config(&live);
        let shown_ids: HashSet<String> = pb_ai::http_client::enabled_widgets(&live)
            .into_iter()
            .filter(|w| w.wtype == "camera")
            .filter_map(|w| {
                w.opt_str("camera")
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
            })
            .collect();

        let mut g = self.feeds.lock().unwrap_or_else(|e| e.into_inner());
        let drop_ids: Vec<String> = g
            .iter()
            .filter(|(id, feed)| {
                let Some(now_src) = cam.sources.iter().find(|s| s.id == **id) else {
                    return true;
                };
                if now_src.shows_computer() && !cam.desktop {
                    return true;
                }
                if !shown_ids.contains(*id) {
                    return true;
                }
                !now_src.same_capture(&feed.source)
            })
            .map(|(k, _)| k.clone())
            .collect();
        for id in drop_ids {
            if let Some(old) = g.remove(&id)
                && let Some(tx) = old.cancel_tx
            {
                let _ = tx.send(true);
            }
        }
    }

    fn tick(&self) {
        let (live, _) = self.cfg.get_cached();
        let cam = parse_camera_config(&live);
        let now = now_epoch_ms();
        let mut to_spawn: Vec<(String, CameraSource, u64, watch::Receiver<bool>)> = Vec::new();
        {
            let mut g = self.feeds.lock().unwrap_or_else(|e| e.into_inner());
            let mut drop_ids = Vec::new();
            for (id, f) in g.iter_mut() {
                if now >= f.wanted_until || (f.source.shows_computer() && !cam.desktop) {
                    drop_ids.push(id.clone());
                    continue;
                }
                if f.source.kind == "tab" {
                    continue;
                }
                let stalled = f.running
                    && now
                        - if f.got_frame {
                            f.frame_at
                        } else {
                            f.started_at
                        }
                        > STALL_MS;
                if stalled {
                    if let Some(tx) = f.cancel_tx.take() {
                        let _ = tx.send(true);
                    }
                    f.running = false;
                    f.state = if let Some(ref e) = f.last_error {
                        classify_ffmpeg_stderr(e)
                    } else if f.got_frame {
                        "no-picture"
                    } else {
                        "unreachable"
                    };
                    f.frame = None;
                    f.got_frame = false;
                    f.generation = f.generation.wrapping_add(1);
                    let next_b = if f.backoff_ms == 0 {
                        2_000
                    } else {
                        (f.backoff_ms * 2).min(MAX_BACKOFF_MS)
                    };
                    f.backoff_ms = next_b;
                    f.retry_at = now + next_b;
                } else if !f.running && now >= f.retry_at {
                    f.generation = f.generation.wrapping_add(1);
                    f.started_at = now;
                    f.running = true;
                    f.last_error = None;
                    let (tx, rx) = watch::channel(false);
                    f.cancel_tx = Some(tx);
                    to_spawn.push((id.clone(), f.source.clone(), f.generation, rx));
                }
            }
            for id in drop_ids {
                if let Some(old) = g.remove(&id)
                    && let Some(tx) = old.cancel_tx
                {
                    let _ = tx.send(true);
                }
            }
        }
        let ff_cfg = (!cam.ffmpeg.is_empty()).then_some(cam.ffmpeg);
        for (id, src, gen_id, rx) in to_spawn {
            spawn_rtsp_feed(Arc::clone(&self.feeds), id, src, gen_id, ff_cfg.clone(), rx);
        }
    }

    /// `GET /api/camera?widget=&fresh=&screen=`.
    pub fn frame(
        &self,
        device_id: Option<&str>,
        widget: Option<&str>,
        fresh: bool,
        screen_sign: bool,
        route: CameraRoute,
    ) -> CameraReply {
        let (live, _) = self.cfg.get_cached();
        let Some(wkey) = widget.map(str::trim).filter(|s| !s.is_empty()) else {
            return CameraReply::Error(404, "unknown");
        };
        let Some(opts) = pb_config::widget_edits::find_panel_widget_options(
            &live,
            device_id,
            Some(wkey),
            "camera",
        ) else {
            return CameraReply::Error(404, "unknown");
        };
        let cam_id = opts
            .get("camera")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        if cam_id.is_empty() {
            return CameraReply::Error(404, "pick");
        }
        let cam = parse_camera_config(&live);
        let Some(src) = cam.sources.into_iter().find(|s| s.id == cam_id) else {
            return CameraReply::Error(404, "pick");
        };
        if src.shows_computer() {
            if !cam.desktop || (src.kind == "desktop" && !DESKTOP_SUPPORTED) {
                return CameraReply::Error(403, "screen-off");
            }
            if route == CameraRoute::Wifi && !cam.desktop_over_wifi {
                return CameraReply::Error(403, "screen-wifi");
            }
        }
        if screen_sign != src.shows_computer() {
            return CameraReply::Error(409, "screen-changed");
        }

        let now = now_epoch_ms();
        let ff_cfg = (!cam.ffmpeg.is_empty()).then_some(cam.ffmpeg);
        let mut to_spawn: Option<(CameraSource, u64, watch::Receiver<bool>)> = None;

        let reply = {
            let mut g = self.feeds.lock().unwrap_or_else(|e| e.into_inner());
            let needs_create = match g.get(&cam_id) {
                Some(f) if f.source.same_capture(&src) => false,
                Some(_) => {
                    if let Some(old) = g.remove(&cam_id)
                        && let Some(tx) = old.cancel_tx
                    {
                        let _ = tx.send(true);
                    }
                    true
                }
                None => true,
            };
            if needs_create {
                let is_tab = src.kind == "tab";
                let count_bucket = g
                    .values()
                    .filter(|f| (f.source.kind == "tab") == is_tab)
                    .count();
                let limit = if is_tab {
                    MAX_RUNNING_TABS
                } else {
                    MAX_RUNNING
                };
                if count_bucket >= limit {
                    return CameraReply::Error(503, "busy");
                }
                if is_tab {
                    g.insert(
                        cam_id.clone(),
                        ActiveFeed {
                            source: src,
                            generation: 1,
                            wanted_until: now + KEEP_MS,
                            started_at: now,
                            frame: None,
                            frame_at: 0,
                            frame_seq: 0,
                            got_frame: false,
                            state: "tab-waiting",
                            last_error: None,
                            retry_at: 0,
                            backoff_ms: 0,
                            running: false,
                            served: HashMap::new(),
                            cancel_tx: None,
                        },
                    );
                } else {
                    let (tx, rx) = watch::channel(false);
                    to_spawn = Some((src.clone(), 1, rx));
                    g.insert(
                        cam_id.clone(),
                        ActiveFeed {
                            source: src,
                            generation: 1,
                            wanted_until: now + KEEP_MS,
                            started_at: now,
                            frame: None,
                            frame_at: 0,
                            frame_seq: 0,
                            got_frame: false,
                            state: "starting",
                            last_error: None,
                            retry_at: now + STALL_MS,
                            backoff_ms: 0,
                            running: true,
                            served: HashMap::new(),
                            cancel_tx: Some(tx),
                        },
                    );
                }
            }
            let f = g.get_mut(&cam_id).unwrap();
            f.wanted_until = now + KEEP_MS;
            if let Some(ref jpeg) = f.frame {
                if now - f.frame_at <= FRESH_MS {
                    let dev = device_id.map(str::trim).unwrap_or("");
                    if !dev.is_empty() && !fresh {
                        let asker = format!("{dev}\n{wkey}");
                        if f.served.get(&asker) == Some(&f.frame_seq) {
                            return CameraReply::NoContent;
                        }
                        if f.served.len() > 64 {
                            f.served.clear();
                        }
                        f.served.insert(asker, f.frame_seq);
                    }
                    CameraReply::Jpeg(Arc::clone(jpeg))
                } else {
                    let st = if f.source.kind == "tab" {
                        "tab-waiting"
                    } else {
                        "no-picture"
                    };
                    CameraReply::Error(503, st)
                }
            } else {
                CameraReply::Error(503, f.state)
            }
        };

        if let Some((src, gen_id, rx)) = to_spawn {
            spawn_rtsp_feed(Arc::clone(&self.feeds), cam_id, src, gen_id, ff_cfg, rx);
        }
        self.wake.notify_one();
        reply
    }

    /// `POST /api/camera/tab?id=...` (local-only + listed Chrome extensions).
    pub fn push_tab(&self, id: Option<&str>, jpeg: Option<Vec<u8>>) -> (u16, Value) {
        let Some(cid) = id
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
        else {
            return (404, json!({ "wanted": false }));
        };
        let (live, _) = self.cfg.get_cached();
        let cam = parse_camera_config(&live);
        let Some(src) = cam
            .sources
            .into_iter()
            .find(|s| s.id == cid && s.kind == "tab")
        else {
            return (404, json!({ "wanted": false }));
        };
        if !cam.desktop {
            return (403, json!({ "wanted": false }));
        }
        if let Some(ref bytes) = jpeg
            && !is_valid_jpeg(bytes)
        {
            return (400, json!({ "wanted": false }));
        }
        let now = now_epoch_ms();
        let mut g = self.feeds.lock().unwrap_or_else(|e| e.into_inner());
        let Some(feed) = g.get_mut(&cid) else {
            return (200, json!({ "wanted": false }));
        };
        if !feed.source.same_capture(&src) || now >= feed.wanted_until {
            return (200, json!({ "wanted": false }));
        }
        if let Some(bytes) = jpeg {
            feed.frame = Some(Arc::from(bytes));
            feed.frame_at = now;
            feed.frame_seq = feed.frame_seq.wrapping_add(1);
            feed.got_frame = true;
            feed.state = "live";
        }
        (200, json!({ "wanted": true }))
    }

    /// `GET /api/camera/tabs` (local-only + listed Chrome extensions).
    pub fn tabs_json(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let cam = parse_camera_config(&live);
        let tabs: Vec<Value> = if cam.desktop {
            cam.sources
                .into_iter()
                .filter(|s| s.kind == "tab")
                .map(|s| json!({ "id": s.id, "name": s.name, "fps": s.fps }))
                .collect()
        } else {
            Vec::new()
        };
        json!({ "on": cam.desktop, "tabs": tabs })
    }
}

fn spawn_rtsp_feed(
    feeds: Arc<Mutex<HashMap<String, ActiveFeed>>>,
    id: String,
    src: CameraSource,
    gen_id: u64,
    ffmpeg_cfg: Option<String>,
    mut cancel_rx: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        let Some(ffmpeg) = find_ffmpeg(ffmpeg_cfg.as_deref()) else {
            let mut g = feeds.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(f) = g.get_mut(&id)
                && f.generation == gen_id
            {
                f.state = "no-ffmpeg";
                f.running = false;
                f.retry_at = now_epoch_ms() + 10_000;
            }
            return;
        };
        let rtsp_transport =
            if src.transport == "udp" && !src.url.to_ascii_lowercase().starts_with("rtsps:") {
                "udp"
            } else {
                "tcp"
            };
        let vf = format!("fps={},scale='min(1280,iw)':-2", src.fps);
        let mut cmd = tokio::process::Command::new(ffmpeg);
        cmd.args([
            "-hide_banner",
            "-nostdin",
            "-loglevel",
            "error",
            "-rtsp_transport",
            rtsp_transport,
            "-i",
            &src.url,
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &vf,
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
            let mut g = feeds.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(f) = g.get_mut(&id)
                && f.generation == gen_id
            {
                f.state = "no-ffmpeg";
                f.running = false;
                f.retry_at = now_epoch_ms() + 10_000;
            }
            return;
        };
        let Some(mut stdout) = child.stdout.take() else {
            return;
        };
        let stderr_task = child.stderr.take().map(|mut se| {
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 1024];
                while let Ok(n) = se.read(&mut tmp).await {
                    if n == 0 {
                        break;
                    }
                    if buf.len() < 8192 {
                        let take = (8192 - buf.len()).min(n);
                        buf.extend_from_slice(&tmp[..take]);
                    }
                }
                String::from_utf8_lossy(&buf).into_owned()
            })
        });

        let mut splitter = JpegSplitter::new(MAX_TAB_FRAME);
        let mut chunk = [0u8; 16 * 1024];
        loop {
            tokio::select! {
                _ = cancel_rx.changed() => {
                    let _ = child.kill().await;
                    return;
                }
                rd = stdout.read(&mut chunk) => {
                    match rd {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            splitter.push(&chunk[..n], |jpeg| {
                                let now = now_epoch_ms();
                                let mut g = feeds.lock().unwrap_or_else(|e| e.into_inner());
                                if let Some(f) = g.get_mut(&id)
                                    && f.generation == gen_id
                                {
                                    f.frame = Some(Arc::from(jpeg));
                                    f.frame_at = now;
                                    f.frame_seq = f.frame_seq.wrapping_add(1);
                                    f.got_frame = true;
                                    f.backoff_ms = 0;
                                    f.state = "live";
                                }
                            });
                        }
                    }
                }
            }
        }
        let _ = child.kill().await;
        let err_text = match stderr_task {
            Some(h) => h.await.unwrap_or_default(),
            None => String::new(),
        };
        let now = now_epoch_ms();
        let mut g = feeds.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = g.get_mut(&id)
            && f.generation == gen_id
        {
            f.running = false;
            f.state = if !err_text.trim().is_empty() {
                f.last_error = Some(mask_camera_log(&err_text, &src.url));
                classify_ffmpeg_stderr(&err_text)
            } else if f.got_frame {
                "no-picture"
            } else {
                "unreachable"
            };
            let next_b = if f.backoff_ms == 0 {
                2_000
            } else {
                (f.backoff_ms * 2).min(MAX_BACKOFF_MS)
            };
            f.backoff_ms = next_b;
            f.retry_at = now + next_b;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_camera_settings_extensions_and_jpeg_structure() {
        let valid_ext = "a".repeat(32);
        assert_eq!(
            normalize_extension_origin(&valid_ext).as_deref(),
            Some(format!("chrome-extension://{valid_ext}").as_str())
        );
        assert!(normalize_extension_origin(&"z".repeat(32)).is_none());

        let bad_rtsp: Map<String, Value> = serde_json::from_value(json!({
            "cameras": {
                "sources": [{ "id": "cam001", "name": "Front", "kind": "rtsp", "url": "http://10.0.0.1/cam" }]
            }
        }))
        .unwrap();
        assert!(
            validate_camera_settings(&bad_rtsp)
                .unwrap()
                .contains("rtsp://")
        );

        // Minimal structurally valid JPEG (SOI + SOF0 1x1 + SOS + EOI)
        let valid_jpg: Vec<u8> = vec![
            0xFF, 0xD8, // SOI
            0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x01, 0x00, 0x01, 0x01, 0x01, 0x11,
            0x00, // SOF0
            0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00, // SOS
            0x00, // scan byte
            0xFF, 0xD9, // EOI
        ];
        assert!(is_valid_jpeg(&valid_jpg));
        assert!(!is_valid_jpeg(&[0xFF, 0xD8, 0x00, 0xFF, 0xD9])); // missing SOF/SOS
        assert!(
            mask_camera_log(
                "rtsp://user:secret@10.0.0.5/live",
                "rtsp://user:secret@10.0.0.5/live"
            )
            .contains("<camera>")
        );
    }
}
