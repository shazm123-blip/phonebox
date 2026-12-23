//! AI subscription quota monitor (`agent/PhoneBox.Agent/QuotaMonitor.cs` & `CodexQuota.cs`).
//!
//! Demand-cached (30 s TTL, zero idle background wakeups):
//! - Codex local rollout tail (`~/.codex/sessions/**/rollout-*.jsonl`, last 1 MiB) + window rollover
//! - Opt-in live Codex CLI JSON-RPC (`codex app-server`, `account/rateLimits/read`)
//! - Claude Code local cache (`~/Library/Application Support/PhoneBox/claude-quota.json`)

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value, json};

use crate::claude_quota::{ClaudeAccountState, ExtraClaudeTracker, read_claude_cache};
use crate::codex_quota::{CODEX_LIVE_STALE_MS, CodexLiveState};
use crate::codexbar::{
    CodexBarState, FRESH_EXTERNAL_MS, QuotaOverview, antigravity_select, grok_select,
    select_overview, select_provider,
};
use crate::grok_quota::{GrokQuotaState, default_auth_path as default_grok_auth_path};
use crate::http_client::{show_provider_quota, show_quota_overview};
use crate::sessions::codex_sessions_root;
use crate::time_util::{now_epoch_ms, parse_iso_ms, system_time_to_epoch_ms};
use crate::vibe_quota::VibeQuotaState;

const TAIL_BYTES: u64 = 1 << 20; // 1 MiB
const REFRESH_TTL: Duration = Duration::from_secs(30);

/// Serializes integer-valued `f64`s without `.0`, matching `.NET System.Text.Json`.
fn serialize_dotnet_f64<S: Serializer>(v: &f64, s: S) -> Result<S::Ok, S::Error> {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 1e15 {
        s.serialize_i64(*v as i64)
    } else {
        s.serialize_f64(*v)
    }
}

fn serialize_opt_dotnet_f64<S: Serializer>(v: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(n) => serialize_dotnet_f64(n, s),
        None => s.serialize_none(),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaLimit {
    pub label: String,
    #[serde(serialize_with = "serialize_dotnet_f64")]
    pub percent: f64,
    pub resets_at: Option<i64>,
    pub window_sec: Option<i64>,
    pub severity: String,
    pub reset_description: Option<String>,
    #[serde(serialize_with = "serialize_opt_dotnet_f64")]
    pub delta_percent: Option<f64>,
    #[serde(serialize_with = "serialize_opt_dotnet_f64")]
    pub expected_percent: Option<f64>,
    pub pace_on_track: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexUsage {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub total_input: Option<i64>,
    pub total_cached: Option<i64>,
    pub total_output: Option<i64>,
    pub total_reasoning: Option<i64>,
    pub total_tokens: Option<i64>,
    pub last_input: Option<i64>,
    pub last_output: Option<i64>,
    pub context_window: Option<i64>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaProvider {
    pub id: String,
    pub name: String,
    pub plan: String,
    pub limits: Vec<QuotaLimit>,
    pub extra: Option<String>,
    pub updated_at: Option<i64>,
    pub error: Option<String>,
    pub codex: Option<CodexUsage>,
    pub source: String,
}

fn str_prop<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

fn num_prop(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64).filter(|n| n.is_finite())
}

fn i64_prop(v: &Value, k: &str) -> Option<i64> {
    v.get(k).and_then(Value::as_i64)
}

/// Formats an integer with ASCII thousands separators (`66312` -> `"66,312"`).
pub fn format_thousands(n: i64) -> String {
    let neg = n < 0;
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + usize::from(neg));
    if neg {
        out.push('-');
    }
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn read_tail_lines(path: &Path) -> Option<(String, bool)> {
    let mut f = File::open(path).ok()?;
    let file_len = f.metadata().ok()?.len();
    let len = file_len.min(TAIL_BYTES);
    f.seek(SeekFrom::Start(file_len - len)).ok()?;
    let mut buf = vec![0u8; len as usize];
    f.read_exact(&mut buf).ok()?;
    let sliced = file_len > len;
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if !sliced && text.starts_with('\u{FEFF}') {
        text.remove(0);
    }
    Some((text, sliced))
}

fn last_line_in_tail<'a>(text: &'a str, sliced: bool, needle: &str) -> Option<&'a str> {
    let min_idx = usize::from(sliced);
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.len() <= min_idx {
        return None;
    }
    for line in lines.drain(min_idx..).rev() {
        if !line.contains(needle) || !line.contains("\"primary\"") {
            continue;
        }
        if serde_json::from_str::<Value>(line).is_ok() {
            return Some(line);
        }
    }
    None
}

fn parse_codex_usage_from_tail(
    text: &str,
    sliced: bool,
    fallback_updated_at: i64,
) -> Option<CodexUsage> {
    let lines: Vec<&str> = text.split('\n').collect();
    let min_idx = usize::from(sliced);
    let mut model: Option<String> = None;
    let mut effort: Option<String> = None;
    let mut info: Option<Value> = None;
    let mut updated_at = fallback_updated_at;

    for &line in lines[min_idx..].iter().rev() {
        if info.is_some() && model.is_some() {
            break;
        }
        if !line.contains("\"token_count\"") && !line.contains("\"turn_context\"") {
            continue;
        }
        let Ok(root) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(payload) = root.get("payload") else {
            continue;
        };
        if info.is_none()
            && str_prop(payload, "type") == Some("token_count")
            && let Some(ti) = payload.get("info").filter(|v| v.is_object())
        {
            info = Some(ti.clone());
            if let Some(ts) = str_prop(&root, "timestamp").and_then(parse_iso_ms) {
                updated_at = ts;
            }
        }
        if model.is_none() && str_prop(&root, "type") == Some("turn_context") {
            model = str_prop(payload, "model").map(str::to_string);
            effort = str_prop(payload, "effort").map(str::to_string);
        }
    }

    if info.is_none() && model.is_none() {
        return None;
    }
    let token = info.as_ref();
    let total = token.and_then(|t| t.get("total_token_usage"));
    let last = token.and_then(|t| t.get("last_token_usage"));
    Some(CodexUsage {
        model,
        effort,
        total_input: total.and_then(|t| i64_prop(t, "input_tokens")),
        total_cached: total.and_then(|t| i64_prop(t, "cached_input_tokens")),
        total_output: total.and_then(|t| i64_prop(t, "output_tokens")),
        total_reasoning: total.and_then(|t| i64_prop(t, "reasoning_output_tokens")),
        total_tokens: total.and_then(|t| i64_prop(t, "total_tokens")),
        last_input: last.and_then(|l| i64_prop(l, "input_tokens")),
        last_output: last.and_then(|l| i64_prop(l, "output_tokens")),
        context_window: token.and_then(|t| i64_prop(t, "model_context_window")),
        updated_at,
    })
}

fn is_numeric_date_dir(name: &str) -> bool {
    (name.len() == 4 || name.len() == 2) && name.bytes().all(|b| b.is_ascii_digit())
}

/// Walks `~/.codex/sessions/YYYY/MM/DD` newest-first so old year/month/day trees are pruned
/// as soon as enough recent rollout files are collected (`MAX_COLLECT = 16`).
fn collect_recent_rollouts(dir: &Path, out: &mut Vec<(PathBuf, i64)>, dated_count: &mut usize) {
    const MAX_DATED_COLLECT: usize = 16;
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut subdirs: Vec<(String, PathBuf, bool)> = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let numeric = is_numeric_date_dir(&name);
            subdirs.push((name, p, numeric));
        } else if meta.is_file()
            && let Some(name) = p.file_name().and_then(|s| s.to_str())
            && name.starts_with("rollout-")
            && name.ends_with(".jsonl")
            && let Ok(mtime) = meta.modified()
        {
            out.push((p, system_time_to_epoch_ms(mtime)));
            *dated_count += 1;
        }
    }
    // Sort subdirectories descending so newest YYYY/MM/DD directories are visited first.
    subdirs.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, sub, numeric) in subdirs {
        if numeric && *dated_count >= MAX_DATED_COLLECT {
            continue;
        }
        collect_recent_rollouts(&sub, out, dated_count);
    }
}

/// Prefer valid snapshots by sample time, not the last write to the transcript.
/// Reads each rollout tail at most ONCE for both `rate_limits` and `CodexUsage`.
pub fn read_codex_local(root: &Path) -> Option<QuotaProvider> {
    read_codex_at(root, now_epoch_ms())
}

fn current_limit(limit: &QuotaLimit, sample: Option<i64>, now: i64) -> bool {
    match limit.resets_at {
        Some(end) => end > now,
        None => sample.is_some_and(|at| {
            let window = limit.window_sec.filter(|&s| s > 0).unwrap_or(300);
            at.saturating_add(window.saturating_mul(1000)) > now
        }),
    }
}

/// One-way fingerprint for matching Codex rollouts from the same account across
/// directories (`~/.codex`, Cindy accounts, etc.) without storing or exposing raw IDs.
pub(crate) fn codex_account_key(account_id: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"codex-account:");
    h.update(account_id.as_bytes());
    hex::encode(&h.finalize()[..8])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodexAccountScope {
    pub(crate) home: PathBuf,
    pub(crate) account_key: Option<String>,
}

fn read_codex_rollout_account(path: &Path) -> Option<String> {
    use std::io::{BufRead, BufReader, Read};
    const MAX_META_BYTES: u64 = 512 * 1024;
    let f = fs::File::open(path).ok()?;
    let mut reader = BufReader::new(f).take(MAX_META_BYTES);
    let mut line = Vec::new();
    let n = reader.read_until(b'\n', &mut line).ok()?;
    if n == 0 {
        return None;
    }
    let raw = line.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&line);
    let doc: Value = serde_json::from_slice(raw).ok()?;
    if doc.get("type").and_then(Value::as_str) != Some("session_meta") {
        return None;
    }
    doc.get("payload")
        .and_then(|p| p.get("creator_account_id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(codex_account_key)
}

fn read_codex_at(root: &Path, now: i64) -> Option<QuotaProvider> {
    read_codex_at_matching(root, now, None).map(|(p, _)| p)
}

fn read_codex_at_matching(
    root: &Path,
    now: i64,
    required_account: Option<&str>,
) -> Option<(QuotaProvider, Option<PathBuf>)> {
    if !root.is_dir() {
        return None;
    }
    let mut files = Vec::new();
    let mut dated_count = 0usize;
    collect_recent_rollouts(root, &mut files, &mut dated_count);
    files.sort_by_key(|a| std::cmp::Reverse(a.1));

    let mut best: Option<(QuotaProvider, PathBuf)> = None;
    for (path, mtime_ms) in files.into_iter().take(5) {
        let Some((text, sliced)) = read_tail_lines(&path) else {
            continue;
        };
        let Some(line) = last_line_in_tail(&text, sliced, "\"rate_limits\"") else {
            continue;
        };
        let Ok(doc) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(rl) = doc
            .get("payload")
            .and_then(|p| p.get("rate_limits"))
            .filter(|v| v.is_object())
        else {
            continue;
        };

        // Later output may touch the rollout without refreshing its quota snapshot.
        let quota_at = doc["timestamp"]
            .as_str()
            .and_then(parse_iso_ms)
            .unwrap_or(mtime_ms);
        let mut limits = Vec::new();
        for key in ["primary", "secondary"] {
            let Some(w) = rl.get(key).filter(|v| v.is_object()) else {
                continue;
            };
            let mins = num_prop(w, "window_minutes").unwrap_or(0.0) as i64;
            let label = match mins {
                300 => "5-hour".to_string(),
                10080 => "Weekly".to_string(),
                m if m >= 1440 => format!("{}-day", m / 1440),
                m if m > 0 => format!("{}-hour", m / 60),
                _ => key.to_string(),
            };
            let resets = i64_prop(w, "resets_at").map(|r| r * 1000).or_else(|| {
                num_prop(w, "resets_in_seconds").map(|rs| quota_at + (rs * 1000.0) as i64)
            });
            let Some(pct) = num_prop(w, "used_percent").filter(|v| (0.0..=100.).contains(v)) else {
                continue;
            };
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
                resets_at: resets,
                window_sec: (mins > 0).then_some(mins * 60),
                severity: severity.to_string(),
                reset_description: None,
                delta_percent: None,
                expected_percent: None,
                pace_on_track: None,
            });
        }

        limits.retain(|l| current_limit(l, Some(quota_at), now));
        if limits.is_empty()
            || best
                .as_ref()
                .is_some_and(|(p, _)| p.updated_at >= Some(quota_at))
        {
            continue;
        }
        if let Some(target) = required_account
            && read_codex_rollout_account(&path).as_deref() != Some(target)
        {
            continue;
        }

        let mut extra: Option<String> = None;
        if let Some(cr) = rl.get("credits").filter(|v| v.is_object()) {
            if cr.get("unlimited").and_then(Value::as_bool) == Some(true) {
                extra = Some("Credits: unlimited".to_string());
            } else if cr.get("has_credits").and_then(Value::as_bool) == Some(true)
                && let Some(b) = str_prop(cr, "balance")
                && let Ok(bal) = b.parse::<f64>()
                && bal.is_finite()
            {
                extra = Some(format!("Credits: {}", format_thousands(bal.round() as i64)));
            } else if cr.get("has_credits").and_then(Value::as_bool) == Some(false) {
                extra = Some("Credits not enabled".to_string());
            }
        }
        let reached = limits.iter().any(|l| l.percent >= 100.0)
            || rl
                .get("rate_limit_reached_type")
                .is_some_and(Value::is_string)
            || rl.get("spend_control_reached").and_then(Value::as_bool) == Some(true);
        if reached {
            extra = Some(match extra {
                Some(x) if !x.is_empty() => format!("Limit reached · {x}"),
                _ => "Limit reached".to_string(),
            });
        }

        let plan = match str_prop(rl, "plan_type") {
            Some(pt) if !pt.is_empty() => {
                let mut chars = pt.chars();
                match chars.next() {
                    Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                    None => "Codex".to_string(),
                }
            }
            _ => "Codex".to_string(),
        };

        best = Some((
            QuotaProvider {
                id: "codex".to_string(),
                name: "Codex".to_string(),
                plan,
                limits,
                extra,
                updated_at: Some(quota_at),
                error: None,
                codex: parse_codex_usage_from_tail(&text, sliced, mtime_ms),
                source: "local".to_string(),
            },
            path,
        ));
    }

    best.map(|(p, path)| (p, Some(path))).or_else(|| {
        Some((
            QuotaProvider {
                id: "codex".to_string(),
                name: "Codex".to_string(),
                plan: "Codex".to_string(),
                limits: Vec::new(),
                extra: None,
                updated_at: None,
                error: Some("No current quota data in recent sessions".to_string()),
                codex: None,
                source: "local".to_string(),
            },
            None,
        ))
    })
}

// An explicitly configured home pins the account. Finder launches without
// CODEX_HOME may use a Cindy account when the default has no usable windows.
// When `scan_home` is set and the winning rollout carries a `creator_account_id`,
// sibling roots belonging to the exact same account can supply fresher limits.
fn local_codex_snapshot(
    root: &Path,
    fallback_home: Option<&Path>,
    scan_home: Option<&Path>,
    now: i64,
) -> Option<(PathBuf, QuotaProvider, Option<String>)> {
    let primary = read_codex_at_matching(root, now, None).map(|(p, path)| (root.to_owned(), p, path));
    let mut selected = if primary.as_ref().is_some_and(|(_, p, _)| !p.limits.is_empty()) {
        primary
    } else if let Some(home) = fallback_home {
        crate::sessions::discovery::cindy_codex_roots(home)
            .into_iter()
            .filter(|path| path != root)
            .filter_map(|path| read_codex_at_matching(&path, now, None).map(|(p, fp)| (path, p, fp)))
            .filter(|(_, p, _)| !p.limits.is_empty())
            .max_by_key(|(_, p, _)| p.updated_at)
            .or(primary)
    } else {
        primary
    }?;

    let mut account_key = selected.2.as_deref().and_then(read_codex_rollout_account);
    if !selected.1.limits.is_empty()
        && let (Some(target), Some(home)) = (account_key.as_deref(), scan_home)
    {
        let mut candidates = Vec::new();
        if let Some(default_sessions) = crate::sessions::discovery::directory(home, ".codex")
            .and_then(|d| crate::sessions::discovery::directory(&d, "sessions"))
        {
            candidates.push(default_sessions);
        }
        candidates.extend(crate::sessions::discovery::cindy_codex_roots(home));
        let mut fresher: Option<(PathBuf, QuotaProvider, Option<PathBuf>)> = None;
        for cand in candidates {
            if cand == selected.0 {
                continue;
            }
            let Some((cand_p, cand_path)) = read_codex_at_matching(&cand, now, Some(target)) else {
                continue;
            };
            let current_best_at = fresher
                .as_ref()
                .map_or(selected.1.updated_at, |(_, p, _)| p.updated_at);
            if cand_p.limits.is_empty() || cand_p.updated_at <= current_best_at {
                continue;
            }
            fresher = Some((cand, cand_p, cand_path));
        }
        if let Some((cand, cand_p, cand_path)) = fresher {
            account_key = Some(target.to_owned());
            selected = (cand, cand_p, cand_path);
        }
    }

    Some((selected.0, selected.1, account_key))
}

/// Exact port of `QuotaMonitor.Rolled` (`QuotaMonitor.cs:352-362`).
pub fn rolled(mut p: QuotaProvider, now_ms: i64) -> QuotaProvider {
    if !p
        .limits
        .iter()
        .any(|l| l.resets_at.is_some_and(|r| r <= now_ms))
    {
        return p;
    }
    for l in &mut p.limits {
        if l.resets_at.is_some_and(|r| r <= now_ms) {
            l.percent = 0.0;
            l.resets_at = None;
            l.severity = "normal".to_string();
            l.reset_description = None;
            l.delta_percent = None;
            l.expected_percent = None;
            l.pace_on_track = None;
        }
    }
    const REACHED: &str = "Limit reached";
    if p.source != "codex-app-server"
        && !p.limits.iter().any(|l| l.percent >= 100.0)
        && let Some(ref x) = p.extra
        && x.starts_with(REACHED)
    {
        // Match C#'s UTF-16 char-offset `x[(reached.Length + 3)..]` safely in UTF-8 (`" · "` is 3 chars / 4 bytes).
        let rest: String = x.chars().skip(REACHED.chars().count() + 3).collect();
        p.extra = if rest.is_empty() { None } else { Some(rest) };
    }
    p
}

#[derive(Default)]
struct PublishedQuotas {
    codex_local: Option<(PathBuf, QuotaProvider, Option<String>)>,
    codex_local_at: Option<Instant>,
    codex_live: Option<QuotaProvider>,
    codex_live_error: Option<String>,
    claude: Option<QuotaProvider>,
    extra_claude: Vec<QuotaProvider>,
    antigravity: Option<QuotaProvider>,
    grok: Option<QuotaProvider>,
    vibe: Option<QuotaProvider>,
    external: Vec<QuotaProvider>,
    overview: Option<QuotaOverview>,
    claude_cache_loaded: bool,
    last_bg_check: Option<Instant>,
}

struct QuotaWorker {
    claude: ClaudeAccountState,
    extra_claude: ExtraClaudeTracker,
    codex_live: CodexLiveState,
    antigravity: crate::antigravity::AntigravityState,
    grok: GrokQuotaState,
    vibe: VibeQuotaState,
    codexbar: CodexBarState,
}

impl QuotaWorker {
    fn any_due(&self, cfg: &Map<String, Value>, now_ms: i64) -> bool {
        let agy_enabled = crate::antigravity::show_antigravity_quota(cfg);
        let grok_enabled = show_provider_quota(cfg, "grok");
        let vibe_enabled = show_provider_quota(cfg, "vibe");
        let codex_live_enabled = is_codex_live_enabled(cfg);
        let overview_enabled = show_quota_overview(cfg);

        self.codexbar.is_usage_due(now_ms)
            || (overview_enabled && self.codexbar.is_overview_due(true, now_ms))
            || (!overview_enabled && self.codexbar.overview.is_some())
            || (agy_enabled && self.antigravity.is_due())
            || self.claude.is_due(now_ms)
            || self.extra_claude.is_any_due(cfg, now_ms)
            || (codex_live_enabled && self.codex_live.is_due(now_ms))
            || (!codex_live_enabled
                && (self.codex_live.live.is_some() || self.codex_live.error.is_some()))
            || (grok_enabled && self.grok.is_due(now_ms))
            || (!grok_enabled && self.grok.reading.is_some())
            || (vibe_enabled && self.vibe.is_due(now_ms))
            || (!vibe_enabled && self.vibe.reading.is_some())
    }
}

fn any_quota_wanted(cfg: &Map<String, Value>) -> bool {
    let has_widget = crate::http_client::enabled_widgets(cfg).iter().any(|w| {
        matches!(
            w.wtype.as_str(),
            "codexbar" | "quotas" | "quotaring" | "ai-usage"
        )
    });
    if has_widget {
        return true;
    }
    cfg.get("rules")
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter().any(|r| {
                r.get("enabled").and_then(Value::as_bool) != Some(false)
                    && r.get("when")
                        .and_then(Value::as_str)
                        .is_some_and(|w| w.contains("quota"))
            })
        })
}

/// Demand-cached `QuotaMonitor` (0 idle wakeups/s).
///
/// Fast local readers (Codex rollout, Claude cache) run inline in microseconds; network and CLI
/// providers (Claude OAuth API, Codex `app-server`, Antigravity RPC/CLI, Grok, Mistral Vibe,
/// CodexBar usage & cost overview) refresh on demand in a single non-blocking background worker.
pub struct QuotaMonitor {
    codex_root: PathBuf,
    fallback_home: Option<PathBuf>,
    pub(crate) scan_home: Option<PathBuf>,
    claude_cache_path: PathBuf,
    config: Option<Arc<pb_config::ConfigStore>>,
    active_refresh: bool,
    published: Mutex<PublishedQuotas>,
    worker: Mutex<QuotaWorker>,
    in_flight: AtomicBool,
    manual_refresh_pending: AtomicBool,
    on_update: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

fn is_codex_live_enabled(cfg: &Map<String, Value>) -> bool {
    let Some(cb) = cfg.get("codexBar").and_then(Value::as_object) else {
        return false;
    };
    let opted_in = cb
        .get("codexLiveQuota")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !opted_in {
        return false;
    }
    cb.get("providers")
        .and_then(Value::as_array)
        .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("codex")))
}

impl QuotaMonitor {
    pub fn new() -> Arc<Self> {
        Self::with_paths(
            codex_sessions_root(),
            pb_config::paths::local_dir().join("claude-quota.json"),
        )
    }

    pub fn with_config(config: Arc<pb_config::ConfigStore>) -> Arc<Self> {
        let local_dir = pb_config::paths::local_dir();
        let claude_cache_path = local_dir.join("claude-quota.json");
        let default_claude_creds = pb_config::paths::home_dir()
            .join(".claude")
            .join(".credentials.json");
        let worker = QuotaWorker {
            claude: ClaudeAccountState::new(
                default_claude_creds,
                Some("Claude Code-credentials".to_string()),
                claude_cache_path.clone(),
            ),
            extra_claude: ExtraClaudeTracker::default(),
            codex_live: CodexLiveState::default(),
            antigravity: crate::antigravity::AntigravityState::new(),
            grok: GrokQuotaState::new(default_grok_auth_path()),
            vibe: VibeQuotaState::default(),
            codexbar: CodexBarState::default(),
        };
        Arc::new(Self {
            codex_root: codex_sessions_root(),
            fallback_home: std::env::var("CODEX_HOME")
                .ok()
                .is_none_or(|v| v.trim().is_empty())
                .then(pb_config::paths::home_dir),
            scan_home: Some(pb_config::paths::home_dir()),
            claude_cache_path,
            config: Some(config),
            active_refresh: true,
            published: Mutex::new(PublishedQuotas::default()),
            worker: Mutex::new(worker),
            in_flight: AtomicBool::new(false),
            manual_refresh_pending: AtomicBool::new(false),
            on_update: Mutex::new(None),
        })
    }

    pub fn with_paths(codex_root: PathBuf, claude_cache_path: PathBuf) -> Arc<Self> {
        let worker = QuotaWorker {
            claude: ClaudeAccountState::new(PathBuf::new(), None, claude_cache_path.clone()),
            extra_claude: ExtraClaudeTracker::default(),
            codex_live: CodexLiveState::default(),
            antigravity: crate::antigravity::AntigravityState::new(),
            grok: GrokQuotaState::new(PathBuf::new()),
            vibe: VibeQuotaState::default(),
            codexbar: CodexBarState::default(),
        };
        Arc::new(Self {
            codex_root,
            fallback_home: None,
            scan_home: None,
            claude_cache_path,
            config: None,
            active_refresh: false,
            published: Mutex::new(PublishedQuotas::default()),
            worker: Mutex::new(worker),
            in_flight: AtomicBool::new(false),
            manual_refresh_pending: AtomicBool::new(false),
            on_update: Mutex::new(None),
        })
    }

    pub fn set_on_update(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut g) = self.on_update.lock() {
            *g = Some(cb);
        }
    }

    /// Kicks off an initial non-blocking refresh at startup only when a quota widget or rule is enabled.
    pub fn warm_if_enabled(self: &Arc<Self>) {
        if !self.active_refresh {
            return;
        }
        let wanted = self.config.as_ref().is_some_and(|cs| {
            let (cfg, _) = cs.get_cached();
            any_quota_wanted(&cfg)
        });
        if wanted {
            self.maybe_spawn_bg(true);
        }
    }

    pub fn on_manual_refresh(self: &Arc<Self>) {
        if let Ok(mut pub_g) = self.published.lock() {
            pub_g.codex_local_at = None;
            pub_g.last_bg_check = None;
        }
        if self.active_refresh {
            self.manual_refresh_pending.store(true, Ordering::SeqCst);
            self.maybe_spawn_bg(true);
        }
    }

    pub fn refresh_pending(&self) -> bool {
        self.in_flight.load(Ordering::SeqCst) || self.manual_refresh_pending.load(Ordering::SeqCst)
    }

    fn maybe_spawn_bg(self: &Arc<Self>, force: bool) {
        if !self.active_refresh {
            return;
        }
        if !force {
            let too_soon = self.published.lock().ok().is_some_and(|g| {
                g.last_bg_check
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
            });
            if too_soon {
                return;
            }
            if let Some(ref cfg_store) = self.config
                && let Ok(w) = self.worker.try_lock()
            {
                let (cfg, _) = cfg_store.get_cached();
                if !w.any_due(&cfg, now_epoch_ms()) {
                    if let Ok(mut g) = self.published.lock() {
                        g.last_bg_check = Some(Instant::now());
                    }
                    return;
                }
            }
        }
        if self
            .in_flight
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        if let Ok(mut g) = self.published.lock() {
            g.last_bg_check = Some(Instant::now());
        }
        let me = Arc::clone(self);
        thread::spawn(move || {
            me.run_bg_pass();
        });
    }

    fn run_bg_pass(self: &Arc<Self>) {
        let Some(ref cfg_store) = self.config else {
            self.in_flight.store(false, Ordering::SeqCst);
            return;
        };
        let (cfg, _) = cfg_store.get_cached();
        let manual = self.manual_refresh_pending.swap(false, Ordering::SeqCst);
        let now_ms = now_epoch_ms();

        let agy_enabled = crate::antigravity::show_antigravity_quota(&cfg);
        let grok_enabled = show_provider_quota(&cfg, "grok");
        let vibe_enabled = show_provider_quota(&cfg, "vibe");
        let codex_live_enabled = is_codex_live_enabled(&cfg);
        let overview_enabled = show_quota_overview(&cfg);
        let cache_dir = self
            .claude_cache_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();

        let mut did_work = manual;
        let (
            claude_r,
            extra_claude_r,
            codex_live_r,
            codex_live_err,
            agy_r,
            grok_r,
            vibe_r,
            external_r,
            overview_r,
        ) = {
            let mut w = self.worker.lock().unwrap_or_else(|e| e.into_inner());
            if manual {
                w.antigravity.on_manual_refresh();
                w.codexbar.force_refresh();
                w.codex_live.force_refresh();
                w.grok.force_refresh();
                w.vibe.force_refresh();
            }

            // 1. CodexBar CLI (only does work if `codexbar` is installed and due)
            if w.codexbar.is_usage_due(now_ms) {
                w.codexbar.tick_usage(now_ms);
                did_work = true;
            }
            if !overview_enabled {
                if w.codexbar.overview.is_some() {
                    w.codexbar.tick_overview(false, now_ms);
                    did_work = true;
                }
            } else if w.codexbar.is_overview_due(true, now_ms) {
                w.codexbar.tick_overview(true, now_ms);
                did_work = true;
            }

            // 2. Antigravity (local RPC + CLI fallback)
            let agy_res = if !agy_enabled {
                w.antigravity.reset();
                None
            } else {
                if w.antigravity.is_due() {
                    did_work = true;
                }
                w.antigravity.get_or_refresh(true)
            };

            // 3. Claude active OAuth usage + extra credential dirs
            if w.claude.is_due(now_ms) {
                w.claude.tick_live(now_ms);
                did_work = true;
            }
            if w.extra_claude.is_any_due(&cfg, now_ms) {
                w.extra_claude.tick_live(&cfg, &cache_dir, now_ms);
                did_work = true;
            }

            // 4. Opt-in Codex live CLI RPC
            let has_fresh_codex_ext = w.codexbar.external.iter().any(|p| {
                p.id == "codex"
                    && p.error.is_none()
                    && !p.limits.is_empty()
                    && p.updated_at
                        .is_some_and(|u| now_ms - u <= FRESH_EXTERNAL_MS)
            });
            if !codex_live_enabled {
                if w.codex_live.live.is_some() || w.codex_live.error.is_some() {
                    w.codex_live.reset();
                    did_work = true;
                }
            } else if w.codex_live.is_due(now_ms) {
                w.codex_live.tick_live(now_ms, has_fresh_codex_ext);
                did_work = true;
            }

            // 5. Grok CLI quota (gated by enabled widgets)
            if !grok_enabled {
                if w.grok.reading.is_some() {
                    w.grok.reset();
                    did_work = true;
                }
            } else if w.grok.is_due(now_ms) {
                w.grok.tick_live(true, now_ms);
                did_work = true;
            }

            // 6. Mistral Vibe quota (gated by enabled widgets)
            if !vibe_enabled {
                if w.vibe.reading.is_some() {
                    w.vibe.reset();
                    did_work = true;
                }
            } else if w.vibe.is_due(now_ms) {
                w.vibe.tick_live(true, now_ms);
                did_work = true;
            }

            (
                w.claude.reading.clone(),
                w.extra_claude.view.clone(),
                w.codex_live.live.clone(),
                w.codex_live.error.clone(),
                agy_res,
                w.grok.reading.clone(),
                w.vibe.reading.clone(),
                w.codexbar.external.clone(),
                w.codexbar.overview.clone(),
            )
        };

        if did_work {
            let mut pub_g = self.published.lock().unwrap_or_else(|e| e.into_inner());
            pub_g.claude = claude_r;
            pub_g.extra_claude = extra_claude_r;
            pub_g.codex_live = codex_live_r;
            pub_g.codex_live_error = codex_live_err;
            pub_g.antigravity = agy_r;
            pub_g.grok = grok_r;
            pub_g.vibe = vibe_r;
            pub_g.external = external_r;
            pub_g.overview = overview_r;
            pub_g.last_bg_check = Some(Instant::now());
        } else if let Ok(mut pub_g) = self.published.lock() {
            pub_g.last_bg_check = Some(Instant::now());
        }

        self.in_flight.store(false, Ordering::SeqCst);
        // A manual request can arrive after this pass has consumed its flags.
        if self.manual_refresh_pending.load(Ordering::SeqCst) {
            self.maybe_spawn_bg(true);
        }
        if did_work
            && let Ok(cb_g) = self.on_update.lock()
            && let Some(ref cb) = *cb_g
        {
            cb();
        }
    }

    pub fn snapshot(self: &Arc<Self>) -> Vec<QuotaProvider> {
        self.usage_snapshot().0
    }

    // The directory stays internal. Capture it with the selected reading so a
    // concurrent refresh cannot pair one account's limits with another's logs.
    pub(crate) fn usage_snapshot(self: &Arc<Self>) -> (Vec<QuotaProvider>, Option<CodexAccountScope>) {
        let now_ms = now_epoch_ms();
        let (cfg_opt, codex_live_enabled) = match self.config {
            Some(ref cs) => {
                let (c, _) = cs.get_cached();
                let live_en = is_codex_live_enabled(&c);
                (Some(c), live_en)
            }
            None => (None, false),
        };

        // Check what needs local disk reading OUTSIDE `self.published` mutex lock.
        let (need_codex, need_claude_cache) = {
            let pub_g = self.published.lock().unwrap_or_else(|e| e.into_inner());
            (
                pub_g
                    .codex_local_at
                    .is_none_or(|t| t.elapsed() >= REFRESH_TTL)
                    || pub_g.codex_local.as_ref().is_some_and(|(_, p, _)| {
                        p.limits
                            .iter()
                            .any(|l| !current_limit(l, p.updated_at, now_ms))
                    }),
                !pub_g.claude_cache_loaded && pub_g.claude.is_none(),
            )
        };
        let fresh_codex = need_codex.then(|| {
            local_codex_snapshot(
                &self.codex_root,
                self.fallback_home.as_deref(),
                self.scan_home.as_deref(),
                now_ms,
            )
        });
        let fresh_claude = if need_claude_cache {
            Some(read_claude_cache(&self.claude_cache_path, now_ms))
        } else {
            None
        };

        let (
            codex_local,
            codex_live,
            codex_live_err,
            claude,
            extra_claude,
            antigravity,
            grok,
            vibe,
            external,
        ) = {
            let mut pub_g = self.published.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(c) = fresh_codex {
                pub_g.codex_local = c;
                pub_g.codex_local_at = Some(Instant::now());
            }
            if !pub_g.claude_cache_loaded {
                pub_g.claude_cache_loaded = true;
                if pub_g.claude.is_none()
                    && let Some(cl) = fresh_claude
                {
                    pub_g.claude = cl;
                }
            }
            (
                pub_g.codex_local.clone(),
                pub_g.codex_live.clone(),
                pub_g.codex_live_error.clone(),
                pub_g.claude.clone(),
                pub_g.extra_claude.clone(),
                pub_g.antigravity.clone(),
                pub_g.grok.clone(),
                pub_g.vibe.clone(),
                pub_g.external.clone(),
            )
        };

        // Kick off non-blocking background refresh if any active provider is due.
        self.maybe_spawn_bg(false);

        let agy_enabled = cfg_opt
            .as_ref()
            .is_some_and(|c| crate::antigravity::show_antigravity_quota(c));
        let grok_enabled = cfg_opt
            .as_ref()
            .is_some_and(|c| show_provider_quota(c, "grok"));
        let vibe_enabled = cfg_opt
            .as_ref()
            .is_some_and(|c| show_provider_quota(c, "vibe"));

        let ext_by = |id: &str| external.iter().find(|p| p.id == id);

        let mut providers = Vec::new();
        // Exact .NET core provider order: claude, codex, antigravity, grok, vibe (+ extra Claude + other CodexBar)
        if let Some(p) = select_provider(claude, ext_by("claude"), now_ms) {
            providers.push(p);
        }
        let (local_root, codex_local, local_account) = match codex_local {
            Some((r, p, a)) => (Some(r), Some(p), a),
            None => (None, None, None),
        };
        let mut codex_scope = None;
        if let Some(mut p) = select_codex_snapshot(
            codex_local,
            codex_live,
            codex_live_err.as_deref(),
            codex_live_enabled,
            ext_by("codex"),
            now_ms,
        ) {
            // Live RPC inherits CODEX_HOME, while a fallback rollout may
            // belong to a different account. Never attach that context usage.
            let same_live_root = local_root.as_ref() == Some(&self.codex_root);
            if p.source == "codex-app-server" && !same_live_root {
                p.codex = None;
            }
            codex_scope = match p.source.as_str() {
                "local" => local_root.as_deref().and_then(Path::parent).map(|home| {
                    CodexAccountScope {
                        home: home.to_owned(),
                        account_key: local_account.clone(),
                    }
                }),
                "codex-app-server" => self.codex_root.parent().map(|home| CodexAccountScope {
                    home: home.to_owned(),
                    account_key: same_live_root.then_some(local_account).flatten(),
                }),
                _ => None, // External readings carry no local account identity.
            };
            providers.push(p);
        }
        if let Some(p) = antigravity_select(
            agy_enabled.then_some(antigravity).flatten(),
            ext_by("antigravity"),
            now_ms,
        ) {
            providers.push(p);
        }
        if let Some(p) = grok_select(
            grok_enabled.then_some(grok).flatten(),
            ext_by("grok"),
            now_ms,
        ) {
            providers.push(p);
        }
        if let Some(p) = grok_select(
            vibe_enabled.then_some(vibe).flatten(),
            ext_by("vibe"),
            now_ms,
        ) {
            providers.push(p);
        }
        providers.extend(extra_claude);
        for ext in &external {
            if !matches!(
                ext.id.as_str(),
                "claude" | "codex" | "antigravity" | "grok" | "vibe"
            ) && let Some(p) = select_provider(None, Some(ext), now_ms)
            {
                providers.push(p);
            }
        }

        (
            providers.into_iter().map(|p| rolled(p, now_ms)).collect(),
            codex_scope,
        )
    }

    pub fn overview(&self) -> Option<QuotaOverview> {
        let enabled = self
            .config
            .as_ref()
            .is_some_and(|cs| show_quota_overview(&cs.get_cached().0));
        let now_ms = now_epoch_ms();
        let pub_g = self.published.lock().unwrap_or_else(|e| e.into_inner());
        select_overview(pub_g.overview.as_ref(), enabled, now_ms)
    }

    pub fn api_response(self: &Arc<Self>) -> Value {
        let providers = self.snapshot();
        let overview = self.overview();
        json!({
            "providers": providers,
            "overview": overview,
        })
    }
}

fn select_codex_snapshot(
    local: Option<QuotaProvider>,
    live: Option<QuotaProvider>,
    live_error: Option<&str>,
    live_enabled: bool,
    external: Option<&QuotaProvider>,
    now_ms: i64,
) -> Option<QuotaProvider> {
    if !live_enabled {
        return select_provider(local, external, now_ms);
    }
    let fresh = live.as_ref().is_some_and(|l| {
        l.error.is_none()
            && !l.limits.is_empty()
            && l.updated_at
                .is_some_and(|at| now_ms - at <= CODEX_LIVE_STALE_MS)
    });
    let local_codex = local.as_ref().and_then(|l| l.codex.clone());
    let direct = if fresh {
        live.clone().map(|mut l| {
            l.codex = local_codex;
            l
        })
    } else {
        local
    };
    let selected = select_provider(direct, external, now_ms);
    if selected
        .as_ref()
        .is_some_and(|p| p.source == "codex-app-server" || p.source == "codexbar")
    {
        return selected;
    }
    let err =
        live_error.or_else(|| (live.is_some() && !fresh).then_some("Live Codex quota is stale"));
    let Some(err_msg) = err else {
        return selected;
    };
    match selected {
        Some(mut s) if !s.limits.is_empty() => {
            s.error = Some(format!("{err_msg}; showing local session snapshot"));
            Some(s)
        }
        Some(mut s) => {
            s.error = Some(err_msg.to_string());
            Some(s)
        }
        None => Some(QuotaProvider {
            id: "codex".to_string(),
            name: "Codex".to_string(),
            plan: "Codex".to_string(),
            limits: Vec::new(),
            extra: None,
            updated_at: None,
            error: Some(err_msg.to_string()),
            codex: None,
            source: "local".to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn quota_warm_gate_skips_default_empty_config_and_enables_for_widgets() {
        let empty = Map::new();
        assert!(!any_quota_wanted(&empty));

        let mut with_widget = Map::new();
        with_widget.insert(
            "pages".to_string(),
            json!([
                {
                    "id": "p1",
                    "widgets": [
                        { "id": "w1", "type": "quotas", "enabled": true }
                    ]
                }
            ]),
        );
        assert!(any_quota_wanted(&with_widget));

        let mut with_rule = Map::new();
        with_rule.insert(
            "rules".to_string(),
            json!([{ "id": "r1", "enabled": true, "when": "quota.claude" }]),
        );
        assert!(any_quota_wanted(&with_rule));
    }

    #[test]
    fn ai_usage_alone_can_request_antigravity_unless_excluded() {
        let mut cfg = json!({
            "pages": [{"widgets": [{"type": "ai-usage"}]}],
            "codexBar": {"providers": ["antigravity"]}
        });
        let enabled =
            |v: &Value| crate::antigravity::show_antigravity_quota(v.as_object().unwrap());
        assert!(any_quota_wanted(cfg.as_object().unwrap()));
        assert!(enabled(&cfg));
        cfg["pages"][0]["widgets"][0]["enabled"] = json!(false);
        assert!(!enabled(&cfg));
        cfg["pages"][0]["widgets"][0]["enabled"] = json!(true);
        cfg["codexBar"]["providers"] = json!(["codex"]);
        assert!(!enabled(&cfg));
    }

    #[test]
    fn manual_refresh_invalidates_local_quota_without_waiting_for_ttl() {
        let root = std::env::temp_dir().join(format!("pb-refresh-{}", pb_config::new_token()));
        let monitor = QuotaMonitor::with_paths(root.clone(), root.join("claude.json"));
        monitor.snapshot();
        assert!(monitor.published.lock().unwrap().codex_local_at.is_some());
        monitor.on_manual_refresh();
        assert!(monitor.published.lock().unwrap().codex_local_at.is_none());
        assert!(!monitor.refresh_pending());
    }

    fn write_limits(root: &Path, name: &str, at: &str, pct: f64, end: i64, weekly: Option<i64>) {
        fs::create_dir_all(root).unwrap();
        let line = json!({"timestamp":at,"payload":{"type":"token_count","rate_limits":{
            "primary":{"window_minutes":300,"used_percent":pct,"resets_at":end/1000},
            "secondary":weekly.map(|w| json!({"window_minutes":10080,"used_percent":30.,"resets_at":w/1000}))
        }}});
        fs::write(
            root.join(format!("rollout-{name}.jsonl")),
            format!("{line}\n"),
        )
        .unwrap();
    }

    #[test]
    fn expired_default_falls_back_without_mixing_accounts_or_overriding_pinned_home() {
        let home = std::env::temp_dir().join(format!("pb-fallback-{}", pb_config::new_token()));
        let root = home.join(".codex/sessions");
        let cindy = home.join("Library/Application Support/CindyGlobal/codex-home/sessions");
        let other = home.join(".codex-cindy-other/sessions");
        let at = "2026-12-12T10:00:00Z";
        let earlier = "2026-12-12T09:55:00Z";
        let now = parse_iso_ms(at).unwrap();
        let end = now + 3600000;
        write_limits(&root, "old", earlier, 90., now, None);
        write_limits(&cindy, "current", at, 40., end, None);
        write_limits(&other, "older", earlier, 60., end, None);
        let (dir, p, _) = local_codex_snapshot(&root, Some(&home), None, now).unwrap();
        assert_eq!(dir, cindy);
        assert_eq!(p.limits[0].percent, 40.);
        let (dir, p, _) = local_codex_snapshot(&root, None, None, now).unwrap();
        assert_eq!(dir, root);
        assert!(p.limits.is_empty());
        assert!(p.error.is_some());

        // A live weekly limit still pins the primary account. Do not import
        // another account's five-hour window or turn an expired one into 0%.
        write_limits(&root, "old", earlier, 90., now, Some(end));
        let (dir, p, _) = local_codex_snapshot(&root, Some(&home), None, now).unwrap();
        assert_eq!(dir, root);
        assert_eq!(p.limits.len(), 1);
        assert_eq!(p.limits[0].window_sec, Some(604800));

        // A later write to an older rollout must not beat a newer sample.
        write_limits(&root, "new", at, 10., end, None);
        write_limits(&root, "old", earlier, 80., end, None);
        let (dir, p, _) = local_codex_snapshot(&root, Some(&home), None, now).unwrap();
        assert_eq!(dir, root);
        assert_eq!(p.limits[0].percent, 10.);
        assert!(
            local_codex_snapshot(&root, Some(&home), None, end)
                .unwrap()
                .1
                .limits
                .is_empty()
        );
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn fresher_same_account_root_updates_limits_while_different_account_stays_isolated() {
        let home = std::env::temp_dir().join(format!("pb-same-acct-{}", pb_config::new_token()));
        let primary = home.join("Library/Application Support/CindyGlobal/codex-home/sessions");
        let external = home.join(".codex/sessions");
        let other = home.join(".codex-cindy-other/sessions");
        let t1 = "2026-12-12T10:00:00Z";
        let t2 = "2026-12-12T10:05:00Z";
        let t3 = "2026-12-12T10:10:00Z";
        let now = parse_iso_ms(t3).unwrap();
        let end = now + 3_600_000;
        let write_acct = |dir: &Path, name: &str, acct: &str, ts: &str, pct: f64| {
            fs::create_dir_all(dir).unwrap();
            let meta = json!({"type":"session_meta","payload":{"id":name,"creator_account_id":acct}});
            let rl = json!({"timestamp":ts,"type":"event_msg","payload":{"type":"token_count",
                "rate_limits":{"primary":{"window_minutes":300,"used_percent":pct,"resets_at":end/1000}}}});
            fs::write(dir.join(format!("rollout-{name}.jsonl")), format!("{meta}\n{rl}\n")).unwrap();
        };
        write_acct(&primary, "p", "acct-1", t1, 45.0);
        write_acct(&external, "e", "acct-1", t2, 52.0);
        write_acct(&other, "o", "acct-2", t3, 99.0);
        let (dir, p, key) = local_codex_snapshot(&primary, None, Some(&home), now).unwrap();
        assert_eq!(dir, external);
        assert_eq!(p.limits[0].percent, 52.0);
        assert_eq!(key.as_deref(), Some(codex_account_key("acct-1").as_str()));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn manual_refresh_reselects_local_root_and_keeps_it_private() {
        let home = std::env::temp_dir().join(format!("pb-reselect-{}", pb_config::new_token()));
        let root = home.join(".codex/sessions");
        let cindy = home.join(".codex-cindy-test/sessions");
        let now = now_epoch_ms();
        let at = "2026-12-12T10:00:00Z";
        write_limits(&root, "main", at, 88., now - 60000, None);
        write_limits(&cindy, "current", at, 41., now + 3600000, None);
        let mut mon = QuotaMonitor::with_paths(root.clone(), home.join("claude.json"));
        Arc::get_mut(&mut mon).unwrap().fallback_home = Some(home.clone());
        let (providers, scope) = mon.usage_snapshot();
        assert_eq!(scope.as_ref().map(|s| s.home.as_path()), cindy.parent());
        assert_eq!(providers[0].limits[0].percent, 41.);
        assert!(!mon.api_response().to_string().contains("codex-cindy-test"));
        write_limits(&root, "main", at, 11., now + 3600000, None);
        assert_eq!(
            mon.usage_snapshot().1.as_ref().map(|s| s.home.as_path()),
            cindy.parent()
        );
        mon.on_manual_refresh();
        let (providers, scope) = mon.usage_snapshot();
        assert_eq!(scope.as_ref().map(|s| s.home.as_path()), root.parent());
        assert_eq!(providers[0].limits[0].percent, 11.);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn read_codex_local_parses_rate_limits_and_usage_in_single_pass_newest_first() {
        let root = std::env::temp_dir().join(format!("pb-codex-q-{}", pb_config::new_token()));
        let old_dir = root.join("2025/01/01");
        let new_dir = root.join("2026/12/12");
        fs::create_dir_all(&old_dir).unwrap();
        fs::create_dir_all(&new_dir).unwrap();

        let old_line = json!({
            "timestamp": "2025-01-01T00:00:00Z",
            "type": "event_msg",
            "payload": {
                "type": "token_count",
                "rate_limits": {
                    "plan_type": "plus",
                    "primary": { "used_percent": 10.0, "window_minutes": 300 }
                }
            }
        });
        fs::write(old_dir.join("rollout-old.jsonl"), format!("{old_line}\n")).unwrap();
        std::thread::sleep(Duration::from_millis(15));

        let turn_line = json!({
            "timestamp": "2026-12-12T10:00:00Z",
            "type": "turn_context",
            "payload": { "model": "gpt-5.4", "effort": "high" }
        });
        let tok_line = json!({
            "timestamp": "2026-12-12T10:05:00Z",
            "type": "event_msg",
            "payload": {
                "type": "token_count",
                "info": {
                    "total_token_usage": { "input_tokens": 1200, "output_tokens": 300, "total_tokens": 1500 },
                    "model_context_window": 200000
                },
                "rate_limits": {
                    "plan_type": "pro",
                    "primary": { "used_percent": 42.0, "window_minutes": 300 }
                }
            }
        });
        fs::write(
            new_dir.join("rollout-new.jsonl"),
            format!("{turn_line}\n{tok_line}\n"),
        )
        .unwrap();

        let prov = read_codex_at(&root, parse_iso_ms("2026-12-12T10:06:00Z").unwrap())
            .expect("codex local parsed");
        assert_eq!(prov.plan, "Pro");
        assert_eq!(prov.updated_at, parse_iso_ms("2026-12-12T10:05:00Z"));
        assert_eq!(prov.limits.len(), 1);
        assert_eq!(prov.limits[0].label, "5-hour");
        assert!((prov.limits[0].percent - 42.0).abs() < 1e-6);
        let usage = prov.codex.expect("codex usage parsed from same tail");
        assert_eq!(usage.model.as_deref(), Some("gpt-5.4"));
        assert_eq!(usage.effort.as_deref(), Some("high"));
        assert_eq!(usage.total_tokens, Some(1500));
        let _ = fs::remove_dir_all(&root);
    }
}
