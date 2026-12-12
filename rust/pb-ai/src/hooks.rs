//! AI Coding Agent hook managers & runtime permission handlers for macOS:
//! Claude Code, Codex, Cursor, Pi / Gentle Shell, and WorkBuddy.
//! Exact port of `ClaudeHook.cs`, `CodexHook.cs`, `CursorHook.cs`, `PiHook.cs`, and `WorkBuddyHook.cs`.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::approvals::{Approval, ApprovalOption, ApprovalStore, macos_idle_seconds};
use crate::sessions::{SessionMonitor, pi_agent_dir};
use crate::time_util::now_epoch_ms;

pub const CLAUDE_ENDPOINT: &str = "/api/hooks/claude/permission";
pub const CLAUDE_CONTINUED_ENDPOINT: &str = "/api/hooks/claude/continued";
pub const CLAUDE_STOP_ENDPOINT: &str = "/api/hooks/claude/stop";
pub const CODEX_ENDPOINT: &str = "/api/hooks/codex/permission";
pub const CURSOR_ENDPOINT: &str = "/api/hooks/cursor/permission";
pub const PI_ENDPOINT: &str = "/api/hooks/pi/permission";
pub const WORKBUDDY_ENDPOINT: &str = "/api/hooks/workbuddy/permission";
pub const WORKBUDDY_ELICITATION_ENDPOINT: &str = "/api/hooks/workbuddy/elicitation";

const CONTINUED_EVENTS: &[&str] = &["PostToolUse", "Stop", "UserPromptSubmit"];
const CURSOR_EVENTS: &[&str] = &["beforeShellExecution", "beforeMCPExecution"];
const PI_FILE_NAME: &str = "phonebox-approvals.ts";
const PI_MARKER: &str = "// phonebox:pi-approvals";
const REPLY_TITLE: &str = "Claude finished: reply";

fn home() -> PathBuf {
    pb_config::paths::home_dir()
}

pub fn claude_settings_path() -> PathBuf {
    home().join(".claude").join("settings.json")
}

pub fn codex_hooks_path() -> PathBuf {
    if let Ok(ch) = std::env::var("CODEX_HOME")
        && !ch.trim().is_empty()
    {
        return PathBuf::from(ch).join("hooks.json");
    }
    home().join(".codex").join("hooks.json")
}

pub fn cursor_hooks_path() -> PathBuf {
    home().join(".cursor").join("hooks.json")
}

pub fn workbuddy_settings_path() -> PathBuf {
    home().join(".workbuddy").join("settings.json")
}

fn is_path_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/' | b'~' | b'%')
}

/// Exact port of `ClaudeHook.IsOurs` (`ClaudeHook.cs:495-511`).
pub fn is_our_hook(hook: &Value, endpoint: &str) -> bool {
    let Some(cmd) = hook.get("command").and_then(Value::as_str) else {
        return false;
    };
    const PREFIX: &str = "127.0.0.1:";
    let bytes = cmd.as_bytes();
    let mut pos = 0;
    while let Some(rel) = cmd[pos..].find(PREFIX) {
        let mut i = pos + rel + PREFIX.len();
        let digits_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i > digits_start
            && cmd[i..].starts_with(endpoint)
            && (i + endpoint.len() == bytes.len() || !is_path_char(bytes[i + endpoint.len()]))
        {
            return true;
        }
        pos = pos + rel + PREFIX.len();
    }
    false
}

fn has_claude_event(hooks: &Map<String, Value>, ev: &str, endpoint: &str) -> bool {
    hooks
        .get(ev)
        .and_then(Value::as_array)
        .is_some_and(|groups| {
            groups.iter().any(|g| {
                g.get("hooks")
                    .and_then(Value::as_array)
                    .is_some_and(|hs| hs.iter().any(|h| is_our_hook(h, endpoint)))
            })
        })
}

fn parse_jsonc_object(path: &Path) -> Option<Map<String, Value>> {
    let text = fs::read_to_string(path).ok()?;
    let stripped = pb_config::jsonc::strip_jsonc(&text);
    let val: Value = serde_json::from_str(&stripped).ok()?;
    val.as_object().cloned()
}

/// Checks whether a Claude-style settings/hooks file has PhoneBox hooks installed.
pub fn claude_style_installed(path: &Path, endpoint: &str) -> bool {
    let Some(obj) = parse_jsonc_object(path) else {
        return false;
    };
    let Some(hooks) = obj.get("hooks").and_then(Value::as_object) else {
        return false;
    };
    if !has_claude_event(hooks, "PermissionRequest", endpoint) {
        return false;
    }
    if endpoint == CLAUDE_ENDPOINT {
        let continued_ok = CONTINUED_EVENTS.iter().all(|ev| {
            hooks
                .get(*ev)
                .is_some_and(|v| !v.is_array() && !v.is_null())
                || has_claude_event(hooks, ev, CLAUDE_CONTINUED_ENDPOINT)
        });
        let stop_ok = hooks
            .get("Stop")
            .is_some_and(|v| !v.is_array() && !v.is_null())
            || has_claude_event(hooks, "Stop", CLAUDE_STOP_ENDPOINT);
        return continued_ok && stop_ok;
    }
    true
}

pub(crate) fn hook_curl_command(port: u16, endpoint: &str) -> String {
    format!(
        "curl -s --noproxy 127.0.0.1 --max-time 3600 -X POST http://127.0.0.1:{port}{endpoint} -H \"Content-Type: application/json\" --data-binary \"@-\""
    )
}

pub(crate) fn configure_claude_event(
    hooks: &mut Map<String, Value>,
    ev: &str,
    endpoint: &str,
    install: bool,
    hook_entry: Value,
) {
    if let Some(existing) = hooks.get(ev)
        && !existing.is_array()
        && !existing.is_null()
    {
        return;
    }
    let mut groups: Vec<Value> = hooks
        .get(ev)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for g in &mut groups {
        if let Some(hs) = g.get_mut("hooks").and_then(Value::as_array_mut) {
            hs.retain(|h| !is_our_hook(h, endpoint));
        }
    }
    groups.retain(|g| {
        g.get("hooks")
            .and_then(Value::as_array)
            .is_none_or(|hs| !hs.is_empty())
    });
    if install {
        let entry = if ev == "PostToolUse" || ev == "PermissionRequest" {
            json!({ "matcher": "*", "hooks": [hook_entry] })
        } else {
            json!({ "hooks": [hook_entry] })
        };
        groups.push(entry);
    }
    if groups.is_empty() {
        hooks.remove(ev);
    } else {
        hooks.insert(ev.to_string(), Value::Array(groups));
    }
}

/// Atomically installs or removes Claude/Codex/WorkBuddy hooks with `0600` `.phonebox.bak` backup.
pub fn configure_claude_style(
    install: bool,
    port: u16,
    timeout_sec: i32,
    path: &Path,
    endpoint: &str,
) -> Result<(), String> {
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
    if let Some(pr) = hooks.get("PermissionRequest")
        && !pr.is_array()
        && !pr.is_null()
    {
        return Err("\"hooks.PermissionRequest\" in settings.json is not a list".to_string());
    }

    if !install {
        let has_any = has_claude_event(&hooks, "PermissionRequest", endpoint)
            || (endpoint == CLAUDE_ENDPOINT
                && (CONTINUED_EVENTS
                    .iter()
                    .any(|ev| has_claude_event(&hooks, ev, CLAUDE_CONTINUED_ENDPOINT))
                    || has_claude_event(&hooks, "Stop", CLAUDE_STOP_ENDPOINT)));
        if !has_any {
            return Ok(());
        }
    }
    if let Some(text) = &existing
        && !text.trim().is_empty()
    {
        let bak = PathBuf::from(format!("{}.phonebox.bak", path.display()));
        pb_config::paths::write_all_private(&bak, text.as_bytes()).map_err(|e| e.to_string())?;
    }

    let timeout = timeout_sec.clamp(10, 3600) + 15;
    configure_claude_event(
        &mut hooks,
        "PermissionRequest",
        endpoint,
        install,
        json!({
            "type": "command",
            "command": hook_curl_command(port, endpoint),
            "timeout": timeout,
        }),
    );

    if endpoint == CLAUDE_ENDPOINT {
        let cont_cmd = format!(
            "{} || exit 0",
            hook_curl_command(port, CLAUDE_CONTINUED_ENDPOINT)
                .replace("--max-time 3600", "--max-time 3")
        );
        for ev in CONTINUED_EVENTS {
            configure_claude_event(
                &mut hooks,
                ev,
                CLAUDE_CONTINUED_ENDPOINT,
                install,
                json!({
                    "type": "command",
                    "command": cont_cmd,
                    "timeout": 10,
                }),
            );
        }
        configure_claude_event(
            &mut hooks,
            "Stop",
            CLAUDE_STOP_ENDPOINT,
            install,
            json!({
                "type": "command",
                "command": format!("{} || exit 0", hook_curl_command(port, CLAUDE_STOP_ENDPOINT)),
                "timeout": timeout,
            }),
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

// ------------------------------------------------------------------ Claude status & install

#[derive(Debug, Clone, Serialize)]
pub struct ClaudeHookTarget {
    pub label: Option<String>,
    pub path: String,
    pub exists: bool,
    pub installed: bool,
    pub wsl: bool,
    pub running: bool,
}

pub fn claude_targets(live_cfg: &Map<String, Value>) -> Vec<ClaudeHookTarget> {
    let main = claude_settings_path();
    let main_dir = main.parent().unwrap_or_else(|| Path::new("/"));
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(main_dir.to_string_lossy().to_ascii_lowercase());

    let mut list = vec![ClaudeHookTarget {
        label: None,
        path: main.to_string_lossy().into_owned(),
        exists: true,
        installed: claude_style_installed(&main, CLAUDE_ENDPOINT),
        wsl: false,
        running: true,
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
            let key = dir
                .to_string_lossy()
                .trim_end_matches('/')
                .to_ascii_lowercase();
            if !seen.insert(key) {
                continue;
            }
            let p = dir.join("settings.json");
            let exists = dir.is_dir();
            let installed = exists && claude_style_installed(&p, CLAUDE_ENDPOINT);
            list.push(ClaudeHookTarget {
                label: item
                    .get("label")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                path: p.to_string_lossy().into_owned(),
                exists,
                installed,
                wsl: false,
                running: true,
            });
        }
    }
    list
}

pub fn claude_status(live_cfg: &Map<String, Value>) -> Value {
    let targets = claude_targets(live_cfg);
    let installed = targets.iter().any(|t| t.installed);
    json!({
        "installed": installed,
        "path": claude_settings_path().to_string_lossy().into_owned(),
        "paths": targets,
    })
}

pub fn claude_configure_all(
    install: bool,
    port: u16,
    live_cfg: &Map<String, Value>,
) -> Result<(), String> {
    let timeout = live_cfg
        .get("claude")
        .and_then(|c| c.get("timeoutSec"))
        .and_then(Value::as_i64)
        .unwrap_or(90) as i32;
    let mut first_err = None;
    for t in claude_targets(live_cfg).into_iter().filter(|t| t.exists) {
        if let Err(e) =
            configure_claude_style(install, port, timeout, Path::new(&t.path), CLAUDE_ENDPOINT)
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

// ------------------------------------------------------------------ Codex status & install

pub fn codex_status() -> Value {
    let p = codex_hooks_path();
    json!({
        "installed": claude_style_installed(&p, CODEX_ENDPOINT),
        "path": p.to_string_lossy().into_owned(),
    })
}

pub fn codex_configure(install: bool, port: u16, timeout_sec: i32) -> Result<(), String> {
    configure_claude_style(
        install,
        port,
        timeout_sec,
        &codex_hooks_path(),
        CODEX_ENDPOINT,
    )
}

// ------------------------------------------------------------------ Cursor status & install

fn cursor_count(path: &Path) -> usize {
    let Some(obj) = parse_jsonc_object(path) else {
        return 0;
    };
    let Some(hooks) = obj.get("hooks").and_then(Value::as_object) else {
        return 0;
    };
    CURSOR_EVENTS
        .iter()
        .filter(|ev| {
            hooks
                .get(**ev)
                .and_then(Value::as_array)
                .is_some_and(|list| list.iter().any(|h| is_our_hook(h, CURSOR_ENDPOINT)))
        })
        .count()
}

pub fn cursor_status() -> Value {
    let p = cursor_hooks_path();
    let n = cursor_count(&p);
    let installed = n > 0;
    let complete = n == CURSOR_EVENTS.len();
    json!({
        "installed": installed,
        "paths": [{
            "path": p.to_string_lossy().into_owned(),
            "installed": installed,
            "complete": complete,
            "running": true,
        }],
    })
}

pub fn cursor_configure(
    install: bool,
    port: u16,
    timeout_sec: i32,
    path: &Path,
) -> Result<(), String> {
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
                .map_err(|e| format!("hooks.json is invalid JSON: {e}"))?;
            val.as_object()
                .ok_or_else(|| "hooks.json is not a JSON object".to_string())?
                .clone()
        }
        _ => Map::new(),
    };
    if let Some(h) = root.get("hooks")
        && !h.is_object()
        && !h.is_null()
    {
        return Err("\"hooks\" in hooks.json is not a JSON object".to_string());
    }
    let mut hooks = root
        .get("hooks")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if !install {
        let has_any = CURSOR_EVENTS.iter().any(|ev| {
            hooks
                .get(*ev)
                .and_then(Value::as_array)
                .is_some_and(|list| list.iter().any(|h| is_our_hook(h, CURSOR_ENDPOINT)))
        });
        if !has_any {
            return Ok(());
        }
    }
    if let Some(text) = &existing
        && !text.trim().is_empty()
    {
        let bak = PathBuf::from(format!("{}.phonebox.bak", path.display()));
        pb_config::paths::write_all_private(&bak, text.as_bytes()).map_err(|e| e.to_string())?;
    }
    let cmd = format!("{} || true", hook_curl_command(port, CURSOR_ENDPOINT));
    let timeout = timeout_sec.clamp(10, 3600) + 15;
    for ev in CURSOR_EVENTS {
        if let Some(v) = hooks.get(*ev)
            && !v.is_array()
            && !v.is_null()
        {
            return Err(format!("\"hooks.{ev}\" in hooks.json is not a list"));
        }
        let mut list = hooks
            .get(*ev)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        list.retain(|h| !is_our_hook(h, CURSOR_ENDPOINT));
        if install {
            list.push(json!({ "command": cmd, "timeout": timeout }));
        }
        if list.is_empty() {
            hooks.remove(*ev);
        } else {
            hooks.insert((*ev).to_string(), Value::Array(list));
        }
    }
    if hooks.is_empty() {
        root.remove("hooks");
    } else {
        root.insert("hooks".to_string(), Value::Object(hooks));
        if !root.contains_key("version") {
            root.insert("version".to_string(), json!(1));
        }
    }
    let pretty = serde_json::to_string_pretty(&Value::Object(root)).map_err(|e| e.to_string())?;
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    pb_config::paths::write_all_private(&tmp, pretty.as_bytes()).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

// ------------------------------------------------------------------ Pi & Gentle Shell

#[derive(Debug, Clone, Serialize)]
pub struct PiHookTarget {
    pub label: String,
    pub path: String,
    pub exists: bool,
    pub installed: bool,
}

fn pi_installed_at(path: &Path) -> bool {
    fs::read_to_string(path)
        .map(|text| text.contains(PI_MARKER) && text.contains(PI_ENDPOINT))
        .unwrap_or(false)
}

pub fn pi_targets() -> Vec<PiHookTarget> {
    let pi = pi_agent_dir();
    let shell = home().join(".gentle-shell").join("agent");
    let pi_norm = pi
        .to_string_lossy()
        .trim_end_matches('/')
        .to_ascii_lowercase();
    let shell_norm = shell
        .to_string_lossy()
        .trim_end_matches('/')
        .to_ascii_lowercase();

    let make = |label: &str, dir: &Path| {
        let p = dir.join("extensions").join(PI_FILE_NAME);
        let exists = dir.is_dir();
        PiHookTarget {
            label: label.to_string(),
            path: p.to_string_lossy().into_owned(),
            exists,
            installed: exists && pi_installed_at(&p),
        }
    };

    if pi_norm == shell_norm {
        vec![make("Gentle Shell", &shell)]
    } else {
        vec![make("Pi", &pi), make("Gentle Shell", &shell)]
    }
}

pub fn pi_status() -> Value {
    let targets = pi_targets();
    let installed = targets.iter().any(|t| t.installed);
    let path = targets
        .iter()
        .find(|t| t.installed)
        .or_else(|| targets.first())
        .map(|t| t.path.clone())
        .unwrap_or_default();
    json!({
        "installed": installed,
        "path": path,
        "paths": targets,
    })
}

pub fn pi_extension_text(port: u16, timeout_sec: i32, source: &str) -> String {
    let timeout = timeout_sec.clamp(10, 3600) + 5;
    format!(
        r#"{PI_MARKER}
// PhoneBox: ask on the phone before {source} runs a tool that changes something on this computer.
const PHONEBOX_ENDPOINT = "http://127.0.0.1:{port}{PI_ENDPOINT}";
const PHONEBOX_SOURCE = "{source}";
const PHONEBOX_TIMEOUT_MS = {timeout} * 1000;
const PHONEBOX_TOOLS: Record<string, string> = {{ bash: "Bash", write: "Write", edit: "Edit" }};
import http from "node:http";

function askPhoneBox(body: string, signal: AbortSignal): Promise<any> {{
  return new Promise((resolve, reject) => {{
    const target = new URL(PHONEBOX_ENDPOINT);
    const req = http.request({{
      host: target.hostname,
      port: target.port,
      path: target.pathname,
      method: "POST",
      headers: {{ "content-type": "application/json", "content-length": Buffer.byteLength(body) }},
      agent: new http.Agent(),
      signal,
    }}, (res) => {{
      let raw = "";
      res.setEncoding("utf8");
      res.on("data", (chunk) => {{ raw += chunk; }});
      res.on("end", () => {{ try {{ resolve(JSON.parse(raw)); }} catch (e) {{ reject(e); }} }});
      res.on("close", () => {{ if (!res.complete) reject(new Error("the answer was cut off")); }});
      res.on("error", reject);
    }});
    req.on("error", reject);
    req.end(body);
  }});
}}

export default function (pi: any) {{
  pi.on("tool_call", async (event: any, ctx: any) => {{
    const tool = Object.hasOwn(PHONEBOX_TOOLS, event.toolName) ? PHONEBOX_TOOLS[event.toolName] : undefined;
    if (!tool) return;
    try {{
      const aborted = AbortSignal.any([AbortSignal.timeout(PHONEBOX_TIMEOUT_MS), ctx?.signal].filter(Boolean));
      const body = await askPhoneBox(JSON.stringify({{
        hook_event_name: "PermissionRequest",
        source: PHONEBOX_SOURCE,
        session_id: "",
        cwd: process.cwd(),
        tool_name: tool,
        tool_input: event.input,
      }}), aborted);
      if (body?.block === true) return {{ block: true, reason: body.reason ?? "Denied from the PhoneBox panel." }};
    }} catch {{
      return;
    }}
  }});
}}
"#
    )
}

pub fn pi_configure_all(install: bool, port: u16, timeout_sec: i32) -> Result<(), String> {
    let targets = pi_targets();
    if install && targets.iter().all(|t| !t.exists) {
        let looked: Vec<String> = targets
            .iter()
            .filter_map(|t| {
                Path::new(&t.path)
                    .parent()
                    .and_then(Path::parent)
                    .map(|p| p.to_string_lossy().into_owned())
            })
            .collect();
        return Err(format!(
            "No agent folder to install into: looked in {}",
            looked.join(" and ")
        ));
    }
    let mut first_err = None;
    for t in targets.into_iter().filter(|t| t.exists) {
        let p = Path::new(&t.path);
        let r = if !install {
            if pi_installed_at(p) {
                fs::remove_file(p).map_err(|e| e.to_string())
            } else {
                Ok(())
            }
        } else if p.exists() && !pi_installed_at(p) {
            Err(format!(
                "{} is not PhoneBox's extension; move it away to install the hook",
                t.path
            ))
        } else {
            let parent = p.parent().unwrap_or_else(|| Path::new("."));
            let tmp = parent.join(format!(".{PI_FILE_NAME}.tmp"));
            let content = pi_extension_text(port, timeout_sec, &t.label);
            pb_config::paths::write_all_private(&tmp, content.as_bytes())
                .and_then(|()| fs::rename(&tmp, p))
                .map_err(|e| {
                    let _ = fs::remove_file(&tmp);
                    e.to_string()
                })
        };
        if let Err(e) = r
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

// ------------------------------------------------------------------ WorkBuddy status & cache

static WORKBUDDY_CACHE: OnceLock<Mutex<(Option<Instant>, bool)>> = OnceLock::new();

pub fn workbuddy_installed() -> bool {
    claude_style_installed(&workbuddy_settings_path(), WORKBUDDY_ENDPOINT)
}

pub fn workbuddy_forget_cached() {
    let lock = WORKBUDDY_CACHE.get_or_init(|| Mutex::new((None, false)));
    let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
    *g = (None, false);
}

pub fn workbuddy_installed_cached() -> bool {
    let lock = WORKBUDDY_CACHE.get_or_init(|| Mutex::new((None, false)));
    let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
    if g.0.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
        return g.1;
    }
    let val = workbuddy_installed();
    *g = (Some(Instant::now()), val);
    val
}

pub fn workbuddy_status() -> Value {
    let p = workbuddy_settings_path();
    json!({
        "installed": claude_style_installed(&p, WORKBUDDY_ENDPOINT),
        "path": p.to_string_lossy().into_owned(),
    })
}

pub fn workbuddy_configure(install: bool, port: u16, timeout_sec: i32) -> Result<(), String> {
    let res = configure_claude_style(
        install,
        port,
        timeout_sec,
        &workbuddy_settings_path(),
        WORKBUDDY_ENDPOINT,
    );
    workbuddy_forget_cached();
    res
}

// ------------------------------------------------------------------ Runtime Hook Handlers

fn str_prop<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

fn project_name(cwd: &str) -> String {
    let t = cwd.trim_end_matches(['/', '\\']);
    Path::new(t)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "session".to_string())
}

/// Fail-closed high-risk tool check (`ClaudeHook.IsHighRisk`, `ClaudeHook.cs:186-188`).
pub fn is_high_risk(tool: &str) -> bool {
    !matches!(
        tool,
        "Read"
            | "Glob"
            | "Grep"
            | "LS"
            | "WebFetch"
            | "WebSearch"
            | "TodoWrite"
            | "AskUserQuestion"
    )
}

pub fn tool_title(tool: &str) -> String {
    match tool {
        "Bash" => "Run a command".to_string(),
        "Edit" | "MultiEdit" => "Edit a file".to_string(),
        "Write" => "Write a file".to_string(),
        "NotebookEdit" => "Edit a notebook".to_string(),
        "WebFetch" => "Fetch a web page".to_string(),
        "WebSearch" => "Search the web".to_string(),
        "Read" => "Read a file".to_string(),
        "AskUserQuestion" => "Claude has a question".to_string(),
        other if other.starts_with("mcp__") => {
            format!("Use {}", other[5..].replace("__", " › "))
        }
        other => format!("Use {other}"),
    }
}

fn head_lines(text: &str, lines: usize) -> String {
    let parts: Vec<&str> = text.split('\n').collect();
    if parts.len() <= lines {
        text.to_string()
    } else {
        format!(
            "{}\n… ({} more lines)",
            parts[..lines].join("\n"),
            parts.len() - lines
        )
    }
}

fn new_edit_text(ti: &Value) -> Option<String> {
    let mut added = Vec::new();
    for key in ["new_string", "newText"] {
        if let Some(s) = str_prop(ti, key) {
            added.push(s);
        }
    }
    if let Some(edits) = ti.get("edits").and_then(Value::as_array) {
        for e in edits {
            for key in ["newText", "new_string"] {
                if let Some(s) = str_prop(e, key) {
                    added.push(s);
                }
            }
        }
    }
    if added.is_empty() {
        None
    } else {
        Some(added.join("\n\n"))
    }
}

fn format_tool_detail(tool: &str, ti: &Value) -> String {
    if !ti.is_object() {
        return String::new();
    }
    let file = str_prop(ti, "file_path")
        .or_else(|| str_prop(ti, "notebook_path"))
        .or_else(|| str_prop(ti, "path"));
    let mut primary = match tool {
        "Bash" => str_prop(ti, "command").map(str::to_string),
        "Edit" | "MultiEdit" | "Read" | "NotebookEdit" => file.map(str::to_string),
        "Write" => file.map(|f| {
            let content = str_prop(ti, "content").unwrap_or("");
            format!("{f}\n\n{}", head_lines(content, 12))
        }),
        "WebFetch" => str_prop(ti, "url").map(str::to_string),
        "WebSearch" => str_prop(ti, "query").map(str::to_string),
        _ => None,
    };
    if matches!(tool, "Edit" | "MultiEdit")
        && let Some(ref mut s) = primary
        && let Some(added) = new_edit_text(ti)
        && !added.is_empty()
    {
        s.push_str("\n\n");
        s.push_str(&head_lines(&added, 12));
    }
    let s = primary.unwrap_or_else(|| serde_json::to_string_pretty(ti).unwrap_or_default());
    if s.chars().count() > 3000 {
        let cut: String = s.chars().take(3000).collect();
        format!("{cut}…")
    } else {
        s
    }
}

fn trim_cwd(cwd: &str) -> String {
    let chars: Vec<char> = cwd.chars().collect();
    if chars.len() <= 1000 {
        cwd.to_string()
    } else {
        let tail: String = chars[chars.len() - 999..].iter().collect();
        format!("…{tail}")
    }
}

const MAX_QUESTION_DETAIL: usize = 3000;

/// Exact port of `ClaudeHook.QuestionDetail` (`ClaudeHook.cs:410-432`).
pub fn question_detail(ti: &Value) -> String {
    let mut out = String::new();
    if let Some(qs) = ti.get("questions").and_then(Value::as_array) {
        for q in qs {
            if !q.is_object() {
                continue;
            }
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            let header = str_prop(q, "header").unwrap_or("");
            if !header.is_empty() {
                out.push_str(header);
                out.push_str(": ");
            }
            out.push_str(str_prop(q, "question").unwrap_or(""));
            if q.get("multiSelect").and_then(Value::as_bool) == Some(true) {
                out.push_str("  (more than one can be picked)");
            }
            if let Some(opts) = q.get("options").and_then(Value::as_array) {
                for o in opts {
                    let Some(label) = str_prop(o, "label").filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    out.push_str("\n  • ");
                    out.push_str(label);
                    if let Some(d) = str_prop(o, "description").filter(|s| !s.is_empty()) {
                        out.push_str(" — ");
                        out.push_str(d);
                    }
                }
            }
        }
    }
    if out.is_empty() {
        out = "Claude is asking something; answer it in the terminal on your PC.".to_string();
    }
    if out.chars().count() > MAX_QUESTION_DETAIL {
        let cut: String = out.chars().take(MAX_QUESTION_DETAIL).collect();
        format!("{cut}…")
    } else {
        out
    }
}

/// Exact port of `ClaudeHook.AnswerableQuestion` (`ClaudeHook.cs:275-297`).
pub fn answerable_question(ti: &Value) -> Option<(String, Vec<ApprovalOption>)> {
    const MAX_OPTIONS: usize = 10;
    const MAX_LABEL: usize = 200;
    const MAX_DESC: usize = 1000;

    let obj = ti.as_object()?;
    if obj.len() != 1 || !obj.contains_key("questions") {
        return None;
    }
    let qs = obj.get("questions")?.as_array()?;
    if qs.len() != 1 {
        return None;
    }
    let q = qs[0].as_object()?;
    for k in q.keys() {
        if !matches!(
            k.as_str(),
            "question" | "header" | "options" | "multiSelect"
        ) {
            return None;
        }
    }
    let text = q.get("question")?.as_str().filter(|s| !s.is_empty())?;
    if let Some(h) = q.get("header")
        && !h.is_string()
    {
        return None;
    }
    if let Some(m) = q.get("multiSelect")
        && m.as_bool() != Some(false)
    {
        return None;
    }
    let os = q.get("options")?.as_array()?;
    if os.is_empty() || os.len() > MAX_OPTIONS {
        return None;
    }
    let mut seen = HashSet::new();
    let mut options = Vec::with_capacity(os.len());
    for o in os {
        let om = o.as_object()?;
        for k in om.keys() {
            if !matches!(k.as_str(), "label" | "description") {
                return None;
            }
        }
        let label = om
            .get("label")?
            .as_str()
            .filter(|s| !s.is_empty() && s.chars().count() <= MAX_LABEL)?;
        if !seen.insert(label.to_string()) {
            return None;
        }
        let desc = match om.get("description") {
            None => None,
            Some(Value::String(d)) if d.chars().count() <= MAX_DESC => {
                (!d.is_empty()).then(|| d.clone())
            }
            Some(_) => return None,
        };
        options.push(ApprovalOption {
            value: label.to_string(),
            label: label.to_string(),
            description: desc,
        });
    }
    if question_detail(ti).chars().count() > MAX_QUESTION_DETAIL {
        return None;
    }
    Some((text.to_string(), options))
}

fn answered_input(ti: &Value, question: &str, answer: &str) -> Value {
    let mut out = ti.as_object().cloned().unwrap_or_default();
    let mut ans = Map::new();
    ans.insert(question.to_string(), Value::String(answer.to_string()));
    out.insert("answers".to_string(), Value::Object(ans));
    Value::Object(out)
}

fn build_card(
    input: &Value,
    sessions: &SessionMonitor,
    (source, session_prefix): (&str, Option<&str>),
    allow_questions: bool,
    timeout_sec: i32,
    choices: Option<Vec<ApprovalOption>>,
    typed: bool,
) -> Option<Approval> {
    if !input.is_object() {
        return None;
    }
    let session_id = str_prop(input, "session_id").unwrap_or("").to_string();
    let cwd = str_prop(input, "cwd").unwrap_or("").trim().to_string();
    let tool = str_prop(input, "tool_name").unwrap_or("a tool").to_string();
    let ti = input
        .get("tool_input")
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or(Value::Null);
    let question = allow_questions && tool == "AskUserQuestion";
    let detail = if question {
        question_detail(&ti)
    } else {
        format_tool_detail(&tool, &ti)
    };
    let description = str_prop(&ti, "description").map(str::to_string);

    let matched_session = session_prefix.and_then(|pref| {
        let target = format!("{pref}{session_id}");
        sessions.snapshot().into_iter().find(|s| s.id == target)
    });
    let project = matched_session
        .as_ref()
        .map(|s| s.name.clone())
        .unwrap_or_else(|| project_name(&cwd));
    let untitled_project = if source == "WorkBuddy" {
        Some(
            matched_session
                .as_ref()
                .and_then(|s| s.untitled_name.clone())
                .unwrap_or_else(|| project_name(&cwd)),
        )
    } else {
        None
    };

    let now = now_epoch_ms();
    let clamped_timeout = i64::from(timeout_sec.clamp(10, 3600));
    let has_choices = choices.is_some();

    Some(Approval {
        id: Approval::new_id(),
        source: source.to_string(),
        session: session_id,
        project,
        cwd: trim_cwd(&cwd),
        tool: tool_title(&tool),
        detail,
        description,
        created_at: now,
        expires_at: now + clamped_timeout * 1000,
        kind: if question { "question" } else { "permission" }.to_string(),
        options: if question { choices } else { None },
        custom: question && has_choices && typed,
        always: false,
        always_not_before: 0,
        always_pattern: None,
        high_risk: !question && is_high_risk(&tool),
        reply: false,
        untitled_project,
    })
}

/// Shared runtime permission handler for Claude Code, Codex, WorkBuddy, Cursor, Pi, and Copilot CLI.
pub async fn handle_permission_decision(
    input: &Value,
    config: &pb_config::ConfigStore,
    approvals: &ApprovalStore,
    sessions: &SessionMonitor,
    source: &str,
    session_prefix: Option<&str>,
    timeout_sec: i32,
) -> Option<String> {
    handle_permission_decision_cancellable(
        input,
        config,
        approvals,
        sessions,
        source,
        session_prefix,
        timeout_sec,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn handle_permission_decision_cancellable(
    input: &Value,
    config: &pb_config::ConfigStore,
    approvals: &ApprovalStore,
    sessions: &SessionMonitor,
    source: &str,
    session_prefix: Option<&str>,
    timeout_sec: i32,
    cancel: Option<tokio::sync::watch::Receiver<bool>>,
) -> Option<String> {
    let _ = config;
    let approval = build_card(
        input,
        sessions,
        (source, session_prefix),
        false,
        timeout_sec,
        None,
        false,
    )?;
    let decision = approvals.ask_cancellable(approval, cancel).await?;
    matches!(decision.as_str(), "allow" | "always" | "deny").then_some(decision)
}

fn permission_hook_response(decision: &str) -> Value {
    if decision == "allow" || decision == "always" {
        json!({
            "hookSpecificOutput": {
                "hookEventName": "PermissionRequest",
                "decision": { "behavior": "allow" },
            }
        })
    } else {
        json!({
            "hookSpecificOutput": {
                "hookEventName": "PermissionRequest",
                "decision": {
                    "behavior": "deny",
                    "message": "Denied from the PhoneBox panel.",
                },
            }
        })
    }
}

pub async fn handle_claude_permission(
    input: &Value,
    config: &pb_config::ConfigStore,
    approvals: &ApprovalStore,
    sessions: &SessionMonitor,
    source: &str,
    session_prefix: Option<&str>,
) -> Option<Value> {
    let allow_questions = source == "Claude Code";
    let (live, _) = config.get_cached();
    let claude = live.get("claude");
    let phone_approvals = claude
        .and_then(|c| c.get("phoneApprovals"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let only_away = claude
        .and_then(|c| c.get("onlyWhenAway"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let timeout = claude
        .and_then(|c| c.get("timeoutSec"))
        .and_then(Value::as_i64)
        .unwrap_or(90) as i32;
    if !phone_approvals || (only_away && macos_idle_seconds() < 60.0) {
        return None;
    }

    // Claude Code AskUserQuestion interactive answering (`ClaudeHook.cs:126-153`)
    if allow_questions
        && str_prop(input, "tool_name") == Some("AskUserQuestion")
        && claude
            .and_then(|c| c.get("answerQuestions"))
            .and_then(Value::as_bool)
            == Some(true)
        && let Some(ti) = input.get("tool_input").filter(|v| v.is_object())
        && let Some((question, choices)) = answerable_question(ti)
    {
        let typed = claude
            .and_then(|c| c.get("typedAnswers"))
            .and_then(Value::as_bool)
            == Some(true);
        let card = build_card(
            input,
            sessions,
            (source, session_prefix),
            true,
            timeout,
            Some(choices),
            typed,
        )?;
        let answer = approvals.ask(card).await?;
        if answer.is_empty() {
            return None;
        }
        let (live_after, _) = config.get_cached();
        let still_on = live_after
            .get("claude")
            .and_then(|c| c.get("phoneApprovals"))
            .and_then(Value::as_bool)
            .unwrap_or(true)
            && live_after
                .get("claude")
                .and_then(|c| c.get("answerQuestions"))
                .and_then(Value::as_bool)
                == Some(true);
        if !still_on {
            return None;
        }
        return Some(json!({
            "hookSpecificOutput": {
                "hookEventName": "PermissionRequest",
                "decision": {
                    "behavior": "allow",
                    "updatedInput": answered_input(ti, &question, &answer),
                },
            }
        }));
    }

    let card = build_card(
        input,
        sessions,
        (source, session_prefix),
        allow_questions,
        timeout,
        None,
        false,
    )?;
    let decision = approvals.ask(card).await?;
    if !matches!(decision.as_str(), "allow" | "always" | "deny") {
        return None;
    }
    Some(permission_hook_response(&decision))
}

/// Exact port of `ClaudeHook.HandleWorkBuddyAsync` (`ClaudeHook.cs:97-111, 208-249`).
pub async fn handle_workbuddy_permission(
    input: &Value,
    config: &pb_config::ConfigStore,
    approvals: &ApprovalStore,
    sessions: &SessionMonitor,
) -> Option<Value> {
    if !input.is_object() {
        return None;
    }
    let (live, _) = config.get_cached();
    let wb = live.get("workBuddy");
    if !workbuddy_allowed(&live) {
        return None;
    }
    let only_away = wb
        .and_then(|w| w.get("onlyWhenAway"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if only_away && macos_idle_seconds() < 60.0 {
        return None;
    }
    let timeout = wb
        .and_then(|w| w.get("timeoutSec"))
        .and_then(Value::as_i64)
        .unwrap_or(90) as i32;

    let mut card = build_card(
        input,
        sessions,
        ("WorkBuddy", Some("workbuddy:")),
        true,
        timeout,
        None,
        false,
    )?;

    let raw_cwd = str_prop(input, "cwd").unwrap_or("");
    let raw_tool = str_prop(input, "tool_name").unwrap_or("");
    let always_allow = wb
        .and_then(|w| w.get("alwaysAllow"))
        .and_then(Value::as_bool)
        == Some(true);
    let offers_always = card.kind == "permission" && !card.high_risk;

    if always_allow && offers_always && crate::always::rememberable(raw_cwd, raw_tool) {
        if crate::always::is_always(raw_cwd, raw_tool, None) {
            return Some(permission_hook_response("allow"));
        }
        let countdown = wb
            .and_then(|w| w.get("alwaysCountdownSec"))
            .and_then(Value::as_i64)
            .unwrap_or(10)
            .clamp(0, 60);
        let not_before = now_epoch_ms() + countdown * 1000;
        if not_before < card.expires_at {
            card.always = true;
            card.always_not_before = not_before;
        }
    }

    let offered_always = card.always;
    let mut decision = approvals.ask(card).await?;
    if !matches!(decision.as_str(), "allow" | "always" | "deny") {
        return None;
    }

    let (live_after, _) = config.get_cached();
    if !workbuddy_allowed(&live_after) {
        return None;
    }
    if decision == "always" {
        let still_always = live_after
            .get("workBuddy")
            .and_then(|w| w.get("alwaysAllow"))
            .and_then(Value::as_bool)
            == Some(true);
        if !offered_always || !still_always {
            return None;
        }
        let _ = crate::always::remember(raw_cwd, raw_tool, now_epoch_ms(), None);
        decision = "allow".to_string();
    }
    Some(permission_hook_response(&decision))
}

pub fn handle_claude_continued(input: &Value, approvals: &ApprovalStore) -> usize {
    let Some(session) = str_prop(input, "session_id").filter(|s| !s.is_empty()) else {
        return 0;
    };
    match str_prop(input, "hook_event_name") {
        Some("Stop") => approvals.withdraw("Claude Code", session, None, None, Some(REPLY_TITLE)),
        Some("PostToolUse") => {
            let tool = str_prop(input, "tool_name").unwrap_or("a tool");
            let ti = input
                .get("tool_input")
                .filter(|v| v.is_object())
                .cloned()
                .unwrap_or(Value::Null);
            let title = tool_title(tool);
            let detail = if tool == "AskUserQuestion" {
                question_detail(&ti)
            } else {
                format_tool_detail(tool, &ti)
            };
            approvals.withdraw("Claude Code", session, Some(&title), Some(&detail), None)
        }
        _ => approvals.withdraw("Claude Code", session, None, None, None),
    }
}

/// Exact port of `ClaudeHook.HandleStopAsync` (`ClaudeHook.cs:60-90`).
pub async fn handle_claude_stop(
    input: &Value,
    config: &pb_config::ConfigStore,
    approvals: &ApprovalStore,
    sessions: &SessionMonitor,
) -> Option<Value> {
    if !input.is_object() {
        return None;
    }
    let (live, _) = config.get_cached();
    let claude = live.get("claude");
    let reply_on_stop = claude
        .and_then(|c| c.get("replyOnStop"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !reply_on_stop {
        return None;
    }
    let only_away = claude
        .and_then(|c| c.get("onlyWhenAway"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if only_away && macos_idle_seconds() < 60.0 {
        return None;
    }
    let session_id = str_prop(input, "session_id").unwrap_or("");
    if session_id.is_empty() {
        return None;
    }
    let cwd = str_prop(input, "cwd").unwrap_or("").trim().to_string();
    let target = format!("claude:{session_id}");
    let project = sessions
        .snapshot()
        .into_iter()
        .find(|s| s.id == target)
        .map(|s| s.name)
        .unwrap_or_else(|| project_name(&cwd));

    let share_conv = claude
        .and_then(|c| c.get("shareConversation"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let last_msg = if share_conv {
        str_prop(input, "last_assistant_message")
            .map(str::trim)
            .filter(|s| !s.is_empty())
    } else {
        None
    };
    let detail = match last_msg {
        Some(m) => {
            if m.chars().count() > 3000 {
                let cut: String = m.chars().take(3000).collect();
                format!("{cut}…")
            } else {
                m.to_string()
            }
        }
        None => "Claude Code finished its turn. Type what it should do next, or let this card go."
            .to_string(),
    };

    let timeout = claude
        .and_then(|c| c.get("timeoutSec"))
        .and_then(Value::as_i64)
        .unwrap_or(90)
        .clamp(10, 3600);
    let now = now_epoch_ms();

    let approval = Approval {
        id: Approval::new_id(),
        source: "Claude Code".to_string(),
        session: session_id.to_string(),
        project,
        cwd: trim_cwd(&cwd),
        tool: REPLY_TITLE.to_string(),
        detail,
        description: None,
        created_at: now,
        expires_at: now + timeout * 1000,
        kind: "question".to_string(),
        options: None,
        custom: true,
        always: false,
        always_not_before: 0,
        always_pattern: None,
        high_risk: false,
        reply: true,
        untitled_project: None,
    };

    let reply = approvals.ask(approval).await?;
    if reply.is_empty() {
        return None;
    }
    Some(json!({
        "decision": "block",
        "reason": reply,
    }))
}

/// Exact port of `WorkBuddyHook.Allowed` (`WorkBuddyHook.cs:19-21`).
pub fn workbuddy_allowed(live: &Map<String, Value>) -> bool {
    let phone_approvals = live
        .get("workBuddy")
        .and_then(|w| w.get("phoneApprovals"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !phone_approvals {
        return false;
    }
    let Some(pages) = live.get("pages").and_then(Value::as_array) else {
        return false;
    };
    let widget_allows = |w: &Map<String, Value>| -> bool {
        if w.get("type").and_then(Value::as_str) != Some("sessions") {
            return false;
        }
        let Some(v) = w
            .get("options")
            .and_then(Value::as_object)
            .and_then(|o| o.get("workBuddyApprovals"))
        else {
            return false;
        };
        match v {
            Value::Bool(b) => *b,
            Value::String(s) => s.eq_ignore_ascii_case("true"),
            _ => false,
        }
    };
    for page in pages {
        let Some(pobj) = page.as_object() else {
            continue;
        };
        if pobj.get("enabled").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let Some(widgets) = pobj.get("widgets").and_then(Value::as_array) else {
            continue;
        };
        for w in widgets {
            let Some(wobj) = w.as_object() else {
                continue;
            };
            if widget_allows(wobj) {
                return true;
            }
            if let Some(items) = wobj
                .get("options")
                .and_then(Value::as_object)
                .and_then(|o| o.get("items"))
                .and_then(Value::as_array)
            {
                for ch in items {
                    if let Some(cobj) = ch.as_object()
                        && cobj.get("enabled").and_then(Value::as_bool) != Some(false)
                        && widget_allows(cobj)
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Exact port of `WorkBuddyElicitation.HandleAsync` (`WorkBuddyElicitation.cs:20-190`).
pub async fn handle_workbuddy_elicitation(
    input: &Value,
    config: &pb_config::ConfigStore,
    approvals: &ApprovalStore,
    sessions: &SessionMonitor,
) -> Option<Value> {
    const MAX_QUESTION: usize = 300;
    const MAX_OPTIONS: usize = 6;
    const MAX_LABEL: usize = 80;

    if !input.is_object() {
        return None;
    }
    let (live, _) = config.get_cached();
    let wb = live.get("workBuddy");
    let phone_approvals = wb
        .and_then(|w| w.get("phoneApprovals"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let answer_elicitations = wb
        .and_then(|w| w.get("answerElicitations"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !phone_approvals || !answer_elicitations || !workbuddy_allowed(&live) {
        return None;
    }
    let only_away = wb
        .and_then(|w| w.get("onlyWhenAway"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if only_away && macos_idle_seconds() < 60.0 {
        return None;
    }

    let raw_msg = str_prop(input, "message").filter(|s| !s.is_empty())?;
    let question = if raw_msg.chars().count() > MAX_QUESTION {
        let cut: String = raw_msg.chars().take(MAX_QUESTION - 1).collect();
        format!("{cut}…")
    } else {
        raw_msg.to_string()
    };

    let req_schema = input.get("requested_schema").and_then(Value::as_object)?;
    if req_schema.get("type").and_then(Value::as_str) != Some("object") {
        return None;
    }
    let props = req_schema.get("properties").and_then(Value::as_object)?;
    if props.len() != 1 {
        return None;
    }
    let (field_name, field_val) = props.iter().next()?;
    let field_schema = field_val.as_object()?;
    if field_schema.get("type").and_then(Value::as_str) != Some("string") {
        return None;
    }
    if field_schema.contains_key("oneOf") || field_schema.contains_key("anyOf") {
        return None;
    }

    let choices: Option<Vec<ApprovalOption>> = if let Some(enum_val) = field_schema.get("enum") {
        let arr = enum_val.as_array()?;
        if arr.is_empty() || arr.len() > MAX_OPTIONS {
            return None;
        }
        let mut seen = HashSet::new();
        let mut opts = Vec::with_capacity(arr.len());
        for item in arr {
            let label = item.as_str()?;
            if label.chars().count() > MAX_LABEL {
                return None;
            }
            if !seen.insert(label.to_string()) {
                return None;
            }
            opts.push(ApprovalOption {
                value: label.to_string(),
                label: label.to_string(),
                description: None,
            });
        }
        Some(opts)
    } else {
        None
    };

    // Privacy: session_id is matched locally only; session, cwd, transcript_path never leave the host.
    let sid = str_prop(input, "session_id").unwrap_or("");
    let matched = if !sid.is_empty() {
        let target = format!("workbuddy:{sid}");
        sessions.snapshot().into_iter().find(|s| s.id == target)
    } else {
        None
    };
    let project = matched.as_ref().map(|s| s.name.clone()).unwrap_or_default();
    let untitled = matched
        .as_ref()
        .and_then(|s| s.untitled_name.clone())
        .unwrap_or_else(|| project.clone());

    let timeout = wb
        .and_then(|w| w.get("timeoutSec"))
        .and_then(Value::as_i64)
        .unwrap_or(90)
        .clamp(10, 3600);
    let now = now_epoch_ms();
    let is_custom = choices.is_none();

    let approval = Approval {
        id: Approval::new_id(),
        source: "WorkBuddy".to_string(),
        session: String::new(),
        project,
        cwd: String::new(),
        tool: "WorkBuddy has a question".to_string(),
        detail: question,
        description: None,
        created_at: now,
        expires_at: now + timeout * 1000,
        kind: "question".to_string(),
        options: choices,
        custom: is_custom,
        always: false,
        always_not_before: 0,
        always_pattern: None,
        high_risk: false,
        reply: false,
        untitled_project: Some(untitled),
    };

    let answer = approvals.ask(approval).await?;
    if answer.is_empty() {
        return None;
    }

    // Re-check live switches after waiting so turning off mid-flight drops the answer.
    let (live_after, _) = config.get_cached();
    let wb_after = live_after.get("workBuddy");
    let still_on = wb_after
        .and_then(|w| w.get("phoneApprovals"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
        && wb_after
            .and_then(|w| w.get("answerElicitations"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
        && workbuddy_allowed(&live_after);
    if !still_on {
        return None;
    }

    let mut content = Map::new();
    content.insert(field_name.clone(), Value::String(answer));
    Some(json!({
        "hookSpecificOutput": {
            "action": "accept",
            "content": Value::Object(content),
        }
    }))
}

pub async fn handle_cursor_permission(
    input: &Value,
    config: &pb_config::ConfigStore,
    approvals: &ApprovalStore,
    sessions: &SessionMonitor,
) -> Option<Value> {
    let (live, _) = config.get_cached();
    let enabled = live
        .get("cursor")
        .and_then(|c| c.get("phoneApprovals"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !enabled {
        return None;
    }
    let cwd = str_prop(input, "cwd")
        .filter(|s| !s.is_empty())
        .or_else(|| {
            input
                .get("workspace_roots")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(Value::as_str)
        })
        .unwrap_or("");
    let sid = str_prop(input, "conversation_id").unwrap_or("");
    let (tool_name, tool_input) = match str_prop(input, "hook_event_name") {
        Some("beforeShellExecution") => {
            let cmd = str_prop(input, "command").filter(|s| !s.is_empty())?;
            ("Bash".to_string(), json!({ "command": cmd }))
        }
        Some("beforeMCPExecution") => {
            let server = str_prop(input, "mcp_server_name").unwrap_or("mcp");
            let tool = str_prop(input, "tool_name").unwrap_or("tool");
            let ti = match input.get("tool_input") {
                Some(Value::Object(m)) => Value::Object(m.clone()),
                Some(Value::String(s)) => serde_json::from_str::<Value>(s)
                    .ok()
                    .filter(|v| v.is_object())
                    .unwrap_or_else(|| json!({ "input": s })),
                _ => json!({}),
            };
            (format!("mcp__{server}__{tool}"), ti)
        }
        _ => return None,
    };
    let req = json!({
        "cwd": cwd,
        "session_id": sid,
        "tool_name": tool_name,
        "tool_input": tool_input,
    });
    let timeout = live
        .get("claude")
        .and_then(|c| c.get("timeoutSec"))
        .and_then(Value::as_i64)
        .unwrap_or(90) as i32;
    let decision = handle_permission_decision(
        &req,
        config,
        approvals,
        sessions,
        "Cursor",
        Some("cursor:"),
        timeout,
    )
    .await?;
    match decision.as_str() {
        "allow" | "always" => Some(json!({ "permission": "allow" })),
        "deny" => Some(json!({
            "permission": "deny",
            "user_message": "Denied from the PhoneBox panel.",
            "agent_message": "The user denied this from the PhoneBox panel on their phone.",
        })),
        _ => None,
    }
}

pub async fn handle_pi_permission(
    input: &Value,
    config: &pb_config::ConfigStore,
    approvals: &ApprovalStore,
    sessions: &SessionMonitor,
) -> Option<Value> {
    if !input.is_object() {
        return None;
    }
    let source = if str_prop(input, "source") == Some("Gentle Shell") {
        "Gentle Shell"
    } else {
        "Pi"
    };
    let (live, _) = config.get_cached();
    let cfg_key = if source == "Gentle Shell" {
        "gentleShell"
    } else {
        "pi"
    };
    let on = live
        .get(cfg_key)
        .and_then(|c| c.get("phoneApprovals"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !on {
        return None;
    }
    let timeout = live
        .get("claude")
        .and_then(|c| c.get("timeoutSec"))
        .and_then(Value::as_i64)
        .unwrap_or(90) as i32;
    let decision =
        handle_permission_decision(input, config, approvals, sessions, source, None, timeout)
            .await?;
    (decision == "deny")
        .then(|| json!({ "block": true, "reason": "Denied from the PhoneBox panel." }))
}
