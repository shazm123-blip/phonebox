//! Synced & plain lyrics lookup via LRCLIB (`agent/PhoneBox.Agent/LyricsService.cs`).
//!
//! - Strictly opt-in per widget (`type == "lyrics" && options.lookup == true` on an enabled page
//!   shown by the asking phone, including Smart Stack cards `pageId/stackId:cardId`).
//! - In-memory cache only (6 h on `ok`, 30 m on `notfound`, max 100 songs), in-flight dedup,
//!   and exponential failure backoff (`1 m .. 30 m` or `Retry-After`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pb_ai::http_client::{HttpError, HttpResponse, http_get};
use pb_config::widget_edits::find_panel_widget_options;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::broadcast;

use crate::media::MediaSnapshot;

pub const LRCLIB_HOST: &str = "https://lrclib.net";
const CACHE_SIZE: usize = 100;
const OK_TTL: Duration = Duration::from_secs(6 * 3600);
const MISS_TTL: Duration = Duration::from_secs(30 * 60);
const FIRST_BACKOFF: Duration = Duration::from_secs(60);
const MAX_BACKOFF: Duration = Duration::from_secs(30 * 60);
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const LRCLIB_UA: &str = concat!(
    "PhoneBox/",
    "0.11.0",
    " (+https://github.com/ersinkoc/phonebox)"
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsResult {
    pub status: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub synced: Option<String>,
    pub plain: Option<String>,
    pub instrumental: bool,
}

impl LyricsResult {
    pub fn simple(status: &str) -> Self {
        Self {
            status: status.to_string(),
            title: None,
            artist: None,
            synced: None,
            plain: None,
            instrumental: false,
        }
    }

    fn with_meta(mut self, title: &str, artist: &str) -> Self {
        self.title = Some(title.to_string());
        self.artist = Some(artist.to_string());
        self
    }
}

/// Splits `"Artist — Album"` (em dash surrounded by spaces) into `(artist, album)`.
pub fn split_artist_album(artist: &str) -> Option<(String, String)> {
    let at = artist.find(" \u{2014} ")?;
    if at == 0 {
        return None;
    }
    let left = artist[..at].trim();
    let right = artist[at + " \u{2014} ".len()..].trim();
    if left.is_empty() || right.is_empty() {
        None
    } else {
        Some((left.to_string(), right.to_string()))
    }
}

/// Cleans player title & artist noise (`LyricsService.CleanQuery`).
pub fn clean_query(title: &str, artist: Option<&str>) -> (String, String) {
    let mut t = strip_media_extras(title).trim().to_string();
    let mut a = artist.unwrap_or("").trim().to_string();
    if a.len() >= 8 && a[a.len() - 8..].eq_ignore_ascii_case(" - Topic") {
        a = a[..a.len() - 8].trim().to_string();
    }
    if a.len() > 4 && a.ends_with("VEVO") {
        a = a[..a.len() - 4].trim().to_string();
    }
    if let Some(dash) = t.find(" - ")
        && dash > 0
    {
        let left = t[..dash].trim();
        let right = t[dash + 3..].trim();
        if !right.is_empty() {
            let left_lc = left.to_ascii_lowercase();
            let a_lc = a.to_ascii_lowercase();
            let no_spaces_eq = remove_ws(&left_lc) == remove_ws(&a_lc);
            if a.is_empty() || left_lc.contains(&a_lc) || a_lc.contains(&left_lc) || no_spaces_eq {
                a = left.to_string();
                t = right.to_string();
            }
        }
    }
    (collapse_ws(&t), collapse_ws(&a))
}

fn remove_ws(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

const EXTRA_KEYWORDS: &[&str] = &[
    "official",
    "lyric",
    "lyrics",
    "audio",
    "video",
    "hd",
    "hq",
    "4k",
    "visualizer",
    "visualiser",
    "music video",
    "clip officiel",
    "videoclip",
    "mv",
];

/// Strips bracketed video tags like `(Official Video)` or `[Lyrics]`.
fn strip_media_extras(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        let open = chars[i];
        if open == '(' || open == '[' {
            let close = if open == '(' { ')' } else { ']' };
            if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == close) {
                let inner: String = chars[i + 1..i + 1 + rel_end].iter().collect();
                let inner_lc = inner.trim_start().to_ascii_lowercase();
                if EXTRA_KEYWORDS.iter().any(|k| inner_lc.starts_with(k)) {
                    while out.ends_with(char::is_whitespace) {
                        out.pop();
                    }
                    i = i + 1 + rel_end + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Strips one trailing bracketed group `(...)`, `[...]`, `（...）`, `【...】`.
fn strip_one_trailing_group(s: &str) -> &str {
    let t = s.trim();
    for (open, close) in [('(', ')'), ('[', ']'), ('（', '）'), ('【', '】')] {
        if let Some(before_close) = t.strip_suffix(close)
            && let Some(open_idx) = before_close.rfind(open)
        {
            let inner = &before_close[open_idx + open.len_utf8()..];
            if !inner.contains(open) && !inner.contains(close) {
                return before_close[..open_idx].trim_end();
            }
        }
    }
    t
}

pub fn without_trailing_groups(title: &str) -> String {
    let mut t = title.trim().to_string();
    loop {
        let shorter = strip_one_trailing_group(&t).trim();
        if shorter == t || shorter.is_empty() {
            return t;
        }
        t = shorter.to_string();
    }
}

pub fn first_artist(artist: &str) -> String {
    let mut a = artist.trim();
    if let Some(cut) = a.find(['/', '、', '&', ';', '；', ','])
        && cut > 0
    {
        a = a[..cut].trim();
    }
    strip_one_trailing_group(a).trim().to_string()
}

/// Builds deduplicated search query cascade (`LyricsService.Queries`).
pub fn queries(title: &str, artist: &str) -> Vec<(String, String)> {
    let first = first_artist(artist);
    let bare = without_trailing_groups(title);
    if bare == title && first == artist {
        return vec![(title.to_string(), artist.to_string())];
    }
    let mut cands = Vec::new();
    let mut push_uniq = |t: String, a: String| {
        if !cands.iter().any(|(et, ea)| et == &t && ea == &a) {
            cands.push((t, a));
        }
    };
    push_uniq(title.to_string(), artist.to_string());
    if first != artist {
        push_uniq(title.to_string(), first.clone());
    }
    if bare != title {
        push_uniq(bare.clone(), artist.to_string());
        if first != artist {
            push_uniq(bare.clone(), first);
        }
    }
    push_uniq(bare, String::new());
    cands
}

pub fn from_entry(e: &Value) -> Option<LyricsResult> {
    let obj = e.as_object()?;
    let str_nonempty = |k: &str| {
        obj.get(k)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let instrumental = obj.get("instrumental").and_then(Value::as_bool) == Some(true);
    let synced = str_nonempty("syncedLyrics");
    let plain = str_nonempty("plainLyrics");
    if !instrumental && synced.is_none() && plain.is_none() {
        return None;
    }
    Some(LyricsResult {
        status: "ok".to_string(),
        title: None,
        artist: None,
        synced,
        plain,
        instrumental,
    })
}

pub fn best_result(
    results: &Value,
    seconds: i32,
    title: &str,
    artist: &str,
) -> Option<LyricsResult> {
    let arr = results.as_array()?;
    fn field<'a>(e: &'a Value, k: &str) -> &'a str {
        e.get(k).and_then(Value::as_str).unwrap_or("").trim()
    }
    let mut scored: Vec<(i32, bool, f64, LyricsResult)> = Vec::new();
    for e in arr {
        let Some(res) = from_entry(e) else {
            continue;
        };
        let off = e
            .get("duration")
            .and_then(Value::as_f64)
            .filter(|d| d.is_finite())
            .map(|d| (d - seconds as f64).abs())
            .unwrap_or(999.0);
        if seconds > 0 && off > 5.0 {
            continue;
        }
        let same =
            i32::from(!title.is_empty() && field(e, "trackName").eq_ignore_ascii_case(title)) * 2
                + i32::from(
                    !artist.is_empty() && field(e, "artistName").eq_ignore_ascii_case(artist),
                );
        let has_synced = res.synced.is_some();
        let rank_off = if seconds > 0 { off } else { 0.0 };
        scored.push((same, has_synced, rank_off, res));
    }
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
    });
    scored.into_iter().next().map(|(_, _, _, r)| r)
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

fn key_of(title: &str, artist: &str, album: &str, seconds: i32, combined: Option<&str>) -> String {
    format!(
        "{}\n{}\n{}\n{}\n{}",
        artist,
        title,
        album,
        seconds,
        combined.unwrap_or("")
    )
    .to_lowercase()
}

struct CachedLyrics {
    result: LyricsResult,
    until: Instant,
}

#[derive(Default)]
struct LyricsGate {
    cache: HashMap<String, CachedLyrics>,
    pending: HashMap<String, broadcast::Sender<LyricsResult>>,
    failures: u32,
    quiet_until: Option<Instant>,
}

impl LyricsGate {
    fn prune(&mut self, now: Instant) {
        self.cache.retain(|_, v| v.until > now);
    }

    fn paused_for(&self, now: Instant) -> Option<Duration> {
        self.quiet_until
            .and_then(|u| u.checked_duration_since(now))
            .filter(|d| !d.is_zero())
    }

    fn remember(&mut self, key: String, result: LyricsResult, keep: Duration) {
        let now = Instant::now();
        self.prune(now);
        if self.cache.len() >= CACHE_SIZE && !self.cache.contains_key(&key) {
            let remove_n = self.cache.len() - CACHE_SIZE + 1;
            let mut order: Vec<(String, Instant)> = self
                .cache
                .iter()
                .map(|(k, v)| (k.clone(), v.until))
                .collect();
            order.sort_by_key(|(_, u)| *u);
            for (k, _) in order.into_iter().take(remove_n) {
                self.cache.remove(&k);
            }
        }
        self.cache.insert(
            key,
            CachedLyrics {
                result,
                until: now + keep,
            },
        );
    }
}

pub struct LyricsService {
    config: Arc<pb_config::ConfigStore>,
    gate: Mutex<LyricsGate>,
}

impl LyricsService {
    pub fn new(config: Arc<pb_config::ConfigStore>) -> Arc<Self> {
        Arc::new(Self {
            config,
            gate: Mutex::new(LyricsGate::default()),
        })
    }

    pub fn wanted(&self, device_id: Option<&str>, widget: Option<&str>) -> bool {
        let (cfg, _) = self.config.get_cached();
        find_panel_widget_options(&cfg, device_id, widget, "lyrics")
            .and_then(|opts| opts.get("lookup").and_then(Value::as_bool))
            == Some(true)
    }

    fn any_widget_wants_lyrics(&self) -> bool {
        let (cfg, _) = self.config.get_cached();
        pb_ai::http_client::enabled_widgets(&cfg)
            .iter()
            .any(|w| w.wtype == "lyrics" && w.opt_bool("lookup") == Some(true))
    }

    pub async fn lookup_for(
        self: &Arc<Self>,
        media: Option<&MediaSnapshot>,
        device_id: Option<&str>,
        widget: Option<&str>,
    ) -> LyricsResult {
        if !self.wanted(device_id, widget) {
            return LyricsResult::simple("off");
        }
        let Some(media) = media.filter(|m| !m.title.trim().is_empty()) else {
            return LyricsResult::simple("idle");
        };
        let mut album = media.album.trim().to_string();
        let mut raw_artist = media.artist.as_str();
        let mut combined: Option<String> = None;
        let split_holder: Option<(String, String)>;
        if album.is_empty()
            && let Some((a, alb)) = split_artist_album(raw_artist.trim())
        {
            combined = Some(raw_artist.trim().to_string());
            split_holder = Some((a, alb));
            let (a_ref, alb_ref) = split_holder.as_ref().unwrap();
            raw_artist = a_ref.as_str();
            album = alb_ref.clone();
        }
        let (title, artist) = clean_query(&media.title, Some(raw_artist));
        if title.is_empty() {
            return LyricsResult::simple("idle");
        }
        let seconds = if media.dur_ms > 0 {
            (media.dur_ms as f64 / 1000.0).round() as i32
        } else {
            0
        };
        let key = key_of(&title, &artist, &album, seconds, combined.as_deref());

        let rx_opt = {
            let mut g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            g.prune(now);
            if let Some(hit) = g.cache.get(&key)
                && hit.until > now
            {
                return hit.result.clone().with_meta(&title, &artist);
            }
            if let Some(tx) = g.pending.get(&key) {
                Some(tx.subscribe())
            } else {
                let (tx, rx) = broadcast::channel(1);
                g.pending.insert(key.clone(), tx.clone());
                let me = Arc::clone(self);
                let k_bg = key.clone();
                let t_bg = title.clone();
                let a_bg = artist.clone();
                let alb_bg = album.clone();
                let comb_bg = combined.clone();
                tokio::task::spawn_blocking(move || {
                    let res = me.perform_lookup(
                        &k_bg,
                        &t_bg,
                        &a_bg,
                        &alb_bg,
                        seconds,
                        comb_bg.as_deref(),
                    );
                    let mut g = me.gate.lock().unwrap_or_else(|e| e.into_inner());
                    g.pending.remove(&k_bg);
                    drop(g);
                    let _ = tx.send(res);
                });
                Some(rx)
            }
        };

        if let Some(mut rx) = rx_opt
            && let Ok(res) = rx.recv().await
        {
            return res.with_meta(&title, &artist);
        }
        LyricsResult::simple("error").with_meta(&title, &artist)
    }

    fn perform_lookup(
        &self,
        key: &str,
        title: &str,
        artist: &str,
        album: &str,
        seconds: i32,
        combined: Option<&str>,
    ) -> LyricsResult {
        {
            let g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(left) = g.paused_for(Instant::now()) {
                drop(g);
                let res = LyricsResult::simple("error");
                self.gate
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remember(key.to_string(), res.clone(), left);
                return res;
            }
        }

        match self.fetch_lrclib(title, artist, album, seconds, combined) {
            Ok(res) => {
                let keep = match res.status.as_str() {
                    "ok" => OK_TTL,
                    "off" => Duration::ZERO,
                    _ => MISS_TTL,
                };
                let mut g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
                g.failures = 0;
                if !keep.is_zero() {
                    g.remember(key.to_string(), res.clone(), keep);
                }
                res
            }
            Err(LookupErr::Paused(left)) => {
                let res = LyricsResult::simple("error");
                self.gate
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remember(key.to_string(), res.clone(), left);
                res
            }
            Err(LookupErr::Refused(retry_after)) | Err(LookupErr::Network(retry_after)) => {
                let res = LyricsResult::simple("error");
                let mut g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
                g.failures = g.failures.saturating_add(1).min(16);
                let shift = g.failures.saturating_sub(1).min(10);
                let mut keep = Duration::from_secs(
                    (FIRST_BACKOFF.as_secs() << shift).min(MAX_BACKOFF.as_secs()),
                );
                if let Some(wait) = retry_after {
                    keep = keep.max(wait);
                }
                let next_quiet = Instant::now() + keep;
                g.quiet_until = Some(g.quiet_until.map_or(next_quiet, |cur| cur.max(next_quiet)));
                g.remember(key.to_string(), res.clone(), keep);
                res
            }
        }
    }

    fn fetch_lrclib(
        &self,
        title: &str,
        artist: &str,
        album: &str,
        seconds: i32,
        combined: Option<&str>,
    ) -> Result<LyricsResult, LookupErr> {
        let do_get = |path_and_query: &str| -> Result<HttpResponse, HttpError> {
            http_get(
                &format!("{LRCLIB_HOST}{path_and_query}"),
                &[("User-Agent", LRCLIB_UA), ("Accept", "application/json")],
                Duration::from_secs(10),
                MAX_BODY_BYTES,
            )
        };

        // 1. Exact lookup when album + duration + artist are known
        if !album.is_empty() && (1..=3600).contains(&seconds) && !artist.is_empty() {
            let q = format!(
                "/api/get?track_name={}&artist_name={}&album_name={}&duration={seconds}",
                percent_encode(title),
                percent_encode(artist),
                percent_encode(album)
            );
            if let Ok(resp) = do_get(&q) {
                if !(200..300).contains(&resp.status) {
                    let has_retry = resp.header("retry-after").is_some();
                    if has_retry || (resp.status < 500 && resp.status != 404) {
                        return Err(LookupErr::Refused(resp.retry_after()));
                    }
                } else if let Ok(doc) = serde_json::from_str::<Value>(&resp.body)
                    && let Some(exact) = from_entry(&doc)
                {
                    return Ok(exact);
                }
            }
        }

        // 2. Cascading search queries
        let mut all_queries = Vec::new();
        if let Some(comb) = combined {
            for pair in queries(title, comb) {
                if !all_queries.contains(&pair) {
                    all_queries.push(pair);
                }
            }
        }
        for pair in queries(title, artist) {
            if !all_queries.contains(&pair) {
                all_queries.push(pair);
            }
        }

        for (qt, qa) in all_queries {
            if let Some(left) = self
                .gate
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .paused_for(Instant::now())
            {
                return Err(LookupErr::Paused(left));
            }
            if !self.any_widget_wants_lyrics() {
                return Ok(LyricsResult::simple("off"));
            }
            let mut q = format!("/api/search?track_name={}", percent_encode(&qt));
            if !qa.is_empty() {
                q.push_str("&artist_name=");
                q.push_str(&percent_encode(&qa));
            }
            let resp = do_get(&q).map_err(|_| LookupErr::Network(None))?;
            if !(200..300).contains(&resp.status) {
                return Err(LookupErr::Refused(resp.retry_after()));
            }
            let doc: Value =
                serde_json::from_str(&resp.body).map_err(|_| LookupErr::Network(None))?;
            if let Some(hit) = best_result(&doc, seconds, &qt, &qa) {
                return Ok(hit);
            }
        }

        Ok(LyricsResult::simple("notfound"))
    }
}

enum LookupErr {
    Paused(Duration),
    Refused(Option<Duration>),
    Network(Option<Duration>),
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cleans_queries_splits_artist_album_and_ranks_best_lrclib_hit() {
        assert_eq!(
            split_artist_album("Glocky \u{2014} Northside Melodies"),
            Some(("Glocky".to_string(), "Northside Melodies".to_string()))
        );
        assert_eq!(
            clean_query(
                "Daft Punk - Get Lucky (Official Video)",
                Some("DaftPunkVEVO")
            ),
            ("Get Lucky".to_string(), "Daft Punk".to_string())
        );
        assert_eq!(
            clean_query("Track [Lyrics]", Some("Artist - Topic")),
            ("Track".to_string(), "Artist".to_string())
        );

        let qs = queries("Song (Live)", "Alice / Bob");
        assert_eq!(
            qs[0],
            ("Song (Live)".to_string(), "Alice / Bob".to_string())
        );
        assert!(qs.contains(&("Song".to_string(), "Alice".to_string())));
        assert_eq!(qs.last(), Some(&("Song".to_string(), String::new())));

        let hits = json!([
            { "trackName": "Coming Home", "artistName": "Other", "duration": 200.0, "syncedLyrics": "[00:01.00] wrong" },
            { "trackName": "Home", "artistName": "Band", "duration": 201.0, "plainLyrics": "plain" },
            { "trackName": "Home", "artistName": "Band", "duration": 200.5, "syncedLyrics": "[00:02.00] right" }
        ]);
        let best = best_result(&hits, 200, "Home", "Band").unwrap();
        assert_eq!(best.status, "ok");
        assert_eq!(best.synced.as_deref(), Some("[00:02.00] right"));
    }
}
