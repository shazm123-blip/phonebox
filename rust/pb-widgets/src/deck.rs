//! macOS Control Deck (`ControlDeck.cs`, `ControlDeck.Portable.cs`, `ControlDeck.Tasks.cs`,
//! `ControlDeck.RadioLogos.cs`, `ControlDeck.RadioDirectory.cs`, `ControlDeck.Sleep.cs`,
//! `ControlDeck.Leases.cs`) and AppConsole (`AppConsole.cs`).

type PlayerCache = Mutex<HashMap<bool, (Instant, Option<(String, PathBuf)>)>>;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::net::{ToSocketAddrs, UdpSocket};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use pb_config::ConfigStore;
use pb_mac::audio::AudioControl;
use pb_mac::media::{MediaMonitor, MediaSnapshot};
use pb_mac::shortcuts::ShortcutRunner;
use pb_push::PushStore;
use regex::Regex;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use tokio::sync::{Mutex as AsyncMutex, Semaphore, watch};
use url::Url;

use crate::klipper::{clean_text_max, field_ci, now_epoch_ms, percent_encode_query};
use crate::net::{
    CurlOptions, FetchError, PHONEBOX_UA, curl_fetch, is_public_address, resolve_filtered,
};
use crate::obs::{DeckResult, ObsMonitor};
use crate::plex::PlexControl;
use crate::spotify::SpotifyControl;

const RADIO_LOGO_MAX_BYTES: usize = 2 * 1024 * 1024;
const RADIO_LOGO_MEM_LIMIT: usize = 128;
const RADIO_LOGO_DISK_LIMIT: usize = 256;
const RADIO_LOGO_DISK_TTL: Duration = Duration::from_secs(14 * 86400);
const RADIO_LOGO_SVG_TTL: Duration = Duration::from_secs(300);
const TASK_OUTPUT_MAX_CHARS: usize = 65_536;
const TASK_TIMEOUT_SEC: u64 = 1800;
const SERVER_TIMEOUT_SEC: u64 = 86_400;
const POWER_ARM_MIN_MS: i64 = 1_500;
const POWER_ARM_MAX_MS: i64 = 6_000;
const POWER_ARM_MAX_PENDING: usize = 64;
const RADIO_MIRRORS: &[&str] = &[
    "de1.api.radio-browser.info",
    "fi1.api.radio-browser.info",
    "nl1.api.radio-browser.info",
    "at1.api.radio-browser.info",
    "de2.api.radio-browser.info",
];

// ---------------------------------------------------------------------------
// Configured Deck Actions & Profiles Helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct DeckActionCfg {
    id: String,
    label: String,
    kind: String,
    target: String,
    argument: Option<String>,
    value: i64,
    device: Option<String>,
    icon: Option<String>,
    enabled: bool,
}

fn read_actions(cfg: &Map<String, Value>) -> Vec<DeckActionCfg> {
    let Some(arr) = field_ci(cfg, "controls")
        .and_then(Value::as_object)
        .and_then(|c| field_ci(c, "actions"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in arr {
        if out.len() >= 512 {
            break;
        }
        let Some(o) = item.as_object() else {
            continue;
        };
        let Some(id) = field_ci(o, "id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let label = field_ci(o, "label")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id)
            .to_string();
        let kind = field_ci(o, "kind")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("shortcut")
            .to_string();
        let target = field_ci(o, "target")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let argument = field_ci(o, "argument")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let value = field_ci(o, "value").and_then(Value::as_i64).unwrap_or(100);
        let device = field_ci(o, "device")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let icon = field_ci(o, "icon")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let enabled = field_ci(o, "enabled").and_then(Value::as_bool) != Some(false);
        out.push(DeckActionCfg {
            id: id.to_string(),
            label,
            kind,
            target,
            argument,
            value,
            device,
            icon,
            enabled,
        });
    }
    out
}

fn find_in_path(bins: &[&str]) -> Option<(String, PathBuf)> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(path_env) = std::env::var("PATH") {
        dirs.extend(std::env::split_paths(&path_env));
    }
    for extra in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
        dirs.push(PathBuf::from(extra));
    }
    for name in bins {
        for dir in &dirs {
            let cand = dir.join(name);
            if cand.is_file() {
                return Some(((*name).to_string(), cand));
            }
        }
    }
    None
}

fn find_player_cached(cache: &PlayerCache, is_stream: bool) -> Option<(String, PathBuf)> {
    let mut g = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, hit)) = g.get(&is_stream)
        && at.elapsed() < Duration::from_secs(15)
    {
        return hit.clone();
    }
    let bins: &[&str] = if is_stream {
        &["ffplay", "mpv", "cvlc", "vlc"]
    } else {
        &["ffplay", "mpv", "cvlc", "vlc", "afplay"]
    };
    let hit = find_in_path(bins);
    g.insert(is_stream, (Instant::now(), hit.clone()));
    hit
}

fn find_gh_cli() -> Option<PathBuf> {
    find_in_path(&["gh"]).map(|(_, p)| p)
}

fn player_args(bin_name: &str, target: &str, volume: i64) -> Vec<String> {
    let clamped = volume.clamp(0, 100);
    let norm = format!("{:.2}", (clamped as f64) / 100.0)
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string();
    match bin_name {
        "ffplay" => vec![
            "-nodisp".into(),
            "-autoexit".into(),
            "-vn".into(),
            "-sn".into(),
            "-loglevel".into(),
            "error".into(),
            "-volume".into(),
            clamped.to_string(),
            "-i".into(),
            target.into(),
        ],
        "mpv" => vec![
            "--no-config".into(),
            "--no-terminal".into(),
            "--no-video".into(),
            "--really-quiet".into(),
            format!("--volume={clamped}"),
            "--".into(),
            target.into(),
        ],
        "afplay" => vec!["-v".into(), norm, target.into()],
        _ => vec![
            "--intf".into(),
            "dummy".into(),
            "--no-one-instance".into(),
            "--play-and-exit".into(),
            "--no-video".into(),
            "--quiet".into(),
            format!("--gain={norm}"),
            "--".into(),
            target.into(),
        ],
    }
}

// ---------------------------------------------------------------------------
// OSC 1.0 UDP Packet Builder
// ---------------------------------------------------------------------------

pub fn encode_osc_float(address: &str, value: f32) -> Result<Vec<u8>, &'static str> {
    if !address.starts_with('/')
        || address.len() > 256
        || !address.bytes().all(|b| (33..=126).contains(&b))
    {
        return Err("Invalid OSC address");
    }
    let mut out = Vec::with_capacity(address.len() + 12);
    out.extend_from_slice(address.as_bytes());
    out.push(0);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
    out.extend_from_slice(b",f\0\0");
    out.extend_from_slice(&value.to_be_bytes());
    Ok(out)
}

fn send_osc_udp(endpoint: &str, address: &str, value: f32) -> Result<(), String> {
    let target = endpoint
        .trim()
        .strip_prefix("udp://")
        .unwrap_or(endpoint.trim());
    let addr = target
        .to_socket_addrs()
        .map_err(|_| "Invalid OSC host or port".to_string())?
        .next()
        .ok_or_else(|| "Invalid OSC host or port".to_string())?;
    let pkt = encode_osc_float(address, value).map_err(str::to_string)?;
    let bind_addr = if addr.is_ipv6() {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    };
    let sock = UdpSocket::bind(bind_addr).map_err(|e| e.to_string())?;
    sock.send_to(&pkt, addr).map_err(|e| e.to_string())?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Radio Logos (SSRF-safe cache + Monogram SVG fallback)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct RadioLogoBytes {
    pub data: Vec<u8>,
    pub content_type: &'static str,
    pub is_fallback: bool,
}

fn radio_logo_cache_key(a: &DeckActionCfg, allow_online: bool) -> String {
    let raw = format!(
        "{}\n{}\n{}\n{}",
        a.icon.as_deref().unwrap_or("").trim(),
        a.label.trim(),
        a.target.trim(),
        if allow_online { "1" } else { "0" }
    );
    hex::encode(Sha256::digest(raw.as_bytes()))[..24].to_string()
}

fn sniff_raster_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 32 {
        return None;
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        Some("image/x-icon")
    } else {
        None
    }
}

fn monogram_svg(label: &str) -> RadioLogoBytes {
    let mut letters = String::new();
    for word in label.split_whitespace() {
        if let Some(ch) = word.chars().find(|c| c.is_alphanumeric()) {
            for uc in ch.to_uppercase() {
                letters.push(uc);
            }
            if letters.chars().count() >= 2 {
                break;
            }
        }
    }
    if letters.is_empty() {
        letters.push('R');
    }
    let text: String = letters
        .chars()
        .take(2)
        .map(|c| match c {
            '<' | '>' | '&' | '"' | '\'' => 'R',
            other => other,
        })
        .collect();
    let hash = Sha256::digest(label.as_bytes());
    let hue = ((hash[0] as u16) * 360) / 256;
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 96"><rect width="96" height="96" rx="20" fill="hsl({hue},45%,28%)"/><text x="48" y="60" text-anchor="middle" font-family="-apple-system,system-ui,sans-serif" font-size="38" font-weight="700" fill="#ffffff">{text}</text></svg>"##
    );
    RadioLogoBytes {
        data: svg.into_bytes(),
        content_type: "image/svg+xml",
        is_fallback: true,
    }
}

fn fetch_public_image_sync(raw_url: &str, timeout: Duration) -> Option<RadioLogoBytes> {
    let mut cur = Url::parse(raw_url.trim()).ok()?;
    for _ in 0..=5 {
        if cur.scheme() != "http" && cur.scheme() != "https" {
            return None;
        }
        let host = cur.host_str()?.to_string();
        let port = cur
            .port_or_known_default()
            .unwrap_or(if cur.scheme() == "https" { 443 } else { 80 });
        let ips = resolve_filtered(&host, port, is_public_address).ok()?;
        let url_s = cur.to_string();
        let mut opts = CurlOptions::get(&url_s);
        opts.user_agent = PHONEBOX_UA;
        opts.timeout = timeout;
        opts.connect_timeout = timeout;
        opts.max_body_bytes = RADIO_LOGO_MAX_BYTES;
        opts.allow_redirects = None;
        opts.no_proxy = true;
        opts.resolve_ip = Some((host, port, ips[0]));
        let resp = curl_fetch(&opts).ok()?;
        if (300..400).contains(&resp.status) {
            let loc = resp.header("location")?;
            let next = cur.join(loc).ok()?;
            // Block https -> http downgrade
            if cur.scheme() == "https" && next.scheme() == "http" {
                return None;
            }
            cur = next;
            continue;
        }
        if !(200..300).contains(&resp.status) {
            return None;
        }
        let mime = sniff_raster_mime(&resp.body)?;
        return Some(RadioLogoBytes {
            data: resp.body,
            content_type: mime,
            is_fallback: false,
        });
    }
    None
}

fn fetch_public_json_sync(
    url_s: &str,
    timeout: Duration,
    max_bytes: usize,
) -> Result<Value, String> {
    let u = Url::parse(url_s).map_err(|e| e.to_string())?;
    let host = u
        .host_str()
        .ok_or_else(|| "invalid host".to_string())?
        .to_string();
    let port = u
        .port_or_known_default()
        .unwrap_or(if u.scheme() == "https" { 443 } else { 80 });
    let ips = resolve_filtered(&host, port, is_public_address).map_err(|e| e.to_string())?;
    let mut opts = CurlOptions::get(url_s);
    opts.user_agent = PHONEBOX_UA;
    opts.timeout = timeout;
    opts.connect_timeout = timeout;
    opts.max_body_bytes = max_bytes;
    opts.allow_redirects = None;
    opts.no_proxy = true;
    opts.compressed = true;
    opts.resolve_ip = Some((host, port, ips[0]));
    let resp = curl_fetch(&opts).map_err(|e| e.to_string())?;
    if !(200..300).contains(&resp.status) {
        return Err(format!("HTTP {}", resp.status));
    }
    serde_json::from_slice::<Value>(&resp.body).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Control Tasks (task / server runner with rolling 64 KiB output)
// ---------------------------------------------------------------------------

struct TaskState {
    generation: u64,
    status: String,
    output: String,
    cancel_tx: Option<watch::Sender<bool>>,
}

struct SoundProc {
    generation: u64,
    is_radio: bool,
    cancel_tx: watch::Sender<bool>,
}

struct DeckRuntime {
    next_gen: u64,
    sounds: HashMap<String, SoundProc>,
    active_radios: Vec<String>,
    last_radio_id: Option<String>,
    radio_started_at: i64,
    radio_elapsed_ms: i64,
    duck_percent: Option<i64>,
    sleep_timers: HashMap<String, i64>,
    power_nonces: HashMap<String, (String, i64)>, // nonce -> (action, created_ms)
    tasks: HashMap<String, TaskState>,
    logo_mem: HashMap<String, (Instant, RadioLogoBytes)>,
}

pub struct ControlDeck {
    cfg: Arc<ConfigStore>,
    audio: Arc<AudioControl>,
    media: Arc<MediaMonitor>,
    shortcuts: Arc<ShortcutRunner>,
    push: Arc<PushStore>,
    obs: Arc<ObsMonitor>,
    spotify: Arc<SpotifyControl>,
    plex: Arc<PlexControl>,
    logos_dir: PathBuf,
    player_cache: PlayerCache,
    rt: Arc<Mutex<DeckRuntime>>,
    media_focus: AsyncMutex<()>,
    tick_needed: tokio::sync::Notify,
}

impl ControlDeck {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cfg: Arc<ConfigStore>,
        audio: Arc<AudioControl>,
        media: Arc<MediaMonitor>,
        shortcuts: Arc<ShortcutRunner>,
        push: Arc<PushStore>,
        obs: Arc<ObsMonitor>,
        spotify: Arc<SpotifyControl>,
        plex: Arc<PlexControl>,
    ) -> Self {
        let logos_dir = cfg.config_dir().join("radio-logos");
        Self {
            cfg,
            audio,
            media,
            shortcuts,
            push,
            obs,
            spotify,
            plex,
            logos_dir,
            player_cache: Mutex::new(HashMap::new()),
            rt: Arc::new(Mutex::new(DeckRuntime {
                next_gen: 1,
                sounds: HashMap::new(),
                active_radios: Vec::new(),
                last_radio_id: None,
                radio_started_at: 0,
                radio_elapsed_ms: 0,
                duck_percent: None,
                sleep_timers: HashMap::new(),
                power_nonces: HashMap::new(),
                tasks: HashMap::new(),
                logo_mem: HashMap::new(),
            })),
            media_focus: AsyncMutex::new(()),
            tick_needed: tokio::sync::Notify::new(),
        }
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = me.wait_for_tick() => {
                        me.background_tick().await;
                    }
                    _ = shutdown.changed() => { break; }
                }
            }
            me.stop_all_sounds_and_tasks();
        });
    }

    fn stop_all_sounds_and_tasks(&self) {
        let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
        for (_, sp) in g.sounds.drain() {
            let _ = sp.cancel_tx.send(true);
        }
        g.active_radios.clear();
        for t in g.tasks.values_mut() {
            if let Some(tx) = t.cancel_tx.take() {
                let _ = tx.send(true);
            }
        }
    }

    async fn wait_for_tick(&self) {
        loop {
            let active = {
                let rt = self.rt.lock().unwrap_or_else(|e| e.into_inner());
                !rt.active_radios.is_empty()
                    || !rt.sleep_timers.is_empty()
                    || !rt.power_nonces.is_empty()
            };
            if active {
                tokio::time::sleep(Duration::from_millis(250)).await;
                return;
            }
            self.tick_needed.notified().await;
        }
    }

    async fn background_tick(&self) {
        self.reconcile_radios(false).await;
        let now = now_epoch_ms();
        let due: Vec<String> = {
            let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
            let d: Vec<String> = g
                .sleep_timers
                .iter()
                .filter(|(_, at)| now >= **at)
                .map(|(k, _)| k.clone())
                .collect();
            for k in &d {
                g.sleep_timers.remove(k);
            }
            g.power_nonces
                .retain(|_, (_, at)| now - *at <= POWER_ARM_MAX_MS * 2);
            d
        };
        for id in due {
            if id == "current" {
                let _ = self.media.control_async("pause", None).await;
                self.stop_all_radios(false);
            }
        }
    }

    // --- Media Focus & Radio/Now Playing Integration ---

    pub fn effective_media(&self, system_media: Option<MediaSnapshot>) -> Option<MediaSnapshot> {
        let (live, _) = self.cfg.get_cached();
        let actions = read_actions(&live);
        let now = now_epoch_ms();
        let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());

        if let Some(active_id) = g.active_radios.last().cloned()
            && g.sounds.contains_key(&active_id)
        {
            let label = actions
                .iter()
                .find(|a| a.id == active_id && a.kind == "radio")
                .map(|a| a.label.clone())
                .unwrap_or(active_id);
            return Some(MediaSnapshot {
                app: "Internet Radio".to_string(),
                title: label,
                artist: "Live stream".to_string(),
                album: String::new(),
                playing: true,
                pos_ms: (now - g.radio_started_at).max(0),
                dur_ms: 0,
                art_id: 0,
                can_seek: false,
                playback_rate: 1.0,
                players: 0,
                player_index: 0,
                sampled_at: Some(Instant::now()),
            });
        }

        if system_media.as_ref().is_some_and(|m| m.playing) {
            g.last_radio_id = None;
            g.radio_started_at = 0;
            g.radio_elapsed_ms = 0;
            return system_media;
        }

        if let Some(ref last_id) = g.last_radio_id
            && let Some(act) = actions
                .iter()
                .find(|a| a.id == *last_id && a.kind == "radio" && a.enabled)
        {
            return Some(MediaSnapshot {
                app: "Internet Radio".to_string(),
                title: act.label.clone(),
                artist: "Paused".to_string(),
                album: String::new(),
                playing: false,
                pos_ms: g.radio_elapsed_ms.max(0),
                dur_ms: 0,
                art_id: 0,
                can_seek: false,
                playback_rate: 1.0,
                players: 0,
                player_index: 0,
                sampled_at: Some(Instant::now()),
            });
        }

        system_media
    }

    pub fn stop_all_radios(&self, clear_last: bool) {
        let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
        let radio_ids: Vec<String> = g
            .sounds
            .iter()
            .filter(|(_, sp)| sp.is_radio)
            .map(|(k, _)| k.clone())
            .collect();
        for id in radio_ids {
            if let Some(sp) = g.sounds.remove(&id) {
                let _ = sp.cancel_tx.send(true);
            }
        }
        if !g.active_radios.is_empty() && !clear_last {
            g.radio_elapsed_ms = (now_epoch_ms() - g.radio_started_at).max(0);
        }
        g.active_radios.clear();
        if clear_last {
            g.last_radio_id = None;
            g.radio_started_at = 0;
            g.radio_elapsed_ms = 0;
        }
    }

    fn stop_radio(&self, id: &str, clear_last: bool) {
        let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sp) = g.sounds.remove(id) {
            let _ = sp.cancel_tx.send(true);
        }
        let was_active = g.active_radios.iter().any(|x| x == id);
        g.active_radios.retain(|x| x != id);
        if was_active && !clear_last {
            g.radio_elapsed_ms = (now_epoch_ms() - g.radio_started_at).max(0);
        }
        if clear_last && g.last_radio_id.as_deref() == Some(id) {
            g.last_radio_id = None;
            g.radio_started_at = 0;
            g.radio_elapsed_ms = 0;
        }
    }

    fn stop_sound(&self, id: Option<&str>) {
        let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(target) = id {
            if let Some(sp) = g.sounds.remove(target) {
                let _ = sp.cancel_tx.send(true);
            }
            g.active_radios.retain(|x| x != target);
        } else {
            for (_, sp) in g.sounds.drain() {
                let _ = sp.cancel_tx.send(true);
            }
            g.active_radios.clear();
            g.last_radio_id = None;
        }
    }

    fn start_audio_process(&self, id: &str, target: &str, volume: i64, is_radio: bool) -> bool {
        let Some((bin_name, bin_path)) = find_player_cached(&self.player_cache, is_radio) else {
            return false;
        };
        let args = player_args(&bin_name, target, volume);
        let mut cmd = tokio::process::Command::new(bin_path);
        cmd.args(&args)
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let Ok(mut child) = cmd.spawn() else {
            return false;
        };
        let (tx, mut rx) = watch::channel(false);
        let my_gen = {
            let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
            let my_gen = g.next_gen;
            g.next_gen = g.next_gen.wrapping_add(1);
            if let Some(old) = g.sounds.remove(id) {
                let _ = old.cancel_tx.send(true);
            }
            g.sounds.insert(
                id.to_string(),
                SoundProc {
                    generation: my_gen,
                    is_radio,
                    cancel_tx: tx,
                },
            );
            if is_radio {
                g.active_radios.retain(|x| x != id);
                g.active_radios.push(id.to_string());
                self.tick_needed.notify_one();
                g.last_radio_id = Some(id.to_string());
                g.radio_started_at = now_epoch_ms();
                g.radio_elapsed_ms = 0;
            }
            my_gen
        };
        let rt_arc = Arc::clone(&self.rt);
        let id_owned = id.to_string();
        tokio::spawn(async move {
            tokio::select! {
                _ = child.wait() => {}
                _ = rx.changed() => {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                }
            }
            let mut g = rt_arc.lock().unwrap_or_else(|e| e.into_inner());
            if g.sounds
                .get(&id_owned)
                .is_some_and(|cur| cur.generation == my_gen)
            {
                g.sounds.remove(&id_owned);
                if is_radio && g.active_radios.iter().any(|x| x == &id_owned) {
                    g.active_radios.retain(|x| x != &id_owned);
                    g.radio_elapsed_ms = (now_epoch_ms() - g.radio_started_at).max(0);
                }
            }
        });
        true
    }

    async fn start_radio_and_pause_media_core(&self, act: &DeckActionCfg) -> bool {
        if act.target.is_empty() {
            return false;
        }
        // Stop other radios first
        {
            let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
            let others: Vec<String> = g
                .sounds
                .iter()
                .filter(|(k, sp)| sp.is_radio && *k != &act.id)
                .map(|(k, _)| k.clone())
                .collect();
            for oid in others {
                if let Some(sp) = g.sounds.remove(&oid) {
                    let _ = sp.cancel_tx.send(true);
                }
            }
            g.active_radios.retain(|x| x == &act.id);
        }
        let ok = self.start_audio_process(&act.id, &act.target, act.value, true);
        if ok {
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                self.media.control_async("pause", None),
            )
            .await;
        }
        ok
    }

    /// Handles `POST /api/media/{action}` with media focus coordination for Internet Radio.
    pub async fn handle_media_action(
        &self,
        action: &str,
        ms: Option<i64>,
    ) -> (bool, Option<MediaSnapshot>) {
        let _focus = self.media_focus.lock().await;
        let sys_before = self.media.peek();
        if let Some(handled_ok) = self
            .try_control_radio_media_core(action, sys_before.as_ref())
            .await
        {
            let eff = self.effective_media(self.media.peek());
            return (handled_ok, eff);
        }
        let was_playing = sys_before.as_ref().is_some_and(|m| m.playing);
        let (ok, snap) = self.media.control_async(action, ms).await;
        if ok && (action == "next" || action == "prev" || (action == "playpause" && !was_playing)) {
            self.stop_all_radios(true);
        }
        (ok, self.effective_media(snap))
    }

    async fn try_control_radio_media_core(
        &self,
        action: &str,
        sys_snap: Option<&MediaSnapshot>,
    ) -> Option<bool> {
        if !matches!(action, "playpause" | "pause" | "next" | "prev") {
            return None;
        }
        let (live, _) = self.cfg.get_cached();
        let radios: Vec<DeckActionCfg> = read_actions(&live)
            .into_iter()
            .filter(|a| a.kind == "radio" && a.enabled && !a.target.is_empty())
            .collect();
        let (active_id, last_id) = {
            let g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
            let act = g
                .active_radios
                .last()
                .filter(|id| g.sounds.contains_key(*id))
                .cloned();
            (act, g.last_radio_id.clone())
        };

        if let Some(cur_id) = active_id {
            match action {
                "playpause" | "pause" => {
                    self.stop_radio(&cur_id, false);
                    return Some(true);
                }
                "next" | "prev" => {
                    if radios.len() <= 1 {
                        return Some(true);
                    }
                    let idx = radios.iter().position(|r| r.id == cur_id).unwrap_or(0);
                    let next_idx = if action == "next" {
                        (idx + 1) % radios.len()
                    } else {
                        (idx + radios.len() - 1) % radios.len()
                    };
                    let ok = self
                        .start_radio_and_pause_media_core(&radios[next_idx])
                        .await;
                    return Some(ok);
                }
                _ => return None,
            }
        }

        if sys_snap.is_some_and(|m| m.playing) {
            return None;
        }

        if let Some(lid) = last_id
            && let Some(pos) = radios.iter().position(|r| r.id == lid)
        {
            match action {
                "playpause" => {
                    let ok = self.start_radio_and_pause_media_core(&radios[pos]).await;
                    return Some(ok);
                }
                "next" | "prev" => {
                    let next_idx = if action == "next" {
                        (pos + 1) % radios.len()
                    } else {
                        (pos + radios.len() - 1) % radios.len()
                    };
                    let ok = self
                        .start_radio_and_pause_media_core(&radios[next_idx])
                        .await;
                    return Some(ok);
                }
                _ => return None,
            }
        }
        None
    }

    /// Runs Spotify action with media focus coordination (`Program.cs:286`).
    pub async fn spotify_act(
        &self,
        action: &str,
        id: Option<&str>,
        playlist: Option<&str>,
    ) -> DeckResult {
        let is_focus = matches!(
            action,
            "play-queued" | "playlist" | "play-playlist" | "play-track" | "play" | "next" | "prev"
        );
        if is_focus || action == "pause" {
            let _focus = self.media_focus.lock().await;
            let res = self.spotify.act(action, id, playlist).await;
            if res.ok && is_focus {
                self.stop_all_radios(true);
            }
            res
        } else {
            self.spotify.act(action, id, playlist).await
        }
    }

    /// Runs Plex action with media focus coordination (`Program.cs:301`).
    pub async fn plex_act(&self, action: &str, id: Option<&str>) -> DeckResult {
        if matches!(action, "play-queued" | "playlist") {
            let _focus = self.media_focus.lock().await;
            let res = self.plex.act(action, id).await;
            if res.ok {
                self.stop_all_radios(true);
            }
            res
        } else {
            self.plex.act(action, id).await
        }
    }

    /// `PUT /api/settings` hook: stops disabled radios/sounds/tasks/servers.
    pub fn stop_disabled_controls(&self) {
        let (live, _) = self.cfg.get_cached();
        let enabled_ids: HashSet<String> = read_actions(&live)
            .into_iter()
            .filter(|a| a.enabled)
            .map(|a| a.id)
            .collect();
        let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
        let drop_sounds: Vec<String> = g
            .sounds
            .keys()
            .filter(|id| !enabled_ids.contains(*id))
            .cloned()
            .collect();
        for id in drop_sounds {
            if let Some(sp) = g.sounds.remove(&id) {
                let _ = sp.cancel_tx.send(true);
            }
            g.active_radios.retain(|x| x != &id);
        }
        for (id, task) in g.tasks.iter_mut() {
            if !enabled_ids.contains(id)
                && let Some(tx) = task.cancel_tx.take()
            {
                let _ = tx.send(true);
                task.status = "Stopped".to_string();
            }
        }
    }

    /// `PUT /api/settings` & 250ms loop hook: reconciles active & last radio against current config.
    pub async fn reconcile_radios(&self, wait_for_gate: bool) {
        let _guard = if wait_for_gate {
            Some(self.media_focus.lock().await)
        } else {
            match self.media_focus.try_lock() {
                Ok(g) => Some(g),
                Err(_) => return,
            }
        };
        let (live, _) = self.cfg.get_cached();
        let valid_radios: HashSet<String> = read_actions(&live)
            .into_iter()
            .filter(|a| a.kind == "radio" && a.enabled)
            .map(|a| a.id)
            .collect();

        let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
        let stale: Vec<String> = g
            .sounds
            .iter()
            .filter(|(id, sp)| sp.is_radio && !valid_radios.contains(*id))
            .map(|(k, _)| k.clone())
            .collect();
        for id in stale {
            if let Some(sp) = g.sounds.remove(&id) {
                let _ = sp.cancel_tx.send(true);
            }
            g.active_radios.retain(|x| x != &id);
        }
        let live_sounds: HashSet<String> = g.sounds.keys().cloned().collect();
        g.active_radios
            .retain(|id| live_sounds.contains(id) && valid_radios.contains(id));
        if let Some(ref lid) = g.last_radio_id
            && !valid_radios.contains(lid)
        {
            g.last_radio_id = None;
            g.radio_started_at = 0;
            g.radio_elapsed_ms = 0;
        }
    }

    // --- Control Deck Endpoints ---

    /// `GET /api/controls/state` (exact macOS schema matching `ControlDeck.cs:244-269`).
    pub async fn state_json(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let ctrl_cfg = field_ci(&live, "controls").and_then(Value::as_object);
        let allow_online_logos = ctrl_cfg
            .and_then(|c| field_ci(c, "allowOnlineRadioLogos"))
            .and_then(Value::as_bool)
            == Some(true);
        let allow_power = ctrl_cfg
            .and_then(|c| field_ci(c, "allowPower"))
            .and_then(Value::as_bool)
            == Some(true);
        let sp_configured = ctrl_cfg
            .map(|c| {
                field_ci(c, "spotifyClientId")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty())
                    || field_ci(c, "spotifyToken")
                        .and_then(Value::as_str)
                        .is_some_and(|s| !s.trim().is_empty())
            })
            .unwrap_or(false);
        let plex_configured = ctrl_cfg
            .map(|c| {
                field_ci(c, "plexUrl")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty())
                    && field_ci(c, "plexToken")
                        .and_then(Value::as_str)
                        .is_some_and(|s| !s.trim().is_empty())
            })
            .unwrap_or(false);

        let audio_snap = self.audio.snapshot();
        let audio_json = match audio_snap {
            Some(a) => json!({
                "available": true,
                "error": Value::Null,
                "devices": [{
                    "id": "default",
                    "name": "System output",
                    "direction": "output",
                    "default": true,
                    "volume": a.volume,
                    "muted": a.muted,
                    "peak": 0,
                    "channels": 1,
                    "canControl": a.can_control,
                    "channelVolumes": Value::Null,
                }],
                "sessions": [],
                "defaults": Value::Null,
            }),
            None => json!({
                "available": false,
                "error": "Audio backend is unavailable",
                "devices": [],
                "sessions": [],
                "defaults": Value::Null,
            }),
        };

        let media_snap = self.media.snapshot_async().await;
        let media_arr: Vec<Value> = match media_snap {
            Some(m) => vec![json!({
                "id": "current",
                "name": m.app,
                "title": m.title,
                "playing": m.playing,
                "position": m.pos_ms,
                "duration": m.dur_ms,
                "canSeek": m.can_seek,
                "canShuffle": false,
                "canRepeat": false,
                "shuffle": false,
                "repeat": "None",
            })],
            None => Vec::new(),
        };

        let shortcuts_list = pb_mac::shortcuts::load_shortcuts(&live);
        let shortcut_ids: HashSet<String> = shortcuts_list.iter().map(|s| s.id.clone()).collect();
        let has_stream_player = find_player_cached(&self.player_cache, true).is_some();
        let has_sound_player = find_player_cached(&self.player_cache, false).is_some();
        let has_gh = find_gh_cli().is_some();

        let (actions_json, ducking, sleep_arr) = {
            let g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
            let mut acts = Vec::new();
            for a in read_actions(&live) {
                if !a.enabled {
                    continue;
                }
                let (avail, state, rev) = match a.kind.as_str() {
                    "task" | "server" => {
                        let st = g
                            .tasks
                            .get(&a.id)
                            .map(|t| t.status.clone())
                            .unwrap_or_else(|| "Not started".to_string());
                        (true, Some(st), None)
                    }
                    "service" => (false, Some("Service unavailable".to_string()), None),
                    "sound" => {
                        if has_sound_player {
                            let st = if g.sounds.contains_key(&a.id) {
                                "Playing"
                            } else {
                                "Stopped"
                            };
                            (true, Some(st.to_string()), None)
                        } else {
                            (false, Some("Install ffplay, mpv, or vlc".to_string()), None)
                        }
                    }
                    "radio" => {
                        let r =
                            Some(radio_logo_cache_key(&a, allow_online_logos)[..12].to_string());
                        if has_stream_player {
                            let st = if g.sounds.contains_key(&a.id) {
                                "Playing"
                            } else {
                                "Stopped"
                            };
                            (true, Some(st.to_string()), r)
                        } else {
                            (false, Some("Install ffplay, mpv, or vlc".to_string()), r)
                        }
                    }
                    "workflow" => {
                        if has_gh {
                            (true, Some("Ready".to_string()), None)
                        } else {
                            (false, Some("Install GitHub CLI".to_string()), None)
                        }
                    }
                    "playlist" => {
                        if sp_configured {
                            (true, Some("Ready".to_string()), None)
                        } else {
                            (
                                false,
                                Some("Connect Spotify in desktop settings".to_string()),
                                None,
                            )
                        }
                    }
                    "plex-playlist" => {
                        if plex_configured {
                            (true, Some("Ready".to_string()), None)
                        } else {
                            (
                                false,
                                Some("Connect Plex in desktop settings".to_string()),
                                None,
                            )
                        }
                    }
                    "midi" => (false, Some("MIDI port unavailable".to_string()), None),
                    "app" | "project" | "shortcut" | "focus" => {
                        if shortcut_ids.contains(&a.target) {
                            (true, Some("Ready".to_string()), None)
                        } else {
                            (false, Some("Shortcut is missing".to_string()), None)
                        }
                    }
                    "mixer" | "mixer-mute" => {
                        (false, Some("Mixer is not connected".to_string()), None)
                    }
                    "audio-route" => (false, Some("Unavailable".to_string()), None),
                    _ => (true, Some("Ready".to_string()), None),
                };
                acts.push(json!({
                    "id": a.id,
                    "name": a.label,
                    "kind": a.kind,
                    "state": state,
                    "available": avail,
                    "rev": rev,
                }));
            }
            let sleep_list: Vec<Value> = g
                .sleep_timers
                .iter()
                .map(|(k, at)| json!({ "id": k, "at": at }))
                .collect();
            (acts, g.duck_percent.is_some(), sleep_list)
        };

        let shortcuts_json: Vec<Value> = shortcuts_list
            .into_iter()
            .map(|s| {
                let kind = match s.cmd.as_str() {
                    "builtin:keys" => "keys",
                    "builtin:text" => "text",
                    "builtin:macro" => "macro",
                    c if c.starts_with("builtin:") => "shortcut",
                    _ => "app",
                };
                json!({
                    "id": s.id,
                    "name": if s.label.is_empty() { s.id } else { s.label },
                    "kind": kind,
                    "state": Value::Null,
                    "available": true,
                    "rev": Value::Null,
                })
            })
            .collect();

        let profiles_json: Vec<Value> = ctrl_cfg
            .and_then(|c| field_ci(c, "profiles"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| {
                        let o = p.as_object()?;
                        let id = field_ci(o, "id")?.as_str()?.trim();
                        if id.is_empty() {
                            return None;
                        }
                        let name = field_ci(o, "label")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(id);
                        Some(json!({
                            "id": id,
                            "name": name,
                            "kind": "profile",
                            "state": Value::Null,
                            "available": true,
                            "rev": Value::Null,
                        }))
                    })
                    .collect()
            })
            .unwrap_or_default();

        json!({
            "platform": "macos",
            "audio": audio_json,
            "media": media_arr,
            "mediaError": Value::Null,
            "monitors": [],
            "powerPlans": [],
            "midi": [],
            "hardwareLoading": false,
            "actions": actions_json,
            "shortcuts": shortcuts_json,
            "profiles": profiles_json,
            "allowListening": false,
            "allowPower": allow_power,
            "ducking": ducking,
            "micsToUnmute": 0,
            "equalizer": {
                "available": false,
                "enabled": false,
                "error": "The equalizer is available on Linux only",
                "freqs": [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000],
                "gains": [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                "limit": 12,
            },
            "sleep": sleep_arr,
        })
    }

    /// `GET /api/controls/levels`.
    pub fn levels_json(&self) -> Value {
        if self.audio.snapshot().is_some() {
            json!({ "devices": [{ "id": "default", "peak": 0 }], "sessions": [] })
        } else {
            json!({ "devices": [], "sessions": [] })
        }
    }

    /// `POST /api/controls/capture` (local-only).
    pub fn capture_profile(&self) -> Result<Value, String> {
        let Some(a) = self.audio.snapshot() else {
            return Err("Audio backend is unavailable".to_string());
        };
        let seed = format!("{}:{}", std::process::id(), now_epoch_ms());
        let id = format!(
            "profile-{}",
            &hex::encode(Sha256::digest(seed.as_bytes()))[..12]
        );
        Ok(json!({
            "id": id,
            "label": "Audio profile",
            "levels": [{
                "kind": "device",
                "id": "default",
                "volume": a.volume,
                "muted": a.muted,
            }],
            "actions": [],
            "output": Value::Null,
            "input": Value::Null,
            "defaults": {},
        }))
    }

    /// `GET /api/controls/task-output/{id}` (local-only).
    pub fn task_output(&self, id: &str) -> String {
        let g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
        g.tasks
            .get(id)
            .map(|t| t.output.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "No task output".to_string())
    }

    /// `POST /api/controls/command/{kind}?id=&op=&value=&muted=&lease=`.
    pub async fn command(
        &self,
        kind: &str,
        id: Option<&str>,
        op: Option<&str>,
        value: Option<i64>,
        muted: Option<bool>,
        lease: Option<&str>,
    ) -> DeckResult {
        let id_s = id.unwrap_or("");
        let op_s = op.unwrap_or("");
        if id_s.len() > 2048 || op_s.len() > 64 || lease.is_some_and(|l| l.len() > 64) {
            return DeckResult::err("Invalid control request");
        }
        let (live, _) = self.cfg.get_cached();

        match kind {
            "device" => {
                if id_s != "default" || matches!(op_s, "left" | "right") {
                    return DeckResult::err("This control is unavailable on the selected device");
                }
                let Some(snap) = self.audio.snapshot() else {
                    return DeckResult::err("Audio is unavailable");
                };
                if !snap.can_control {
                    return DeckResult::err("This control is unavailable on the selected device");
                }
                if let Some(v) = value {
                    if !(0..=100).contains(&v) {
                        return DeckResult::err("Invalid control request");
                    }
                    if !self.audio.set_volume(v as i32) {
                        return DeckResult::err("Audio control failed");
                    }
                }
                if let Some(m) = muted
                    && snap.muted != m
                    && !self.audio.toggle_mute()
                {
                    return DeckResult::err("Audio control failed");
                }
                DeckResult::ok()
            }
            "session" => DeckResult::err("Application audio session ended"),
            "default" | "brightness" | "desktop" | "power-plan" => {
                DeckResult::err("This control is unavailable on the selected device")
            }
            "media" => {
                if id_s != "current" {
                    return DeckResult::err("This control is unavailable on the selected device");
                }
                if matches!(op_s, "next" | "prev" | "playpause" | "pause") {
                    let (ok, _) = self.handle_media_action(op_s, value).await;
                    if ok {
                        DeckResult::ok()
                    } else {
                        DeckResult::err("Media control failed")
                    }
                } else {
                    let (ok, _) = self.media.control_async(op_s, value).await;
                    if ok {
                        DeckResult::ok()
                    } else {
                        DeckResult::err("Media control failed")
                    }
                }
            }
            "ptt" => {
                if op_s == "begin" {
                    DeckResult::err("Microphone is unavailable")
                } else {
                    DeckResult::err("Push-to-talk lease expired")
                }
            }
            "duck" => {
                let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
                if op_s == "off" {
                    g.duck_percent = None;
                } else {
                    g.duck_percent = Some(value.unwrap_or(25).clamp(0, 100));
                }
                DeckResult::ok()
            }
            "sleep" => {
                if let Some(mins) = value.filter(|&v| v > 0) {
                    if id_s != "current" {
                        return DeckResult::err(
                            "This control is unavailable on the selected device",
                        );
                    }
                    let at = now_epoch_ms() + mins.clamp(1, 360) * 60_000;
                    self.rt
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .sleep_timers
                        .insert(id_s.to_string(), at);
                    self.tick_needed.notify_one();
                } else {
                    self.rt
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .sleep_timers
                        .remove(id_s);
                }
                DeckResult::ok()
            }
            "panic" => {
                let Some(snap) = self.audio.snapshot() else {
                    return DeckResult::err("Audio is unavailable");
                };
                if snap.can_control && !snap.muted {
                    let _ = self.audio.toggle_mute();
                }
                DeckResult::ok()
            }
            "mics-camera-off" => {
                let cam = self.obs.stop_virtual_cam().await;
                let cam_text = match cam {
                    "stopped" => "OBS virtual camera stopped",
                    "off" => "OBS virtual camera already off",
                    "not-connected" => "OBS not connected",
                    _ => "OBS virtual camera failed",
                };
                DeckResult {
                    ok: false,
                    error: Some(format!("No microphone could be muted · {cam_text}")),
                    lease: None,
                    mics: Some("unavailable".to_string()),
                    camera: Some(cam.to_string()),
                }
            }
            "mics-on" => {
                if self.audio.snapshot().is_none() {
                    DeckResult {
                        ok: false,
                        error: Some("Audio is unavailable".to_string()),
                        lease: None,
                        mics: Some("failed".to_string()),
                        camera: None,
                    }
                } else {
                    DeckResult {
                        ok: false,
                        error: Some("No microphone muted by PhoneBox to unmute".to_string()),
                        lease: None,
                        mics: Some("none".to_string()),
                        camera: None,
                    }
                }
            }
            "sound-stop" => {
                if id_s.is_empty() {
                    self.stop_all_radios(true);
                    self.stop_sound(None);
                } else {
                    self.stop_radio(id_s, true);
                }
                DeckResult::ok()
            }
            "profile" => self.run_profile(&live, id_s).await,
            "action" => self.run_action(&live, id_s, op_s, value).await,
            "power-arm" => {
                let allow_power = field_ci(&live, "controls")
                    .and_then(Value::as_object)
                    .and_then(|c| field_ci(c, "allowPower"))
                    .and_then(Value::as_bool)
                    == Some(true);
                if !allow_power {
                    return DeckResult::err("Power controls are turned off in desktop settings");
                }
                if !matches!(id_s, "sleep" | "restart" | "shutdown" | "hibernate") {
                    return DeckResult::err("Unknown power action");
                }
                let seed = format!("{}:{}:{}", id_s, std::process::id(), now_epoch_ms());
                let nonce = hex::encode(Sha256::digest(seed.as_bytes()))[..24].to_string();
                let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
                if g.power_nonces.len() >= POWER_ARM_MAX_PENDING {
                    g.power_nonces.clear();
                }
                g.power_nonces
                    .insert(nonce.clone(), (id_s.to_string(), now_epoch_ms()));
                self.tick_needed.notify_one();
                DeckResult::ok_lease(nonce)
            }
            "power" => {
                let Some(tok) = lease.filter(|s| !s.is_empty()) else {
                    return DeckResult::err("Arm the power action first");
                };
                let entry = self
                    .rt
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .power_nonces
                    .remove(tok);
                let Some((armed_id, at)) = entry else {
                    return DeckResult::err("Power confirmation expired");
                };
                let elapsed = now_epoch_ms() - at;
                if armed_id != id_s || !(POWER_ARM_MIN_MS..=POWER_ARM_MAX_MS).contains(&elapsed) {
                    return DeckResult::err("Power confirmation expired");
                }
                if id_s == "hibernate" {
                    DeckResult::err("Hibernation is disabled or not supported on this device")
                } else {
                    DeckResult::err("This control is unavailable on the selected device")
                }
            }
            "lock" | "monitor-off" => {
                let cmd = if kind == "lock" {
                    "builtin:lock"
                } else {
                    "builtin:monitor-off"
                };
                let sc = pb_mac::shortcuts::ShortcutDef::from_test_json(&json!({
                    "id": kind,
                    "label": kind,
                    "cmd": cmd,
                }));
                let Some(def) = sc else {
                    return DeckResult::err("This control is unavailable on the selected device");
                };
                match self
                    .shortcuts
                    .execute_test(&live, &def, &self.push, &self.audio)
                {
                    Ok(()) => DeckResult::ok(),
                    Err(e) => DeckResult::err(e),
                }
            }
            "equalizer" => {
                let shown = pb_ai::http_client::enabled_widgets(&live)
                    .into_iter()
                    .any(|w| w.wtype == "equalizer" && w.opt_bool("control") == Some(true));
                if op_s != "off" && !shown {
                    DeckResult::err(
                        "Allow the phone to control the equalizer in the Equalizer widget's settings first",
                    )
                } else {
                    DeckResult::err("This control is unavailable on the selected device")
                }
            }
            _ => DeckResult::err("Unknown control action"),
        }
    }

    async fn run_profile(&self, live: &Map<String, Value>, id: &str) -> DeckResult {
        let prof = field_ci(live, "controls")
            .and_then(Value::as_object)
            .and_then(|c| field_ci(c, "profiles"))
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter()
                    .find(|p| p.get("id").and_then(Value::as_str) == Some(id))
            })
            .cloned();
        let Some(pobj) = prof.and_then(|v| v.as_object().cloned()) else {
            return DeckResult::err("Unknown profile");
        };
        if let Some(levels) = field_ci(&pobj, "levels").and_then(Value::as_array) {
            for lv in levels {
                let k = lv.get("kind").and_then(Value::as_str).unwrap_or("");
                let lid = lv.get("id").and_then(Value::as_str).unwrap_or("");
                if k != "device" || lid != "default" {
                    return DeckResult::err("This control is unavailable on the selected device");
                }
                let vol = lv.get("volume").and_then(Value::as_i64);
                let mut_b = lv.get("muted").and_then(Value::as_bool);
                let r =
                    Box::pin(self.command("device", Some("default"), None, vol, mut_b, None)).await;
                if !r.ok {
                    return r;
                }
            }
        }
        if let Some(acts) = field_ci(&pobj, "actions").and_then(Value::as_array) {
            for a in acts {
                if let Some(aid) = a.as_str() {
                    let _ = Box::pin(self.run_action(live, aid, "", None)).await;
                }
            }
        }
        DeckResult::ok()
    }

    async fn run_action(
        &self,
        live: &Map<String, Value>,
        id: &str,
        op: &str,
        value: Option<i64>,
    ) -> DeckResult {
        if let Some(sc_id) = id.strip_prefix("shortcut:") {
            return match self
                .shortcuts
                .run(live, sc_id, &self.push, &self.audio, false, None)
            {
                Ok(()) => DeckResult::ok(),
                Err(e) => DeckResult::err(e),
            };
        }
        let actions = read_actions(live);
        let Some(act) = actions.into_iter().find(|a| a.id == id) else {
            return DeckResult::err("Unknown control action");
        };
        if !act.enabled
            && !(op == "stop" && matches!(act.kind.as_str(), "task" | "server" | "sound" | "radio"))
        {
            return DeckResult::err("Control is disabled");
        }

        match act.kind.as_str() {
            "task" | "server" => self.run_task_action(live, &act, op),
            "shortcut" | "macro" | "snippet" | "meeting" | "discord" | "project" | "app"
            | "focus" => {
                match self
                    .shortcuts
                    .run(live, &act.target, &self.push, &self.audio, false, None)
                {
                    Ok(()) => DeckResult::ok(),
                    Err(e) => DeckResult::err(e),
                }
            }
            "keys" => {
                let target = act.target.clone();
                match tokio::task::spawn_blocking(move || pb_mac::input::send_keys(&target)).await {
                    Ok(Ok(())) => DeckResult::ok(),
                    Ok(Err(e)) => DeckResult::err(e),
                    Err(_) => DeckResult::err("Could not send keys"),
                }
            }
            "text" => {
                let target = act.target.clone();
                match tokio::task::spawn_blocking(move || pb_mac::input::type_text(&target)).await {
                    Ok(Ok(())) => DeckResult::ok(),
                    Ok(Err(e)) => DeckResult::err(e),
                    Err(_) => DeckResult::err("Could not type text"),
                }
            }
            "sound" => {
                if op == "stop" {
                    self.stop_sound(Some(&act.id));
                    DeckResult::ok()
                } else {
                    let vol = value.unwrap_or(act.value).clamp(0, 100);
                    if self.start_audio_process(&act.id, &act.target, vol, false) {
                        DeckResult::ok()
                    } else {
                        DeckResult::err("Sound player is unavailable")
                    }
                }
            }
            "radio" => {
                let _focus = self.media_focus.lock().await;
                let playing_now = {
                    let g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
                    g.sounds.contains_key(&act.id)
                };
                if op == "stop" || (op == "toggle" && playing_now) {
                    self.stop_radio(&act.id, true);
                    DeckResult::ok()
                } else if self.start_radio_and_pause_media_core(&act).await {
                    DeckResult::ok()
                } else {
                    DeckResult::err("Radio stream is unavailable")
                }
            }
            "osc" => {
                let Some(dev) = act.device.as_deref() else {
                    return DeckResult::err("Configure the OSC host and port");
                };
                let val = value.unwrap_or(act.value) as f32;
                match send_osc_udp(dev, &act.target, val) {
                    Ok(()) => DeckResult::ok(),
                    Err(e) => DeckResult::err(e),
                }
            }
            "workflow" => {
                let Some(gh) = find_gh_cli() else {
                    return DeckResult::err("Install GitHub CLI");
                };
                static REPO_RE: OnceLock<Regex> = OnceLock::new();
                let repo_ok = REPO_RE
                    .get_or_init(|| Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").unwrap())
                    .is_match(&act.target);
                let Some(wf) = act
                    .argument
                    .as_deref()
                    .filter(|w| !w.contains("..") && !w.starts_with('-'))
                else {
                    return DeckResult::err("Invalid workflow target");
                };
                if !repo_ok {
                    return DeckResult::err("Invalid workflow repository");
                }
                let mut cmd = tokio::process::Command::new(gh);
                cmd.args(["workflow", "run", wf, "--repo", &act.target]);
                if let Some(ref br) = act.device
                    && !br.starts_with('-')
                {
                    cmd.args(["--ref", br]);
                }
                cmd.stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped());
                match tokio::time::timeout(Duration::from_secs(20), cmd.output()).await {
                    Ok(Ok(o)) if o.status.success() => DeckResult::ok(),
                    _ => DeckResult::err("Workflow trigger failed"),
                }
            }
            "playlist" => self.spotify_act("playlist", Some(&act.id), None).await,
            "plex-playlist" => self.plex_act("playlist", Some(&act.id)).await,
            "audio-route" => {
                DeckResult::err("Application routing is not available on this computer")
            }
            "mixer" | "mixer-mute" => DeckResult::err(
                "Configure the installed Voicemeeter Remote DLL and start its audio engine",
            ),
            "midi" => DeckResult::err("Control failed; check the computer's integration settings"),
            _ => DeckResult::err("This control is unavailable on the selected device"),
        }
    }

    fn run_task_action(
        &self,
        live: &Map<String, Value>,
        act: &DeckActionCfg,
        op: &str,
    ) -> DeckResult {
        if op == "stop" {
            let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = g.tasks.get_mut(&act.id) {
                if let Some(tx) = t.cancel_tx.take() {
                    let _ = tx.send(true);
                }
                t.status = "Stopped".to_string();
            }
            return DeckResult::ok();
        }
        let sc = pb_mac::shortcuts::load_shortcuts(live)
            .into_iter()
            .find(|s| s.id == act.target);
        let Some(sc) = sc else {
            return DeckResult::err("Shortcut is missing");
        };
        if sc.cmd.starts_with("builtin:") {
            return DeckResult::err("Tasks must run a program shortcut");
        }
        let Some(prog) = pb_mac::shortcuts::resolve_program(&sc.cmd, sc.cwd.as_deref()) else {
            return DeckResult::err("Program not found");
        };
        let mut cmd = tokio::process::Command::new(prog);
        if let Some(ref raw_args) = sc.args {
            for (tok, _) in pb_mac::shortcuts::split_args(raw_args) {
                cmd.arg(tok);
            }
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(ref cwd) = sc.cwd {
            cmd.current_dir(pb_mac::shortcuts::expand_home(cwd));
        }
        let Ok(mut child) = cmd.spawn() else {
            let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
            g.tasks.insert(
                act.id.clone(),
                TaskState {
                    generation: 0,
                    status: "Failed to start".to_string(),
                    output: String::new(),
                    cancel_tx: None,
                },
            );
            return DeckResult::err("Failed to start task");
        };

        let (tx, mut rx) = watch::channel(false);
        let my_gen = {
            let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
            let my_gen = g.next_gen;
            g.next_gen = g.next_gen.wrapping_add(1);
            if let Some(old) = g.tasks.get_mut(&act.id)
                && let Some(otx) = old.cancel_tx.take()
            {
                let _ = otx.send(true);
            }
            g.tasks.insert(
                act.id.clone(),
                TaskState {
                    generation: my_gen,
                    status: "Running".to_string(),
                    output: String::new(),
                    cancel_tx: Some(tx),
                },
            );
            my_gen
        };

        let rt_arc = Arc::clone(&self.rt);
        let tid = act.id.clone();
        let timeout_sec = if act.kind == "server" {
            SERVER_TIMEOUT_SEC
        } else {
            TASK_TIMEOUT_SEC
        };
        let append_out = |rt: &Arc<Mutex<DeckRuntime>>, id: &str, expect_gen: u64, chunk: &[u8]| {
            let s = String::from_utf8_lossy(chunk);
            let mut g = rt.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = g.tasks.get_mut(id)
                && t.generation == expect_gen
            {
                t.output.push_str(&s);
                if t.output.len() > TASK_OUTPUT_MAX_CHARS {
                    let drop_n = t.output.len() - TASK_OUTPUT_MAX_CHARS;
                    let mut idx = drop_n;
                    while idx < t.output.len() && !t.output.is_char_boundary(idx) {
                        idx += 1;
                    }
                    t.output.drain(..idx);
                }
            }
        };

        if let Some(mut so) = child.stdout.take() {
            let r = Arc::clone(&rt_arc);
            let idc = tid.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                while let Ok(n) = so.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    append_out(&r, &idc, my_gen, &buf[..n]);
                }
            });
        }
        if let Some(mut se) = child.stderr.take() {
            let r = Arc::clone(&rt_arc);
            let idc = tid.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                while let Ok(n) = se.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    append_out(&r, &idc, my_gen, &buf[..n]);
                }
            });
        }

        tokio::spawn(async move {
            let final_status = tokio::select! {
                w = child.wait() => {
                    match w {
                        Ok(st) if st.success() => "Completed".to_string(),
                        Ok(st) => format!("Failed ({})", st.code().unwrap_or(-1)),
                        Err(_) => "Failed (-1)".to_string(),
                    }
                }
                _ = rx.changed() => {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    "Stopped".to_string()
                }
                _ = tokio::time::sleep(Duration::from_secs(timeout_sec)) => {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    "Timed out".to_string()
                }
            };
            let mut g = rt_arc.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = g.tasks.get_mut(&tid)
                && t.generation == my_gen
            {
                t.status = final_status;
                t.cancel_tx = None;
            }
        });
        DeckResult::ok()
    }

    // --- Radio Logo (`GET /api/controls/radio-logo?id=`) ---

    pub async fn radio_logo(&self, id: Option<&str>) -> Option<RadioLogoBytes> {
        let aid = id
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 128)?;
        let (live, _) = self.cfg.get_cached();
        let allow_online = field_ci(&live, "controls")
            .and_then(Value::as_object)
            .and_then(|c| field_ci(c, "allowOnlineRadioLogos"))
            .and_then(Value::as_bool)
            == Some(true);
        let act = read_actions(&live)
            .into_iter()
            .find(|a| a.id == aid && a.kind == "radio")?;
        let key = radio_logo_cache_key(&act, allow_online);

        // 1) Memory cache
        {
            let g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((at, hit)) = g.logo_mem.get(&key) {
                let ttl = if hit.is_fallback {
                    RADIO_LOGO_SVG_TTL
                } else {
                    RADIO_LOGO_DISK_TTL
                };
                if at.elapsed() < ttl {
                    return Some(hit.clone());
                }
            }
        }

        // 2) Disk cache
        let bin_path = self.logos_dir.join(format!("{key}.bin"));
        if let Ok(meta) = fs::metadata(&bin_path)
            && meta
                .modified()
                .ok()
                .and_then(|m| m.elapsed().ok())
                .is_some_and(|e| e < RADIO_LOGO_DISK_TTL)
            && let Ok(bytes) = fs::read(&bin_path)
            && let Some(mime) = sniff_raster_mime(&bytes)
        {
            let hit = RadioLogoBytes {
                data: bytes,
                content_type: mime,
                is_fallback: false,
            };
            self.put_logo_mem(key, hit.clone());
            return Some(hit);
        }

        // 3) Fetch custom icon URL or optional RadioBrowser / TuneIn lookup
        let icon_url = act.icon.clone();
        let label = act.label.clone();
        let resolved = tokio::time::timeout(
            Duration::from_secs(8),
            tokio::task::spawn_blocking(move || {
                if let Some(ref iu) = icon_url
                    && (iu.starts_with("http://") || iu.starts_with("https://"))
                    && let Some(img) = fetch_public_image_sync(iu, Duration::from_secs(4))
                {
                    return img;
                }
                if allow_online {
                    let q = percent_encode_query(&label);
                    let rb_url = format!(
                        "https://de1.api.radio-browser.info/json/stations/search?name={q}&order=clickcount&reverse=true&limit=6&hidebroken=true"
                    );
                    if let Ok(Value::Array(arr)) =
                        fetch_public_json_sync(&rb_url, Duration::from_secs(3), 512 * 1024)
                    {
                        for st in arr {
                            if let Some(fav) = st.get("favicon").and_then(Value::as_str)
                                && (fav.starts_with("http://") || fav.starts_with("https://"))
                                && let Some(img) =
                                    fetch_public_image_sync(fav, Duration::from_secs(3))
                            {
                                return img;
                            }
                        }
                    }
                    let ti_url = format!(
                        "https://opml.radiotime.com/Search.ashx?query={q}&types=station&render=json"
                    );
                    if let Ok(doc) =
                        fetch_public_json_sync(&ti_url, Duration::from_secs(2), 512 * 1024)
                        && let Some(arr) = doc.get("body").and_then(Value::as_array)
                    {
                        for st in arr {
                            if let Some(im) = st.get("image").and_then(Value::as_str)
                                && (im.starts_with("http://") || im.starts_with("https://"))
                                && let Some(img) =
                                    fetch_public_image_sync(im, Duration::from_secs(3))
                            {
                                return img;
                            }
                        }
                    }
                }
                monogram_svg(&label)
            }),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_else(|| monogram_svg(&act.label));

        if !resolved.is_fallback {
            let _ = fs::create_dir_all(&self.logos_dir);
            if let Ok(rd) = fs::read_dir(&self.logos_dir) {
                let count = rd.count();
                if count >= RADIO_LOGO_DISK_LIMIT * 2 {
                    let _ = fs::remove_dir_all(&self.logos_dir);
                    let _ = fs::create_dir_all(&self.logos_dir);
                }
            }
            let _ = fs::write(&bin_path, &resolved.data);
            let _ = fs::write(
                self.logos_dir.join(format!("{key}.mime")),
                resolved.content_type.as_bytes(),
            );
        }
        self.put_logo_mem(key, resolved.clone());
        Some(resolved)
    }

    fn put_logo_mem(&self, key: String, item: RadioLogoBytes) {
        let mut g = self.rt.lock().unwrap_or_else(|e| e.into_inner());
        if g.logo_mem.len() >= RADIO_LOGO_MEM_LIMIT {
            g.logo_mem.clear();
        }
        g.logo_mem.insert(key, (Instant::now(), item));
    }

    // --- Radio Directory (`GET /api/controls/radio-directory/*`) ---

    pub async fn radio_directory_countries() -> Result<Value, String> {
        tokio::task::spawn_blocking(|| {
            for host in RADIO_MIRRORS {
                let url = format!("https://{host}/json/countries?order=stationcount&reverse=true");
                if let Ok(Value::Array(arr)) =
                    fetch_public_json_sync(&url, Duration::from_secs(5), 4 * 1024 * 1024)
                {
                    let mut out = Vec::new();
                    for item in arr {
                        let code = item
                            .get("iso_3166_1")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .unwrap_or("");
                        let name = item
                            .get("name")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .unwrap_or("");
                        let cnt = item
                            .get("stationcount")
                            .and_then(Value::as_i64)
                            .unwrap_or(0);
                        if !code.is_empty() && !name.is_empty() && cnt > 0 {
                            out.push(json!({
                                "code": code,
                                "name": name,
                                "stationCount": cnt,
                            }));
                        }
                    }
                    return Ok(json!({ "countries": out }));
                }
            }
            Err("Could not reach the radio station directory".to_string())
        })
        .await
        .unwrap_or_else(|_| Err("Radio directory lookup failed".to_string()))
    }

    pub async fn radio_directory_stations(
        country: Option<&str>,
        limit: i64,
    ) -> Result<Value, String> {
        let cc = country
            .map(str::trim)
            .filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_alphabetic()))
            .map(|s| s.to_ascii_uppercase())
            .ok_or_else(|| "Choose a valid 2-letter country code".to_string())?;
        let lim = limit.clamp(1, 100);
        tokio::task::spawn_blocking(move || {
            for host in RADIO_MIRRORS {
                let url = format!(
                    "https://{host}/json/stations/bycountrycodeexact/{cc}?order=clickcount&reverse=true&hidebroken=true&limit={lim}"
                );
                if let Ok(Value::Array(arr)) =
                    fetch_public_json_sync(&url, Duration::from_secs(5), 4 * 1024 * 1024)
                {
                    let mut out = Vec::new();
                    let mut used = HashSet::new();
                    for item in arr {
                        let label = clean_text_max(item.get("name").and_then(Value::as_str), 80)
                            .unwrap_or_default();
                        let stream = item
                            .get("url_resolved")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .or_else(|| item.get("url").and_then(Value::as_str))
                            .map(str::trim)
                            .unwrap_or("");
                        if label.is_empty()
                            || !(stream.starts_with("http://") || stream.starts_with("https://"))
                        {
                            continue;
                        }
                        let slug: String = label
                            .chars()
                            .map(|c| {
                                if c.is_ascii_alphanumeric() {
                                    c.to_ascii_lowercase()
                                } else {
                                    '-'
                                }
                            })
                            .collect::<String>()
                            .split('-')
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join("-");
                        let mut id = format!("radio-{}-{}", cc.to_ascii_lowercase(), if slug.is_empty() { "station" } else { &slug });
                        if !used.insert(id.clone()) {
                            let mut n = 2;
                            loop {
                                let cand = format!("{id}-{n}");
                                if used.insert(cand.clone()) {
                                    id = cand;
                                    break;
                                }
                                n += 1;
                            }
                        }
                        let logo = item
                            .get("favicon")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
                            .map(str::to_string);
                        let clicks = item.get("clickcount").and_then(Value::as_i64).unwrap_or(0);
                        let votes = item.get("votes").and_then(Value::as_i64).unwrap_or(0);
                        out.push(json!({
                            "id": id,
                            "label": label,
                            "streamUrl": stream,
                            "logoUrl": logo,
                            "clickCount": clicks,
                            "votes": votes,
                        }));
                    }
                    return Ok(json!({ "stations": out }));
                }
            }
            Err("Could not reach the radio station directory".to_string())
        })
        .await
        .unwrap_or_else(|_| Err("Radio directory lookup failed".to_string()))
    }

    pub async fn radio_directory_check(stations: Vec<(String, String)>) -> Value {
        let sem = Arc::new(Semaphore::new(6));
        let mut handles = Vec::new();
        for (id, url) in stations.into_iter().take(100) {
            let permit = Arc::clone(&sem);
            handles.push(tokio::spawn(async move {
                let _p = permit.acquire_owned().await;
                let (ok, status) = tokio::task::spawn_blocking(move || check_stream_sync(&url))
                    .await
                    .unwrap_or((false, "Connection failed".to_string()));
                json!({ "id": id, "ok": ok, "status": status })
            }));
        }
        let mut results = Vec::with_capacity(handles.len());
        for h in handles {
            if let Ok(v) = h.await {
                results.push(v);
            }
        }
        json!({ "results": results })
    }
}

fn check_stream_sync(raw_url: &str) -> (bool, String) {
    let Ok(u) = Url::parse(raw_url.trim()) else {
        return (false, "Invalid URL".to_string());
    };
    if u.scheme() != "http" && u.scheme() != "https" {
        return (false, "Invalid URL".to_string());
    }
    let Some(host) = u.host_str().map(str::to_string) else {
        return (false, "Invalid URL".to_string());
    };
    let port = u
        .port_or_known_default()
        .unwrap_or(if u.scheme() == "https" { 443 } else { 80 });
    let ips = match resolve_filtered(&host, port, is_public_address) {
        Ok(i) => i,
        Err(FetchError::BlockedIp) => return (false, "local address, not checked".to_string()),
        Err(FetchError::Dns(_)) => return (false, "Host not found".to_string()),
        Err(_) => return (false, "Connection failed".to_string()),
    };
    let hdrs = [("Icy-MetaData", "0")];
    let mut opts = CurlOptions::get(u.as_str());
    opts.headers = &hdrs;
    opts.user_agent = PHONEBOX_UA;
    opts.timeout = Duration::from_secs(5);
    opts.connect_timeout = Duration::from_secs(5);
    opts.max_body_bytes = 2048;
    opts.allow_redirects = None;
    opts.no_proxy = true;
    opts.resolve_ip = Some((host, port, ips[0]));
    match curl_fetch(&opts) {
        Ok(resp) => {
            if (200..300).contains(&resp.status) {
                let ct = resp.content_type().unwrap_or("").to_ascii_lowercase();
                if ct.contains("text/html") {
                    (false, "HTML page (not a stream)".to_string())
                } else {
                    (true, "Live".to_string())
                }
            } else if (300..400).contains(&resp.status) {
                (false, "Invalid redirect".to_string())
            } else {
                (false, format!("HTTP {}", resp.status))
            }
        }
        Err(FetchError::TooLarge) => (true, "Live".to_string()),
        Err(FetchError::Timeout) => (false, "Timed out".to_string()),
        Err(FetchError::Refused(_)) => (false, "Connection refused".to_string()),
        Err(FetchError::Dns(_)) => (false, "Host not found".to_string()),
        Err(_) => (false, "Connection failed".to_string()),
    }
}

// ---------------------------------------------------------------------------
// AppConsole (macOS runtime parity + cross-platform PUT /api/settings validation)
// ---------------------------------------------------------------------------

pub fn console_state(
    cfg: &Map<String, Value>,
    device_id: Option<&str>,
    widget: Option<&str>,
) -> (u16, Value) {
    let Some(opts) =
        pb_config::widget_edits::find_panel_widget_options(cfg, device_id, widget, "app-console")
    else {
        return (
            404,
            json!({ "error": "this app console widget isn't on an enabled page of this phone" }),
        );
    };
    let control = opts.get("control").and_then(Value::as_bool) == Some(true);
    (
        200,
        json!({
            "supported": false,
            "control": control,
            "profile": Value::Null,
        }),
    )
}

pub fn console_act(
    cfg: &Map<String, Value>,
    device_id: Option<&str>,
    widget: Option<&str>,
) -> (u16, Value) {
    let control =
        pb_config::widget_edits::find_panel_widget_options(cfg, device_id, widget, "app-console")
            .and_then(|o| o.get("control").and_then(Value::as_bool))
            == Some(true);
    if !control {
        return (
            403,
            json!({
                "error": "sending keys is off: turn on \"Send keys to the computer\" in the app console widget's settings"
            }),
        );
    }
    (409, json!({ "error": "the app console needs Windows" }))
}

/// Exact port of `AppConsole.Validate` for `PUT /api/settings`.
pub fn validate_console_settings(proposed: &Map<String, Value>) -> Option<String> {
    let profiles = field_ci(proposed, "console")
        .and_then(Value::as_object)
        .and_then(|c| field_ci(c, "profiles"))
        .and_then(Value::as_array)?;
    let valid_profiles: Vec<&Map<String, Value>> =
        profiles.iter().filter_map(Value::as_object).collect();
    if valid_profiles.len() > 30 {
        return Some("The app console has more than 30 apps".to_string());
    }
    for p in valid_profiles {
        let label_raw = field_ci(p, "label")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let label: String = if label_raw.is_empty() {
            "(no name)".to_string()
        } else {
            label_raw.chars().take(40).collect()
        };
        let apps_raw = field_ci(p, "apps")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let app_names: Vec<&str> = apps_raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if app_names.is_empty() {
            return Some(format!("App console profile '{label}' has no app"));
        }
        if apps_raw.chars().count() > 300 {
            return Some(format!(
                "App console profile '{label}': the app list is longer than 300 characters"
            ));
        }

        let keys: Vec<&Map<String, Value>> = field_ci(p, "keys")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_object)
                    .filter(|ko| {
                        field_ci(ko, "keys")
                            .and_then(Value::as_str)
                            .is_some_and(|s| !s.trim().is_empty())
                    })
                    .collect()
            })
            .unwrap_or_default();
        if keys.len() > 12 {
            return Some(format!(
                "App console profile '{label}' has more than 12 keys"
            ));
        }

        let check_spec = |what: &str, spec: &str| -> Option<String> {
            let trimmed = spec.trim();
            if trimmed.is_empty() {
                return None;
            }
            if trimmed.chars().count() > 200 {
                return Some(format!(
                    "App console profile '{label}', {what}: longer than 200 characters"
                ));
            }
            match pb_mac::input::parse_key_spec(trimmed) {
                Ok(combos) if combos.len() > 20 => Some(format!(
                    "App console profile '{label}', {what}: more than 20 key presses"
                )),
                Ok(_) => None,
                Err(err) => Some(format!("App console profile '{label}', {what}: {err}")),
            }
        };

        for (i, ko) in keys.iter().enumerate() {
            if let Some(spec) = field_ci(ko, "keys").and_then(Value::as_str) {
                let what = format!("key {}", i + 1);
                if let Some(e) = check_spec(&what, spec) {
                    return Some(e);
                }
            }
        }
        for (field, what) in [
            ("dialLeft", "dial left"),
            ("dialRight", "dial right"),
            ("dialPress", "dial press"),
        ] {
            if let Some(spec) = field_ci(p, field).and_then(Value::as_str)
                && let Some(e) = check_spec(what, spec)
            {
                return Some(e);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_osc_packets_and_validates_console_profiles() {
        let pkt = encode_osc_float("/master/vol", 0.5).unwrap();
        assert_eq!(&pkt[..12], b"/master/vol\0");
        assert_eq!(&pkt[12..16], b",f\0\0");
        assert_eq!(f32::from_be_bytes(pkt[16..20].try_into().unwrap()), 0.5);
        assert!(encode_osc_float("no-leading-slash", 1.0).is_err());

        let bad_cfg: Map<String, Value> = serde_json::from_value(json!({
            "console": {
                "profiles": [{ "label": "Photoshop", "apps": "" }]
            }
        }))
        .unwrap();
        assert!(
            validate_console_settings(&bad_cfg)
                .unwrap()
                .contains("has no app")
        );

        let good_cfg: Map<String, Value> = serde_json::from_value(json!({
            "console": {
                "profiles": [{
                    "label": "Photoshop",
                    "apps": "photoshop",
                    "keys": [{ "label": "Undo", "keys": "ctrl+z" }],
                    "dialLeft": "ctrl+minus"
                }]
            }
        }))
        .unwrap();
        assert_eq!(validate_console_settings(&good_cfg), None);

        let svg = monogram_svg("Jazz FM");
        assert_eq!(svg.content_type, "image/svg+xml");
        assert!(String::from_utf8_lossy(&svg.data).contains(">JF<"));
    }
}
