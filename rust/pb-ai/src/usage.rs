//! All-Mac AI token consumption & real-time burn-rate aggregator (`/api/ai-usage`).
//!
//! Combines:
//! - Cindy internal ledgers (`CindyGlobal` / legacy `Cindy` `provider-usage-by-party.json`)
//! - Cindy transcripts for subagent reconciliation and live metrics (7 days of timestamped turns for quota windows)
//! - External Antigravity IDE (`~/.gemini/antigravity/brain`)
//! - External Antigravity CLI (`~/.gemini/antigravity-cli/brain`)
//! - External Codex CLI/App (`~/.codex/sessions` + `~/.codex/archived_sessions`)
//! - Pi sessions (external and Cindy)
//! - External Claude Code (`~/.claude/projects`)
//!
//! Privacy: extracts usage, timings and coarse status; never retains or emits
//! prompts, replies, titles, owner IDs, or host file paths.
//! Efficiency: demand-cached (2 s TTL, zero idle background wakeups) with `(mtime, len)` file
//! summary cache persisted to `ai-usage-cache.json` for historical files.

mod cycles;
mod details;
mod price_book;
mod pricing;
use details::Detail;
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
const LIVE_LOOKBACK_MS: i64 = 7 * 24 * 3600 * 1000;
const BURN_WINDOW_MS: i64 = 5 * 60 * 1000;
const HOUR_WINDOW_MS: i64 = 60 * 60 * 1000;
const SPARK_BUCKETS: usize = 30;
const SPARK_BUCKET_MS: i64 = 120_000; // 2 minutes per bucket -> 60 minutes total
const CACHE_SCHEMA_VERSION: u32 = 8;
const IMMUTABLE_AGE_MS: i64 = 10 * 60 * 1000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TokenTotals {
    input: i64,
    output: i64,
    cache_read: i64,
    cache_write: i64,
    turns: i64,
    cost_usd: f64,
    tiers: pricing::TierCounts,
}

impl TokenTotals {
    fn total(&self) -> i64 {
        self.input
            .saturating_add(self.output)
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
    }

    fn add(&mut self, other: &TokenTotals) {
        self.tiers.add(&other.tiers);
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
        self.tiers.hour_writes = self.tiers.hour_writes.max(other.tiers.hour_writes);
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
    detail: Detail,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    codex_account: Option<String>,
    #[serde(default)]
    spawned_conv_ids: Vec<String>,
    codex_subagent: bool,
    day_buckets: Vec<DayModelBucket>,
    // Only Pi logs identify the Google AI Ultra provider per request.
    // None distinguishes older cached Pi summaries from a known empty month.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pi_ultra_days: Option<BTreeMap<i64, i64>>,
    // None only after loading the on-disk summary. Some(empty) is a valid
    // in-memory result for a recently copied or compressed historical file.
    #[serde(skip)]
    recent_turns: Option<Vec<RecentTurn>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiskCachePayload {
    threshold: i64,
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
    CindyPi,
    Pi,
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

#[derive(Default)]
struct UsageCacheState {
    last_refresh: Option<Instant>,
    last_discovery: Option<Instant>,
    cached_response: Option<Value>,
    cached_quotas: Vec<crate::quotas::QuotaProvider>,
    cached_codex_home: Option<PathBuf>,
    cached_codex_account: Option<String>,
    last_payload_body: Option<Value>,
    last_changed_ms: i64,
    discovered_files: Vec<DiscoveredFile>,
    cindy_ledgers: Vec<PathBuf>,
    cindy_claude: HashSet<String>,
    cindy_agy_watermarks: Vec<PathBuf>,
    file_summaries: HashMap<PathBuf, CachedFileSummary>,
    disk_loaded: bool,
    threshold: i64,
    disk_dirty: bool,
    #[cfg(test)]
    parsed_files: usize,
}

pub struct UsageMonitor {
    home: PathBuf,
    configured_codex: Option<PathBuf>,
    cache_path: Option<PathBuf>,
    state: Mutex<UsageCacheState>,
    prices: Mutex<price_book::Store>,
}

impl UsageMonitor {
    pub fn new(cache_path: Option<PathBuf>) -> Arc<Self> {
        let root = crate::sessions::codex_sessions_root();
        Self::with_codex_home(
            pb_config::paths::home_dir(),
            cache_path,
            root.parent().map(Path::to_owned),
        )
    }

    pub fn with_home(home: PathBuf, cache_path: Option<PathBuf>) -> Arc<Self> {
        Self::with_codex_home(home, cache_path, None)
    }

    fn with_codex_home(
        home: PathBuf,
        cache_path: Option<PathBuf>,
        configured_codex: Option<PathBuf>,
    ) -> Arc<Self> {
        Arc::new(Self {
            home,
            configured_codex,
            prices: Mutex::new(price_book::Store::new(
                cache_path
                    .as_ref()
                    .map(|p| p.with_file_name("ai-prices.json")),
            )),
            cache_path,
            state: Mutex::new(UsageCacheState::default()),
        })
    }

    pub fn api_response(&self) -> Value {
        self.api_response_at(now_epoch_ms())
    }

    pub fn api_response_at(&self, now_ms: i64) -> Value {
        self.response_with_quotas(now_ms, &[], None)
    }

    pub fn with_quotas(&self, quotas: &[crate::quotas::QuotaProvider]) -> Value {
        self.response_with_quotas(now_epoch_ms(), quotas, None)
    }

    pub fn with_quota_monitor(&self, monitor: &Arc<crate::quotas::QuotaMonitor>) -> Value {
        let (quotas, scope) = monitor.usage_snapshot();
        self.response_with_quotas_and_account(
            now_epoch_ms(),
            &quotas,
            scope.as_ref().map(|s| s.home.as_path()),
            scope.as_ref().and_then(|s| s.account_key.as_deref()),
        )
    }

    fn response_with_quotas(
        &self,
        now_ms: i64,
        quotas: &[crate::quotas::QuotaProvider],
        codex_home: Option<&Path>,
    ) -> Value {
        self.response_with_quotas_and_account(now_ms, quotas, codex_home, None)
    }

    fn response_with_quotas_and_account(
        &self,
        now_ms: i64,
        quotas: &[crate::quotas::QuotaProvider],
        codex_home: Option<&Path>,
        codex_account: Option<&str>,
    ) -> Value {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now_inst = Instant::now();
        if let (Some(last), Some(resp)) = (st.last_refresh, st.cached_response.as_ref())
            && now_inst.saturating_duration_since(last) < REFRESH_TTL
            && st.cached_codex_home.as_deref() == codex_home
            && st.cached_codex_account.as_deref() == codex_account
            && st.cached_quotas == quotas
        {
            return resp.clone();
        }

        let mut prices = self.prices.lock().unwrap_or_else(|e| e.into_inner());
        prices.reload();
        let threshold = prices.active.long_context_above;
        if threshold != st.threshold {
            st.file_summaries.clear();
            st.threshold = threshold;
        }
        if !st.disk_loaded {
            st.disk_loaded = true;
            if let Some(ref path) = self.cache_path {
                load_disk_cache(path, &mut st.file_summaries, threshold);
            }
        }

        let need_discovery = st.cached_codex_home.as_deref() != codex_home
            || st
                .last_discovery
                .is_none_or(|t| now_inst.saturating_duration_since(t) >= DISCOVERY_TTL);
        if need_discovery {
            st.cindy_claude = details::claude_sessions(&self.home);
            st.cindy_ledgers = discovery::cindy_usage_ledger_files(&self.home);
            st.cindy_agy_watermarks = discovery::cindy_agy_watermark_files(&self.home);
            st.discovered_files =
                discover_all_log_files(&self.home, self.configured_codex.as_deref(), now_ms);
            st.last_discovery = Some(now_inst);
        }

        let resp = build_snapshot(
            &mut st,
            now_ms,
            &prices.active,
            quotas,
            codex_home,
            codex_account,
        );
        st.cached_codex_home = codex_home.map(Path::to_owned);
        st.cached_codex_account = codex_account.map(str::to_owned);
        st.cached_quotas = quotas.to_vec();
        drop(prices);
        if st.disk_dirty {
            st.disk_dirty = false;
            if let Some(ref path) = self.cache_path {
                save_disk_cache(path, &st.file_summaries, now_ms, threshold);
            }
        }
        st.last_refresh = Some(now_inst);
        st.cached_response = Some(resp.clone());
        resp
    }
}

fn load_disk_cache(path: &Path, out: &mut HashMap<PathBuf, CachedFileSummary>, threshold: i64) {
    let Ok(bytes) = fs::read(path) else {
        return;
    };
    let Ok(payload) = serde_json::from_slice::<DiskCachePayload>(&bytes) else {
        return;
    };
    if payload.version != CACHE_SCHEMA_VERSION || payload.threshold != threshold {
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
    threshold: i64,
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
        threshold,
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
    // Explicit engine identity takes precedence over a provider alias.
    if k == "pi" {
        ("cindy-pi", "Pi", "pi")
    } else if k == "acp" || p.contains("antigravity") || p.ends_with(":agy") {
        ("cindy-agy", "Antigravity", "antigravity")
    } else if k == "codex" || p.contains("codex") {
        ("cindy-codex", "Codex", "codex")
    } else if p == "pi" {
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
            && p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                e.eq_ignore_ascii_case("jsonl") || p.to_string_lossy().ends_with(".jsonl.zst")
            })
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

fn discover_all_log_files(
    home: &Path,
    configured_codex: Option<&Path>,
    now_ms: i64,
) -> Vec<DiscoveredFile> {
    let mut out = Vec::new();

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

    // 2. A configured home may already be a known Cindy account. Keep its
    // ownership and scan each directory once, even when the quota is unavailable.
    let subdirs = ["sessions", "archived_sessions"];
    let cindy_dirs = discovery::cindy_codex_log_dirs(home, &subdirs);
    let default = discovery::directory(home, ".codex");
    let custom = configured_codex.filter(|path| {
        Some(*path) != default.as_deref() && path.symlink_metadata().is_ok_and(|m| m.is_dir())
    });
    for codex in default.as_deref().into_iter().chain(custom) {
        for sub in subdirs {
            if let Some(dir) = discovery::directory(codex, sub)
                && !cindy_dirs.contains(&dir)
            {
                let mut paths = Vec::new();
                collect_jsonl_recursive(&dir, 5, None, &mut paths);
                for p in paths {
                    out.push(DiscoveredFile {
                        path: p,
                        kind: FileKind::Codex,
                        tool_id: "ext-codex",
                        tool_name: "Codex CLI / App",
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
            if p.extension().is_some_and(|ext| ext == "zst") {
                continue;
            }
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

    // Reconcile historic child usage as well as live turns.
    let history_cutoff = now_ms - HEATMAP_DAYS * 86_400_000;
    for (root, _is_cli, _key) in discovery::cindy_antigravity_roots(home) {
        collect_antigravity_brain(
            &root,
            FileKind::CindyAntigravity,
            "cindy-agy",
            "Antigravity",
            "cindy",
            Some(history_cutoff),
            &mut out,
        );
    }
    for codex_root in cindy_dirs {
        let mut paths = Vec::new();
        collect_jsonl_recursive(&codex_root, 5, Some(history_cutoff), &mut paths);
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

    for (dir, cindy) in [
        (".pi/agent/sessions", false),
        (
            "Library/Application Support/CindyGlobal/pi-agent-home/sessions",
            true,
        ),
        (
            "Library/Application Support/CindyGlobal/pi-agent-home/runtime",
            true,
        ),
    ] {
        let Some(root) = discovery::directory(home, dir) else {
            continue;
        };
        let mut paths = Vec::new();
        collect_jsonl_recursive(&root, 6, cindy.then_some(history_cutoff), &mut paths);
        for path in paths
            .into_iter()
            .filter(|p| p.extension().is_some_and(|ext| ext == "jsonl"))
        {
            out.push(DiscoveredFile {
                path,
                kind: if cindy {
                    FileKind::CindyPi
                } else {
                    FileKind::Pi
                },
                tool_id: if cindy { "cindy-pi" } else { "ext-pi" },
                tool_name: "Pi",
                family: "pi",
                origin: if cindy { "cindy" } else { "external" },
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

// Only accept a spawn result. Other transcript lines can quote unrelated session IDs.
fn spawned_conversation(line: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(line).ok()?;
    let id = match v["type"].as_str()? {
        "TOOL_RESULT" if v["tool"] == "invoke_subagent" => v["conversationId"].as_str()?,
        "GENERIC" => {
            let (_, result) = v["content"]
                .as_str()?
                .split_once("Created the following subagent:")?;
            let (_, field) = result.split_once("\"conversationId\"")?;
            field
                .trim_start()
                .strip_prefix(':')?
                .trim_start()
                .strip_prefix('"')?
                .split_once('"')?
                .0
        }
        _ => return None,
    };
    static UUID: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$").unwrap()
    });
    UUID.is_match(id).then(|| id.to_owned())
}

fn parse_antigravity_transcript(
    path: &Path,
    conv_id: Option<&str>,
    mtime_ms: i64,
    len: u64,
    now_ms: i64,
    threshold: i64,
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
                if check_markers
                    && line_idx < 20
                    && !is_cindy_originator
                    && has_cindy_transcript_marker(line)
                {
                    is_cindy_originator = true;
                }
                if bytes_contains(line, b"conversationId")
                    && let Some(child) = spawned_conversation(line)
                    && Some(child.as_str()) != conv_id
                {
                    spawned_set.insert(child);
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
                let mut detail = Detail::tokens(
                    &v,
                    [
                        "input_tokens",
                        "output_tokens",
                        "cache_read_tokens",
                        "cache_creation_tokens",
                    ],
                );
                detail.has_write |= v["cache_write_tokens"].as_u64().is_some();
                detail.step = v["step_index"].as_i64();
                detail.status = match v["status"].as_str() {
                    Some("ERROR") => Some("failed"),
                    Some("CANCELED" | "CANCELLED") => Some("cancelled"),
                    Some("DONE") => Some("done"),
                    _ => None,
                };
                if input == 0
                    && output == 0
                    && cache_read == 0
                    && cache_write == 0
                    && !matches!(detail.status, Some("failed" | "cancelled"))
                {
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
                    ..Default::default()
                }
                .mark_request(threshold);
                if t.total() > 0 {
                    by_day_model
                        .entry((day, model.clone()))
                        .or_default()
                        .add(&t);
                }
                if ts_ms >= live_cutoff {
                    recent_turns.push(RecentTurn {
                        detail,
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
        codex_account: None,
        spawned_conv_ids,
        codex_subagent: false,
        day_buckets,
        pi_ultra_days: None,
        recent_turns: Some(recent_turns),
    }
}

fn rollout_reader(path: &Path) -> std::io::Result<Box<dyn std::io::Read>> {
    let f = File::open(path)?;
    if path.extension().is_some_and(|e| e == "zst") {
        let mut reader = zstd::Decoder::new(f)?;
        reader.window_log_max(27)?;
        return Ok(Box::new(reader));
    }
    Ok(Box::new(f))
}

fn parse_codex_rollout(
    path: &Path,
    mtime_ms: i64,
    len: u64,
    now_ms: i64,
    threshold: i64,
) -> CachedFileSummary {
    let live_cutoff = now_ms - LIVE_LOOKBACK_MS;
    let mut by_day_model: HashMap<(i64, String), TokenTotals> = HashMap::new();
    let mut recent_turns: Vec<RecentTurn> = Vec::new();
    let mut thread_id: Option<String> = None;
    let mut is_cindy_originator = false;
    let mut codex_account: Option<String> = None;
    let mut codex_subagent = false;
    let mut current_model = "Codex".to_string();
    let mut prev_total = (0i64, 0i64, 0i64, 0i64); // (raw_in, cached_in, cache_write, out)

    let mut turn_start = 0;
    let mut active_turn: Option<String> = None;
    if let Ok(mut f) = rollout_reader(path) {
        for_each_line(&mut f, MAX_LINE_BYTES, |raw| {
            let line = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
            let has_meta = line.windows(12).any(|w| w == b"session_meta");
            let has_ctx = line.windows(12).any(|w| w == b"turn_context");
            let has_tok = [
                b"token_count".as_slice(),
                b"task_started",
                b"task_complete",
                b"turn_aborted",
            ]
            .iter()
            .any(|key| bytes_contains(line, key));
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
                        codex_subagent = !payload["source"]["subagent"].is_null();
                        if let Some(orig) = payload.get("originator").and_then(Value::as_str)
                            && orig.to_ascii_lowercase().starts_with("cindy")
                        {
                            is_cindy_originator = true;
                        }
                        if let Some(acct) = payload
                            .get("creator_account_id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                        {
                            codex_account = Some(crate::quotas::codex_account_key(acct));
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
                    match payload["type"].as_str() {
                        Some("task_started") => {
                            turn_start = recent_turns.len();
                            active_turn = payload["turn_id"].as_str().map(str::to_owned);
                            return;
                        }
                        Some(event @ ("task_complete" | "turn_aborted")) => {
                            if active_turn.is_some()
                                && active_turn.as_deref() == payload["turn_id"].as_str()
                            {
                                for turn in &mut recent_turns[turn_start..] {
                                    turn.detail.turn_status = Some(if event == "turn_aborted" {
                                        "cancelled"
                                    } else if !payload["error"].is_null() {
                                        "failed"
                                    } else {
                                        "done"
                                    });
                                    turn.detail.turn_duration =
                                        payload["duration_ms"].as_i64().filter(|v| *v >= 0);
                                    turn.detail.turn_first = payload["time_to_first_token_ms"]
                                        .as_i64()
                                        .filter(|v| *v >= 0);
                                }
                                active_turn = None;
                            }
                            return;
                        }
                        Some("token_count") => {}
                        _ => return,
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

                    // A fork may start with the parent's cumulative token count.
                    // Charge only its first request, then use cumulative deltas as usual.
                    let last = &payload["info"]["last_token_usage"];
                    if codex_subagent
                        && prev_total == (0, 0, 0, 0)
                        && last["input_tokens"].is_i64()
                        && last["output_tokens"].is_i64()
                    {
                        let prior = |total: i64, key: &str| {
                            total
                                .saturating_sub(last[key].as_i64().unwrap_or(0).max(0))
                                .max(0)
                        };
                        prev_total = (
                            prior(raw_in, "input_tokens"),
                            prior(cached_in, "cached_input_tokens"),
                            prior(cache_write, "cache_write_input_tokens"),
                            prior(out, "output_tokens"),
                        );
                    }
                    let d_raw_in = raw_in.saturating_sub(prev_total.0).max(0);
                    let d_cached = cached_in.saturating_sub(prev_total.1).max(0);
                    let d_cw = cache_write.saturating_sub(prev_total.2).max(0);
                    let d_out = out.saturating_sub(prev_total.3).max(0);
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
                    let uncached_in = d_raw_in.saturating_sub(d_cached).max(0);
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
                        ..Default::default()
                    }
                    .mark_request(threshold);
                    by_day_model
                        .entry((day, current_model.clone()))
                        .or_default()
                        .add(&t);
                    if ts_ms >= live_cutoff {
                        recent_turns.push(RecentTurn {
                            detail: Detail::tokens(
                                total,
                                [
                                    "input_tokens",
                                    "output_tokens",
                                    "cached_input_tokens",
                                    "cache_write_input_tokens",
                                ],
                            ),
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
        session_id: (!file_name.is_empty())
            .then(|| format!("codex:{}", file_name.trim_end_matches(".zst"))),
        is_cindy_originator,
        codex_account,
        spawned_conv_ids: Vec::new(),
        codex_subagent,
        day_buckets,
        pi_ultra_days: None,
        recent_turns: Some(recent_turns),
    }
}

fn parse_claude_project_jsonl(
    path: &Path,
    mtime_ms: i64,
    len: u64,
    now_ms: i64,
    threshold: i64,
) -> CachedFileSummary {
    let live_cutoff = now_ms - LIVE_LOOKBACK_MS;
    // Deduplicate streaming partial chunks by message/request id before summing.
    let mut by_msg_id = BTreeMap::<String, RecentTurn>::new();
    let mut anon_turns = Vec::new();
    let mut starts = HashMap::new();

    if let Ok(mut f) = File::open(path) {
        for_each_line(&mut f, MAX_LINE_BYTES, |raw| {
            let line = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
            if !bytes_contains(line, br#""usage""#) && !bytes_contains(line, b"api-request") {
                return;
            }
            let Ok(v) = serde_json::from_slice::<Value>(line) else {
                return;
            };
            if v["type"] == "api-request" {
                if let (Some(key), Some(time)) = (
                    v["id"].as_str(),
                    v["timestamp"].as_str().and_then(parse_iso_ms),
                ) {
                    starts.insert(key.to_owned(), time);
                }
                return;
            }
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
            let model =
                normalize_model_name(msg.get("model").and_then(Value::as_str).unwrap_or("Claude"));
            let mut t = TokenTotals {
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
                tiers: Default::default(),
            };
            t.tiers.hour_writes = usage["cache_creation"]["ephemeral_1h_input_tokens"]
                .as_i64()
                .unwrap_or(0)
                .clamp(0, cache_write);
            let msg_key = msg
                .get("id")
                .and_then(Value::as_str)
                .or_else(|| v.get("requestId").and_then(Value::as_str))
                .map(str::to_string);
            let mut detail = Detail::tokens(
                usage,
                [
                    "input_tokens",
                    "output_tokens",
                    "cache_read_input_tokens",
                    "cache_creation_input_tokens",
                ],
            );
            if let Some(start) = v["requestRef"].as_str().and_then(|k| starts.get(k))
                && let Some(end) = v["timestamp"].as_str().and_then(parse_iso_ms)
                && end >= *start
            {
                detail.duration = Some(end - *start);
                detail.estimated = true;
            }
            detail.status = match msg["stop_reason"].as_str() {
                Some("end_turn" | "tool_use" | "max_tokens" | "stop_sequence") => Some("done"),
                Some("error") => Some("failed"),
                _ => None,
            };
            let turn = RecentTurn {
                ts_ms,
                day,
                hour,
                model,
                totals: t,
                detail,
            };
            if let Some(key) = msg_key {
                by_msg_id
                    .entry(key)
                    .and_modify(|prev| {
                        if turn.ts_ms >= prev.ts_ms {
                            prev.ts_ms = turn.ts_ms;
                            prev.day = turn.day;
                            prev.hour = turn.hour;
                            prev.detail = turn.detail.clone();
                        }
                        prev.totals.max_with(&turn.totals);
                    })
                    .or_insert(turn);
            } else {
                anon_turns.push(turn)
            }
        });
    }
    let mut by_day_model = HashMap::<(i64, String), TokenTotals>::new();
    let mut recent_turns = Vec::new();
    for mut turn in by_msg_id.into_values().chain(anon_turns) {
        turn.totals = turn.totals.mark_request(threshold);
        by_day_model
            .entry((turn.day, turn.model.clone()))
            .or_default()
            .add(&turn.totals);
        if turn.ts_ms >= live_cutoff {
            recent_turns.push(turn);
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
        codex_account: None,
        spawned_conv_ids: Vec::new(),
        codex_subagent: false,
        day_buckets,
        pi_ultra_days: None,
        recent_turns: Some(recent_turns),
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
                row.get("model")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown"),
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
                tiers: Default::default(),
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

fn build_snapshot(
    st: &mut UsageCacheState,
    now_ms: i64,
    book: &price_book::PriceBook,
    quotas: &[crate::quotas::QuotaProvider],
    codex_home: Option<&Path>,
    codex_account: Option<&str>,
) -> Value {
    let mut cycles = cycles::Cycles::new(quotas, now_ms, codex_home.is_some());
    let threshold = book.long_context_above;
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
    let mut src_pi = SourceCounter {
        id: "external-pi",
        name: "独立 Pi",
        origin: "external",
        note: "~/.pi/agent/sessions",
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

    // 2. Refresh file summaries for all discovered files (including historical Cindy sessions)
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
    // Directory enumeration can change across scans; break timestamp ties by path.
    file_meta_pairs.sort_by_key(|(mtime, _, idx)| {
        (std::cmp::Reverse(*mtime), &st.discovered_files[*idx].path)
    });

    for (mtime_ms, len, idx) in file_meta_pairs {
        let df = &st.discovered_files[idx];
        active_paths.insert(df.path.clone());

        let needs_recent = mtime_ms >= live_cutoff;
        let cache_hit = st.file_summaries.get(&df.path).is_some_and(|cached| {
            cached.mtime_ms == mtime_ms
                && cached.len == len
                && (df.family != "pi" || cached.pi_ultra_days.is_some())
                && (!needs_recent || cached.recent_turns.is_some())
        });

        if !cache_hit {
            #[cfg(test)]
            {
                st.parsed_files += 1;
            }
            let mut summary = match df.kind {
                FileKind::AntigravityIde
                | FileKind::AntigravityCli
                | FileKind::CindyAntigravity => parse_antigravity_transcript(
                    &df.path,
                    df.conv_id.as_deref(),
                    mtime_ms,
                    len,
                    now_ms,
                    threshold,
                ),
                FileKind::Codex | FileKind::CindyCodex => {
                    parse_codex_rollout(&df.path, mtime_ms, len, now_ms, threshold)
                }
                FileKind::CindyPi | FileKind::Pi => details::pi_file(
                    &df.path,
                    mtime_ms,
                    len,
                    now_ms,
                    df.kind == FileKind::CindyPi,
                    threshold,
                ),
                FileKind::ClaudeCode => {
                    parse_claude_project_jsonl(&df.path, mtime_ms, len, now_ms, threshold)
                }
            };
            if df.family == "antigravity"
                && let Some(old) = st
                    .file_summaries
                    .get(&df.path)
                    .and_then(|s| s.recent_turns.as_deref())
                && let Some(turns) = summary.recent_turns.as_deref_mut()
            {
                details::reuse_timings(old, turns);
            }
            if mtime_ms < now_ms - IMMUTABLE_AGE_MS {
                st.disk_dirty = true;
            }
            st.file_summaries.insert(df.path.clone(), summary);
        }

        if let Some(summary) = st.file_summaries.get_mut(&df.path) {
            // SQLite can commit after the transcript stops changing.
            if df.family == "antigravity"
                && let Some(turns) = summary.recent_turns.as_deref_mut()
            {
                details::enrich_steps(&df.path, turns, now_ms);
            }
            if matches!(
                df.kind,
                FileKind::AntigravityCli | FileKind::CindyAntigravity
            ) && (df.kind == FileKind::CindyAntigravity || summary.is_cindy_originator)
                && let Some(ref cid) = df.conv_id
            {
                cindy_agy_direct.insert(cid.clone());
            }
            raw_entries.push((df, summary.clone(), mtime_ms));
        }
    }

    // Prune deleted files from RAM cache
    st.file_summaries.retain(|p, _| active_paths.contains(p));

    // A spawned child can inherit the parent's Cindy prompt markers.
    let mut cindy_agy_subagents: HashSet<String> = HashSet::new();
    let mut changed = true;
    while changed {
        changed = false;
        for (df, summary, _) in &raw_entries {
            if !matches!(
                df.kind,
                FileKind::AntigravityIde | FileKind::AntigravityCli | FileKind::CindyAntigravity
            ) {
                continue;
            }
            let Some(ref cid) = df.conv_id else {
                continue;
            };
            if cindy_agy_direct.contains(cid) || cindy_agy_subagents.contains(cid) {
                for child in &summary.spawned_conv_ids {
                    if cindy_agy_subagents.insert(child.clone()) {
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
    // A mirrored session may occur in both a standalone and a Cindy root.
    // Keep the freshest copy while retaining ownership from either copy.
    let cindy_ids: HashSet<String> = raw_entries
        .iter()
        .filter(|(df, log, _)| {
            matches!(df.kind, FileKind::CindyCodex | FileKind::CindyPi)
                || (df.kind == FileKind::Codex && log.is_cindy_originator)
        })
        .filter_map(|(_, log, _)| log.dedup_key.clone())
        .collect();
    let mut seen = HashSet::new();
    let mut account_threads = HashSet::new();
    let account_dirs =
        codex_home.map(|home| [home.join("sessions"), home.join("archived_sessions")]);

    for (df, summary, mtime_ms) in raw_entries {
        let mirrored = summary
            .dedup_key
            .as_ref()
            .is_some_and(|key| cindy_ids.contains(key));
        let claude_child = df.kind == FileKind::ClaudeCode
            && df
                .path
                .parent()
                .filter(|dir| dir.ends_with("subagents"))
                .and_then(|dir| dir.parent()?.file_name()?.to_str())
                .is_some_and(|parent| st.cindy_claude.contains(&format!("claude:{parent}")));
        let (is_cindy, is_cindy_subagent, eff_tool_id, eff_tool_name, eff_origin) = match df.kind {
            // Cindy's Codex runner writes rollouts into ~/.codex/sessions with originator="cindy"
            // while also recording them in Cindy's ledger.
            FileKind::Codex if summary.is_cindy_originator || mirrored => (
                true,
                summary.codex_subagent,
                "cindy-codex",
                "Codex",
                "cindy",
            ),
            // Cindy's Antigravity ACP plugin can also write into ~/.gemini/antigravity-cli/brain
            // alongside Cindy's ledger. Reclassify both direct sessions and their subagents.
            FileKind::AntigravityCli | FileKind::CindyAntigravity | FileKind::AntigravityIde => {
                let child = df
                    .conv_id
                    .as_ref()
                    .is_some_and(|id| cindy_agy_subagents.contains(id));
                let owned = child
                    || df.kind == FileKind::CindyAntigravity
                    || df
                        .conv_id
                        .as_ref()
                        .is_some_and(|id| cindy_agy_direct.contains(id));
                if owned {
                    (true, child, "cindy-agy", "Antigravity", "cindy")
                } else {
                    (false, false, df.tool_id, df.tool_name, df.origin)
                }
            }
            FileKind::Pi if mirrored => (true, false, "cindy-pi", "Pi", "cindy"),
            FileKind::CindyPi => (true, false, "cindy-pi", "Pi", "cindy"),
            FileKind::ClaudeCode
                if claude_child
                    || summary
                        .session_id
                        .as_ref()
                        .is_some_and(|id| st.cindy_claude.contains(id)) =>
            {
                (true, claude_child, "cindy-claude", "Claude Code", "cindy")
            }
            FileKind::CindyCodex => (
                true,
                summary.codex_subagent,
                df.tool_id,
                df.tool_name,
                df.origin,
            ),
            FileKind::Pi | FileKind::Codex | FileKind::ClaudeCode => {
                (false, false, df.tool_id, df.tool_name, df.origin)
            }
        };

        // Account-local dedup must precede global mirror dedup. The seven-day
        // request history covers both windows. Daily ledgers have no account ID.
        // When the winning rollout carries a `creator_account_id`, match rollouts
        // of that same account across both Cindy and external Codex directories
        // while still isolating different accounts.
        let in_selected_account = df.family == "codex"
            && match (codex_account, summary.codex_account.as_deref()) {
                (Some(target), Some(acct)) => acct == target,
                _ => account_dirs
                    .as_ref()
                    .is_some_and(|dirs| dirs.iter().any(|dir| df.path.starts_with(dir))),
            };
        if in_selected_account
            && summary
                .dedup_key
                .as_ref()
                .is_none_or(|id| account_threads.insert(id.clone()))
        {
            for turn in summary.recent_turns.as_deref().unwrap_or_default() {
                cycles.add_turn("codex", turn, is_cindy_subagent, book);
            }
        }

        if let Some(ref dk) = summary.dedup_key
            && !seen.insert(dk.clone())
        {
            continue;
        }

        let counter = match df.kind {
            FileKind::AntigravityIde if !is_cindy => Some(&mut src_agy),
            FileKind::AntigravityCli if !is_cindy => Some(&mut src_agy),
            FileKind::Codex if !is_cindy => Some(&mut src_codex),
            FileKind::ClaudeCode if !is_cindy => Some(&mut src_claude),
            FileKind::Pi if !is_cindy => Some(&mut src_pi),
            _ => None,
        };
        if let Some(c) = counter {
            c.sessions_count += 1;
            c.records_count += summary.day_buckets.len();
            c.last_synced_ms = Some(c.last_synced_ms.map_or(mtime_ms, |prev| prev.max(mtime_ms)));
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
    type AggKey = (
        i64,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        String,
    );
    // Snapshot equality includes array order. Emit buckets in key order even
    // when input files or ledger rows arrive in a different order.
    let mut daily_agg: BTreeMap<AggKey, TokenTotals> = BTreeMap::new();
    #[derive(Default)]
    struct Observed {
        direct: TokenTotals,
        children: TokenTotals,
        recovered: i64,
        ledger_turns: Option<i64>,
    }
    let mut observed: HashMap<AggKey, Observed> = HashMap::new();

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
    let mut five_cindy_price = pricing::Estimate::default();
    let mut five_external_price = pricing::Estimate::default();
    let mut five_hour_cindy = 0i64;
    let mut five_hour_external = 0i64;
    let mut hour1_all = TokenTotals::default();
    let mut hour1_cindy = TokenTotals::default();
    let mut hour1_ext = TokenTotals::default();
    let mut active_tool_ids: HashSet<String> = HashSet::new();
    let mut active_models: HashSet<String> = HashSet::new();
    let mut model_burn5: BTreeMap<String, i64> = BTreeMap::new();
    let mut tool_burn5: BTreeMap<String, i64> = BTreeMap::new();
    let mut session_burn5: BTreeMap<String, i64> = BTreeMap::new();

    // Count deduplicated local Pi activity over the Mac calendar month.
    // This is independent of both AG windows and the 30-day dashboard range.
    let month_start = today + 1 - i64::from(crate::time_util::civil_from_days(today).2);
    let mut pi_ultra_month = 0i64;
    let mut requests = Vec::new();
    // Today 24h hourly buckets: (hour, tool_id, family, origin) -> TokenTotals
    let mut hourly_today: BTreeMap<(u8, &'static str, &'static str, &'static str), TokenTotals> =
        BTreeMap::new();

    for (df, summary, is_cindy, is_cindy_subagent, eff_tool_id, eff_tool_name, eff_origin) in
        &parsed_entries
    {
        let is_cindy = *is_cindy;
        let is_cindy_subagent = *is_cindy_subagent;
        let eff_tool_id = *eff_tool_id;
        let eff_tool_name = *eff_tool_name;
        let eff_origin = *eff_origin;

        if let Some(days) = &summary.pi_ultra_days {
            for (_, tokens) in days.range(month_start..=today) {
                pi_ultra_month = pi_ultra_month.saturating_add(*tokens);
            }
        }

        for b in &summary.day_buckets {
            if b.day < heatmap_start || b.day > today {
                continue;
            }
            let key = (
                b.day,
                eff_tool_id,
                eff_tool_name,
                df.family,
                eff_origin,
                b.model.clone(),
            );
            if !is_cindy {
                daily_agg.entry(key).or_default().add(&b.totals);
            } else if is_cindy_subagent {
                observed.entry(key).or_default().children.add(&b.totals);
            } else {
                observed.entry(key).or_default().direct.add(&b.totals);
            }
        }

        // Process recent turns (both Cindy and external) for hourly today & 60m live telemetry
        for turn in summary.recent_turns.as_deref().unwrap_or_default() {
            if turn.day == today
                && let Some(id) = summary.session_id.as_deref()
            {
                requests.push((turn, id, eff_origin, eff_tool_name, is_cindy_subagent));
            }
            let tok = turn.totals.total();
            if tok <= 0 {
                continue;
            }
            if df.family != "codex" {
                cycles.add_turn(df.family, turn, is_cindy_subagent, book);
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
            if (now_ms - 5 * HOUR_WINDOW_MS..=now_ms).contains(&turn.ts_ms) {
                let price = if is_cindy {
                    &mut five_cindy_price
                } else {
                    &mut five_external_price
                };
                price.add(&turn.totals.estimate(&turn.model, book));
                let count = if is_cindy {
                    &mut five_hour_cindy
                } else {
                    &mut five_hour_external
                };
                *count = count.saturating_add(tok);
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

    // The ledger has no session IDs. Compare whole day/tool/model totals instead
    // of adding children blindly or mixing maxima of different token categories.
    for (key, logs) in &mut observed {
        // The ledger has no per-request lengths. Retain known tiers from
        // matching logs even when the ledger wins, without adding tokens.
        if let Some(entry) = daily_agg.get_mut(key) {
            logs.ledger_turns = (entry.turns > 0).then_some(entry.turns);
            entry.tiers = logs.direct.tiers.clone();
            entry.tiers.add(&logs.children.tiers);
        }
        let entry = daily_agg.entry(key.clone()).or_default();
        let mut combined = logs.direct.clone();
        combined.add(&logs.children);
        if combined.total() > entry.total() {
            logs.recovered = (combined.total() - entry.total()).min(logs.children.total());
            combined.cost_usd = entry.cost_usd.max(combined.cost_usd);
            *entry = combined;
        }
    }

    // 4. Build heatmap totals (217 days) and streaks
    let mut hm_all: BTreeMap<i64, i64> = BTreeMap::new();
    let mut hm_cindy: BTreeMap<i64, i64> = BTreeMap::new();
    let mut hm_ext: BTreeMap<i64, i64> = BTreeMap::new();
    let mut daily_rows_30: BTreeMap<i64, Vec<Value>> = BTreeMap::new();

    for (key, totals) in daily_agg {
        let logs = observed.get(&key);
        let (day, tool_id, tool_name, family, origin, model) = key;
        let tot = totals.total();
        if tot <= 0 {
            continue;
        }
        cycles.add_day(
            day,
            family,
            &model,
            &totals,
            logs.map_or(0, |l| l.children.total()),
            book,
        );
        *hm_all.entry(day).or_default() += tot;
        if origin == "cindy" {
            *hm_cindy.entry(day).or_default() += tot;
        } else {
            *hm_ext.entry(day).or_default() += tot;
        }
        if day >= daily_start && day <= today {
            // Log counts and ledger turns measure different things. Keep
            // both regardless of which source supplied the larger token sum.
            let (requests, ledger_turns) = if let Some(obs) = logs {
                (
                    Some(obs.direct.turns.saturating_add(obs.children.turns)),
                    obs.ledger_turns,
                )
            } else if origin == "external" {
                (Some(totals.turns), None)
            } else {
                (None, (totals.turns > 0).then_some(totals.turns))
            };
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
                "turns": ledger_turns,
                "requestCount": requests,
                "costUsd": round2(totals.cost_usd),
                "estimateUsd": totals.estimate(&model, book),
                "subagentTokens": logs.map_or(0, |l| l.children.total()),
                "subagentRecoveredTokens": logs.map_or(0, |l| l.recovered),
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
        .chain((src_pi.sessions_count > 0).then_some(src_pi))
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

    let mut five_all_price = pricing::Estimate::default();
    five_all_price.add(&five_cindy_price);
    five_all_price.add(&five_external_price);
    let mut payload = json!({
        "updatedAt": 0,
        "priceDate": book.as_of,
        "quotaCycles": cycles.rows(),
        "piUltraMonth": (pi_ultra_month > 0).then(|| json!({
            "from": format_ymd_days(month_start), "tokens": pi_ultra_month,
        })),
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
            "lastFiveHourEstimateUsd": {
                "all": five_all_price, "cindy": five_cindy_price, "external": five_external_price,
            },
            "lastFiveHourTokens": {
                "all": five_hour_cindy.saturating_add(five_hour_external),
                "cindy": five_hour_cindy,
                "external": five_hour_external,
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
        "requestsToday": details::request_rows(requests,book),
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
    fn unpriced_codex_reviews_are_excluded_from_coverage_but_not_usage() {
        let home = TempHome::new("review-price");
        let root = home.0.join("Library/Application Support/CindyGlobal");
        write_file(
            &root.join("codex-home/sessions/review.jsonl"),
            r#"{"type":"session_meta","payload":{"id":"review","source":{"subagent":{"review":{}}}}}
{"type":"turn_context","payload":{"model":"codex-auto-review"}}
{"type":"event_msg","timestamp":"2026-12-13T12:29:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100000,"output_tokens":0}}}}
"#,
        );
        let mon = UsageMonitor::with_home(home.0.clone(), Some(home.0.join("cache.json")));
        let now = parse_iso_ms(NOW).unwrap();
        let providers = [serde_json::from_value(json!({
            "id":"codex","name":"Codex","plan":"","source":"local",
            "limits":[{"label":"Weekly","windowSec":604800,"resetsAt":now+86400000,"percent":50.,"severity":"normal"}]
        })).unwrap()];
        let snap = mon.response_with_quotas(now, &providers, Some(&root.join("codex-home")));
        let row = &snap["daily"].as_array().unwrap().last().unwrap()["entries"][0];
        assert_eq!(row["subagentTokens"], 100000);
        assert_eq!(row["estimateUsd"]["excludedTokens"], 100000);
        assert_eq!(snap["requestsToday"][0]["priceExcluded"], true);
        assert!(snap["requestsToday"][0]["estimateUsd"].is_null());
        let cycle = &snap["quotaCycles"][0];
        assert_eq!(cycle["usedTokens"], 100000);
        assert_eq!(cycle["estimateUsd"]["pricedTokens"], 0);
        assert_eq!(cycle["estimateUsd"]["excludedTokens"], 100000);
        assert!(cycle["remainingUsd"].is_null());
        let mut book = mon.price_settings();
        book["book"]["models"][0]["name"] = json!("Codex Auto Review");
        mon.save_prices(&book).unwrap();
        let priced = mon.response_with_quotas(now, &providers, Some(&root.join("codex-home")));
        assert_eq!(priced["quotaCycles"][0]["estimateUsd"]["excludedTokens"], 0);
        assert_eq!(priced["requestsToday"][0]["estimateUsd"], 0.8);
        assert!(priced["requestsToday"][0]["priceExcluded"].is_null());
    }

    #[test]
    fn price_changes_revalue_requests_and_reject_bad_or_stale_edits() {
        let home = TempHome::new("prices");
        let cache = home.0.join("cache.json");
        let file = home.0.join("ai-prices.json");
        let open = || UsageMonitor::with_home(home.0.clone(), Some(cache.clone()));
        let monitor = open();
        let now = parse_iso_ms(NOW).unwrap();
        write_file(
            &home.0.join(".codex/sessions/demo.jsonl"),
            r#"{"type":"session_meta","payload":{"id":"demo"}}
{"type":"turn_context","payload":{"model":"gpt-6.3-astra"}}
{"type":"event_msg","timestamp":"2026-12-13T12:29:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100000,"output_tokens":0}}}}
"#,
        );
        let initial = monitor.price_settings();
        let snapshot = || monitor.api_response_at(now);
        assert_eq!(snapshot()["requestsToday"][0]["estimateUsd"], 0.8);
        let mut change = initial.clone();
        change["book"]["models"][0]["standard"]["input"] = json!(5);
        let updated = monitor.save_prices(&change).unwrap();
        assert_eq!(updated["backup"], initial["book"]);
        assert_eq!(
            snapshot()["live"]["lastFiveHourEstimateUsd"]["all"]["input"],
            0.5
        );
        assert_eq!(snapshot()["requestsToday"][0]["estimateUsd"], 0.5);
        assert_eq!(open().price_settings()["book"], updated["book"]);
        assert!(monitor.save_prices(&initial).is_err());
        let mut invalid = updated.clone();
        invalid["book"]["models"][0]["standard"]["input"] = json!(-1);
        assert!(monitor.save_prices(&invalid).is_err());
        assert_eq!(monitor.price_settings()["book"], updated["book"]);
        let mut next = updated.clone();
        next["book"]["longContextAbove"] = json!(90000);
        monitor.save_prices(&next).unwrap();
        assert_eq!(snapshot()["requestsToday"][0]["estimateUsd"], 1.6);
        write_file(&file, "not json");
        assert!(monitor.price_settings()["warning"].is_string());
        assert_eq!(open().price_settings()["book"], updated["book"]);
    }

    #[test]
    fn normalizes_model_names_consistently() {
        assert_eq!(normalize_model_name("gemini-4-neon-xhigh"), "Gemini 4 Neon");
        assert_eq!(normalize_model_name("gemini-4-neon-high"), "Gemini 4 Neon");
        assert_eq!(normalize_model_name("gemini-4-neon"), "Gemini 4 Neon");
        assert_eq!(normalize_model_name("gpt-6.2-sol"), "GPT-6.2 Sol");
        assert_eq!(
            normalize_model_name("claude-opus-5-5-medium"),
            "Claude Opus 5.5"
        );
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
        assert_eq!(
            snap["live"]["sparkline60m"]["all"]
                .as_array()
                .unwrap()
                .len(),
            30
        );

        // Sources report synced for all 4
        let sources = snap["sources"].as_array().unwrap();
        assert_eq!(sources.len(), 4);
        assert!(sources.iter().all(|s| s["status"] == "synced"));
    }

    fn rebuild(mon: &UsageMonitor, now: i64) -> Value {
        // Exercise snapshot generation, not the two-second HTTP response cache.
        mon.state.lock().unwrap().last_refresh = None;
        mon.api_response_at(now)
    }

    fn rollout(id: &str, model: &str, at: &str, tokens: i64) -> String {
        let meta = json!({"type":"session_meta","payload":{"id":id}});
        let ctx = json!({"type":"turn_context","payload":{"model":model}});
        let turn = json!({"type":"event_msg","timestamp":at,"payload":{"type":"token_count",
            "info":{"total_token_usage":{"input_tokens":tokens,"output_tokens":0}}}});
        format!("{meta}\n{ctx}\n{turn}\n")
    }

    #[test]
    fn idle_snapshot_orders_multiple_models_and_origins() {
        let home = TempHome::new("idle-order");
        let now = parse_iso_ms(NOW).unwrap();
        for dir in [
            ".codex/sessions",
            "Library/Application Support/CindyGlobal/codex-home/sessions",
        ] {
            for model in ["gpt-6.3-astra", "gpt-5.6-luna"] {
                let id = format!("{dir}-{model}");
                write_file(
                    &home.0.join(dir).join(format!("{model}.jsonl")),
                    &rollout(&id, model, NOW, 50),
                );
            }
        }
        let mon = UsageMonitor::with_home(home.0.clone(), None);
        let first = mon.api_response_at(now);
        let daily = first["daily"].as_array().unwrap().last().unwrap()["entries"]
            .as_array()
            .unwrap();
        let hourly = first["hourlyToday"][local_day_and_hour(now).1 as usize]["entries"]
            .as_array()
            .unwrap();
        assert_eq!(daily.len(), 4);
        assert_eq!(hourly.len(), 2);
        assert!(daily.windows(2).all(|w| {
            let key = |i: usize| (w[i]["toolId"].as_str(), w[i]["model"].as_str());
            key(0) < key(1)
        }));
        assert_eq!(hourly[0]["origin"], "cindy");
        assert_eq!(hourly[1]["origin"], "external");
        let bytes = serde_json::to_vec(&first).unwrap();
        for i in 1..=8 {
            mon.state.lock().unwrap().last_discovery = None;
            let next = rebuild(&mon, now + i * 3000);
            assert_eq!(next["updatedAt"], first["updatedAt"]);
            assert!(serde_json::to_vec(&next).unwrap() == bytes);
        }
    }

    #[test]
    fn historical_rollouts_parse_once_per_change_and_restore_recent_turns_on_restart() {
        use std::time::{Duration, UNIX_EPOCH};
        let now = parse_iso_ms(NOW).unwrap();
        for compressed in [false, true] {
            let home = TempHome::new("historical-cache");
            let cache = home.0.join("usage.json");
            let open = || UsageMonitor::with_home(home.0.clone(), Some(cache.clone()));
            let file = if compressed {
                "old.jsonl.zst"
            } else {
                "old.jsonl"
            };
            let path = home.0.join(".codex/archived_sessions").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let write = |at: &str, tokens, age_ms| {
                let content = rollout("archive", "gpt-6.3-astra", at, tokens);
                let bytes = if compressed {
                    zstd::encode_all(content.as_bytes(), 1).unwrap()
                } else {
                    content.into_bytes()
                };
                fs::write(&path, bytes).unwrap();
                let mtime = UNIX_EPOCH + Duration::from_millis((now - age_ms) as u64);
                File::options()
                    .write(true)
                    .open(&path)
                    .unwrap()
                    .set_modified(mtime)
                    .unwrap();
            };
            let old = "2026-12-01T12:30:00Z";
            write(old, 100, HOUR_WINDOW_MS);
            let mon = open();
            let first = mon.api_response_at(now);
            assert!(first["requestsToday"].as_array().unwrap().is_empty());
            assert!(cache.exists());
            for i in 1..=3 {
                assert_eq!(rebuild(&mon, now + i * 3000)["daily"], first["daily"]);
                assert_eq!(mon.state.lock().unwrap().parsed_files, 1);
            }
            drop(mon);
            let mon = open();
            assert_eq!(mon.api_response_at(now)["daily"], first["daily"]);
            rebuild(&mon, now);
            assert_eq!(mon.state.lock().unwrap().parsed_files, 1);
            // Same timestamp, different file size.
            write(NOW, 123456789, HOUR_WINDOW_MS);
            assert_eq!(rebuild(&mon, now)["requestsToday"][0]["input"], 123456789);
            assert_eq!(mon.state.lock().unwrap().parsed_files, 2);
            drop(mon);
            let mon = open();
            assert_eq!(
                mon.api_response_at(now)["requestsToday"][0]["input"],
                123456789
            );
            rebuild(&mon, now);
            assert_eq!(mon.state.lock().unwrap().parsed_files, 1);
            // A timestamp change alone invalidates the entry.
            write(NOW, 123456789, 2 * HOUR_WINDOW_MS);
            rebuild(&mon, now);
            assert_eq!(mon.state.lock().unwrap().parsed_files, 2);
            // Files older than the live window can use disk totals directly.
            write(old, 100, LIVE_LOOKBACK_MS + HOUR_WINDOW_MS);
            let history = rebuild(&mon, now);
            let restarted = open();
            assert_eq!(restarted.api_response_at(now)["daily"], history["daily"]);
            assert_eq!(restarted.state.lock().unwrap().parsed_files, 0);
        }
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
    fn reconciles_cindy_agy_cli_and_subagents() {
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

        // Yesterday: Cindy = 140_000 (parent once plus child),
        // External = ONLY 10_000 (genuine standalone CLI)
        assert_eq!(yest_hm["day"], yest_str);
        assert_eq!(yest_hm["cindy"], 140_000);
        assert_eq!(yest_hm["external"], 10_000);
        assert_eq!(yest_hm["all"], 150_000);
        let daily = snap["daily"].as_array().unwrap();
        let agy = daily[daily.len() - 2]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["origin"] == "cindy")
            .unwrap();
        assert_eq!(agy["subagentTokens"], 40_000);
        assert_eq!(agy["subagentRecoveredTokens"], 40_000);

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

    const NOW: &str = "2026-12-13T12:30:00Z";
    fn snapshot(home: &TempHome) -> Value {
        UsageMonitor::with_home(home.0.clone(), None).api_response_at(parse_iso_ms(NOW).unwrap())
    }

    #[test]
    fn codex_child_reconciles_partial_and_complete_ledgers_without_replaying_parent() {
        let home = TempHome::new("child-ledger");
        let root = home.0.join("Library/Application Support/CindyGlobal");
        let child = r#"{"type":"session_meta","payload":{"id":"child","originator":"cindy","source":{"subagent":{"thread_spawn":{}}}}}
{"type":"turn_context","payload":{"model":"gpt-6.3-astra"}}
{"type":"event_msg","timestamp":"2026-12-13T12:28:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1100,"cached_input_tokens":900,"output_tokens":110},"last_token_usage":{"input_tokens":100,"cached_input_tokens":80,"output_tokens":10}}}}
{"type":"event_msg","timestamp":"2026-12-13T12:29:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1140,"cached_input_tokens":930,"output_tokens":120}}}}
"#;
        write_file(&root.join("codex-home/sessions/child.jsonl"), child);
        write_file(&root.join("codex-home/archived_sessions/copy.jsonl"), child);
        write_file(
            &root.join("codex-home/sessions/parent.jsonl"),
            r#"{"type":"session_meta","payload":{"id":"parent","originator":"cindy"}}
{"type":"turn_context","payload":{"model":"gpt-6.3-astra"}}
{"type":"event_msg","timestamp":"2026-12-13T12:27:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1000,"cached_input_tokens":820,"output_tokens":100}}}}
"#,
        );
        let (today, hour, _) = local_day_and_hour(parse_iso_ms(NOW).unwrap());
        for (ledger, expected) in [(1100, 160), (1200, 60), (1260, 0), (1400, 0)] {
            write_file(&root.join("owners/one/provider-usage-by-party.json"), &json!({
                "rows":[{"kind":"codex","model":"gpt-6.3-astra","day":format_ymd_days(today),"inputTokens":ledger}]
            }).to_string());
            let snap = snapshot(&home);
            let entry = &snap["daily"].as_array().unwrap().last().unwrap()["entries"][0];
            assert_eq!(entry["subagentTokens"], 160);
            assert_eq!(entry["subagentRecoveredTokens"], expected);
            assert_eq!(
                snap["heatmap"].as_array().unwrap().last().unwrap()["cindy"],
                ledger.max(1260)
            );
            assert_eq!(
                snap["hourlyToday"][hour as usize]["entries"][0]["total"],
                1260
            );
            assert_eq!(snap["live"]["burnRatePerMin"]["cindy"], 252.0);
            assert_eq!(snap["live"]["lastFiveHourTokens"]["cindy"], 1260);
            let rows = snap["requestsToday"].as_array().unwrap();
            assert_eq!(rows.len(), 3);
            assert_eq!(rows.iter().filter(|r| r["subagent"] == true).count(), 2);
        }
    }

    #[test]
    fn configured_codex_home_drives_monitor_and_counts_once_alongside_default() {
        let home = TempHome::new("custom-codex");
        let custom = home.0.join("custom");
        let expiry = now_epoch_ms() / 1000 + 3600;
        for (dir, id, input) in [
            (&custom, "custom", 700),
            (&home.0.join(".codex"), "default", 300),
        ] {
            let meta = json!({"type":"session_meta","payload":{"id":id}});
            let turn = json!({"type":"event_msg","payload":{"type":"token_count",
                "rate_limits":{"primary":{"window_minutes":300,"used_percent":25,"resets_at":expiry}},
                "info":{"total_token_usage":{"input_tokens":input,"output_tokens":0}}}});
            write_file(
                &dir.join("sessions/rollout-test.jsonl"),
                &format!("{meta}\n{turn}\n"),
            );
        }
        let quotas = crate::quotas::QuotaMonitor::with_paths(
            custom.join("sessions"),
            home.0.join("claude.json"),
        );
        let mon = UsageMonitor::with_codex_home(home.0.clone(), None, Some(custom));
        let snap = mon.with_quota_monitor(&quotas);
        assert_eq!(snap["quotaCycles"][0]["usedTokens"], 700);
        assert_eq!(snap["quotaCycles"][0]["remainingTokens"], 2100);
        assert_eq!(snap["live"]["lastFiveHourTokens"]["all"], 1000);
    }

    #[test]
    fn codex_cycles_merge_same_account_across_external_and_cindy_and_isolate_others() {
        let home = TempHome::new("same-account-merge");
        let cindy = home.0.join("Library/Application Support/CindyGlobal/codex-home");
        let external = home.0.join(".codex");
        let now = now_epoch_ms();
        let expiry = now / 1000 + 3600;
        let iso = |ms: i64| {
            let secs = ms.div_euclid(1000);
            let day = secs.div_euclid(86_400);
            let sod = secs.rem_euclid(86_400);
            format!(
                "{}T{:02}:{:02}:{:02}Z",
                format_ymd_days(day),
                sod / 3600,
                (sod % 3600) / 60,
                sod % 60
            )
        };
        let earlier = iso(now - 120_000);
        let later = iso(now - 60_000);
        let write_rollout = |dir: &Path, name: &str, id: &str, orig: &str, acct: &str, ts: &str, input: i64, pct: f64| {
            let meta = json!({"type":"session_meta","payload":{"id":id,"originator":orig,"creator_account_id":acct}});
            let ctx = json!({"type":"turn_context","payload":{"model":"gpt-6.3-astra"}});
            let turn = json!({"type":"event_msg","timestamp":ts,"payload":{"type":"token_count",
                "rate_limits":{"primary":{"window_minutes":300,"used_percent":pct,"resets_at":expiry}},
                "info":{"total_token_usage":{"input_tokens":input,"output_tokens":0}}}});
            write_file(&dir.join(format!("sessions/rollout-{name}.jsonl")), &format!("{meta}\n{ctx}\n{turn}\n"));
        };
        write_rollout(&cindy, "c1", "c1", "cindy", "acct-secret-1", &earlier, 700_000, 40.0);
        write_rollout(&external, "c1-copy", "c1", "cindy", "acct-secret-1", &earlier, 700_000, 40.0);
        write_rollout(&external, "e1", "e1", "Codex Desktop", "acct-secret-1", &later, 300_000, 50.0);
        write_rollout(&external, "o1", "o1", "Codex Desktop", "acct-secret-2", &later, 900_000, 99.0);

        let mut quotas = crate::quotas::QuotaMonitor::with_paths(
            cindy.join("sessions"),
            home.0.join("claude.json"),
        );
        Arc::get_mut(&mut quotas).unwrap().scan_home = Some(home.0.clone());
        let mon = UsageMonitor::with_codex_home(home.0.clone(), None, Some(cindy));
        let snap = mon.with_quota_monitor(&quotas);
        let cycle = &snap["quotaCycles"][0];
        assert_eq!(cycle["usedPct"], 50.0);
        assert_eq!(cycle["usedTokens"], 1_000_000);
        assert_eq!(cycle["remainingTokens"], 1_000_000);
        assert_eq!(snap["live"]["lastFiveHourTokens"]["all"], 1_900_000);
        let rendered = snap.to_string();
        assert!(!rendered.contains("acct-secret-1"));
        assert!(!rendered.contains("acct-secret-2"));
    }

    #[test]
    fn codex_cycles_follow_selected_home_even_with_identical_limits_and_cached_usage() {
        let home = TempHome::new("account-cycles");
        let now = parse_iso_ms(NOW).unwrap();
        let a = home.0.join(".codex");
        let b = home
            .0
            .join("Library/Application Support/CindyGlobal/codex-accounts/b");
        for (dir, id, input) in [
            (a.join("sessions"), "a", 100000),
            (b.join("sessions"), "b", 200000),
            (b.join("archived_sessions"), "archive", 30000),
            (b.join("archived_sessions"), "b", 200000),
        ] {
            let meta = json!({"type":"session_meta","payload":{"id":id}});
            let ctx = json!({"type":"turn_context","payload":{"model":"gpt-6.3-astra"}});
            let turn = json!({"type":"event_msg","timestamp":NOW,"payload":{"type":"token_count",
                "info":{"total_token_usage":{"input_tokens":input,"output_tokens":0}}}});
            write_file(
                &dir.join(format!("rollout-{id}.jsonl")),
                &format!("{meta}\n{ctx}\n{turn}\n"),
            );
        }
        let mut providers: [crate::quotas::QuotaProvider; 1] = [serde_json::from_value(json!({
            "id":"codex","name":"Codex","plan":"","source":"local",
            "limits":[{"label":"5-hour","windowSec":18000,"resetsAt":now+3600000,"percent":50.,"severity":"normal"},
                      {"label":"Weekly","windowSec":604800,"resetsAt":now+86400000,"percent":50.,"severity":"normal"}]
        })).unwrap()];
        let mon = UsageMonitor::with_home(home.0.clone(), None);
        for (account, expected) in [(&a, 100000), (&b, 230000)] {
            let snap = mon.response_with_quotas(now, &providers, Some(account));
            assert_eq!(
                snap["heatmap"].as_array().unwrap().last().unwrap()["all"],
                330000
            );
            assert_eq!(snap["requestsToday"].as_array().unwrap().len(), 3);
            for cycle in snap["quotaCycles"].as_array().unwrap() {
                assert_eq!(cycle["usedTokens"], expected);
                assert_eq!(cycle["remainingTokens"], expected);
                assert_eq!(cycle["estimateUsd"]["pricedTokens"], expected);
                assert!(
                    (cycle["remainingUsd"].as_f64().unwrap() - expected as f64 * 8e-6).abs() < 1e-9
                );
            }
            assert!(!snap.to_string().contains(account.to_str().unwrap()));
        }
        providers[0].limits[0].percent = 25.;
        let changed = mon.response_with_quotas(now, &providers, Some(&b));
        assert_eq!(changed["quotaCycles"][0]["remainingTokens"], 690000);
        let unknown = mon.response_with_quotas(now, &providers, None);
        let row = &unknown["quotaCycles"][0];
        assert_eq!(row["usedPct"], 25.);
        for key in [
            "usedTokens",
            "remainingTokens",
            "estimateUsd",
            "remainingUsd",
        ] {
            assert!(row[key].is_null());
        }
    }

    #[test]
    fn history_reconciles_ledger_but_account_cycle_only_uses_attributed_requests() {
        let home = TempHome::new("rebuild");
        let root = home.0.join("Library/Application Support/CindyGlobal");
        let now = parse_iso_ms(NOW).unwrap();
        let day = local_day_and_hour(now).0;
        let log = r#"{"type":"session_meta","payload":{"id":"shared"}}
{"type":"turn_context","payload":{"model":"gpt-6.3-astra"}}
{"type":"event_msg","timestamp":"2026-12-12T12:28:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":2000,"output_tokens":100}}}}
"#;
        write_file(&root.join("codex-home/sessions/test.jsonl"), log);
        write_file(&home.0.join(".codex/sessions/copy.jsonl"), log);
        write_file(&root.join("owners/one/provider-usage-by-party.json"), &json!({
            "rows": [
                {"kind":"codex","model":"gpt-6.3-astra","day":format_ymd_days(day-1),"inputTokens":1000},
                {"kind":"codex","model":"gpt-6.3-astra","day":format_ymd_days(day),"inputTokens":3000}]
        }).to_string());
        let provider = serde_json::from_value(json!({"id":"codex","name":"Codex","plan":"","source":"local",
            "limits":[{"label":"Weekly","windowSec":604800,"resetsAt":now+86400000,"percent":50.,"severity":"normal"},
            {"label":"5-hour","windowSec":18000,"resetsAt":now+17999000,"percent":10.,"severity":"normal"}]})).unwrap();
        let mon = UsageMonitor::with_home(home.0.clone(), None);
        let snap = mon.response_with_quotas(now, &[provider], Some(&root.join("codex-home")));
        let history = snap["heatmap"].as_array().unwrap();
        assert_eq!(history[history.len() - 2]["cindy"], 2100);
        assert_eq!(history[history.len() - 2]["external"], 0);
        assert_eq!(history.last().unwrap()["cindy"], 3000);
        assert_eq!(snap["quotaCycles"][1]["usedTokens"], 2100);
        assert_eq!(snap["quotaCycles"][1]["remainingTokens"], 2100);
        assert!(snap["quotaCycles"][0]["usedTokens"].is_null());
        assert!(snap["requestsToday"].as_array().unwrap().is_empty());
    }

    #[test]
    fn claude_children_are_attributed_only_to_known_cindy_sessions() {
        let home = TempHome::new("claude-child");
        let root = home.0.join("Library/Application Support/CindyGlobal");
        fs::create_dir_all(&root).unwrap();
        let db = rusqlite::Connection::open(root.join("cindy-test.db")).unwrap();
        db.execute_batch("CREATE TABLE sessions(sdk_session_id TEXT,agent_kind TEXT); INSERT INTO sessions VALUES ('parent','cc')").unwrap();
        drop(db);
        for parent in ["parent", "standalone"] {
            write_file(
                &home.0.join(format!(
                    ".claude/projects/demo/{parent}/subagents/agent-{parent}.jsonl"
                )),
                concat!(
                    r#"{"type":"assistant","timestamp":"2026-12-13T12:29:00Z","message":{"id":"msg","usage":{"input_tokens":200,"output_tokens":25}}}"#,
                    "\n"
                ),
            );
        }
        let snap = snapshot(&home);
        let rows = snap["requestsToday"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows.iter()
                .filter(|r| r["subagent"] == true && r["origin"] == "cindy")
                .count(),
            1
        );
        let daily = snap["daily"].as_array().unwrap().last().unwrap();
        let entry = daily["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["origin"] == "cindy")
            .unwrap();
        assert_eq!(entry["subagentRecoveredTokens"], 225);
    }

    #[test]
    fn agy_accepts_spawn_receipts_but_not_unrelated_ids() {
        let child = "9d4b8fc6-a48b-4711-8888-111122223333";
        let receipt = json!({"type":"GENERIC","content":format!(
            "Created the following subagent:\n{{\"conversationId\":  \"{child}\"}}"
        )});
        assert_eq!(
            spawned_conversation(receipt.to_string().as_bytes()).as_deref(),
            Some(child)
        );
        let other = json!({"type":"USER_INPUT","conversationId":child});
        assert_eq!(spawned_conversation(other.to_string().as_bytes()), None);
    }

    #[test]
    fn pi_ultra_month_is_local_deduplicated_and_separate_from_ag_and_ledger_turns() {
        let home = TempHome::new("pi-month");
        let root = home.0.join("Library/Application Support/CindyGlobal");
        let now = parse_iso_ms(NOW).unwrap();
        let day = format_ymd_days(local_day_and_hour(now).0);
        let pi = |time: &str, provider: &str, input: i64| {
            json!({
                "type":"message","timestamp":time,"message":{"role":"assistant","provider":provider,
                "model":"gemini-4-neon","usage":{"input":input,"output":0}}
            })
        };
        let content = [
            json!({"type":"session","id":"shared"}),
            pi("2026-11-29T12:00:00Z", "google-ai-ultra", 300),
            pi("2026-12-02T12:00:00Z", "google-ai-ultra", 30),
            pi(NOW, "google-ai-ultra", 10),
            pi(NOW, "google-ai-ultra", 20),
            pi(NOW, "other", 40),
        ]
        .into_iter()
        .map(|r| format!("{r}\n"))
        .collect::<String>();
        for dir in ["sessions", "runtime"] {
            write_file(
                &root.join(format!("pi-agent-home/{dir}/copy.jsonl")),
                &content,
            );
        }
        let ledger = root.join("owners/test/provider-usage-by-party.json");
        let ag = home
            .0
            .join(".gemini/antigravity/brain/test/.system_generated/logs/transcript.jsonl");
        write_file(
            &ag,
            &format!(
                "{}\n",
                json!({"type":"PLANNER_RESPONSE","step_index":1,"created_at":NOW,
            "model":"gemini-4-neon","input_tokens":90,"status":"DONE"})
            ),
        );
        let quota = serde_json::from_value(json!({"id":"antigravity","name":"Antigravity","plan":"","source":"local",
            "limits":[{"label":"5-hour (Gemini)","windowSec":18000,"resetsAt":now+3600000,"percent":50.,"severity":"normal"}]})).unwrap();
        let mon = UsageMonitor::with_home(home.0.clone(), None);
        for recorded in [70, 55, 85] {
            write_file(&ledger, &json!({"rows":[
                {"kind":"pi","providerId":"google-ai-ultra","model":"gemini-4-neon","day":day,"turns":1,"inputTokens":recorded},
                {"kind":"pi","providerId":"other","model":"other","day":day,"turns":2,"inputTokens":5}
            ]}).to_string());
            mon.state.lock().unwrap().last_refresh = None;
            let snap = mon.response_with_quotas(now, std::slice::from_ref(&quota), None);
            assert_eq!(
                snap["piUltraMonth"],
                json!({"from":"2026-12-01","tokens":60})
            );
            assert_eq!(snap["quotaCycles"][0]["usedTokens"], 90);
            assert_eq!(snap["requestsToday"].as_array().unwrap().len(), 4);
            let entries = snap["daily"].as_array().unwrap().last().unwrap()["entries"]
                .as_array()
                .unwrap();
            let row = entries
                .iter()
                .find(|r| r["family"] == "pi" && r["model"] == "Gemini 4 Neon")
                .unwrap();
            assert_eq!(row["turns"], 1);
            assert_eq!(row["requestCount"], 3);
            assert_eq!(row["input"], recorded.max(70));
            let only_ledger = entries.iter().find(|r| r["model"] == "Other").unwrap();
            assert_eq!(only_ledger["turns"], 2);
            assert!(only_ledger["requestCount"].is_null());
            let only_log = entries
                .iter()
                .find(|r| r["family"] == "antigravity")
                .unwrap();
            assert_eq!(only_log["requestCount"], 1);
            assert!(only_log["turns"].is_null());
        }
        assert_eq!(map_cindy_tool("google-antigravity", "pi").2, "pi");
    }

    #[test]
    fn external_pi_only_exposes_today_and_keeps_failures_separate_from_token_totals() {
        let home = TempHome::new("pi");
        write_file(
            &home.0.join(".pi/agent/sessions/demo/trace.jsonl"),
            concat!(
                r#"{"type":"session","id":"local-pi"}"#,
                "
",
                r#"{"type":"message","timestamp":"2026-12-12T12:29:30Z","message":{"role":"assistant","stopReason":"stop","usage":{"input":300}}}"#,
                "
",
                r#"{"type":"message","timestamp":"2026-12-13T12:29:30Z","message":{"role":"assistant","stopReason":"toolUse","durationMs":5000,"usage":{"input":5,"output":10,"cacheRead":50,"cacheWrite":25}}}"#,
                "
",
                r#"{"type":"message","timestamp":"2026-12-13T12:29:40Z","message":{"role":"assistant","stopReason":"error","errorMessage":"private error","durationMs":250}}"#,
                "
"
            ),
        );
        let snap = snapshot(&home);
        let rows = snap["requestsToday"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["status"], "failed");
        assert!(rows[0]["cacheRead"].is_null());
        assert_eq!(rows[1]["origin"], "external");
        assert_eq!(rows[1]["cacheWrite"], 25);
        assert_eq!(
            snap["heatmap"].as_array().unwrap().last().unwrap()["external"],
            90
        );
        assert!(!snap.to_string().contains("private error"));
    }

    #[test]
    fn compressed_codex_counts_deltas_once_and_keeps_turn_timings_separate() {
        let home = TempHome::new("compressed");
        let path = home.0.join(".codex/archived_sessions/chat.jsonl.zst");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let content = concat!(
            r#"{"type":"session_meta","payload":{"id":"private-thread","originator":"Codex Desktop"}}"#,
            "\n",
            r#"{"type":"event_msg","payload":{"type":"task_started","turn_id":"one"}}"#,
            "\n",
            r#"{"type":"event_msg","timestamp":"2026-12-13T12:28:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100,"cached_input_tokens":80,"output_tokens":5}}}}"#,
            "\n",
            r#"{"type":"event_msg","timestamp":"2026-12-13T12:28:01Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":150,"cached_input_tokens":120,"output_tokens":8}}}}"#,
            "\n",
            r#"{"type":"event_msg","payload":{"type":"task_complete","turn_id":"one","duration_ms":22000,"time_to_first_token_ms":2000}}"#,
            "\n"
        );
        fs::write(path, zstd::encode_all(content.as_bytes(), 1).unwrap()).unwrap();
        let snap = snapshot(&home);
        let rows = snap["requestsToday"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["input"], 10);
        assert_eq!(rows[0]["cacheRead"], 40);
        assert_eq!(rows[0]["output"], 3);
        assert!(rows[0]["cacheWrite"].is_null());
        for row in rows {
            assert_eq!(row["origin"], "external");
            assert_eq!(row["turnDurationMs"], 22000);
            assert_eq!(row["turnFirstMs"], 2000);
            assert!(row["durationMs"].is_null());
            assert!(row["status"].is_null());
        }
        assert!(!snap.to_string().contains("private-thread"));
    }

    fn timing_blob(duration: i64) -> Vec<u8> {
        let mut blob = vec![];
        for (tag, offset) in [(10, 0), (50, 1), (58, duration)] {
            let mut seconds = parse_iso_ms(NOW).unwrap() / 1000 + offset;
            blob.extend([tag, 6, 8]);
            while seconds > 127 {
                blob.push((seconds as u8 & 127) | 128);
                seconds >>= 7;
            }
            blob.push(seconds as u8);
        }
        blob
    }

    fn timing_fixture(home: &TempHome) -> (PathBuf, rusqlite::Connection) {
        let dir = home.0.join(".gemini/antigravity-cli");
        let path = dir.join("brain/test/.system_generated/logs/transcript.jsonl");
        write_file(
            &path,
            &format!(
                "{}\n",
                json!({"type":"PLANNER_RESPONSE","step_index":1,
            "created_at":NOW,"input_tokens":8,"output_tokens":5,"status":"DONE"})
            ),
        );
        fs::create_dir_all(dir.join("conversations")).unwrap();
        let db = rusqlite::Connection::open(dir.join("conversations/test.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE steps(idx INTEGER PRIMARY KEY, step_type INTEGER, metadata BLOB);",
        )
        .unwrap();
        (path, db)
    }

    #[test]
    fn delayed_antigravity_timing_recovers_after_busy_without_reparsing() {
        let home = TempHome::new("late-timing");
        let (path, db) = timing_fixture(&home);
        let mon = UsageMonitor::with_home(home.0.clone(), None);
        let now = parse_iso_ms(NOW).unwrap();
        let initial = mon.api_response_at(now);
        assert!(initial["requestsToday"][0]["durationMs"].is_null());

        db.execute_batch("BEGIN EXCLUSIVE").unwrap();
        db.execute("INSERT INTO steps VALUES (1,15,?)", [timing_blob(8)])
            .unwrap();
        let started = Instant::now();
        let busy = rebuild(&mon, now + 2000);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(busy["requestsToday"][0]["durationMs"].is_null());
        db.execute_batch("COMMIT").unwrap();
        assert!(rebuild(&mon, now + 4000)["requestsToday"][0]["durationMs"].is_null());
        let filled = rebuild(&mon, now + 8000);
        assert_eq!(filled["requestsToday"][0]["durationMs"], 8000);
        assert_eq!(filled["requestsToday"][0]["firstMs"], 1000);
        assert_eq!(filled["daily"], initial["daily"]);
        assert_eq!(filled["updatedAt"], now + 8000);
        assert_eq!(mon.state.lock().unwrap().parsed_files, 1);

        // A later transcript append should preserve completed timings.
        db.execute("UPDATE steps SET metadata=?", [timing_blob(12)])
            .unwrap();
        OpenOptions::new()
            .append(true)
            .open(path)
            .unwrap()
            .write_all(b"{}\n")
            .unwrap();
        assert_eq!(
            rebuild(&mon, now + 90000)["requestsToday"][0]["durationMs"],
            8000
        );
        assert_eq!(mon.state.lock().unwrap().parsed_files, 2);
    }

    #[test]
    fn unresolved_antigravity_step_stops_retrying() {
        let home = TempHome::new("timing-budget");
        let (_, db) = timing_fixture(&home);
        let mon = UsageMonitor::with_home(home.0.clone(), None);
        let now = parse_iso_ms(NOW).unwrap();
        for seconds in [0, 2, 8, 24, 85] {
            assert!(
                rebuild(&mon, now + seconds * 1000)["requestsToday"][0]["durationMs"].is_null()
            );
        }
        db.execute("INSERT INTO steps VALUES (1,15,?)", [timing_blob(8)])
            .unwrap();
        assert!(rebuild(&mon, now + 180000)["requestsToday"][0]["durationMs"].is_null());
        assert_eq!(mon.state.lock().unwrap().parsed_files, 1);
    }

    #[test]
    fn joins_antigravity_by_step_and_time_and_keeps_zero_token_errors() {
        let home = TempHome::new("timing");
        let dir = home.0.join(".gemini/antigravity");
        write_file(
            &dir.join("brain/test/.system_generated/logs/transcript.jsonl"),
            concat!(
                r#"{"type":"PLANNER_RESPONSE","step_index":1,"created_at":"2026-12-13T12:30:00Z","input_tokens":8,"output_tokens":5,"cache_read_tokens":0,"status":"DONE"}"#,
                "\n",
                r#"{"type":"PLANNER_RESPONSE","step_index":2,"created_at":"2026-12-13T12:30:01Z","error":"private error","status":"ERROR"}"#,
                "\n"
            ),
        );
        fs::create_dir_all(dir.join("conversations")).unwrap();
        let db = rusqlite::Connection::open(dir.join("conversations/test.db")).unwrap();
        db.execute_batch("CREATE TABLE steps(idx INTEGER, step_type INTEGER, metadata BLOB);")
            .unwrap();
        let blob = timing_blob(8);
        for i in 1..=2 {
            db.execute(
                "INSERT INTO steps VALUES (?,15,?)",
                rusqlite::params![i, blob],
            )
            .unwrap();
        }
        drop(db);
        let snap = snapshot(&home);
        let rows = snap["requestsToday"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["durationMs"], 8000);
        assert_eq!(rows[1]["firstMs"], 1000);
        assert_eq!(rows[1]["cacheRead"], 0);
        assert!(rows[0]["durationMs"].is_null());
        assert_eq!(rows[0]["status"], "failed");
        assert!(rows[0]["cacheRead"].is_null());
        assert!(!snap.to_string().contains("private error"));
    }

    #[test]
    fn cindy_claude_is_not_external_and_pi_preserves_cancelled_events() {
        let home = TempHome::new("claude");
        let root = home.0.join("Library/Application Support/CindyGlobal");
        fs::create_dir_all(&root).unwrap();
        let db = rusqlite::Connection::open(root.join("cindy-test.db")).unwrap();
        db.execute_batch("CREATE TABLE sessions(sdk_session_id TEXT,agent_kind TEXT); INSERT INTO sessions VALUES ('test','cc')").unwrap();
        drop(db);
        write_file(
            &home.0.join(".claude/projects/demo/test.jsonl"),
            concat!(
                r#"{"type":"api-request","timestamp":"2026-12-13T12:29:50Z","id":"ref"}"#,
                "\n",
                r#"{"type":"assistant","timestamp":"2026-12-13T12:29:59Z","requestRef":"ref","message":{"id":"msg","usage":{"input_tokens":200,"output_tokens":10}}}"#,
                "\n",
                r#"{"type":"assistant","timestamp":"2026-12-13T12:30:00Z","requestRef":"ref","message":{"id":"msg","usage":{"input_tokens":200,"output_tokens":25}}}"#,
                "\n"
            ),
        );
        write_file(
            &root.join("pi-agent-home/sessions/1.jsonl"),
            concat!(
                r#"{"type":"message","timestamp":"2026-12-13T12:29:30Z","message":{"role":"assistant","stopReason":"aborted","durationMs":123,"usage":{"input":0,"output":0}}}"#,
                "\n"
            ),
        );
        let snap = snapshot(&home);
        let rows = snap["requestsToday"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["durationMs"], 10000);
        assert_eq!(rows[0]["estimated"], true);
        assert_eq!(rows[0]["output"], 25);
        assert_eq!(rows[1]["status"], "cancelled");
        assert_eq!(rows[1]["durationMs"], 123);
        assert!(rows.iter().all(|r| r["origin"] == "cindy"));
        assert_eq!(
            snap["heatmap"].as_array().unwrap().last().unwrap()["external"],
            0
        );
    }
}
