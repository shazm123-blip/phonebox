//! Opt-in live Codex CLI JSON-RPC quota reader (`agent/PhoneBox.Agent/CodexQuota.cs`).
//!
//! Spawns `codex app-server` over stdio, runs read-only `initialize` -> `initialized` ->
//! `account/rateLimits/read` with a 15 s deadline, and reaps the child cleanly on every exit path.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::http_client::resolve_cli_path;
use crate::quotas::{QuotaLimit, QuotaProvider, format_thousands};
use crate::time_util::now_epoch_ms;

pub const CODEX_LIVE_INTERVAL_MS: i64 = 180_000;
pub const CODEX_LIVE_STALE_MS: i64 = 360_000;
const RPC_TIMEOUT: Duration = Duration::from_secs(15);

pub fn codex_live_backoff_ms(failures: u32) -> i64 {
    let shift = failures.saturating_sub(1).min(4);
    (120_000i64 << shift).min(1_800_000)
}

/// Parses `account/rateLimits/read` JSON-RPC `result` object (`CodexQuota.Parse`).
pub fn parse_rpc_result(result: &Value, now_ms: i64) -> Result<QuotaProvider, String> {
    let rate = result
        .get("rateLimitsByLimitId")
        .and_then(|m| m.get("codex"))
        .filter(|v| v.is_object())
        .or_else(|| result.get("rateLimits").filter(|v| v.is_object()))
        .ok_or_else(|| "Codex returned no rateLimits object".to_string())?;

    let mut limits = Vec::new();
    for key in ["primary", "secondary"] {
        let Some(w) = rate.get(key).and_then(Value::as_object) else {
            continue;
        };
        let Some(raw_pct) = w
            .get("usedPercent")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
        else {
            continue;
        };
        let pct = raw_pct.max(0.0);
        let mins = w
            .get("windowDurationMins")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite());
        let label = match mins {
            Some(m) if (m - 300.0).abs() < 0.001 => "5-hour".to_string(),
            Some(m) if (m - 10080.0).abs() < 0.001 => "Weekly".to_string(),
            Some(m) if m >= 1440.0 => format!("{}-day", format_one_decimal(m / 1440.0)),
            Some(m) if m > 0.0 => format!("{}-hour", format_one_decimal(m / 60.0)),
            _ => key.to_string(),
        };
        let reset = w
            .get("resetsAt")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 253_402_300_799.0)
            .map(|r| (r * 1000.0) as i64);
        let window_sec = mins
            .filter(|&m| m > 0.0 && m <= 525_600.0)
            .map(|m| (m * 60.0) as i64);
        let severity = if pct >= 95.0 {
            "critical"
        } else if pct >= 80.0 {
            "warning"
        } else {
            "normal"
        };
        limits.push(QuotaLimit {
            label,
            percent: pct,
            resets_at: reset,
            window_sec,
            severity: severity.to_string(),
            reset_description: None,
            delta_percent: None,
            expected_percent: None,
            pace_on_track: None,
        });
    }
    if limits.is_empty() {
        return Err("Codex returned no measured quota limits".to_string());
    }

    let mut extra = if let Some(cr) = rate.get("credits").and_then(Value::as_object) {
        if cr.get("unlimited").and_then(Value::as_bool) == Some(true) {
            Some("Credits: unlimited".to_string())
        } else if cr.get("hasCredits").and_then(Value::as_bool) == Some(false) {
            Some("Credits not enabled".to_string())
        } else if let Some(bal_str) = cr.get("balance").and_then(Value::as_str)
            && let Ok(bal) = bal_str.parse::<f64>()
            && bal.is_finite()
        {
            Some(format!("Credits: {}", format_credits_val(bal)))
        } else {
            None
        }
    } else {
        None
    };

    let reached = limits.iter().any(|l| l.percent >= 100.0)
        || rate
            .get("rateLimitReachedType")
            .and_then(Value::as_str)
            .is_some()
        || rate.get("spendControlReached").and_then(Value::as_bool) == Some(true)
        || result.get("ordinaryUsageAllowed").and_then(Value::as_bool) == Some(false);
    if reached {
        extra = Some(match extra {
            None => "Limit reached".to_string(),
            Some(x) => format!("Limit reached · {x}"),
        });
    }

    let plan = match rate.get("planType").and_then(Value::as_str) {
        Some(raw) => {
            let cleaned = raw.replace('_', " ");
            let trimmed = cleaned.trim();
            if trimmed.is_empty() {
                "Codex".to_string()
            } else {
                let mut chars = trimmed.chars();
                match chars.next() {
                    Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
                    None => "Codex".to_string(),
                }
            }
        }
        None => "Codex".to_string(),
    };

    Ok(QuotaProvider {
        id: "codex".to_string(),
        name: "Codex".to_string(),
        plan,
        limits,
        extra,
        updated_at: Some(now_ms),
        error: None,
        codex: None,
        source: "codex-app-server".to_string(),
    })
}

fn format_one_decimal(v: f64) -> String {
    let rounded = (v * 10.0).round() / 10.0;
    if (rounded - rounded.round()).abs() < 1e-6 {
        format!("{}", rounded.round() as i64)
    } else {
        format!("{rounded:.1}")
    }
}

fn format_credits_val(v: f64) -> String {
    if (v - v.round()).abs() < 0.005 {
        format_thousands(v.round() as i64)
    } else {
        let int_part = v.trunc() as i64;
        let frac = format!("{:.2}", v.abs().fract());
        let frac_trimmed = frac.trim_start_matches('0').trim_end_matches('0');
        format!("{}{}", format_thousands(int_part), frac_trimmed)
    }
}

/// Runs `codex app-server` JSON-RPC handshake and reads live account rate limits.
pub fn read_live_rpc(exe: &Path) -> Result<QuotaProvider, String> {
    let mut child = Command::new(exe)
        .arg("app-server")
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start Codex app-server: {e}"))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Missing Codex stdin".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Missing Codex stdout".to_string())?;

    let (tx, rx) = mpsc::channel::<String>();
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let deadline = Instant::now() + RPC_TIMEOUT;
    let res = (|| -> Result<QuotaProvider, String> {
        let init_msg = json!({
            "id": 1,
            "method": "initialize",
            "params": {
                "clientInfo": { "name": "phonebox", "title": "PhoneBox", "version": pb_config::paths::VERSION }
            }
        });
        send_line(&mut stdin, &init_msg)?;
        let _ = recv_response(&rx, 1, false, deadline)?;

        send_line(&mut stdin, &json!({ "method": "initialized" }))?;
        send_line(
            &mut stdin,
            &json!({
                "id": 2,
                "method": "account/rateLimits/read",
                "params": { "excludeResetCreditDetails": true, "supportsLunaReserve": false }
            }),
        )?;
        let result = match recv_response(&rx, 2, true, deadline)? {
            Some(r) => r,
            None => {
                send_line(
                    &mut stdin,
                    &json!({ "id": 3, "method": "account/rateLimits/read" }),
                )?;
                recv_response(&rx, 3, false, deadline)?
                    .ok_or_else(|| "Codex app-server returned empty result".to_string())?
            }
        };
        parse_rpc_result(&result, now_epoch_ms())
    })();

    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    res
}

fn send_line(stdin: &mut impl Write, val: &Value) -> Result<(), String> {
    let mut s = serde_json::to_string(val).map_err(|e| e.to_string())?;
    s.push('\n');
    stdin
        .write_all(s.as_bytes())
        .and_then(|_| stdin.flush())
        .map_err(|e| format!("write to codex app-server failed: {e}"))
}

fn recv_response(
    rx: &mpsc::Receiver<String>,
    expected_id: i64,
    allow_invalid_params: bool,
    deadline: Instant,
) -> Result<Option<Value>, String> {
    loop {
        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
            return Err("Codex quota request timed out".to_string());
        };
        let line = match rx.recv_timeout(rem) {
            Ok(l) => l,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return Err("Codex quota request timed out".to_string());
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("Codex app-server exited before returning quota".to_string());
            }
        };
        let Ok(root) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if root.get("method").is_some() {
            continue; // ignore server-initiated requests/notifications
        }
        if root.get("id").and_then(Value::as_i64) != Some(expected_id) {
            continue;
        }
        if let Some(err) = root.get("error").filter(|v| !v.is_null()) {
            let code = err.get("code").and_then(Value::as_i64);
            if allow_invalid_params && matches!(code, Some(-32600 | -32602)) {
                return Ok(None);
            }
            return Err(format!(
                "Codex app-server rejected {}",
                if expected_id == 1 {
                    "initialize"
                } else {
                    "account/rateLimits/read"
                }
            ));
        }
        if let Some(res) = root.get("result") {
            if !res.is_object() {
                return Err("Codex app-server returned an invalid result".to_string());
            }
            return Ok(Some(res.clone()));
        }
    }
}

/// Demand-cached opt-in live Codex CLI quota state.
#[derive(Default)]
pub struct CodexLiveState {
    pub live: Option<QuotaProvider>,
    pub error: Option<String>,
    next_at_ms: i64,
    failures: u32,
}

impl CodexLiveState {
    pub fn reset(&mut self) {
        self.live = None;
        self.error = None;
        self.next_at_ms = 0;
        self.failures = 0;
    }

    pub fn force_refresh(&mut self) {
        self.next_at_ms = 0;
    }

    pub fn is_due(&self, now_ms: i64) -> bool {
        now_ms >= self.next_at_ms
    }

    pub fn tick_live(&mut self, now_ms: i64, has_fresh_external: bool) {
        if has_fresh_external {
            self.error = None;
            self.failures = 0;
            self.next_at_ms = now_ms + 60_000;
            return;
        }
        let Some(exe) = resolve_cli_path("codex") else {
            self.live = None;
            self.error = Some("Codex CLI is not installed".to_string());
            self.failures = self.failures.saturating_add(1);
            self.next_at_ms = now_ms + codex_live_backoff_ms(self.failures);
            return;
        };
        match read_live_rpc(&exe) {
            Ok(p) => {
                self.live = Some(p);
                self.error = None;
                self.failures = 0;
                self.next_at_ms = now_ms + CODEX_LIVE_INTERVAL_MS;
            }
            Err(_) => {
                self.live = None;
                self.error = Some("Live Codex quota unavailable".to_string());
                self.failures = self.failures.saturating_add(1);
                self.next_at_ms = now_ms + codex_live_backoff_ms(self.failures);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codex_rpc_result_with_credits_and_limit_reached() {
        let res = json!({
            "ordinaryUsageAllowed": false,
            "rateLimitsByLimitId": {
                "codex": {
                    "planType": "plus_team",
                    "primary": { "usedPercent": 100, "windowDurationMins": 300, "resetsAt": 1797060000 },
                    "secondary": { "usedPercent": 45, "windowDurationMins": 10080, "resetsAt": 1797500000 },
                    "credits": { "hasCredits": true, "balance": "1234.50" }
                }
            }
        });
        let p = parse_rpc_result(&res, 1797050000000).unwrap();
        assert_eq!(p.id, "codex");
        assert_eq!(p.plan, "Plus team");
        assert_eq!(p.source, "codex-app-server");
        assert_eq!(p.limits.len(), 2);
        assert_eq!(p.limits[0].label, "5-hour");
        assert_eq!(p.limits[0].severity, "critical");
        assert_eq!(p.limits[1].label, "Weekly");
        assert_eq!(p.extra.as_deref(), Some("Limit reached · Credits: 1,234.5"));
    }
}
