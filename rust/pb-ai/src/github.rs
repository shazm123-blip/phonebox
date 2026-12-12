//! GitHub pull request & notification monitor (`agent/PhoneBox.Agent/GitHubMonitor.cs`).
//!
//! Runs `gh api graphql` + `gh api notifications?per_page=50` on demand (3-minute TTL, non-blocking
//! background refresh when stale, zero wakeups when no enabled page displays a `github` widget).

type GraphQlPullRequests = (Option<String>, Vec<GhPr>, Vec<GhPr>);

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Map, Value};

use crate::http_client::{enabled_widgets, resolve_cli_path, run_command_bounded};
use crate::time_util::{now_epoch_ms, parse_iso_ms};

const REFRESH_INTERVAL: Duration = Duration::from_secs(3 * 60);
const GH_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_GH_STDOUT: usize = 2 * 1024 * 1024;
const MAX_GH_STDERR: usize = 64 * 1024;
const MAX_NOTES: usize = 12;

const GRAPHQL_QUERY: &str = r#"
query {
  viewer {
    login
    pullRequests(states: OPEN, first: 8, orderBy: {field: UPDATED_AT, direction: DESC}) {
      nodes {
        number title isDraft reviewDecision updatedAt
        repository { nameWithOwner }
        commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
      }
    }
  }
  search(query: "is:pr is:open archived:false review-requested:@me", type: ISSUE, first: 8) {
    nodes {
      ... on PullRequest { number title isDraft updatedAt author { login } repository { nameWithOwner } }
    }
  }
}
"#;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhPr {
    pub repo: String,
    pub number: i32,
    pub title: String,
    pub author: Option<String>,
    pub draft: bool,
    pub review: Option<String>,
    pub ci: Option<String>,
    pub updated: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhNote {
    pub repo: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub reason: Option<String>,
    pub number: i32,
    pub updated: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhSnapshot {
    pub user: Option<String>,
    pub notifications: i32,
    pub review_requests: Vec<GhPr>,
    pub my_prs: Vec<GhPr>,
    pub updated_at: Option<i64>,
    pub error: Option<String>,
    pub notification_items: Vec<GhNote>,
}

impl GhSnapshot {
    fn empty_with_error(err: String) -> Self {
        Self {
            user: None,
            notifications: 0,
            review_requests: Vec::new(),
            my_prs: Vec::new(),
            updated_at: None,
            error: Some(err),
            notification_items: Vec::new(),
        }
    }
}

/// True when any enabled page (including Smart Stack children) contains a `github` widget.
pub fn github_wanted_by(cfg: &Map<String, Value>) -> bool {
    enabled_widgets(cfg).iter().any(|w| w.wtype == "github")
}

/// True when any enabled page contains a `github` widget with `options.notifications == true`.
pub fn notes_wanted_by(cfg: &Map<String, Value>) -> bool {
    enabled_widgets(cfg)
        .iter()
        .any(|w| w.wtype == "github" && w.opt_bool("notifications") == Some(true))
}

/// Parses `gh api graphql` JSON output into `(user, my_prs, review_requests)`.
pub fn parse_graphql(json: &str) -> Result<GraphQlPullRequests, String> {
    let doc: Value =
        serde_json::from_str(json).map_err(|e| format!("invalid graphql JSON: {e}"))?;
    let data = doc
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(|| "missing data in graphql response".to_string())?;
    let viewer = data
        .get("viewer")
        .and_then(Value::as_object)
        .ok_or_else(|| "missing viewer in graphql response".to_string())?;
    let user = viewer
        .get("login")
        .and_then(Value::as_str)
        .map(str::to_string);

    let mut mine = Vec::new();
    if let Some(nodes) = viewer
        .get("pullRequests")
        .and_then(|p| p.get("nodes"))
        .and_then(Value::as_array)
    {
        for n in nodes {
            let ci = n
                .get("commits")
                .and_then(|c| c.get("nodes"))
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(|c0| c0.get("commit"))
                .and_then(|cm| cm.get("statusCheckRollup"))
                .and_then(|r| r.get("state"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let review = n
                .get("reviewDecision")
                .and_then(Value::as_str)
                .map(str::to_string);
            if let Some(pr) = parse_pr(n, None, ci, review) {
                mine.push(pr);
            }
        }
    }

    let mut reviews = Vec::new();
    if let Some(nodes) = data
        .get("search")
        .and_then(|s| s.get("nodes"))
        .and_then(Value::as_array)
    {
        for n in nodes {
            if n.get("number").is_none() {
                continue;
            }
            let author = n
                .get("author")
                .and_then(|a| a.get("login"))
                .and_then(Value::as_str)
                .map(str::to_string);
            if let Some(pr) = parse_pr(n, author, None, None) {
                reviews.push(pr);
            }
        }
    }

    Ok((user, mine, reviews))
}

fn parse_pr(
    n: &Value,
    author: Option<String>,
    ci: Option<String>,
    review: Option<String>,
) -> Option<GhPr> {
    let number = n.get("number").and_then(Value::as_i64)? as i32;
    let repo = n
        .get("repository")
        .and_then(|r| r.get("nameWithOwner"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let title = n
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let draft = n.get("isDraft").and_then(Value::as_bool).unwrap_or(false);
    let updated = n
        .get("updatedAt")
        .and_then(Value::as_str)
        .and_then(parse_iso_ms)
        .unwrap_or(0);
    Some(GhPr {
        repo,
        number,
        title,
        author,
        draft,
        review,
        ci,
        updated,
    })
}

/// Parses `gh api notifications?per_page=50` JSON output into `(count, items)`.
pub fn parse_notifications(json: &str, with_notes: bool) -> (i32, Vec<GhNote>) {
    let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(json) else {
        return (0, Vec::new());
    };
    let count = arr.len() as i32;
    if !with_notes {
        return (count, Vec::new());
    }
    let mut notes = Vec::new();
    for n in arr {
        if notes.len() >= MAX_NOTES {
            break;
        }
        let Some(subj) = n.get("subject").and_then(Value::as_object) else {
            continue;
        };
        let repo = n
            .get("repository")
            .and_then(|r| r.get("full_name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let kind = subj
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let title = subj
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let url = subj.get("url").and_then(Value::as_str).unwrap_or("");
        let tail = url.rsplit('/').next().unwrap_or("");
        let number = if kind == "PullRequest" || kind == "Issue" {
            tail.parse::<i32>().unwrap_or(0)
        } else {
            0
        };
        let reason = n.get("reason").and_then(Value::as_str).map(str::to_string);
        let updated = n
            .get("updated_at")
            .and_then(Value::as_str)
            .and_then(parse_iso_ms)
            .unwrap_or(0);
        notes.push(GhNote {
            repo,
            title,
            kind,
            reason,
            number,
            updated,
        });
    }
    (count, notes)
}

fn run_gh(args: &[&str]) -> Result<String, String> {
    let exe = resolve_cli_path("gh").ok_or_else(|| "gh CLI is not installed".to_string())?;
    let out = run_command_bounded(&exe, args, GH_TIMEOUT, MAX_GH_STDOUT, MAX_GH_STDERR)?;
    if out.exit_code != 0 {
        let first_line = out
            .stderr
            .trim()
            .lines()
            .next()
            .unwrap_or("gh failed")
            .trim();
        return Err(format!("gh: {first_line}"));
    }
    Ok(out.stdout)
}

fn fetch_live(with_notes: bool) -> Result<GhSnapshot, String> {
    let query_arg = format!("query={GRAPHQL_QUERY}");
    let gql_out = run_gh(&["api", "graphql", "-f", &query_arg])?;
    let (user, mine, reviews) = parse_graphql(&gql_out)?;
    let (notifications, notification_items) = match run_gh(&["api", "notifications?per_page=50"]) {
        Ok(raw) => parse_notifications(&raw, with_notes),
        Err(_) => (0, Vec::new()),
    };
    Ok(GhSnapshot {
        user,
        notifications,
        review_requests: reviews,
        my_prs: mine,
        updated_at: Some(now_epoch_ms()),
        error: None,
        notification_items,
    })
}

struct GhState {
    snap: Option<GhSnapshot>,
    next_refresh: Option<Instant>,
    fetched_with_notes: bool,
    in_flight: bool,
}

/// Demand-cached GitHub monitor (`GitHubMonitor.cs`).
pub struct GitHubMonitor {
    config: Arc<pb_config::ConfigStore>,
    state: Mutex<GhState>,
    on_update: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl GitHubMonitor {
    pub fn new(config: Arc<pb_config::ConfigStore>) -> Arc<Self> {
        Arc::new(Self {
            config,
            state: Mutex::new(GhState {
                snap: None,
                next_refresh: None,
                fetched_with_notes: false,
                in_flight: false,
            }),
            on_update: Mutex::new(None),
        })
    }

    pub fn set_on_update(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut g) = self.on_update.lock() {
            *g = Some(cb);
        }
    }

    /// Triggers an immediate background refresh on the next `snapshot()` or right now if enabled.
    pub fn on_manual_refresh(self: &Arc<Self>) {
        let (cfg, _) = self.config.get_cached();
        let wanted = github_wanted_by(&cfg);
        let with_notes = notes_wanted_by(&cfg);
        if let Ok(mut g) = self.state.lock() {
            g.next_refresh = None;
            if !wanted {
                return;
            }
            if g.in_flight {
                return;
            }
            g.in_flight = true;
        }
        self.spawn_refresh(with_notes);
    }

    /// Kicks off an initial non-blocking fetch at startup only when a `github` widget is enabled.
    pub fn warm_if_enabled(self: &Arc<Self>) {
        let _ = self.snapshot();
    }

    /// Returns the last snapshot (stripping `notificationItems` whenever no widget asks for them)
    /// and starts a non-blocking background refresh when stale.
    pub fn snapshot(self: &Arc<Self>) -> Option<GhSnapshot> {
        let (cfg, _) = self.config.get_cached();
        if !github_wanted_by(&cfg) {
            return None;
        }
        let with_notes = notes_wanted_by(&cfg);
        let now = Instant::now();
        let (out, should_fetch) = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let notes_turned_on = with_notes && !g.fetched_with_notes;
            let stale = notes_turned_on || g.next_refresh.is_none_or(|t| now >= t);
            let trigger = stale && !g.in_flight;
            if trigger {
                g.in_flight = true;
            }
            let snap = g.snap.clone().map(|mut s| {
                if !with_notes && !s.notification_items.is_empty() {
                    s.notification_items.clear();
                }
                s
            });
            (snap, trigger)
        };
        if should_fetch {
            self.spawn_refresh(with_notes);
        }
        out
    }

    fn spawn_refresh(self: &Arc<Self>, with_notes: bool) {
        let me = Arc::clone(self);
        thread::spawn(move || {
            let res = fetch_live(with_notes);
            let changed = {
                let mut g = me.state.lock().unwrap_or_else(|e| e.into_inner());
                g.in_flight = false;
                g.next_refresh = Some(Instant::now() + REFRESH_INTERVAL);
                let prev = g.snap.clone();
                match res {
                    Ok(snap) => {
                        g.fetched_with_notes = with_notes;
                        g.snap = Some(snap);
                    }
                    Err(err) => {
                        let next = match g.snap.take() {
                            Some(mut s) => {
                                s.error = Some(err);
                                s
                            }
                            None => GhSnapshot::empty_with_error(err),
                        };
                        g.snap = Some(next);
                    }
                }
                g.snap != prev
            };
            if changed
                && let Ok(cb_guard) = me.on_update.lock()
                && let Some(ref cb) = *cb_guard
            {
                cb();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_graphql_prs_reviews_and_ci_state() {
        let raw = r#"{
            "data": {
                "viewer": {
                    "login": "octocat",
                    "pullRequests": {
                        "nodes": [
                            {
                                "number": 42,
                                "title": "Add Rust GitHub monitor",
                                "isDraft": false,
                                "reviewDecision": "APPROVED",
                                "updatedAt": "2026-12-12T05:00:00Z",
                                "repository": { "nameWithOwner": "org/phonebox" },
                                "commits": { "nodes": [ { "commit": { "statusCheckRollup": { "state": "SUCCESS" } } } ] }
                            }
                        ]
                    }
                },
                "search": {
                    "nodes": [
                        {
                            "number": 7,
                            "title": "Fix iOS SSE",
                            "isDraft": true,
                            "updatedAt": "2026-12-12T04:00:00Z",
                            "author": { "login": "alice" },
                            "repository": { "nameWithOwner": "org/phonebox" }
                        },
                        {}
                    ]
                }
            }
        }"#;
        let (user, mine, reviews) = parse_graphql(raw).unwrap();
        assert_eq!(user.as_deref(), Some("octocat"));
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].repo, "org/phonebox");
        assert_eq!(mine[0].number, 42);
        assert_eq!(mine[0].ci.as_deref(), Some("SUCCESS"));
        assert_eq!(mine[0].review.as_deref(), Some("APPROVED"));
        assert!(!mine[0].draft);

        assert_eq!(reviews.len(), 1);
        assert_eq!(reviews[0].number, 7);
        assert_eq!(reviews[0].author.as_deref(), Some("alice"));
        assert!(reviews[0].draft);
    }

    #[test]
    fn parses_notifications_and_honors_privacy_flag() {
        let raw = r#"[
            {
                "reason": "review_requested",
                "updated_at": "2026-12-12T05:10:00Z",
                "repository": { "full_name": "org/private-repo" },
                "subject": { "title": "Secret PR", "type": "PullRequest", "url": "https://api.github.com/repos/org/private-repo/pulls/99" }
            },
            {
                "reason": "release",
                "updated_at": "2026-12-12T04:10:00Z",
                "repository": { "full_name": "org/pub" },
                "subject": { "title": "v1.0", "type": "Release", "url": "https://api.github.com/repos/org/pub/releases/123" }
            }
        ]"#;
        let (count_only, items_off) = parse_notifications(raw, false);
        assert_eq!(count_only, 2);
        assert!(items_off.is_empty());

        let (count_on, items_on) = parse_notifications(raw, true);
        assert_eq!(count_on, 2);
        assert_eq!(items_on.len(), 2);
        assert_eq!(items_on[0].number, 99);
        assert_eq!(items_on[0].kind, "PullRequest");
        assert_eq!(items_on[1].number, 0); // Release has no PR/Issue number

        let cfg = json!({
            "pages": [{
                "enabled": true,
                "widgets": [{ "type": "github", "options": { "notifications": false } }]
            }]
        });
        assert!(github_wanted_by(cfg.as_object().unwrap()));
        assert!(!notes_wanted_by(cfg.as_object().unwrap()));
    }
}
