//! macOS phone notification bridge with OTP auto-copy, deduplication, burst coalescing, and safe `osascript` delivery.
//!
//! Direct port of `NotificationBridge.cs`, `Unix/OsaScriptNotifier.cs`, and `BridgeApi.cs` notification parsing.
//! Notification bodies are held in memory only and never written to disk or logged.

use std::collections::{HashMap, VecDeque};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::process::Command;
use tokio::sync::Notify;

use crate::clipboard::ClipboardBridge;
use crate::otp;
use crate::util::now_epoch_ms;

const MAX_TITLE: usize = 200;
const MAX_TEXT: usize = 2000;
const MAX_APP: usize = 100;
const MAX_QUEUED: usize = 50;
const BURST_LIMIT: usize = 10;
const BURST_WINDOW_MS: i64 = 10_000;
const MAX_REMEMBERED: usize = 500;
const OSASCRIPT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct PhoneNotification {
    pub key: String,
    pub app: String,
    pub package: String,
    pub title: String,
    pub text: String,
    pub category: String,
    pub time: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyResult {
    Queued,
    Duplicate,
    Off,
}

#[derive(Debug, Clone)]
struct Post {
    title: String,
    subtitle: String,
    body: String,
}

#[derive(Default)]
struct AppWindow {
    times: Vec<i64>,
    held: usize,
    held_since: i64,
}

struct BridgeInner {
    queue: VecDeque<Post>,
    seen: HashMap<String, [u8; 32]>,
    seen_order: VecDeque<String>,
    windows: HashMap<String, AppWindow>,
}

pub struct NotificationBridge {
    config: Arc<pb_config::ConfigStore>,
    clipboard: Option<Arc<ClipboardBridge>>,
    inner: Mutex<BridgeInner>,
    wake: Notify,
}

fn cut(s: &str, max_chars: usize) -> String {
    let clean = s.replace('\0', " ");
    let mut chars = clean.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        let mut trimmed: String = clean.chars().take(max_chars.saturating_sub(1)).collect();
        trimmed.push('…');
        trimmed
    } else {
        collected
    }
}

fn sha256_notification(title: &str, text: &str, category: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(title.as_bytes());
    h.update(b"\n");
    h.update(text.as_bytes());
    h.update(b"\n");
    h.update(category.as_bytes());
    h.finalize().into()
}

/// Builds injection-safe `osascript` arguments: `-e <line>... -- <body> <title> <subtitle>`.
pub fn build_osascript_args(title: &str, subtitle: &str, body: &str) -> Vec<String> {
    vec![
        "-e".to_string(),
        "on run argv".to_string(),
        "-e".to_string(),
        "display notification (item 1 of argv) with title (item 2 of argv) subtitle (item 3 of argv)".to_string(),
        "-e".to_string(),
        "end run".to_string(),
        "--".to_string(),
        body.to_string(),
        title.to_string(),
        subtitle.to_string(),
    ]
}

async fn post_osascript(post: &Post) -> bool {
    let args = build_osascript_args(&post.title, &post.subtitle, &post.body);
    let fut = Command::new("/usr/bin/osascript")
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status();
    matches!(
        tokio::time::timeout(OSASCRIPT_TIMEOUT, fut).await,
        Ok(Ok(status)) if status.success()
    )
}

impl NotificationBridge {
    pub fn new(
        config: Arc<pb_config::ConfigStore>,
        clipboard: Option<Arc<ClipboardBridge>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            config,
            clipboard,
            inner: Mutex::new(BridgeInner {
                queue: VecDeque::new(),
                seen: HashMap::new(),
                seen_order: VecDeque::new(),
                windows: HashMap::new(),
            }),
            wake: Notify::new(),
        })
    }

    fn bridge_flags(&self) -> (bool, bool) {
        let (cfg, _) = self.config.get_cached();
        let b = cfg.get("bridge").and_then(serde_json::Value::as_object);
        let notifications = b
            .and_then(|o| o.get("notifications"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let copy_codes = b
            .and_then(|o| o.get("copyCodes"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        (notifications, notifications && copy_codes)
    }

    pub fn enabled(&self) -> bool {
        self.bridge_flags().0
    }

    pub fn receive(&self, n: &PhoneNotification, device_id: Option<&str>) -> NotifyResult {
        let (enabled, codes_active) = self.bridge_flags();
        if !enabled {
            return NotifyResult::Off;
        }
        let is_call = matches!(n.category.as_str(), "call" | "missed_call");
        let app_raw = if n.app.trim().is_empty() {
            &n.package
        } else {
            &n.app
        };
        let app = cut(app_raw, MAX_APP);
        let title = cut(&n.title, MAX_TITLE);
        let text = cut(&n.text, MAX_TEXT);
        let now = now_epoch_ms();

        {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let seen_key = format!("{}|{}", device_id.unwrap_or(""), n.key);
            let hash = sha256_notification(&title, &text, &n.category);
            if st.seen.get(&seen_key) == Some(&hash) {
                return NotifyResult::Duplicate;
            }
            if !st.seen.contains_key(&seen_key) {
                st.seen_order.push_back(seen_key.clone());
                while st.seen_order.len() > MAX_REMEMBERED {
                    if let Some(old_k) = st.seen_order.pop_front() {
                        st.seen.remove(&old_k);
                    }
                }
            }
            st.seen.insert(seen_key, hash);
        }

        // Extract and auto-copy OTP immediately before queueing notification
        let mut code_copied = false;
        if !is_call
            && codes_active
            && let Some(ref clip) = self.clipboard
        {
            let from_text = otp::search(&n.text);
            let code = from_text.code.or_else(|| {
                if from_text.ambiguous {
                    None
                } else {
                    otp::find(&n.title)
                }
            });
            if let Some(c) = code
                && clip.write_local_only(&c)
            {
                code_copied = true;
            }
        }

        let mut parts = Vec::new();
        if n.category == "call" {
            parts.push("Incoming call".to_string());
        } else if (n.category == "missed_call" || !title.is_empty()) && !app.is_empty() {
            parts.push(app.clone());
        }
        if code_copied {
            parts.push("Code copied".to_string());
        }
        let post = Post {
            title: if title.is_empty() { app.clone() } else { title },
            subtitle: parts.join(" · "),
            body: text,
        };

        {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let win = st.windows.entry(app).or_default();
            win.times.retain(|&t| now - t < BURST_WINDOW_MS);
            if win.times.len() >= BURST_LIMIT {
                if win.held == 0 {
                    win.held_since = now;
                }
                win.held += 1;
            } else {
                win.times.push(now);
                st.queue.push_back(post);
                while st.queue.len() > MAX_QUEUED {
                    st.queue.pop_front();
                }
            }
        }
        self.wake.notify_one();
        NotifyResult::Queued
    }

    fn next_summary_delay(&self) -> Option<Duration> {
        let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_epoch_ms();
        let mut soonest: Option<i64> = None;
        for w in st.windows.values() {
            if w.held > 0 {
                let rem = (w.held_since + BURST_WINDOW_MS - now).max(0);
                soonest = Some(soonest.map_or(rem, |cur| cur.min(rem)));
            }
        }
        soonest.map(|ms| Duration::from_millis(ms as u64))
    }

    async fn drain(&self) {
        loop {
            if !self.enabled() {
                let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                st.queue.clear();
                st.windows.clear();
                return;
            }
            let next = {
                let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                st.queue.pop_front()
            };
            let Some(post) = next else {
                break;
            };
            let _ = post_osascript(&post).await;
        }
        let due: Vec<(String, usize)> = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let now = now_epoch_ms();
            let mut due = Vec::new();
            for (app, w) in &mut st.windows {
                if w.held > 0 && now - w.held_since >= BURST_WINDOW_MS {
                    due.push((app.clone(), w.held));
                    w.held = 0;
                }
            }
            st.windows
                .retain(|_, w| w.held > 0 || w.times.iter().any(|&t| now - t < BURST_WINDOW_MS));
            due
        };
        for (app, count) in due {
            if !self.enabled() {
                return;
            }
            let summary = Post {
                title: format!("{count} more from {app}"),
                subtitle: String::new(),
                body: String::new(),
            };
            let _ = post_osascript(&summary).await;
        }
    }

    /// Event-driven worker: completely asleep (`Notify::notified`) with 0 wakeups/s until a notification arrives!
    pub fn spawn(self: &Arc<Self>) {
        let this = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                match this.next_summary_delay() {
                    Some(delay) => {
                        tokio::select! {
                            _ = this.wake.notified() => {}
                            _ = tokio::time::sleep(delay) => {}
                        }
                    }
                    None => {
                        this.wake.notified().await;
                    }
                }
                this.drain().await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osascript_args_isolate_untrusted_text_after_double_dash() {
        let args = build_osascript_args("-e evil", "Sub", "Body");
        let dd = args.iter().position(|a| a == "--").unwrap();
        assert_eq!(&args[dd + 1..], &["Body", "-e evil", "Sub"]);
    }

    #[test]
    fn notification_bridge_dedups_and_extracts_otp_to_private_pasteboard() {
        let tmp = std::env::temp_dir().join(format!("pb-notif-cfg-{}.json", std::process::id()));
        std::fs::write(
            &tmp,
            r#"{"bridge":{"clipboard":true,"notifications":true,"copyCodes":true}}"#,
        )
        .unwrap();
        let cfg = Arc::new(pb_config::ConfigStore::new(tmp.clone()));
        let pb_name = format!("net.oxog.phonebox.notif.{}", std::process::id());
        let pb = crate::clipboard::MacPasteboard::named(&pb_name).unwrap();
        let stream = crate::clipboard::BridgeStream::new();
        let clip = ClipboardBridge::new(pb, cfg.clone(), stream.clone());
        let notif = NotificationBridge::new(cfg, Some(clip.clone()));

        let msg = PhoneNotification {
            key: "k1".into(),
            app: "Messages".into(),
            package: "com.sms".into(),
            title: "Bank".into(),
            text: "Your login code is 918273".into(),
            category: "message".into(),
            time: now_epoch_ms(),
        };
        assert_eq!(notif.receive(&msg, Some("p1")), NotifyResult::Queued);
        // Duplicate is ignored
        assert_eq!(notif.receive(&msg, Some("p1")), NotifyResult::Duplicate);
        // OTP code was written locally to clipboard, without echoing to bridge stream
        assert_eq!(clip.read_local_text(), "918273");
        assert!(stream.since(0, None).is_empty());

        let _ = std::fs::remove_file(tmp);
    }
}
