//! Claude Code activity hooks & Pet widget reaction tracker (`agent/PhoneBox.Agent/AiActivity.cs`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::hooks::{claude_settings_path, configure_claude_event, hook_curl_command, is_our_hook};
use crate::sessions::AgentSession;
use crate::time_util::now_epoch_ms;

pub const CLAUDE_ACTIVITY_ENDPOINT: &str = "/api/hooks/claude/activity";

const ACTIVITY_EVENTS: &[&str] = &[
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "UserPromptSubmit",
    "Stop",
];
const RESULT_MS: i64 = 4_000;
const STALE_MS: i64 = 600_000;
const ON_CACHE_TTL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct PetHookTarget {
    pub path: String,
    pub exists: bool,
    pub installed: bool,
}

fn home() -> PathBuf {
    pb_config::paths::home_dir()
}

fn parse_jsonc_object(path: &Path) -> Option<Map<String, Value>> {
    let text = fs::read_to_string(path).ok()?;
    let stripped = pb_config::jsonc::strip_jsonc(&text);
    let val: Value = serde_json::from_str(&stripped).ok()?;
    val.as_object().cloned()
}

fn has_activity_event(hooks: &Map<String, Value>, ev: &str) -> bool {
    hooks
        .get(ev)
        .and_then(Value::as_array)
        .is_some_and(|groups| {
            groups.iter().any(|g| {
                g.get("hooks")
                    .and_then(Value::as_array)
                    .is_some_and(|hs| hs.iter().any(|h| is_our_hook(h, CLAUDE_ACTIVITY_ENDPOINT)))
            })
        })
}

/// Exact port of `ClaudeHook.PetInstalled` (`AiActivity.cs:36-46`).
pub fn pet_installed(path: &Path) -> bool {
    let Some(root) = parse_jsonc_object(path) else {
        return false;
    };
    let Some(hooks) = root.get("hooks").and_then(Value::as_object) else {
        return false;
    };
    let any_ours = ACTIVITY_EVENTS
        .iter()
        .any(|ev| has_activity_event(hooks, ev));
    if !any_ours {
        return false;
    }
    ACTIVITY_EVENTS.iter().all(|ev| {
        hooks
            .get(*ev)
            .is_some_and(|v| !v.is_array() && !v.is_null())
            || has_activity_event(hooks, ev)
    })
}

/// Exact port of `ClaudeHook.PetTargets` (`ClaudeHook.cs:547-561`): main `~/.claude/settings.json`
/// plus unique `claude.extraCredentialDirs` (no WSL).
pub fn pet_targets(live_cfg: &Map<String, Value>) -> Vec<PetHookTarget> {
    let main = claude_settings_path();
    let main_dir = main.parent().unwrap_or_else(|| Path::new("/"));
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(
        main_dir
            .to_string_lossy()
            .trim_end_matches('/')
            .to_ascii_lowercase(),
    );

    let mut list = vec![PetHookTarget {
        path: main.to_string_lossy().into_owned(),
        exists: true,
        installed: pet_installed(&main),
    }];

    if let Some(extras) = live_cfg
        .get("claude")
        .and_then(|c| c.get("extraCredentialDirs"))
        .and_then(Value::as_array)
    {
        for item in extras {
            let Some(raw_path) = item
                .get("dir")
                .or_else(|| item.get("path"))
                .and_then(Value::as_str)
                .map(str::trim)
            else {
                continue;
            };
            if raw_path.is_empty() {
                continue;
            }
            let dir = if let Some(rest) = raw_path.strip_prefix("~/") {
                home().join(rest)
            } else {
                PathBuf::from(raw_path)
            };
            let abs = std::path::absolute(&dir).unwrap_or(dir);
            let key = abs
                .to_string_lossy()
                .trim_end_matches('/')
                .to_ascii_lowercase();
            if !seen.insert(key) {
                continue;
            }
            let p = abs.join("settings.json");
            let exists = abs.is_dir();
            let installed = exists && pet_installed(&p);
            list.push(PetHookTarget {
                path: p.to_string_lossy().into_owned(),
                exists,
                installed,
            });
        }
    }
    list
}

/// Exact port of `GET /api/pet/hook` (`AiActivity.cs:208-212`).
pub fn pet_status(live_cfg: &Map<String, Value>) -> Value {
    let targets = pet_targets(live_cfg);
    let installed_paths: Vec<&str> = targets
        .iter()
        .filter(|t| t.installed)
        .map(|t| t.path.as_str())
        .collect();
    json!({
        "installed": !installed_paths.is_empty(),
        "path": installed_paths.join(", "),
    })
}

/// Atomically installs or removes pet activity hooks in a single `settings.json` (`AiActivity.cs:61-91`).
pub fn configure_pet_file(install: bool, port: u16, path: &Path) -> Result<(), String> {
    let existing = match fs::read_to_string(path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    if !install && existing.as_deref().is_none_or(|t| t.trim().is_empty()) {
        return Ok(());
    }

    let mut root: Map<String, Value> = match &existing {
        Some(text) if !text.trim().is_empty() => {
            let stripped = pb_config::jsonc::strip_jsonc(text);
            let val: Value = serde_json::from_str(&stripped)
                .map_err(|e| format!("settings.json is invalid JSON: {e}"))?;
            val.as_object()
                .ok_or_else(|| "settings.json is not a JSON object".to_string())?
                .clone()
        }
        _ => Map::new(),
    };

    if let Some(h) = root.get("hooks")
        && !h.is_object()
        && !h.is_null()
    {
        return Err("\"hooks\" in settings.json is not a JSON object".to_string());
    }
    let mut hooks = root
        .get("hooks")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    // On uninstall, if none of the 5 events contain our activity hook, leave the file untouched (no write, no backup).
    if !install
        && !ACTIVITY_EVENTS
            .iter()
            .any(|ev| has_activity_event(&hooks, ev))
    {
        return Ok(());
    }

    if let Some(text) = &existing
        && !text.trim().is_empty()
    {
        let bak = PathBuf::from(format!("{}.phonebox.bak", path.display()));
        pb_config::paths::write_all_private(&bak, text.as_bytes()).map_err(|e| e.to_string())?;
    }

    let cmd = format!(
        "{} || exit 0",
        hook_curl_command(port, CLAUDE_ACTIVITY_ENDPOINT)
            .replace("--max-time 3600", "--max-time 3")
    );
    let hook_entry = json!({
        "type": "command",
        "command": cmd,
        "timeout": 10,
    });
    for ev in ACTIVITY_EVENTS {
        configure_claude_event(
            &mut hooks,
            ev,
            CLAUDE_ACTIVITY_ENDPOINT,
            install,
            hook_entry.clone(),
        );
    }

    if hooks.is_empty() {
        root.remove("hooks");
    } else {
        root.insert("hooks".to_string(), Value::Object(hooks));
    }

    let pretty = serde_json::to_string_pretty(&Value::Object(root)).map_err(|e| e.to_string())?;
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    pb_config::paths::write_all_private(&tmp, pretty.as_bytes()).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

pub fn pet_configure_all(
    install: bool,
    port: u16,
    live_cfg: &Map<String, Value>,
) -> Result<(), String> {
    let mut first_err = None;
    for t in pet_targets(live_cfg).into_iter().filter(|t| t.exists) {
        if let Err(e) = configure_pet_file(install, port, Path::new(&t.path))
            && first_err.is_none()
        {
            first_err = Some(e);
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

// ------------------------------------------------------------------ Runtime activity classification

fn is_reading_tool(tool: &str) -> bool {
    matches!(
        tool.to_ascii_lowercase().as_str(),
        "read" | "glob" | "grep" | "ls" | "notebookread"
    )
}

fn is_web_tool(tool: &str) -> bool {
    matches!(tool.to_ascii_lowercase().as_str(), "websearch" | "webfetch")
}

fn test_cmd_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"\b(pytest|py\.test|unittest|jest|vitest|mocha|cargo test|go test|dotnet test|npm (run )?test|yarn test|pnpm test|make test|rspec|phpunit|gradlew test)\b",
        )
        .expect("valid test cmd regex")
    })
}

fn failed_output_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b[1-9]\d*\s+(failed|failures?|errors?)\b|\b(failed|failures?|errors?)(:\s*|=)[1-9]|(?-i:\bFAIL(ED)?\b)|traceback|assertionerror|exit code [1-9]",
        )
        .expect("valid failed regex")
    })
}

fn extract_tool_response_text(v: Option<&Value>) -> String {
    let Some(val) = v else {
        return String::new();
    };
    match val {
        Value::String(s) => s.clone(),
        Value::Object(map) => map
            .values()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n"),
        other => other.to_string(),
    }
}

/// Exact port of `AiActivity.Decide` (`AiActivity.cs:105-133`).
pub fn decide(input: &Value) -> Option<&'static str> {
    let ev = input.get("hook_event_name").and_then(Value::as_str)?;
    let tool = input.get("tool_name").and_then(Value::as_str).unwrap_or("");
    let cmd = input
        .get("tool_input")
        .and_then(Value::as_object)
        .and_then(|m| m.get("command"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let is_test = tool == "Bash" && test_cmd_regex().is_match(cmd);

    match ev {
        "PreToolUse" => Some(if is_reading_tool(tool) {
            "reading"
        } else if is_web_tool(tool) {
            "searching"
        } else if is_test {
            "testing"
        } else {
            "working"
        }),
        "PostToolUseFailure" => Some(if is_test { "tests_fail" } else { "error" }),
        "PostToolUse" => {
            if is_test {
                let text = extract_tool_response_text(input.get("tool_response"));
                Some(if failed_output_regex().is_match(&text) {
                    "tests_fail"
                } else {
                    "tests_ok"
                })
            } else {
                Some("thinking")
            }
        }
        "UserPromptSubmit" => Some("thinking"),
        "Stop" => Some("done"),
        _ => None,
    }
}

#[derive(Debug, Clone)]
struct ActivityEntry {
    current: Option<&'static str>,
    current_at: i64,
    result: Option<&'static str>,
    result_at: i64,
}

pub struct AiActivityTracker {
    entries: Mutex<HashMap<String, ActivityEntry>>,
    on_cache: Mutex<(Option<Instant>, bool)>,
}

impl AiActivityTracker {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            entries: Mutex::new(HashMap::new()),
            on_cache: Mutex::new((None, false)),
        })
    }

    pub fn is_on(&self, config: &pb_config::ConfigStore) -> bool {
        {
            let g = self.on_cache.lock().unwrap_or_else(|e| e.into_inner());
            if g.0.is_some_and(|t| t.elapsed() < ON_CACHE_TTL) {
                return g.1;
            }
        }
        let (live, _) = config.get_cached();
        let on = pet_targets(&live).iter().any(|t| t.installed);
        let mut g = self.on_cache.lock().unwrap_or_else(|e| e.into_inner());
        *g = (Some(Instant::now()), on);
        on
    }

    pub fn forget(&self) {
        let mut g = self.on_cache.lock().unwrap_or_else(|e| e.into_inner());
        *g = (None, false);
    }

    pub fn clear(&self) {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    pub fn record(&self, input: &Value) {
        self.record_at(input, now_epoch_ms());
    }

    pub fn record_at(&self, input: &Value, now: i64) {
        let Some(sid) = input.get("session_id").and_then(Value::as_str) else {
            return;
        };
        if sid.is_empty() || sid.chars().count() > 200 {
            return;
        }
        let Some(val) = decide(input) else {
            return;
        };

        let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let old = map.get(sid).cloned();
        let next = if matches!(val, "tests_ok" | "tests_fail" | "error") {
            ActivityEntry {
                current: Some("thinking"),
                current_at: now,
                result: Some(val),
                result_at: now,
            }
        } else if val == "done" {
            ActivityEntry {
                current: None,
                current_at: now,
                result: old.as_ref().and_then(|o| o.result),
                result_at: old.as_ref().map_or(0, |o| o.result_at),
            }
        } else {
            ActivityEntry {
                current: Some(val),
                current_at: now,
                result: old.as_ref().and_then(|o| o.result),
                result_at: old.as_ref().map_or(0, |o| o.result_at),
            }
        };
        map.insert(sid.to_string(), next);
        if map.len() > 64 {
            map.retain(|_, e| (now - e.current_at.max(e.result_at)) <= STALE_MS);
        }
    }

    pub fn of(&self, session_id: &str, now: i64) -> (Option<&'static str>, Option<i64>) {
        let map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let Some(e) = map.get(session_id) else {
            return (None, None);
        };
        if let Some(res) = e.result
            && (now - e.result_at) < RESULT_MS
        {
            return (Some(res), Some(e.result_at));
        }
        if let Some(cur) = e.current
            && (now - e.current_at) < STALE_MS
        {
            return (Some(cur), None);
        }
        (None, None)
    }

    /// Annotates `claude:<sessionId>` rows in `sessions` with live `activity` and `activity_id`.
    pub fn annotate(&self, sessions: &mut [AgentSession], now: i64) {
        for s in sessions {
            if let Some(sid) = s.id.strip_prefix("claude:") {
                let (act, mark) = self.of(sid, now);
                s.activity = act.map(str::to_string);
                s.activity_id = mark;
            }
        }
    }
}
