//! Phone approval queue & native macOS HID idle detector (`ApprovalStore.cs`, `ClaudeHook.cs:732`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::json;
use tokio::sync::oneshot;

use crate::time_util::now_epoch_ms;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state_id: i32, event_type: u32) -> f64;
}

/// Native macOS HID idle duration in seconds (`CGEventSourceSecondsSinceLastEventType`).
/// Replaces `ioreg -c IOHIDSystem -d 4` subprocess (`ClaudeHook.cs:743`).
pub fn macos_idle_seconds() -> f64 {
    // kCGEventSourceStateCombinedSessionState = 0, kCGAnyInputEventType = u32::MAX
    // SAFETY: pure read-only CoreGraphics query.
    let s = unsafe { CGEventSourceSecondsSinceLastEventType(0, u32::MAX) };
    if s.is_finite() && s >= 0.0 { s } else { 0.0 }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalOption {
    pub value: String,
    pub label: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub id: String,
    pub source: String,
    pub session: String,
    pub project: String,
    pub cwd: String,
    pub tool: String,
    pub detail: String,
    pub description: Option<String>,
    pub created_at: i64,
    pub expires_at: i64,
    pub kind: String,
    pub options: Option<Vec<ApprovalOption>>,
    pub custom: bool,
    pub always: bool,
    pub always_not_before: i64,
    pub always_pattern: Option<String>,
    pub high_risk: bool,
    pub reply: bool,
    pub untitled_project: Option<String>,
}

impl Approval {
    pub fn new_id() -> String {
        let mut bytes = [0u8; 6];
        // SAFETY: `arc4random_buf` fills any valid buffer on macOS.
        unsafe { libc::arc4random_buf(bytes.as_mut_ptr().cast(), bytes.len()) };
        let mut out = String::with_capacity(12);
        for b in bytes {
            use std::fmt::Write;
            let _ = write!(out, "{b:02x}");
        }
        out
    }
}

struct PendingEntry {
    token: u64,
    approval: Approval,
    tx: Option<oneshot::Sender<Option<String>>>,
}

/// Exact port of `ApprovalStore` (`agent/PhoneBox.Agent/ApprovalStore.cs`).
pub struct ApprovalStore {
    push: Arc<pb_push::PushStore>,
    config: Arc<pb_config::ConfigStore>,
    phone_last_seen_ms: AtomicI64,
    next_token: AtomicI64,
    pending: Mutex<HashMap<String, PendingEntry>>,
}

impl ApprovalStore {
    pub fn new(push: Arc<pb_push::PushStore>, config: Arc<pb_config::ConfigStore>) -> Arc<Self> {
        Arc::new(Self {
            push,
            config,
            phone_last_seen_ms: AtomicI64::new(0),
            next_token: AtomicI64::new(1),
            pending: Mutex::new(HashMap::new()),
        })
    }

    pub fn mark_phone_seen(&self) {
        self.phone_last_seen_ms
            .store(now_epoch_ms(), Ordering::Relaxed);
    }

    pub fn phone_connected(&self) -> bool {
        let seen = self.phone_last_seen_ms.load(Ordering::Relaxed);
        seen > 0 && (now_epoch_ms() - seen) < 5000
    }

    /// Exact port of `ApprovalStore.LinkVia(bool usb)`: `"USB"`, `"Wi-Fi"`, or `None`.
    pub fn link_via(&self, usb_connected: bool) -> Option<&'static str> {
        if usb_connected {
            Some("USB")
        } else if self.phone_connected() {
            Some("Wi-Fi")
        } else {
            None
        }
    }

    pub fn agent_now(&self) -> i64 {
        now_epoch_ms()
    }

    pub fn snapshot(&self) -> Vec<Approval> {
        let g = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_empty() {
            return Vec::new();
        }
        let now = now_epoch_ms();
        let mut items: Vec<Approval> = g
            .values()
            .map(|p| p.approval.clone())
            .filter(|a| a.expires_at > now)
            .collect();
        drop(g);
        if items.is_empty() {
            return items;
        }
        if items.iter().any(|a| a.source == "WorkBuddy") {
            let (live, _) = self.config.get_cached();
            let share_wb_titles = live
                .get("workBuddy")
                .and_then(|w| w.get("shareSessionTitles"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !share_wb_titles {
                for a in &mut items {
                    if a.source == "WorkBuddy"
                        && let Some(ref plain) = a.untitled_project
                    {
                        a.project = plain.clone();
                    }
                }
            }
        }
        items.sort_by_key(|a| a.created_at);
        items
    }

    /// Sends an approval card to the phone and awaits `"allow"`/`"deny"`/`"always"`/answer or `None`.
    pub async fn ask(&self, approval: Approval) -> Option<String> {
        self.ask_cancellable(approval, None).await
    }

    /// Sends an approval card to the phone with an optional cancellation receiver (used by Copilot CLI bridge).
    pub async fn ask_cancellable(
        &self,
        approval: Approval,
        mut cancel: Option<tokio::sync::watch::Receiver<bool>>,
    ) -> Option<String> {
        if !self.phone_connected() {
            return None;
        }
        if let Some(ref rx) = cancel
            && *rx.borrow()
        {
            return None;
        }
        let now = now_epoch_ms();
        if approval.expires_at <= now {
            return None;
        }
        let wait_ms = (approval.expires_at - now).max(0) as u64;
        let id = approval.id.clone();
        let token = self.next_token.fetch_add(1, Ordering::Relaxed) as u64;
        let (tx, rx) = oneshot::channel();
        {
            let mut g = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            g.insert(
                id.clone(),
                PendingEntry {
                    token,
                    approval,
                    tx: Some(tx),
                },
            );
        }
        self.push.emit("approval", Some(json!({ "id": id })));

        let result = match cancel.as_mut() {
            Some(cancel_rx) => {
                let wait_cancel = async {
                    if *cancel_rx.borrow() {
                        return;
                    }
                    while cancel_rx.changed().await.is_ok() {
                        if *cancel_rx.borrow() {
                            return;
                        }
                    }
                    std::future::pending::<()>().await;
                };
                tokio::select! {
                    res = tokio::time::timeout(Duration::from_millis(wait_ms), rx) => match res {
                        Ok(Ok(val)) => val,
                        _ => None,
                    },
                    _ = wait_cancel => None,
                }
            }
            None => match tokio::time::timeout(Duration::from_millis(wait_ms), rx).await {
                Ok(Ok(val)) => val,
                _ => None,
            },
        };

        {
            let mut g = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if g.get(&id).is_some_and(|e| e.token == token) {
                g.remove(&id);
            }
        }
        self.push.emit("approval-done", Some(json!({ "id": id })));
        result
    }

    /// Applies a phone decision (`allow`, `deny`, `always`, `answer`, `skip`) to a pending card.
    pub fn decide(&self, id: &str, decision: &str, value: Option<&str>) -> bool {
        let now = now_epoch_ms();
        let mut g = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = g.get_mut(id) else {
            return false;
        };
        let a = &entry.approval;
        if a.expires_at <= now {
            return false;
        }

        if a.kind == "question" && a.reply && decision == "skip" {
            return entry.tx.take().is_some_and(|tx| tx.send(None).is_ok());
        }

        let resolved: Option<String> = if a.kind == "question" {
            let raw = value.unwrap_or("");
            let typed = |s: &str| {
                let t = s.trim();
                if t.chars().count() > 500 {
                    t.chars().take(500).collect::<String>()
                } else {
                    t.to_string()
                }
            };
            let has_opts = a.options.as_ref().is_some_and(|o| !o.is_empty());
            if decision == "skip" && !has_opts && !a.custom {
                Some("skip".to_string())
            } else if decision == "answer"
                && !raw.is_empty()
                && let Some(opts) = &a.options
                && let Some(hit) = opts.iter().find(|o| o.value == raw)
            {
                Some(hit.value.clone())
            } else if decision == "answer" && a.custom {
                let t = typed(raw);
                (!t.is_empty()).then_some(t)
            } else {
                None
            }
        } else {
            match decision {
                "allow" | "deny" => Some(decision.to_string()),
                "always" if a.always && now >= a.always_not_before => Some("always".to_string()),
                _ => None,
            }
        };

        let Some(res) = resolved else {
            return false;
        };
        entry.tx.take().is_some_and(|tx| tx.send(Some(res)).is_ok())
    }

    /// Withdraws pending cards answered directly in the desktop terminal/IDE.
    pub fn withdraw(
        &self,
        source: &str,
        session: &str,
        tool: Option<&str>,
        detail: Option<&str>,
        except_tool: Option<&str>,
    ) -> usize {
        let mut g = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let mut count = 0usize;
        for entry in g.values_mut() {
            let a = &entry.approval;
            if a.source != source || a.session != session {
                continue;
            }
            if let Some(t) = tool
                && (a.tool != t || detail.is_some_and(|d| a.detail != d))
            {
                continue;
            }
            if let Some(ex) = except_tool
                && a.tool == ex
            {
                continue;
            }
            if let Some(tx) = entry.tx.take() {
                let _ = tx.send(None);
                count += 1;
            }
        }
        count
    }
}
