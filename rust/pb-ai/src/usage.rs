//! All-Mac AI token consumption & real-time burn-rate aggregator (`/api/ai-usage`).
//!
//! Combines:
//! - Cindy internal ledgers (`CindyGlobal` / legacy `Cindy` `provider-usage-by-party.json`)
//! - Cindy live transcripts/rollouts (last 36h only, for real-time 60m sparkline, hourly today,
//!   and instant today-floor updates without double counting)
//! - External Antigravity IDE (`~/.gemini/antigravity/brain`)
//! - External Antigravity CLI (`~/.gemini/antigravity-cli/brain`)
//! - External Codex CLI/App (`~/.codex/sessions` + `~/.codex/archived_sessions`)
//! - External Claude Code (`~/.claude/projects`)
//!
//! Privacy: only reads token counts, model names, and timestamps; never retains or emits
//! prompts, replies, titles, owner IDs, or host file paths.
//! Efficiency: demand-cached (2 s TTL, zero idle background wakeups) with `(mtime, len)` file
//! summary cache persisted to `ai-usage-cache.json` for historical files.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::sessions::{discovery, for_each_line};
use crate::time_util::{
    format_ymd_days, local_day_and_hour, now_epoch_ms, parse_iso_ms, parse_ymd_days,
    system_time_to_epoch_ms,
};

const REFRESH_TTL: Duration = Duration::from_secs(2);
const DISCOVERY_TTL: Duration = Duration::from_secs(15);
const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;
const HEATMAP_DAYS: i64 = 217; // 31 weeks
const DAILY_WINDOW_DAYS: i64 = 30;
const LIVE_LOOKBACK_MS: i64 = 36 * 3600 * 1000;
const BURN_WINDOW_MS: i64 = 5 * 60 * 1000;
const HOUR_WINDOW_MS: i64 = 60 * 60 * 1000;
const SPARK_BUCKETS: usize = 30;
const SPARK_BUCKET_MS: i64 = 120_000; // 2 minutes per bucket -> 60 minutes total
const CACHE_SCHEMA_VERSION: u32 = 4;
const IMMUTABLE_AGE_MS: i64 = 10 * 60 * 1000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TokenTotals {
    input: i64,
    output: i64,
    cache_read: i64,
    cache_write: i64,
    turns: i64,
    cost_usd: f64,
}

impl TokenTotals {
    fn total(&self) -> i64 {
        self.input
            .saturating_add(self.output)
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
    }

    fn add(&mut self, other: &TokenTotals) {
        self.input = self.input.saturating_add(other.input);
        self.output = self.output.saturating_add(other.output);
        self.cache_read = self.cache_read.saturating_add(other.cache_read);
        self.cache_write = self.cache_write.saturating_add(other.cache_write);
        self.turns = self.turns.saturating_add(other.turns);
        if other.cost_usd.is_finite() && other.cost_usd > 0.0 {
            self.cost_usd += other.cost_usd;
        }
    }

    fn max_with(&mut self, other: &TokenTotals) {
        self.input = self.input.max(other.input);
        self.output = self.output.max(other.output);
        self.cache_read = self.cache_read.max(other.cache_read);
        self.cache_write = self.cache_write.max(other.cache_write);
        self.turns = self.turns.max(other.turns);
        if other.cost_usd.is_finite() {
            self.cost_usd = self.cost_usd.max(other.cost_usd);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DayModelBucket {
    day: i64,
    model: String,
    totals: TokenTotals,
}

#[derive(Debug, Clone)]
struct RecentTurn {
    ts_ms: i64,
    day: i64,
    hour: u8,
    model: String,
    totals: TokenTotals,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedFileSummary {
    mtime_ms: i64,
    len: u64,
    dedup_key: Option<String>,
    session_id: Option<String>,
    #[serde(default)]
    is_cindy_originator: bool,
    #[serde(default)]
    spawned_conv_ids: Vec<String>,
    day_buckets: Vec<DayModelBucket>,
    #[serde(skip)]
    recent_turns: Vec<RecentTurn>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiskCachePayload {
    version: u32,
    files: HashMap<String, CachedFileSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileKind {
    AntigravityIde,
    AntigravityCli,
    Codex,
    ClaudeCode,
    CindyAntigravity,
    CindyCodex,
}

#[derive(Debug, Clone)]
struct DiscoveredFile {
    path: PathBuf,
    kind: FileKind,
    tool_id: &'static str,
    tool_name: &'static str,
    family: &'static str,
    origin: &'static str,
    conv_id: Option<String>,
}

#[derive(Debug, Clone)]
struct SourceCounter {
    id: &'static str,
    name: &'static str,
    origin: &'static str,
    note: &'static str,
    sessions_count: usize,
    records_count: usize,
    last_synced_ms: Option<i64>,
}

struct UsageCacheState {
    last_refresh: Option<Instant>,
    last_discovery: Option<Instant>,
    cached_response: Option<Value>,
    last_payload_body: Option<Value>,
    last_changed_ms: i64,
    discovered_files: Vec<DiscoveredFile>,
    cindy_ledgers: Vec<PathBuf>,
    cindy_agy_watermarks: Vec<PathBuf>,
    file_summaries: HashMap<PathBuf, CachedFileSummary>,
    disk_loaded: bool,
    disk_dirty: bool,
}

impl Default for UsageCacheState {
    fn default() -> Self {
        Self {
            last_refresh: None,
            last_discovery: None,
            cached_response: None,
            last_payload_body: None,
            last_changed_ms: 0,
            discovered_files: Vec::new(),
            cindy_ledgers: Vec::new(),
            cindy_agy_watermarks: Vec::new(),
            file_summaries: HashMap::new(),
            disk_loaded: false,
            disk_dirty: false,
        }
    }
}

pub struct UsageMonitor {
    home: PathBuf,
    cache_path: Option<PathBuf>,
    state: Mutex<UsageCacheState>,
}

impl UsageMonitor {
    pub fn new(cache_path: Option<PathBuf>) -> Arc<Self> {
        Self::with_home(pb_config::paths::home_dir(), cache_path)
    }

    pub fn with_home(home: PathBuf, cache_path: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            home,
            cache_path,
            state: Mutex::new(UsageCacheState::default()),
        })
    }

    pub fn api_response(&self) -> Value {
        self.api_response_at(now_epoch_ms())
    }

    pub fn api_response_at(&self, now_ms: i64) -> Value {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now_inst = Instant::now();
        if let (Some(last), Some(resp)) = (st.last_refresh, st.cached_response.as_ref())
            && now_inst.saturating_duration_since(last) < REFRESH_TTL
        {
            return resp.clone();
        }

        if !st.disk_loaded {
            st.disk_loaded = true;
            if let Some(ref path) = self.cache_path {
                load_disk_cache(path, &mut st.file_summaries);
            }
        }

        let need_discovery = st
            .last_discovery
            .is_none_or(|t| now_inst.saturating_duration_since(t) >= DISCOVERY_TTL);
        if need_discovery {
            st.cindy_ledgers = discovery::cindy_usage_ledger_files(&self.home);
            st.cindy_agy_watermarks = discovery::cindy_agy_watermark_files(&self.home);
            st.discovered_files = discover_all_log_files(&self.home, now_ms);
            st.last_discovery = Some(now_inst);
        }

        let resp = build_snapshot(&mut st, now_ms);
        if st.disk_dirty {
            st.disk_dirty = false;
            if let Some(ref path) = self.cache_path {
                save_disk_cache(path, &st.file_summaries, now_ms);
            }
        }
        st.last_refresh = Some(now_inst);
        st.cached_response = Some(resp.clone());
        resp
    }
}

fn load_disk_cache(path: &Path, out: &mut HashMap<PathBuf, CachedFileSummary>) {
    let Ok(bytes) = fs::read(path) else {
        return;
    };
    let Ok(payload) = serde_json::from_slice::<DiskCachePayload>(&bytes) else {
        return;
    };
    if payload.version != CACHE_SCHEMA_VERSION {
        return;
    }
    for (k, v) in payload.files {
        out.insert(PathBuf::from(k), v);
    }
}

fn save_disk_cache(
    path: &Path,
    summaries: &HashMap<PathBuf, CachedFileSummary>,
    now_ms: i64,
) {
    let cutoff = now_ms - IMMUTABLE_AGE_MS;
    let mut files = HashMap::new();
    for (p, s) in summaries {
        // Persist immutable historical files only; active files are re-parsed cheaply in RAM.
        if s.mtime_ms < cutoff && !s.day_buckets.is_empty() {
            files.insert(p.to_string_lossy().into_owned(), s.clone());
        }
    }
    let payload = DiskCachePayload {
        version: CACHE_SCHEMA_VERSION,
        files,
    };
    let Ok(bytes) = serde_json::to_vec(&payload) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    if let Ok(mut file) = opts.open(&tmp)
        && file.write_all(&bytes).is_ok()
    {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        }
        let _ = fs::rename(&tmp, path);
    }
}

/// Normalizes raw provider/model identifiers into readable, consistent labels so
/// effort variants (`gemini-4-neon-xhigh`, `gemini-4-neon-high`, `gemini-4-neon`) merge cleanly.
pub fn normalize_model_name(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.is_empty() {
        return "Unknown".to_string();
    }
    // Strip provider prefix like "openai/..." or "anthropic/..."
    if let Some((_, tail)) = s.rsplit_once('/') {
        s = tail.to_string();
    }
    let lower = s.to_ascii_lowercase();
    let stripped = lower
        .trim_end_matches("-tiered-xhigh")
        .trim_end_matches("-tiered-high")
        .trim_end_matches("-tiered-medium")
        .trim_end_matches("-tiered-low")
        .trim_end_matches("-xhigh")
        .trim_end_matches("-high")
        .trim_end_matches("-medium")
        .trim_end_matches("-low")
        .trim_end_matches("-minimal");

    if stripped.starts_with("qwen4-35b-a3b") {
        return "Qwen4 35B A3B".to_string();
    }
    if stripped == "gemini-pro-orchestrator-neon" {
        return "Gemini Pro Orchestrator".to_string();
    }

    // Format `claude-opus-5-5` -> `Claude Opus 5.5`
    let parts: Vec<&str> = stripped.split('-').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return "Unknown".to_string();
    }
    let mut out: Vec<String> = Vec::with_capacity(parts.len());
    let mut i = 0;
    while i < parts.len() {
        let p = parts[i];
        // Join adjacent short numeric version tokens like `5` + `5` -> `5.5` (after claude/gemini/gpt)
        if i + 1 < parts.len()
            && p.len() <= 2
            && p.bytes().all(|b| b.is_ascii_digit())
            && parts[i + 1].len() <= 2
            && parts[i + 1].bytes().all(|b| b.is_ascii_digit())
        {
            out.push(format!("{p}.{}", parts[i + 1]));
            i += 2;
            continue;
        }
        let formatted = match p {
            "gpt" => "GPT".to_string(),
            "glm" => "GLM".to_string(),
            "llm" => "LLM".to_string(),
            "deepseek" => "DeepSeek".to_string(),
            "codex" => "Codex".to_string(),
            "openai" => "OpenAI".to_string(),
            "ud" => "UD".to_string(),
            _ if p.starts_with("gpt") && p.len() > 3 => {
                format!("GPT{}", &p[3..])
            }
            _ => {
                let mut chars = p.chars();
                match chars.next() {
                    Some(c) => format!("{}{}", c.to_ascii_uppercase(), chars.as_str()),
                    None => String::new(),
                }
            }
        };
        if !formatted.is_empty() {
            out.push(formatted);
        }
        i += 1;
    }

    // Merge "GPT" + "6.2" into "GPT-6.2" for crisp readability
    if out.len() >= 2
        && out[0] == "GPT"
        && out[1].bytes().next().is_some_and(|b| b.is_ascii_digit())
    {
        let merged = format!("GPT-{}", out[1]);
        out.remove(1);
        out[0] = merged;
    }
    out.join(" ")
}

fn map_cindy_tool(provider_id: &str, kind: &str) -> (&'static str, &'static str, &'static str) {
    let p = provider_id.to_ascii_lowercase();
    let k = kind.to_ascii_lowercase();
    if k == "acp" || p.contains("antigravity") || p.ends_with(":agy") {
        ("cindy-agy", "Antigravity", "antigravity")
    } else if k == "codex" || p.contains("codex") {
        ("cindy-codex", "Codex", "codex")
    } else if k == "pi" || p == "pi" {
        ("cindy-pi", "Pi", "pi")
    } else if k.contains("claude") || p.contains("claude") {
        ("cindy-claude", "Claude Code", "claude")
    } else {
        ("cindy-plugin", "插件引擎", "plugin")
    }
}

fn collect_antigravity_brain(
    root: &Path,
    kind: FileKind,
    tool_id: &'static str,
    tool_name: &'static str,
    origin: &'static str,
    min_mtime_ms: Option<i64>,
    out: &mut Vec<DiscoveredFile>,
) {
    let Some(brain) = discovery::directory(root, "brain") else {
        return;
    };
    let Ok(entries) = fs::read_dir(&brain) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let conv_id = entry.file_name().to_string_lossy().into_owned();
        if conv_id.starts_with('.') {
            continue;
        }
        let Some(logs) = discovery::directory(&entry.path(), ".system_generated/logs") else {
            continue;
        };
        let transcript = logs.join("transcript.jsonl");
        let Ok(meta) = transcript.symlink_metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        if let Some(cutoff) = min_mtime_ms {
            let mtime = meta.modified().map(system_time_to_epoch_ms).unwrap_or(0);
            if mtime < cutoff {
                continue;
            }
        }
        out.push(DiscoveredFile {
            path: transcript,
            kind,
            tool_id,
            tool_name,
            family: "antigravity",
            origin,
            conv_id: Some(conv_id),
        });
    }
}

fn collect_jsonl_recursive(
    dir: &Path,
    depth: u8,
    min_mtime_ms: Option<i64>,
    out: &mut Vec<PathBuf>,
) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let p = entry.path();
        if ft.is_dir() {
            collect_jsonl_recursive(&p, depth - 1, min_mtime_ms, out);
        } else if ft.is_file()
            && p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("jsonl"))
        {
            if let Some(cutoff) = min_mtime_ms {
                let mtime = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .map(system_time_to_epoch_ms)
                    .unwrap_or(0);
                if mtime < cutoff {
                    continue;
                }
            }
            out.push(p);
        }
    }
}

fn discover_all_log_files(home: &Path, now_ms: i64) -> Vec<DiscoveredFile> {
    let mut out = Vec::new();
    let live_cutoff = now_ms - LIVE_LOOKBACK_MS;

    // 1. External Antigravity IDE & CLI
    if let Some(gemini) = discovery::directory(home, ".gemini") {
        if let Some(ide) = discovery::directory(&gemini, "antigravity") {
            collect_antigravity_brain(
                &ide,
                FileKind::AntigravityIde,
                "ext-agy-ide",
                "Antigravity IDE",
                "external",
                None,
                &mut out,
            );
        }
        if let Some(cli) = discovery::directory(&gemini, "antigravity-cli") {
            collect_antigravity_brain(
                &cli,
                FileKind::AntigravityCli,
                "ext-agy-cli",
                "Antigravity CLI",
                "external",
                None,
                &mut out,
            );
        }
    }

    // 2. External Codex CLI/App (~/.codex/sessions + ~/.codex/archived_sessions)
    if let Some(codex) = discovery::directory(home, ".codex") {
        for sub in ["sessions", "archived_sessions"] {
            if let Some(dir) = discovery::directory(&codex, sub) {
                let mut paths = Vec::new();
                collect_jsonl_recursive(&dir, 5, None, &mut paths);
                for p in paths {
                    out.push(DiscoveredFile {
                        path: p,
                        kind: FileKind::Codex,
                        tool_id: "ext-codex",
                        tool_name: "Codex CLI",
                        family: "codex",
                        origin: "external",
                        conv_id: None,
                    });
                }
            }
        }
    }

    // 3. External Claude Code (~/.claude/projects)
    if let Some(claude_proj) = discovery::directory(home, ".claude/projects") {
        let mut paths = Vec::new();
        collect_jsonl_recursive(&claude_proj, 4, None, &mut paths);
        for p in paths {
            out.push(DiscoveredFile {
                path: p,
                kind: FileKind::ClaudeCode,
                tool_id: "ext-claude",
                tool_name: "Claude Code",
                family: "claude",
                origin: "external",
                conv_id: None,
            });
        }
    }

    // 4. Cindy live transcripts/rollouts (last 36h only — for real-time 60m sparkline,
    //    per-session burn rate, today 24h hourly bars, and live today-floor before ledger flush)
    for (root, _is_cli, _key) in discovery::cindy_antigravity_roots(home) {
        collect_antigravity_brain(
            &root,
            FileKind::CindyAntigravity,
            "cindy-agy",
            "Antigravity",
            "cindy",
            Some(live_cutoff),
            &mut out,
        );
    }
    for codex_root in discovery::cindy_codex_roots(home) {
        let mut paths = Vec::new();
        collect_jsonl_recursive(&codex_root, 5, Some(live_cutoff), &mut paths);
        for p in paths {
            out.push(DiscoveredFile {
                path: p,
                kind: FileKind::CindyCodex,
                tool_id: "cindy-codex",
                tool_name: "Codex",
                family: "codex",
                origin: "cindy",
                conv_id: None,
            });
        }
    }

    out
}

fn bytes_contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn has_cindy_transcript_marker(line: &[u8]) -> bool {
    // Only match Cindy runtime-injected prompt wrappers (never generic identifiers like
    // `cindy_memory` or `CindyGlobal/owners` that could appear in standalone CLI code discussions).
    const MARKERS: &[&[u8]] = &[
        b"# Maker Memory",
        b"<cindy-skills>",
        b"<ghost-roster>",
        b"In Cindy, finish your turn",
    ];
    MARKERS.iter().any(|m| bytes_contains(line, m))
}

fn is_lower_hex(b: u8) -> bool {
    b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
}

fn extract_uuids_into(line: &[u8], exclude: Option<&str>, out: &mut HashSet<String>) {
    if line.len() < 36 {
        return;
    }
    let mut i = 0usize;
    while i + 36 <= line.len() {
        let b = &line[i..i + 36];
        let is_uuid = b[8] == b'-'
            && b[13] == b'-'
            && b[18] == b'-'
            && b[23] == b'-'
            && b[0..8].iter().all(|&c| is_lower_hex(c))
            && b[9..13].iter().all(|&c| is_lower_hex(c))
            && b[14..18].iter().all(|&c| is_lower_hex(c))
            && b[19..23].iter().all(|&c| is_lower_hex(c))
            && b[24..36].iter().all(|&c| is_lower_hex(c))
            && (i == 0 || !is_lower_hex(line[i - 1]))
            && (i + 36 == line.len() || !is_lower_hex(line[i + 36]));
        if is_uuid {
            if let Ok(s) = std::str::from_utf8(b)
                && exclude != Some(s)
            {
                out.insert(s.to_string());
            }
            i += 36;
        } else {
            i += 1;
        }
    }
}

fn parse_antigravity_transcript(
    path: &Path,
    conv_id: Option<&str>,
    mtime_ms: i64,
    len: u64,
    now_ms: i64,
) -> CachedFileSummary {
    let live_cutoff = now_ms - LIVE_LOOKBACK_MS;
    let mut by_day_model: HashMap<(i64, String), TokenTotals> = HashMap::new();
    let mut recent_turns: Vec<RecentTurn> = Vec::new();
    let mut seen_steps: HashSet<i64> = HashSet::new();
    let mut is_cindy_originator = false;
    let mut spawned_set: HashSet<String> = HashSet::new();

    let mut parse_file =
        |file_path: &Path, max_step_exclusive: Option<i64>, check_markers: bool| -> Option<i64> {
            let mut first_step: Option<i64> = None;
            let mut line_idx: usize = 0;
            let Ok(mut f) = File::open(file_path) else {
                return None;
            };
            for_each_line(&mut f, MAX_LINE_BYTES, |raw| {
                let line = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
                if check_markers && line_idx < 20 && !is_cindy_originator {
                    if has_cindy_transcript_marker(line) {
                        is_cindy_originator = true;
                    }
                }
                if bytes_contains(line, b"invoke_subagent")
                    || bytes_contains(line, b"conversationId")
                {
                    extract_uuids_into(line, conv_id, &mut spawned_set);
                }
                line_idx += 1;
                if !line.windows(16).any(|w| w == b"PLANNER_RESPONSE") {
                    if first_step.is_none()
                        && let Ok(v) = serde_json::from_slice::<Value>(line)
                        && let Some(idx) = v.get("step_index").and_then(Value::as_i64)
                    {
                        first_step = Some(idx);
                    }
                    return;
                }
                let Ok(v) = serde_json::from_slice::<Value>(line) else {
                    return;
                };
                if v.get("type").and_then(Value::as_str) != Some("PLANNER_RESPONSE") {
                    return;
                }
                if let Some(idx) = v.get("step_index").and_then(Value::as_i64) {
                    if first_step.is_none() {
                        first_step = Some(idx);
                    }
                    if let Some(bound) = max_step_exclusive
                        && idx >= bound
                    {
                        return;
                    }
                    if !seen_steps.insert(idx) {
                        return;
                    }
                }
                let input = v
                    .get("input_tokens")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .max(0);
                let output = v
                    .get("output_tokens")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .max(0);
                let cache_read = v
                    .get("cache_read_tokens")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .max(0);
                let cache_write = v
                    .get("cache_creation_tokens")
                    .or_else(|| v.get("cache_write_tokens"))
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .max(0);
                if input == 0 && output == 0 && cache_read == 0 && cache_write == 0 {
                    return;
                }
                let ts_ms = v
                    .get("created_at")
                    .and_then(Value::as_str)
                    .and_then(parse_iso_ms)
                    .unwrap_or(mtime_ms);
                let (day, hour, _) = local_day_and_hour(ts_ms);
                let model = normalize_model_name(
                    v.get("model").and_then(Value::as_str).unwrap_or("unknown"),
                );
                let t = TokenTotals {
                    input,
                    output,
                    cache_read,
                    cache_write,
                    turns: 1,
                    cost_usd: 0.0,
                };
                by_day_model.entry((day, model.clone())).or_default().add(&t);
                if ts_ms >= live_cutoff {
                    recent_turns.push(RecentTurn {
                        ts_ms,
                        day,
                        hour,
                        model,
                        totals: t,
                    });
                }
            });
            first_step
        };

    let first_main_step = parse_file(path, None, true);

    // Only read prior rotated chunks if main transcript was truncated (starts after step 0)
    if let Some(first_step) = first_main_step
        && first_step > 0
        && let Some(chunks_dir) = path
            .parent()
            .and_then(|p| discovery::directory(p, "chunks/transcript"))
        && let Ok(entries) = fs::read_dir(&chunks_dir)
    {
        let mut chunk_paths: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| {
                e.file_type().is_ok_and(|t| t.is_file())
                    && e.path()
                        .extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| x.eq_ignore_ascii_case("jsonl"))
            })
            .map(|e| e.path())
            .collect();
        chunk_paths.sort();
        for cp in chunk_paths {
            let _ = parse_file(&cp, Some(first_step), false);
        }
    }

    let day_buckets = by_day_model
        .into_iter()
        .map(|((day, model), totals)| DayModelBucket { day, model, totals })
        .collect();
    let mut spawned_conv_ids: Vec<String> = spawned_set.into_iter().collect();
    spawned_conv_ids.sort();

    CachedFileSummary {
        mtime_ms,
        len,
        dedup_key: conv_id.map(|id| format!("agy:{id}")),
        session_id: conv_id.map(|id| format!("antigravity:{id}")),
        is_cindy_originator,
        spawned_conv_ids,
        day_buckets,
        recent_turns,
    }
}

fn parse_codex_rollout(path: &Path, mtime_ms: i64, len: u64, now_ms: i64) -> CachedFileSummary {
    let live_cutoff = now_ms - LIVE_LOOKBACK_MS;
    let mut by_day_model: HashMap<(i64, String), TokenTotals> = HashMap::new();
    let mut recent_turns: Vec<RecentTurn> = Vec::new();
    let mut thread_id: Option<String> = None;
    let mut is_cindy_originator = false;
    let mut current_model = "Codex".to_string();
    let mut prev_total = (0i64, 0i64, 0i64, 0i64); // (raw_in, cached_in, cache_write, out)

    if let Ok(mut f) = File::open(path) {
        for_each_line(&mut f, MAX_LINE_BYTES, |raw| {
            let line = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
            let has_meta = line.windows(12).any(|w| w == b"session_meta");
            let has_ctx = line.windows(12).any(|w| w == b"turn_context");
            let has_tok = line.windows(11).any(|w| w == b"token_count");
            if !has_meta && !has_ctx && !has_tok {
                return;
            }
            let Ok(v) = serde_json::from_slice::<Value>(line) else {
                return;
            };
            match v.get("type").and_then(Value::as_str) {
                Some("session_meta") => {
                    if let Some(payload) = v.get("payload") {
                        if let Some(id) = payload.get("id").and_then(Value::as_str)
                            && !id.is_empty()
                        {
                            thread_id = Some(id.to_string());
                        }
                        if let Some(orig) = payload.get("originator").and_then(Value::as_str)
                            && orig.to_ascii_lowercase().starts_with("cindy")
                        {
                            is_cindy_originator = true;
                        }
                    }
                }
                Some("turn_context") => {
                    if let Some(m) = v
                        .get("payload")
                        .and_then(|p| p.get("model"))
                        .and_then(Value::as_str)
                        && !m.trim().is_empty()
                    {
                        current_model = normalize_model_name(m);
                    }
                }
                Some("event_msg") => {
                    let Some(payload) = v.get("payload") else {
                        return;
                    };
                    if payload.get("type").and_then(Value::as_str) != Some("token_count") {
                        return;
                    }
                    let Some(total) = payload
                        .get("info")
                        .and_then(|i| i.get("total_token_usage"))
                        .filter(|x| x.is_object())
                    else {
                        return;
                    };
                    let raw_in = total
                        .get("input_tokens")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                        .max(0);
                    let cached_in = total
                        .get("cached_input_tokens")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                        .max(0);
                    let cache_write = total
                        .get("cache_write_input_tokens")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                        .max(0);
                    let out = total
                        .get("output_tokens")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                        .max(0);

                    let d_raw_in = raw_in.saturating_sub(prev_total.0);
                    let d_cached = cached_in.saturating_sub(prev_total.1);
                    let d_cw = cache_write.saturating_sub(prev_total.2);
                    let d_out = out.saturating_sub(prev_total.3);
                    prev_total = (
                        prev_total.0.max(raw_in),
                        prev_total.1.max(cached_in),
                        prev_total.2.max(cache_write),
                        prev_total.3.max(out),
                    );
                    if d_raw_in == 0 && d_cached == 0 && d_cw == 0 && d_out == 0 {
                        return;
                    }
                    // Verified Codex schema: `input_tokens` INCLUDES `cached_input_tokens`.
                    let uncached_in = d_raw_in.saturating_sub(d_cached);
                    let ts_ms = v
                        .get("timestamp")
                        .and_then(Value::as_str)
                        .and_then(parse_iso_ms)
                        .unwrap_or(mtime_ms);
                    let (day, hour, _) = local_day_and_hour(ts_ms);
                    let t = TokenTotals {
                        input: uncached_in,
                        output: d_out,
                        cache_read: d_cached,
                        cache_write: d_cw,
                        turns: 1,
                        cost_usd: 0.0,
                    };
                    by_day_model
                        .entry((day, current_model.clone()))
                        .or_default()
                        .add(&t);
                    if ts_ms >= live_cutoff {
                        recent_turns.push(RecentTurn {
                            ts_ms,
                            day,
                            hour,
                            model: current_model.clone(),
                            totals: t,
                        });
                    }
                }
                _ => {}
            }
        });
    }

    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let day_buckets = by_day_model
        .into_iter()
        .map(|((day, model), totals)| DayModelBucket { day, model, totals })
        .collect();

    CachedFileSummary {
        mtime_ms,
        len,
        dedup_key: thread_id.map(|id| format!("codex:{id}")),
        session_id: (!file_name.is_empty()).then(|| format!("codex:{file_name}")),
        is_cindy_originator,
        spawned_conv_ids: Vec::new(),
        day_buckets,
        recent_turns,
    }
}

fn parse_claude_project_jsonl(
    path: &Path,
    mtime_ms: i64,
    len: u64,
    now_ms: i64,
) -> CachedFileSummary {
    let live_cutoff = now_ms - LIVE_LOOKBACK_MS;
    // Deduplicate streaming partial chunks by message/request id before summing.
    let mut by_msg_id: HashMap<String, (i64, i64, u8, String, TokenTotals)> = HashMap::new();
    let mut anon_turns: Vec<(i64, i64, u8, String, TokenTotals)> = Vec::new();

    if let Ok(mut f) = File::open(path) {
        for_each_line(&mut f, MAX_LINE_BYTES, |raw| {
            let line = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
            if !line.windows(7).any(|w| w == b"\"usage\"") {
                return;
            }
            let Ok(v) = serde_json::from_slice::<Value>(line) else {
                return;
            };
            let Some(msg) = v.get("message").filter(|m| m.is_object()) else {
                return;
            };
            let Some(usage) = msg.get("usage").filter(|u| u.is_object()) else {
                return;
            };
            let input = usage
                .get("input_tokens")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .max(0);
            let output = usage
                .get("output_tokens")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .max(0);
            let cache_read = usage
                .get("cache_read_input_tokens")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .max(0);
            let cache_write = usage
                .get("cache_creation_input_tokens")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .max(0);
            if input == 0 && output == 0 && cache_read == 0 && cache_write == 0 {
                return;
            }
            let ts_ms = v
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(parse_iso_ms)
                .unwrap_or(mtime_ms);
            let (day, hour, _) = local_day_and_hour(ts_ms);
            let model = normalize_model_name(
                msg.get("model").and_then(Value::as_str).unwrap_or("Claude"),
            );
            let t = TokenTotals {
                input,
                output,
                cache_read,
                cache_write,
                turns: 1,
                cost_usd: v
                    .get("costUSD")
                    .and_then(Value::as_f64)
                    .filter(|c| c.is_finite() && *c >= 0.0)
                    .unwrap_or(0.0),
            };
            let msg_key = msg
                .get("id")
                .and_then(Value::as_str)
                .or_else(|| v.get("requestId").and_then(Value::as_str))
                .map(str::to_string);
            if let Some(key) = msg_key {
                let entry = by_msg_id
                    .entry(key)
                    .or_insert_with(|| (ts_ms, day, hour, model.clone(), TokenTotals::default()));
                entry.0 = entry.0.max(ts_ms);
                entry.4.max_with(&t);
            } else {
                anon_turns.push((ts_ms, day, hour, model, t));
            }
        });
    }

    let mut by_day_model: HashMap<(i64, String), TokenTotals> = HashMap::new();
    let mut recent_turns: Vec<RecentTurn> = Vec::new();
    for (ts_ms, day, hour, model, t) in by_msg_id.into_values().chain(anon_turns.into_iter()) {
        by_day_model.entry((day, model.clone())).or_default().add(&t);
        if ts_ms >= live_cutoff {
            recent_turns.push(RecentTurn {
                ts_ms,
                day,
                hour,
                model,
                totals: t,
            });
        }
    }

    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let day_buckets = by_day_model
        .into_iter()
        .map(|((day, model), totals)| DayModelBucket { day, model, totals })
        .collect();

    CachedFileSummary {
        mtime_ms,
        len,
        dedup_key: (!stem.is_empty()).then(|| format!("claude:{stem}")),
        session_id: (!stem.is_empty()).then(|| format!("claude:{stem}")),
        is_cindy_originator: false,
        spawned_conv_ids: Vec::new(),
        day_buckets,
        recent_turns,
    }
}

fn read_cindy_agy_watermark_ids(paths: &[PathBuf]) -> HashSet<String> {
    let mut ids = HashSet::new();
    for path in paths {
        let Ok(bytes) = fs::read(path) else {
            continue;
        };
        let Ok(root) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if let Some(sessions) = root.get("sessions").and_then(Value::as_object) {
            for k in sessions.keys() {
                if !k.is_empty() {
                    ids.insert(k.clone());
                }
            }
        }
    }
    ids
}

fn read_cindy_ledgers(
    ledger_paths: &[PathBuf],
    source_counter: &mut SourceCounter,
) -> HashMap<(i64, &'static str, &'static str, &'static str, String), TokenTotals> {
    let mut merged: HashMap<(i64, &'static str, &'static str, &'static str, String), TokenTotals> =
        HashMap::new();
    for path in ledger_paths {
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let mtime_ms = meta.modified().map(system_time_to_epoch_ms).unwrap_or(0);
        let Ok(bytes) = fs::read(path) else {
            continue;
        };
        let Ok(root) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        let Some(rows) = root.get("rows").and_then(Value::as_array) else {
            continue;
        };
        source_counter.sessions_count += 1;
        source_counter.last_synced_ms = Some(
            source_counter
                .last_synced_ms
                .map_or(mtime_ms, |prev| prev.max(mtime_ms)),
        );

        for row in rows {
            let Some(day_str) = row.get("day").and_then(Value::as_str) else {
                continue;
            };
            let Some(day) = parse_ymd_days(day_str) else {
                continue;
            };
            let provider_id = row
                .get("providerId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let kind = row.get("kind").and_then(Value::as_str).unwrap_or_default();
            let (tool_id, tool_name, family) = map_cindy_tool(provider_id, kind);
            let model = normalize_model_name(
                row.get("model").and_then(Value::as_str).unwrap_or("unknown"),
            );
            let t = TokenTotals {
                input: row
                    .get("inputTokens")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .max(0),
                output: row
                    .get("outputTokens")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .max(0),
                cache_read: row
                    .get("cacheReadTokens")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .max(0),
                cache_write: row
                    .get("cacheCreateTokens")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .max(0),
                turns: row.get("turns").and_then(Value::as_i64).unwrap_or(0).max(0),
                cost_usd: row
                    .get("sdkCostUsd")
                    .and_then(Value::as_f64)
                    .filter(|c| c.is_finite() && *c >= 0.0)
                    .unwrap_or(0.0),
            };
            if t.total() == 0 {
                continue;
            }
            source_counter.records_count += 1;
            let key = (day, tool_id, tool_name, family, model);
            merged.entry(key).or_default().max_with(&t);
        }
    }
    merged
}

fn compute_streaks(day_totals: &BTreeMap<i64, i64>, today: i64) -> (i64, i64) {
    let mut current = 0i64;
    let mut cursor = if day_totals.get(&today).copied().unwrap_or(0) > 0 {
        today
    } else if day_totals.get(&(today - 1)).copied().unwrap_or(0) > 0 {
        today - 1
    } else {
        i64::MIN
    };
    if cursor != i64::MIN {
        while day_totals.get(&cursor).copied().unwrap_or(0) > 0 {
            current += 1;
            cursor -= 1;
        }
    }
    let mut longest = 0i64;
    let mut run = 0i64;
    let mut prev_day: Option<i64> = None;
    for (&day, &val) in day_totals {
        if val <= 0 {
            continue;
        }
        if prev_day.is_some_and(|p| day == p + 1) {
            run += 1;
        } else {
            run = 1;
        }
        longest = longest.max(run);
        prev_day = Some(day);
    }
    (current, longest)
}

fn round1(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    (v * 10.0).round() / 10.0
}

fn round2(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    (v * 100.0).round() / 100.0
}

fn cache_hit_pct(input: i64, cache_read: i64, cache_write: i64) -> Option<f64> {
    let denom = input.saturating_add(cache_read).saturating_add(cache_write);
    if denom <= 0 {
        return None;
    }
    Some(round1((cache_read as f64) * 100.0 / (denom as f64)))
}

fn build_snapshot(st: &mut UsageCacheState, now_ms: i64) -> Value {
    let (today, _cur_hour, tz_offset_sec) = local_day_and_hour(now_ms);
    let heatmap_start = today - (HEATMAP_DAYS - 1);
    let daily_start = today - (DAILY_WINDOW_DAYS - 1);
    let burn_cutoff = now_ms - BURN_WINDOW_MS;
    let hour_cutoff = now_ms - HOUR_WINDOW_MS;
    let spark_start = now_ms - (SPARK_BUCKETS as i64) * SPARK_BUCKET_MS;
    let live_cutoff = now_ms - LIVE_LOOKBACK_MS;

    let mut src_cindy = SourceCounter {
        id: "cindy",
        name: "Cindy 全引擎账本",
        origin: "cindy",
        note: "Antigravity / Codex / 插件引擎 / Pi",
        sessions_count: 0,
        records_count: 0,
        last_synced_ms: None,
    };
    let mut src_agy = SourceCounter {
        id: "external-agy",
        name: "独立 Antigravity IDE & CLI",
        origin: "external",
        note: "~/.gemini/antigravity*",
        sessions_count: 0,
        records_count: 0,
        last_synced_ms: None,
    };
    let mut src_codex = SourceCounter {
        id: "external-codex",
        name: "独立 Codex CLI / App",
        origin: "external",
        note: "~/.codex/sessions",
        sessions_count: 0,
        records_count: 0,
        last_synced_ms: None,
    };
    let mut src_claude = SourceCounter {
        id: "external-claude",
        name: "独立 Claude Code",
        origin: "external",
        note: "~/.claude/projects",
        sessions_count: 0,
        records_count: 0,
        last_synced_ms: None,
    };

    // 1. Read Cindy daily ledger & non-credential AGY session watermark IDs
    let cindy_ledger_rows = read_cindy_ledgers(&st.cindy_ledgers, &mut src_cindy);
    let mut cindy_agy_direct = read_cindy_agy_watermark_ids(&st.cindy_agy_watermarks);

    // 2. Refresh file summaries for all discovered files (external full history + Cindy live 36h)
    let mut raw_entries: Vec<(&DiscoveredFile, CachedFileSummary, i64)> =
        Vec::with_capacity(st.discovered_files.len());
    let mut active_paths: HashSet<PathBuf> = HashSet::with_capacity(st.discovered_files.len());

    // Sort newest first so dedup keeps freshest file when duplicates exist across sessions/archived
    let mut file_meta_pairs: Vec<(i64, u64, usize)> = Vec::with_capacity(st.discovered_files.len());
    for (idx, df) in st.discovered_files.iter().enumerate() {
        let Ok(meta) = df.path.symlink_metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let mtime_ms = meta.modified().map(system_time_to_epoch_ms).unwrap_or(0);
        let len = meta.len();
        file_meta_pairs.push((mtime_ms, len, idx));
    }
    file_meta_pairs.sort_by_key(|(mtime, _, _)| std::cmp::Reverse(*mtime));

    for (mtime_ms, len, idx) in file_meta_pairs {
        let df = &st.discovered_files[idx];
        active_paths.insert(df.path.clone());

        let needs_recent = mtime_ms >= live_cutoff;
        let cache_hit = st.file_summaries.get(&df.path).is_some_and(|cached| {
            cached.mtime_ms == mtime_ms
                && cached.len == len
                // Disk-loaded entries have empty recent_turns; re-parse recent files once after restart.
                && (!needs_recent || !cached.recent_turns.is_empty() || cached.day_buckets.is_empty())
        });

        if !cache_hit {
            let summary = match df.kind {
                FileKind::AntigravityIde
                | FileKind::AntigravityCli
                | FileKind::CindyAntigravity => parse_antigravity_transcript(
                    &df.path,
                    df.conv_id.as_deref(),
                    mtime_ms,
                    len,
                    now_ms,
                ),
                FileKind::Codex | FileKind::CindyCodex => {
                    parse_codex_rollout(&df.path, mtime_ms, len, now_ms)
                }
                FileKind::ClaudeCode => parse_claude_project_jsonl(&df.path, mtime_ms, len, now_ms),
            };
            if mtime_ms < now_ms - IMMUTABLE_AGE_MS {
                st.disk_dirty = true;
            }
            st.file_summaries.insert(df.path.clone(), summary);
        }

        if let Some(summary) = st.file_summaries.get(&df.path).cloned() {
            if matches!(df.kind, FileKind::AntigravityCli | FileKind::CindyAntigravity)
                && summary.is_cindy_originator
                && let Some(ref cid) = df.conv_id
            {
                cindy_agy_direct.insert(cid.clone());
            }
            raw_entries.push((df, summary, mtime_ms));
        }
    }

    // Prune deleted files from RAM cache
    st.file_summaries.retain(|p, _| active_paths.contains(p));

    // Propagate Cindy ownership from direct Cindy AGY conversations to their spawned subagents
    // (`invoke_subagent`) so subagents under `~/.gemini/antigravity-cli/brain` are never miscounted
    // as external standalone CLI usage and stay aligned with Cindy's ledger (Option A).
    let mut cindy_agy_subagents: HashSet<String> = HashSet::new();
    let mut changed = true;
    while changed {
        changed = false;
        for (df, summary, _) in &raw_entries {
            if !matches!(df.kind, FileKind::AntigravityCli | FileKind::CindyAntigravity) {
                continue;
            }
            let Some(ref cid) = df.conv_id else {
                continue;
            };
            if cindy_agy_direct.contains(cid) || cindy_agy_subagents.contains(cid) {
                for child in &summary.spawned_conv_ids {
                    if !cindy_agy_direct.contains(child) && cindy_agy_subagents.insert(child.clone())
                    {
                        changed = true;
                    }
                }
            }
        }
    }

    // Classify entries into (df, summary, is_cindy, is_cindy_subagent, eff_tool_id, eff_tool_name, eff_origin)
    let mut parsed_entries: Vec<(
        &DiscoveredFile,
        CachedFileSummary,
        bool,
        bool,
        &'static str,
        &'static str,
        &'static str,
    )> = Vec::with_capacity(raw_entries.len());
    let mut seen_dedup_ext: HashSet<String> = HashSet::new();
    let mut seen_dedup_cindy: HashSet<String> = HashSet::new();

    for (df, summary, mtime_ms) in raw_entries {
        let (is_cindy, is_cindy_subagent, eff_tool_id, eff_tool_name, eff_origin) = match df.kind {
            // Cindy's Codex runner writes rollouts into ~/.codex/sessions with originator="cindy"
            // while also recording them in Cindy's ledger.
            FileKind::Codex if summary.is_cindy_originator => {
                (true, false, "cindy-codex", "Codex", "cindy")
            }
            // Cindy's Antigravity ACP plugin can also write into ~/.gemini/antigravity-cli/brain
            // alongside Cindy's ledger. Reclassify both direct sessions and their subagents.
            FileKind::AntigravityCli => {
                if df
                    .conv_id
                    .as_ref()
                    .is_some_and(|cid| cindy_agy_direct.contains(cid))
                {
                    (true, false, "cindy-agy", "Antigravity", "cindy")
                } else if df
                    .conv_id
                    .as_ref()
                    .is_some_and(|cid| cindy_agy_subagents.contains(cid))
                {
                    (true, true, "cindy-agy", "Antigravity", "cindy")
                } else {
                    (false, false, df.tool_id, df.tool_name, df.origin)
                }
            }
            FileKind::CindyAntigravity => {
                let sub = df
                    .conv_id
                    .as_ref()
                    .is_some_and(|cid| cindy_agy_subagents.contains(cid));
                (true, sub, df.tool_id, df.tool_name, df.origin)
            }
            FileKind::CindyCodex => (true, false, df.tool_id, df.tool_name, df.origin),
            FileKind::AntigravityIde | FileKind::Codex | FileKind::ClaudeCode => {
                (false, false, df.tool_id, df.tool_name, df.origin)
            }
        };

        if let Some(ref dk) = summary.dedup_key {
            let set = if is_cindy {
                &mut seen_dedup_cindy
            } else {
                &mut seen_dedup_ext
            };
            if !set.insert(dk.clone()) {
                continue;
            }
        }

        let counter = match df.kind {
            FileKind::AntigravityIde => Some(&mut src_agy),
            FileKind::AntigravityCli if !is_cindy => Some(&mut src_agy),
            FileKind::Codex if !is_cindy => Some(&mut src_codex),
            FileKind::ClaudeCode => Some(&mut src_claude),
            _ => None,
        };
        if let Some(c) = counter {
            c.sessions_count += 1;
            c.records_count += summary.day_buckets.len();
            c.last_synced_ms = Some(
                c.last_synced_ms
                    .map_or(mtime_ms, |prev| prev.max(mtime_ms)),
            );
        } else if is_cindy {
            src_cindy.last_synced_ms = Some(
                src_cindy
                    .last_synced_ms
                    .map_or(mtime_ms, |prev| prev.max(mtime_ms)),
            );
        }
        parsed_entries.push((
            df,
            summary,
            is_cindy,
            is_cindy_subagent,
            eff_tool_id,
            eff_tool_name,
            eff_origin,
        ));
    }

    // 3. Aggregate daily (day, tool_id, tool_name, family, origin, model) -> TokenTotals
    type AggKey = (i64, &'static str, &'static str, &'static str, &'static str, String);
    let mut daily_agg: HashMap<AggKey, TokenTotals> = HashMap::new();
    let mut cindy_today_live: HashMap<(&'static str, &'static str, &'static str, String), TokenTotals> =
        HashMap::new();

    // Seed Cindy ledger rows
    for ((day, tool_id, tool_name, family, model), totals) in cindy_ledger_rows {
        if day < heatmap_start || day > today {
            continue;
        }
        daily_agg
            .entry((day, tool_id, tool_name, family, "cindy", model))
            .or_default()
            .add(&totals);
    }

    // Live metrics accumulators
    let mut spark_all = [0i64; SPARK_BUCKETS];
    let mut spark_cindy = [0i64; SPARK_BUCKETS];
    let mut spark_ext = [0i64; SPARK_BUCKETS];
    let mut burn5_all = 0i64;
    let mut burn5_cindy = 0i64;
    let mut burn5_ext = 0i64;
    let mut hour1_all = TokenTotals::default();
    let mut hour1_cindy = TokenTotals::default();
    let mut hour1_ext = TokenTotals::default();
    let mut active_tool_ids: HashSet<String> = HashSet::new();
    let mut active_models: HashSet<String> = HashSet::new();
    let mut model_burn5: HashMap<String, i64> = HashMap::new();
    let mut tool_burn5: HashMap<String, i64> = HashMap::new();
    let mut session_burn5: HashMap<String, i64> = HashMap::new();

    // Today 24h hourly buckets: (hour, tool_id, family, origin) -> TokenTotals
    let mut hourly_today: HashMap<(u8, &'static str, &'static str, &'static str), TokenTotals> =
        HashMap::new();

    for (df, summary, is_cindy, is_cindy_subagent, eff_tool_id, eff_tool_name, eff_origin) in
        &parsed_entries
    {
        let is_cindy = *is_cindy;
        let is_cindy_subagent = *is_cindy_subagent;
        let eff_tool_id = *eff_tool_id;
        let eff_tool_name = *eff_tool_name;
        let eff_origin = *eff_origin;

        if !is_cindy {
            for b in &summary.day_buckets {
                if b.day < heatmap_start || b.day > today {
                    continue;
                }
                daily_agg
                    .entry((
                        b.day,
                        eff_tool_id,
                        eff_tool_name,
                        df.family,
                        eff_origin,
                        b.model.clone(),
                    ))
                    .or_default()
                    .add(&b.totals);
            }
        } else if !is_cindy_subagent {
            // Option A: track Cindy direct (non-subagent) live today totals to bridge unflushed
            // ledger lag while staying aligned with Cindy's own ledger accounting.
            for b in &summary.day_buckets {
                if b.day == today {
                    cindy_today_live
                        .entry((eff_tool_id, eff_tool_name, df.family, b.model.clone()))
                        .or_default()
                        .add(&b.totals);
                }
            }
        }

        // Skip Cindy subagent turns from hourly/live totals under Option A so hourlyToday and
        // daily totals remain consistent with Cindy's ledger.
        if is_cindy_subagent {
            continue;
        }

        // Process recent turns (both Cindy and external) for hourly today & 60m live telemetry
        for turn in &summary.recent_turns {
            let tok = turn.totals.total();
            if tok <= 0 {
                continue;
            }
            if turn.day == today {
                hourly_today
                    .entry((turn.hour, eff_tool_id, df.family, eff_origin))
                    .or_default()
                    .add(&turn.totals);
            }
            if turn.ts_ms >= spark_start && turn.ts_ms <= now_ms + 60_000 {
                let raw_idx = (turn.ts_ms - spark_start) / SPARK_BUCKET_MS;
                let bidx = raw_idx.clamp(0, (SPARK_BUCKETS as i64) - 1) as usize;
                spark_all[bidx] = spark_all[bidx].saturating_add(tok);
                if is_cindy {
                    spark_cindy[bidx] = spark_cindy[bidx].saturating_add(tok);
                } else {
                    spark_ext[bidx] = spark_ext[bidx].saturating_add(tok);
                }
            }
            if turn.ts_ms >= hour_cutoff && turn.ts_ms <= now_ms + 60_000 {
                hour1_all.add(&turn.totals);
                if is_cindy {
                    hour1_cindy.add(&turn.totals);
                } else {
                    hour1_ext.add(&turn.totals);
                }
            }
            if turn.ts_ms >= burn_cutoff && turn.ts_ms <= now_ms + 60_000 {
                burn5_all = burn5_all.saturating_add(tok);
                if is_cindy {
                    burn5_cindy = burn5_cindy.saturating_add(tok);
                } else {
                    burn5_ext = burn5_ext.saturating_add(tok);
                }
                active_tool_ids.insert(eff_tool_id.to_string());
                active_models.insert(turn.model.clone());
                *model_burn5.entry(turn.model.clone()).or_default() += tok;
                *tool_burn5.entry(eff_tool_id.to_string()).or_default() += tok;
                if let Some(ref sid) = summary.session_id {
                    *session_burn5.entry(sid.clone()).or_default() += tok;
                }
            }
        }
    }

    // Bridge unflushed Cindy today counts without double-counting
    for ((tool_id, tool_name, family, model), live_t) in cindy_today_live {
        let entry = daily_agg
            .entry((today, tool_id, tool_name, family, "cindy", model))
            .or_default();
        if live_t.total() > entry.total() {
            entry.max_with(&live_t);
        }
    }

    // 4. Build heatmap totals (217 days) and streaks
    let mut hm_all: BTreeMap<i64, i64> = BTreeMap::new();
    let mut hm_cindy: BTreeMap<i64, i64> = BTreeMap::new();
    let mut hm_ext: BTreeMap<i64, i64> = BTreeMap::new();
    let mut daily_rows_30: BTreeMap<i64, Vec<Value>> = BTreeMap::new();

    for ((day, tool_id, tool_name, family, origin, model), totals) in daily_agg {
        let tot = totals.total();
        if tot <= 0 {
            continue;
        }
        *hm_all.entry(day).or_default() += tot;
        if origin == "cindy" {
            *hm_cindy.entry(day).or_default() += tot;
        } else {
            *hm_ext.entry(day).or_default() += tot;
        }
        if day >= daily_start && day <= today {
            daily_rows_30.entry(day).or_default().push(json!({
                "toolId": tool_id,
                "toolName": tool_name,
                "family": family,
                "origin": origin,
                "model": model,
                "input": totals.input,
                "output": totals.output,
                "cacheRead": totals.cache_read,
                "cacheWrite": totals.cache_write,
                "turns": totals.turns,
                "costUsd": round2(totals.cost_usd),
            }));
        }
    }

    let (cur_all, long_all) = compute_streaks(&hm_all, today);
    let (cur_cindy, long_cindy) = compute_streaks(&hm_cindy, today);
    let (cur_ext, long_ext) = compute_streaks(&hm_ext, today);

    let heatmap: Vec<Value> = (heatmap_start..=today)
        .map(|d| {
            json!({
                "day": format_ymd_days(d),
                "all": hm_all.get(&d).copied().unwrap_or(0),
                "cindy": hm_cindy.get(&d).copied().unwrap_or(0),
                "external": hm_ext.get(&d).copied().unwrap_or(0),
            })
        })
        .collect();

    let daily: Vec<Value> = (daily_start..=today)
        .map(|d| {
            let entries = daily_rows_30.remove(&d).unwrap_or_default();
            json!({
                "day": format_ymd_days(d),
                "entries": entries,
            })
        })
        .collect();

    let mut hourly_grouped: BTreeMap<u8, Vec<Value>> = BTreeMap::new();
    for ((hour, tool_id, family, origin), totals) in hourly_today {
        let tot = totals.total();
        if tot <= 0 {
            continue;
        }
        hourly_grouped.entry(hour).or_default().push(json!({
            "toolId": tool_id,
            "family": family,
            "origin": origin,
            "total": tot,
            "input": totals.input,
            "output": totals.output,
            "cacheRead": totals.cache_read,
            "cacheWrite": totals.cache_write,
        }));
    }
    let hourly_today_json: Vec<Value> = (0u8..24)
        .map(|h| {
            json!({
                "hour": h,
                "entries": hourly_grouped.remove(&h).unwrap_or_default(),
            })
        })
        .collect();

    // Sparkline arrays in tok/min (each bucket is 2 minutes)
    let to_rates = |arr: [i64; SPARK_BUCKETS]| -> (Vec<f64>, f64) {
        let mut peak = 0.0f64;
        let out: Vec<f64> = arr
            .into_iter()
            .map(|v| {
                let r = round1((v as f64) / 2.0);
                if r > peak {
                    peak = r;
                }
                r
            })
            .collect();
        (out, peak)
    };
    let (sp_all, peak_all) = to_rates(spark_all);
    let (sp_cindy, peak_cindy) = to_rates(spark_cindy);
    let (sp_ext, peak_ext) = to_rates(spark_ext);

    let mut active_tools_sorted: Vec<String> = active_tool_ids.into_iter().collect();
    active_tools_sorted.sort();
    let mut active_models_sorted: Vec<String> = active_models.into_iter().collect();
    active_models_sorted.sort();

    let model_rates: serde_json::Map<String, Value> = model_burn5
        .into_iter()
        .map(|(k, v)| (k, json!(round1((v as f64) / 5.0))))
        .collect();
    let tool_rates: serde_json::Map<String, Value> = tool_burn5
        .into_iter()
        .map(|(k, v)| (k, json!(round1((v as f64) / 5.0))))
        .collect();
    let session_rates: serde_json::Map<String, Value> = session_burn5
        .into_iter()
        .map(|(k, v)| (k, json!(round1((v as f64) / 5.0))))
        .collect();

    let sources: Vec<Value> = [src_cindy, src_agy, src_codex, src_claude]
        .into_iter()
        .map(|s| {
            let status = if s.sessions_count > 0 || s.records_count > 0 {
                "synced"
            } else {
                "idle"
            };
            json!({
                "id": s.id,
                "name": s.name,
                "origin": s.origin,
                "note": s.note,
                "status": status,
                "sessionsCount": s.sessions_count,
                "recordsCount": s.records_count,
                "lastSyncedAt": s.last_synced_ms,
            })
        })
        .collect();

    let mut payload = json!({
        "updatedAt": 0,
        "today": format_ymd_days(today),
        "timezoneOffsetSec": tz_offset_sec,
        "live": {
            "burnRatePerMin": {
                "all": round1((burn5_all as f64) / 5.0),
                "cindy": round1((burn5_cindy as f64) / 5.0),
                "external": round1((burn5_ext as f64) / 5.0),
            },
            "peakRatePerMin60m": {
                "all": peak_all,
                "cindy": peak_cindy,
                "external": peak_ext,
            },
            "lastHourTokens": {
                "all": hour1_all.total(),
                "cindy": hour1_cindy.total(),
                "external": hour1_ext.total(),
            },
            "lastHourCacheHitPct": {
                "all": cache_hit_pct(hour1_all.input, hour1_all.cache_read, hour1_all.cache_write),
                "cindy": cache_hit_pct(hour1_cindy.input, hour1_cindy.cache_read, hour1_cindy.cache_write),
                "external": cache_hit_pct(hour1_ext.input, hour1_ext.cache_read, hour1_ext.cache_write),
            },
            "sparkline60m": {
                "all": sp_all,
                "cindy": sp_cindy,
                "external": sp_ext,
            },
            "activeToolIds": active_tools_sorted,
            "activeModels": active_models_sorted,
            "modelRates": model_rates,
            "toolRates": tool_rates,
            "sessionRates": session_rates,
        },
        "hourlyToday": hourly_today_json,
        "daily": daily,
        "heatmap": heatmap,
        "streak": {
            "currentAll": cur_all,
            "longestAll": long_all,
            "currentCindy": cur_cindy,
            "longestCindy": long_cindy,
            "currentExternal": cur_ext,
            "longestExternal": long_ext,
        },
        "sources": sources,
    });

    // Keep `updatedAt` stable while the actual usage content is unchanged so paired iOS/iPadOS
    // clients (`PanelFeed.set` equality check) skip redundant SwiftUI & Canvas redraws when idle.
    if st.last_payload_body.as_ref() != Some(&payload) {
        st.last_payload_body = Some(payload.clone());
        st.last_changed_ms = now_ms;
    }
    payload["updatedAt"] = json!(st.last_changed_ms);
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempHome(PathBuf);

    impl TempHome {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!(
                "pb-ai-usage-{tag}-{}-{}",
                std::process::id(),
                now_epoch_ms()
            ));
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for TempHome {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_file(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    #[test]
    fn normalizes_model_names_consistently() {
        assert_eq!(normalize_model_name("gemini-4-neon-xhigh"), "Gemini 4 Neon");
        assert_eq!(normalize_model_name("gemini-4-neon-high"), "Gemini 4 Neon");
        assert_eq!(normalize_model_name("gemini-4-neon"), "Gemini 4 Neon");
        assert_eq!(normalize_model_name("gpt-6.2-sol"), "GPT-6.2 Sol");
        assert_eq!(normalize_model_name("claude-opus-5-5-medium"), "Claude Opus 5.5");
        assert_eq!(
            normalize_model_name("qwen4-35b-a3b-ud-q4_k_xl"),
            "Qwen4 35B A3B"
        );
    }

    #[test]
    fn aggregates_cindy_and_external_without_double_counting_and_computes_live_rates() {
        let home = TempHome::new("full");
        let now_ms = parse_iso_ms("2026-12-13T12:30:00Z").unwrap();
        let (today, _, _) = local_day_and_hour(now_ms);
        let today_str = format_ymd_days(today);
        let yest_str = format_ymd_days(today - 1);

        // 1. Cindy ledger (today + yesterday)
        let cindy_ledger = home.0.join(
            "Library/Application Support/CindyGlobal/owners/secret-owner-id/provider-usage-by-party.json",
        );
        write_file(
            &cindy_ledger,
            &json!({
                "version": 1,
                "rows": [
                    {
                        "day": today_str,
                        "providerId": "acp-plugin:_root__cindy-antigravity-acp:agy",
                        "kind": "acp",
                        "model": "gemini-4-neon",
                        "turns": 5,
                        "inputTokens": 10000,
                        "outputTokens": 2000,
                        "cacheReadTokens": 88000,
                        "cacheCreateTokens": 0,
                        "sdkCostUsd": 0
                    },
                    {
                        "day": yest_str,
                        "providerId": "openai",
                        "kind": "codex",
                        "model": "gpt-6.2-sol",
                        "turns": 3,
                        "inputTokens": 5000,
                        "outputTokens": 1000,
                        "cacheReadTokens": 94000,
                        "cacheCreateTokens": 0,
                        "sdkCostUsd": 0
                    }
                ]
            })
            .to_string(),
        );

        // 2. External Antigravity CLI transcript with a live turn 1 minute ago
        let agy_cli = home.0.join(
            ".gemini/antigravity-cli/brain/conv-1111/.system_generated/logs/transcript.jsonl",
        );
        write_file(
            &agy_cli,
            concat!(
                r#"{"step_index":0,"type":"USER_INPUT","text":"super secret prompt"}"#,
                "\n",
                r#"{"step_index":1,"type":"PLANNER_RESPONSE","created_at":"2026-12-13T12:29:00Z","model":"gemini-4-neon-xhigh","input_tokens":5000,"output_tokens":1000,"cache_read_tokens":44000}"#,
                "\n"
            ),
        );

        // 3. External Codex rollout — verify input_tokens includes cached_input_tokens
        //    and duplicate identical total_token_usage lines do not double count!
        let codex = home
            .0
            .join(".codex/sessions/2026/12/13/rollout-2026-12-13-abc.jsonl");
        write_file(
            &codex,
            concat!(
                r#"{"type":"session_meta","payload":{"id":"thr-1","cwd":"/tmp/demo"}}"#,
                "\n",
                r#"{"type":"turn_context","payload":{"model":"gpt-6.2-sol"}}"#,
                "\n",
                r#"{"type":"event_msg","timestamp":"2026-12-13T12:28:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":10000,"cached_input_tokens":8000,"cache_write_input_tokens":0,"output_tokens":500,"total_tokens":10500}}}}"#,
                "\n",
                r#"{"type":"event_msg","timestamp":"2026-12-13T12:28:05Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":10000,"cached_input_tokens":8000,"cache_write_input_tokens":0,"output_tokens":500,"total_tokens":10500}}}}"#,
                "\n"
            ),
        );

        // 4. External Claude Code JSONL with streaming chunk dedup on same message.id
        let claude = home.0.join(".claude/projects/demo/session-99.jsonl");
        write_file(
            &claude,
            concat!(
                r#"{"type":"assistant","timestamp":"2026-12-13T12:27:00Z","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":200,"output_tokens":50,"cache_read_input_tokens":1800,"cache_creation_input_tokens":0}}}"#,
                "\n",
                r#"{"type":"assistant","timestamp":"2026-12-13T12:27:02Z","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":200,"output_tokens":250,"cache_read_input_tokens":1800,"cache_creation_input_tokens":0}}}"#,
                "\n"
            ),
        );

        let cache_file = home.0.join("ai-usage-cache.json");
        let mon = UsageMonitor::with_home(home.0.clone(), Some(cache_file));
        let snap = mon.api_response_at(now_ms);
        let serialized = snap.to_string();

        // Privacy checks: no prompts, no owner IDs, no paths
        assert!(!serialized.contains("super secret prompt"));
        assert!(!serialized.contains("secret-owner-id"));

        // Heatmap today totals:
        // Cindy today = 10000+2000+88000 = 100_000
        // External today = AGY(5000+1000+44000=50_000) + Codex(2000 uncached + 8000 cached + 500 out = 10_500) + Claude(200+250+1800 = 2_250) = 62_750
        let hm = snap["heatmap"].as_array().unwrap();
        assert_eq!(hm.len(), HEATMAP_DAYS as usize);
        let today_hm = hm.last().unwrap();
        assert_eq!(today_hm["day"], today_str);
        assert_eq!(today_hm["cindy"], 100_000);
        assert_eq!(today_hm["external"], 62_750);
        assert_eq!(today_hm["all"], 162_750);

        // Streak: both today and yesterday have activity -> currentAll = 2
        assert_eq!(snap["streak"]["currentAll"], 2);
        assert_eq!(snap["streak"]["longestAll"], 2);

        // Live 5m burn rate (all 3 external turns within 5m: 62_750 / 5 = 12_550.0 tok/min)
        assert_eq!(snap["live"]["burnRatePerMin"]["external"], 12_550.0);
        assert_eq!(snap["live"]["lastHourTokens"]["external"], 62_750);
        assert_eq!(
            snap["live"]["sessionRates"]["antigravity:conv-1111"],
            10_000.0
        );
        assert_eq!(snap["live"]["sparkline60m"]["all"].as_array().unwrap().len(), 30);

        // Sources report synced for all 4
        let sources = snap["sources"].as_array().unwrap();
        assert_eq!(sources.len(), 4);
        assert!(sources.iter().all(|s| s["status"] == "synced"));
    }

    #[test]
    fn reclassifies_cindy_originated_codex_rollouts_and_keeps_idle_timestamp_stable() {
        let home = TempHome::new("cindy-codex-dedup");
        let now_ms = parse_iso_ms("2026-12-13T12:30:00Z").unwrap();
        let (today, _, _) = local_day_and_hour(now_ms);
        let today_str = format_ymd_days(today);

        // Cindy ledger already recorded today's Codex usage (50_000 total)
        let cindy_ledger = home.0.join(
            "Library/Application Support/CindyGlobal/owners/owner-1/provider-usage-by-party.json",
        );
        write_file(
            &cindy_ledger,
            &json!({
                "version": 1,
                "rows": [{
                    "day": today_str,
                    "providerId": "openai",
                    "kind": "codex",
                    "model": "gpt-6.3-astra",
                    "turns": 4,
                    "inputTokens": 5000,
                    "outputTokens": 1000,
                    "cacheReadTokens": 44000,
                    "cacheCreateTokens": 0,
                    "sdkCostUsd": 0
                }]
            })
            .to_string(),
        );

        // Cindy also wrote the same Codex session into ~/.codex/sessions with originator="cindy"
        let codex = home
            .0
            .join(".codex/sessions/2026/12/13/rollout-2026-12-13-cindy.jsonl");
        write_file(
            &codex,
            concat!(
                r#"{"type":"session_meta","payload":{"id":"thr-cindy","originator":"cindy","source":"vscode"}}"#,
                "\n",
                r#"{"type":"turn_context","payload":{"model":"gpt-6.3-astra"}}"#,
                "\n",
                r#"{"type":"event_msg","timestamp":"2026-12-13T12:28:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":49000,"cached_input_tokens":44000,"cache_write_input_tokens":0,"output_tokens":1000,"total_tokens":50000}}}}"#,
                "\n"
            ),
        );

        let mon = UsageMonitor::with_home(home.0.clone(), None);
        let snap1 = mon.api_response_at(now_ms);

        // Must NOT double-count into external; cindy today stays 50_000, external stays 0
        let today_hm = snap1["heatmap"].as_array().unwrap().last().unwrap();
        assert_eq!(today_hm["cindy"], 50_000);
        assert_eq!(today_hm["external"], 0);
        assert_eq!(today_hm["all"], 50_000);

        // Live 5m burn rate & hourlyToday must be attributed to Cindy (10_000 tok/min), not external
        assert_eq!(snap1["live"]["burnRatePerMin"]["cindy"], 10_000.0);
        assert_eq!(snap1["live"]["burnRatePerMin"]["external"], 0.0);
        assert_eq!(snap1["live"]["toolRates"]["cindy-codex"], 10_000.0);
        assert!(snap1["live"]["toolRates"].get("ext-codex").is_none());

        // External Codex source reports idle since the only file in ~/.codex was Cindy-originated
        let ext_codex_src = snap1["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == "external-codex")
            .unwrap();
        assert_eq!(ext_codex_src["status"], "idle");

        // When idle (bypassing TTL via a fresh snapshot after 10 minutes with no new data),
        // two consecutive idle snapshots keep the exact same updatedAt timestamp.
        let idle_mon = UsageMonitor::with_home(home.0.clone(), None);
        let idle_t1 = now_ms + 2 * 3600 * 1000;
        let idle_t2 = idle_t1 + 10_000;
        let s_a = idle_mon.api_response_at(idle_t1);
        {
            let mut st = idle_mon.state.lock().unwrap();
            st.last_refresh = None;
        }
        let s_b = idle_mon.api_response_at(idle_t2);
        assert_eq!(s_a["updatedAt"], s_b["updatedAt"]);
        assert_eq!(s_a, s_b);
    }

    #[test]
    fn reclassifies_cindy_agy_cli_and_subagents_under_option_a() {
        let home = TempHome::new("cindy-agy-cli-dedup");
        let now_ms = parse_iso_ms("2026-12-13T12:30:00Z").unwrap();
        let (today, _, _) = local_day_and_hour(now_ms);
        let today_str = format_ymd_days(today);
        let yest_str = format_ymd_days(today - 1);

        let parent_id = "2371069d-0332-4569-afda-ca9ed06d2f8b";
        let child_id = "9d4b8fc6-a48b-4711-8888-111122223333";
        let ext_id = "301a9e5f-6a92-4aaa-9999-444455556666";

        // Cindy ledger already recorded yesterday's parent AGY usage (100_000)
        let cindy_ledger = home.0.join(
            "Library/Application Support/CindyGlobal/owners/owner-1/provider-usage-by-party.json",
        );
        write_file(
            &cindy_ledger,
            &json!({
                "version": 1,
                "rows": [{
                    "day": yest_str,
                    "providerId": "acp-plugin:_root__cindy-antigravity-acp:agy",
                    "kind": "acp",
                    "model": "gemini-4-neon",
                    "turns": 5,
                    "inputTokens": 10000,
                    "outputTokens": 2000,
                    "cacheReadTokens": 88000,
                    "cacheCreateTokens": 0,
                    "sdkCostUsd": 0
                }]
            })
            .to_string(),
        );

        // Cindy briefing watermarks also registers parent_id
        let wm = home.0.join(
            "Library/Application Support/CindyGlobal/owners/owner-1/plugin-engine-briefing-watermarks.json",
        );
        write_file(
            &wm,
            &json!({ "version": 1, "sessions": { parent_id: { "peakContextTokens": 100000 } } })
                .to_string(),
        );

        // 1. Cindy AGY parent written into ~/.gemini/antigravity-cli/brain (yesterday 100_000 + today live 25_000),
        //    spawning child_id via invoke_subagent
        let parent_path = home.0.join(format!(
            ".gemini/antigravity-cli/brain/{parent_id}/.system_generated/logs/transcript.jsonl"
        ));
        write_file(
            &parent_path,
            &format!(
                concat!(
                    "{{\"step_index\":0,\"type\":\"USER_INPUT\",\"text\":\"<cindy-skills> hi\"}}\n",
                    "{{\"step_index\":1,\"type\":\"PLANNER_RESPONSE\",\"created_at\":\"{yest}T10:00:00Z\",\"model\":\"gemini-4-neon-xhigh\",\"input_tokens\":10000,\"output_tokens\":2000,\"cache_read_tokens\":88000}}\n",
                    "{{\"step_index\":2,\"type\":\"TOOL_RESULT\",\"tool\":\"invoke_subagent\",\"conversationId\":\"{child}\"}}\n",
                    "{{\"step_index\":3,\"type\":\"PLANNER_RESPONSE\",\"created_at\":\"{today}T12:29:00Z\",\"model\":\"gemini-4-neon-xhigh\",\"input_tokens\":5000,\"output_tokens\":1000,\"cache_read_tokens\":19000}}\n"
                ),
                yest = yest_str,
                today = today_str,
                child = child_id
            ),
        );

        // 2. Spawned subagent inside ~/.gemini/antigravity-cli/brain (NO Cindy prompt markers!)
        let child_path = home.0.join(format!(
            ".gemini/antigravity-cli/brain/{child_id}/.system_generated/logs/transcript.jsonl"
        ));
        write_file(
            &child_path,
            &format!(
                concat!(
                    "{{\"step_index\":0,\"type\":\"USER_INPUT\",\"text\":\"subagent task\"}}\n",
                    "{{\"step_index\":1,\"type\":\"PLANNER_RESPONSE\",\"created_at\":\"{yest}T10:01:00Z\",\"model\":\"gemini-4-neon-xhigh\",\"input_tokens\":4000,\"output_tokens\":1000,\"cache_read_tokens\":35000}}\n"
                ),
                yest = yest_str
            ),
        );

        // 3. Genuine external standalone Antigravity CLI session (10_000 yesterday) whose prompt
        //    mentions `cindy_memory` / `CindyGlobal/owners` in code discussion — must NOT be
        //    falsely reclassified as Cindy!
        let ext_path = home.0.join(format!(
            ".gemini/antigravity-cli/brain/{ext_id}/.system_generated/logs/transcript.jsonl"
        ));
        write_file(
            &ext_path,
            &format!(
                concat!(
                    "{{\"step_index\":0,\"type\":\"USER_INPUT\",\"text\":\"debugging cindy_memory and CindyGlobal/owners in PhoneBox\"}}\n",
                    "{{\"step_index\":1,\"type\":\"PLANNER_RESPONSE\",\"created_at\":\"{yest}T11:00:00Z\",\"model\":\"gemini-4-hydrogen-low\",\"input_tokens\":2000,\"output_tokens\":500,\"cache_read_tokens\":7500}}\n"
                ),
                yest = yest_str
            ),
        );

        let mon = UsageMonitor::with_home(home.0.clone(), None);
        let snap = mon.api_response_at(now_ms);

        let hm = snap["heatmap"].as_array().unwrap();
        let yest_hm = &hm[hm.len() - 2];
        let today_hm = hm.last().unwrap();

        // Yesterday: Cindy = 100_000 (Option A matches ledger, no parent dup, no subagent inflation),
        // External = ONLY 10_000 (genuine standalone CLI)
        assert_eq!(yest_hm["day"], yest_str);
        assert_eq!(yest_hm["cindy"], 100_000);
        assert_eq!(yest_hm["external"], 10_000);
        assert_eq!(yest_hm["all"], 110_000);

        // Today: live parent turn (25_000) bridges into Cindy today & live burn rate (5_000/min), NOT external
        assert_eq!(today_hm["day"], today_str);
        assert_eq!(today_hm["cindy"], 25_000);
        assert_eq!(today_hm["external"], 0);
        assert_eq!(snap["live"]["burnRatePerMin"]["cindy"], 5_000.0);
        assert_eq!(snap["live"]["burnRatePerMin"]["external"], 0.0);

        // External AGY source counts only the 1 genuine external session
        let ext_agy_src = snap["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == "external-agy")
            .unwrap();
        assert_eq!(ext_agy_src["sessionsCount"], 1);
    }
}
