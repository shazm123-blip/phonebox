//! Phone-to-computer Dictation endpoint (`Dictation.cs`).
//! Privacy invariant: never log recognized text, keys, or modifiers.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use pb_config::ConfigStore;
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

const MAX_RAW_UTF16: usize = 2000;
const MAX_CLEAN_CHARS: usize = 1000;
const LOCK_TIMEOUT: Duration = Duration::from_secs(2);

const ALLOWED_KEYS: &[&str] = &[
    "enter",
    "backspace",
    "esc",
    "tab",
    "up",
    "down",
    "left",
    "right",
];
const ALLOWED_MODS: &[&str] = &["ctrl", "alt", "shift"];

pub struct DictationService {
    cfg: Arc<ConfigStore>,
    typing_gate: AsyncMutex<()>,
}

pub fn clean_dictation_text(raw: &str) -> String {
    let replaced: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || c == '\u{2028}' || c == '\u{2029}' {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = replaced
        .split(' ')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    collapsed.chars().take(MAX_CLEAN_CHARS).collect()
}

pub fn build_dictation_combo(key: &str, mods: Option<&str>) -> Option<String> {
    let k = key.trim();
    if !ALLOWED_KEYS.contains(&k) {
        return None;
    }
    let mut held: Vec<&str> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    if let Some(m_csv) = mods {
        for raw_m in m_csv.split(',') {
            let m = raw_m.trim();
            if m.is_empty() {
                continue;
            }
            if !ALLOWED_MODS.contains(&m) || !seen.insert(m) {
                return None;
            }
            held.push(m);
        }
    }
    held.push(k);
    Some(held.join("+"))
}

impl DictationService {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            typing_gate: AsyncMutex::new(()),
        }
    }

    fn widget_control_and_enter(
        &self,
        device_id: Option<&str>,
        widget: Option<&str>,
    ) -> (bool, bool) {
        let (live, _) = self.cfg.get_cached();
        let Some(opts) =
            pb_config::widget_edits::find_panel_widget_options(&live, device_id, widget, "dictate")
        else {
            return (false, false);
        };
        let control = opts.get("control").and_then(Value::as_bool) == Some(true);
        let enter = opts.get("enter").and_then(Value::as_bool) == Some(true);
        (control, enter)
    }

    /// `POST /api/dictate?widget=&text=&key=&mods=`.
    pub async fn handle(
        &self,
        device_id: Option<&str>,
        widget: Option<&str>,
        text: Option<&str>,
        key: Option<&str>,
        mods: Option<&str>,
    ) -> (u16, Value) {
        if let Some(k) = key {
            self.press(device_id, widget, k, mods).await
        } else {
            self.type_text(device_id, widget, text.unwrap_or("")).await
        }
    }

    async fn type_text(
        &self,
        device_id: Option<&str>,
        widget: Option<&str>,
        raw_text: &str,
    ) -> (u16, Value) {
        let (control, _) = self.widget_control_and_enter(device_id, widget);
        if !control {
            return (
                403,
                json!({
                    "error": "typing is off: turn on \"Type the text on the computer\" in the dictation widget's settings"
                }),
            );
        }
        if raw_text.encode_utf16().count() > MAX_RAW_UTF16 {
            return (413, json!({ "error": "the text is too long" }));
        }
        let line = clean_dictation_text(raw_text);
        if line.is_empty() {
            return (400, json!({ "error": "nothing to type" }));
        }

        let Ok(_guard) = tokio::time::timeout(LOCK_TIMEOUT, self.typing_gate.lock()).await else {
            return (429, json!({ "error": "still typing the previous text" }));
        };
        let (still_on, press_enter) = self.widget_control_and_enter(device_id, widget);
        if !still_on {
            return (403, json!({ "error": "typing was turned off" }));
        }

        let payload = if press_enter {
            line
        } else {
            format!("{line} ")
        };
        let typed = tokio::task::spawn_blocking(move || pb_mac::input::type_text(&payload)).await;
        match typed {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return (500, json!({ "error": "the computer refused the typing" })),
            Err(_) => return (500, json!({ "error": "the text could not be typed" })),
        }
        if press_enter {
            let ent = tokio::task::spawn_blocking(|| pb_mac::input::send_keys("enter")).await;
            match ent {
                Ok(Ok(())) => {}
                Ok(Err(_)) => {
                    return (
                        500,
                        json!({ "error": "the computer refused the Enter key" }),
                    );
                }
                Err(_) => return (500, json!({ "error": "the text could not be typed" })),
            }
        }
        (200, json!({ "ok": true }))
    }

    async fn press(
        &self,
        device_id: Option<&str>,
        widget: Option<&str>,
        key: &str,
        mods: Option<&str>,
    ) -> (u16, Value) {
        let (control, _) = self.widget_control_and_enter(device_id, widget);
        if !control {
            return (
                403,
                json!({
                    "error": "typing is off: turn on \"Type the text on the computer\" in the dictation widget's settings"
                }),
            );
        }
        let Some(combo) = build_dictation_combo(key, mods) else {
            return (
                400,
                json!({ "error": "not a key the dictation widget can press" }),
            );
        };

        let Ok(_guard) = tokio::time::timeout(LOCK_TIMEOUT, self.typing_gate.lock()).await else {
            return (429, json!({ "error": "still typing the previous text" }));
        };
        let (still_on, _) = self.widget_control_and_enter(device_id, widget);
        if !still_on {
            return (403, json!({ "error": "typing was turned off" }));
        }

        match tokio::task::spawn_blocking(move || pb_mac::input::send_keys(&combo)).await {
            Ok(Ok(())) => (200, json!({ "ok": true })),
            Ok(Err(_)) => (500, json!({ "error": "the computer refused the key" })),
            Err(_) => (500, json!({ "error": "the key could not be pressed" })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_dictation_text_and_validates_key_combos() {
        assert_eq!(
            clean_dictation_text("  hello\n\tworld\u{2028}there  "),
            "hello world there"
        );
        assert_eq!(
            build_dictation_combo("backspace", Some("ctrl,shift")).as_deref(),
            Some("ctrl+shift+backspace")
        );
        assert!(build_dictation_combo("enter", Some("cmd")).is_none());
        assert!(build_dictation_combo("enter", Some("ctrl,ctrl")).is_none());
        assert!(build_dictation_combo("a", None).is_none());
    }
}
