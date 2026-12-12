//! llama-swap monitor (`LlamaSwapMonitor.cs`): REST polling (`api/version`, `v1/models`,
//! `api/metrics/activity`) plus live SSE (`api/events`) inflight request tracking.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jiff::Zoned;
use pb_config::ConfigStore;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::{Notify, watch};
use url::Url;

use crate::net::{CurlOptions, PHONEBOX_UA, curl_fetch, system_tls_connector_async};

const REST_TIMEOUT: Duration = Duration::from_secs(8);
const REST_CALL_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BODY_BYTES: usize = 1024 * 1024;
const SSE_HEADER_TIMEOUT: Duration = Duration::from_secs(15);
const SSE_MAX_LIFETIME: Duration = Duration::from_secs(10 * 60);
const SSE_MAX_LINE_BYTES: usize = 64 * 1024;
const ACTIVITY_WINDOW: usize = 999;
const MAX_ACTIVITY_PAGES: usize = 20;
const MAX_INFLIGHT_AGE: Duration = Duration::from_secs(3600);
const STREAM_RETRY_MIN: Duration = Duration::from_secs(1);
const STREAM_RETRY_MAX: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InflightView {
    pub id: String,
    pub model: String,
    pub elapsed_ms: i64,
}

#[derive(Debug, Clone)]
struct InflightEntry {
    id: String,
    model: String,
    first_seen: Instant,
}

#[derive(Debug, Clone)]
struct LlamaSnapshot {
    url: String,
    connected: bool,
    error: Option<String>,
    version: Option<String>,
    loaded_models: Vec<String>,
    gen_tps: Option<f64>,
    today_requests: Option<i64>,
    today_input_tokens: Option<i64>,
    today_output_tokens: Option<i64>,
    last_request_at: Option<String>,
}

struct SharedState {
    snapshot: Option<LlamaSnapshot>,
    inflight: HashMap<String, InflightEntry>,
}

pub struct LlamaSwapMonitor {
    cfg: Arc<ConfigStore>,
    state: Mutex<SharedState>,
    poll_wake: Notify,
    stream_wake: Notify,
    addr_generation: std::sync::atomic::AtomicU64,
}

/// Exact port of `ConfigStore.NormalizeLlamaSwapUrl` (`Config.cs:2219-2255`).
pub fn normalize_llamaswap_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let q_or_h = trimmed.find(['?', '#']).unwrap_or(trimmed.len());
    let (scheme, rest) = if let Some(pos) = trimmed[..q_or_h].find("://") {
        let sc = trimmed[..pos].to_ascii_lowercase();
        if sc != "http" && sc != "https" {
            return String::new();
        }
        (sc, &trimmed[pos + 3..])
    } else {
        ("http".to_string(), trimmed)
    };

    let clean = rest.split(['?', '#']).next().unwrap_or("");
    let (host, path) = match clean.find('/') {
        Some(idx) => (&clean[..idx], clean[idx + 1..].trim_end_matches('/')),
        None => (clean, ""),
    };
    if host.is_empty() || host.chars().any(char::is_whitespace) {
        return String::new();
    }
    let assembled = if path.is_empty() {
        format!("{scheme}://{host}")
    } else {
        format!("{scheme}://{host}/{path}/")
    };
    match Url::parse(&assembled) {
        Ok(u) if (u.scheme() == "http" || u.scheme() == "https") && u.host_str().is_some() => {
            assembled
        }
        _ => String::new(),
    }
}

pub fn read_llamaswap_config(cfg: &serde_json::Map<String, Value>) -> (String, u64) {
    let Some(obj) = cfg.get("llamaSwap").and_then(Value::as_object) else {
        return (String::new(), 60);
    };
    let url = obj
        .get("url")
        .and_then(Value::as_str)
        .map(normalize_llamaswap_url)
        .unwrap_or_default();
    let refresh = obj
        .get("refreshSeconds")
        .and_then(|v| {
            v.as_i64().or_else(|| {
                v.as_f64()
                    .filter(|f| f.is_finite())
                    .map(|f| f.round() as i64)
            })
        })
        .unwrap_or(60)
        .clamp(10, 3600) as u64;
    (url, refresh)
}

fn resolve_rel(base: &str, rel: &str) -> Option<String> {
    let b = if base.ends_with('/') {
        base.to_string()
    } else {
        format!("{base}/")
    };
    Url::parse(&b).ok()?.join(rel).ok().map(|u| u.to_string())
}

fn fetch_json(url: &str) -> Option<Value> {
    let mut opts = CurlOptions::get(url);
    opts.user_agent = PHONEBOX_UA;
    opts.timeout = REST_TIMEOUT;
    opts.connect_timeout = REST_TIMEOUT;
    opts.max_body_bytes = MAX_BODY_BYTES;
    opts.allow_redirects = None;
    opts.compressed = true;
    let resp = curl_fetch(&opts).ok()?;
    if !(200..300).contains(&resp.status) {
        return None;
    }
    serde_json::from_slice::<Value>(&resp.body).ok()
}

fn local_midnight_iso_and_epoch() -> (String, i64) {
    let now = Zoned::now();
    let start = now
        .date()
        .at(0, 0, 0, 0)
        .to_zoned(now.time_zone().clone())
        .unwrap_or_else(|_| now.clone());
    let iso = start.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string();
    let epoch_ms = start.timestamp().as_millisecond();
    (iso, epoch_ms)
}

fn parse_rfc3339_epoch_ms(s: &str) -> Option<i64> {
    s.trim()
        .parse::<jiff::Timestamp>()
        .ok()
        .map(|ts| ts.as_millisecond())
}

fn percent_encode_query(s: &str) -> String {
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

#[derive(Debug, Default)]
struct ActivitySummary {
    gen_tps: Option<f64>,
    today_requests: Option<i64>,
    today_input_tokens: Option<i64>,
    today_output_tokens: Option<i64>,
    last_request_at: Option<String>,
}

fn parse_activity_pages<F>(local_midnight_ms: i64, mut fetch_page: F) -> ActivitySummary
where
    F: FnMut(usize, bool) -> Option<Value>,
{
    let mut gen_tps: Option<f64> = None;
    let mut last_ts_ms: Option<i64> = None;
    let mut last_request_at: Option<String> = None;
    let mut in_day: i64 = 0;
    let mut input_sum: i64 = 0;
    let mut output_sum: i64 = 0;
    let mut saw_older = false;
    let mut complete = true;
    let mut total_opt: Option<i64> = None;
    let mut newest_id: Option<i64> = None;
    let mut seen_ids: HashSet<i64> = HashSet::new();
    let mut seen_rows: i64 = 0;

    for page_no in 1..=MAX_ACTIVITY_PAGES {
        let Some(val) = fetch_page(page_no, true) else {
            if page_no == 1 {
                return ActivitySummary::default();
            }
            complete = false;
            break;
        };
        let Some(obj) = val.as_object() else {
            complete = false;
            break;
        };
        let page_total = obj.get("total").and_then(Value::as_i64);
        if page_no == 1 {
            total_opt = page_total;
        } else if newest_id.is_none() && page_total != total_opt {
            complete = false;
            break;
        }
        let Some(arr) = obj.get("data").and_then(Value::as_array) else {
            complete = false;
            break;
        };
        if arr.is_empty() {
            if let Some(t) = total_opt
                && seen_rows < t
            {
                complete = false;
            }
            break;
        }
        for row in arr {
            let Some(ro) = row.as_object() else {
                continue;
            };
            if let Some(id) = ro.get("id").and_then(Value::as_i64) {
                if page_no == 1 && newest_id.is_none() {
                    newest_id = Some(id);
                } else if page_no > 1
                    && (newest_id.is_some_and(|n| id > n) || seen_ids.contains(&id))
                {
                    continue;
                }
                seen_ids.insert(id);
            }
            seen_rows += 1;

            if gen_tps.is_none()
                && let Some(tps) = ro
                    .get("tokens")
                    .and_then(|t| t.get("tokens_per_second"))
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite())
            {
                gen_tps = Some(tps);
            }

            if let Some(ts_str) = ro.get("timestamp").and_then(Value::as_str)
                && let Some(ms) = parse_rfc3339_epoch_ms(ts_str)
            {
                if last_ts_ms.map(|m| ms > m).unwrap_or(true) {
                    last_ts_ms = Some(ms);
                    last_request_at = Some(ts_str.to_string());
                }
                if ms < local_midnight_ms {
                    saw_older = true;
                    break;
                }
            }

            in_day += 1;
            if let Some(toks) = ro.get("tokens").and_then(Value::as_object) {
                if let Some(i) = toks.get("input_tokens").and_then(Value::as_i64) {
                    input_sum = input_sum.saturating_add(i);
                }
                if let Some(o) = toks.get("output_tokens").and_then(Value::as_i64) {
                    output_sum = output_sum.saturating_add(o);
                }
            }
        }
        if saw_older {
            break;
        }
        if let Some(t) = total_opt
            && seen_rows >= t
        {
            break;
        }
        if arr.len() < ACTIVITY_WINDOW {
            break;
        }
        if page_no == MAX_ACTIVITY_PAGES {
            complete = false;
        }
    }

    // Empty-day fallback: fetch the latest single historical activity entry for genTps & lastRequestAt
    if (total_opt == Some(0) || (total_opt.is_none() && complete && in_day == 0))
        && last_request_at.is_none()
        && let Some(val) = fetch_page(1, false)
        && let Some(first) = val
            .get("data")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_object)
    {
        if gen_tps.is_none() {
            gen_tps = first
                .get("tokens")
                .and_then(|t| t.get("tokens_per_second"))
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite());
        }
        if let Some(ts_str) = first.get("timestamp").and_then(Value::as_str) {
            last_request_at = Some(ts_str.to_string());
        }
    }

    let today_requests = if saw_older {
        if complete { Some(in_day) } else { None }
    } else {
        total_opt.or(if complete { Some(in_day) } else { None })
    };

    ActivitySummary {
        gen_tps,
        today_requests,
        today_input_tokens: if complete { Some(input_sum) } else { None },
        today_output_tokens: if complete { Some(output_sum) } else { None },
        last_request_at,
    }
}

fn extract_id_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => n.as_i64().map(|i| i.to_string()),
        _ => None,
    }
}

fn parse_inflight_entry(
    obj: &serde_json::Map<String, Value>,
    now: Instant,
) -> Option<InflightEntry> {
    let id = extract_id_string(obj.get("id")?)?;
    let model = obj
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let elapsed_ms = match obj.get("elapsed_ms") {
        None | Some(Value::Null) => 0u64,
        Some(v) => v.as_i64()?.max(0) as u64,
    };
    if let Some(rb) = obj.get("resp_bytes")
        && !rb.is_null()
        && rb.as_i64().is_none()
    {
        return None;
    }
    let first_seen = now
        .checked_sub(Duration::from_millis(elapsed_ms))
        .unwrap_or(now);
    Some(InflightEntry {
        id,
        model,
        first_seen,
    })
}

fn apply_sse_data(map: &mut HashMap<String, InflightEntry>, raw_data: &str, now: Instant) {
    let Ok(outer) = serde_json::from_str::<Value>(raw_data) else {
        return;
    };
    if outer.get("type").and_then(Value::as_str) != Some("inflight") {
        return;
    }
    let inner = match outer.get("data") {
        Some(Value::String(s)) => match serde_json::from_str::<Value>(s) {
            Ok(v) => v,
            Err(_) => return,
        },
        Some(v @ Value::Object(_)) => v.clone(),
        _ => return,
    };
    let Some(io) = inner.as_object() else {
        return;
    };
    match io.get("op").and_then(Value::as_str) {
        Some("snapshot") => {
            let Some(reqs) = io.get("requests").and_then(Value::as_array) else {
                return;
            };
            map.clear();
            for r in reqs {
                if let Some(ro) = r.as_object()
                    && let Some(ent) = parse_inflight_entry(ro, now)
                {
                    map.insert(ent.id.clone(), ent);
                }
            }
        }
        Some("upsert") => {
            let Some(ro) = io.get("request").and_then(Value::as_object) else {
                return;
            };
            let Some(mut ent) = parse_inflight_entry(ro, now) else {
                return;
            };
            if let Some(prev) = map.get(&ent.id) {
                ent.first_seen = prev.first_seen;
            }
            map.insert(ent.id.clone(), ent);
        }
        Some("remove") => {
            if let Some(id) = io.get("id").and_then(extract_id_string) {
                map.remove(&id);
            }
        }
        _ => {}
    }
}

impl LlamaSwapMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            state: Mutex::new(SharedState {
                snapshot: None,
                inflight: HashMap::new(),
            }),
            poll_wake: Notify::new(),
            stream_wake: Notify::new(),
            addr_generation: std::sync::atomic::AtomicU64::new(0),
        }
    }

    fn current_config(&self) -> (String, u64) {
        let (live, _) = self.cfg.get_cached();
        read_llamaswap_config(&live)
    }

    /// `GET /api/llamaswap` (`Program.cs`).
    pub fn snapshot_json(&self) -> Value {
        let (url, _) = self.current_config();
        let configured = !url.is_empty();
        if !configured {
            return json!({
                "connected": false,
                "configured": false,
                "error": Value::Null,
            });
        }
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(snap) = g.snapshot.clone() else {
            return json!({
                "connected": false,
                "configured": true,
                "error": Value::Null,
            });
        };
        if snap.url != url {
            return json!({
                "connected": false,
                "configured": true,
                "error": Value::Null,
            });
        }
        let now = Instant::now();
        g.inflight
            .retain(|_, v| now.saturating_duration_since(v.first_seen) <= MAX_INFLIGHT_AGE);
        let inflight_views: Vec<InflightView> = if snap.connected {
            let mut rows: Vec<InflightView> = g
                .inflight
                .values()
                .map(|e| InflightView {
                    id: e.id.clone(),
                    model: e.model.clone(),
                    elapsed_ms: now
                        .saturating_duration_since(e.first_seen)
                        .as_millis()
                        .min(i32::MAX as u128) as i64,
                })
                .collect();
            rows.sort_by(|a, b| a.id.cmp(&b.id));
            rows
        } else {
            Vec::new()
        };
        json!({
            "connected": snap.connected,
            "error": snap.error,
            "version": snap.version,
            "loadedModels": snap.loaded_models,
            "genTps": snap.gen_tps,
            "todayRequests": snap.today_requests,
            "todayInputTokens": snap.today_input_tokens,
            "todayOutputTokens": snap.today_output_tokens,
            "lastRequestAt": snap.last_request_at,
            "inflight": inflight_views.len(),
            "inflightRequests": inflight_views,
        })
    }

    async fn refresh_once(self: &Arc<Self>, url: String) {
        if url.is_empty() {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.snapshot = None;
            g.inflight.clear();
            return;
        }
        let gen_before = self
            .addr_generation
            .load(std::sync::atomic::Ordering::Relaxed);
        let u_clone = url.clone();
        let res = tokio::time::timeout(
            REST_CALL_TIMEOUT,
            tokio::task::spawn_blocking(move || poll_llamaswap_sync(&u_clone)),
        )
        .await;

        let gen_after = self
            .addr_generation
            .load(std::sync::atomic::Ordering::Relaxed);
        if gen_after != gen_before {
            return;
        }
        let snap = match res {
            Ok(Ok(Some(s))) => s,
            _ => LlamaSnapshot {
                url,
                connected: false,
                error: Some("offline".to_string()),
                version: None,
                loaded_models: Vec::new(),
                gen_tps: None,
                today_requests: None,
                today_input_tokens: None,
                today_output_tokens: None,
                last_request_at: None,
            },
        };
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !snap.connected {
            g.inflight.clear();
        }
        g.snapshot = Some(snap);
    }

    pub fn spawn(self: &Arc<Self>, shutdown: watch::Receiver<bool>) {
        // 1) Address & refreshSeconds watcher (event-driven on config change, 0 Hz idle)
        {
            let me = Arc::clone(self);
            let mut sd = shutdown.clone();
            tokio::spawn(async move {
                let mut cfg_wake = crate::ConfigWake::new(Arc::clone(&me.cfg));
                cfg_wake.mark();
                let (mut last_url, mut last_ref) = me.current_config();
                loop {
                    if !cfg_wake.wait(&mut sd).await {
                        break;
                    }
                    cfg_wake.mark();
                    let (url, refr) = me.current_config();
                    if url != last_url {
                        last_url = url;
                        last_ref = refr;
                        me.addr_generation
                            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        {
                            let mut g = me.state.lock().unwrap_or_else(|e| e.into_inner());
                            g.snapshot = None;
                            g.inflight.clear();
                        }
                        me.poll_wake.notify_waiters();
                        me.stream_wake.notify_waiters();
                    } else if refr != last_ref {
                        last_ref = refr;
                        me.poll_wake.notify_waiters();
                    }
                }
            });
        }

        // 2) REST polling loop
        {
            let me = Arc::clone(self);
            let mut sd = shutdown.clone();
            tokio::spawn(async move {
                loop {
                    if *sd.borrow() {
                        break;
                    }
                    let (url, refr) = me.current_config();
                    if url.is_empty() {
                        tokio::select! {
                            _ = me.poll_wake.notified() => {}
                            _ = sd.changed() => { break; }
                        }
                        continue;
                    }
                    me.refresh_once(url).await;
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(refr)) => {}
                        _ = me.poll_wake.notified() => {}
                        _ = sd.changed() => { break; }
                    }
                }
            });
        }

        // 3) SSE stream loop (`GET api/events`)
        {
            let me = Arc::clone(self);
            let mut sd = shutdown;
            tokio::spawn(async move {
                let mut retry = STREAM_RETRY_MIN;
                loop {
                    if *sd.borrow() {
                        break;
                    }
                    let (url, _) = me.current_config();
                    if url.is_empty() {
                        retry = STREAM_RETRY_MIN;
                        tokio::select! {
                            _ = me.stream_wake.notified() => {}
                            _ = sd.changed() => { break; }
                        }
                        continue;
                    }
                    let generation = me.addr_generation.load(std::sync::atomic::Ordering::SeqCst);
                    let clean_end = me.run_sse_session(&url, generation, &mut sd).await;
                    if *sd.borrow() {
                        break;
                    }
                    let now_gen = me.addr_generation.load(std::sync::atomic::Ordering::SeqCst);
                    if now_gen != generation {
                        retry = STREAM_RETRY_MIN;
                        continue;
                    }
                    if clean_end {
                        retry = STREAM_RETRY_MIN;
                    } else {
                        {
                            let mut g = me.state.lock().unwrap_or_else(|e| e.into_inner());
                            g.inflight.clear();
                        }
                        tokio::select! {
                            _ = tokio::time::sleep(retry) => {}
                            _ = me.stream_wake.notified() => { retry = STREAM_RETRY_MIN; continue; }
                            _ = sd.changed() => { break; }
                        }
                        retry = (retry * 2).min(STREAM_RETRY_MAX);
                    }
                }
            });
        }
    }

    async fn run_sse_session(
        &self,
        base_url: &str,
        expected_gen: u64,
        sd: &mut watch::Receiver<bool>,
    ) -> bool {
        let Some(full) = resolve_rel(base_url, "api/events") else {
            return false;
        };
        let Ok(parsed) = Url::parse(&full) else {
            return false;
        };
        let Some(host) = parsed.host_str().map(str::to_string) else {
            return false;
        };
        let is_tls = parsed.scheme() == "https";
        let port = parsed
            .port_or_known_default()
            .unwrap_or(if is_tls { 443 } else { 80 });
        let req_path = match parsed.query() {
            Some(q) => format!("{}?{q}", parsed.path()),
            None => parsed.path().to_string(),
        };
        let host_hdr = match parsed.port() {
            Some(p) => format!("{host}:{p}"),
            None => host.clone(),
        };
        let req_bytes = format!(
            "GET {req_path} HTTP/1.1\r\nHost: {host_hdr}\r\nUser-Agent: {PHONEBOX_UA}\r\nAccept: text/event-stream\r\nConnection: close\r\n\r\n"
        );

        let Ok(Ok(tcp)) = tokio::time::timeout(
            SSE_HEADER_TIMEOUT,
            TcpStream::connect((host.as_str(), port)),
        )
        .await
        else {
            return false;
        };
        let _ = tcp.set_nodelay(true);

        if is_tls {
            let Ok(connector) = system_tls_connector_async().await else {
                return false;
            };
            let Ok(sni) = rustls::pki_types::ServerName::try_from(host.clone()) else {
                return false;
            };
            let Ok(Ok(mut stream)) =
                tokio::time::timeout(SSE_HEADER_TIMEOUT, connector.connect(sni, tcp)).await
            else {
                return false;
            };
            if tokio::time::timeout(SSE_HEADER_TIMEOUT, stream.write_all(req_bytes.as_bytes()))
                .await
                .is_err()
            {
                return false;
            }
            self.read_sse_stream(stream, expected_gen, sd).await
        } else {
            let mut stream = tcp;
            if tokio::time::timeout(SSE_HEADER_TIMEOUT, stream.write_all(req_bytes.as_bytes()))
                .await
                .is_err()
            {
                return false;
            }
            self.read_sse_stream(stream, expected_gen, sd).await
        }
    }

    async fn read_sse_stream<S: tokio::io::AsyncRead + Unpin>(
        &self,
        stream: S,
        expected_gen: u64,
        sd: &mut watch::Receiver<bool>,
    ) -> bool {
        let mut reader = BufReader::new(stream);
        let mut status_line = String::new();
        let Ok(Ok(n)) =
            tokio::time::timeout(SSE_HEADER_TIMEOUT, reader.read_line(&mut status_line)).await
        else {
            return false;
        };
        if n == 0 {
            return false;
        }
        let status_code = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        if !(200..300).contains(&status_code) {
            return false;
        }
        let mut is_event_stream = false;
        let mut is_chunked = false;
        loop {
            let mut hline = String::new();
            let Ok(Ok(hn)) =
                tokio::time::timeout(SSE_HEADER_TIMEOUT, reader.read_line(&mut hline)).await
            else {
                return false;
            };
            if hn == 0 {
                return false;
            }
            let t = hline.trim();
            if t.is_empty() {
                break;
            }
            if let Some((k, v)) = t.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-type") {
                    let media = v.split(';').next().unwrap_or("").trim();
                    if media.eq_ignore_ascii_case("text/event-stream") {
                        is_event_stream = true;
                    }
                } else if k.trim().eq_ignore_ascii_case("transfer-encoding")
                    && v.to_ascii_lowercase().contains("chunked")
                {
                    is_chunked = true;
                }
            }
        }
        if !is_event_stream {
            return false;
        }

        // Connected cleanly: clear stale inflight state
        {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.inflight.clear();
        }

        let deadline = tokio::time::Instant::now() + SSE_MAX_LIFETIME;
        let mut raw_buf = Vec::with_capacity(4096);
        let mut chunk_rem: usize = 0;

        loop {
            if *sd.borrow()
                || self
                    .addr_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
                    != expected_gen
            {
                return true;
            }
            raw_buf.clear();
            let read_fut = async {
                if is_chunked {
                    read_chunked_sse_line(&mut reader, &mut chunk_rem, &mut raw_buf).await
                } else {
                    reader.read_until(b'\n', &mut raw_buf).await
                }
            };
            let res = tokio::select! {
                r = read_fut => r,
                _ = tokio::time::sleep_until(deadline) => return true,
                _ = self.stream_wake.notified() => return true,
                _ = sd.changed() => return true,
            };
            match res {
                Ok(0) => return true,
                Ok(_) => {
                    if raw_buf.len() > SSE_MAX_LINE_BYTES {
                        continue;
                    }
                    let line = String::from_utf8_lossy(&raw_buf);
                    let trimmed = line.trim_end_matches(['\r', '\n']);
                    if let Some(payload) = trimmed.strip_prefix("data:") {
                        let data = payload.trim_start();
                        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        apply_sse_data(&mut g.inflight, data, Instant::now());
                    }
                }
                Err(_) => return false,
            }
        }
    }
}

async fn read_chunked_sse_line<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
    chunk_rem: &mut usize,
    out: &mut Vec<u8>,
) -> std::io::Result<usize> {
    loop {
        if *chunk_rem == 0 {
            let mut sz_line = String::new();
            let n = reader.read_line(&mut sz_line).await?;
            if n == 0 {
                return Ok(out.len());
            }
            let hex = sz_line.split(';').next().unwrap_or("").trim();
            if hex.is_empty() {
                continue;
            }
            let sz = usize::from_str_radix(hex, 16)
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "bad chunk"))?;
            if sz == 0 {
                return Ok(out.len());
            }
            *chunk_rem = sz;
        }
        let avail = reader.fill_buf().await?;
        if avail.is_empty() {
            return Ok(out.len());
        }
        let to_inspect = avail.len().min(*chunk_rem);
        let slice = &avail[..to_inspect];
        let nl = slice.iter().position(|&b| b == b'\n');
        let take = nl.map(|i| i + 1).unwrap_or(to_inspect);
        if out.len() <= SSE_MAX_LINE_BYTES + 1 {
            out.extend_from_slice(&slice[..take]);
        }
        reader.consume(take);
        *chunk_rem -= take;
        if *chunk_rem == 0 {
            // consume trailing \r\n after chunk data
            let mut crlf = String::new();
            let _ = reader.read_line(&mut crlf).await;
        }
        if nl.is_some() {
            return Ok(out.len());
        }
    }
}

fn poll_llamaswap_sync(base_url: &str) -> Option<LlamaSnapshot> {
    let ver_url = resolve_rel(base_url, "api/version")?;
    let ver_json = fetch_json(&ver_url)?;
    let version = ver_json.get("version").and_then(Value::as_str)?.to_string();

    let loaded_models = resolve_rel(base_url, "v1/models")
        .and_then(|u| fetch_json(&u))
        .and_then(|v| {
            let arr = v.get("data")?.as_array()?;
            let mut out = Vec::new();
            for item in arr {
                let status = item
                    .get("status")
                    .and_then(|s| s.get("value"))
                    .and_then(Value::as_str);
                if status == Some("loaded")
                    && let Some(id) = item.get("id").and_then(Value::as_str)
                {
                    out.push(id.to_string());
                }
            }
            Some(out)
        })
        .unwrap_or_default();

    let (start_iso, midnight_ms) = local_midnight_iso_and_epoch();
    let start_enc = percent_encode_query(&start_iso);
    let activity = parse_activity_pages(midnight_ms, |page_no, with_start| {
        let rel = if with_start {
            format!("api/metrics/activity?start={start_enc}&limit={ACTIVITY_WINDOW}&page={page_no}")
        } else {
            "api/metrics/activity?limit=1&page=1".to_string()
        };
        resolve_rel(base_url, &rel).and_then(|u| fetch_json(&u))
    });

    Some(LlamaSnapshot {
        url: base_url.to_string(),
        connected: true,
        error: None,
        version: Some(version),
        loaded_models,
        gen_tps: activity.gen_tps,
        today_requests: activity.today_requests,
        today_input_tokens: activity.today_input_tokens,
        today_output_tokens: activity.today_output_tokens,
        last_request_at: activity.last_request_at,
    })
}

pub fn now_epoch_ms_public() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_llamaswap_urls_and_handles_sse_ops() {
        assert_eq!(
            normalize_llamaswap_url("127.0.0.1:8080"),
            "http://127.0.0.1:8080"
        );
        assert_eq!(
            normalize_llamaswap_url("HTTPS://llm.local:8443/sub/path///?a=1#h"),
            "https://llm.local:8443/sub/path/"
        );
        assert_eq!(normalize_llamaswap_url("ftp://bad.host"), "");
        assert_eq!(normalize_llamaswap_url("bad host"), "");

        let mut map = HashMap::new();
        let now = Instant::now();
        apply_sse_data(
            &mut map,
            r#"{"type":"inflight","data":{"op":"snapshot","requests":[{"id":101,"model":"qwen3","elapsed_ms":500,"req_path":"/v1/chat","resp_bytes":1024}]}}"#,
            now,
        );
        assert_eq!(map.len(), 1);
        assert_eq!(map["101"].model, "qwen3");

        let first = map["101"].first_seen;
        apply_sse_data(
            &mut map,
            r#"{"type":"inflight","data":"{\"op\":\"upsert\",\"request\":{\"id\":\"101\",\"model\":\"qwen3-new\",\"elapsed_ms\":9999}}"}"#,
            now + Duration::from_secs(5),
        );
        assert_eq!(map["101"].model, "qwen3-new");
        // Preserves original first_seen across upserts
        assert_eq!(map["101"].first_seen, first);

        apply_sse_data(
            &mut map,
            r#"{"type":"inflight","data":{"op":"remove","id":101}}"#,
            now + Duration::from_secs(6),
        );
        assert!(map.is_empty());
    }

    #[test]
    fn activity_dedup_and_fallback_work() {
        let midnight = parse_rfc3339_epoch_ms("2026-12-12T00:00:00Z").unwrap();
        let summary = parse_activity_pages(midnight, |page, with_start| {
            if !with_start {
                return None;
            }
            if page == 1 {
                Some(json!({
                    "total": 2,
                    "data": [
                        {"id": 10, "timestamp": "2026-12-12T08:00:00Z", "tokens": {"tokens_per_second": 48.5, "input_tokens": 100, "output_tokens": 50}},
                        {"id": 9, "timestamp": "2026-12-12T07:00:00Z", "tokens": {"tokens_per_second": 40.0, "input_tokens": 200, "output_tokens": 80}}
                    ]
                }))
            } else {
                None
            }
        });
        assert_eq!(summary.gen_tps, Some(48.5));
        assert_eq!(summary.today_requests, Some(2));
        assert_eq!(summary.today_input_tokens, Some(300));
        assert_eq!(summary.today_output_tokens, Some(130));
    }
}
