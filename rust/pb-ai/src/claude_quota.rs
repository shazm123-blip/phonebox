//! Claude Code active quota poller (`agent/PhoneBox.Agent/QuotaMonitor.cs` Claude section).
//!
//! - Reads OAuth credentials read-only from `~/.claude/.credentials.json` and macOS Keychain
//!   (`"Claude Code-credentials"` or `"Claude Code-credentials-<sha256[..8]>"` for extra folders),
//!   picking whichever expires later without ever refreshing or writing tokens.
//! - Queries `GET https://api.anthropic.com/api/oauth/usage` with shared cache (`claude-quota.json`)
//!   and shared schedule (`claude-quota-schedule.json`) honoring `Retry-After` and 401 refusal cooldown.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::http_client::{
    HttpError, HttpResponse, format_local_hhmm, http_get, macos_keychain_find_generic_password,
    sha256_hex_prefix, write_atomic_private,
};
use crate::quotas::{QuotaLimit, QuotaProvider};
use crate::time_util::parse_iso_ms;

const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const CLAUDE_BETA_HEADER: &str = "oauth-2025-04-20";
const MAX_BODY_BYTES: usize = 256 * 1024;

pub const CLAUDE_HEALTHY_MS: i64 = 180_000;
const CLAUDE_MAX_WAIT_MS: i64 = 3_605_000;
const CLAUDE_TOKEN_MARGIN_MS: i64 = 60_000;
const CLAUDE_OFFLINE_RETRIES: u32 = 3;
const CLAUDE_OFFLINE_RETRY_MS: i64 = 30_000;
const CLAUDE_UNRECOGNIZED_MS: i64 = 900_000;
const CLAUDE_TOKEN_RECHECK_MS: i64 = 60_000;
const CLAUDE_REFUSED_RETRY_MS: i64 = 1_800_000;
const CLAUDE_CACHE_MAX_AGE_MS: i64 = 7 * 24 * 3600 * 1000;

const REFUSED_MESSAGE: &str =
    "Anthropic did not accept the sign-in; it will refresh when Claude Code runs";
const KEYCHAIN_NO_SIGN_IN: &str =
    "Claude Code's Keychain item has no claude.ai sign-in; run claude to sign in";
const NO_CLI_SIGN_IN: &str =
    "No Claude Code sign-in here; Claude Desktop doesn't share its own. Run claude to sign in";
const CHECKING_PREFIX: &str = "Checking Claude usage; next check at ";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeSchedule {
    next_at: i64,
    failures: u32,
    error: Option<String>,
    #[serde(default)]
    refused: Option<String>,
    #[serde(default)]
    refused_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ClaudeResult {
    Ok,
    Limited,
    Refused,
    Offline,
    Unrecognized,
    Failed,
}

/// Computes Claude Code's macOS Keychain service name for a custom `CLAUDE_CONFIG_DIR`.
pub fn keychain_service_for(config_dir: &str) -> String {
    let dir = if config_dir.len() > 1 {
        config_dir.trim_end_matches('/')
    } else {
        config_dir
    };
    format!(
        "Claude Code-credentials-{}",
        sha256_hex_prefix(dir, 8, false)
    )
}

/// Expiry in ms of a credentials JSON with a non-empty `claudeAiOauth.accessToken` (`0` = no expiry).
pub fn sign_in_expiry(json: Option<&str>) -> Option<i64> {
    let text = json?;
    let root: Value = serde_json::from_str(text).ok()?;
    let oauth = root.get("claudeAiOauth")?.as_object()?;
    let tok = oauth.get("accessToken").and_then(Value::as_str)?;
    if tok.is_empty() {
        return None;
    }
    Some(oauth.get("expiresAt").and_then(Value::as_i64).unwrap_or(0))
}

/// Chooses whichever of credentials file vs Keychain expires later (`QuotaMonitor.PickCredentials`).
/// Returns `(picked_json, from_keychain)`.
pub fn pick_credentials(file: Option<&str>, keychain: Option<&str>) -> (Option<String>, bool) {
    let file_exp = sign_in_expiry(file);
    let kc_exp = sign_in_expiry(keychain);
    let Some(kc_e) = kc_exp else {
        let kc_is_obj = keychain
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .is_some_and(|v| v.is_object());
        if file.is_none_or(str::is_empty) && kc_is_obj {
            return (keychain.map(str::to_string), true);
        }
        return (file.map(str::to_string), false);
    };
    let Some(f_e) = file_exp else {
        return (keychain.map(str::to_string), true);
    };
    if f_e == 0 {
        return (file.map(str::to_string), false);
    }
    if kc_e == 0 || kc_e > f_e {
        (keychain.map(str::to_string), true)
    } else {
        (file.map(str::to_string), false)
    }
}

/// Parses Claude OAuth `/api/oauth/usage` JSON into limits (`QuotaMonitor.ParseClaudeLimits`).
pub fn parse_claude_limits(root: &Value) -> Vec<QuotaLimit> {
    let mut list = Vec::new();
    if let Some(limits) = root.get("limits").and_then(Value::as_array) {
        for l in limits {
            let kind = l.get("kind").and_then(Value::as_str);
            let model = l
                .get("scope")
                .and_then(|s| s.get("model"))
                .and_then(|m| m.get("display_name"))
                .and_then(Value::as_str);
            let (label, window) = match kind {
                Some("session") => ("5-hour session".to_string(), Some(5 * 3600)),
                Some("weekly_all") => ("Weekly".to_string(), Some(7 * 86400)),
                Some("weekly_scoped") => (
                    format!("Weekly · {}", model.unwrap_or("model")),
                    Some(7 * 86400),
                ),
                other => (other.unwrap_or("Limit").to_string(), None),
            };
            let pct = l
                .get("percent")
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite())
                .unwrap_or(0.0);
            let resets_at = l
                .get("resets_at")
                .and_then(Value::as_str)
                .and_then(parse_iso_ms);
            let severity = l
                .get("severity")
                .and_then(Value::as_str)
                .unwrap_or("normal")
                .to_string();
            list.push(QuotaLimit {
                label,
                percent: pct,
                resets_at,
                window_sec: window,
                severity,
                reset_description: None,
                delta_percent: None,
                expected_percent: None,
                pace_on_track: None,
            });
        }
    }
    if list.is_empty() {
        for (key, label, window) in [
            ("five_hour", "5-hour session", 18000i64),
            ("seven_day", "Weekly", 604800i64),
        ] {
            if let Some(o) = root.get(key).and_then(Value::as_object) {
                let pct = o
                    .get("utilization")
                    .and_then(Value::as_f64)
                    .filter(|n| n.is_finite())
                    .unwrap_or(0.0);
                let resets_at = o
                    .get("resets_at")
                    .and_then(Value::as_str)
                    .and_then(parse_iso_ms);
                list.push(QuotaLimit {
                    label: label.to_string(),
                    percent: pct,
                    resets_at,
                    window_sec: Some(window),
                    severity: "normal".to_string(),
                    reset_description: None,
                    delta_percent: None,
                    expected_percent: None,
                    pace_on_track: None,
                });
            }
        }
    }
    if list.is_empty()
        && let Some(spend) = root.get("spend").and_then(Value::as_object)
        && spend.get("enabled").and_then(Value::as_bool) != Some(false)
    {
        let used = money_value(spend, "used");
        let limit = money_value(spend, "limit");
        let pct = spend
            .get("percent")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .or_else(|| match (&used, &limit) {
                (Some((u, _)), Some((lim, _))) if *lim > 0.0 => Some(u / lim * 100.0),
                _ => None,
            });
        if let Some(p) = pct {
            let clamped = p.clamp(0.0, 100.0);
            let sev = spend
                .get("severity")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| {
                    if clamped >= 80.0 {
                        "warning".to_string()
                    } else {
                        "normal".to_string()
                    }
                });
            let desc = match (&used, &limit) {
                (Some(uv), Some(lv)) => {
                    Some(format!("{} / {}", format_money(uv), format_money(lv)))
                }
                _ => None,
            };
            list.push(QuotaLimit {
                label: "Monthly spend".to_string(),
                percent: clamped,
                resets_at: None,
                window_sec: None,
                severity: sev,
                reset_description: desc,
                delta_percent: None,
                expected_percent: None,
                pace_on_track: None,
            });
        }
    }
    list
}

fn money_value(parent: &serde_json::Map<String, Value>, key: &str) -> Option<(f64, String)> {
    let o = parent.get(key)?.as_object()?;
    let minor = o.get("amount_minor").and_then(Value::as_i64)?;
    let exp = o
        .get("exponent")
        .and_then(Value::as_i64)
        .unwrap_or(2)
        .clamp(0, 6) as i32;
    let currency = o
        .get("currency")
        .and_then(Value::as_str)
        .unwrap_or("USD")
        .to_string();
    Some((minor as f64 / 10f64.powi(exp), currency))
}

fn format_money((amount, currency): &(f64, String)) -> String {
    let upper = currency.to_ascii_uppercase();
    let sym = match upper.as_str() {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        _ => "",
    };
    if sym.is_empty() {
        format!("{upper} {amount:.2}")
    } else {
        format!("{sym}{amount:.2}")
    }
}

/// Parses `extra_usage` subtitle (`QuotaMonitor.ClaudeExtra`).
pub fn claude_extra(root: &Value) -> Option<String> {
    let x = root.get("extra_usage")?.as_object()?;
    let reached = x.get("spend_limit_reached").and_then(Value::as_bool) == Some(true);
    let enabled = x.get("is_enabled").and_then(Value::as_bool) == Some(true);
    let util = x
        .get("utilization")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .unwrap_or(0.0);
    if reached && enabled {
        Some(format!("Limit reached · Extra usage on · {util:.0}%"))
    } else if reached {
        Some("Limit reached".to_string())
    } else if enabled {
        Some(format!("Extra usage on · {util:.0}%"))
    } else {
        None
    }
}

/// Formats Claude subscription plan label (`QuotaMonitor.PlanLabel`).
pub fn plan_label(sub: Option<&str>, tier: Option<&str>) -> String {
    let s = match sub {
        Some("team") => "Team",
        Some("max") => "Max",
        Some("pro") => "Pro",
        Some("enterprise") => "Enterprise",
        None => "",
        Some(other) => other,
    };
    if let Some(mult) = extract_max_multiplier(tier) {
        let joined = if s.is_empty() {
            format!("Max {mult}")
        } else {
            format!("{s} · Max {mult}")
        };
        return joined;
    }
    if s.is_empty() {
        "Claude".to_string()
    } else {
        s.to_string()
    }
}

fn extract_max_multiplier(tier: Option<&str>) -> Option<String> {
    let t = tier?;
    let idx = t.find("max_")?;
    let rest = &t[idx + 4..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() && rest[digits.len()..].starts_with('x') {
        Some(format!("{digits}x"))
    } else {
        None
    }
}

pub fn claude_delay_ms(ok: bool, failures: u32, retry_after: Option<Duration>) -> i64 {
    if ok {
        return CLAUDE_HEALTHY_MS;
    }
    let exp = failures.clamp(1, 10) - 1;
    let backoff_mins = (1u64 << exp).min(15);
    let backoff_ms = (backoff_mins as i64) * 60_000;
    let Some(wait) = retry_after else {
        return backoff_ms;
    };
    let wait_ms = ((wait.as_secs().min(3600) + 5) as i64) * 1000;
    wait_ms.max(backoff_ms)
}

/// Stateful single-account Claude quota reader (used for both default account and extra folders).
pub struct ClaudeAccountState {
    creds_path: PathBuf,
    keychain_service: Option<String>,
    cache_path: PathBuf,
    schedule_path: PathBuf,
    pub reading: Option<QuotaProvider>,
    next_at_ms: i64,
    failures: u32,
    offline: u32,
    refused: Option<String>,
    refused_at_ms: i64,
    awaiting_token: bool,
    creds_read_at_ms: i64,
    unreadable_streak: u32,
    cache_loaded: bool,
}

impl ClaudeAccountState {
    pub fn new(creds_path: PathBuf, keychain_service: Option<String>, cache_path: PathBuf) -> Self {
        let stem = cache_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("claude-quota");
        let schedule_path = cache_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(format!("{stem}-schedule.json"));
        Self {
            creds_path,
            keychain_service,
            cache_path,
            schedule_path,
            reading: None,
            next_at_ms: 0,
            failures: 0,
            offline: 0,
            refused: None,
            refused_at_ms: 0,
            awaiting_token: false,
            creds_read_at_ms: 0,
            unreadable_streak: 0,
            cache_loaded: false,
        }
    }

    pub fn load_cache_once(&mut self, now_ms: i64) {
        if self.cache_loaded {
            return;
        }
        self.cache_loaded = true;
        if self.reading.is_none() {
            self.reading = read_claude_cache(&self.cache_path, now_ms);
        }
    }

    pub fn is_due(&self, now_ms: i64) -> bool {
        if self.awaiting_token {
            now_ms - self.creds_read_at_ms >= CLAUDE_TOKEN_RECHECK_MS
        } else {
            now_ms >= self.next_at_ms
        }
    }

    pub fn tick_live(&mut self, now_ms: i64) {
        let service = self.keychain_service.clone();
        self.tick_with(
            now_ms,
            || {
                service
                    .as_deref()
                    .and_then(|s| macos_keychain_find_generic_password(s, None))
            },
            |token| {
                let auth = format!("Bearer {token}");
                http_get(
                    USAGE_URL,
                    &[
                        ("Authorization", &auth),
                        ("anthropic-beta", CLAUDE_BETA_HEADER),
                        ("Accept", "application/json"),
                    ],
                    Duration::from_secs(15),
                    MAX_BODY_BYTES,
                )
            },
        );
    }

    pub fn tick_with<K, F>(&mut self, now_ms: i64, read_keychain: K, fetch: F)
    where
        K: FnOnce() -> Option<String>,
        F: FnOnce(&str) -> Result<HttpResponse, HttpError>,
    {
        self.load_cache_once(now_ms);
        if self.next_at_ms - now_ms > CLAUDE_MAX_WAIT_MS {
            self.next_at_ms = now_ms + CLAUDE_MAX_WAIT_MS;
        }
        if self.creds_read_at_ms > now_ms {
            self.creds_read_at_ms = 0;
        }
        if !self.is_due(now_ms) {
            return;
        }
        self.creds_read_at_ms = now_ms;
        let started = Instant::now();

        let file_json = match fs::read_to_string(&self.creds_path) {
            Ok(s) => Some(s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return, // mid-write or transient permission error
        };

        let need_kc = self.keychain_service.is_some()
            && match sign_in_expiry(file_json.as_deref()) {
                None => true,
                Some(exp) if exp > 0 && exp - now_ms < CLAUDE_TOKEN_MARGIN_MS => true,
                _ => false,
            };
        let kc_json = if need_kc { read_keychain() } else { None };
        let (picked, from_keychain) = pick_credentials(file_json.as_deref(), kc_json.as_deref());

        let Some(json) = picked.filter(|s| !s.is_empty()) else {
            self.reading = None;
            self.awaiting_token = false;
            self.next_at_ms = now_ms + CLAUDE_HEALTHY_MS;
            return;
        };

        let parsed: Value = match serde_json::from_str(&json) {
            Ok(v) => v,
            Err(_) => {
                self.unreadable_streak += 1;
                if self.unreadable_streak >= 2 {
                    let plan = self
                        .reading
                        .as_ref()
                        .map(|r| r.plan.clone())
                        .unwrap_or_else(|| "Claude".to_string());
                    self.reading =
                        Some(self.keep(&plan, "The Claude Code sign-in file can't be read"));
                    self.awaiting_token = true;
                }
                return;
            }
        };
        self.unreadable_streak = 0;

        let Some(oauth) = parsed.get("claudeAiOauth").and_then(Value::as_object) else {
            let msg = if from_keychain {
                KEYCHAIN_NO_SIGN_IN
            } else {
                "Not signed in to Claude Code"
            };
            self.reading = Some(self.keep("Claude", msg));
            self.awaiting_token = true;
            return;
        };

        let plan = plan_label(
            oauth.get("subscriptionType").and_then(Value::as_str),
            oauth.get("rateLimitTier").and_then(Value::as_str),
        );
        let token = oauth
            .get("accessToken")
            .and_then(Value::as_str)
            .unwrap_or("");
        let expires = oauth.get("expiresAt").and_then(Value::as_i64).unwrap_or(0);
        let print = if token.is_empty() {
            String::new()
        } else {
            sha256_hex_prefix(token, 16, true)
        };

        let wait_msg = if token.is_empty() {
            Some(NO_CLI_SIGN_IN)
        } else if expires > 0 && expires - now_ms < CLAUDE_TOKEN_MARGIN_MS {
            Some("Token expired; it will refresh when Claude Code runs")
        } else if self.refused.as_deref() == Some(print.as_str())
            && now_ms >= self.refused_at_ms
            && now_ms - self.refused_at_ms < CLAUDE_REFUSED_RETRY_MS
        {
            Some(REFUSED_MESSAGE)
        } else {
            None
        };
        self.awaiting_token = wait_msg.is_some();
        if let Some(msg) = wait_msg {
            self.reading = Some(self.keep(&plan, msg));
            return;
        }

        if now_ms < self.next_at_ms {
            return;
        }
        if self.adopt_shared(&plan, &print, now_ms) || now_ms < self.next_at_ms {
            return;
        }

        let (result, retry_after) = self.apply_fetch(&plan, fetch(token), now_ms);
        let answered_ms = now_ms + started.elapsed().as_millis() as i64;

        let mut next = match result {
            ClaudeResult::Ok => {
                self.failures = 0;
                self.offline = 0;
                now_ms + CLAUDE_HEALTHY_MS
            }
            ClaudeResult::Refused => {
                self.refused = Some(print.clone());
                self.refused_at_ms = now_ms;
                self.awaiting_token = true;
                now_ms + CLAUDE_TOKEN_RECHECK_MS
            }
            ClaudeResult::Offline if self.offline <= CLAUDE_OFFLINE_RETRIES => {
                now_ms + CLAUDE_OFFLINE_RETRY_MS
            }
            ClaudeResult::Unrecognized => {
                self.offline = 0;
                self.failures = self.failures.saturating_add(1);
                now_ms + CLAUDE_UNRECOGNIZED_MS.max(claude_delay_ms(false, self.failures, None))
            }
            _ => {
                if result != ClaudeResult::Offline {
                    self.offline = 0;
                }
                self.failures = self.failures.saturating_add(1);
                let base = if retry_after.is_some() {
                    answered_ms
                } else {
                    now_ms
                };
                let n = base + claude_delay_ms(false, self.failures, retry_after);
                if result == ClaudeResult::Limited {
                    self.reading = Some(self.keep(
                        &plan,
                        &format!(
                            "Anthropic is limiting quota checks; trying again at {}",
                            format_local_hhmm(n)
                        ),
                    ));
                }
                n
            }
        };

        let mut error = self.reading.as_ref().and_then(|r| r.error.clone());
        let mut refused = self.refused.clone();
        let mut refused_at = self.refused_at_ms;
        if let Some(other) = self.read_schedule() {
            if other.next_at > next && other.next_at - answered_ms <= CLAUDE_MAX_WAIT_MS {
                next = other.next_at;
                error = other.error.or(error);
            }
            if let Some(theirs) = other.refused
                && (refused.as_deref() != Some(theirs.as_str()) || other.refused_at > refused_at)
                && answered_ms >= other.refused_at
                && answered_ms - other.refused_at < CLAUDE_REFUSED_RETRY_MS
                && !(result == ClaudeResult::Ok && theirs == print)
            {
                refused = Some(theirs);
                refused_at = other.refused_at;
            }
        }
        self.next_at_ms = next;
        self.save_schedule(&ClaudeSchedule {
            next_at: next,
            failures: self.failures,
            error,
            refused,
            refused_at,
        });
    }

    fn apply_fetch(
        &mut self,
        plan: &str,
        res: Result<HttpResponse, HttpError>,
        now_ms: i64,
    ) -> (ClaudeResult, Option<Duration>) {
        match res {
            Ok(resp) => {
                self.offline = 0;
                if resp.status == 429 || resp.status == 503 {
                    return (
                        ClaudeResult::Limited,
                        Some(resp.retry_after().unwrap_or(Duration::from_secs(5 * 60))),
                    );
                }
                if resp.status == 401 {
                    self.reading = Some(self.keep(plan, REFUSED_MESSAGE));
                    return (ClaudeResult::Refused, None);
                }
                if !(200..300).contains(&resp.status) {
                    self.reading = Some(self.keep(
                        plan,
                        &format!("Could not fetch quota (HTTP {})", resp.status),
                    ));
                    return (ClaudeResult::Failed, None);
                }
                let parsed = serde_json::from_str::<Value>(&resp.body).ok();
                let limits = parsed
                    .as_ref()
                    .filter(|v| v.is_object())
                    .map(parse_claude_limits)
                    .unwrap_or_default();
                let extra = parsed
                    .as_ref()
                    .filter(|v| v.is_object())
                    .and_then(claude_extra);
                if limits.is_empty() {
                    self.reading = Some(self.keep(
                        plan,
                        "Anthropic sent a quota reply this version doesn't recognize",
                    ));
                    return (ClaudeResult::Unrecognized, None);
                }
                let provider = QuotaProvider {
                    id: "claude".to_string(),
                    name: "Claude".to_string(),
                    plan: plan.to_string(),
                    limits,
                    extra,
                    updated_at: Some(now_ms),
                    error: None,
                    codex: None,
                    source: "local".to_string(),
                };
                if let Ok(text) = serde_json::to_string_pretty(&provider) {
                    let _ = write_atomic_private(&self.cache_path, &text);
                }
                self.reading = Some(provider);
                (ClaudeResult::Ok, None)
            }
            Err(HttpError::Offline(msg)) => {
                self.offline = self.offline.saturating_add(1);
                if self.offline > CLAUDE_OFFLINE_RETRIES
                    || !self.reading.as_ref().is_some_and(|r| !r.limits.is_empty())
                {
                    self.reading =
                        Some(self.keep(plan, &format!("Could not reach Anthropic: {msg}")));
                }
                (ClaudeResult::Offline, None)
            }
            Err(e) => {
                self.reading = Some(self.keep(plan, &format!("Could not fetch quota: {e}")));
                (ClaudeResult::Failed, None)
            }
        }
    }

    fn adopt_shared(&mut self, plan: &str, print: &str, now_ms: i64) -> bool {
        if let Some(mut cached) = read_claude_cache(&self.cache_path, now_ms)
            && let Some(at) = cached.updated_at
            && at
                > self
                    .reading
                    .as_ref()
                    .and_then(|r| r.updated_at)
                    .unwrap_or(0)
            && at <= now_ms
        {
            cached.plan = plan.to_string();
            self.reading = Some(cached);
        }
        if let Some(updated) = self.reading.as_ref().and_then(|r| r.updated_at)
            && updated <= now_ms
            && now_ms - updated < CLAUDE_HEALTHY_MS
        {
            self.next_at_ms = self.next_at_ms.max(updated + CLAUDE_HEALTHY_MS);
        }

        let Some(shared) = self.read_schedule() else {
            return false;
        };
        if let Some(ref refused) = shared.refused
            && refused == print
            && now_ms >= shared.refused_at
            && now_ms - shared.refused_at < CLAUDE_REFUSED_RETRY_MS
        {
            self.refused = Some(refused.clone());
            self.refused_at_ms = shared.refused_at;
            self.awaiting_token = true;
            self.reading = Some(self.keep(plan, REFUSED_MESSAGE));
            return true;
        }
        if shared.next_at - now_ms > CLAUDE_MAX_WAIT_MS
            || now_ms - shared.next_at > CLAUDE_MAX_WAIT_MS
        {
            return false;
        }
        self.failures = self.failures.max(shared.failures);
        if shared.next_at <= now_ms {
            return false;
        }
        self.next_at_ms = self.next_at_ms.max(shared.next_at);
        if let Some(err) = shared.error.filter(|e| !e.is_empty()) {
            self.reading = Some(self.keep(plan, &err));
        } else if self.reading.is_none()
            || self.reading.as_ref().is_some_and(|r| {
                r.limits.is_empty()
                    && r.error
                        .as_deref()
                        .is_some_and(|e| e.starts_with(CHECKING_PREFIX))
            })
        {
            self.reading = Some(self.keep(
                plan,
                &format!("{CHECKING_PREFIX}{}", format_local_hhmm(self.next_at_ms)),
            ));
        }
        false
    }

    fn read_schedule(&self) -> Option<ClaudeSchedule> {
        let text = fs::read_to_string(&self.schedule_path).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn save_schedule(&self, sched: &ClaudeSchedule) {
        if let Ok(text) = serde_json::to_string_pretty(sched) {
            let _ = write_atomic_private(&self.schedule_path, &text);
        }
    }

    fn keep(&self, plan: &str, error: &str) -> QuotaProvider {
        if let Some(ref prev) = self.reading
            && !prev.limits.is_empty()
        {
            let mut next = prev.clone();
            next.plan = plan.to_string();
            next.error = Some(error.to_string());
            return next;
        }
        QuotaProvider {
            id: "claude".to_string(),
            name: "Claude".to_string(),
            plan: plan.to_string(),
            limits: Vec::new(),
            extra: None,
            updated_at: None,
            error: Some(error.to_string()),
            codex: None,
            source: "local".to_string(),
        }
    }
}

pub fn read_claude_cache(cache_path: &Path, now_ms: i64) -> Option<QuotaProvider> {
    let text = fs::read_to_string(cache_path).ok()?;
    let mut p: QuotaProvider = serde_json::from_str(&text).ok()?;
    let updated = p.updated_at?;
    if p.id != "claude" || p.limits.is_empty() || now_ms - updated > CLAUDE_CACHE_MAX_AGE_MS {
        return None;
    }
    p.error = None;
    Some(p)
}

/// Manages extra Claude Code credential folders (`config.claude.extraCredentialDirs`).
#[derive(Default)]
pub struct ExtraClaudeTracker {
    accounts: HashMap<String, ClaudeAccountState>,
    pub view: Vec<QuotaProvider>,
}

impl ExtraClaudeTracker {
    pub fn is_any_due(&self, cfg: &serde_json::Map<String, Value>, now_ms: i64) -> bool {
        let entries = parse_extra_dirs(cfg);
        if entries.is_empty() {
            return !self.accounts.is_empty() || !self.view.is_empty();
        }
        if entries.len() != self.accounts.len() {
            return true;
        }
        for (_, dir_str) in entries {
            let expanded = expand_tilde(&dir_str);
            let canonical_key = expanded.to_string_lossy().trim_end_matches('/').to_string();
            match self.accounts.get(&canonical_key) {
                Some(acc) if !acc.is_due(now_ms) => {}
                _ => return true,
            }
        }
        false
    }

    pub fn tick_live(
        &mut self,
        cfg: &serde_json::Map<String, Value>,
        cache_dir: &Path,
        now_ms: i64,
    ) {
        let entries = parse_extra_dirs(cfg);
        if entries.is_empty() {
            self.accounts.clear();
            self.view.clear();
            return;
        }
        let mut keep = HashSet::new();
        let mut out = Vec::new();
        for (label, dir_str) in entries {
            let expanded = expand_tilde(&dir_str);
            let canonical_key = expanded.to_string_lossy().trim_end_matches('/').to_string();
            keep.insert(canonical_key.clone());
            let service = keychain_service_for(&canonical_key);
            let hash = sha256_hex_prefix(&canonical_key, 16, true);
            let acc = self.accounts.entry(canonical_key).or_insert_with(|| {
                ClaudeAccountState::new(
                    expanded.join(".credentials.json"),
                    Some(service),
                    cache_dir.join(format!("claude-quota-{hash}.json")),
                )
            });
            acc.tick_live(now_ms);
            let mut p = acc.reading.clone().unwrap_or_else(|| QuotaProvider {
                id: "claude".to_string(),
                name: "Claude".to_string(),
                plan: String::new(),
                limits: Vec::new(),
                extra: None,
                updated_at: None,
                error: Some("No Claude Code sign-in in this folder".to_string()),
                codex: None,
                source: "local".to_string(),
            });
            p.id = format!("claude@{label}");
            p.name = format!("Claude · {label}");
            out.push(p);
        }
        self.accounts.retain(|k, _| keep.contains(k));
        self.view = out;
    }
}

fn parse_extra_dirs(cfg: &serde_json::Map<String, Value>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Some(arr) = cfg
        .get("claude")
        .and_then(|c| c.get("extraCredentialDirs"))
        .and_then(Value::as_array)
    else {
        return out;
    };
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let label = obj
            .get("label")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let dir = obj
            .get("dir")
            .or_else(|| obj.get("path"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if !label.is_empty() && !dir.is_empty() {
            out.push((label.to_string(), dir.to_string()));
        }
    }
    out
}

fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        pb_config::paths::home_dir().join(rest)
    } else if path == "~" {
        pb_config::paths::home_dir()
    } else {
        PathBuf::from(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn picks_later_expiry_between_file_and_keychain_and_parses_limits() {
        let old = r#"{"claudeAiOauth":{"accessToken":"tok1","expiresAt":1000}}"#;
        let fresh = r#"{"claudeAiOauth":{"accessToken":"tok2","expiresAt":9000}}"#;
        let (picked, from_kc) = pick_credentials(Some(old), Some(fresh));
        assert!(from_kc);
        assert!(picked.unwrap().contains("tok2"));

        assert_eq!(
            plan_label(Some("max"), Some("default_claude_max_5x")),
            "Max · Max 5x"
        );
        assert_eq!(plan_label(Some("pro"), None), "Pro");

        let body = json!({
            "limits": [
                { "kind": "session", "percent": 42, "resets_at": "2026-12-12T10:00:00Z", "severity": "normal" },
                { "kind": "weekly_scoped", "percent": 85, "scope": { "model": { "display_name": "Opus" } }, "severity": "warning" }
            ],
            "extra_usage": { "is_enabled": true, "spend_limit_reached": false, "utilization": 12 }
        });
        let limits = parse_claude_limits(&body);
        assert_eq!(limits.len(), 2);
        assert_eq!(limits[0].label, "5-hour session");
        assert_eq!(limits[1].label, "Weekly · Opus");
        assert_eq!(claude_extra(&body).as_deref(), Some("Extra usage on · 12%"));
    }

    #[test]
    fn active_tick_fetches_caches_and_handles_401_refusal() {
        let dir = std::env::temp_dir().join(format!(
            "pb-claude-q-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let creds = dir.join(".credentials.json");
        let cache = dir.join("claude-quota.json");
        let now = 2_000_000_000_000i64;
        fs::write(
            &creds,
            format!(
                r#"{{"claudeAiOauth":{{"accessToken":"sk-ant-test","subscriptionType":"pro","expiresAt":{}}}}}"#,
                now + 3_600_000
            ),
        )
        .unwrap();

        let mut st = ClaudeAccountState::new(creds.clone(), None, cache.clone());
        st.tick_with(
            now,
            || None,
            |tok| {
                assert_eq!(tok, "sk-ant-test");
                Ok(HttpResponse {
                    status: 200,
                    headers: HashMap::new(),
                    body: r#"{"five_hour":{"utilization":33,"resets_at":"2026-12-12T10:00:00Z"}}"#
                        .to_string(),
                })
            },
        );
        let r = st.reading.as_ref().unwrap();
        assert_eq!(r.plan, "Pro");
        assert_eq!(r.limits.len(), 1);
        assert_eq!(r.limits[0].percent, 33.0);
        assert!(cache.is_file());

        // Next tick after healthy window with 401 keeps previous reading + refusal error
        st.tick_with(
            now + CLAUDE_HEALTHY_MS + 1000,
            || None,
            |_| {
                Ok(HttpResponse {
                    status: 401,
                    headers: HashMap::new(),
                    body: String::new(),
                })
            },
        );
        assert_eq!(
            st.reading.as_ref().unwrap().error.as_deref(),
            Some(REFUSED_MESSAGE)
        );
        assert_eq!(st.reading.as_ref().unwrap().limits.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }
}
