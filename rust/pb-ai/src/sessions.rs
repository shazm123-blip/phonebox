//! Streaming bounded-buffer JSONL `SessionMonitor` + `WorkFeed` (`agent/PhoneBox.Agent/SessionMonitor.cs`).
//!
//! Reads Codex rollouts incrementally by byte offset (`for_each_line` bounded to 64 KiB initial / 4 MiB max),
//! reads Claude Code `~/.claude/sessions/*.json` + optional Cursor/Pi/Gentle Shell sessions,
//! and refreshes lazily on demand (2 s TTL) so idle CPU & wakeups stay at 0.

pub(crate) mod discovery;
mod hermes;
mod work;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;
use serde_json::{Value, json};

use crate::time_util::{now_epoch_ms, parse_iso_ms, system_time_to_epoch_ms};

const REFRESH_TTL: Duration = Duration::from_secs(2);
const DISCOVERY_TTL: Duration = Duration::from_secs(30);
const CODEX_CUTOFF_MS: i64 = 3 * 3600 * 1000;
const BUSY_WINDOW_MS: i64 = 3 * 60 * 1000;
const MAX_CODEX_META_BYTES: usize = 4 * 1024 * 1024;
const MAX_CODEX_LINE_BYTES: usize = 4 * 1024 * 1024;
const MAX_RECENT_COMPLETIONS: usize = 16;
const MAX_TITLE_CHARS: usize = 200;
const TITLE_TAIL_BYTES: u64 = 512 * 1024;
const TRANSCRIPT_TAIL_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSession {
    pub id: String,
    pub tool: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_key: Option<String>,
    pub name: String,
    pub project: String,
    pub status: String,
    pub waiting_for: Option<String>,
    pub since: i64,
    pub started_at: i64,
    pub pid: Option<i32>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub total_tokens: Option<i64>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub cached_input_tokens: Option<i64>,
    pub reasoning_tokens: Option<i64>,
    pub last_input_tokens: Option<i64>,
    pub context_window: Option<i64>,
    pub turn_started_at: Option<i64>,
    pub outcome: Option<String>,
    pub last_tool: Option<String>,
    pub title: Option<String>,
    pub heartbeat: Option<i64>,
    pub recent: Option<bool>,
    pub codex_completed_at: Option<i64>,
    pub untitled_name: Option<String>,
    pub activity: Option<String>,
    pub activity_id: Option<i64>,
}

#[derive(Debug, Clone, Default)]
struct CodexDetails {
    model: Option<String>,
    effort: Option<String>,
    total_tokens: Option<i64>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cached_input_tokens: Option<i64>,
    reasoning_tokens: Option<i64>,
    last_input_tokens: Option<i64>,
    context_window: Option<i64>,
    last_activity_at: Option<i64>,
    last_record_at: i64,
    turn_started_at: Option<i64>,
    lifecycle: Option<String>,
    last_tool: Option<String>,
    active_turn: Option<String>,
    completed_at: i64,
    completed_turns: Vec<String>,
    read_offset: u64,
}

#[derive(Debug, Clone)]
struct CodexMetaCache {
    mtime_ms: i64,
    len: u64,
    cwd: String,
    thread_id: Option<String>,
    auto_review: bool,
}

#[derive(Debug, Clone)]
struct CodexDetailsCache {
    mtime_ms: i64,
    len: u64,
    details: CodexDetails,
}

#[derive(Debug, Clone)]
struct TitleCacheEntry {
    len: u64,
    mtime_ms: i64,
    custom: Option<String>,
    ai: Option<String>,
}

/// Exact port of `SessionMonitor.ForEachLine`: reads in bounded chunks (64 KiB -> max `max_line` bytes),
/// skipping oversized lines unread, and returns total bytes consumed by complete `\n`-terminated lines.
pub fn for_each_line<R: Read, F: FnMut(&[u8])>(
    reader: &mut R,
    max_line: usize,
    mut on_line: F,
) -> u64 {
    let most = max_line + 1;
    let mut buf = vec![0u8; most.min(64 * 1024)];
    let mut len = 0usize;
    let mut buf_at = 0u64;
    let mut complete = 0u64;
    let mut skipping = false;

    loop {
        if len == buf.len() {
            if buf.len() >= most {
                skipping = true;
                buf_at += len as u64;
                len = 0;
            } else {
                let new_len = (buf.len() * 2).min(most);
                buf.resize(new_len, 0);
            }
        }
        let Ok(n) = reader.read(&mut buf[len..]) else {
            return complete;
        };
        if n == 0 {
            return complete;
        }
        let mut from = len;
        len += n;
        let mut line_start = 0usize;
        while let Some(rel) = buf[from..len].iter().position(|&b| b == b'\n') {
            let nl = from + rel;
            if !skipping {
                on_line(&buf[line_start..nl]);
            }
            skipping = false;
            line_start = nl + 1;
            from = line_start;
            complete = buf_at + (line_start as u64);
        }
        if skipping {
            buf_at += len as u64;
            len = 0;
            continue;
        }
        if line_start > 0 {
            buf.copy_within(line_start..len, 0);
            len -= line_start;
            buf_at += line_start as u64;
        }
    }
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn strip_bom(slice: &[u8]) -> &[u8] {
    slice.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(slice)
}

fn str_prop<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn i64_prop(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(Value::as_i64)
}

pub(crate) fn clean_title(s: Option<&str>) -> Option<String> {
    let t = s?.trim();
    if t.is_empty() {
        return None;
    }
    if t.chars().count() > MAX_TITLE_CHARS {
        Some(t.chars().take(MAX_TITLE_CHARS).collect())
    } else {
        Some(t.to_string())
    }
}

fn folder_basename(cwd: &str) -> String {
    let trimmed = cwd.trim_end_matches(['\\', '/']);
    Path::new(trimmed)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn pid_alive(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    // SAFETY: `kill(pid, 0)` only checks existence without sending a signal.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

fn is_codexbar_or_observer(cwd: &str) -> bool {
    let lower = cwd.to_ascii_lowercase();
    lower.contains("codexbar") || lower.contains("claude-mem")
}

fn read_codex_metadata(path: &Path, mtime_ms: i64, file_len: u64) -> Option<CodexMetaCache> {
    let Ok(mut f) = File::open(path) else {
        return None;
    };
    let mut buf = vec![0u8; 64 * 1024];
    let mut len = 0usize;
    let mut nl: Option<usize> = None;
    while nl.is_none() {
        if len == buf.len() {
            if buf.len() >= MAX_CODEX_META_BYTES {
                return None;
            }
            let next = (buf.len() * 2).min(MAX_CODEX_META_BYTES);
            buf.resize(next, 0);
        }
        let Ok(n) = f.read(&mut buf[len..]) else {
            return None;
        };
        if n == 0 {
            return None;
        }
        if let Some(rel) = buf[len..len + n].iter().position(|&b| b == b'\n') {
            nl = Some(len + rel);
        }
        len += n;
    }
    let rec = strip_bom(&buf[..nl.unwrap_or(0)]);
    if rec.is_empty() {
        return None;
    }
    let Ok(doc) = serde_json::from_slice::<Value>(rec) else {
        return None;
    };
    let p = doc.get("payload").filter(|v| v.is_object())?;
    let auto_review = str_prop(p, "thread_source") == Some("guardian_review")
        || p.get("source")
            .and_then(|s| s.get("subagent"))
            .and_then(|sa| str_prop(sa, "other"))
            == Some("guardian");
    let cwd = str_prop(p, "cwd").unwrap_or("").to_string();
    let thread_id = str_prop(&doc, "type")
        .filter(|t| *t == "session_meta")
        .and_then(|_| str_prop(p, "id"))
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    Some(CodexMetaCache {
        mtime_ms,
        len: file_len,
        cwd,
        thread_id,
        auto_review,
    })
}

fn read_codex_details(path: &Path, prev: Option<&CodexDetails>, start_offset: u64) -> CodexDetails {
    let mut d = prev.cloned().unwrap_or_default();
    let Ok(mut f) = File::open(path) else {
        return d;
    };
    let start = if prev.is_some() { start_offset } else { 0 };
    if f.seek(SeekFrom::Start(start)).is_err() {
        return d;
    }

    let consumed = for_each_line(&mut f, MAX_CODEX_LINE_BYTES, |raw_line| {
        if !contains_bytes(raw_line, b"\"event_msg\"")
            && !contains_bytes(raw_line, b"\"turn_context\"")
            && !contains_bytes(raw_line, b"\"custom_tool_call\"")
            && !contains_bytes(raw_line, b"\"function_call\"")
        {
            return;
        }
        let line = strip_bom(raw_line);
        let Ok(root) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        let Some(payload) = root.get("payload") else {
            return;
        };
        let rec_type = str_prop(&root, "type");
        let ev_type = str_prop(payload, "type");
        let ts = str_prop(&root, "timestamp").and_then(parse_iso_ms);
        if let Some(t) = ts {
            d.last_record_at = d.last_record_at.max(t);
        }

        if rec_type == Some("event_msg") {
            if ev_type != Some("token_count") {
                d.last_activity_at = ts;
            }
            if ev_type == Some("token_count")
                && let Some(token_info) = payload.get("info").filter(|v| v.is_object())
            {
                if let Some(total) = token_info.get("total_token_usage") {
                    d.total_tokens = i64_prop(total, "total_tokens").or(d.total_tokens);
                    d.input_tokens = i64_prop(total, "input_tokens").or(d.input_tokens);
                    d.output_tokens = i64_prop(total, "output_tokens").or(d.output_tokens);
                    d.cached_input_tokens =
                        i64_prop(total, "cached_input_tokens").or(d.cached_input_tokens);
                    d.reasoning_tokens =
                        i64_prop(total, "reasoning_output_tokens").or(d.reasoning_tokens);
                }
                if let Some(last) = token_info.get("last_token_usage") {
                    d.last_input_tokens = i64_prop(last, "input_tokens").or(d.last_input_tokens);
                }
                d.context_window =
                    i64_prop(token_info, "model_context_window").or(d.context_window);
            }
            if matches!(
                ev_type,
                Some("task_started" | "task_complete" | "turn_aborted")
            ) {
                let ev = ev_type.unwrap_or("");
                let turn = str_prop(payload, "turn_id").map(str::to_string);
                if ev == "task_started" {
                    d.lifecycle = Some(ev.to_string());
                    d.active_turn = turn;
                    d.turn_started_at = ts;
                    return;
                }
                let failed =
                    ev == "task_complete" && payload.get("error").is_some_and(|e| !e.is_null());
                let current_turn =
                    turn.is_none() || d.active_turn.is_none() || turn == d.active_turn;
                if ev == "task_complete"
                    && !failed
                    && let Some(at) = ts
                    && at > d.completed_at
                {
                    let already = match turn.as_deref() {
                        None => d.lifecycle.as_deref() == Some("task_complete"),
                        Some(tid) => d.completed_turns.iter().any(|x| x == tid),
                    };
                    if !already {
                        d.completed_at = at;
                        if let Some(tid) = turn {
                            if d.completed_turns.len() >= MAX_RECENT_COMPLETIONS {
                                d.completed_turns.remove(0);
                            }
                            d.completed_turns.push(tid);
                        }
                    }
                }
                if current_turn {
                    d.lifecycle = Some(if failed {
                        "task_failed".to_string()
                    } else {
                        ev.to_string()
                    });
                }
            }
        } else if rec_type == Some("turn_context") {
            if let Some(m) = str_prop(payload, "model") {
                d.model = Some(m.to_string());
            }
            if let Some(e) = str_prop(payload, "effort") {
                d.effort = Some(e.to_string());
            }
        } else if rec_type == Some("response_item")
            && matches!(ev_type, Some("function_call" | "custom_tool_call"))
            && let Some(name) = str_prop(payload, "name")
        {
            d.last_tool = Some(name.to_string());
        }
    });

    d.read_offset = start + consumed;
    d
}

fn collect_rollout_files(dir: &Path, cutoff_ms: i64, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(meta) = p.symlink_metadata() else {
            continue;
        };
        if meta.is_dir() {
            collect_rollout_files(&p, cutoff_ms, out);
        } else if meta.is_file()
            && let Some(name) = p.file_name().and_then(|s| s.to_str())
            && name.starts_with("rollout-")
            && name.ends_with(".jsonl")
            && let Ok(mtime) = meta.modified()
            && system_time_to_epoch_ms(mtime) > cutoff_ms
        {
            out.push(p);
        }
    }
}

pub fn codex_sessions_root() -> PathBuf {
    if let Ok(ch) = std::env::var("CODEX_HOME")
        && !ch.trim().is_empty()
    {
        return PathBuf::from(ch).join("sessions");
    }
    pb_config::paths::home_dir().join(".codex").join("sessions")
}

pub fn pi_agent_dir() -> PathBuf {
    if let Ok(raw) = std::env::var("PI_CODING_AGENT_DIR") {
        let t = raw.trim();
        if !t.is_empty() {
            if let Some(rest) = t.strip_prefix("~/") {
                return pb_config::paths::home_dir().join(rest);
            }
            return PathBuf::from(t);
        }
    }
    pb_config::paths::home_dir().join(".pi").join("agent")
}

struct MonitorCache {
    sessions: Vec<AgentSession>,
    last_refresh: Option<Instant>,
    last_discovery: Option<Instant>,
    candidate_files: Vec<(PathBuf, String)>,
    codex_meta: HashMap<PathBuf, CodexMetaCache>,
    codex_details: HashMap<PathBuf, CodexDetailsCache>,
    claude_titles: HashMap<PathBuf, TitleCacheEntry>,
    antigravity: crate::antigravity_sessions::AntigravitySessionCache,
    last_agy_enabled: bool,
    last_agy_titles: bool,
}

/// Demand-cached macOS `SessionMonitor` (zero idle timers / zero background wakeups).
pub struct SessionMonitor {
    config: Arc<pb_config::ConfigStore>,
    codex_root: PathBuf,
    home_dir: PathBuf,
    cache: Mutex<MonitorCache>,
    extra: Mutex<work::Cache>,
    github: Mutex<Option<Arc<crate::github::GitHubMonitor>>>,
    ai_activity: Mutex<Option<Arc<crate::ai_activity::AiActivityTracker>>>,
}

impl SessionMonitor {
    pub fn new(config: Arc<pb_config::ConfigStore>) -> Arc<Self> {
        Self::with_paths(config, pb_config::paths::home_dir(), codex_sessions_root())
    }

    pub fn with_paths(
        config: Arc<pb_config::ConfigStore>,
        home_dir: PathBuf,
        codex_root: PathBuf,
    ) -> Arc<Self> {
        Arc::new(Self {
            config,
            codex_root,
            home_dir,
            extra: Mutex::default(),
            cache: Mutex::new(MonitorCache {
                sessions: Vec::new(),
                last_refresh: None,
                last_discovery: None,
                candidate_files: Vec::new(),
                codex_meta: HashMap::new(),
                codex_details: HashMap::new(),
                claude_titles: HashMap::new(),
                antigravity: crate::antigravity_sessions::AntigravitySessionCache::default(),
                last_agy_enabled: false,
                last_agy_titles: false,
            }),
            github: Mutex::new(None),
            ai_activity: Mutex::new(None),
        })
    }

    pub fn set_ai_activity(&self, tracker: Arc<crate::ai_activity::AiActivityTracker>) {
        if let Ok(mut g) = self.ai_activity.lock() {
            *g = Some(tracker);
        }
    }

    pub fn set_github(&self, github: Arc<crate::github::GitHubMonitor>) {
        if let Ok(mut g) = self.github.lock() {
            *g = Some(github);
        }
    }

    pub fn snapshot(&self) -> Vec<AgentSession> {
        let (live, _) = self.config.get_cached();
        let share_claude_titles = live
            .get("claude")
            .and_then(|c| c.get("shareSessionTitles"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let watch_cursor = live
            .get("cursor")
            .and_then(|c| c.get("sessions").or_else(|| c.get("watchSessions")))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let agy_cfg = live.get("antigravity").and_then(Value::as_object);
        let watch_antigravity = agy_cfg
            .and_then(|c| c.get("sessions"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let share_agy_titles = agy_cfg
            .and_then(|c| c.get("shareSessionTitles"))
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let mut g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let agy_setting_changed =
            g.last_agy_enabled != watch_antigravity || g.last_agy_titles != share_agy_titles;
        let stale =
            agy_setting_changed || g.last_refresh.is_none_or(|t| t.elapsed() >= REFRESH_TTL);
        if stale {
            let mut list = Vec::new();
            self.read_claude_into(&mut g.claude_titles, share_claude_titles, &mut list);
            self.read_codex_into(&mut g, &mut list);
            if watch_cursor {
                self.read_cursor_into(&mut list);
            }
            if watch_antigravity {
                g.antigravity
                    .read_into(&self.home_dir, share_agy_titles, &mut list);
            } else {
                g.antigravity.clear();
            }
            g.last_agy_enabled = watch_antigravity;
            g.last_agy_titles = share_agy_titles;
            g.sessions = list;
            g.last_refresh = Some(Instant::now());
        }

        // Project title switches at read time (matches SessionMonitor.Shown)
        g.sessions
            .iter()
            .cloned()
            .map(|mut s| {
                if s.tool == "claude" && !share_claude_titles {
                    s.title = None;
                }
                if s.tool == "antigravity" && !share_agy_titles {
                    s.title = None;
                }
                s
            })
            .collect()
    }

    fn read_claude_into(
        &self,
        title_cache: &mut HashMap<PathBuf, TitleCacheEntry>,
        share_titles: bool,
        out: &mut Vec<AgentSession>,
    ) {
        let claude_dir = self.home_dir.join(".claude");
        let sessions_dir = claude_dir.join("sessions");
        let Ok(entries) = fs::read_dir(&sessions_dir) else {
            title_cache.clear();
            return;
        };
        let mut active_titles: HashSet<PathBuf> = HashSet::new();
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&p) else {
                continue;
            };
            let Ok(r) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let pid = r.get("pid").and_then(Value::as_i64).unwrap_or(0) as i32;
            if pid == 0 || !pid_alive(pid) {
                continue;
            }
            let cwd = str_prop(&r, "cwd").unwrap_or("");
            if is_codexbar_or_observer(cwd) {
                continue;
            }
            let project = folder_basename(cwd);
            let name = str_prop(&r, "name")
                .map(str::to_string)
                .unwrap_or_else(|| project.clone());
            let sid = str_prop(&r, "sessionId")
                .map(str::to_string)
                .unwrap_or_else(|| pid.to_string());
            let title = if share_titles {
                let from_name =
                    str_prop(&r, "nameSource") != Some("derived") && str_prop(&r, "name").is_some();
                let raw = if from_name {
                    clean_title(Some(&name))
                } else {
                    self.read_claude_title(title_cache, &mut active_titles, &claude_dir, cwd, &sid)
                };
                raw.filter(|t| t != &project)
            } else {
                None
            };
            out.push(AgentSession {
                id: format!("claude:{sid}"),
                tool: "claude".to_string(),
                account_key: None,
                name,
                project,
                status: str_prop(&r, "status").unwrap_or("idle").to_string(),
                waiting_for: str_prop(&r, "waitingFor").map(str::to_string),
                since: i64_prop(&r, "statusUpdatedAt")
                    .or_else(|| i64_prop(&r, "updatedAt"))
                    .unwrap_or(0),
                started_at: i64_prop(&r, "startedAt").unwrap_or(0),
                pid: Some(pid),
                model: None,
                effort: None,
                total_tokens: None,
                input_tokens: None,
                output_tokens: None,
                cached_input_tokens: None,
                reasoning_tokens: None,
                last_input_tokens: None,
                context_window: None,
                turn_started_at: None,
                outcome: None,
                last_tool: None,
                title,
                heartbeat: None,
                recent: None,
                codex_completed_at: None,
                untitled_name: None,
                activity: None,
                activity_id: None,
            });
        }
        title_cache.retain(|k, _| active_titles.contains(k));
    }

    fn read_claude_title(
        &self,
        cache: &mut HashMap<PathBuf, TitleCacheEntry>,
        active_titles: &mut HashSet<PathBuf>,
        claude_dir: &Path,
        cwd: &str,
        session_id: &str,
    ) -> Option<String> {
        let folder: String = cwd
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let path = claude_dir
            .join("projects")
            .join(folder)
            .join(format!("{session_id}.jsonl"));
        active_titles.insert(path.clone());
        let meta = fs::metadata(&path).ok()?;
        let len = meta.len();
        let mtime_ms = meta.modified().map(system_time_to_epoch_ms).unwrap_or(0);
        if let Some(hit) = cache.get(&path)
            && hit.len == len
            && hit.mtime_ms == mtime_ms
        {
            return hit.custom.clone().or_else(|| hit.ai.clone());
        }
        let carry = cache
            .get(&path)
            .is_some_and(|c| len >= c.len && len > TITLE_TAIL_BYTES);
        let mut custom = if carry {
            cache.get(&path).and_then(|c| c.custom.clone())
        } else {
            None
        };
        let mut ai = if carry {
            cache.get(&path).and_then(|c| c.ai.clone())
        } else {
            None
        };
        let mut f = File::open(&path).ok()?;
        let start = len.saturating_sub(TITLE_TAIL_BYTES);
        f.seek(SeekFrom::Start(start)).ok()?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).ok()?;
        let text = String::from_utf8_lossy(&buf);
        let skip = usize::from(start > 0);
        for line in text.split('\n').skip(skip) {
            if !line.contains("\"custom-title\"") && !line.contains("\"ai-title\"") {
                continue;
            }
            if let Ok(rec) = serde_json::from_str::<Value>(line) {
                match str_prop(&rec, "type") {
                    Some("custom-title") => {
                        if let Some(t) = clean_title(str_prop(&rec, "customTitle")) {
                            custom = Some(t);
                        }
                    }
                    Some("ai-title") => {
                        if let Some(t) = clean_title(str_prop(&rec, "aiTitle")) {
                            ai = Some(t);
                        }
                    }
                    _ => {}
                }
            }
        }
        let res = custom.clone().or_else(|| ai.clone());
        const MAX_CLAUDE_TITLES: usize = 256;
        if cache.len() >= MAX_CLAUDE_TITLES && !cache.contains_key(&path) {
            cache.retain(|k, _| active_titles.contains(k));
            if cache.len() >= MAX_CLAUDE_TITLES {
                cache.clear();
            }
        }
        cache.insert(
            path,
            TitleCacheEntry {
                len,
                mtime_ms,
                custom,
                ai,
            },
        );
        res
    }

    fn read_codex_into(&self, g: &mut MonitorCache, out: &mut Vec<AgentSession>) {
        let now_ms = now_epoch_ms();
        let cutoff_ms = now_ms - CODEX_CUTOFF_MS;
        if g.last_discovery
            .is_none_or(|t| t.elapsed() >= DISCOVERY_TTL)
        {
            let cindy = discovery::cindy_codex_roots(&self.home_dir);
            let mut files = Vec::new();
            g.candidate_files.clear();
            // CODEX_HOME can already point into a Cindy account.
            for root in std::iter::once(&self.codex_root)
                .chain(cindy.iter().filter(|r| **r != self.codex_root))
            {
                let key = if cindy.contains(root) {
                    discovery::cindy_key(&self.home_dir, root)
                } else {
                    "local".to_owned()
                };
                collect_rollout_files(root, cutoff_ms, &mut files);
                g.candidate_files
                    .extend(files.drain(..).map(|path| (path, key.clone())));
            }
            g.last_discovery = Some(Instant::now());
        }

        let mut active: HashSet<PathBuf> = HashSet::new();
        let candidates = discovery::newest_first(&g.candidate_files, |c| &c.0, cutoff_ms);
        let mut threads = HashSet::new();
        let mut names = HashSet::new();
        for (modified, (path, account_key), meta) in candidates {
            let mtime_ms = system_time_to_epoch_ms(modified);
            let len = meta.len();
            active.insert(path.clone());

            let need_meta = g.codex_meta.get(&path).is_none_or(|m| {
                (m.len != len || m.mtime_ms != mtime_ms) && (m.auto_review || len <= m.len)
            });
            if need_meta {
                let Some(header) = read_codex_metadata(&path, mtime_ms, len) else {
                    g.codex_meta.remove(&path);
                    g.codex_details.remove(&path);
                    continue;
                };
                g.codex_meta.insert(path.clone(), header);
            }
            let header = g.codex_meta.get_mut(&path).unwrap();
            header.mtime_ms = mtime_ms;
            header.len = len;
            if header.auto_review {
                continue;
            }
            // Keep the existing public codex:<filename> ID. The private thread ID also
            // matches copies whose rollout filenames differ after an account switch.
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if names.contains(fname)
                || header
                    .thread_id
                    .as_ref()
                    .is_some_and(|id| threads.contains(id))
            {
                continue;
            }
            names.insert(fname.to_owned());
            if let Some(id) = &header.thread_id {
                threads.insert(id.clone());
            }
            let project = folder_basename(&header.cwd);

            let details = match g.codex_details.get(&path) {
                Some(c) if c.mtime_ms == mtime_ms && c.len == len => c.details.clone(),
                Some(c) if len > c.len => {
                    let next = read_codex_details(&path, Some(&c.details), c.details.read_offset);
                    g.codex_details.insert(
                        path.clone(),
                        CodexDetailsCache {
                            mtime_ms,
                            len,
                            details: next.clone(),
                        },
                    );
                    next
                }
                _ => {
                    let next = read_codex_details(&path, None, 0);
                    g.codex_details.insert(
                        path.clone(),
                        CodexDetailsCache {
                            mtime_ms,
                            len,
                            details: next.clone(),
                        },
                    );
                    next
                }
            };

            let activity_at = mtime_ms.max(details.last_record_at);
            let status = if details.lifecycle.as_deref() == Some("task_started")
                && activity_at > now_ms - BUSY_WINDOW_MS
            {
                "busy"
            } else {
                "idle"
            };
            let suffix = fname.strip_suffix(".jsonl").unwrap_or(fname);
            let id_prefix: String = suffix
                .chars()
                .skip(suffix.chars().count().saturating_sub(8))
                .take(4)
                .collect();
            let name = format!("{}-{}", project.to_lowercase(), id_prefix);
            let created_ms = meta
                .created()
                .ok()
                .or_else(|| meta.modified().ok())
                .map(system_time_to_epoch_ms)
                .unwrap_or(mtime_ms);
            let outcome = match details.lifecycle.as_deref() {
                Some("task_complete") => Some("completed".to_string()),
                Some("task_failed") => Some("failed".to_string()),
                Some("turn_aborted") => Some("aborted".to_string()),
                _ => None,
            };

            out.push(AgentSession {
                id: format!("codex:{fname}"),
                tool: "codex".to_string(),
                account_key: Some(account_key),
                name,
                project,
                status: status.to_string(),
                waiting_for: None,
                since: details.last_activity_at.unwrap_or(mtime_ms),
                started_at: created_ms,
                pid: None,
                model: details.model,
                effort: details.effort,
                total_tokens: details.total_tokens,
                input_tokens: details.input_tokens,
                output_tokens: details.output_tokens,
                cached_input_tokens: details.cached_input_tokens,
                reasoning_tokens: details.reasoning_tokens,
                last_input_tokens: details.last_input_tokens,
                context_window: details.context_window,
                turn_started_at: details.turn_started_at,
                outcome,
                last_tool: details.last_tool,
                title: None,
                heartbeat: None,
                recent: None,
                codex_completed_at: Some(details.completed_at),
                untitled_name: None,
                activity: None,
                activity_id: None,
            });
        }

        g.codex_meta.retain(|k, _| active.contains(k));
        g.codex_details.retain(|k, _| active.contains(k));
    }

    fn read_cursor_into(&self, out: &mut Vec<AgentSession>) {
        let projects_root = self.home_dir.join(".cursor").join("projects");
        let Ok(projects) = fs::read_dir(&projects_root) else {
            return;
        };
        let now_ms = now_epoch_ms();
        let cutoff_ms = now_ms - CODEX_CUTOFF_MS;
        for proj in projects.flatten() {
            let transcripts = proj.path().join("agent-transcripts");
            let Ok(entries) = fs::read_dir(&transcripts) else {
                continue;
            };
            let proj_name = proj.file_name().to_string_lossy().into_owned();
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                    continue;
                }
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                let mtime_ms = meta.modified().map(system_time_to_epoch_ms).unwrap_or(0);
                if mtime_ms <= cutoff_ms {
                    continue;
                }
                let sid = p
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let short_id: String = sid.chars().take(6).collect();
                let started_at = meta
                    .created()
                    .ok()
                    .map(system_time_to_epoch_ms)
                    .unwrap_or(mtime_ms);
                out.push(AgentSession {
                    id: format!("cursor:{sid}"),
                    tool: "cursor".to_string(),
                    account_key: None,
                    name: format!("{}-{short_id}", proj_name.to_lowercase()),
                    project: proj_name.clone(),
                    status: if mtime_ms > now_ms - BUSY_WINDOW_MS {
                        "busy".to_string()
                    } else {
                        "idle".to_string()
                    },
                    waiting_for: None,
                    since: mtime_ms,
                    started_at,
                    pid: None,
                    model: None,
                    effort: None,
                    total_tokens: None,
                    input_tokens: None,
                    output_tokens: None,
                    cached_input_tokens: None,
                    reasoning_tokens: None,
                    last_input_tokens: None,
                    context_window: None,
                    turn_started_at: None,
                    outcome: None,
                    last_tool: None,
                    title: None,
                    heartbeat: None,
                    recent: None,
                    codex_completed_at: None,
                    untitled_name: None,
                    activity: None,
                    activity_id: None,
                });
            }
        }
    }

    /// Builds the polling and streaming work frame (`SessionMonitor.cs:1586-1613`).
    pub fn build_work_feed(&self, workbuddy_hook_installed: bool) -> Value {
        let mut rows = self.snapshot();
        if let Ok(g) = self.ai_activity.lock()
            && let Some(ref tracker) = *g
        {
            tracker.annotate(&mut rows, now_epoch_ms());
        }
        let (live, _) = self.config.get_cached();
        let extra = self
            .extra
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&self.home_dir, &live);
        rows.extend(extra.rows);
        let wb = live.get("workBuddy").and_then(Value::as_object);
        let wb_approvals = wb
            .and_then(|m| m.get("phoneApprovals"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let wb_sessions = wb
            .and_then(|m| m.get("sessions"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let wb_detail = wb
            .and_then(|m| m.get("progressDetail"))
            .and_then(Value::as_str)
            .unwrap_or("off")
            .to_ascii_lowercase();

        let github_val = self
            .github
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .and_then(|gh| gh.snapshot())
            .and_then(|s| serde_json::to_value(&s).ok())
            .unwrap_or(Value::Null);

        json!({
            "sessions": rows,
            "github": github_val,
            "hermes": extra.office,
            "workbuddy": {
                "installed": workbuddy_hook_installed,
                "approvals": wb_approvals,
                "sessions": wb_sessions,
                "progressDetail": wb_detail,
                "usage": extra.usage,
            },
            "progress": extra.progress,
            "changes": extra.changes,
        })
    }

    /// Exact port of `ClaudeTranscript.ForPhone` (`ClaudeTranscript.cs:81-89`).
    pub fn conversation_for_phone(&self, id: &str) -> Value {
        let (live, _) = self.config.get_cached();
        let enabled = live
            .get("claude")
            .and_then(|c| c.get("shareConversation"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !enabled {
            return json!({ "enabled": false });
        }
        let rows = self.snapshot();
        let Some(sid) = id.strip_prefix("claude:") else {
            return json!({ "enabled": true, "messages": [], "steps": [] });
        };
        if !rows.iter().any(|r| r.id == id && r.tool == "claude") {
            return json!({ "enabled": true, "messages": [], "steps": [] });
        }
        if !(8..=64).contains(&sid.len())
            || !sid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return json!({ "enabled": true, "messages": [], "steps": [] });
        }
        let projects = self.home_dir.join(".claude").join("projects");
        let file = fs::read_dir(&projects).ok().and_then(|entries| {
            entries.flatten().find_map(|e| {
                let candidate = e.path().join(format!("{sid}.jsonl"));
                candidate.is_file().then_some(candidate)
            })
        });
        let Some(path) = file else {
            return json!({ "enabled": true, "messages": [], "steps": [] });
        };
        let messages = read_conversation_messages(&path);
        json!({ "enabled": true, "messages": messages, "steps": [] })
    }
}

fn read_conversation_messages(path: &Path) -> Vec<Value> {
    const MAX_MESSAGES: usize = 30;
    let Ok(meta) = fs::metadata(path) else {
        return Vec::new();
    };
    let Ok(mut f) = File::open(path) else {
        return Vec::new();
    };
    let len = meta.len();
    let start = len.saturating_sub(TRANSCRIPT_TAIL_BYTES);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::with_capacity((len - start) as usize);
    if f.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&buf);
    // When reading from mid-file, skip the partial leading line before scanning backwards.
    let slice = if start > 0 {
        match text.find('\n') {
            Some(i) => &text[i + 1..],
            None => return Vec::new(),
        }
    } else {
        text.as_ref()
    };
    let mut msgs = Vec::with_capacity(MAX_MESSAGES);
    for line in slice.rsplit('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || (!trimmed.contains("\"user\"") && !trimmed.contains("\"assistant\""))
        {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let role = match str_prop(&v, "type") {
            Some("user") => "user",
            Some("assistant") => "assistant",
            _ => continue,
        };
        let at = str_prop(&v, "timestamp")
            .and_then(parse_iso_ms)
            .unwrap_or(0);
        let content = v.get("message").and_then(|m| m.get("content"));
        let msg_text = match content {
            Some(Value::String(s)) => s.trim().to_string(),
            Some(Value::Array(arr)) => arr
                .iter()
                .filter_map(|item| {
                    (str_prop(item, "type") == Some("text"))
                        .then(|| str_prop(item, "text"))
                        .flatten()
                })
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_string(),
            _ => String::new(),
        };
        if !msg_text.is_empty() {
            let capped: String = if msg_text.chars().count() > 4000 {
                msg_text.chars().take(4000).collect()
            } else {
                msg_text
            };
            msgs.push(json!({ "role": role, "text": capped, "at": at }));
            if msgs.len() >= MAX_MESSAGES {
                break;
            }
        }
    }
    msgs.reverse();
    msgs
}

#[allow(dead_code)]
fn _touch_system_time(_: SystemTime) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_conversation_messages_reverse_scan_matches_last_30_in_order() {
        let dir = std::env::temp_dir().join(format!("pb-sess-rev-{}", pb_config::new_token()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("transcript.jsonl");
        let mut lines = String::new();
        for i in 0..60 {
            let role = if i % 2 == 0 { "user" } else { "assistant" };
            // Mix non-message noise records between messages
            lines.push_str(&format!("{{\"type\":\"progress\",\"step\":{i}}}\n"));
            lines.push_str(&format!(
                "{{\"type\":\"{role}\",\"timestamp\":\"2026-01-01T00:00:{:02}Z\",\"message\":{{\"content\":\"msg-{i}\"}}}}\n",
                i % 60
            ));
        }
        fs::write(&file, lines).unwrap();
        let msgs = read_conversation_messages(&file);
        assert_eq!(msgs.len(), 30);
        for (idx, m) in msgs.iter().enumerate() {
            let orig = 30 + idx;
            let expected_role = if orig % 2 == 0 { "user" } else { "assistant" };
            assert_eq!(m["role"], expected_role);
            assert_eq!(m["text"], format!("msg-{orig}"));
        }
        let _ = fs::remove_dir_all(dir);
    }
}
