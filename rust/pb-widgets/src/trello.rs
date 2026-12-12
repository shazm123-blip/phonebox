//! Trello open cards monitor (`TrelloConfig.cs`, `TrelloMonitor.cs`).
//! Uses OAuth header auth (`Authorization: OAuth oauth_consumer_key=..., oauth_token=...`),
//! local-midnight bucketing, strict `https://trello.com/c/...` card opening, and 401/403 lockout.

type CardLists = (Vec<TrelloCard>, Vec<TrelloCard>, HashMap<String, String>);

use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jiff::Zoned;
use pb_config::ConfigStore;
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::watch;
use url::Url;

use crate::net::{CurlOptions, FetchError, PHONEBOX_UA, curl_fetch};

const TRELLO_BASE: &str = "https://api.trello.com/1/";
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_CARDS: usize = 200;
const MAX_NAME: usize = 200;
const MAX_LABELS: usize = 6;
const POLL_EVERY: Duration = Duration::from_secs(5 * 60);
const LOOP_TICK: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TrelloLabel {
    pub name: String,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TrelloCard {
    pub id: String,
    pub name: String,
    pub due: Option<i64>,
    pub done: bool,
    pub board: String,
    pub list: String,
    pub labels: Vec<TrelloLabel>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrelloSnapshot {
    pub connected: bool,
    pub error: Option<String>,
    pub updated: Option<i64>,
    pub cards: Vec<TrelloCard>,
    pub checked: Option<i64>,
}

struct TrelloState {
    account: Option<String>,
    rejected: bool,
    failures: u32,
    next_poll: Instant,
    links: HashMap<String, String>,
    dated: Vec<TrelloCard>, // uncapped !done && due.is_some() for rules
    published_account: String,
    published: TrelloSnapshot,
}

impl TrelloState {
    fn new() -> Self {
        Self {
            account: None,
            rejected: false,
            failures: 0,
            next_poll: Instant::now(),
            links: HashMap::new(),
            dated: Vec::new(),
            published_account: String::new(),
            published: empty_snapshot(None),
        }
    }

    fn reset(&mut self, account: Option<String>, error: Option<String>) {
        self.account = account.clone();
        self.rejected = false;
        self.failures = 0;
        self.next_poll = Instant::now();
        self.links.clear();
        self.dated.clear();
        self.published_account = account.unwrap_or_default();
        self.published = empty_snapshot(error);
    }
}

pub struct TrelloMonitor {
    cfg: Arc<ConfigStore>,
    state: Mutex<TrelloState>,
}

fn empty_snapshot(error: Option<String>) -> TrelloSnapshot {
    TrelloSnapshot {
        connected: false,
        error,
        updated: None,
        cards: Vec::new(),
        checked: None,
    }
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn valid_key(k: &str) -> bool {
    k.len() == 32 && k.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn valid_token(t: &str) -> bool {
    (32..=256).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn is_card_id(id: &str) -> bool {
    id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn clean_text(raw: Option<&str>) -> Option<String> {
    let s = raw?;
    let cleaned: String = s
        .split_whitespace()
        .map(|w| w.chars().filter(|c| !c.is_control()).collect::<String>())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.chars().take(MAX_NAME).collect())
    }
}

fn clean_color(raw: Option<&str>) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^[a-z_]{1,16}$").unwrap());
    let s = raw?.trim();
    if re.is_match(s) {
        Some(s.to_string())
    } else {
        None
    }
}

/// Strict allowlist for opening Trello cards (`TrelloMonitor.CardLink`).
pub fn safe_card_link(raw: Option<&str>) -> Option<String> {
    let u = Url::parse(raw?.trim()).ok()?;
    if u.scheme() != "https" {
        return None;
    }
    if u.host_str() != Some("trello.com") {
        return None;
    }
    if u.port().is_some_and(|p| p != 443) {
        return None;
    }
    if !u.username().is_empty() || u.password().is_some() {
        return None;
    }
    if !u.path().starts_with("/c/") {
        return None;
    }
    Some(u.to_string())
}

fn end_of_today_ms() -> i64 {
    let now = Zoned::now();
    let tomorrow = now.date().tomorrow().unwrap_or_else(|_| now.date());
    tomorrow
        .at(0, 0, 0, 0)
        .to_zoned(now.time_zone().clone())
        .map(|z| z.timestamp().as_millisecond())
        .unwrap_or_else(|_| now_epoch_ms() + 86_400_000)
}

fn read_trello_cfg(cfg: &serde_json::Map<String, Value>) -> (bool, Option<String>, Option<String>) {
    let Some(obj) = cfg.get("trello").and_then(Value::as_object) else {
        return (false, None, None);
    };
    let enabled = obj.get("enabled").and_then(Value::as_bool) == Some(true);
    let key = obj
        .get("key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let token = obj
        .get("token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    (enabled, key, token)
}

fn trello_wanted(cfg: &serde_json::Map<String, Value>) -> bool {
    if pb_ai::http_client::enabled_widgets(cfg)
        .into_iter()
        .any(|w| w.wtype == "trello")
    {
        return true;
    }
    cfg.get("rules")
        .and_then(Value::as_array)
        .is_some_and(|rules| {
            rules.iter().any(|r| {
                r.get("enabled").and_then(Value::as_bool) == Some(true)
                    && r.get("when").and_then(Value::as_str) == Some("trello-due")
            })
        })
}

fn any_open_allowed(cfg: &serde_json::Map<String, Value>) -> bool {
    pb_ai::http_client::enabled_widgets(cfg)
        .into_iter()
        .any(|w| w.wtype == "trello" && w.opt_bool("open") == Some(true))
}

pub fn widget_open_allowed(
    cfg: &serde_json::Map<String, Value>,
    page_id: Option<&str>,
    widget_id: Option<&str>,
) -> bool {
    let (Some(pid), Some(wid)) = (
        page_id.map(str::trim).filter(|s| !s.is_empty()),
        widget_id.map(str::trim).filter(|s| !s.is_empty()),
    ) else {
        return false;
    };
    let Some(pages) = cfg.get("pages").and_then(Value::as_array) else {
        return false;
    };
    let Some(page) = pages.iter().find(|p| {
        p.get("enabled").and_then(Value::as_bool) != Some(false)
            && p.get("id").and_then(Value::as_str) == Some(pid)
    }) else {
        return false;
    };
    let Some(widgets) = page.get("widgets").and_then(Value::as_array) else {
        return false;
    };
    for w in widgets {
        let id = w.get("id").and_then(Value::as_str).unwrap_or("");
        let wt = w.get("type").and_then(Value::as_str).unwrap_or("");
        if id == wid && wt == "trello" {
            return w
                .get("options")
                .and_then(|o| o.get("open"))
                .and_then(Value::as_bool)
                == Some(true);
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
                if c_enabled && ctype == "trello" && format!("{id}:{cid}") == wid {
                    return child
                        .get("options")
                        .and_then(|o| o.get("open"))
                        .and_then(Value::as_bool)
                        == Some(true);
                }
            }
        }
    }
    false
}

fn rate_limit_delay(failures: u32) -> Duration {
    let shift = failures.saturating_sub(1).min(4);
    let mins = (1u64 << shift).min(15);
    Duration::from_secs(mins * 60)
}

#[derive(Debug)]
enum TrelloErr {
    Auth,
    RateLimited,
    HttpStatus(u16),
    BadJson,
    Network,
    Timeout,
}

impl TrelloErr {
    fn message(&self) -> String {
        match self {
            TrelloErr::Auth => "Trello refused the API key or token. Make a new token in Settings › General › Trello (tokens can expire).".to_string(),
            TrelloErr::RateLimited => "Trello is rate limiting requests. The agent will retry automatically.".to_string(),
            TrelloErr::HttpStatus(st) => format!("Trello is temporarily unavailable (HTTP {st})."),
            TrelloErr::BadJson => "Trello returned an unreadable response.".to_string(),
            TrelloErr::Network => "Could not reach Trello. Check the internet connection and try again.".to_string(),
            TrelloErr::Timeout => "Trello did not respond in time. Try again later.".to_string(),
        }
    }
}

fn trello_get(key: &str, token: &str, path: &str) -> Result<Value, TrelloErr> {
    let url = format!("{TRELLO_BASE}{path}");
    let auth = format!("OAuth oauth_consumer_key=\"{key}\", oauth_token=\"{token}\"");
    let headers = [("Authorization", auth.as_str())];
    let mut opts = CurlOptions::get(&url);
    opts.headers = &headers;
    opts.user_agent = PHONEBOX_UA;
    opts.timeout = HTTP_TIMEOUT;
    opts.connect_timeout = HTTP_TIMEOUT;
    opts.max_body_bytes = MAX_BODY_BYTES;
    opts.allow_redirects = None;
    opts.compressed = true;

    let resp = curl_fetch(&opts).map_err(|e| match e {
        FetchError::Timeout => TrelloErr::Timeout,
        _ => TrelloErr::Network,
    })?;
    if resp.status == 401 || resp.status == 403 {
        return Err(TrelloErr::Auth);
    }
    if resp.status == 429 {
        return Err(TrelloErr::RateLimited);
    }
    if !(200..300).contains(&resp.status) {
        return Err(TrelloErr::HttpStatus(resp.status));
    }
    serde_json::from_slice(&resp.body).map_err(|_| TrelloErr::BadJson)
}

pub fn shape_trello_cards(cards_val: &Value, boards_val: &Value, end_today_ms: i64) -> CardLists {
    let mut board_names: HashMap<String, String> = HashMap::new();
    let mut list_names: HashMap<String, String> = HashMap::new();
    if let Some(boards) = boards_val.as_array() {
        for b in boards {
            if let Some(bid) = b.get("id").and_then(Value::as_str) {
                board_names.insert(
                    bid.to_string(),
                    clean_text(b.get("name").and_then(Value::as_str))
                        .unwrap_or_else(|| "…".to_string()),
                );
            }
            if let Some(lists) = b.get("lists").and_then(Value::as_array) {
                for l in lists {
                    if let Some(lid) = l.get("id").and_then(Value::as_str) {
                        list_names.insert(
                            lid.to_string(),
                            clean_text(l.get("name").and_then(Value::as_str))
                                .unwrap_or_else(|| "…".to_string()),
                        );
                    }
                }
            }
        }
    }

    let mut raw_cards: Vec<(usize, TrelloCard, Option<String>)> = Vec::new();
    if let Some(cards) = cards_val.as_array() {
        for (idx, c) in cards.iter().enumerate() {
            let Some(id) = c.get("id").and_then(Value::as_str) else {
                continue;
            };
            if !is_card_id(id) {
                continue;
            }
            let Some(board_id) = c.get("idBoard").and_then(Value::as_str) else {
                continue;
            };
            let Some(board_name) = board_names.get(board_id) else {
                continue;
            };
            let list_name = c
                .get("idList")
                .and_then(Value::as_str)
                .and_then(|lid| list_names.get(lid))
                .cloned()
                .unwrap_or_else(|| "…".to_string());
            let name = clean_text(c.get("name").and_then(Value::as_str))
                .unwrap_or_else(|| "…".to_string());
            let due = c
                .get("due")
                .and_then(Value::as_str)
                .and_then(|s| s.trim().parse::<jiff::Timestamp>().ok())
                .map(|t| t.as_millisecond());
            let done = c.get("dueComplete").and_then(Value::as_bool) == Some(true);
            let mut labels = Vec::new();
            if let Some(larr) = c.get("labels").and_then(Value::as_array) {
                for l in larr.iter().take(MAX_LABELS) {
                    labels.push(TrelloLabel {
                        name: clean_text(l.get("name").and_then(Value::as_str)).unwrap_or_default(),
                        color: clean_color(l.get("color").and_then(Value::as_str)),
                    });
                }
            }
            let link = safe_card_link(c.get("shortUrl").and_then(Value::as_str));
            raw_cards.push((
                idx,
                TrelloCard {
                    id: id.to_string(),
                    name,
                    due,
                    done,
                    board: board_name.clone(),
                    list: list_name,
                    labels,
                },
                link,
            ));
        }
    }

    // Order by due asc (None last), preserving Trello order on ties
    raw_cards.sort_by(|a, b| {
        a.1.due
            .unwrap_or(i64::MAX)
            .cmp(&b.1.due.unwrap_or(i64::MAX))
            .then_with(|| a.0.cmp(&b.0))
    });

    let dated: Vec<TrelloCard> = raw_cards
        .iter()
        .filter(|(_, c, _)| !c.done && c.due.is_some())
        .map(|(_, c, _)| c.clone())
        .collect();

    // Prioritize top 200 by bucket, then re-sort kept by due asc + original index
    let mut bucketed: Vec<(u8, usize, usize)> = raw_cards
        .iter()
        .enumerate()
        .map(|(pos, (orig_idx, c, _))| {
            let bucket = if !c.done && c.due.is_some_and(|d| d < end_today_ms) {
                0
            } else if !c.done {
                1
            } else {
                2
            };
            (bucket, pos, *orig_idx)
        })
        .collect();
    bucketed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut kept_positions: Vec<usize> = bucketed
        .into_iter()
        .take(MAX_CARDS)
        .map(|(_, pos, _)| pos)
        .collect();
    kept_positions.sort_unstable();

    let mut kept_cards = Vec::with_capacity(kept_positions.len());
    let mut links = HashMap::new();
    for pos in kept_positions {
        let (_, card, link) = &raw_cards[pos];
        if let Some(u) = link {
            links.insert(card.id.clone(), u.clone());
        }
        kept_cards.push(card.clone());
    }
    (kept_cards, dated, links)
}

fn open_url_on_macos(url: &str) -> Result<(), &'static str> {
    let mut child = Command::new("/usr/bin/open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Could not open it on the computer")?;
    std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
    });
    Ok(())
}

impl TrelloMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            state: Mutex::new(TrelloState::new()),
        }
    }

    /// `GET /api/trello` (`Program.cs:987`).
    pub fn snapshot_json(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let (enabled, key, token) = read_trello_cfg(&live);
        let can_open = any_open_allowed(&live);
        let account = format!(
            "{}:{}",
            key.as_deref().unwrap_or(""),
            token.as_deref().unwrap_or("")
        );
        let snap = if !enabled || !trello_wanted(&live) {
            empty_snapshot(None)
        } else {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.published_account == account {
                g.published.clone()
            } else {
                empty_snapshot(None)
            }
        };
        json!({
            "enabled": enabled,
            "canOpen": can_open,
            "snapshot": snap,
        })
    }

    /// `POST /api/trello/open?id=...&page=...&widget=...` (`Program.cs`).
    pub fn open_card(
        &self,
        id: Option<&str>,
        page_id: Option<&str>,
        widget_id: Option<&str>,
    ) -> Result<(), &'static str> {
        let (live, _) = self.cfg.get_cached();
        if !widget_open_allowed(&live, page_id, widget_id) {
            return Err(
                "Opening cards is off: turn on \"Open cards on the PC\" in the Task board widget's settings",
            );
        }
        let id = id.unwrap_or("").trim();
        let link = {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if id.is_empty() || !g.published.cards.iter().any(|c| c.id == id) {
                None
            } else {
                g.links.get(id).cloned()
            }
        };
        let Some(url) = link else {
            return Err("That card is no longer in the list");
        };
        open_url_on_macos(&url)
    }

    /// Rule helper (`trello-due`): cards due before end of today matching optional board substrings.
    pub fn due(&self, boards: Option<&[String]>) -> Vec<TrelloCard> {
        let cutoff = end_of_today_ms();
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut out: Vec<TrelloCard> = g
            .dated
            .iter()
            .filter(|c| !c.done && c.due.is_some_and(|d| d < cutoff))
            .filter(|c| match boards {
                None | Some([]) => true,
                Some(bs) => bs.iter().any(|b| {
                    c.board
                        .to_ascii_lowercase()
                        .contains(&b.to_ascii_lowercase())
                }),
            })
            .cloned()
            .collect();
        out.sort_by_key(|c| c.due.unwrap_or(i64::MAX));
        out
    }

    fn is_still_active(&self, account: &str) -> bool {
        let (live, _) = self.cfg.get_cached();
        let (enabled, k, t) = read_trello_cfg(&live);
        let acc = format!(
            "{}:{}",
            k.as_deref().unwrap_or(""),
            t.as_deref().unwrap_or("")
        );
        enabled && trello_wanted(&live) && acc == account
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
        let (enabled, key_opt, token_opt) = read_trello_cfg(&live);
        if !enabled || !trello_wanted(&live) {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.account.is_some() || g.published.connected || g.published.error.is_some() {
                g.reset(None, None);
            }
            return false;
        }
        let account = format!(
            "{}:{}",
            key_opt.as_deref().unwrap_or(""),
            token_opt.as_deref().unwrap_or("")
        );
        let (Some(key), Some(token)) = (key_opt, token_opt) else {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.reset(
                Some(account),
                Some(
                    "Paste your Trello API key and token in Settings › General › Trello."
                        .to_string(),
                ),
            );
            return false;
        };
        if !valid_key(&key) || !valid_token(&token) {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.reset(
                Some(account),
                Some(
                    "The Trello API key or token does not look right. See docs/TRELLO.md."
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
            (!g.rejected && Instant::now() >= g.next_poll, g.rejected)
        };
        if !should_poll {
            return !rejected;
        }

        let me = Arc::clone(self);
        let _ = tokio::task::spawn_blocking(move || me.poll_sync(&key, &token, &account)).await;
        true
    }

    fn poll_sync(&self, key: &str, token: &str, account: &str) {
        let res = (|| -> Result<CardLists, TrelloErr> {
            let cards = trello_get(
                key,
                token,
                "members/me/cards?filter=open&fields=name,due,dueComplete,idBoard,idList,labels,shortUrl",
            )?;
            if !self.is_still_active(account) {
                return Err(TrelloErr::Network);
            }
            let boards = trello_get(
                key,
                token,
                "members/me/boards?filter=open&fields=name&lists=open&list_fields=name",
            )?;
            if !self.is_still_active(account) {
                return Err(TrelloErr::Network);
            }
            Ok(shape_trello_cards(&cards, &boards, end_of_today_ms()))
        })();

        if !self.is_still_active(account) {
            return;
        }
        let end = Instant::now();
        let end_ms = now_epoch_ms();
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if g.account.as_deref() != Some(account) {
            return;
        }
        match res {
            Ok((cards, dated, links)) => {
                g.failures = 0;
                g.next_poll = end + POLL_EVERY;
                g.dated = dated;
                g.links = links;
                g.published_account = account.to_string();
                g.published = TrelloSnapshot {
                    connected: true,
                    error: None,
                    updated: Some(end_ms),
                    cards,
                    checked: Some(end_ms),
                };
            }
            Err(TrelloErr::Auth) => {
                g.reset(Some(account.to_string()), Some(TrelloErr::Auth.message()));
                g.rejected = true;
            }
            Err(err) => {
                g.failures = g.failures.saturating_add(1);
                g.next_poll = end + rate_limit_delay(g.failures);
                let mut prev = if g.published_account == account {
                    g.published.clone()
                } else {
                    empty_snapshot(None)
                };
                prev.connected = false;
                prev.error = Some(err.message());
                prev.checked = Some(end_ms);
                g.published_account = account.to_string();
                g.published = prev;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_trello_keys_links_and_shapes_cards() {
        assert!(valid_key("0123456789abcdef0123456789ABCDEF"));
        assert!(!valid_key("short"));
        assert!(valid_token(&"a".repeat(64)));
        assert!(!valid_token("bad-token!"));

        assert_eq!(
            safe_card_link(Some("https://trello.com/c/abc123/my-card")).as_deref(),
            Some("https://trello.com/c/abc123/my-card")
        );
        assert_eq!(safe_card_link(Some("http://trello.com/c/abc123")), None);
        assert_eq!(safe_card_link(Some("https://evil.com/c/abc123")), None);
        assert_eq!(
            safe_card_link(Some("https://user@trello.com/c/abc123")),
            None
        );

        let boards = json!([
            {"id": "b1", "name": "Work", "lists": [{"id": "l1", "name": "Doing"}]}
        ]);
        let cards = json!([
            {"id": "0123456789abcdef01234561", "name": "Later", "due": "2026-12-20T10:00:00Z", "dueComplete": false, "idBoard": "b1", "idList": "l1", "labels": [{"name": "P1", "color": "red"}], "shortUrl": "https://trello.com/c/later"},
            {"id": "0123456789abcdef01234562", "name": "Soon", "due": "2026-12-12T01:00:00Z", "dueComplete": false, "idBoard": "b1", "idList": "l1", "labels": [], "shortUrl": "https://trello.com/c/soon"},
            {"id": "badid", "name": "Skipped", "idBoard": "b1", "idList": "l1"}
        ]);
        let (kept, dated, links) = shape_trello_cards(&cards, &boards, 1_797_120_000_000);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].name, "Soon");
        assert_eq!(kept[1].name, "Later");
        assert_eq!(dated.len(), 2);
        assert_eq!(
            links["0123456789abcdef01234562"],
            "https://trello.com/c/soon"
        );
    }
}
