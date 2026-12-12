//! Slack unread mentions & DMs monitor (`SlackMonitor.cs`).
//! Polls `https://slack.com/api/` only while `slack.enabled == true` and an enabled page shows
//! a `slack` widget. Supports `GET /api/slack`, `GET /api/slack/scopes`, and `POST /api/slack/refresh`.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pb_config::ConfigStore;
use pb_push::PushStore;
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::{Notify, watch};
use url::Url;

use crate::net::{CurlOptions, FetchError, RawHttpResponse, curl_fetch};

const SLACK_BASE: &str = "https://slack.com/api/";
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const SEARCH_COUNT: usize = 50;
const MAX_ITEMS: usize = 150;
const MAX_PEOPLE_PER_POLL: usize = 10;
const MAX_PEOPLE_CACHE: usize = 512;
const MAX_MARKS_PER_POLL: usize = 20;
const MAX_CONCURRENT_POLL_WORKERS: usize = 4;
const MAX_PHONE_ITEMS: usize = 50;
const MAX_TEXT: usize = 140;
const MAX_NAME: usize = 60;
const POLL_EVERY: Duration = Duration::from_secs(60);
const MARK_GRACE: Duration = Duration::from_secs(10 * 60);
const MAX_RETRY_AFTER: Duration = Duration::from_secs(3600);
const MIN_GAP: Duration = Duration::from_secs(30);
const TEXT_FRESH_MS: i64 = 3_600_000;
const LOOP_TICK: Duration = Duration::from_secs(5);

const EXPECTED_SCOPES: &[&str] = &[
    "search:read",
    "users:read",
    "channels:read",
    "groups:read",
    "im:read",
    "mpim:read",
    "channels:history",
    "groups:history",
    "im:history",
    "mpim:history",
];

const AUTH_ERR_CODES: &[&str] = &[
    "invalid_auth",
    "not_authed",
    "token_revoked",
    "token_expired",
    "account_inactive",
];

const OPTIONAL_SWALLOW_CODES: &[&str] = &[
    "channel_not_found",
    "thread_not_found",
    "not_in_channel",
    "user_not_found",
    "user_not_visible",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlackItemView {
    pub kind: String,
    pub sender: String,
    pub conversation: String,
    pub at: i64,
    pub text: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlackSnapshot {
    pub connected: bool,
    pub error: Option<String>,
    pub updated: Option<i64>,
    pub count: usize,
    pub capped: bool,
    pub items: Vec<SlackItemView>,
    pub checked: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlackRefreshResult {
    pub accepted: bool,
    pub retry_in: i64,
    pub checked: Option<i64>,
}

#[derive(Debug, Clone)]
struct CachedItem {
    id: String,
    channel: String,
    ts_us: i64, // microseconds for exact decimal ordering
    thread: Option<String>,
    mark_key: String,
    kind: String, // "dm" | "mention"
    is_im: bool,
    user_id: Option<String>,
    username: Option<String>,
    conversation_raw: Option<String>, // None for direct IM
    text: Option<String>,
    at: i64,
    in_mentions: bool,
    in_direct: bool,
    seen_at: Instant,
}

#[derive(Debug, Clone)]
struct Published {
    token: String,
    snap: SlackSnapshot,
}

struct SlackState {
    token: Option<String>,
    me: Option<String>,
    me_name: Option<String>,
    extra_scopes: Option<Vec<String>>,
    rejected: bool,
    items: HashMap<String, CachedItem>,
    people: HashMap<String, Option<String>>,
    last_read: HashMap<String, i64>, // mark_key -> ts_us
    no_mark: HashSet<String>,
    checked_at: HashMap<String, Instant>,
    next_poll: Instant,
    floor: Instant,
    failures: u32,
    toast_baseline_us: Option<i64>,
    toasted: HashSet<String>,
    published: Published,
}

impl SlackState {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            token: None,
            me: None,
            me_name: None,
            extra_scopes: None,
            rejected: false,
            items: HashMap::new(),
            people: HashMap::new(),
            last_read: HashMap::new(),
            no_mark: HashSet::new(),
            checked_at: HashMap::new(),
            next_poll: now,
            floor: now,
            failures: 0,
            toast_baseline_us: None,
            toasted: HashSet::new(),
            published: Published {
                token: String::new(),
                snap: empty_snapshot(None),
            },
        }
    }

    fn reset(&mut self, token: Option<String>, error: Option<String>) {
        let now = Instant::now();
        self.token = token.clone();
        self.me = None;
        self.me_name = None;
        self.extra_scopes = None;
        self.rejected = false;
        self.items.clear();
        self.people.clear();
        self.last_read.clear();
        self.no_mark.clear();
        self.checked_at.clear();
        self.next_poll = now;
        self.floor = now;
        self.failures = 0;
        self.toast_baseline_us = None;
        self.toasted.clear();
        self.published = Published {
            token: token.unwrap_or_default(),
            snap: empty_snapshot(error),
        };
    }
}

pub struct SlackMonitor {
    cfg: Arc<ConfigStore>,
    push: Arc<PushStore>,
    state: Mutex<SlackState>,
    asked: AtomicBool,
    wake: Notify,
}

fn empty_snapshot(error: Option<String>) -> SlackSnapshot {
    SlackSnapshot {
        connected: false,
        error,
        updated: None,
        count: 0,
        capped: false,
        items: Vec::new(),
        checked: None,
    }
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn parse_slack_ts_us(s: &str) -> Option<i64> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (sec_s, frac_s) = match trimmed.split_once('.') {
        Some((a, b)) => (a, b),
        None => (trimmed, ""),
    };
    let sec: i64 = sec_s.parse().ok()?;
    if sec < 0 || !frac_s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut padded = frac_s.chars().take(6).collect::<String>();
    while padded.len() < 6 {
        padded.push('0');
    }
    let frac: i64 = padded.parse().ok()?;
    sec.checked_mul(1_000_000)?.checked_add(frac)
}

fn fold_whitespace_and_truncate(raw: &str, max_chars: usize) -> Option<String> {
    static FOLD_RE: OnceLock<Regex> = OnceLock::new();
    let re = FOLD_RE.get_or_init(|| Regex::new(r"[\s\p{Cc}]+").unwrap());
    let collapsed = re.replace_all(raw, " ");
    let trimmed = collapsed.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut out = String::new();
    for ch in trimmed.chars().take(max_chars) {
        out.push(ch);
    }
    Some(out)
}

pub fn clean_name(raw: Option<&str>) -> Option<String> {
    fold_whitespace_and_truncate(raw?, MAX_NAME)
}

pub fn clean_group_name(raw: &str) -> String {
    static PREFIX_RE: OnceLock<Regex> = OnceLock::new();
    static SUFFIX_RE: OnceLock<Regex> = OnceLock::new();
    let pre = PREFIX_RE.get_or_init(|| Regex::new(r"^mpdm-").unwrap());
    let suf = SUFFIX_RE.get_or_init(|| Regex::new(r"-\d+$").unwrap());
    let s = pre.replace(raw, "");
    let s = suf.replace(&s, "");
    s.split("--")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

fn decode_slack_entities(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Exact port of `SlackMonitor.Plain` text formatter.
pub fn format_slack_text(
    raw_text: &str,
    people: &HashMap<String, Option<String>>,
) -> Option<String> {
    static TOKEN_RE: OnceLock<Regex> = OnceLock::new();
    static URL_LABEL_RE: OnceLock<Regex> = OnceLock::new();
    let tok_re =
        TOKEN_RE.get_or_init(|| Regex::new(r"(?i)<((?:[@#!]|[a-z][a-z0-9+.-]*:)[^<>]*)>").unwrap());
    let url_label_re = URL_LABEL_RE.get_or_init(|| {
        Regex::new(r"(?i)^\s*(?:[a-z][a-z0-9+.-]*:\S+|[^\s/?#]+\.[^\s/?#]+[/?#]\S*)\s*$").unwrap()
    });

    let replaced = tok_re.replace_all(raw_text, |caps: &regex::Captures<'_>| {
        let inner = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let (target, label_opt) = match inner.split_once('|') {
            Some((t, l)) => (t, Some(l.trim()).filter(|s| !s.is_empty())),
            None => (inner, None),
        };
        if let Some(rest) = target.strip_prefix('@') {
            let resolved = label_opt
                .map(str::to_string)
                .or_else(|| people.get(rest).and_then(|v| v.clone()));
            format!("@{}", resolved.as_deref().unwrap_or("…"))
        } else if target.starts_with('#') {
            format!("#{}", label_opt.unwrap_or("…"))
        } else if let Some(rest) = target.strip_prefix('!') {
            if let Some(l) = label_opt {
                l.to_string()
            } else {
                format!("@{}", rest.split('^').next().unwrap_or(rest))
            }
        } else if let Some(l) = label_opt
            && !url_label_re.is_match(l)
        {
            l.to_string()
        } else if let Ok(u) = Url::parse(target)
            && (u.scheme() == "http" || u.scheme() == "https")
            && let Some(host) = u.host_str()
        {
            host.to_string()
        } else {
            "[link]".to_string()
        }
    });

    let decoded = decode_slack_entities(&replaced);
    fold_whitespace_and_truncate(&decoded, MAX_TEXT)
}

fn rate_limit_delay(failures: u32) -> Duration {
    let shift = failures.saturating_sub(1).min(4);
    let mins = (1u64 << shift).min(15);
    Duration::from_secs(mins * 60)
}

fn redact_token(msg: &str, token: &str) -> String {
    if token.is_empty() {
        msg.to_string()
    } else {
        msg.replace(token, "[redacted]")
    }
}

fn read_slack_cfg(cfg: &serde_json::Map<String, Value>) -> (bool, Option<String>) {
    let Some(obj) = cfg.get("slack").and_then(Value::as_object) else {
        return (false, None);
    };
    let enabled = obj.get("enabled").and_then(Value::as_bool) == Some(true);
    let token = obj
        .get("token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    (enabled, token)
}

fn slack_widget_flags(cfg: &serde_json::Map<String, Value>) -> (bool, bool, bool) {
    let mut wanted = false;
    let mut text = false;
    let mut toast = false;
    for w in pb_ai::http_client::enabled_widgets(cfg) {
        if w.wtype == "slack" {
            wanted = true;
            if w.opt_bool("text") == Some(true) {
                text = true;
            }
            if w.opt_bool("toast") == Some(true) {
                toast = true;
            }
        }
    }
    (wanted, text, toast)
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

#[derive(Debug)]
enum SlackApiErr {
    Auth(String),
    MissingScope,
    RateLimited(Option<Duration>),
    ApiCode(String),
    HttpStatus(u16),
    BadJson,
    Network,
    Timeout,
}

impl SlackApiErr {
    fn is_rate_limited(&self) -> bool {
        matches!(self, SlackApiErr::RateLimited(_))
    }

    fn retry_after(&self) -> Option<Duration> {
        match self {
            SlackApiErr::RateLimited(d) => *d,
            _ => None,
        }
    }

    fn user_message(&self) -> String {
        match self {
            SlackApiErr::Auth(code) => format!(
                "Slack refused the token ({code}). Paste a new user token in Settings › General › Slack."
            ),
            SlackApiErr::MissingScope => "The Slack app is missing a permission (missing_scope). Create it from the manifest in docs/SLACK.md and paste its new token.".to_string(),
            SlackApiErr::RateLimited(_) => "Slack is rate limiting requests. The agent will retry automatically.".to_string(),
            SlackApiErr::ApiCode(code) => format!("Slack returned an error ({code}). The agent will try again."),
            SlackApiErr::HttpStatus(st) => format!("Slack is temporarily unavailable (HTTP {st})."),
            SlackApiErr::BadJson => "Slack returned an unreadable response.".to_string(),
            SlackApiErr::Network => "Could not reach Slack. Check the internet connection and try again.".to_string(),
            SlackApiErr::Timeout => "Slack did not respond in time. Try again later.".to_string(),
        }
    }
}

fn sanitize_slack_code(raw: Option<&str>) -> String {
    static CODE_RE: OnceLock<Regex> = OnceLock::new();
    let re = CODE_RE.get_or_init(|| Regex::new(r"^[a-z_]{1,64}$").unwrap());
    match raw {
        Some(c) if re.is_match(c) => c.to_string(),
        _ => "unknown_error".to_string(),
    }
}

fn parse_retry_after(resp: &RawHttpResponse) -> Option<Duration> {
    let v = resp.header("retry-after")?.trim();
    if let Ok(secs) = v.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    None
}

fn slack_get(
    token: &str,
    endpoint: &str,
    query: &[(&str, &str)],
) -> Result<(Value, RawHttpResponse), SlackApiErr> {
    let mut url = format!("{SLACK_BASE}{endpoint}");
    if !query.is_empty() {
        url.push('?');
        for (i, (k, v)) in query.iter().enumerate() {
            if i > 0 {
                url.push('&');
            }
            url.push_str(k);
            url.push('=');
            url.push_str(&percent_encode(v));
        }
    }
    let auth = format!("Bearer {token}");
    let headers = [("Authorization", auth.as_str())];
    let mut opts = CurlOptions::get(&url);
    opts.headers = &headers;
    opts.user_agent = "";
    opts.timeout = HTTP_TIMEOUT;
    opts.connect_timeout = HTTP_TIMEOUT;
    opts.max_body_bytes = MAX_BODY_BYTES;
    opts.allow_redirects = None;
    opts.compressed = true;

    let resp = curl_fetch(&opts).map_err(|e| match e {
        FetchError::Timeout => SlackApiErr::Timeout,
        _ => SlackApiErr::Network,
    })?;

    if resp.status == 429 {
        return Err(SlackApiErr::RateLimited(parse_retry_after(&resp)));
    }
    if !(200..300).contains(&resp.status) {
        return Err(SlackApiErr::HttpStatus(resp.status));
    }
    let val: Value = serde_json::from_slice(&resp.body).map_err(|_| SlackApiErr::BadJson)?;
    if val.get("ok").and_then(Value::as_bool) != Some(true) {
        let code = sanitize_slack_code(val.get("error").and_then(Value::as_str));
        if code == "ratelimited" {
            return Err(SlackApiErr::RateLimited(parse_retry_after(&resp)));
        }
        if AUTH_ERR_CODES.contains(&code.as_str()) {
            return Err(SlackApiErr::Auth(code));
        }
        if code == "missing_scope" {
            return Err(SlackApiErr::MissingScope);
        }
        return Err(SlackApiErr::ApiCode(code));
    }
    Ok((val, resp))
}

fn slack_get_optional(
    token: &str,
    endpoint: &str,
    query: &[(&str, &str)],
) -> Result<Option<Value>, SlackApiErr> {
    match slack_get(token, endpoint, query) {
        Ok((val, _)) => Ok(Some(val)),
        Err(SlackApiErr::ApiCode(code)) if OPTIONAL_SWALLOW_CODES.contains(&code.as_str()) => {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

fn extract_thread_ts(permalink: Option<&str>, msg_ts: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"[?&]thread_ts=(\d+\.\d+)").unwrap());
    let link = permalink?;
    let cap = re.captures(link)?;
    let t = cap.get(1)?.as_str();
    if t == msg_ts {
        None
    } else {
        Some(t.to_string())
    }
}

fn extract_mention_user_ids(text: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"<@([UW][A-Z0-9]+)").unwrap());
    re.captures_iter(text)
        .filter_map(|c| c.get(1).map(|m| m.as_str().to_string()))
        .collect()
}

fn raw_message_text(m: &serde_json::Map<String, Value>) -> String {
    if let Some(t) = m.get("text").and_then(Value::as_str)
        && !t.trim().is_empty()
    {
        return t.to_string();
    }
    let mut parts = Vec::new();
    if let Some(atts) = m.get("attachments").and_then(Value::as_array) {
        for a in atts {
            let cand = a
                .get("text")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    a.get("fallback")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                });
            if let Some(c) = cand {
                parts.push(c.trim().to_string());
            }
        }
    }
    parts.join(" · ")
}

fn compute_unread(state: &SlackState, item: &CachedItem) -> Option<bool> {
    let check_key = |k: &str| -> Option<bool> {
        let checked = state.checked_at.get(k)?;
        if *checked < item.seen_at {
            return None;
        }
        if let Some(&mark) = state.last_read.get(k) {
            return Some(item.ts_us > mark);
        }
        if state.no_mark.contains(k) {
            return Some(false);
        }
        None
    };

    let primary = check_key(&item.mark_key);
    if item.thread.is_none() {
        return primary;
    }
    // Thread item: if thread mark exists use it; if thread has no_mark fall back to channel mark
    if state.last_read.contains_key(&item.mark_key) {
        return primary;
    }
    if state.no_mark.contains(&item.mark_key)
        && state
            .checked_at
            .get(&item.mark_key)
            .is_some_and(|t| *t >= item.seen_at)
    {
        return check_key(&item.channel);
    }
    None
}

impl SlackMonitor {
    pub fn new(cfg: Arc<ConfigStore>, push: Arc<PushStore>) -> Self {
        Self {
            cfg,
            push,
            state: Mutex::new(SlackState::new()),
            asked: AtomicBool::new(false),
            wake: Notify::new(),
        }
    }

    /// `GET /api/slack` (`Program.cs`).
    pub fn snapshot_json(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let (enabled, token_opt) = read_slack_cfg(&live);
        let (wanted, text_wanted, _) = slack_widget_flags(&live);
        let snap = if !enabled || !wanted {
            empty_snapshot(None)
        } else {
            let token = token_opt.unwrap_or_default();
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.published.token != token {
                empty_snapshot(None)
            } else {
                let mut s = g.published.snap.clone();
                let fresh = s
                    .updated
                    .is_some_and(|u| now_epoch_ms().saturating_sub(u) <= TEXT_FRESH_MS);
                if !(text_wanted && fresh) {
                    for it in &mut s.items {
                        it.text = None;
                    }
                }
                s
            }
        };
        json!({
            "enabled": enabled,
            "snapshot": snap,
        })
    }

    /// `GET /api/slack/scopes` (local-only).
    pub fn extra_scopes(&self) -> Option<Vec<String>> {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.extra_scopes.clone()
    }

    /// `POST /api/slack/refresh`.
    pub fn refresh(&self) -> SlackRefreshResult {
        let (live, _) = self.cfg.get_cached();
        let (enabled, token_opt) = read_slack_cfg(&live);
        let (wanted, _, _) = slack_widget_flags(&live);
        let Some(token) = token_opt else {
            return SlackRefreshResult {
                accepted: false,
                retry_in: 0,
                checked: None,
            };
        };
        if !enabled || !wanted || !token.starts_with("xoxp-") {
            return SlackRefreshResult {
                accepted: false,
                retry_in: 0,
                checked: None,
            };
        }
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if g.rejected {
            return SlackRefreshResult {
                accepted: false,
                retry_in: 0,
                checked: None,
            };
        }
        let baseline = if g.published.token == token {
            g.published.snap.checked
        } else {
            None
        };
        let now = Instant::now();
        if g.floor > now {
            let left = (g.floor - now).as_secs_f64().ceil() as i64;
            return SlackRefreshResult {
                accepted: false,
                retry_in: left.max(1),
                checked: None,
            };
        }
        drop(g);
        self.asked.store(true, Ordering::SeqCst);
        self.wake.notify_waiters();
        SlackRefreshResult {
            accepted: true,
            retry_in: 0,
            checked: baseline,
        }
    }

    fn is_still_active(&self, token: &str) -> bool {
        let (live, _) = self.cfg.get_cached();
        let (enabled, tok) = read_slack_cfg(&live);
        let (wanted, _, _) = slack_widget_flags(&live);
        enabled && wanted && tok.as_deref() == Some(token)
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
                let (cont, _) = if active {
                    cfg_wake
                        .sleep_or_notify(LOOP_TICK, &me.wake, &mut shutdown)
                        .await
                } else {
                    cfg_wake.wait_or_notify(&me.wake, &mut shutdown).await
                };
                if !cont {
                    break;
                }
            }
        });
    }

    async fn tick(self: &Arc<Self>) -> bool {
        let (live, _) = self.cfg.get_cached();
        let (enabled, token_opt) = read_slack_cfg(&live);
        let (wanted, _, toast_wanted) = slack_widget_flags(&live);

        if !enabled || !wanted {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.token.is_some() || g.published.snap.error.is_some() || g.published.snap.connected {
                g.reset(None, None);
            }
            return false;
        }

        let token = token_opt.unwrap_or_default();
        if token.is_empty() {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.reset(
                Some(String::new()),
                Some("Paste your Slack user token in Settings › General › Slack.".to_string()),
            );
            return false;
        }
        if !token.starts_with("xoxp-") {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.reset(
                Some(token),
                Some(
                    "The Slack token must be a user token that starts with xoxp-. See docs/SLACK.md."
                        .to_string(),
                ),
            );
            return false;
        }

        let (should_poll, rejected) = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.token.as_deref() != Some(token.as_str()) {
                g.reset(Some(token.clone()), None);
            }
            if !toast_wanted {
                g.toast_baseline_us = None;
                g.toasted.clear();
            }
            let now = Instant::now();
            let asked = self.asked.swap(false, Ordering::SeqCst);
            if g.rejected {
                (false, true)
            } else {
                (now >= g.next_poll || (asked && now >= g.floor), false)
            }
        };

        if !should_poll {
            return !rejected;
        }

        let me = Arc::clone(self);
        let tok_clone = token.clone();
        let _ = tokio::task::spawn_blocking(move || me.poll_sync(&tok_clone)).await;
        true
    }

    fn poll_sync(&self, token: &str) {
        let res = self.poll_sync_inner(token);
        let end = Instant::now();
        let end_ms = now_epoch_ms();
        if !self.is_still_active(token) {
            return;
        }

        match res {
            Ok((snap, toast_event)) => {
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.token.as_deref() != Some(token) {
                    return;
                }
                g.failures = 0;
                g.next_poll = end + POLL_EVERY;
                g.floor = end + MIN_GAP;
                g.published = Published {
                    token: token.to_string(),
                    snap,
                };
                drop(g);
                if let Some(payload) = toast_event {
                    self.push.emit("notify", Some(payload));
                }
            }
            Err(err) => {
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.token.as_deref() != Some(token) {
                    return;
                }
                let msg = redact_token(&err.user_message(), token);
                if matches!(err, SlackApiErr::Auth(_)) {
                    g.reset(Some(token.to_string()), Some(msg));
                    g.rejected = true;
                    return;
                }
                g.failures = g.failures.saturating_add(1);
                let mut wait = rate_limit_delay(g.failures);
                if let Some(ra) = err.retry_after()
                    && ra > wait
                {
                    wait = ra.min(MAX_RETRY_AFTER);
                }
                g.next_poll = end + wait;
                g.floor = if err.is_rate_limited() {
                    g.next_poll
                } else {
                    end + MIN_GAP
                };
                let mut prev = if g.published.token == token {
                    g.published.snap.clone()
                } else {
                    empty_snapshot(None)
                };
                prev.connected = false;
                prev.error = Some(msg);
                prev.checked = Some(end_ms);
                g.published = Published {
                    token: token.to_string(),
                    snap: prev,
                };
            }
        }
    }

    fn poll_sync_inner(&self, token: &str) -> Result<(SlackSnapshot, Option<Value>), SlackApiErr> {
        // 1) auth.test if _me not yet known
        let me_id = {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.me.clone()
        };
        let me_id = match me_id {
            Some(id) => id,
            None => {
                let (val, resp) = slack_get(token, "auth.test", &[])?;
                if !self.is_still_active(token) {
                    return Err(SlackApiErr::Network);
                }
                let uid = val
                    .get("user_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .ok_or_else(|| SlackApiErr::ApiCode("missing_user_id".to_string()))?;
                let uname = clean_name(val.get("user").and_then(Value::as_str));
                let extra: Vec<String> = resp
                    .header("x-oauth-scopes")
                    .map(|hdr| {
                        let mut v: Vec<String> = hdr
                            .split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty() && !EXPECTED_SCOPES.contains(s))
                            .map(str::to_string)
                            .collect();
                        v.sort();
                        v.dedup();
                        v
                    })
                    .unwrap_or_default();
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                g.me = Some(uid.clone());
                g.me_name = uname;
                g.extra_scopes = if extra.is_empty() { None } else { Some(extra) };
                uid
            }
        };

        // 2) search.messages for mentions and DMs concurrently
        let mention_q = format!("<@{me_id}>");
        let (m_res, d_res) = std::thread::scope(|s| {
            let dm_handle = s.spawn(|| {
                slack_get(
                    token,
                    "search.messages",
                    &[
                        ("query", "to:me"),
                        ("sort", "timestamp"),
                        ("sort_dir", "desc"),
                        ("count", "50"),
                    ],
                )
            });
            let m = slack_get(
                token,
                "search.messages",
                &[
                    ("query", mention_q.as_str()),
                    ("sort", "timestamp"),
                    ("sort_dir", "desc"),
                    ("count", "50"),
                ],
            );
            let d = dm_handle.join().unwrap_or(Err(SlackApiErr::Network));
            (m, d)
        });
        let (m_val, _m_resp) = m_res?;
        let (d_val, _d_resp) = d_res?;
        if !self.is_still_active(token) {
            return Err(SlackApiErr::Network);
        }
        let slack_now_ms = now_epoch_ms();

        let m_matches = m_val
            .get("messages")
            .and_then(|m| m.get("matches"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let d_matches = d_val
            .get("messages")
            .and_then(|m| m.get("matches"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        // 3) Lookup up to 10 unknown user IDs (senders first, then @mentions in text)
        let mut needed_users: Vec<String> = Vec::new();
        {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let mut seen_u = HashSet::new();
            for m in m_matches.iter().chain(d_matches.iter()) {
                if let Some(u) = m.get("user").and_then(Value::as_str)
                    && !u.is_empty()
                    && !g.people.contains_key(u)
                    && seen_u.insert(u.to_string())
                {
                    needed_users.push(u.to_string());
                }
            }
            for m in m_matches.iter().chain(d_matches.iter()) {
                if let Some(t) = m.get("text").and_then(Value::as_str) {
                    for u in extract_mention_user_ids(t) {
                        if !g.people.contains_key(&u) && seen_u.insert(u.clone()) {
                            needed_users.push(u);
                        }
                    }
                }
            }
        }
        let user_batch: Vec<String> = needed_users.into_iter().take(MAX_PEOPLE_PER_POLL).collect();
        if !user_batch.is_empty() {
            let workers = user_batch.len().min(MAX_CONCURRENT_POLL_WORKERS);
            let next_idx = AtomicUsize::new(0);
            let abort = AtomicBool::new(false);
            let first_err: Mutex<Option<SlackApiErr>> = Mutex::new(None);
            let run_user_worker = || {
                loop {
                    if abort.load(Ordering::Relaxed) {
                        break;
                    }
                    let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                    let Some(uid) = user_batch.get(idx) else {
                        break;
                    };
                    let u_opt =
                        match slack_get_optional(token, "users.info", &[("user", uid.as_str())]) {
                            Ok(v) => v,
                            Err(err) => {
                                abort.store(true, Ordering::Relaxed);
                                let mut slot = first_err.lock().unwrap_or_else(|e| e.into_inner());
                                if slot.is_none() || matches!(err, SlackApiErr::Auth(_)) {
                                    *slot = Some(err);
                                }
                                break;
                            }
                        };
                    if !self.is_still_active(token) {
                        abort.store(true, Ordering::Relaxed);
                        let mut slot = first_err.lock().unwrap_or_else(|e| e.into_inner());
                        if slot.is_none() {
                            *slot = Some(SlackApiErr::Network);
                        }
                        break;
                    }
                    let display = u_opt.and_then(|v| {
                        let u = v.get("user")?;
                        clean_name(
                            u.get("profile")
                                .and_then(|p| p.get("display_name"))
                                .and_then(Value::as_str),
                        )
                        .or_else(|| clean_name(u.get("real_name").and_then(Value::as_str)))
                        .or_else(|| clean_name(u.get("name").and_then(Value::as_str)))
                    });
                    let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if g.people.len() >= MAX_PEOPLE_CACHE && !g.people.contains_key(uid) {
                        let active_users: HashSet<String> = g
                            .items
                            .values()
                            .filter_map(|it| it.user_id.clone())
                            .collect();
                        g.people.retain(|k, _| active_users.contains(k));
                        if g.people.len() >= MAX_PEOPLE_CACHE {
                            g.people.clear();
                        }
                    }
                    g.people.insert(uid.clone(), display);
                }
            };
            if workers <= 1 {
                run_user_worker();
            } else {
                std::thread::scope(|s| {
                    for _ in 1..workers {
                        s.spawn(run_user_worker);
                    }
                    run_user_worker();
                });
            }
            if let Some(err) = first_err.into_inner().unwrap_or_else(|e| e.into_inner()) {
                return Err(err);
            }
        }

        // 4) Merge found items and prune deleted ones
        let now_inst = Instant::now();
        let (mark_targets, m_last_id, d_last_id) = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let people_snap = g.people.clone();

            let mut found_map: HashMap<String, CachedItem> = HashMap::new();
            let mut m_oldest = i64::MAX;
            let mut d_oldest = i64::MAX;
            let mut m_last_id: Option<String> = None;
            let mut d_last_id: Option<String> = None;

            let parse_page = |arr: &[Value],
                              is_mention_page: bool,
                              found_map: &mut HashMap<String, CachedItem>,
                              oldest: &mut i64,
                              last_id: &mut Option<String>,
                              existing: &HashMap<String, CachedItem>| {
                for raw in arr {
                    let Some(m) = raw.as_object() else { continue };
                    let Some(ch_obj) = m.get("channel").and_then(Value::as_object) else {
                        continue;
                    };
                    let Some(ch_id) = ch_obj
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    let Some(ts_str) = m.get("ts").and_then(Value::as_str) else {
                        continue;
                    };
                    let Some(ts_us) = parse_slack_ts_us(ts_str) else {
                        continue;
                    };
                    if ts_us < *oldest {
                        *oldest = ts_us;
                    }
                    let id = format!("{ch_id}:{ts_str}");
                    *last_id = Some(id.clone());

                    let user_id = m
                        .get("user")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    if user_id.as_deref() == Some(me_id.as_str()) {
                        continue;
                    }

                    let is_im = ch_obj.get("is_im").and_then(Value::as_bool) == Some(true)
                        || m.get("type").and_then(Value::as_str) == Some("im");
                    let is_mpim = ch_obj.get("is_mpim").and_then(Value::as_bool) == Some(true);
                    let kind = if is_im || is_mpim { "dm" } else { "mention" }.to_string();
                    let thread =
                        extract_thread_ts(m.get("permalink").and_then(Value::as_str), ts_str);
                    let mark_key = match &thread {
                        Some(t) => format!("{ch_id}:{t}"),
                        None => ch_id.to_string(),
                    };
                    let ch_name = ch_obj.get("name").and_then(Value::as_str);
                    let conversation_raw = if is_im {
                        None
                    } else if is_mpim {
                        let gn = ch_name.map(clean_group_name);
                        Some(clean_name(gn.as_deref()).unwrap_or_else(|| "…".to_string()))
                    } else {
                        Some(format!(
                            "#{}",
                            clean_name(ch_name).unwrap_or_else(|| "…".to_string())
                        ))
                    };
                    let raw_t = raw_message_text(m);
                    let formatted_text = if raw_t.is_empty() {
                        None
                    } else {
                        format_slack_text(&raw_t, &people_snap)
                    };
                    let seen_at = existing.get(&id).map(|e| e.seen_at).unwrap_or(now_inst);

                    let entry = found_map.entry(id.clone()).or_insert_with(|| CachedItem {
                        id,
                        channel: ch_id.to_string(),
                        ts_us,
                        thread,
                        mark_key,
                        kind,
                        is_im,
                        user_id,
                        username: clean_name(m.get("username").and_then(Value::as_str)),
                        conversation_raw,
                        text: formatted_text,
                        at: ts_us / 1000,
                        in_mentions: false,
                        in_direct: false,
                        seen_at,
                    });
                    if is_mention_page {
                        entry.in_mentions = true;
                    } else {
                        entry.in_direct = true;
                    }
                }
            };

            let existing_snapshot = g.items.clone();
            parse_page(
                &m_matches,
                true,
                &mut found_map,
                &mut m_oldest,
                &mut m_last_id,
                &existing_snapshot,
            );
            parse_page(
                &d_matches,
                false,
                &mut found_map,
                &mut d_oldest,
                &mut d_last_id,
                &existing_snapshot,
            );
            if m_matches.len() < SEARCH_COUNT {
                m_oldest = i64::MIN;
            }
            if d_matches.len() < SEARCH_COUNT {
                d_oldest = i64::MIN;
            }

            // Prune deleted messages
            g.items.retain(|id, item| {
                if found_map.contains_key(id) {
                    return true;
                }
                let deleted_from_m = !item.in_mentions || item.ts_us > m_oldest;
                let deleted_from_d =
                    !(item.in_direct || item.kind == "dm") || item.ts_us > d_oldest;
                !(deleted_from_m && deleted_from_d)
            });
            for (id, item) in found_map {
                g.items.insert(id, item);
            }
            if g.items.len() > MAX_ITEMS {
                let mut by_ts: Vec<(String, i64)> =
                    g.items.iter().map(|(k, v)| (k.clone(), v.ts_us)).collect();
                by_ts.sort_by_key(|item| std::cmp::Reverse(item.1));
                let keep: HashSet<String> =
                    by_ts.into_iter().take(MAX_ITEMS).map(|(k, _)| k).collect();
                g.items.retain(|k, _| keep.contains(k));
            }

            // Schedule up to 20 read-mark lookups
            let mut key_sched: HashMap<String, (bool, Instant, i64)> = HashMap::new();
            let epoch_inst = now_inst
                .checked_sub(Duration::from_secs(86400))
                .unwrap_or(now_inst);
            for item in g.items.values() {
                let unread = compute_unread(&g, item);
                let keys: Vec<String> =
                    if item.thread.is_some() && g.no_mark.contains(&item.mark_key) {
                        vec![item.mark_key.clone(), item.channel.clone()]
                    } else {
                        vec![item.mark_key.clone()]
                    };
                for k in keys {
                    let checked = g.checked_at.get(&k).copied().unwrap_or(epoch_inst);
                    let at = if unread != Some(false) {
                        checked
                    } else {
                        checked + MARK_GRACE
                    };
                    if g.no_mark.contains(&k) && at > now_inst {
                        continue;
                    }
                    let new_since = item.seen_at > checked;
                    let ent = key_sched.entry(k).or_insert((false, at, item.ts_us));
                    if new_since {
                        ent.0 = true;
                    }
                    if at < ent.1 {
                        ent.1 = at;
                    }
                    if item.ts_us > ent.2 {
                        ent.2 = item.ts_us;
                    }
                }
            }
            let mut targets: Vec<(String, bool, Instant, i64)> = key_sched
                .into_iter()
                .map(|(k, (n, at, ts))| (k, n, at, ts))
                .collect();
            targets.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| a.2.cmp(&b.2))
                    .then_with(|| b.3.cmp(&a.3))
            });
            let picked: Vec<String> = targets
                .into_iter()
                .take(MAX_MARKS_PER_POLL)
                .map(|(k, _, _, _)| k)
                .collect();
            (picked, m_last_id, d_last_id)
        };

        // 5) Fetch read marks concurrently (bounded to 4 workers)
        if !mark_targets.is_empty() {
            let workers = mark_targets.len().min(MAX_CONCURRENT_POLL_WORKERS);
            let next_idx = AtomicUsize::new(0);
            let abort = AtomicBool::new(false);
            let first_err: Mutex<Option<SlackApiErr>> = Mutex::new(None);
            let run_mark_worker = || {
                loop {
                    if abort.load(Ordering::Relaxed) {
                        break;
                    }
                    let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                    let Some(key) = mark_targets.get(idx) else {
                        break;
                    };
                    let mark_res = if let Some((ch, thr)) = key.split_once(':') {
                        let opt = match slack_get_optional(
                            token,
                            "conversations.replies",
                            &[("channel", ch), ("ts", thr), ("limit", "1")],
                        ) {
                            Ok(v) => v,
                            Err(err) => {
                                abort.store(true, Ordering::Relaxed);
                                let mut slot = first_err.lock().unwrap_or_else(|e| e.into_inner());
                                if slot.is_none() || matches!(err, SlackApiErr::Auth(_)) {
                                    *slot = Some(err);
                                }
                                break;
                            }
                        };
                        opt.and_then(|v| {
                            v.get("messages")?
                                .as_array()?
                                .iter()
                                .find(|m| m.get("ts").and_then(Value::as_str) == Some(thr))
                                .and_then(|m| m.get("last_read").and_then(Value::as_str))
                                .and_then(parse_slack_ts_us)
                        })
                    } else {
                        let opt = match slack_get_optional(
                            token,
                            "conversations.info",
                            &[("channel", key.as_str())],
                        ) {
                            Ok(v) => v,
                            Err(err) => {
                                abort.store(true, Ordering::Relaxed);
                                let mut slot = first_err.lock().unwrap_or_else(|e| e.into_inner());
                                if slot.is_none() || matches!(err, SlackApiErr::Auth(_)) {
                                    *slot = Some(err);
                                }
                                break;
                            }
                        };
                        opt.and_then(|v| {
                            v.get("channel")?
                                .get("last_read")
                                .and_then(Value::as_str)
                                .and_then(parse_slack_ts_us)
                        })
                    };
                    if !self.is_still_active(token) {
                        abort.store(true, Ordering::Relaxed);
                        let mut slot = first_err.lock().unwrap_or_else(|e| e.into_inner());
                        if slot.is_none() {
                            *slot = Some(SlackApiErr::Network);
                        }
                        break;
                    }
                    let checked_now = Instant::now();
                    let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    g.checked_at.insert(key.clone(), checked_now);
                    match mark_res {
                        Some(m_us) => {
                            g.last_read.insert(key.clone(), m_us);
                            g.no_mark.remove(key);
                        }
                        None => {
                            g.last_read.remove(key);
                            g.no_mark.insert(key.clone());
                        }
                    }
                }
            };
            if workers <= 1 {
                run_mark_worker();
            } else {
                std::thread::scope(|s| {
                    for _ in 1..workers {
                        s.spawn(run_mark_worker);
                    }
                    run_mark_worker();
                });
            }
            if let Some(err) = first_err.into_inner().unwrap_or_else(|e| e.into_inner()) {
                return Err(err);
            }
        }

        // 6) Prune marks to active items, compute unread projection & optional toast
        let (live, _) = self.cfg.get_cached();
        let (_, _, toast_wanted) = slack_widget_flags(&live);
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut live_keys = HashSet::new();
        for it in g.items.values() {
            live_keys.insert(it.mark_key.clone());
            live_keys.insert(it.channel.clone());
        }
        g.last_read.retain(|k, _| live_keys.contains(k));
        g.checked_at.retain(|k, _| live_keys.contains(k));
        g.no_mark.retain(|k| live_keys.contains(k));

        let mut unread_items: Vec<CachedItem> = g
            .items
            .values()
            .filter(|it| compute_unread(&g, it) == Some(true))
            .cloned()
            .collect();
        unread_items.sort_by_key(|item| std::cmp::Reverse(item.ts_us));

        let capped = (m_matches.len() >= SEARCH_COUNT
            && m_last_id
                .as_deref()
                .and_then(|id| g.items.get(id))
                .is_some_and(|it| compute_unread(&g, it) == Some(true)))
            || (d_matches.len() >= SEARCH_COUNT
                && d_last_id
                    .as_deref()
                    .and_then(|id| g.items.get(id))
                    .is_some_and(|it| compute_unread(&g, it) == Some(true)));

        let sender_of = |it: &CachedItem, people: &HashMap<String, Option<String>>| -> String {
            it.user_id
                .as_deref()
                .and_then(|u| people.get(u).and_then(|n| n.clone()))
                .or_else(|| it.username.clone())
                .unwrap_or_else(|| "…".to_string())
        };

        let views: Vec<SlackItemView> = unread_items
            .iter()
            .take(MAX_PHONE_ITEMS)
            .map(|it| {
                let sender = sender_of(it, &g.people);
                let conversation = if it.is_im {
                    sender.clone()
                } else {
                    it.conversation_raw
                        .clone()
                        .unwrap_or_else(|| "…".to_string())
                };
                SlackItemView {
                    kind: it.kind.clone(),
                    sender,
                    conversation,
                    at: it.at,
                    text: it.text.clone(),
                }
            })
            .collect();

        let toast_payload = if !toast_wanted {
            g.toast_baseline_us = None;
            g.toasted.clear();
            None
        } else {
            let slack_now_us = slack_now_ms * 1000;
            if g.toast_baseline_us.is_none() {
                g.toast_baseline_us = Some(slack_now_us);
                let ids: Vec<String> = g.items.keys().cloned().collect();
                for id in ids {
                    g.toasted.insert(id);
                }
                None
            } else {
                let baseline = g.toast_baseline_us.unwrap();
                let mut fresh: Vec<&CachedItem> = unread_items
                    .iter()
                    .filter(|it| it.ts_us > baseline && !g.toasted.contains(&it.id))
                    .collect();
                fresh.sort_by_key(|it| it.ts_us);

                let toast_res = if fresh.len() == 1 {
                    let it = fresh[0];
                    let sender = sender_of(it, &g.people);
                    let conv = if it.is_im {
                        sender.clone()
                    } else {
                        it.conversation_raw
                            .clone()
                            .unwrap_or_else(|| "…".to_string())
                    };
                    let text = if conv == sender {
                        sender
                    } else {
                        format!("{sender} · {conv}")
                    };
                    Some(json!({ "title": "Slack", "text": text }))
                } else if fresh.len() >= 2 {
                    let mut distinct = Vec::new();
                    for it in &fresh {
                        let s = sender_of(it, &g.people);
                        if !distinct.contains(&s) {
                            distinct.push(s);
                        }
                    }
                    let head = distinct
                        .iter()
                        .take(2)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ");
                    let text = if distinct.len() > 2 {
                        format!("{head} +{}", distinct.len() - 2)
                    } else {
                        head
                    };
                    Some(json!({ "title": format!("Slack ({})", fresh.len()), "text": text }))
                } else {
                    None
                };

                for it in &unread_items {
                    if it.ts_us > baseline {
                        g.toasted.insert(it.id.clone());
                    }
                }
                let day_ago = slack_now_us - 86_400_000_000;
                let current_ids: HashSet<String> = g.items.keys().cloned().collect();
                g.toasted.retain(|id| {
                    let Some((_, ts_part)) = id.split_once(':') else {
                        return false;
                    };
                    let Some(ts_us) = parse_slack_ts_us(ts_part) else {
                        return false;
                    };
                    if ts_us <= baseline {
                        return false;
                    }
                    !(ts_us < day_ago && !current_ids.contains(id))
                });
                toast_res
            }
        };

        let now_ms = now_epoch_ms();
        let snap = SlackSnapshot {
            connected: true,
            error: None,
            updated: Some(now_ms),
            count: unread_items.len(),
            capped,
            items: views,
            checked: Some(now_ms),
        };
        Ok((snap, toast_payload))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_slack_text_group_names_and_timestamps() {
        let mut people = HashMap::new();
        people.insert("U123".to_string(), Some("Alice".to_string()));
        let out = format_slack_text(
            "Hey <@U123> check <#C1|general> <!here> &lt;a&gt; <https://example.com/a|Docs> <https://example.com/b|https://example.com/b>",
            &people,
        )
        .unwrap();
        assert_eq!(out, "Hey @Alice check #general @here <a> Docs example.com");

        assert_eq!(
            clean_group_name("mpdm-alice--bob--carol-1"),
            "alice, bob, carol"
        );
        assert_eq!(
            parse_slack_ts_us("1700000000.000100"),
            Some(1700000000000100)
        );
        assert_eq!(parse_slack_ts_us("bad"), None);
    }
}
