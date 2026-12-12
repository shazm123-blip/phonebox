//! CodexBar CLI usage & cost overview integration (`agent/PhoneBox.Agent/CodexBar.cs`).
//!
//! Runs `codexbar usage --json` (3m interval) and gated `codexbar cost --days 30 --format json`
//! (20m interval, 1h staleness window) ONLY when the `codexbar` binary is installed on the host.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use time::{Date, OffsetDateTime};

use crate::http_client::{resolve_cli_path, run_command_bounded};
use crate::quotas::{QuotaLimit, QuotaProvider};
use crate::time_util::{now_epoch_ms, parse_iso_ms};

pub const OVERVIEW_STALE_MS: i64 = 3_600_000;
pub const LAST_GOOD_HOLD_MS: i64 = 6 * 3_600_000;
pub const FRESH_EXTERNAL_MS: i64 = 600_000;
pub const USAGE_INTERVAL_MS: i64 = 180_000;
pub const USAGE_FAIL_INTERVAL_MS: i64 = 60_000;
pub const OVERVIEW_INTERVAL_MS: i64 = 1_200_000;
pub const OVERVIEW_FAIL_INTERVAL_MS: i64 = 300_000;

const CLI_TIMEOUT: Duration = Duration::from_secs(25);
const MAX_CLI_STDOUT: usize = 4 * 1024 * 1024;
const MAX_CLI_STDERR: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaSubscriptionCost {
    pub id: String,
    pub name: String,
    pub tokens: i64,
    pub cost: f64,
    pub currency_code: String,
    pub session_cost: f64,
    pub session_tokens: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaTopModelCost {
    pub model_name: String,
    pub provider_id: String,
    pub provider_name: String,
    pub cost: f64,
    pub tokens: i64,
    pub currency_code: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaOverview {
    pub total_tokens: i64,
    pub total_cost: f64,
    pub currency_code: String,
    pub window_days: i32,
    pub provider_count: usize,
    pub updated_at: i64,
    pub subscriptions: Vec<QuotaSubscriptionCost>,
    pub top_models: Vec<QuotaTopModelCost>,
}

pub fn display_name(raw_id: &str) -> String {
    match raw_id.to_ascii_lowercase().as_str() {
        "claude" => "Claude".to_string(),
        "codex" => "Codex".to_string(),
        "antigravity" => "Antigravity".to_string(),
        "cursor" => "Cursor".to_string(),
        "copilot" => "Copilot".to_string(),
        "gemini" => "Gemini".to_string(),
        "windsurf" => "Windsurf".to_string(),
        "zai" => "z.ai".to_string(),
        "openrouter" => "OpenRouter".to_string(),
        "alibaba" => "Alibaba Coding Plan".to_string(),
        "alibabatokenplan" => "Alibaba Token Plan".to_string(),
        "deepseek" => "DeepSeek".to_string(),
        "perplexity" => "Perplexity".to_string(),
        "warp" => "Warp".to_string(),
        "kimi" => "Kimi".to_string(),
        "longcat" => "LongCat".to_string(),
        "minimax" => "MiniMax".to_string(),
        "moonshot" => "Moonshot".to_string(),
        "amp" => "Amp".to_string(),
        "augment" => "Augment".to_string(),
        "factory" => "Factory".to_string(),
        "jetbrains" => "JetBrains AI".to_string(),
        "kilo" => "Kilo".to_string(),
        "kiro" => "Kiro".to_string(),
        "ollama" => "Ollama".to_string(),
        "opencode" => "OpenCode".to_string(),
        "opencodego" => "OpenCode Go".to_string(),
        "opencodex" => "OpenCodex".to_string(),
        "synthetic" => "Synthetic".to_string(),
        "vertexai" => "Vertex AI".to_string(),
        "abacus" => "Abacus".to_string(),
        _ => {
            let mut chars = raw_id.chars();
            match chars.next() {
                Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
    }
}

pub fn select_overview(
    overview: Option<&QuotaOverview>,
    enabled: bool,
    now_ms: i64,
) -> Option<QuotaOverview> {
    let ov = overview?;
    (enabled && now_ms - ov.updated_at <= OVERVIEW_STALE_MS).then(|| ov.clone())
}

pub fn parse_usage(json: &str, exit_code: i32) -> Result<Vec<QuotaProvider>, String> {
    let doc: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let arr = doc
        .as_array()
        .ok_or_else(|| "Expected a CodexBar provider array".to_string())?;
    let mut providers = Vec::new();
    let mut seen = HashSet::new();

    for item in arr {
        let Some(raw_id) = item
            .get("provider")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("cli"))
        else {
            continue;
        };
        let id = raw_id.to_ascii_lowercase();
        if !seen.insert(id.clone()) {
            continue;
        }
        let name = display_name(raw_id);
        let usage = item.get("usage");
        let pace = item.get("pace");
        let err_val = item.get("error");
        let mut message = match err_val {
            Some(Value::String(s)) => Some(s.clone()),
            Some(Value::Object(o)) => Some(
                o.get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("CodexBar provider unavailable")
                    .to_string(),
            ),
            _ => None,
        };
        let labels = item.get("rateWindowLabels");
        let mut limits = Vec::new();

        for slot in ["primary", "secondary", "tertiary"] {
            if let Some(w) = usage.and_then(|u| u.get(slot)) {
                push_window(&mut limits, w, slot, labels, pace.and_then(|p| p.get(slot)));
            }
        }
        if let Some(extra) = usage
            .and_then(|u| u.get("extraRateWindows"))
            .and_then(Value::as_array)
        {
            for ew in extra {
                let title = ew
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("Additional limit");
                if let Some(w) = ew.get("window") {
                    push_window(&mut limits, w, title, labels, None);
                }
            }
        }

        let plan = usage
            .and_then(|u| u.get("loginMethod"))
            .and_then(Value::as_str)
            .or_else(|| {
                usage
                    .and_then(|u| u.get("planObservation"))
                    .and_then(|p| p.get("rawPlan"))
                    .and_then(Value::as_str)
            })
            .map(str::to_string)
            .unwrap_or_else(|| name.clone());

        let extra = item
            .get("credits")
            .and_then(|c| c.get("remaining"))
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .map(|c| {
                let rounded = (c * 100.0).round() / 100.0;
                if (rounded - rounded.round()).abs() < 1e-6 {
                    format!("Credits: {}", rounded.round() as i64)
                } else {
                    format!("Credits: {}", format!("{rounded:.2}").trim_end_matches('0'))
                }
            });

        let updated_at = usage
            .and_then(|u| u.get("updatedAt"))
            .and_then(Value::as_str)
            .and_then(parse_iso_ms)
            .or_else(|| {
                item.get("updatedAt")
                    .and_then(Value::as_str)
                    .and_then(parse_iso_ms)
            })
            .unwrap_or_else(now_epoch_ms);

        if message.is_none() && limits.is_empty() {
            message = Some("CodexBar returned no measured limits".to_string());
        }

        providers.push(QuotaProvider {
            id,
            name,
            plan,
            limits,
            extra,
            updated_at: Some(updated_at),
            error: message,
            codex: None,
            source: "codexbar".to_string(),
        });
    }

    if exit_code != 0 && providers.is_empty() {
        return Err(format!("CodexBar exited with code {exit_code}"));
    }
    Ok(providers)
}

fn push_window(
    out: &mut Vec<QuotaLimit>,
    window: &Value,
    label_key: &str,
    labels: Option<&Value>,
    pace: Option<&Value>,
) {
    if window
        .get("isSyntheticPlaceholder")
        .and_then(Value::as_bool)
        == Some(true)
    {
        return;
    }
    let Some(raw_pct) = window
        .get("usedPercent")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
    else {
        return;
    };
    let mins = window
        .get("windowMinutes")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite());
    let title = labels
        .and_then(|l| l.get(label_key))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            if matches!(label_key, "primary" | "secondary" | "tertiary") {
                match mins {
                    Some(m) if (m - 300.0).abs() < 0.001 => "5-hour session".to_string(),
                    Some(m) if (m - 10080.0).abs() < 0.001 => "Weekly".to_string(),
                    Some(m) if m > 0.0 => {
                        let hrs = (m / 60.0 * 10.0).round() / 10.0;
                        if (hrs - hrs.round()).abs() < 1e-6 {
                            format!("{}-hour", hrs.round() as i64)
                        } else {
                            format!("{hrs:.1}-hour")
                        }
                    }
                    _ => match label_key {
                        "primary" => "Primary limit".to_string(),
                        "secondary" => "Secondary limit".to_string(),
                        _ => "Additional limit".to_string(),
                    },
                }
            } else {
                label_key.to_string()
            }
        });
    let pct = raw_pct.max(0.0);
    let reset_desc = window
        .get("resetDescription")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let delta_percent = pace
        .and_then(|p| p.get("deltaPercent"))
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite());
    let expected_percent = pace
        .and_then(|p| p.get("expectedUsedPercent"))
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite());
    let pace_on_track = pace
        .and_then(|p| p.get("willLastToReset"))
        .and_then(Value::as_bool);
    let severity = if pct >= 95.0 {
        "critical"
    } else if pct >= 80.0 {
        "warning"
    } else {
        "normal"
    };
    out.push(QuotaLimit {
        label: title,
        percent: pct,
        resets_at: window
            .get("resetsAt")
            .and_then(Value::as_str)
            .and_then(parse_iso_ms),
        window_sec: mins
            .filter(|&m| m > 0.0 && m <= 525_600.0)
            .map(|m| (m * 60.0) as i64),
        severity: severity.to_string(),
        reset_description: reset_desc,
        delta_percent,
        expected_percent,
        pace_on_track,
    });
}

pub fn parse_cost(
    json: &str,
    exit_code: i32,
    reference_date: Option<Date>,
) -> Result<Option<QuotaOverview>, String> {
    let doc: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let arr = doc
        .as_array()
        .ok_or_else(|| "Expected a CodexBar cost array".to_string())?;

    let mut items = Vec::new();
    let mut min_window: Option<i32> = None;
    for item in arr {
        let Some(raw_id) = item
            .get("provider")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("cli"))
        else {
            continue;
        };
        let id = raw_id.to_ascii_lowercase();
        items.push((item, raw_id.to_string(), id));
        let totals = item.get("totals");
        let daily = item.get("daily");
        let has_data = f64_opt(item.get("last30DaysCostUSD"))
            .or_else(|| f64_opt(totals.and_then(|t| t.get("totalCost"))))
            .unwrap_or(0.0)
            > 0.0
            || f64_opt(item.get("last30DaysTokens"))
                .or_else(|| f64_opt(totals.and_then(|t| t.get("totalTokens"))))
                .unwrap_or(0.0)
                > 0.0
            || daily
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
        if !has_data {
            continue;
        }
        let item_win = f64_opt(item.get("historyDays"))
            .filter(|&h| h >= 1.0)
            .map(|h| (h as i32).min(30))
            .unwrap_or(30);
        min_window = Some(min_window.map_or(item_win, |cur| cur.min(item_win)));
    }

    let window_days = min_window.unwrap_or(30);
    let mut subs: Vec<QuotaSubscriptionCost> = Vec::new();
    let mut models: HashMap<(String, String, String), QuotaTopModelCost> = HashMap::new();
    let date_fmt = time::format_description::parse_borrowed::<2>("[year]-[month]-[day]").ok();

    for (item, raw_id, id) in items {
        let name = display_name(&raw_id);
        let currency = item
            .get("currencyCode")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "USD".to_string());
        let totals = item.get("totals");
        let mut parsed_daily = Vec::new();
        if let Some(arr) = item.get("daily").and_then(Value::as_array)
            && let Some(ref fmt) = date_fmt
        {
            for d in arr {
                if let Some(ds) = d.get("date").and_then(Value::as_str)
                    && let Ok(date) = Date::parse(ds, fmt)
                {
                    let cost = f64_opt(d.get("totalCost")).unwrap_or(0.0);
                    let tok = f64_opt(d.get("totalTokens")).unwrap_or(0.0) as i64;
                    parsed_daily.push((date, cost, tok, d.get("modelBreakdowns")));
                }
            }
        }
        let anchor_date = reference_date
            .or_else(|| {
                item.get("updatedAt")
                    .and_then(Value::as_str)
                    .and_then(parse_iso_ms)
                    .and_then(|ms| OffsetDateTime::from_unix_timestamp(ms.div_euclid(1000)).ok())
                    .map(|dt| dt.date())
            })
            .or_else(|| parsed_daily.iter().map(|(d, _, _, _)| *d).max())
            .unwrap_or_else(|| OffsetDateTime::now_utc().date());
        let window_start = anchor_date - time::Duration::days((window_days - 1) as i64);

        let mut daily_cost = 0.0;
        let mut daily_tok = 0i64;
        let mut has_filtered_daily = false;
        let mut item_models = Vec::new();
        for (date, c, t, bds) in parsed_daily {
            if date < window_start || date > anchor_date {
                continue;
            }
            has_filtered_daily = true;
            daily_cost += c;
            daily_tok += t;
            if let Some(arr) = bds.and_then(Value::as_array) {
                for m in arr {
                    if let Some(mn) = m
                        .get("modelName")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        let mc = f64_opt(m.get("cost")).unwrap_or(0.0).max(0.0);
                        let mt = (f64_opt(m.get("totalTokens")).unwrap_or(0.0) as i64).max(0);
                        item_models.push((mn.to_string(), mc, mt));
                    }
                }
            }
        }

        let hist_days = f64_opt(item.get("historyDays"))
            .filter(|&h| h >= 1.0)
            .map(|h| h as i32);
        let (raw_cost, raw_tok) =
            if hist_days == Some(window_days) || (hist_days.is_none() && window_days == 30) {
                (
                    f64_opt(item.get("last30DaysCostUSD"))
                        .or_else(|| f64_opt(totals.and_then(|t| t.get("totalCost"))))
                        .or_else(|| has_filtered_daily.then_some(daily_cost)),
                    f64_opt(item.get("last30DaysTokens"))
                        .or_else(|| f64_opt(totals.and_then(|t| t.get("totalTokens"))))
                        .map(|t| t as i64)
                        .or_else(|| has_filtered_daily.then_some(daily_tok)),
                )
            } else if hist_days.is_some_and(|h| h > 30) && window_days == 30 {
                (
                    f64_opt(item.get("last30DaysCostUSD"))
                        .or_else(|| has_filtered_daily.then_some(daily_cost)),
                    f64_opt(item.get("last30DaysTokens"))
                        .map(|t| t as i64)
                        .or_else(|| has_filtered_daily.then_some(daily_tok)),
                )
            } else {
                if !has_filtered_daily {
                    continue;
                }
                (Some(daily_cost), Some(daily_tok))
            };

        if raw_cost.is_none() && raw_tok.is_none() {
            continue;
        }
        let cost = raw_cost.unwrap_or(0.0).max(0.0);
        let tok = raw_tok.unwrap_or(0).max(0);
        if cost <= 0.0 && tok <= 0 && !has_filtered_daily {
            continue;
        }
        let sess_cost = f64_opt(item.get("sessionCostUSD")).unwrap_or(0.0).max(0.0);
        let sess_tok = (f64_opt(item.get("sessionTokens")).unwrap_or(0.0) as i64).max(0);
        subs.push(QuotaSubscriptionCost {
            id: id.clone(),
            name: name.clone(),
            tokens: tok,
            cost,
            currency_code: currency.clone(),
            session_cost: sess_cost,
            session_tokens: sess_tok,
        });

        for (mn, mc, mt) in item_models {
            let key = (id.clone(), mn.to_ascii_lowercase(), currency.clone());
            let entry = models.entry(key).or_insert_with(|| QuotaTopModelCost {
                model_name: mn,
                provider_id: id.clone(),
                provider_name: name.clone(),
                cost: 0.0,
                tokens: 0,
                currency_code: currency.clone(),
            });
            entry.cost += mc;
            entry.tokens += mt;
        }
    }

    if subs.is_empty() {
        if exit_code != 0 {
            return Err(format!("CodexBar cost exited with code {exit_code}"));
        }
        return Ok(None);
    }

    let mut cur_groups: HashMap<String, (usize, f64)> = HashMap::new();
    for s in &subs {
        let e = cur_groups
            .entry(s.currency_code.clone())
            .or_insert((0, 0.0));
        e.0 += 1;
        e.1 += s.cost;
    }
    let overview_currency = cur_groups
        .into_iter()
        .max_by(|(ka, (ca, sa)), (kb, (cb, sb))| {
            ca.cmp(cb)
                .then_with(|| (ka == "USD").cmp(&(kb == "USD")))
                .then_with(|| sa.partial_cmp(sb).unwrap_or(std::cmp::Ordering::Equal))
        })
        .map(|(k, _)| k)
        .unwrap_or_else(|| "USD".to_string());

    let total_cost: f64 = subs
        .iter()
        .filter(|s| s.currency_code == overview_currency)
        .map(|s| s.cost)
        .sum();
    let total_tokens: i64 = subs
        .iter()
        .filter(|s| s.currency_code == overview_currency)
        .map(|s| s.tokens)
        .sum();
    subs.sort_by(|a, b| {
        (b.currency_code == overview_currency)
            .cmp(&(a.currency_code == overview_currency))
            .then_with(|| {
                b.cost
                    .partial_cmp(&a.cost)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| b.tokens.cmp(&a.tokens))
    });
    let mut top_models: Vec<QuotaTopModelCost> = models
        .into_values()
        .filter(|m| m.currency_code == overview_currency)
        .collect();
    top_models.sort_by(|a, b| {
        b.cost
            .partial_cmp(&a.cost)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.tokens.cmp(&a.tokens))
    });
    top_models.truncate(6);

    Ok(Some(QuotaOverview {
        total_tokens,
        total_cost,
        currency_code: overview_currency,
        window_days,
        provider_count: subs.len(),
        updated_at: now_epoch_ms(),
        subscriptions: subs,
        top_models,
    }))
}

fn f64_opt(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64).filter(|n| n.is_finite())
}

pub fn held_reading(previous: Option<&QuotaProvider>, now_ms: i64) -> Option<QuotaProvider> {
    let prev = previous?;
    if prev.error.is_some() || prev.limits.is_empty() {
        return None;
    }
    let at = prev.updated_at?;
    if now_ms - at > LAST_GOOD_HOLD_MS {
        return None;
    }
    let limits: Vec<QuotaLimit> = prev
        .limits
        .iter()
        .filter(|l| l.resets_at.is_none_or(|r| r > now_ms))
        .cloned()
        .collect();
    if limits.is_empty() {
        return None;
    }
    let mut out = prev.clone();
    out.limits = limits;
    Some(out)
}

pub fn merge_external(
    previous: &[QuotaProvider],
    latest: &[QuotaProvider],
    now_ms: i64,
) -> Vec<QuotaProvider> {
    let mut list = Vec::with_capacity(latest.len());
    for p in latest {
        let old = previous.iter().find(|o| o.id == p.id);
        if p.error.is_none() && !p.limits.is_empty() {
            list.push(p.clone());
            continue;
        }
        if let Some(held) = held_reading(old, now_ms) {
            list.push(held);
            continue;
        }
        if p.limits.is_empty()
            && let Some(prev) = old
        {
            let mut next = prev.clone();
            next.error = Some(
                p.error
                    .clone()
                    .unwrap_or_else(|| "CodexBar returned no data".to_string()),
            );
            list.push(next);
        } else {
            list.push(p.clone());
        }
    }
    for old in previous {
        if !latest.iter().any(|p| p.id == old.id) {
            let mut next = old.clone();
            next.limits.clear();
            next.error = Some("CodexBar omitted this provider".to_string());
            list.push(next);
        }
    }
    list
}

pub fn select_provider(
    local: Option<QuotaProvider>,
    external: Option<&QuotaProvider>,
    now_ms: i64,
) -> Option<QuotaProvider> {
    let local_codex = local.as_ref().and_then(|l| l.codex.clone());
    if let Some(ext) = external
        && ext.error.is_none()
        && !ext.limits.is_empty()
        && let Some(upd) = ext.updated_at
        && now_ms - upd <= FRESH_EXTERNAL_MS
    {
        let mut out = ext.clone();
        out.codex = local_codex;
        return Some(out);
    }
    if let Some(loc) = local.as_ref()
        && loc.error.is_none()
        && !loc.limits.is_empty()
    {
        return local;
    }
    if let Some(mut held) = held_reading(external, now_ms) {
        held.codex = local_codex;
        return Some(held);
    }
    if let Some(ext) = external {
        let mut out = ext.clone();
        if out.error.is_none() {
            out.error = Some("CodexBar data is stale".to_string());
        }
        out.codex = local_codex;
        return Some(out);
    }
    local
}

pub fn grok_select(
    local: Option<QuotaProvider>,
    external: Option<&QuotaProvider>,
    now_ms: i64,
) -> Option<QuotaProvider> {
    let fresh_ext = external.is_some_and(|e| {
        e.error.is_none()
            && !e.limits.is_empty()
            && e.updated_at
                .is_some_and(|u| now_ms - u <= FRESH_EXTERNAL_MS)
    });
    if !fresh_ext
        && let Some(ref loc) = local
        && loc.error.is_none()
        && loc.limits.is_empty()
        && loc.extra.is_some()
    {
        return local;
    }
    select_provider(local, external, now_ms)
}

pub fn antigravity_select(
    local: Option<QuotaProvider>,
    external: Option<&QuotaProvider>,
    now_ms: i64,
) -> Option<QuotaProvider> {
    let fresh_ext = external.is_some_and(|e| {
        e.error.is_none()
            && !e.limits.is_empty()
            && e.updated_at
                .is_some_and(|u| now_ms - u <= FRESH_EXTERNAL_MS)
    });
    if fresh_ext
        && let Some(ext) = external
        && let Some(mut loc) = local.clone()
        && loc.error.is_none()
        && !loc.limits.is_empty()
        && has_gemini_limit(&loc)
        && !has_gemini_limit(ext)
    {
        if is_generic_agy_plan(&loc.plan) && !is_generic_agy_plan(&ext.plan) {
            loc.plan = ext.plan.clone();
        }
        if loc.extra.is_none() {
            loc.extra = ext.extra.clone();
        }
        return Some(loc);
    }
    select_provider(local, external, now_ms)
}

fn has_gemini_limit(p: &QuotaProvider) -> bool {
    p.limits
        .iter()
        .any(|l| l.label.to_ascii_lowercase().contains("gemini"))
}

fn is_generic_agy_plan(plan: &str) -> bool {
    let t = plan.trim();
    t.is_empty() || t.eq_ignore_ascii_case("antigravity")
}

fn run_codexbar(exe: &Path, args: &[&str]) -> Result<(String, i32), String> {
    let out = run_command_bounded(exe, args, CLI_TIMEOUT, MAX_CLI_STDOUT, MAX_CLI_STDERR)?;
    Ok((out.stdout, out.exit_code))
}

#[derive(Default)]
pub struct CodexBarState {
    pub external: Vec<QuotaProvider>,
    pub overview: Option<QuotaOverview>,
    next_usage_ms: i64,
    next_overview_ms: i64,
}

impl CodexBarState {
    pub fn force_refresh(&mut self) {
        self.next_usage_ms = 0;
        self.next_overview_ms = 0;
    }

    pub fn is_usage_due(&self, now_ms: i64) -> bool {
        now_ms >= self.next_usage_ms
    }

    pub fn is_overview_due(&self, enabled: bool, now_ms: i64) -> bool {
        enabled && now_ms >= self.next_overview_ms
    }

    pub fn tick_usage(&mut self, now_ms: i64) {
        if now_ms < self.next_usage_ms {
            return;
        }
        let Some(exe) = resolve_cli_path("codexbar") else {
            for p in &mut self.external {
                p.error = Some("CodexBar is not installed".to_string());
            }
            self.next_usage_ms = now_ms + USAGE_INTERVAL_MS;
            return;
        };
        match run_codexbar(&exe, &["usage", "--json"])
            .and_then(|(out, code)| parse_usage(&out, code))
        {
            Ok(latest) => {
                self.external = merge_external(&self.external, &latest, now_ms);
                self.next_usage_ms = now_ms + USAGE_INTERVAL_MS;
            }
            Err(_) => {
                for p in &mut self.external {
                    if p.limits.is_empty() {
                        p.error = Some("CodexBar refresh failed".to_string());
                    }
                }
                self.next_usage_ms = now_ms + USAGE_FAIL_INTERVAL_MS;
            }
        }
    }

    pub fn tick_overview(&mut self, enabled: bool, now_ms: i64) {
        if !enabled {
            self.overview = None;
            self.next_overview_ms = 0;
            return;
        }
        if now_ms < self.next_overview_ms {
            return;
        }
        let latest = resolve_cli_path("codexbar").and_then(|exe| {
            run_codexbar(&exe, &["cost", "--days", "30", "--format", "json"])
                .ok()
                .and_then(|(out, code)| parse_cost(&out, code, None).ok().flatten())
        });
        if let Some(ov) = latest {
            self.overview = Some(ov);
            self.next_overview_ms = now_ms + OVERVIEW_INTERVAL_MS;
        } else {
            if self
                .overview
                .as_ref()
                .is_some_and(|o| now_ms - o.updated_at > OVERVIEW_STALE_MS)
            {
                self.overview = None;
            }
            self.next_overview_ms = now_ms + OVERVIEW_FAIL_INTERVAL_MS;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codexbar_usage_and_cost_overview() {
        let usage_json = r#"[
            {
                "provider": "cursor",
                "usage": {
                    "loginMethod": "Pro",
                    "updatedAt": "2026-12-12T05:00:00Z",
                    "primary": { "usedPercent": 64, "windowMinutes": 10080, "resetsAt": "2026-12-19T00:00:00Z" }
                },
                "credits": { "remaining": 25.5 }
            }
        ]"#;
        let list = parse_usage(usage_json, 0).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "cursor");
        assert_eq!(list[0].name, "Cursor");
        assert_eq!(list[0].plan, "Pro");
        assert_eq!(list[0].limits[0].label, "Weekly");
        assert_eq!(list[0].extra.as_deref(), Some("Credits: 25.5"));

        let cost_json = r#"[
            {
                "provider": "claude",
                "currencyCode": "USD",
                "last30DaysCostUSD": 42.5,
                "last30DaysTokens": 1500000,
                "daily": [
                    {
                        "date": "2026-12-12",
                        "totalCost": 10.0,
                        "totalTokens": 500000,
                        "modelBreakdowns": [
                            { "modelName": "claude-opus-4", "cost": 10.0, "totalTokens": 500000 }
                        ]
                    }
                ]
            },
            {
                "provider": "codex",
                "currencyCode": "USD",
                "last30DaysCostUSD": 12.0,
                "last30DaysTokens": 800000
            }
        ]"#;
        let fmt = time::format_description::parse_borrowed::<2>("[year]-[month]-[day]").unwrap();
        let ref_date = Date::parse("2026-12-12", &fmt).unwrap();
        let ov = parse_cost(cost_json, 0, Some(ref_date)).unwrap().unwrap();
        assert_eq!(ov.currency_code, "USD");
        assert_eq!(ov.window_days, 30);
        assert_eq!(ov.provider_count, 2);
        assert!((ov.total_cost - 54.5).abs() < 1e-6);
        assert_eq!(ov.total_tokens, 2_300_000);
        assert_eq!(ov.top_models.len(), 1);
        assert_eq!(ov.top_models[0].model_name, "claude-opus-4");
    }
}
