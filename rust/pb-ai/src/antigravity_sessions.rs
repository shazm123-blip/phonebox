//! Antigravity conversation scanner (`agent/PhoneBox.Agent/SessionMonitor.Antigravity.cs`).
//!
//! Reads recent user conversations from `~/.gemini/antigravity/brain` and
//! `~/.gemini/antigravity-cli/brain`:
//! - Skips subagent transcripts (`SYSTEM_MESSAGE`) and archived chats (`annotations/*.pbtxt`)
//! - Incrementally tails `transcript.jsonl` by byte offset (bounded to 2 MiB per read)
//! - Never retains prompts, replies, thinking, or tool arguments; titles require `shareSessionTitles`

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::sessions::{AgentSession, clean_title};
use crate::time_util::{now_epoch_ms, parse_iso_ms, system_time_to_epoch_ms};

const AGY_DISCOVERY_TTL: Duration = Duration::from_secs(30);
const AGY_CLI_PROJECT_MAP_TTL: Duration = Duration::from_secs(60);
const AGY_CUTOFF_MS: i64 = 3 * 3600 * 1000;
const AGY_BUSY_WINDOW_MS: i64 = 3 * 60 * 1000;
const AGY_MAX_SESSIONS: usize = 50;
const AGY_MAX_HEADER_BYTES: usize = 1024 * 1024;
const AGY_MAX_ANNOTATION_BYTES: usize = 64 * 1024;
const AGY_MAX_CLI_HISTORY_BYTES: u64 = 256 * 1024;
const AGY_MAX_READ_BYTES: u64 = 2 * 1024 * 1024;
const AGY_MAX_PROJECT_CHARS: usize = 100;
const AGY_MAX_META_CHARS: usize = 80;
const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

#[derive(Debug, Clone)]
struct AgyCandidate {
    transcript_path: PathBuf,
    root_path: PathBuf,
    conv_id: String,
    is_cli: bool,
}

#[derive(Debug, Clone)]
struct AgyHeader {
    is_user: bool,
    started_at_ms: Option<i64>,
}

#[derive(Debug, Clone)]
struct AgyAnnotation {
    mtime_ms: i64,
    len: u64,
    titles_enabled: bool,
    archived: bool,
    title: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct AgyDetails {
    model: Option<String>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cached_input_tokens: Option<i64>,
    last_activity_at: Option<i64>,
    turn_started_at: Option<i64>,
    in_flight: bool,
    outcome: Option<String>,
    last_tool: Option<String>,
    read_offset: u64,
    tokens_complete: bool,
    has_prior_chunks: bool,
}

#[derive(Debug, Clone)]
struct AgyDetailsCache {
    mtime_ms: i64,
    len: u64,
    details: AgyDetails,
}

#[derive(Default)]
pub struct AntigravitySessionCache {
    discovery_home: Option<PathBuf>,
    next_discovery: Option<Instant>,
    candidates: Vec<AgyCandidate>,
    headers: HashMap<PathBuf, AgyHeader>,
    truncated: HashMap<PathBuf, bool>,
    annotations: HashMap<PathBuf, AgyAnnotation>,
    details: HashMap<PathBuf, AgyDetailsCache>,
    cli_history_path: Option<PathBuf>,
    cli_history_mtime_ms: i64,
    cli_history_len: Option<u64>,
    next_cli_project_map: Option<Instant>,
    cli_projects: Option<HashMap<String, String>>,
}

impl AntigravitySessionCache {
    pub fn clear(&mut self) {
        self.discovery_home = None;
        self.next_discovery = None;
        self.candidates.clear();
        self.headers.clear();
        self.truncated.clear();
        self.annotations.clear();
        self.details.clear();
        self.cli_history_path = None;
        self.cli_history_mtime_ms = 0;
        self.cli_history_len = None;
        self.next_cli_project_map = None;
        self.cli_projects = None;
    }

    pub fn read_into(&mut self, home: &Path, share_titles: bool, out: &mut Vec<AgentSession>) {
        if self.discovery_home.as_deref() != Some(home) {
            self.clear();
            self.discovery_home = Some(home.to_path_buf());
        }

        let app_root = home.join(".gemini").join("antigravity");
        let cli_root = home.join(".gemini").join("antigravity-cli");
        if !app_root.is_dir() && !cli_root.is_dir() {
            return;
        }

        let now_ms = now_epoch_ms();
        let cutoff_ms = now_ms - AGY_CUTOFF_MS;
        let now_inst = Instant::now();

        if self.next_discovery.is_none_or(|t| now_inst >= t) {
            let mut found = Vec::new();
            collect_candidates(&app_root, false, cutoff_ms, &mut found);
            collect_candidates(&cli_root, true, cutoff_ms, &mut found);
            found.sort_by_key(|(mtime, _)| std::cmp::Reverse(*mtime));
            self.candidates = found.into_iter().map(|(_, c)| c).collect();
            self.next_discovery = Some(now_inst + AGY_DISCOVERY_TTL);
        }

        let candidates = self.candidates.clone();
        let mut cli_projects: Option<HashMap<String, String>> = None;
        let mut active_paths: HashSet<PathBuf> = HashSet::new();
        let mut active_annotations: HashSet<PathBuf> = HashSet::new();
        let mut seen_ids: HashSet<String> = HashSet::new();
        let mut emitted: Vec<AgentSession> = Vec::new();

        for cand in candidates {
            let Ok(meta) = fs::metadata(&cand.transcript_path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let file_write_ms = meta.modified().map(system_time_to_epoch_ms).unwrap_or(0);
            if file_write_ms <= cutoff_ms {
                continue;
            }
            let file_len = meta.len();
            active_paths.insert(cand.transcript_path.clone());

            let chunk0_path = cand
                .transcript_path
                .parent()
                .map(|p| p.join("chunks").join("transcript").join("00000000.jsonl"));
            let has_prior_chunks = match chunk0_path.as_deref() {
                Some(cp) if cp.is_file() => self.transcript_starts_later(&cand.transcript_path, cp),
                _ => false,
            };
            let header_path = if has_prior_chunks {
                chunk0_path.as_deref().unwrap_or(&cand.transcript_path)
            } else {
                &cand.transcript_path
            };
            let Some(header) = self.read_header_cached(&cand.transcript_path, header_path) else {
                continue;
            };
            if !header.is_user {
                continue;
            }

            let ann_path = cand
                .root_path
                .join("annotations")
                .join(format!("{}.pbtxt", cand.conv_id));
            if ann_path.is_file() {
                active_annotations.insert(ann_path.clone());
            }
            let ann = self.read_annotation_cached(&ann_path, share_titles);
            if ann.archived {
                continue;
            }

            let details = self.read_details_cached(
                &cand.transcript_path,
                file_write_ms,
                file_len,
                has_prior_chunks,
            );

            let mut project = "Antigravity".to_string();
            if cand.is_cli {
                let map = cli_projects
                    .get_or_insert_with(|| self.read_cli_projects(&cli_root, now_inst));
                if let Some(mapped) = map.get(&cand.conv_id)
                    && !mapped.is_empty()
                {
                    project = mapped.clone();
                }
            }

            let title = if share_titles {
                ann.title
                    .filter(|t| !t.is_empty() && t != &project)
            } else {
                None
            };
            let created_ms = meta
                .created()
                .ok()
                .map(system_time_to_epoch_ms)
                .unwrap_or(file_write_ms);
            let started_at = header.started_at_ms.unwrap_or(created_ms);
            let since = started_at.max(details.last_activity_at.unwrap_or(file_write_ms));
            let age_ms = now_ms.saturating_sub(file_write_ms);
            let status = if details.in_flight && age_ms < AGY_BUSY_WINDOW_MS {
                "busy"
            } else {
                "idle"
            };
            let short_id: String = cand.conv_id.chars().take(4).collect();

            let has_tokens = details.tokens_complete
                && (details.input_tokens.is_some()
                    || details.output_tokens.is_some()
                    || details.cached_input_tokens.is_some());
            let input = has_tokens.then(|| details.input_tokens.unwrap_or(0));
            let output = has_tokens.then(|| details.output_tokens.unwrap_or(0));
            let cached = has_tokens.then(|| details.cached_input_tokens.unwrap_or(0));
            let total = has_tokens.then(|| {
                input.unwrap_or(0) + output.unwrap_or(0) + cached.unwrap_or(0)
            });

            if seen_ids.insert(cand.conv_id.clone()) {
                emitted.push(AgentSession {
                    id: format!("antigravity:{}", cand.conv_id),
                    tool: "antigravity".to_string(),
                    name: format!("{}-{short_id}", project.to_lowercase()),
                    project,
                    status: status.to_string(),
                    waiting_for: None,
                    since,
                    started_at,
                    pid: None,
                    model: details.model,
                    effort: None,
                    total_tokens: total,
                    input_tokens: input,
                    output_tokens: output,
                    cached_input_tokens: cached,
                    reasoning_tokens: None,
                    last_input_tokens: None,
                    context_window: None,
                    turn_started_at: if status == "busy" {
                        details.turn_started_at
                    } else {
                        None
                    },
                    outcome: if status == "busy" {
                        None
                    } else {
                        details.outcome
                    },
                    last_tool: details.last_tool,
                    title,
                    heartbeat: None,
                    recent: None,
                    codex_completed_at: None,
                    untitled_name: None,
                    activity: None,
                    activity_id: None,
                });
            }
        }

        self.details.retain(|k, _| active_paths.contains(k));
        self.headers.retain(|k, _| active_paths.contains(k));
        self.truncated.retain(|k, _| active_paths.contains(k));
        self.annotations.retain(|k, _| active_annotations.contains(k));

        emitted.sort_by_key(|s| std::cmp::Reverse(s.since));
        out.extend(emitted.into_iter().take(AGY_MAX_SESSIONS));
    }

    fn transcript_starts_later(&mut self, transcript_path: &Path, chunk0_path: &Path) -> bool {
        if let Some(&known) = self.truncated.get(transcript_path) {
            return known;
        }
        let Some(a) = read_first_line(transcript_path) else {
            return true;
        };
        let Some(b) = read_first_line(chunk0_path) else {
            return true;
        };
        let later = a != b;
        self.truncated.insert(transcript_path.to_path_buf(), later);
        later
    }

    fn read_header_cached(&mut self, cache_key: &Path, header_path: &Path) -> Option<AgyHeader> {
        if let Some(cached) = self.headers.get(cache_key) {
            return Some(cached.clone());
        }
        let parsed = read_header(header_path)?;
        self.headers.insert(cache_key.to_path_buf(), parsed.clone());
        Some(parsed)
    }

    fn read_annotation_cached(&mut self, ann_path: &Path, share_titles: bool) -> AgyAnnotation {
        let Ok(meta) = fs::metadata(ann_path) else {
            return AgyAnnotation {
                mtime_ms: 0,
                len: 0,
                titles_enabled: share_titles,
                archived: false,
                title: None,
            };
        };
        if !meta.is_file() {
            return AgyAnnotation {
                mtime_ms: 0,
                len: 0,
                titles_enabled: share_titles,
                archived: false,
                title: None,
            };
        }
        let mtime_ms = meta.modified().map(system_time_to_epoch_ms).unwrap_or(0);
        let len = meta.len();
        if let Some(cached) = self.annotations.get(ann_path)
            && cached.mtime_ms == mtime_ms
            && cached.len == len
            && (cached.titles_enabled || !share_titles)
        {
            let mut out = cached.clone();
            if !share_titles {
                out.title = None;
            }
            return out;
        }

        let (archived, title) = read_annotation_file(ann_path, share_titles);
        let entry = AgyAnnotation {
            mtime_ms,
            len,
            titles_enabled: share_titles,
            archived,
            title: if share_titles { title } else { None },
        };
        self.annotations
            .insert(ann_path.to_path_buf(), entry.clone());
        entry
    }

    fn read_cli_projects(&mut self, cli_root: &Path, now_inst: Instant) -> HashMap<String, String> {
        let history_path = cli_root.join("history.jsonl");
        let Ok(meta) = fs::metadata(&history_path) else {
            return HashMap::new();
        };
        if !meta.is_file() {
            return HashMap::new();
        }
        let mtime_ms = meta.modified().map(system_time_to_epoch_ms).unwrap_or(0);
        let len = meta.len();
        if let Some(ref cached) = self.cli_projects
            && self.cli_history_path.as_deref() == Some(&history_path)
            && self.next_cli_project_map.is_some_and(|t| now_inst < t)
            && self.cli_history_mtime_ms == mtime_ms
            && self.cli_history_len == Some(len)
        {
            return cached.clone();
        }

        let map = parse_cli_history_projects(&history_path);
        self.cli_history_path = Some(history_path);
        self.cli_history_mtime_ms = mtime_ms;
        self.cli_history_len = Some(len);
        self.next_cli_project_map = Some(now_inst + AGY_CLI_PROJECT_MAP_TTL);
        self.cli_projects = Some(map.clone());
        map
    }

    fn read_details_cached(
        &mut self,
        path: &Path,
        mtime_ms: i64,
        len: u64,
        has_prior_chunks: bool,
    ) -> AgyDetails {
        if let Some(cached) = self.details.get(path)
            && cached.mtime_ms == mtime_ms
            && cached.len == len
            && cached.details.has_prior_chunks == has_prior_chunks
        {
            return cached.details.clone();
        }

        let prev = self
            .details
            .get(path)
            .filter(|c| len > c.len && c.details.has_prior_chunks == has_prior_chunks)
            .map(|c| &c.details);
        let details = read_details(path, prev, has_prior_chunks);
        self.details.insert(
            path.to_path_buf(),
            AgyDetailsCache {
                mtime_ms,
                len,
                details: details.clone(),
            },
        );
        details
    }
}

fn collect_candidates(
    root: &Path,
    is_cli: bool,
    cutoff_ms: i64,
    dest: &mut Vec<(i64, AgyCandidate)>,
) {
    let brain_dir = root.join("brain");
    let Ok(entries) = fs::read_dir(&brain_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let conv_dir = entry.path();
        if !conv_dir.is_dir() {
            continue;
        }
        let Some(conv_id) = conv_dir.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if conv_id.trim().is_empty() || conv_id.starts_with('.') {
            continue;
        }
        let transcript_path = conv_dir
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        let Ok(meta) = fs::metadata(&transcript_path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let mtime_ms = meta.modified().map(system_time_to_epoch_ms).unwrap_or(0);
        if mtime_ms <= cutoff_ms {
            continue;
        }
        dest.push((
            mtime_ms,
            AgyCandidate {
                transcript_path,
                root_path: root.to_path_buf(),
                conv_id: conv_id.to_string(),
                is_cli,
            },
        ));
    }
}

fn read_first_line(path: &Path) -> Option<Vec<u8>> {
    let mut f = File::open(path).ok()?;
    let file_len = f.metadata().ok()?.len() as usize;
    if file_len == 0 {
        return None;
    }
    let mut buf = vec![0u8; file_len.min(64 * 1024).min(AGY_MAX_HEADER_BYTES)];
    let mut len = 0usize;
    loop {
        if len == buf.len() {
            if buf.len() >= AGY_MAX_HEADER_BYTES {
                return None;
            }
            let next = (buf.len() * 2).min(AGY_MAX_HEADER_BYTES);
            buf.resize(next, 0);
        }
        let n = f.read(&mut buf[len..]).ok()?;
        if n == 0 {
            return None;
        }
        if let Some(rel) = buf[len..len + n].iter().position(|&b| b == b'\n') {
            buf.truncate(len + rel);
            return Some(buf);
        }
        len += n;
    }
}

fn read_header(path: &Path) -> Option<AgyHeader> {
    let line = read_first_line(path)?;
    let slice = line.strip_prefix(UTF8_BOM).unwrap_or(&line);
    if slice.is_empty() {
        return None;
    }
    let root: Value = serde_json::from_slice(slice).ok()?;
    let is_user = root.get("type").and_then(Value::as_str) == Some("USER_INPUT")
        || root.get("source").and_then(Value::as_str) == Some("USER_EXPLICIT");
    let started_at_ms = root
        .get("created_at")
        .and_then(Value::as_str)
        .and_then(parse_iso_ms);
    Some(AgyHeader {
        is_user,
        started_at_ms,
    })
}

fn read_annotation_file(path: &Path, read_title: bool) -> (bool, Option<String>) {
    let Ok(mut f) = File::open(path) else {
        return (false, None);
    };
    let Ok(meta) = f.metadata() else {
        return (false, None);
    };
    let to_read = (meta.len() as usize).min(AGY_MAX_ANNOTATION_BYTES);
    if to_read == 0 {
        return (false, None);
    }
    let mut buf = vec![0u8; to_read];
    let mut read = 0usize;
    while read < to_read {
        match f.read(&mut buf[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&buf[..read]);
    parse_pbtxt_annotation(&text, read_title)
}

/// Scans top-level protobuf text fields while skipping comments, quoted strings, and nested messages
/// so text such as `"archived:true"` inside a title cannot hide a conversation.
pub fn parse_pbtxt_annotation(raw_text: &str, read_title: bool) -> (bool, Option<String>) {
    let text = raw_text.strip_prefix('\u{FEFF}').unwrap_or(raw_text);
    let chars: Vec<char> = text.chars().collect();
    let mut archived = false;
    let mut title: Option<String> = None;
    let mut depth = 0usize;
    let mut i = 0usize;

    while i < chars.len() {
        skip_ws_and_comments(&chars, &mut i);
        if i >= chars.len() {
            break;
        }
        let c = chars[i];
        if c == '{' {
            depth += 1;
            i += 1;
            continue;
        }
        if c == '}' {
            depth = depth.saturating_sub(1);
            i += 1;
            continue;
        }
        if c == '"' || c == '\'' {
            let _ = read_pbtxt_quoted(&chars, &mut i, false);
            continue;
        }

        if depth == 0 && (c.is_alphabetic() || c == '_') {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let key: String = chars[start..i].iter().collect();
            skip_ws_and_comments(&chars, &mut i);
            if i < chars.len() && chars[i] == ':' {
                i += 1;
                skip_ws_and_comments(&chars, &mut i);
                if i < chars.len() && chars[i] == '{' {
                    depth += 1;
                    i += 1;
                } else if key == "archived" && i < chars.len() {
                    let vstart = i;
                    while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                        i += 1;
                    }
                    let val: String = chars[vstart..i].iter().collect();
                    if val.eq_ignore_ascii_case("true") || val == "1" {
                        archived = true;
                    } else if val.eq_ignore_ascii_case("false") || val == "0" {
                        archived = false;
                    }
                } else if key == "title" && i < chars.len() && (chars[i] == '"' || chars[i] == '\'')
                {
                    let mut combined = String::new();
                    while i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                        if let Some(part) = read_pbtxt_quoted(&chars, &mut i, read_title)
                            && read_title
                        {
                            combined.push_str(&part);
                        }
                        skip_ws_and_comments(&chars, &mut i);
                    }
                    if read_title
                        && let Some(clean) = sanitize_title(&combined)
                    {
                        title = Some(clean);
                    }
                }
            }
            continue;
        }
        i += 1;
    }

    (archived, title)
}

fn skip_ws_and_comments(chars: &[char], idx: &mut usize) {
    while *idx < chars.len() {
        if chars[*idx].is_whitespace() {
            *idx += 1;
        } else if chars[*idx] == '#' {
            while *idx < chars.len() && chars[*idx] != '\n' {
                *idx += 1;
            }
        } else {
            break;
        }
    }
}

fn read_pbtxt_quoted(chars: &[char], idx: &mut usize, decode: bool) -> Option<String> {
    let quote = chars[*idx];
    *idx += 1;
    let mut bytes = Vec::new();
    while *idx < chars.len() {
        let ch = chars[*idx];
        *idx += 1;
        if ch == quote {
            return decode.then(|| String::from_utf8_lossy(&bytes).into_owned());
        }
        if ch == '\\' && *idx < chars.len() {
            let esc = chars[*idx];
            *idx += 1;
            if !decode {
                match esc {
                    'x' | 'X' => advance_hex(chars, idx, 2),
                    '0'..='7' => advance_octal(chars, idx, 2),
                    'u' => advance_hex(chars, idx, 4),
                    'U' => advance_hex(chars, idx, 8),
                    _ => {}
                }
                continue;
            }
            match esc {
                'a' => bytes.push(0x07),
                'b' => bytes.push(0x08),
                'f' => bytes.push(0x0C),
                'n' => bytes.push(b'\n'),
                'r' => bytes.push(b'\r'),
                't' => bytes.push(b'\t'),
                'v' => bytes.push(0x0B),
                '\\' => bytes.push(b'\\'),
                '\'' => bytes.push(b'\''),
                '"' => bytes.push(b'"'),
                'x' | 'X' => {
                    let (val, _) = read_hex_val(chars, idx, 2);
                    bytes.push(val as u8);
                }
                '0'..='7' => {
                    let mut val = (esc as u32) - ('0' as u32);
                    for _ in 0..2 {
                        if *idx < chars.len() && ('0'..='7').contains(&chars[*idx]) {
                            val = (val << 3) | ((chars[*idx] as u32) - ('0' as u32));
                            *idx += 1;
                        } else {
                            break;
                        }
                    }
                    bytes.push(val as u8);
                }
                'u' | 'U' => {
                    let max_digits = if esc == 'u' { 4 } else { 8 };
                    let (val, count) = read_hex_val(chars, idx, max_digits);
                    if count > 0
                        && let Some(c) = char::from_u32(val)
                    {
                        let mut tmp = [0u8; 4];
                        bytes.extend_from_slice(c.encode_utf8(&mut tmp).as_bytes());
                    }
                }
                other => {
                    let mut tmp = [0u8; 4];
                    bytes.extend_from_slice(other.encode_utf8(&mut tmp).as_bytes());
                }
            }
            continue;
        }
        if decode {
            let mut tmp = [0u8; 4];
            bytes.extend_from_slice(ch.encode_utf8(&mut tmp).as_bytes());
        }
    }
    decode.then(|| String::from_utf8_lossy(&bytes).into_owned())
}

fn advance_hex(chars: &[char], idx: &mut usize, max_digits: usize) {
    for _ in 0..max_digits {
        if *idx < chars.len() && chars[*idx].is_ascii_hexdigit() {
            *idx += 1;
        } else {
            break;
        }
    }
}

fn advance_octal(chars: &[char], idx: &mut usize, max_digits: usize) {
    for _ in 0..max_digits {
        if *idx < chars.len() && ('0'..='7').contains(&chars[*idx]) {
            *idx += 1;
        } else {
            break;
        }
    }
}

fn read_hex_val(chars: &[char], idx: &mut usize, max_digits: usize) -> (u32, usize) {
    let mut val = 0u32;
    let mut count = 0usize;
    while count < max_digits && *idx < chars.len() {
        if let Some(d) = chars[*idx].to_digit(16) {
            val = (val << 4) | d;
            *idx += 1;
            count += 1;
        } else {
            break;
        }
    }
    (val, count)
}

fn parse_cli_history_projects(path: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(mut f) = File::open(path) else {
        return map;
    };
    let Ok(meta) = f.metadata() else {
        return map;
    };
    let len = meta.len();
    let take = len.min(AGY_MAX_CLI_HISTORY_BYTES) as usize;
    if take == 0 {
        return map;
    }
    let start = len - (take as u64);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return map;
    }
    let mut buf = vec![0u8; take];
    let mut read = 0usize;
    while read < take {
        match f.read(&mut buf[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(_) => break,
        }
    }
    let slice = &buf[..read];
    let mut pos = 0usize;
    if start > 0 {
        pos = match slice.iter().position(|&b| b == b'\n') {
            Some(nl) => nl + 1,
            None => read,
        };
    }
    while pos < read {
        let nl = slice[pos..].iter().position(|&b| b == b'\n').map(|r| pos + r);
        let end = nl.unwrap_or(read);
        if end > pos {
            let mut line = &slice[pos..end];
            if pos == 0 && start == 0 {
                line = line.strip_prefix(UTF8_BOM).unwrap_or(line);
            }
            if let Ok(root) = serde_json::from_slice::<Value>(line)
                && let Some(conv_id) = root
                    .get("conversationId")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                && let Some(workspace) = root
                    .get("workspace")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            {
                let norm = workspace.replace('\\', "/");
                let trimmed = norm.trim_end_matches('/');
                if let Some(base) = Path::new(trimmed).file_name().and_then(|s| s.to_str())
                    && let Some(clean) = sanitize_label(base, AGY_MAX_PROJECT_CHARS)
                {
                    map.insert(conv_id.to_string(), clean);
                }
            }
        }
        match nl {
            Some(n) => pos = n + 1,
            None => break,
        }
    }
    map
}

fn read_details(path: &Path, previous: Option<&AgyDetails>, has_prior_chunks: bool) -> AgyDetails {
    let Ok(mut f) = File::open(path) else {
        return previous.cloned().unwrap_or_default();
    };
    let Ok(meta) = f.metadata() else {
        return previous.cloned().unwrap_or_default();
    };
    let len = meta.len();
    let mut start = previous.map_or(0, |p| p.read_offset.min(len));
    let mut remaining = len.saturating_sub(start);
    let mut jumped = false;
    if remaining > AGY_MAX_READ_BYTES {
        start = len - AGY_MAX_READ_BYTES;
        remaining = AGY_MAX_READ_BYTES;
        jumped = true;
    }

    if f.seek(SeekFrom::Start(start)).is_err() {
        return previous.cloned().unwrap_or_default();
    }
    let mut buf = vec![0u8; remaining as usize];
    let mut read = 0usize;
    while read < buf.len() {
        match f.read(&mut buf[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(_) => break,
        }
    }

    let mut model = previous.and_then(|p| p.model.clone());
    let mut input_tokens = previous.and_then(|p| p.input_tokens);
    let mut output_tokens = previous.and_then(|p| p.output_tokens);
    let mut cached_input_tokens = previous.and_then(|p| p.cached_input_tokens);
    let mut last_activity_at = previous.and_then(|p| p.last_activity_at);
    let mut turn_started_at = previous.and_then(|p| p.turn_started_at);
    let mut in_flight = previous.is_some_and(|p| p.in_flight);
    let mut outcome = previous.and_then(|p| p.outcome.clone());
    let mut last_tool = previous.and_then(|p| p.last_tool.clone());
    let tokens_complete =
        !has_prior_chunks && !jumped && previous.map_or(start == 0, |p| p.tokens_complete);
    if !tokens_complete {
        input_tokens = None;
        output_tokens = None;
        cached_input_tokens = None;
    }

    if read == 0 {
        return AgyDetails {
            model,
            input_tokens,
            output_tokens,
            cached_input_tokens,
            last_activity_at,
            turn_started_at,
            in_flight,
            outcome,
            last_tool,
            read_offset: start,
            tokens_complete,
            has_prior_chunks,
        };
    }

    let data = &buf[..read];
    let Some(last_nl) = data.iter().rposition(|&b| b == b'\n') else {
        return AgyDetails {
            model,
            input_tokens,
            output_tokens,
            cached_input_tokens,
            last_activity_at,
            turn_started_at,
            in_flight: true,
            outcome: None,
            last_tool,
            read_offset: start,
            tokens_complete,
            has_prior_chunks,
        };
    };

    let mut parse_from = 0usize;
    if jumped && start > 0 {
        if let Some(first_nl) = data[..=last_nl].iter().position(|&b| b == b'\n') {
            parse_from = first_nl + 1;
        }
    }

    let has_trailing_partial = last_nl < read - 1;
    let mut parsed_any = false;
    let mut pos = parse_from;
    while pos <= last_nl {
        let nl = data[pos..=last_nl]
            .iter()
            .position(|&b| b == b'\n')
            .map(|r| pos + r);
        let end = nl.unwrap_or(last_nl + 1);
        if end > pos {
            let mut slice = &data[pos..end];
            if pos == 0 && start == 0 {
                slice = slice.strip_prefix(UTF8_BOM).unwrap_or(slice);
            }
            if !slice.is_empty()
                && let Ok(rec) = serde_json::from_slice::<Value>(slice)
            {
                parsed_any = true;
                let rtype = rec.get("type").and_then(Value::as_str);
                let ts = rec
                    .get("created_at")
                    .and_then(Value::as_str)
                    .and_then(parse_iso_ms);

                match rtype {
                    Some("USER_INPUT") => {
                        in_flight = true;
                        outcome = None;
                        if let Some(t) = ts {
                            turn_started_at = Some(t);
                            last_activity_at = Some(t);
                        }
                    }
                    Some("PLANNER_RESPONSE") => {
                        if let Some(m) = rec
                            .get("model")
                            .and_then(Value::as_str)
                            .and_then(|s| sanitize_label(s, AGY_MAX_META_CHARS))
                        {
                            model = Some(m);
                        }
                        let mut has_tool_calls = false;
                        if let Some(tcs) = rec.get("tool_calls").and_then(Value::as_array)
                            && !tcs.is_empty()
                        {
                            has_tool_calls = true;
                            for tc in tcs {
                                if let Some(tn) = tc
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .and_then(|s| sanitize_label(s, AGY_MAX_META_CHARS))
                                {
                                    last_tool = Some(tn);
                                }
                            }
                        }

                        if tokens_complete {
                            let inp = rec.get("input_tokens").and_then(Value::as_i64);
                            let outp = rec.get("output_tokens").and_then(Value::as_i64);
                            let cache = rec.get("cache_read_tokens").and_then(Value::as_i64);
                            if inp.is_some() || outp.is_some() || cache.is_some() {
                                input_tokens =
                                    Some(input_tokens.unwrap_or(0) + inp.unwrap_or(0));
                                output_tokens =
                                    Some(output_tokens.unwrap_or(0) + outp.unwrap_or(0));
                                cached_input_tokens =
                                    Some(cached_input_tokens.unwrap_or(0) + cache.unwrap_or(0));
                            }
                        }

                        let step_status = rec.get("status").and_then(Value::as_str);
                        if step_status == Some("ERROR") {
                            in_flight = false;
                            outcome = Some("failed".to_string());
                        } else if step_status == Some("RUNNING") || has_tool_calls {
                            in_flight = true;
                            outcome = None;
                        } else {
                            in_flight = false;
                            outcome = Some("completed".to_string());
                        }
                        if let Some(t) = ts {
                            last_activity_at = Some(t);
                        }
                    }
                    Some("ERROR_MESSAGE") => {
                        in_flight = false;
                        outcome = Some("failed".to_string());
                        if let Some(t) = ts {
                            last_activity_at = Some(t);
                        }
                    }
                    _ => {
                        if let Some(t) = ts {
                            last_activity_at = Some(t);
                        }
                    }
                }
            }
        }
        match nl {
            Some(n) => pos = n + 1,
            None => break,
        }
    }

    if has_trailing_partial || (jumped && !parsed_any) {
        in_flight = true;
        outcome = None;
    }

    AgyDetails {
        model,
        input_tokens,
        output_tokens,
        cached_input_tokens,
        last_activity_at,
        turn_started_at,
        in_flight,
        outcome,
        last_tool,
        read_offset: start + (last_nl as u64) + 1,
        tokens_complete,
        has_prior_chunks,
    }
}

fn is_disallowed_format_char(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch as u32,
            0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFEFF
        )
}

fn sanitize_label(raw: &str, max_chars: usize) -> Option<String> {
    if raw.trim().is_empty() {
        return None;
    }
    if raw.chars().any(is_disallowed_format_char) {
        return None;
    }
    let trimmed = raw.trim();
    if trimmed.chars().count() > max_chars {
        Some(trimmed.chars().take(max_chars).collect())
    } else {
        Some(trimmed.to_string())
    }
}

fn sanitize_title(raw: &str) -> Option<String> {
    if raw.trim().is_empty() {
        return None;
    }
    let cleaned: String = raw
        .chars()
        .filter(|&c| !is_disallowed_format_char(c))
        .take(232)
        .collect();
    clean_title(Some(&cleaned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbtxt_skips_archived_inside_title_and_decodes_utf8_escapes() {
        let pb = r#"
# comment
metadata { archived: true }
title: "Fix archived:true \344\270\255\346\226\207" " \u2728"
archived: false
"#;
        let (archived, title) = parse_pbtxt_annotation(pb, true);
        assert!(!archived);
        assert_eq!(title.as_deref(), Some("Fix archived:true 中文 ✨"));

        let (_, no_title) = parse_pbtxt_annotation(pb, false);
        assert_eq!(no_title, None);

        let (archived2, _) = parse_pbtxt_annotation("archived: true\ntitle: \"x\"\n", true);
        assert!(archived2);
    }

    #[test]
    fn reads_user_conversation_skips_subagents_and_archived_and_respects_title_flag() {
        let dir = std::env::temp_dir().join(format!(
            "pb-agy-sess-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let cli_root = dir.join(".gemini").join("antigravity-cli");
        let user_logs = cli_root
            .join("brain")
            .join("abcd1234-user")
            .join(".system_generated")
            .join("logs");
        let sub_logs = cli_root
            .join("brain")
            .join("ef567890-sub")
            .join(".system_generated")
            .join("logs");
        let arch_logs = cli_root
            .join("brain")
            .join("99990000-arch")
            .join(".system_generated")
            .join("logs");
        fs::create_dir_all(&user_logs).unwrap();
        fs::create_dir_all(&sub_logs).unwrap();
        fs::create_dir_all(&arch_logs).unwrap();
        fs::create_dir_all(cli_root.join("annotations")).unwrap();

        fs::write(
            cli_root.join("history.jsonl"),
            "{\"conversationId\":\"abcd1234-user\",\"workspace\":\"/Volumes/Project/PhoneBox\"}\n",
        )
        .unwrap();
        fs::write(
            cli_root.join("annotations").join("abcd1234-user.pbtxt"),
            "title: \"PhoneBox iOS SSE\"\narchived: false\n",
        )
        .unwrap();
        fs::write(
            cli_root.join("annotations").join("99990000-arch.pbtxt"),
            "title: \"Old chat\"\narchived: true\n",
        )
        .unwrap();

        let transcript = concat!(
            "{\"type\":\"USER_INPUT\",\"source\":\"USER_EXPLICIT\",\"created_at\":\"2026-12-12T05:30:00Z\"}\n",
            "{\"type\":\"PLANNER_RESPONSE\",\"model\":\"gemini-4-neon\",\"status\":\"RUNNING\",\"tool_calls\":[{\"name\":\"run_command\"}],\"input_tokens\":1000,\"output_tokens\":250,\"cache_read_tokens\":500,\"created_at\":\"2026-12-12T05:30:05Z\"}\n"
        );
        fs::write(user_logs.join("transcript.jsonl"), transcript).unwrap();
        fs::write(
            sub_logs.join("transcript.jsonl"),
            "{\"type\":\"SYSTEM_MESSAGE\",\"source\":\"SYSTEM\",\"created_at\":\"2026-12-12T05:30:00Z\"}\n",
        )
        .unwrap();
        fs::write(
            arch_logs.join("transcript.jsonl"),
            "{\"type\":\"USER_INPUT\",\"source\":\"USER_EXPLICIT\",\"created_at\":\"2026-12-12T05:30:00Z\"}\n",
        )
        .unwrap();

        let mut cache = AntigravitySessionCache::default();
        let mut without_titles = Vec::new();
        cache.read_into(&dir, false, &mut without_titles);
        assert_eq!(without_titles.len(), 1);
        let s = &without_titles[0];
        assert_eq!(s.id, "antigravity:abcd1234-user");
        assert_eq!(s.tool, "antigravity");
        assert_eq!(s.project, "PhoneBox");
        assert_eq!(s.name, "phonebox-abcd");
        assert_eq!(s.status, "busy");
        assert_eq!(s.model.as_deref(), Some("gemini-4-neon"));
        assert_eq!(s.last_tool.as_deref(), Some("run_command"));
        assert_eq!(s.total_tokens, Some(1750));
        assert_eq!(s.title, None);

        // Enabling titles reads annotation title cleanly
        let mut with_titles = Vec::new();
        cache.read_into(&dir, true, &mut with_titles);
        assert_eq!(with_titles.len(), 1);
        assert_eq!(with_titles[0].title.as_deref(), Some("PhoneBox iOS SSE"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_monitor_honors_antigravity_config_toggle_and_title_gate() {
        let dir = std::env::temp_dir().join(format!(
            "pb-agy-mon-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let cli_root = dir.join(".gemini").join("antigravity-cli");
        let logs = cli_root
            .join("brain")
            .join("11223344-chat")
            .join(".system_generated")
            .join("logs");
        fs::create_dir_all(&logs).unwrap();
        fs::create_dir_all(cli_root.join("annotations")).unwrap();
        fs::write(
            cli_root.join("annotations").join("11223344-chat.pbtxt"),
            "title: \"Secret Session Title\"\narchived: false\n",
        )
        .unwrap();
        fs::write(
            logs.join("transcript.jsonl"),
            "{\"type\":\"USER_INPUT\",\"source\":\"USER_EXPLICIT\",\"created_at\":\"2026-12-12T05:30:00Z\"}\n",
        )
        .unwrap();

        let cfg_path = dir.join("config.json");
        fs::write(
            &cfg_path,
            r#"{"antigravity":{"sessions":false,"shareSessionTitles":false}}"#,
        )
        .unwrap();
        let cfg = std::sync::Arc::new(pb_config::ConfigStore::new(cfg_path));
        let mon = crate::sessions::SessionMonitor::with_paths(
            std::sync::Arc::clone(&cfg),
            dir.clone(),
            dir.join("codex-empty"),
        );

        // Disabled by default -> no Antigravity sessions
        assert!(mon.snapshot().iter().all(|s| s.tool != "antigravity"));

        // Enable sessions while keeping shareSessionTitles=false
        let (_, ver) = cfg.get_live();
        cfg.save_settings(
            r#"{"antigravity":{"sessions":true,"shareSessionTitles":false}}"#,
            Some(ver),
            &[8765],
        )
        .unwrap();
        let rows = mon.snapshot();
        let agy: Vec<_> = rows.iter().filter(|s| s.tool == "antigravity").collect();
        assert_eq!(agy.len(), 1);
        assert_eq!(agy[0].id, "antigravity:11223344-chat");
        assert_eq!(agy[0].title, None);

        // Disable again -> immediately disappears
        let (_, ver2) = cfg.get_live();
        cfg.save_settings(
            r#"{"antigravity":{"sessions":false,"shareSessionTitles":false}}"#,
            Some(ver2),
            &[8765],
        )
        .unwrap();
        assert!(mon.snapshot().iter().all(|s| s.tool != "antigravity"));

        let _ = fs::remove_dir_all(&dir);
    }
}
