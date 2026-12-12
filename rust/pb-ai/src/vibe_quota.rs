//! Mistral Vibe quota reader (`agent/PhoneBox.Agent/VibeQuota.cs` & `QuotaMonitor.Vibe.cs`).
//!
//! Resolves `MISTRAL_API_KEY` (env -> `$VIBE_HOME/.env` -> macOS Keychain `ai.mistral.vibe`),
//! queries `/v1/billing/subscription` and `/v1/billing/budget`, and never logs or persists keys.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::http_client::{
    HttpError, HttpResponse, format_local_hhmm, http_get, macos_keychain_find_generic_password,
    sha256_hex_prefix,
};
use crate::quotas::{QuotaLimit, QuotaProvider};
use crate::time_util::parse_iso_ms;

pub const SUBSCRIPTION_URL: &str = "https://api.mistral.ai/v1/billing/subscription";
pub const BUDGET_URL: &str = "https://api.mistral.ai/v1/billing/budget";
const HEALTHY_MS: i64 = 180_000;
const KEY_RECHECK_MS: i64 = 60_000;
const REFUSED_RETRY_MS: i64 = 1_800_000;
const OFFLINE_RETRY_MS: i64 = 30_000;
const OFFLINE_RETRIES: u32 = 3;
const UNRECOGNIZED_MS: i64 = 900_000;
const MAX_WAIT_MS: i64 = 3_605_000;
const MAX_BODY_BYTES: usize = 256 * 1024;
const VIBE_NAME: &str = "Mistral Vibe";
const VIBE_PLAN: &str = "Mistral Vibe";
const REFUSED_MESSAGE: &str = "Not a Vibe plan key";

#[derive(Debug, Clone, PartialEq)]
pub struct VibeReading {
    pub limits: Vec<QuotaLimit>,
    pub plan: Option<String>,
    pub payg: bool,
}

pub fn vibe_home() -> PathBuf {
    std::env::var("VIBE_HOME")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| pb_config::paths::home_dir().join(".vibe"))
}

pub fn read_vibe_env(vibe_dir: &Path) -> Option<String> {
    let env_path = vibe_dir.join(".env");
    let text = fs::read_to_string(&env_path).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        let Some(raw) = trimmed.strip_prefix("MISTRAL_API_KEY=") else {
            continue;
        };
        let val = raw.trim();
        let unquoted = if (val.starts_with('"') && val.ends_with('"') && val.len() > 2)
            || (val.starts_with('\'') && val.ends_with('\'') && val.len() > 2)
        {
            &val[1..val.len() - 1]
        } else {
            val
        };
        if !unquoted.is_empty() {
            return Some(unquoted.to_string());
        }
    }
    None
}

pub fn resolve_key() -> Option<String> {
    if let Ok(env_val) = std::env::var("MISTRAL_API_KEY") {
        let trimmed = env_val.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(from_file) = read_vibe_env(&vibe_home()) {
        return Some(from_file);
    }
    macos_keychain_find_generic_password("ai.mistral.vibe", Some("MISTRAL_API_KEY"))
}

pub fn parse_subscription_plan(json: &str) -> (Option<String>, Option<bool>) {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return (None, None);
    };
    let plan = root
        .get("plan_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let payg = root.get("vibe_payg_enabled").and_then(Value::as_bool);
    (plan, payg)
}

pub fn parse_budget(
    json: &str,
    plan: Option<String>,
    subscription_payg: Option<bool>,
) -> Option<VibeReading> {
    let root: Value = serde_json::from_str(json).ok()?;
    let budget = root.get("vibe_budget")?.as_object()?;
    let usage = budget
        .get("usage_percentage")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite());
    let reset_at = budget
        .get("reset_at")
        .and_then(Value::as_str)
        .and_then(parse_iso_ms);
    let budget_payg = budget.get("payg_enabled").and_then(Value::as_bool);
    if usage.is_none() && reset_at.is_none() {
        return None;
    }

    let payg = budget_payg.or(subscription_payg).unwrap_or(false);
    let mut limits = Vec::new();
    if let Some(raw_pct) = usage {
        let pct = raw_pct.clamp(0.0, 100.0);
        let severity = if pct >= 95.0 {
            "critical"
        } else if pct >= 80.0 {
            "warning"
        } else {
            "normal"
        };
        limits.push(QuotaLimit {
            label: "Monthly budget".to_string(),
            percent: pct,
            resets_at: reset_at,
            window_sec: Some(2_592_000),
            severity: severity.to_string(),
            reset_description: None,
            delta_percent: None,
            expected_percent: None,
            pace_on_track: None,
        });
    }
    Some(VibeReading { limits, plan, payg })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum VibeResult {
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

#[derive(Default)]
pub struct VibeQuotaState {
    pub reading: Option<QuotaProvider>,
    next_at_ms: i64,
    failures: u32,
    offline: u32,
    refused: Option<String>,
    refused_at_ms: i64,
}

impl VibeQuotaState {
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
        self.tick_with(enabled, now_ms, resolve_key, |url, key| {
            let auth = format!("Bearer {key}");
            http_get(
                url,
                &[
                    ("Authorization", &auth),
                    ("Accept", "application/json"),
                ],
                Duration::from_secs(15),
                MAX_BODY_BYTES,
            )
        });
    }

    pub fn tick_with<K, F>(&mut self, enabled: bool, now_ms: i64, key_source: K, mut fetch: F)
    where
        K: FnOnce() -> Option<String>,
        F: FnMut(&str, &str) -> Result<HttpResponse, HttpError>,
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

        let Some(key) = key_source() else {
            self.reading = None;
            self.next_at_ms = now_ms + KEY_RECHECK_MS;
            return;
        };
        let print = sha256_hex_prefix(&key, 16, true);
        if self.refused.as_deref() == Some(print.as_str())
            && now_ms >= self.refused_at_ms
            && now_ms - self.refused_at_ms < REFUSED_RETRY_MS
        {
            self.reading = Some(self.keep(REFUSED_MESSAGE));
            self.next_at_ms = now_ms + KEY_RECHECK_MS;
            return;
        }

        let (result, retry_after) = self.apply_fetch(&key, now_ms, &mut fetch);
        let answered_ms = now_ms + started.elapsed().as_millis() as i64;
        self.next_at_ms = match result {
            VibeResult::Ok => {
                self.failures = 0;
                self.offline = 0;
                now_ms + HEALTHY_MS
            }
            VibeResult::Refused => {
                self.refused = Some(print);
                self.refused_at_ms = now_ms;
                now_ms + REFUSED_RETRY_MS
            }
            VibeResult::Offline if self.offline <= OFFLINE_RETRIES => now_ms + OFFLINE_RETRY_MS,
            VibeResult::Unrecognized => now_ms + UNRECOGNIZED_MS,
            VibeResult::Limited => {
                let wait = retry_after
                    .unwrap_or(Duration::from_secs(5 * 60))
                    .as_millis()
                    .clamp(0, 3_600_000) as i64;
                let next = answered_ms + wait;
                self.reading = Some(self.keep(&format!(
                    "Mistral Vibe is limiting quota checks; trying again at {}",
                    format_local_hhmm(next)
                )));
                next
            }
            _ => {
                if result != VibeResult::Offline {
                    self.offline = 0;
                }
                self.failures = self.failures.saturating_add(1);
                now_ms + backoff_ms(self.failures)
            }
        };
    }

    fn apply_fetch<F>(
        &mut self,
        key: &str,
        now_ms: i64,
        fetch: &mut F,
    ) -> (VibeResult, Option<Duration>)
    where
        F: FnMut(&str, &str) -> Result<HttpResponse, HttpError>,
    {
        let mut plan: Option<String> = None;
        let mut sub_payg: Option<bool> = None;

        match fetch(SUBSCRIPTION_URL, key) {
            Ok(resp) if (200..300).contains(&resp.status) => {
                let (p, payg) = parse_subscription_plan(&resp.body);
                plan = p;
                sub_payg = payg;
            }
            Ok(resp) if matches!(resp.status, 402 | 403 | 404) => {
                self.reading = Some(self.keep(REFUSED_MESSAGE));
                return (VibeResult::Refused, None);
            }
            Err(HttpError::Offline(_)) if self.offline <= OFFLINE_RETRIES => {
                self.offline = self.offline.saturating_add(1);
                if self.reading.as_ref().and_then(|r| r.updated_at).is_none() {
                    self.reading = Some(self.keep("Could not reach Mistral Vibe"));
                }
                return (VibeResult::Offline, None);
            }
            _ => {}
        }

        match fetch(BUDGET_URL, key) {
            Ok(resp) => {
                self.offline = 0;
                if resp.status == 429 || resp.status == 503 {
                    return (
                        VibeResult::Limited,
                        Some(resp.retry_after().unwrap_or(Duration::from_secs(5 * 60))),
                    );
                }
                if matches!(resp.status, 401 | 402 | 403 | 404) {
                    self.reading = Some(self.keep(REFUSED_MESSAGE));
                    return (VibeResult::Refused, None);
                }
                if !(200..300).contains(&resp.status) {
                    self.reading =
                        Some(self.keep(&format!("Could not fetch quota (HTTP {})", resp.status)));
                    return (VibeResult::Failed, None);
                }
                let Some(reading) = parse_budget(&resp.body, plan.clone(), sub_payg) else {
                    self.reading = Some(self.keep(
                        "Mistral Vibe sent a quota reply this version does not recognize",
                    ));
                    return (VibeResult::Unrecognized, None);
                };
                let final_plan = reading
                    .plan
                    .or(plan)
                    .unwrap_or_else(|| VIBE_PLAN.to_string());
                let extra = reading.payg.then(|| "Pay-as-you-go".to_string());
                self.reading = Some(QuotaProvider {
                    id: "vibe".to_string(),
                    name: VIBE_NAME.to_string(),
                    plan: final_plan,
                    limits: reading.limits,
                    extra,
                    updated_at: Some(now_ms),
                    error: None,
                    codex: None,
                    source: "local".to_string(),
                });
                (VibeResult::Ok, None)
            }
            Err(HttpError::Offline(msg)) => {
                self.offline = self.offline.saturating_add(1);
                if self.offline > OFFLINE_RETRIES
                    || self.reading.as_ref().and_then(|r| r.updated_at).is_none()
                {
                    self.reading =
                        Some(self.keep(&format!("Could not reach Mistral Vibe: {msg}")));
                }
                (VibeResult::Offline, None)
            }
            Err(e) => {
                self.reading = Some(self.keep(&format!("Could not fetch quota: {e}")));
                (VibeResult::Failed, None)
            }
        }
    }

    fn keep(&self, error: &str) -> QuotaProvider {
        if let Some(ref prev) = self.reading
            && prev.updated_at.is_some()
        {
            let mut next = prev.clone();
            next.error = Some(error.to_string());
            return next;
        }
        QuotaProvider {
            id: "vibe".to_string(),
            name: VIBE_NAME.to_string(),
            plan: VIBE_PLAN.to_string(),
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
    fn parses_vibe_env_subscription_and_budget() {
        let dir = std::env::temp_dir().join(format!(
            "pb-vibe-q-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(".env"), "# comment\nMISTRAL_API_KEY=\"vk-123\"\n").unwrap();
        assert_eq!(read_vibe_env(&dir).as_deref(), Some("vk-123"));
        let _ = fs::remove_dir_all(&dir);

        let mut st = VibeQuotaState::default();
        st.tick_with(
            true,
            1_797_050_000_000,
            || Some("vk-123".to_string()),
            |url, _| {
                if url == SUBSCRIPTION_URL {
                    Ok(HttpResponse {
                        status: 200,
                        headers: HashMap::new(),
                        body: r#"{"plan_name":"Pro","vibe_payg_enabled":true}"#.to_string(),
                    })
                } else {
                    Ok(HttpResponse {
                        status: 200,
                        headers: HashMap::new(),
                        body: r#"{"vibe_budget":{"usage_percentage":82.5,"reset_at":"2027-01-01T00:00:00Z","payg_enabled":true}}"#.to_string(),
                    })
                }
            },
        );
        let p = st.reading.as_ref().unwrap();
        assert_eq!(p.id, "vibe");
        assert_eq!(p.plan, "Pro");
        assert_eq!(p.extra.as_deref(), Some("Pay-as-you-go"));
        assert_eq!(p.limits[0].label, "Monthly budget");
        assert_eq!(p.limits[0].severity, "warning");
        assert_eq!(p.limits[0].percent, 82.5);
    }
}
