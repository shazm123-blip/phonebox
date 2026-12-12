//! Gitea pull requests, CI state & unread notifications monitor (`GiteaConfig.cs`, `GiteaMonitor.cs`).
//! Enforces HTTPS for public hosts (plain HTTP only on loopback/private/local names) and
//! persistent 401 token rejection across widget toggles.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pb_config::ConfigStore;
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::watch;
use url::Url;

use crate::net::{CurlOptions, FetchError, PHONEBOX_UA, curl_fetch, is_local_hostname};

const MAX_HOST: usize = 300;
const MAX_TOKEN: usize = 255;
const MAX_PRS: usize = 8;
const MAX_NOTES: usize = 12;
const MAX_CI: usize = 4;
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const POLL_EVERY: Duration = Duration::from_secs(5 * 60);
const LOOP_TICK: Duration = Duration::from_secs(5);

const REFUSED_MESSAGE: &str = "Gitea refused the access token. Make a new one in Gitea (Settings › Applications) and paste it in Settings › General › Gitea.";

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GiteaPr {
    pub repo: String,
    pub number: i32,
    pub title: String,
    pub author: String,
    pub draft: bool,
    pub ci: Option<String>,
    pub updated: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GiteaNotification {
    pub repo: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub updated: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GiteaSnapshot {
    pub user: Option<String>,
    pub notifications: i32,
    pub review_requests: Vec<GiteaPr>,
    pub my_prs: Vec<GiteaPr>,
    pub updated_at: i64,
    pub error: Option<String>,
    pub notification_items: Vec<GiteaNotification>,
}

struct GiteaState {
    account: Option<String>,
    /// Intentionally persists across Reset() so toggling Gitea off/on never resends a refused token.
    rejected_account: Option<String>,
    failures: u32,
    next_poll: Instant,
    published_account: String,
    published: GiteaSnapshot,
}

impl GiteaState {
    fn new() -> Self {
        Self {
            account: None,
            rejected_account: None,
            failures: 0,
            next_poll: Instant::now(),
            published_account: String::new(),
            published: empty_snapshot(None),
        }
    }

    fn reset(&mut self, account: Option<String>, error: Option<String>) {
        self.account = account.clone();
        self.failures = 0;
        self.next_poll = Instant::now();
        self.published_account = account.unwrap_or_default();
        self.published = empty_snapshot(error);
    }
}

pub struct GiteaMonitor {
    cfg: Arc<ConfigStore>,
    state: Mutex<GiteaState>,
}

fn empty_snapshot(error: Option<String>) -> GiteaSnapshot {
    GiteaSnapshot {
        user: None,
        notifications: 0,
        review_requests: Vec::new(),
        my_prs: Vec::new(),
        updated_at: 0,
        error,
        notification_items: Vec::new(),
    }
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn is_local_or_private_host(host: &str) -> bool {
    let bare = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    if bare.is_empty() {
        return false;
    }
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                let o = v4.octets();
                v4.is_loopback()
                    || o[0] == 10
                    || (o[0] == 172 && (16..=31).contains(&o[1]))
                    || (o[0] == 192 && o[1] == 168)
                    || (o[0] == 100 && (o[1] & 0xC0) == 64)
            }
            IpAddr::V6(v6) => {
                if let Some(v4) = v6.to_ipv4_mapped() {
                    return is_local_or_private_host(&v4.to_string());
                }
                v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00
            }
        };
    }
    bare.eq_ignore_ascii_case("localhost") || is_local_hostname(bare)
}

/// Exact port of `GiteaConfig.CleanHost`.
pub fn clean_host(raw: Option<&str>) -> Option<String> {
    let t = raw?.trim();
    if t.is_empty() || t.len() > MAX_HOST || t.chars().any(char::is_control) {
        return None;
    }
    let u = Url::parse(t).ok()?;
    let scheme = u.scheme();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = u.host_str().filter(|h| !h.is_empty())?;
    if !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
    {
        return None;
    }
    if scheme == "http" && !is_local_or_private_host(host) {
        return None;
    }
    Some(t.trim_end_matches('/').to_string())
}

/// Exact port of `GiteaConfig.SameHost` (scheme + authority case-insensitive, path exact Ordinal).
pub fn same_host(a: Option<&str>, b: Option<&str>) -> bool {
    let (Some(ca), Some(cb)) = (clean_host(a), clean_host(b)) else {
        return false;
    };
    let (Ok(ua), Ok(ub)) = (Url::parse(&ca), Url::parse(&cb)) else {
        return false;
    };
    ua.scheme().eq_ignore_ascii_case(ub.scheme())
        && ua
            .host_str()
            .unwrap_or("")
            .eq_ignore_ascii_case(ub.host_str().unwrap_or(""))
        && ua.port_or_known_default() == ub.port_or_known_default()
        && ua.path().trim_end_matches('/') == ub.path().trim_end_matches('/')
}

pub fn valid_token(tok: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9._~+/=-]{20,255}$").unwrap());
    re.is_match(tok)
}

fn read_gitea_cfg(
    cfg: &serde_json::Map<String, Value>,
) -> (bool, Option<String>, Option<String>, bool) {
    let Some(obj) = cfg.get("gitea").and_then(Value::as_object) else {
        return (false, None, None, false);
    };
    let enabled = obj.get("enabled").and_then(Value::as_bool) == Some(true);
    let raw_host = obj
        .get("host")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let host = clean_host(raw_host);
    let had_raw_host = raw_host.is_some();
    let token = obj
        .get("token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(MAX_TOKEN).collect::<String>());
    (enabled, host, token, had_raw_host)
}

fn gitea_widget_flags(cfg: &serde_json::Map<String, Value>) -> (bool, bool) {
    let mut wanted = false;
    let mut notes = false;
    for w in pb_ai::http_client::enabled_widgets(cfg) {
        if w.wtype == "gitea" {
            wanted = true;
            if w.opt_bool("notifications") == Some(true) {
                notes = true;
            }
        }
    }
    (wanted, notes)
}

fn rate_limit_delay(failures: u32) -> Duration {
    let shift = failures.saturating_sub(1).min(4);
    let mins = (1u64 << shift).min(15);
    Duration::from_secs(mins * 60)
}

fn parse_epoch_ms(s: Option<&str>) -> i64 {
    s.and_then(|v| v.trim().parse::<jiff::Timestamp>().ok())
        .map(|t| t.as_millisecond())
        .unwrap_or(0)
}

fn normalize_ci_state(raw: Option<&str>) -> Option<String> {
    let u = raw?.trim().to_ascii_uppercase();
    match u.as_str() {
        "SUCCESS" | "FAILURE" | "ERROR" | "PENDING" | "WARNING" | "SKIPPED" => Some(u),
        _ => None,
    }
}

fn percent_encode_seg(s: &str) -> String {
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
enum GiteaErr {
    Auth,
    Forbidden,
    NotFound,
    Redirect,
    RateLimited,
    HttpStatus(u16),
    BadJson,
    Network,
    Timeout,
    TurnedOff,
}

impl GiteaErr {
    fn is_auth_or_retry(&self) -> bool {
        matches!(
            self,
            GiteaErr::Auth | GiteaErr::RateLimited | GiteaErr::HttpStatus(_)
        )
    }

    fn message(&self) -> String {
        match self {
            GiteaErr::Auth => REFUSED_MESSAGE.to_string(),
            GiteaErr::Forbidden => {
                "Gitea refused the request. The token may not have the read permission.".to_string()
            }
            GiteaErr::NotFound => {
                "Gitea has no answer at that address. Check the server address in Settings › General › Gitea."
                    .to_string()
            }
            GiteaErr::Redirect => {
                "Gitea sent the request somewhere else. Use the address the server answers on."
                    .to_string()
            }
            GiteaErr::RateLimited => {
                "Gitea is rate limiting requests. The agent will retry automatically.".to_string()
            }
            GiteaErr::HttpStatus(c) => format!("Gitea is temporarily unavailable (HTTP {c})."),
            GiteaErr::BadJson => "Gitea returned an unreadable answer.".to_string(),
            GiteaErr::Network => {
                "Could not reach Gitea. Check the server address and the network, and try again."
                    .to_string()
            }
            GiteaErr::Timeout => "Gitea did not respond in time. Try again later.".to_string(),
            GiteaErr::TurnedOff => "Gitea was turned off while it was being read.".to_string(),
        }
    }
}

fn gitea_get(host: &str, token: &str, path: &str) -> Result<(Value, i64), GiteaErr> {
    let url = format!("{host}{path}");
    let auth = format!("token {token}");
    let headers = [
        ("Authorization", auth.as_str()),
        ("Accept", "application/json"),
    ];
    let mut opts = CurlOptions::get(&url);
    opts.headers = &headers;
    opts.user_agent = PHONEBOX_UA;
    opts.timeout = HTTP_TIMEOUT;
    opts.connect_timeout = HTTP_TIMEOUT;
    opts.max_body_bytes = MAX_BODY_BYTES;
    opts.allow_redirects = None;
    opts.compressed = true;

    let resp = curl_fetch(&opts).map_err(|e| match e {
        FetchError::Timeout => GiteaErr::Timeout,
        _ => GiteaErr::Network,
    })?;
    match resp.status {
        200..=299 => {
            let total = resp
                .header("x-total-count")
                .and_then(|v| v.trim().parse::<i64>().ok())
                .unwrap_or(-1);
            let val: Value = serde_json::from_slice(&resp.body).map_err(|_| GiteaErr::BadJson)?;
            Ok((val, total))
        }
        300..=399 => Err(GiteaErr::Redirect),
        401 => Err(GiteaErr::Auth),
        403 => Err(GiteaErr::Forbidden),
        404 => Err(GiteaErr::NotFound),
        429 => Err(GiteaErr::RateLimited),
        code => Err(GiteaErr::HttpStatus(code)),
    }
}

fn parse_prs(val: &Value) -> Vec<GiteaPr> {
    let mut out = Vec::new();
    let Some(arr) = val.as_array() else {
        return out;
    };
    for item in arr {
        let Some(number) = item
            .get("number")
            .and_then(Value::as_i64)
            .and_then(|n| i32::try_from(n).ok())
        else {
            continue;
        };
        let Some(repo) = item
            .get("repository")
            .and_then(|r| r.get("full_name"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let draft = item
            .get("pull_request")
            .and_then(|p| p.get("draft"))
            .and_then(Value::as_bool)
            == Some(true);
        let author = item
            .get("user")
            .and_then(|u| u.get("login"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let updated = parse_epoch_ms(item.get("updated_at").and_then(Value::as_str));
        out.push(GiteaPr {
            repo: repo.to_string(),
            number,
            title,
            author,
            draft,
            ci: None,
            updated,
        });
        if out.len() >= MAX_PRS {
            break;
        }
    }
    out
}

fn parse_notifications(val: &Value) -> Vec<GiteaNotification> {
    let mut out = Vec::new();
    let Some(arr) = val.as_array() else {
        return out;
    };
    for item in arr.iter().take(MAX_NOTES) {
        let repo = item
            .get("repository")
            .and_then(|r| r.get("full_name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let subj = item.get("subject");
        let title = subj
            .and_then(|s| s.get("title"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let kind = subj
            .and_then(|s| s.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let updated = parse_epoch_ms(item.get("updated_at").and_then(Value::as_str));
        out.push(GiteaNotification {
            repo,
            title,
            kind,
            updated,
        });
    }
    out
}

impl GiteaMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            state: Mutex::new(GiteaState::new()),
        }
    }

    /// `GET /api/gitea` (`Program.cs`).
    pub fn snapshot_json(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let (enabled, host, token, _) = read_gitea_cfg(&live);
        let (wanted, notes_wanted) = gitea_widget_flags(&live);
        let account = format!(
            "{}:{}",
            host.as_deref().unwrap_or(""),
            token.as_deref().unwrap_or("")
        );
        let snap = if !enabled || !wanted {
            empty_snapshot(None)
        } else {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.published_account == account {
                let mut s = g.published.clone();
                if !notes_wanted {
                    s.notification_items.clear();
                }
                s
            } else {
                empty_snapshot(None)
            }
        };
        json!({
            "enabled": enabled,
            "snapshot": snap,
        })
    }

    fn is_still_active(&self, account: &str) -> bool {
        let (live, _) = self.cfg.get_cached();
        let (enabled, h, t, _) = read_gitea_cfg(&live);
        let (wanted, _) = gitea_widget_flags(&live);
        let acc = format!(
            "{}:{}",
            h.as_deref().unwrap_or(""),
            t.as_deref().unwrap_or("")
        );
        enabled && wanted && acc == account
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
        let (enabled, host_opt, token_opt, had_raw_host) = read_gitea_cfg(&live);
        let (wanted, notes_wanted) = gitea_widget_flags(&live);
        if !enabled || !wanted {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.account.is_some() || g.published.error.is_some() || g.published.updated_at > 0 {
                g.reset(None, None);
            }
            return false;
        }
        let account = format!(
            "{}:{}",
            host_opt.as_deref().unwrap_or(""),
            token_opt.as_deref().unwrap_or("")
        );

        if !had_raw_host || token_opt.is_none() {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.reset(
                Some(account),
                Some(
                    "Paste your Gitea server address and access token in Settings › General › Gitea."
                        .to_string(),
                ),
            );
            return false;
        }
        let (Some(host), Some(token)) = (host_opt, token_opt) else {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.reset(
                Some(account),
                Some(
                    "The Gitea address or access token does not look right. See docs/GITEA.md."
                        .to_string(),
                ),
            );
            return false;
        };
        if !valid_token(&token) {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.reset(
                Some(account),
                Some(
                    "The Gitea address or access token does not look right. See docs/GITEA.md."
                        .to_string(),
                ),
            );
            return false;
        }

        let (should_poll, rejected) = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.account.as_deref() != Some(account.as_str()) {
                g.reset(Some(account.clone()), None);
            }
            if g.rejected_account.as_deref() == Some(account.as_str()) {
                if g.published.error.is_none() {
                    g.published.error = Some(REFUSED_MESSAGE.to_string());
                }
                (false, true)
            } else {
                (Instant::now() >= g.next_poll, false)
            }
        };
        if !should_poll {
            return !rejected;
        }

        let me = Arc::clone(self);
        let _ = tokio::task::spawn_blocking(move || {
            me.poll_sync(&host, &token, &account, notes_wanted)
        })
        .await;
        true
    }

    fn poll_sync(&self, host: &str, token: &str, account: &str, notes_wanted: bool) {
        let res = self.poll_sync_inner(host, token, account, notes_wanted);
        let end = Instant::now();
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());

        // Record 401 rejection even if Gitea was turned off mid-poll
        if matches!(res, Err(GiteaErr::Auth)) {
            g.rejected_account = Some(account.to_string());
            if g.account.as_deref() == Some(account) {
                g.reset(Some(account.to_string()), Some(REFUSED_MESSAGE.to_string()));
            }
            return;
        }

        if !self.is_still_active(account) || g.account.as_deref() != Some(account) {
            return;
        }

        match res {
            Ok(snap) => {
                g.failures = 0;
                g.next_poll = end + POLL_EVERY;
                g.published_account = account.to_string();
                g.published = snap;
            }
            Err(err) => {
                g.failures = g.failures.saturating_add(1);
                g.next_poll = end + rate_limit_delay(g.failures);
                let mut prev = if g.published_account == account {
                    g.published.clone()
                } else {
                    empty_snapshot(None)
                };
                prev.error = Some(err.message());
                g.published_account = account.to_string();
                g.published = prev;
            }
        }
    }

    fn poll_sync_inner(
        &self,
        host: &str,
        token: &str,
        account: &str,
        notes_wanted: bool,
    ) -> Result<GiteaSnapshot, GiteaErr> {
        let ensure = || -> Result<(), GiteaErr> {
            if self.is_still_active(account) {
                Ok(())
            } else {
                Err(GiteaErr::TurnedOff)
            }
        };

        ensure()?;
        let (user_val, _) = gitea_get(host, token, "/api/v1/user")?;
        let login = user_val
            .get("login")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        ensure()?;
        let (rev_val, _) = gitea_get(
            host,
            token,
            "/api/v1/repos/issues/search?state=open&type=pulls&review_requested=true&page=1&limit=8",
        )?;
        let mut review_requests = parse_prs(&rev_val);

        let mut my_prs = Vec::new();
        if let Some(ref me_login) = login {
            ensure()?;
            let (mine_val, _) = gitea_get(
                host,
                token,
                "/api/v1/repos/issues/search?state=open&type=pulls&created=true&page=1&limit=8",
            )?;
            my_prs = parse_prs(&mine_val)
                .into_iter()
                .filter(|p| p.author.eq_ignore_ascii_case(me_login))
                .take(MAX_PRS)
                .collect();
        }

        ensure()?;
        let (nc_val, total_hdr) = gitea_get(
            host,
            token,
            "/api/v1/notifications?status-types=unread&page=1&limit=1",
        )?;
        let notifications = if total_hdr >= 0 {
            total_hdr.min(i32::MAX as i64) as i32
        } else {
            nc_val.as_array().map(|a| a.len() as i32).unwrap_or(0)
        };

        let notification_items = if notes_wanted {
            ensure()?;
            let (ni_val, _) = gitea_get(
                host,
                token,
                "/api/v1/notifications?status-types=unread&page=1&limit=12",
            )?;
            parse_notifications(&ni_val)
        } else {
            Vec::new()
        };

        // CI state for newest 4 of my_prs, applied to both my_prs and review_requests
        let mut ci_map: HashMap<(String, i32), Option<String>> = HashMap::new();
        for pr in my_prs.iter().take(MAX_CI) {
            ensure()?;
            let parts: Vec<String> = pr.repo.split('/').take(2).map(percent_encode_seg).collect();
            if parts.len() < 2 {
                continue;
            }
            let repo_path = format!("{}/{}", parts[0], parts[1]);
            let ci = match gitea_get(
                host,
                token,
                &format!("/api/v1/repos/{repo_path}/pulls/{}", pr.number),
            ) {
                Ok((pull_val, _)) => {
                    let sha = pull_val
                        .get("head")
                        .and_then(|h| h.get("sha"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if sha.is_empty() {
                        None
                    } else {
                        ensure()?;
                        match gitea_get(
                            host,
                            token,
                            &format!(
                                "/api/v1/repos/{repo_path}/commits/{}/status",
                                percent_encode_seg(sha)
                            ),
                        ) {
                            Ok((st_val, _)) => {
                                normalize_ci_state(st_val.get("state").and_then(Value::as_str))
                            }
                            Err(e) if e.is_auth_or_retry() => return Err(e),
                            Err(_) => None,
                        }
                    }
                }
                Err(e) if e.is_auth_or_retry() => return Err(e),
                Err(_) => None,
            };
            ci_map.insert((pr.repo.clone(), pr.number), ci);
        }

        for pr in my_prs.iter_mut().chain(review_requests.iter_mut()) {
            if let Some(ci) = ci_map.get(&(pr.repo.clone(), pr.number)) {
                pr.ci = ci.clone();
            }
        }

        Ok(GiteaSnapshot {
            user: login,
            notifications,
            review_requests,
            my_prs,
            updated_at: now_epoch_ms(),
            error: None,
            notification_items,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_gitea_https_for_public_and_same_host_matching() {
        assert_eq!(
            clean_host(Some("https://codeberg.org/")),
            Some("https://codeberg.org".to_string())
        );
        assert_eq!(clean_host(Some("http://codeberg.org")), None);
        assert_eq!(
            clean_host(Some("http://192.168.1.50:3000/git/")),
            Some("http://192.168.1.50:3000/git".to_string())
        );
        assert_eq!(
            clean_host(Some("http://gitea.local:3000")),
            Some("http://gitea.local:3000".to_string())
        );
        assert_eq!(
            clean_host(Some("http://box.ts.net:3000")),
            Some("http://box.ts.net:3000".to_string())
        );
        assert!(same_host(
            Some("HTTPS://Codeberg.org:443/sub/"),
            Some("https://codeberg.org/sub")
        ));
        assert!(!same_host(
            Some("https://codeberg.org/sub"),
            Some("https://codeberg.org/other")
        ));
        assert!(valid_token(&"a".repeat(40)));
        assert!(!valid_token("short"));
    }
}
