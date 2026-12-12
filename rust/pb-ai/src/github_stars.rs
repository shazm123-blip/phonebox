//! Public repository star count tracker (`agent/PhoneBox.Agent/GitHubStars.cs`).
//!
//! Reads up to 8 public repositories listed by enabled `github-stars` widgets from `api.github.com`,
//! keeping 15 days of local-day counts in `github-stars.json` for `today` / `week` / `weekDays` deltas.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use serde::Serialize;
use serde_json::{Map, Value, json};
use time::Date;

use crate::http_client::{
    HttpError, HttpResponse, enabled_widgets, http_get, local_today, resolve_cli_path,
    run_command_bounded, write_atomic_private,
};
use crate::time_util::now_epoch_ms;

pub const MAX_REPOS: usize = 8;
const INTERVAL_MS: i64 = 20 * 60 * 1000;
const FIRST_RETRY_MS: i64 = 60 * 1000;
const RATE_LIMITED_WAIT_MS: i64 = 15 * 60 * 1000;
const MAX_WAIT_MS: i64 = 60 * 60 * 1000;
const MAX_BODY_BYTES: usize = 256 * 1024;
const HISTORY_DAYS: i64 = 15;
const HISTORY_REPOS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubStarsRepo {
    pub repo: String,
    pub stars: Option<i32>,
    pub today: Option<i32>,
    pub week: Option<i32>,
    pub week_days: Option<i32>,
    pub error: Option<String>,
    pub updated: Option<i64>,
}

/// Normalizes `owner/name` (also accepting `https://github.com/owner/name(.git)`).
pub fn normalize_repo(text: &str) -> Option<String> {
    let mut s = text.trim();
    for prefix in ["https://github.com/", "http://github.com/", "github.com/"] {
        if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
            s = &s[prefix.len()..];
            break;
        }
    }
    s = s.trim_end_matches('/');
    if s.len() >= 4 && s[s.len() - 4..].eq_ignore_ascii_case(".git") {
        s = &s[..s.len() - 4];
    }
    let (owner, name) = s.split_once('/')?;
    if name.contains('/') {
        return None;
    }
    if owner.is_empty() || owner.len() > 39 || name.is_empty() || name.len() > 100 {
        return None;
    }
    if name == "." || name == ".." {
        return None;
    }
    let ob = owner.as_bytes();
    if !ob[0].is_ascii_alphanumeric() || !ob[ob.len() - 1].is_ascii_alphanumeric() {
        return None;
    }
    let mut prev_hyphen = false;
    for &b in ob {
        if b == b'-' {
            if prev_hyphen {
                return None;
            }
            prev_hyphen = true;
        } else if b.is_ascii_alphanumeric() {
            prev_hyphen = false;
        } else {
            return None;
        }
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
    {
        return None;
    }
    Some(format!("{owner}/{name}"))
}

/// Returns `(read_list, too_many_list)` across enabled `github-stars` widgets.
pub fn wanted_repos(cfg: &Map<String, Value>) -> (Vec<String>, Vec<String>) {
    let mut all = Vec::new();
    let mut seen = HashSet::new();
    for w in enabled_widgets(cfg) {
        if w.wtype != "github-stars" {
            continue;
        }
        let Some(arr) = w.opt("repos").and_then(Value::as_array) else {
            continue;
        };
        for item in arr {
            if let Some(raw) = item.as_str()
                && let Some(repo) = normalize_repo(raw)
                && seen.insert(repo.to_ascii_lowercase())
            {
                all.push(repo);
            }
        }
    }
    if all.len() <= MAX_REPOS {
        (all, Vec::new())
    } else {
        let too_many = all.split_off(MAX_REPOS);
        (all, too_many)
    }
}

#[derive(Debug, Clone)]
struct RepoEntry {
    stars: Option<i32>,
    error: Option<String>,
    updated: Option<i64>,
    next_at_ms: i64,
    failures: u32,
}

impl RepoEntry {
    fn new() -> Self {
        Self {
            stars: None,
            error: None,
            updated: None,
            next_at_ms: 0,
            failures: 0,
        }
    }
}

#[derive(Default)]
struct StarsState {
    repos: HashMap<String, RepoEntry>,
    history: Option<HashMap<String, BTreeMap<Date, i32>>>,
    blocked_until_ms: i64,
    in_flight: bool,
}

/// Demand-cached GitHub Stars tracker (`GET /api/github-stars`).
pub struct GitHubStarsMonitor {
    config: Arc<pb_config::ConfigStore>,
    history_path: PathBuf,
    state: Mutex<StarsState>,
}

impl GitHubStarsMonitor {
    pub fn new(config: Arc<pb_config::ConfigStore>, history_path: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            config,
            history_path,
            state: Mutex::new(StarsState::default()),
        })
    }

    pub fn snapshot(self: &Arc<Self>) -> Vec<GitHubStarsRepo> {
        let (cfg, _) = self.config.get_cached();
        let (read, too_many) = wanted_repos(&cfg);
        let now_ms = now_epoch_ms();
        let today = local_today();

        let (rows, due) = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let wanted_lc: HashSet<String> = read.iter().map(|r| r.to_ascii_lowercase()).collect();
            g.repos.retain(|k, _| wanted_lc.contains(k));
            if g.history.is_none() {
                g.history = Some(load_history(&self.history_path));
            }
            let history_ref = g.history.as_ref().unwrap();
            let mut out = Vec::with_capacity(read.len() + too_many.len());
            let mut to_poll = Vec::new();

            for repo in &read {
                let key = repo.to_ascii_lowercase();
                if let Some(e) = g.repos.get(&key) {
                    let (day_d, week_d, week_days) = match e.stars {
                        Some(n) => compute_changes(history_ref, &key, today, n),
                        None => (None, None, None),
                    };
                    out.push(GitHubStarsRepo {
                        repo: repo.clone(),
                        stars: e.stars,
                        today: day_d,
                        week: week_d,
                        week_days,
                        error: e.error.clone(),
                        updated: e.updated,
                    });
                    if now_ms >= g.blocked_until_ms && now_ms >= e.next_at_ms {
                        to_poll.push(repo.clone());
                    }
                } else {
                    out.push(GitHubStarsRepo {
                        repo: repo.clone(),
                        stars: None,
                        today: None,
                        week: None,
                        week_days: None,
                        error: None,
                        updated: None,
                    });
                    if now_ms >= g.blocked_until_ms {
                        to_poll.push(repo.clone());
                    }
                }
            }
            for repo in too_many {
                out.push(GitHubStarsRepo {
                    repo,
                    stars: None,
                    today: None,
                    week: None,
                    week_days: None,
                    error: Some("tooMany".to_string()),
                    updated: None,
                });
            }
            let trigger = !to_poll.is_empty() && !g.in_flight;
            if trigger {
                g.in_flight = true;
            }
            (out, if trigger { to_poll } else { Vec::new() })
        };

        if !due.is_empty() {
            let me = Arc::clone(self);
            thread::spawn(move || me.poll_repos(due));
        }
        rows
    }

    fn poll_repos(self: &Arc<Self>, repos: Vec<String>) {
        if !repos.is_empty() {
            let now_ms = now_epoch_ms();
            let initially_blocked = {
                let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                now_ms < g.blocked_until_ms
            };
            if !initially_blocked {
                const MAX_WORKERS: usize = 4;
                let workers = repos.len().min(MAX_WORKERS);
                let next_idx = AtomicUsize::new(0);
                let rate_limited = AtomicBool::new(false);
                let gh_token: OnceLock<Option<String>> = OnceLock::new();
                let run_worker = || {
                    loop {
                        if rate_limited.load(Ordering::Relaxed) {
                            break;
                        }
                        let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                        let Some(repo) = repos.get(idx) else {
                            break;
                        };
                        {
                            let now_check = now_epoch_ms();
                            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                            if now_check < g.blocked_until_ms {
                                rate_limited.store(true, Ordering::Relaxed);
                                break;
                            }
                        }
                        let url = format!("https://api.github.com/repos/{repo}");
                        let mut ans = http_get(
                            &url,
                            &[("Accept", "application/vnd.github+json")],
                            Duration::from_secs(15),
                            MAX_BODY_BYTES,
                        );
                        if let Ok(ref resp) = ans
                            && resp.status >= 500
                            && let Some(token) = gh_token.get_or_init(gh_auth_token).as_deref()
                        {
                            let auth = format!("Bearer {token}");
                            ans = http_get(
                                &url,
                                &[
                                    ("Accept", "application/vnd.github+json"),
                                    ("Authorization", &auth),
                                ],
                                Duration::from_secs(15),
                                MAX_BODY_BYTES,
                            );
                        }
                        let now_after = now_epoch_ms();
                        let today = local_today();
                        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        let key = repo.to_ascii_lowercase();
                        let mut entry = g.repos.remove(&key).unwrap_or_else(RepoEntry::new);
                        let blocked_until = apply_answer(&mut entry, ans, now_after);
                        if let Some(until) = blocked_until {
                            g.blocked_until_ms = g.blocked_until_ms.max(until);
                            rate_limited.store(true, Ordering::Relaxed);
                        }
                        if entry.error.is_none()
                            && let Some(stars) = entry.stars
                        {
                            let hist = g
                                .history
                                .get_or_insert_with(|| load_history(&self.history_path));
                            record_history(hist, &key, today, stars, &self.history_path);
                        }
                        g.repos.insert(key, entry);
                    }
                };
                if workers <= 1 {
                    run_worker();
                } else {
                    thread::scope(|s| {
                        for _ in 1..workers {
                            s.spawn(run_worker);
                        }
                        run_worker();
                    });
                }
            }
        }
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.in_flight = false;
    }
}

fn gh_auth_token() -> Option<String> {
    let exe = resolve_cli_path("gh")?;
    let out =
        run_command_bounded(&exe, &["auth", "token"], Duration::from_secs(5), 4096, 4096).ok()?;
    if out.exit_code != 0 {
        return None;
    }
    let tok = out.stdout.trim();
    (!tok.is_empty()).then(|| tok.to_string())
}

fn apply_answer(
    entry: &mut RepoEntry,
    res: Result<HttpResponse, HttpError>,
    now_ms: i64,
) -> Option<i64> {
    match res {
        Ok(resp) if resp.status == 200 => {
            let Ok(root) = serde_json::from_str::<Value>(&resp.body) else {
                set_backoff(entry, "other", now_ms);
                return None;
            };
            let stars = root
                .get("stargazers_count")
                .and_then(Value::as_i64)
                .filter(|&n| n >= 0 && n <= i32::MAX as i64)
                .map(|n| n as i32);
            let Some(stars) = stars else {
                set_backoff(entry, "other", now_ms);
                return None;
            };
            // Public repositories only (matching GitHubStars.cs:193).
            if root.get("private").and_then(Value::as_bool) != Some(false) {
                entry.stars = None;
                entry.error = Some("notFound".to_string());
                entry.next_at_ms = now_ms + INTERVAL_MS;
                return None;
            }
            entry.stars = Some(stars);
            entry.error = None;
            entry.updated = Some(now_ms);
            entry.failures = 0;
            entry.next_at_ms = now_ms + INTERVAL_MS;
            None
        }
        Ok(resp) if resp.status == 404 => {
            entry.stars = None;
            entry.error = Some("notFound".to_string());
            entry.next_at_ms = now_ms + INTERVAL_MS;
            None
        }
        Ok(resp) if resp.status == 403 || resp.status == 429 => {
            if let Some(until) = rate_limited_until(&resp, now_ms) {
                entry.error = Some("rateLimited".to_string());
                entry.next_at_ms = until;
                return Some(until);
            }
            set_backoff(entry, "other", now_ms);
            None
        }
        Ok(resp) => {
            let kind = if resp.status >= 500 {
                "network"
            } else {
                "other"
            };
            set_backoff(entry, kind, now_ms);
            None
        }
        Err(HttpError::Offline(_)) => {
            set_backoff(entry, "network", now_ms);
            None
        }
        Err(_) => {
            set_backoff(entry, "other", now_ms);
            None
        }
    }
}

fn set_backoff(entry: &mut RepoEntry, err: &str, now_ms: i64) {
    entry.error = Some(err.to_string());
    entry.failures = entry.failures.saturating_add(1);
    let shift = entry.failures.saturating_sub(1).min(10);
    let wait = (FIRST_RETRY_MS << shift).min(INTERVAL_MS);
    entry.next_at_ms = now_ms + wait;
}

fn rate_limited_until(resp: &HttpResponse, now_ms: i64) -> Option<i64> {
    let raw = if let Some(d) = resp.retry_after() {
        Some(now_ms + (d.as_millis() as i64).max(1000))
    } else if resp.header("x-ratelimit-remaining") == Some("0") {
        let reset = resp
            .header("x-ratelimit-reset")
            .and_then(|s| s.parse::<i64>().ok())
            .map(|sec| sec * 1000);
        Some(reset.unwrap_or(now_ms + RATE_LIMITED_WAIT_MS))
    } else if resp.status == 429 {
        Some(now_ms + RATE_LIMITED_WAIT_MS)
    } else {
        None
    }?;
    Some(raw.clamp(now_ms + 1000, now_ms + MAX_WAIT_MS))
}

fn compute_changes(
    history: &HashMap<String, BTreeMap<Date, i32>>,
    key: &str,
    today: Date,
    stars: i32,
) -> (Option<i32>, Option<i32>, Option<i32>) {
    let Some(days) = history.get(key) else {
        return (None, None, None);
    };
    let yesterday = today.previous_day();
    let day_delta = yesterday
        .and_then(|y| days.get(&y))
        .map(|&prev| stars - prev);
    let today_ord = today.to_julian_day();
    let old = days
        .keys()
        .copied()
        .filter(|d| today_ord - d.to_julian_day() >= 7)
        .max();
    match old {
        Some(d) => (
            day_delta,
            Some(stars - days[&d]),
            Some(today_ord - d.to_julian_day()),
        ),
        None => (day_delta, None, None),
    }
}

fn parse_ymd(s: &str) -> Option<Date> {
    let fmt = time::format_description::parse_borrowed::<2>("[year]-[month]-[day]").ok()?;
    Date::parse(s, &fmt).ok()
}

fn format_ymd(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.year(), d.month() as u8, d.day())
}

fn load_history(path: &Path) -> HashMap<String, BTreeMap<Date, i32>> {
    let mut map = HashMap::new();
    let Ok(text) = fs::read_to_string(path) else {
        return map;
    };
    let Ok(root) = serde_json::from_str::<Value>(&text) else {
        return map;
    };
    let Some(repos) = root.get("repos").and_then(Value::as_object) else {
        return map;
    };
    for (name, days_val) in repos.iter().take(HISTORY_REPOS) {
        let Some(norm) = normalize_repo(name) else {
            continue;
        };
        let Some(days_obj) = days_val.as_object() else {
            continue;
        };
        let mut days = BTreeMap::new();
        for (d_str, v) in days_obj.iter().take(HISTORY_DAYS as usize) {
            if let Some(d) = parse_ymd(d_str)
                && let Some(n) = v.as_i64()
                && (0..=i32::MAX as i64).contains(&n)
            {
                days.insert(d, n as i32);
            }
        }
        if !days.is_empty() {
            map.insert(norm.to_ascii_lowercase(), days);
        }
    }
    map
}

fn record_history(
    history: &mut HashMap<String, BTreeMap<Date, i32>>,
    key: &str,
    today: Date,
    stars: i32,
    path: &Path,
) {
    let days = history.entry(key.to_string()).or_default();
    if days.get(&today) == Some(&stars) {
        return;
    }
    days.insert(today, stars);
    let today_ord = today.to_julian_day();
    for map in history.values_mut() {
        map.retain(|d, _| ((today_ord - d.to_julian_day()) as i64) < HISTORY_DAYS);
    }
    history.retain(|_, m| !m.is_empty());
    while history.len() > HISTORY_REPOS {
        if let Some(oldest) = history
            .iter()
            .min_by_key(|(_, m)| m.keys().max().copied())
            .map(|(k, _)| k.clone())
        {
            history.remove(&oldest);
        } else {
            break;
        }
    }
    let mut repos_obj = Map::new();
    for (repo, dmap) in history.iter() {
        let mut dobj = Map::new();
        for (&d, &cnt) in dmap {
            dobj.insert(format_ymd(d), json!(cnt));
        }
        repos_obj.insert(repo.clone(), Value::Object(dobj));
    }
    if let Ok(text) = serde_json::to_string(&json!({ "repos": repos_obj })) {
        let _ = write_atomic_private(path, &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_repo_names_and_computes_deltas() {
        assert_eq!(
            normalize_repo("https://github.com/ersinkoc/phonebox.git"),
            Some("ersinkoc/phonebox".to_string())
        );
        assert_eq!(normalize_repo("bad--owner/repo"), None);
        assert_eq!(normalize_repo("owner/.."), None);
        assert_eq!(normalize_repo("owner/repo/extra"), None);

        let today = parse_ymd("2026-12-12").unwrap();
        let mut hist = HashMap::new();
        let mut days = BTreeMap::new();
        days.insert(parse_ymd("2026-12-04").unwrap(), 100);
        days.insert(parse_ymd("2026-12-11").unwrap(), 115);
        hist.insert("ersinkoc/phonebox".to_string(), days);

        let (day_d, week_d, week_days) = compute_changes(&hist, "ersinkoc/phonebox", today, 120);
        assert_eq!(day_d, Some(5));
        assert_eq!(week_d, Some(20));
        assert_eq!(week_days, Some(8));
    }
}
