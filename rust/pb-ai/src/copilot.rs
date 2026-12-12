//! GitHub Copilot CLI remote approval bridge (`agent/PhoneBox.Agent/CopilotHook.cs`).
//!
//! Accepts async permission requests (`POST /api/hooks/copilot/permission`), polls their
//! decision (`GET /api/hooks/copilot/permission/{id}`), cancels (`DELETE .../permission/{id}`),
//! and exposes local-only sanitized history (`GET .../permission/history`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value, json};
use tokio::sync::watch;

use crate::approvals::{ApprovalStore, macos_idle_seconds};
use crate::hooks;
use crate::sessions::SessionMonitor;
use crate::time_util::now_epoch_ms;

pub const COPILOT_ENDPOINT: &str = "/api/hooks/copilot/permission";
const SOURCE: &str = "Copilot CLI";
const MAX_PENDING: usize = 20;
const MAX_ENTRIES: usize = 200;
pub const MAX_BODY: usize = 65_536;
const DEFAULT_TIMEOUT_SEC: i32 = 120;
const RETENTION_MS: i64 = 3_600_000;
const STALE_AFTER_MS: i64 = 15_000;

#[derive(Debug, Clone)]
struct EntryState {
    status: &'static str,
    decision: Option<&'static str>,
    reason: Option<&'static str>,
    decided_at: i64,
}

struct CopilotEntry {
    request_id: String,
    session_id: String,
    tool_name: String,
    created_at: i64,
    expires_at: i64,
    last_poll_ms: AtomicI64,
    state: Mutex<EntryState>,
    cancel_tx: watch::Sender<bool>,
}

impl CopilotEntry {
    fn is_pending(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .status
            == "pending"
    }

    fn finish(&self, status: &'static str, decision: Option<&'static str>, reason: Option<&'static str>) -> bool {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.status != "pending" {
            return false;
        }
        s.status = status;
        s.decision = decision;
        s.reason = reason;
        s.decided_at = now_epoch_ms();
        true
    }

    fn poll_json(&self) -> Value {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        json!({
            "request_id": self.request_id,
            "status": s.status,
            "decision": s.decision,
            "reason": s.reason,
            "expires_at": self.expires_at,
        })
    }

    fn history_item(&self) -> Option<(i64, Value)> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.status == "pending" {
            return None;
        }
        Some((
            s.decided_at,
            json!({
                "request_id": self.request_id,
                "session_id": self.session_id,
                "tool_name": self.tool_name,
                "status": s.status,
                "decision": s.decision,
                "reason": s.reason,
                "created_at": self.created_at,
                "decided_at": s.decided_at,
            }),
        ))
    }
}

/// Validates UUID in exact canonical `D` format (`xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`).
pub fn is_uuid_d(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 36 {
        return false;
    }
    for (i, &c) in b.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if c != b'-' {
                return false;
            }
        } else if !c.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

/// Translates Copilot CLI tool names & arguments into Claude Code `PermissionRequest` shape (`CopilotHook.cs`).
pub fn to_permission_request(
    session_id: &str,
    cwd: &str,
    tool_name: &str,
    tool_args: &Map<String, Value>,
) -> Value {
    let str_arg = |k: &str| tool_args.get(k).and_then(Value::as_str);
    let mut mapped_input = Map::new();

    let mapped_tool: String = match tool_name.to_ascii_lowercase().as_str() {
        "bash" | "powershell" => {
            if let Some(cmd) = str_arg("command") {
                mapped_input.insert("command".to_string(), Value::String(cmd.to_string()));
            }
            if let Some(desc) = str_arg("description") {
                mapped_input.insert("description".to_string(), Value::String(desc.to_string()));
            }
            "Bash".to_string()
        }
        "edit" | "str_replace_editor" => {
            if let Some(p) = str_arg("path").or_else(|| str_arg("file_path")) {
                mapped_input.insert("file_path".to_string(), Value::String(p.to_string()));
            }
            if let Some(n) = str_arg("new_str").or_else(|| str_arg("new_string")) {
                mapped_input.insert("new_string".to_string(), Value::String(n.to_string()));
            }
            "Edit".to_string()
        }
        "create" => {
            if let Some(p) = str_arg("path").or_else(|| str_arg("file_path")) {
                mapped_input.insert("file_path".to_string(), Value::String(p.to_string()));
            }
            if let Some(c) = str_arg("file_text").or_else(|| str_arg("content")) {
                mapped_input.insert("content".to_string(), Value::String(c.to_string()));
            }
            "Write".to_string()
        }
        "view" => {
            if let Some(p) = str_arg("path").or_else(|| str_arg("file_path")) {
                mapped_input.insert("file_path".to_string(), Value::String(p.to_string()));
            }
            "Read".to_string()
        }
        "web_fetch" => {
            if let Some(u) = str_arg("url") {
                mapped_input.insert("url".to_string(), Value::String(u.to_string()));
            }
            "WebFetch".to_string()
        }
        _ => {
            mapped_input = tool_args.clone();
            tool_name.to_string()
        }
    };

    if tool_args
        .get("requestSandboxBypass")
        .and_then(Value::as_bool)
        == Some(true)
    {
        let existing = mapped_input
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("");
        let prefixed = format!("Asks to run outside the sandbox. {existing}");
        mapped_input.insert("description".to_string(), Value::String(prefixed));
    }

    json!({
        "session_id": session_id,
        "cwd": cwd,
        "tool_name": mapped_tool,
        "tool_input": Value::Object(mapped_input),
    })
}

#[derive(Debug)]
pub struct CreateError {
    pub status: u16,
    pub message: &'static str,
}

pub struct CopilotApprovals {
    config: Arc<pb_config::ConfigStore>,
    approvals: Arc<ApprovalStore>,
    sessions: Arc<SessionMonitor>,
    entries: Mutex<HashMap<String, Arc<CopilotEntry>>>,
    create_gate: Mutex<()>,
}

impl CopilotApprovals {
    pub fn new(
        config: Arc<pb_config::ConfigStore>,
        approvals: Arc<ApprovalStore>,
        sessions: Arc<SessionMonitor>,
    ) -> Arc<Self> {
        Arc::new(Self {
            config,
            approvals,
            sessions,
            entries: Mutex::new(HashMap::new()),
            create_gate: Mutex::new(()),
        })
    }

    fn prune_locked(map: &mut HashMap<String, Arc<CopilotEntry>>, now: i64) {
        map.retain(|_, e| {
            let s = e.state.lock().unwrap_or_else(|x| x.into_inner());
            s.status == "pending" || (now - s.decided_at) < RETENTION_MS
        });
        while map.len() >= MAX_ENTRIES {
            let oldest = map
                .iter()
                .filter_map(|(k, e)| {
                    let s = e.state.lock().unwrap_or_else(|x| x.into_inner());
                    (s.status != "pending").then(|| (k.clone(), s.decided_at))
                })
                .min_by_key(|(_, at)| *at);
            match oldest {
                Some((k, _)) => {
                    map.remove(&k);
                }
                None => break,
            }
        }
    }

    /// Creates a new Copilot approval entry and starts background phone evaluation (`CopilotApprovals.Create`).
    pub fn create(self: &Arc<Self>, raw_body: &[u8]) -> Result<Value, CreateError> {
        if raw_body.len() > MAX_BODY {
            return Err(CreateError {
                status: 400,
                message: "the body must be JSON of at most 64 KB",
            });
        }
        let parsed: Value = serde_json::from_slice(raw_body).map_err(|_| CreateError {
            status: 400,
            message: "the body must be JSON of at most 64 KB",
        })?;
        let Some(obj) = parsed.as_object() else {
            return Err(CreateError {
                status: 400,
                message: "the body must be a JSON object",
            });
        };

        let raw_id = obj
            .get("request_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !is_uuid_d(raw_id) {
            return Err(CreateError {
                status: 400,
                message: "request_id must be a UUID",
            });
        }
        let request_id = raw_id.to_ascii_lowercase();

        let tool_name = obj
            .get("tool_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if tool_name.is_empty() || tool_name.chars().count() > 100 {
            return Err(CreateError {
                status: 400,
                message: "tool_name is missing or too long",
            });
        }

        let session_id = obj
            .get("session_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let cwd = obj
            .get("cwd")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        if session_id.chars().count() > 200 || cwd.chars().count() > 1000 {
            return Err(CreateError {
                status: 400,
                message: "session_id or cwd is too long",
            });
        }

        let tool_args: Map<String, Value> = match obj.get("tool_args") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(m)) => m.clone(),
            Some(_) => {
                return Err(CreateError {
                    status: 400,
                    message: "tool_args must be an object",
                });
            }
        };

        let timeout_sec = obj
            .get("timeout_sec")
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok())
            .unwrap_or(DEFAULT_TIMEOUT_SEC)
            .clamp(10, 300);

        let now = now_epoch_ms();
        let expires_at = now + i64::from(timeout_sec) * 1000;
        let (cancel_tx, cancel_rx) = watch::channel(false);

        let entry = Arc::new(CopilotEntry {
            request_id: request_id.clone(),
            session_id: session_id.clone(),
            tool_name: tool_name.to_string(),
            created_at: now,
            expires_at,
            last_poll_ms: AtomicI64::new(now),
            state: Mutex::new(EntryState {
                status: "pending",
                decision: None,
                reason: None,
                decided_at: 0,
            }),
            cancel_tx,
        });

        {
            let _gate = self.create_gate.lock().unwrap_or_else(|e| e.into_inner());
            let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            Self::prune_locked(&mut map, now);
            if map.contains_key(&request_id) {
                return Err(CreateError {
                    status: 409,
                    message: "this request_id is already used",
                });
            }
            let pending_count = map.values().filter(|e| e.is_pending()).count();
            if pending_count >= MAX_PENDING {
                return Err(CreateError {
                    status: 429,
                    message: "too many requests are waiting",
                });
            }
            map.insert(request_id.clone(), Arc::clone(&entry));
        }

        let req_json = to_permission_request(&session_id, &cwd, tool_name, &tool_args);
        let me = Arc::clone(self);
        let bg_entry = Arc::clone(&entry);
        tokio::spawn(async move {
            me.run_async(bg_entry, req_json, timeout_sec, cancel_rx).await;
        });

        Ok(entry.poll_json())
    }

    async fn run_async(
        self: Arc<Self>,
        entry: Arc<CopilotEntry>,
        req_json: Value,
        timeout_sec: i32,
        cancel_rx: watch::Receiver<bool>,
    ) {
        let (live, _) = self.config.get_live();
        let claude = live.get("claude");
        let phone_approvals = claude
            .and_then(|c| c.get("phoneApprovals"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if !phone_approvals {
            entry.finish("skipped", None, Some("disabled"));
            return;
        }
        let only_away = claude
            .and_then(|c| c.get("onlyWhenAway"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if only_away && macos_idle_seconds() < 60.0 {
            entry.finish("skipped", None, Some("computer_in_use"));
            return;
        }
        if !self.approvals.phone_connected() {
            entry.finish("skipped", None, Some("no_phone"));
            return;
        }

        // Stale bridge watchdog: if bridge stops polling for >15s, cancel & withdraw phone card
        let wd_entry = Arc::clone(&entry);
        let watchdog = tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(500));
            interval.tick().await;
            loop {
                interval.tick().await;
                if !wd_entry.is_pending() {
                    break;
                }
                let last = wd_entry.last_poll_ms.load(Ordering::Relaxed);
                if now_epoch_ms() - last > STALE_AFTER_MS {
                    let _ = wd_entry.cancel_tx.send(true);
                    break;
                }
            }
        });

        let decision = hooks::handle_permission_decision_cancellable(
            &req_json,
            &self.config,
            &self.approvals,
            &self.sessions,
            SOURCE,
            None,
            timeout_sec,
            Some(cancel_rx.clone()),
        )
        .await;

        watchdog.abort();

        match decision.as_deref() {
            Some("allow" | "always") => {
                entry.finish("approved", Some("approved"), None);
            }
            Some("deny") => {
                entry.finish("denied", Some("denied"), None);
            }
            _ => {
                if *cancel_rx.borrow() {
                    entry.finish("denied", Some("denied"), Some("cancelled"));
                } else {
                    entry.finish("expired", None, Some("timeout"));
                }
            }
        }
    }

    pub fn poll(&self, id: &str, session: &str) -> Option<Value> {
        let key = id.to_ascii_lowercase();
        let entry = {
            let map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&key).cloned()?
        };
        if entry.session_id != session {
            return None;
        }
        entry.last_poll_ms.store(now_epoch_ms(), Ordering::Relaxed);
        Some(entry.poll_json())
    }

    pub fn cancel(&self, id: &str, session: &str) -> bool {
        let key = id.to_ascii_lowercase();
        let Some(entry) = ({
            let map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&key).cloned()
        }) else {
            return false;
        };
        if entry.session_id != session {
            return false;
        }
        entry.finish("denied", Some("denied"), Some("cancelled"));
        let _ = entry.cancel_tx.send(true);
        true
    }

    pub fn history(&self) -> Value {
        let map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let mut items: Vec<(i64, Value)> = map
            .values()
            .filter_map(|e| e.history_item())
            .collect();
        items.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        items.truncate(50);
        let out: Vec<Value> = items.into_iter().map(|(_, v)| v).collect();
        json!({ "items": out })
    }
}
