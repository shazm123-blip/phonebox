//! macOS-parity implementation of the Windows Phone Mic status, mute, and setup endpoints
//! (`PhoneMic.cs`, `PhoneDeviceSetup.cs`, `Program.cs:728-741`).
//!
//! On macOS, `.NET` runs `PhoneMic` without a WASAPI output backend (`_outputFactory == null`):
//! - `GET /api/phone-mic` returns `200 OK` `{ "mic": { ... } }` with `state: "off"`,
//!   reflecting raw `config.phoneMic.enabled` and live `muted`.
//! - `POST /api/phone-mic/mute` toggles or sets `muted` via optional `?muted=true|false`.
//! - `POST /api/phone-mic/setup` returns `200 OK` `{ "ok": false, "message": "The phone mic needs Windows.", "version": null }`.
//! - `/api/state` `"phoneMic"` is always `null` on macOS.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

pub struct PhoneMicState {
    config: Arc<pb_config::ConfigStore>,
    muted: AtomicBool,
}

impl PhoneMicState {
    pub fn new(config: Arc<pb_config::ConfigStore>) -> Arc<Self> {
        let (live, _) = config.get_cached();
        let start_muted = live
            .get("phoneMic")
            .and_then(|m| m.get("startMuted"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Arc::new(Self {
            config,
            muted: AtomicBool::new(start_muted),
        })
    }

    pub fn muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub fn set_muted(&self, muted: bool) -> bool {
        self.muted.store(muted, Ordering::Relaxed);
        muted
    }

    pub fn toggle(&self) -> bool {
        !self.muted.fetch_xor(true, Ordering::Relaxed)
    }

    /// Exact port of `PhoneMic.Status()` on macOS (`PhoneMic.cs:108-125`).
    pub fn status_json(&self) -> Value {
        let (live, _) = self.config.get_cached();
        let enabled = live
            .get("phoneMic")
            .and_then(|m| m.get("enabled"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        json!({
            "mic": {
                "enabled": enabled,
                "level": -90,
                "state": "off",
                "text": "Off",
                "muted": self.muted(),
                "problem": Value::Null,
                "output": Value::Null,
                "outputProblem": Value::Null,
                "bufferedMs": 0,
                "peak": 0,
                "underruns": 0,
                "droppedMs": 0,
                "reconnects": 0,
                "lastRecoveryMs": -1,
                "liveForS": 0,
            }
        })
    }

    /// Exact port of `POST /api/phone-mic/setup` on non-Windows (`Program.cs:737`).
    pub fn setup_json() -> Value {
        json!({
            "ok": false,
            "message": "The phone mic needs Windows.",
            "version": Value::Null,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_mic_macos_status_mute_and_setup_match_dotnet() {
        let tmp = std::env::temp_dir().join(format!("pb-phone-mic-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let cfg_path = tmp.join("config.json");
        std::fs::write(
            &cfg_path,
            r#"{"phoneMic":{"enabled":true,"startMuted":true}}"#,
        )
        .expect("seed cfg");
        let cfg = Arc::new(pb_config::ConfigStore::new(cfg_path));
        let mic = PhoneMicState::new(cfg);

        let st = mic.status_json();
        assert_eq!(st["mic"]["enabled"], true);
        assert_eq!(st["mic"]["state"], "off");
        assert_eq!(st["mic"]["text"], "Off");
        assert_eq!(st["mic"]["level"], -90);
        assert_eq!(st["mic"]["muted"], true);
        assert_eq!(st["mic"]["lastRecoveryMs"], -1);

        assert!(!mic.toggle());
        assert!(!mic.muted());
        assert!(mic.set_muted(true));
        assert!(mic.muted());

        let setup = PhoneMicState::setup_json();
        assert_eq!(setup["ok"], false);
        assert_eq!(setup["message"], "The phone mic needs Windows.");
        assert!(setup["version"].is_null());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
