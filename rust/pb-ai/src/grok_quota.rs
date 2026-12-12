//! Grok CLI quota reader (`agent/PhoneBox.Agent/GrokQuota.cs` & `QuotaMonitor.Grok.cs`).
//!
//! Reads `$GROK_HOME/auth.json` (or `~/.grok/auth.json`) read-only and queries
//! `cli-chat-proxy.grok.com/v1/billing?format=credits` + optional `/v1/settings` plan name.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::http_client::{
    HttpError, HttpResponse, format_local_hhmm, http_get, sha256_hex_prefix,
};
use crate::quotas::{QuotaLimit, QuotaProvider};
use crate::time_util::parse_iso_ms;

pub const BILLING_URL: &str = "https://cli-chat-proxy.grok.com/v1/billing?format=credits";
pub const SETTINGS_URL: &str = "https://cli-chat-proxy.grok.com/v1/settings";
const TOKEN_MARGIN_MS: i64 = 60_000;
const HEALTHY_MS: i64 = 180_000;
const TOKEN_RECHECK_MS: i64 = 60_000;
const REFUSED_RETRY_MS: i64 = 1_800_000;
const OFFLINE_RETRY_MS: i64 = 30_000;
const OFFLINE_RETRIES: u32 = 3;
const UNRECOGNIZED_MS: i64 = 900_000;
const MAX_WAIT_MS: i64 = 3_605_000;
const PLAN_CACHE_MS: i64 = 6 * 3_600_000;
const MAX_BODY_BYTES: usize = 256 * 1024;
const REFUSED_MESSAGE: &str =
    "Grok did not accept the sign-in; it will refresh when Grok runs";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthKind {
    None,
    Expired,
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrokSignIn {
    pub token: String,
    pub plan_fallback: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrokAuth {
    pub kind: AuthKind,
    pub sign_in: Option<GrokSignIn>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GrokReading {
    pub percent: Option<f64>,
    pub resets_at: Option<i64>,
    pub window_sec: Option<i64>,
    pub label: String,
    pub tier: Option<String>,
    pub extra: Option<String>,
    pub has_prepaid: bool,
}

pub fn default_auth_path() -> PathBuf {
    let root = std::env::var("GROK_HOME")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| pb_config::paths::home_dir().join(".grok"));
    root.join("auth.json")
}

/// Parses Grok CLI `auth.json`, preferring `https://auth.x.ai::*` over legacy `https://accounts.x.ai/sign-in`.
pub fn read_auth(json: &str, now_ms: i64) -> GrokAuth {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(json) else {
        return GrokAuth {
            kind: AuthKind::None,
            sign_in: None,
        };
    };
    let mut preferred: Option<(i64, GrokSignIn)> = None;
    let mut legacy: Option<(i64, GrokSignIn)> = None;
    let mut expired = false;

    for (name, val) in &map {
        let Some(entry) = val.as_object() else {
            continue;
        };
        let where_kind = if name.starts_with("https://auth.x.ai::") {
            1
        } else if name == "https://accounts.x.ai/sign-in" {
            2
        } else {
            0
        };
        if where_kind == 0 {
            continue;
        }
        let Some(token) = entry.get("key").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
            continue;
        };
        if rejected_token(token) {
            continue;
        }
        let exp = entry
            .get("expires_at")
            .or_else(|| entry.get("expiresAt"))
            .and_then(Value::as_str)
            .and_then(parse_iso_ms);
        let Some(exp) = exp else {
            continue;
        };
        if exp - now_ms < TOKEN_MARGIN_MS {
            expired = true;
            continue;
        }
        let mode = entry
            .get("auth_mode")
            .or_else(|| entry.get("authMode"))
            .and_then(Value::as_str);
        let plan_fallback = match mode {
            Some(m) if m.eq_ignore_ascii_case("oidc") => "SuperGrok".to_string(),
            Some(m) if !m.trim().is_empty() => m.trim().to_string(),
            _ => "Grok".to_string(),
        };
        let sign_in = GrokSignIn {
            token: token.to_string(),
            plan_fallback,
        };
        if where_kind == 1 {
            if preferred.as_ref().is_none_or(|(e, _)| exp > *e) {
                preferred = Some((exp, sign_in));
            }
        } else if legacy.as_ref().is_none_or(|(e, _)| exp > *e) {
            legacy = Some((exp, sign_in));
        }
    }

    if let Some((_, chosen)) = preferred.or(legacy) {
        GrokAuth {
            kind: AuthKind::Ready,
            sign_in: Some(chosen),
        }
    } else {
        GrokAuth {
            kind: if expired {
                AuthKind::Expired
            } else {
                AuthKind::None
            },
            sign_in: None,
        }
    }
}

fn rejected_token(token: &str) -> bool {
    token.starts_with("xai-")
        || token.to_ascii_lowercase().contains("cookie:")
        || token.contains(';')
}

pub fn plan_name(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    let compact: String = trimmed
        .chars()
        .filter(|c| c.is_alphabetic())
        .flat_map(|c| c.to_lowercase())
        .collect();
    Some(match compact.as_str() {
        "supergrokheavy" | "heavy" => "SuperGrok Heavy".to_string(),
        "supergrok" => "SuperGrok".to_string(),
        _ => trimmed.to_string(),
    })
}

pub fn window_label(window_sec: Option<i64>) -> &'static str {
    let Some(sec) = window_sec.filter(|&s| s > 0) else {
        return "Credits";
    };
    let days = sec as f64 / 86_400.0;
    if (6.0..=8.0).contains(&days) {
        "Weekly"
    } else if (27.0..=32.0).contains(&days) {
        "Monthly"
    } else {
        "Credits"
    }
}

pub fn parse_settings_plan(json: &str) -> Option<String> {
    let root: Value = serde_json::from_str(json).ok()?;
    let raw = root
        .get("subscription_tier_display")
        .or_else(|| root.get("subscriptionTierDisplay"))
        .and_then(Value::as_str);
    plan_name(raw)
}

pub fn parse_credits(json: &str, now_ms: i64) -> Option<GrokReading> {
    let root: Value = serde_json::from_str(json).ok()?;
    let config = root.get("config")?.as_object()?;

    let raw = finite_f64(config.get("creditUsagePercent"));
    let mut percent = raw;
    if percent.is_none()
        && let Some(cap) = finite_f64(config.get("onDemandCap").and_then(|v| v.get("val")))
        && cap > 0.0
        && let Some(used) = finite_f64(config.get("onDemandUsed").and_then(|v| v.get("val")))
    {
        percent = Some(used / cap * 100.0);
    }

    let (resets_at, window_sec) = parse_period(config, now_ms);
    let prepaid = parse_prepaid_usd(config.get("prepaidBalance"));
    if percent.is_none() && resets_at.is_none() && prepaid.is_none() {
        return None;
    }

    let tier = plan_name(
        config
            .get("subscriptionTier")
            .or_else(|| config.get("subscription_tier"))
            .or_else(|| root.get("subscriptionTier"))
            .or_else(|| root.get("subscription_tier"))
            .and_then(Value::as_str),
    );
    let products = match raw {
        Some(reported) => parse_products(config.get("productUsage"), reported),
        None => Vec::new(),
    };
    let extra = describe(&products, prepaid);

    Some(GrokReading {
        percent: percent.map(|p| p.clamp(0.0, 100.0)),
        resets_at,
        window_sec,
        label: window_label(window_sec).to_string(),
        tier,
        extra,
        has_prepaid: prepaid.is_some(),
    })
}

fn parse_period(config: &serde_json::Map<String, Value>, now_ms: i64) -> (Option<i64>, Option<i64>) {
    let current = config.get("currentPeriod");
    let current_end = current
        .and_then(|c| c.get("end"))
        .and_then(Value::as_str)
        .and_then(parse_iso_ms);
    let end = current_end.or_else(|| {
        config
            .get("billingPeriodEnd")
            .and_then(Value::as_str)
            .and_then(parse_iso_ms)
    });
    let start = if current_end.is_none() {
        config
            .get("billingPeriodStart")
            .and_then(Value::as_str)
            .and_then(parse_iso_ms)
    } else {
        current
            .and_then(|c| c.get("start"))
            .and_then(Value::as_str)
            .and_then(parse_iso_ms)
    };
    let window = match (start, end) {
        (Some(s), Some(e)) if e > s && s <= now_ms => {
            let mins = (e - s) / 60_000;
            (mins > 0).then_some(mins * 60)
        }
        _ => None,
    };
    (end, window)
}

fn parse_prepaid_usd(balance: Option<&Value>) -> Option<f64> {
    let obj = balance?.as_object()?;
    let Some(val) = obj.get("val") else {
        return obj.is_empty().then_some(0.0);
    };
    let cents: Option<i64> = match val {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(i)
            } else if let Some(d) = n.as_f64()
                && d.is_finite()
                && d >= 0.0
                && (d - d.round()).abs() < 0.001
            {
                Some(d.round() as i64)
            } else {
                None
            }
        }
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    };
    cents.filter(|&c| c >= 0).map(|c| c as f64 / 100.0)
}

fn parse_products(array: Option<&Value>, raw_percent: f64) -> Vec<(String, f64)> {
    let Some(arr) = array.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut all = Vec::new();
    let mut sum = 0.0;
    for item in arr {
        let Some(obj) = item.as_object() else {
            return Vec::new();
        };
        let Some(name) = obj.get("product").and_then(Value::as_str).map(str::trim) else {
            return Vec::new();
        };
        let Some(pct) = finite_f64(obj.get("usagePercent")) else {
            return Vec::new();
        };
        if name.is_empty() || pct < 0.0 {
            return Vec::new();
        }
        sum += pct;
        all.push((product_name(name).to_string(), pct));
    }
    if (sum - raw_percent).abs() > 1.0 {
        return Vec::new();
    }
    all.retain(|(_, p)| *p > 0.0);
    all.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    all
}

fn product_name(p: &str) -> &str {
    match p {
        "GrokBuild" => "Grok Build",
        "GrokChat" => "Grok Chat",
        "GrokImagine" => "Grok Imagine",
        "GrokAppBuilder" => "Grok App Builder",
        other => other,
    }
}

fn describe(products: &[(String, f64)], prepaid_usd: Option<f64>) -> Option<String> {
    let mut parts = Vec::new();
    if !products.is_empty() {
        let joined = products
            .iter()
            .map(|(n, p)| {
                let rounded = (*p * 10.0).round() / 10.0;
                if (rounded - rounded.round()).abs() < 1e-6 {
                    format!("{n} {}%", rounded.round() as i64)
                } else {
                    format!("{n} {rounded:.1}%")
                }
            })
            .collect::<Vec<_>>()
            .join(" · ");
        parts.push(joined);
    }
    if let Some(usd) = prepaid_usd {
        parts.push(format!("Prepaid ${usd:.2}"));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

fn finite_f64(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64).filter(|n| n.is_finite())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum GrokResult {
    Ok,
    Limited,
    Refused,
    Offline,
    Unrecognized,
    Failed,
}

fn backoff_ms(failures: u32) -> i64 {
    let exp = failures.clamp(1, 10) - 1;
    let mins = (1u64 << exp).min(15);
    (mins as i64) * 60_000
}

pub struct GrokQuotaState {
    auth_path: PathBuf,
    pub reading: Option<QuotaProvider>,
    next_at_ms: i64,
    failures: u32,
    offline: u32,
    refused: Option<String>,
    refused_at_ms: i64,
    cached_plan: Option<String>,
    cached_plan_print: Option<String>,
    cached_plan_at_ms: i64,
}

impl GrokQuotaState {
    pub fn new(auth_path: PathBuf) -> Self {
        Self {
            auth_path,
            reading: None,
            next_at_ms: 0,
            failures: 0,
            offline: 0,
            refused: None,
            refused_at_ms: 0,
            cached_plan: None,
            cached_plan_print: None,
            cached_plan_at_ms: 0,
        }
    }

    pub fn reset(&mut self) {
        self.reading = None;
    }

    pub fn force_refresh(&mut self) {
        self.next_at_ms = 0;
    }

    pub fn is_due(&self, now_ms: i64) -> bool {
        now_ms >= self.next_at_ms
    }

    pub fn tick_live(&mut self, enabled: bool, now_ms: i64) {
        self.tick_with(
            enabled,
            now_ms,
            |url, token, timeout| {
                let auth = format!("Bearer {token}");
                http_get(
                    url,
                    &[
                        ("Authorization", &auth),
                        ("x-xai-token-auth", "xai-grok-cli"),
                        ("Accept", "application/json"),
                    ],
                    timeout,
                    MAX_BODY_BYTES,
                )
            },
        );
    }

    pub fn tick_with<F>(&mut self, enabled: bool, now_ms: i64, mut fetch: F)
    where
        F: FnMut(&str, &str, Duration) -> Result<HttpResponse, HttpError>,
    {
        if !enabled {
            self.reading = None;
            return;
        }
        if self.next_at_ms - now_ms > MAX_WAIT_MS {
            self.next_at_ms = now_ms + MAX_WAIT_MS;
        }
        if now_ms < self.next_at_ms {
            return;
        }
        let started = Instant::now();

        let json = match fs::read_to_string(&self.auth_path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.reading = None;
                self.next_at_ms = now_ms + HEALTHY_MS;
                return;
            }
            Err(_) => return,
        };
        if json.trim().is_empty() {
            self.reading = None;
            self.next_at_ms = now_ms + HEALTHY_MS;
            return;
        }

        let auth = read_auth(&json, now_ms);
        let Some(sign_in) = (auth.kind == AuthKind::Ready).then_some(auth.sign_in).flatten() else {
            let plan = self
                .reading
                .as_ref()
                .map(|r| r.plan.clone())
                .unwrap_or_else(|| "Grok".to_string());
            let msg = if auth.kind == AuthKind::Expired {
                "Token expired; it will refresh when Grok runs"
            } else {
                "Not signed in to Grok"
            };
            self.reading = Some(self.keep(&plan, msg));
            self.next_at_ms = now_ms + TOKEN_RECHECK_MS;
            return;
        };

        let print = sha256_hex_prefix(&sign_in.token, 16, true);
        if self.refused.as_deref() == Some(print.as_str())
            && now_ms >= self.refused_at_ms
            && now_ms - self.refused_at_ms < REFUSED_RETRY_MS
        {
            self.reading = Some(self.keep(&sign_in.plan_fallback, REFUSED_MESSAGE));
            self.next_at_ms = now_ms + TOKEN_RECHECK_MS;
            return;
        }

        let (result, retry_after) = self.apply_fetch(&sign_in, &print, now_ms, &mut fetch);
        let answered_ms = now_ms + started.elapsed().as_millis() as i64;
        self.next_at_ms = match result {
            GrokResult::Ok => {
                self.failures = 0;
                self.offline = 0;
                now_ms + HEALTHY_MS
            }
            GrokResult::Refused => {
                self.refused = Some(print);
                self.refused_at_ms = now_ms;
                now_ms + TOKEN_RECHECK_MS
            }
            GrokResult::Offline if self.offline <= OFFLINE_RETRIES => now_ms + OFFLINE_RETRY_MS,
            GrokResult::Unrecognized => now_ms + UNRECOGNIZED_MS,
            GrokResult::Limited => {
                let wait = retry_after
                    .unwrap_or(Duration::from_secs(5 * 60))
                    .as_millis()
                    .clamp(0, 3_600_000) as i64;
                let next = answered_ms + wait;
                self.reading = Some(self.keep(
                    &sign_in.plan_fallback,
                    &format!(
                        "Grok is limiting quota checks; trying again at {}",
                        format_local_hhmm(next)
                    ),
                ));
                next
            }
            _ => {
                if result != GrokResult::Offline {
                    self.offline = 0;
                }
                self.failures = self.failures.saturating_add(1);
                now_ms + backoff_ms(self.failures)
            }
        };
    }

    fn apply_fetch<F>(
        &mut self,
        sign_in: &GrokSignIn,
        print: &str,
        now_ms: i64,
        fetch: &mut F,
    ) -> (GrokResult, Option<Duration>)
    where
        F: FnMut(&str, &str, Duration) -> Result<HttpResponse, HttpError>,
    {
        match fetch(BILLING_URL, &sign_in.token, Duration::from_secs(15)) {
            Ok(resp) => {
                self.offline = 0;
                if resp.status == 429 || resp.status == 503 {
                    return (
                        GrokResult::Limited,
                        Some(resp.retry_after().unwrap_or(Duration::from_secs(5 * 60))),
                    );
                }
                if resp.status == 401 {
                    self.reading = Some(self.keep(&sign_in.plan_fallback, REFUSED_MESSAGE));
                    return (GrokResult::Refused, None);
                }
                if !(200..300).contains(&resp.status) {
                    self.reading = Some(self.keep(
                        &sign_in.plan_fallback,
                        &format!("Could not fetch quota (HTTP {})", resp.status),
                    ));
                    return (GrokResult::Failed, None);
                }
                let Some(credits) = parse_credits(&resp.body, now_ms) else {
                    self.reading = Some(self.keep(
                        &sign_in.plan_fallback,
                        "Grok sent a quota reply this version doesn't recognize",
                    ));
                    return (GrokResult::Unrecognized, None);
                };
                let settings_plan = self.resolve_settings_plan(&sign_in.token, print, now_ms, fetch);
                let plan = settings_plan
                    .or(credits.tier)
                    .unwrap_or_else(|| sign_in.plan_fallback.clone());
                let mut limits = Vec::new();
                if let Some(pct) = credits.percent {
                    limits.push(QuotaLimit {
                        label: credits.label,
                        percent: pct,
                        resets_at: credits.resets_at,
                        window_sec: credits.window_sec,
                        severity: "normal".to_string(),
                        reset_description: None,
                        delta_percent: None,
                        expected_percent: None,
                        pace_on_track: None,
                    });
                }
                let error = if limits.is_empty() && !credits.has_prepaid {
                    Some("Grok did not report a usage percent".to_string())
                } else {
                    None
                };
                self.reading = Some(QuotaProvider {
                    id: "grok".to_string(),
                    name: "Grok".to_string(),
                    plan,
                    limits,
                    extra: credits.extra,
                    updated_at: Some(now_ms),
                    error,
                    codex: None,
                    source: "local".to_string(),
                });
                (GrokResult::Ok, None)
            }
            Err(HttpError::Offline(msg)) => {
                self.offline = self.offline.saturating_add(1);
                if self.offline > OFFLINE_RETRIES
                    || !self
                        .reading
                        .as_ref()
                        .is_some_and(|r| !r.limits.is_empty())
                {
                    self.reading = Some(
                        self.keep(&sign_in.plan_fallback, &format!("Could not reach Grok: {msg}")),
                    );
                }
                (GrokResult::Offline, None)
            }
            Err(e) => {
                self.reading = Some(
                    self.keep(&sign_in.plan_fallback, &format!("Could not fetch quota: {e}")),
                );
                (GrokResult::Failed, None)
            }
        }
    }

    fn resolve_settings_plan<F>(
        &mut self,
        token: &str,
        print: &str,
        now_ms: i64,
        fetch: &mut F,
    ) -> Option<String>
    where
        F: FnMut(&str, &str, Duration) -> Result<HttpResponse, HttpError>,
    {
        if self.cached_plan_print.as_deref() == Some(print)
            && now_ms >= self.cached_plan_at_ms
            && now_ms - self.cached_plan_at_ms < PLAN_CACHE_MS
            && let Some(ref cached) = self.cached_plan
        {
            return Some(cached.clone());
        }
        let fetched = fetch(SETTINGS_URL, token, Duration::from_secs(2))
            .ok()
            .filter(|r| (200..300).contains(&r.status))
            .and_then(|r| parse_settings_plan(&r.body));
        if let Some(ref p) = fetched {
            self.cached_plan = Some(p.clone());
            self.cached_plan_print = Some(print.to_string());
            self.cached_plan_at_ms = now_ms;
        }
        fetched.or_else(|| {
            (self.cached_plan_print.as_deref() == Some(print))
                .then(|| self.cached_plan.clone())
                .flatten()
        })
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
            id: "grok".to_string(),
            name: "Grok".to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn parses_grok_auth_and_credits_breakdown() {
        let now = parse_iso_ms("2026-12-12T05:00:00Z").unwrap();
        let auth_json = r#"{
            "https://accounts.x.ai/sign-in": { "key": "legacy-tok", "expires_at": "2026-12-12T08:00:00Z", "auth_mode": "oidc" },
            "https://auth.x.ai::acc1": { "key": "xai-mgmt-ignored", "expires_at": "2026-12-12T09:00:00Z" },
            "https://auth.x.ai::acc2": { "key": "super-tok", "expires_at": "2026-12-12T09:00:00Z", "auth_mode": "oidc" }
        }"#;
        let auth = read_auth(auth_json, now);
        assert_eq!(auth.kind, AuthKind::Ready);
        assert_eq!(auth.sign_in.as_ref().unwrap().token, "super-tok");
        assert_eq!(auth.sign_in.as_ref().unwrap().plan_fallback, "SuperGrok");

        let billing = r#"{
            "config": {
                "creditUsagePercent": 35.0,
                "currentPeriod": { "start": "2026-12-06T00:00:00Z", "end": "2026-12-13T00:00:00Z" },
                "subscriptionTier": "supergrok_heavy",
                "productUsage": [
                    { "product": "GrokBuild", "usagePercent": 25.0 },
                    { "product": "GrokChat", "usagePercent": 10.0 }
                ],
                "prepaidBalance": { "val": 1250 }
            }
        }"#;
        let r = parse_credits(billing, now).unwrap();
        assert_eq!(r.percent, Some(35.0));
        assert_eq!(r.label, "Weekly");
        assert_eq!(r.tier.as_deref(), Some("SuperGrok Heavy"));
        assert_eq!(
            r.extra.as_deref(),
            Some("Grok Build 25% · Grok Chat 10% · Prepaid $12.50")
        );

        let dir = std::env::temp_dir().join(format!(
            "pb-grok-q-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let ap = dir.join("auth.json");
        fs::write(&ap, auth_json).unwrap();
        let mut st = GrokQuotaState::new(ap);
        st.tick_with(true, now, |url, _, _| {
            if url == BILLING_URL {
                Ok(HttpResponse {
                    status: 200,
                    headers: HashMap::new(),
                    body: billing.to_string(),
                })
            } else {
                Ok(HttpResponse {
                    status: 200,
                    headers: HashMap::new(),
                    body: r#"{"subscription_tier_display":"SuperGrok Heavy"}"#.to_string(),
                })
            }
        });
        let p = st.reading.as_ref().unwrap();
        assert_eq!(p.id, "grok");
        assert_eq!(p.plan, "SuperGrok Heavy");
        assert_eq!(p.limits[0].percent, 35.0);
        let _ = fs::remove_dir_all(&dir);
    }
}
