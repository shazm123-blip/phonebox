//! `ConfigStore`, `SettingsSecrets`, template expansion, and macOS settings API logic.

pub mod endpoint;
pub mod icons;
pub mod jsonc;
pub mod media_assets;
mod panel;
pub mod paths;
mod persistence;
pub mod widget_edits;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};

use serde_json::{Map, Value, json};

pub const CONFLICT_ERROR: &str = "Settings were changed elsewhere; reload the page and save again.";

/// Secret fields stripped from `GET /api/settings` when caller is not the desktop settings page (`SettingsSecrets.cs:17-26`).
const SECRET_FIELDS: &[(&str, &str)] = &[
    ("lan", "token"),
    ("lan", "webhookToken"),
    ("homeAssistant", "token"),
    ("obs", "password"),
    ("discord", "clientSecret"),
    ("steam", "apiKey"),
    ("controls", "spotifyToken"),
    ("controls", "spotifyRefreshToken"),
    ("controls", "plexToken"),
    ("photos", "immichKey"),
];

pub fn is_settings_page(
    local_port: bool,
    sec_fetch_site: Option<&str>,
    sec_fetch_mode: Option<&str>,
    sec_fetch_dest: Option<&str>,
) -> bool {
    local_port
        && sec_fetch_site == Some("same-origin")
        && sec_fetch_mode == Some("cors")
        && sec_fetch_dest == Some("empty")
}

/// Redacts secrets from settings JSON for non-settings-page callers (`SettingsSecrets.Redact`).
pub fn redact_secrets(obj: &mut Map<String, Value>) {
    for &(section, field) in SECRET_FIELDS {
        if let Some(Value::Object(sec)) = obj.get_mut(section) {
            sec.remove(field);
        }
    }
}

const ROW_SECRETS: [(&str, &str, &str, &str); 4] = [
    ("klipper", "printers", "apiKey", "apiKeySet"),
    ("bambu", "printers", "accessCode", "accessCodeSet"),
    ("octoPrint", "printers", "apiKey", "apiKeySet"),
    ("mail", "accounts", "password", "passwordSet"),
];

const WRITE_ONLY_FIELDS: &[(&str, &str, &str)] = &[
    ("mqtt", "password", "passwordSet"),
    ("slack", "token", "tokenSet"),
    ("ollama", "apiKey", "apiKeySet"),
    ("zai", "apiKey", "apiKeySet"),
    ("minimax", "apiKey", "apiKeySet"),
    ("jellyfin", "apiKey", "apiKeySet"),
    ("trello", "key", "keySet"),
    ("trello", "token", "tokenSet"),
    ("gitea", "token", "tokenSet"),
];

// Merge handles case-insensitive keys that have defaults. Optional credentials and
// array elements have no defaults, so canonicalize them before redaction and restore.
fn normalize_credentials(cfg: &mut Map<String, Value>) {
    fn canonicalize(m: &mut Map<String, Value>, key: &str) {
        if !m.contains_key(key)
            && let Some(other) = m.keys().find(|k| k.eq_ignore_ascii_case(key)).cloned()
            && let Some(value) = m.shift_remove(&other)
        {
            m.insert(key.into(), value);
        }
        m.retain(|k, _| k == key || !k.eq_ignore_ascii_case(key));
    }
    for &(section, field) in SECRET_FIELDS {
        if let Some(Value::Object(m)) = cfg.get_mut(section) {
            canonicalize(m, field);
        }
    }
    for &(section, field, flag) in WRITE_ONLY_FIELDS {
        if let Some(Value::Object(m)) = cfg.get_mut(section) {
            canonicalize(m, field);
            canonicalize(m, flag);
        }
    }
    for (section, list, field, flag) in ROW_SECRETS {
        if let Some(rows) = cfg
            .get_mut(section)
            .and_then(|s| s.get_mut(list))
            .and_then(Value::as_array_mut)
        {
            for m in rows.iter_mut().filter_map(Value::as_object_mut) {
                for key in [
                    "name", "host", "serial", "username", "startTls", "port", field, flag,
                ] {
                    canonicalize(m, key);
                }
            }
        }
    }
}

/// Applies write-only redactions (`passwordSet`, `tokenSet`, `apiKeySet`, `keySet`, `accessCodeSet`)
/// matching `Program.cs:513-524`.
pub fn redact_write_only(obj: &mut Map<String, Value>) {
    let replace_secret = |sec: &mut Map<String, Value>, secret_key: &str, flag_key: &str| {
        let is_set = sec
            .remove(secret_key)
            .and_then(|v| v.as_str().map(|s| !s.trim().is_empty()))
            .unwrap_or(false);
        sec.insert(flag_key.to_string(), Value::Bool(is_set));
    };

    for &(section, field, flag) in WRITE_ONLY_FIELDS {
        if let Some(Value::Object(m)) = obj.get_mut(section) {
            replace_secret(m, field, flag);
        }
    }
    for (section, list_key, secret_key, flag_key) in ROW_SECRETS {
        if let Some(Value::Object(sec)) = obj.get_mut(section)
            && let Some(Value::Array(items)) = sec.get_mut(list_key)
        {
            for item in items {
                if let Value::Object(m) = item {
                    replace_secret(m, secret_key, flag_key);
                }
            }
        }
    }
}

/// Loads templates from embedded `pb-assets` `templates.json`.
fn templates() -> &'static Vec<Value> {
    static CACHE: OnceLock<Vec<Value>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let asset = pb_assets::lookup("templates.json").expect("templates.json embedded");
        let raw = pb_assets::inflate(asset.gzipped).expect("inflate templates.json");
        serde_json::from_slice(&raw).expect("parse templates.json")
    })
}

/// Loads widget `(minW, minH)` bounds from embedded `widgets.json`.
fn widget_bounds() -> &'static HashMap<String, (i64, i64)> {
    static CACHE: OnceLock<HashMap<String, (i64, i64)>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let asset = pb_assets::lookup("widgets.json").expect("widgets.json embedded");
        let raw = pb_assets::inflate(asset.gzipped).expect("inflate widgets.json");
        let arr: Vec<Value> = serde_json::from_slice(&raw).expect("parse widgets.json");
        arr.into_iter()
            .filter_map(|w| {
                let ty = w.get("type")?.as_str()?.to_string();
                let mw = w.get("minW").and_then(Value::as_i64).unwrap_or(1);
                let mh = w.get("minH").and_then(Value::as_i64).unwrap_or(1);
                Some((ty, (mw, mh)))
            })
            .collect()
    })
}

fn find_template(id: &str) -> Option<&'static Value> {
    templates()
        .iter()
        .find(|t| t.get("id").and_then(Value::as_str) == Some(id))
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in s.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn unique_id(base: &str, used: &mut HashSet<String>) -> String {
    if used.insert(base.to_string()) {
        return base.to_string();
    }
    for i in 2.. {
        let cand = format!("{base}-{i}");
        if used.insert(cand.clone()) {
            return cand;
        }
    }
    unreachable!()
}

/// Default `AgentConfig` skeleton with exact C# property declaration order matching `ConfigStore.WriteOpts`.
pub fn default_config_object() -> Map<String, Value> {
    static DEFAULT: OnceLock<Map<String, Value>> = OnceLock::new();
    DEFAULT
        .get_or_init(|| {
            const DEFAULT_CONFIG_JSON: &str = r##"{
        "codexBar": {
            "providers": ["claude", "codex", "antigravity", "grok", "vibe"],
            "rotate": true,
            "pageSize": 2,
            "rotateInterval": 8,
            "codexLiveQuota": false
        },
        "controls": {
            "allowListening": false,
            "listenDevice": "",
            "allowPower": false,
            "allowOnlineRadioLogos": false,
            "linuxLevels": false,
            "linuxListening": false,
            "actions": [],
            "profiles": [],
            "plexPlayerUrl": "http://127.0.0.1:32500"
        },
        "deviceSerial": null,
        "ignoredDeviceSerials": [],
        "port": 8765,
        "libreHardwareMonitorPort": 8085,
        "nvidiaSmi": true,
        "weather": {
            "city": "Tallinn",
            "lat": 59.437,
            "lon": 24.745,
            "unit": "celsius",
            "model": ""
        },
        "ping": {
            "host": "1.1.1.1",
            "adapters": []
        },
        "night": {
            "enabled": true,
            "start": "00:30",
            "end": "07:30",
            "brightness": 0.02,
            "torch": "off",
            "torchMin": 5
        },
        "display": {
            "wallpaper": {
                "dim": 45,
                "blur": 0,
                "cropX": 50,
                "cropY": 50,
                "cropZoom": 100
            },
            "language": "auto",
            "showSeconds": true,
            "weekStart": "monday",
            "networkSpeedUnit": "bytes",
            "hour12": false,
            "idleReturnSec": 90,
            "vibrate": true,
            "confirmHighRiskSecondTap": true,
            "finishVibrationPattern": "default",
            "finishVibrationStrength": "default",
            "finishToast": true,
            "finishToastSec": 3,
            "finishSound": false,
            "approvalSound": false,
            "notifySound": false,
            "finishTone": "rising",
            "approvalTone": "beeps",
            "notifyTone": "beeps",
            "finishSoundVolume": 70,
            "volumeKeys": true,
            "standby": "off",
            "standbyGraceSec": 30,
            "orientation": "landscape",
            "tabletRows": false,
            "theme": "default",
            "eInk": false,
            "noShadows": false,
            "widgetFill": 100,
            "accent": "#2dd4bf",
            "artTint": true,
            "autoBrightness": false,
            "nightWhenDark": false,
            "nightWhenUnreachable": false,
            "unreachableNightDelayMin": 5,
            "proximityWake": true,
            "pixelShift": false,
            "pixelShiftDistance": 2,
            "controlsTop": false,
            "controlsSide": "none",
            "pageBar": "dots",
            "pageBarSide": "bottom",
            "idleDimMin": 0,
            "pin": false,
            "homeScreen": false,
            "keepAwake": true,
            "openOnConnect": true,
            "followComputerLock": false,
            "wakeOnUnlock": false,
            "lockPhoneWithShortcut": false,
            "switchCountdownSec": 3,
            "touchGraceSec": 20,
            "minDwellSec": 15,
            "holdMaxMin": 30,
            "rotationEnabled": false,
            "rotationSec": 15
        },
        "lan": {
            "enabled": false,
            "port": 8766,
            "extraHosts": []
        },
        "wifiAdb": {
            "autoConnect": false
        },
        "updates": {
            "auto": true,
            "repo": ""
        },
        "claude": {
            "phoneApprovals": true,
            "timeoutSec": 90,
            "shareConversation": false,
            "onlyWhenAway": false,
            "replyOnStop": false,
            "answerQuestions": false,
            "typedAnswers": false,
            "shareSessionTitles": false,
            "watchWsl": false,
            "extraCredentialDirs": []
        },
        "stocks": [],
        "workBuddy": {
            "phoneApprovals": false,
            "answerElicitations": false,
            "sessions": false,
            "showProgress": false,
            "showUsage": false,
            "shareSessionTitles": false,
            "progressDetail": "off",
            "timeoutSec": 90,
            "onlyWhenAway": false,
            "alwaysAllow": false,
            "alwaysCountdownSec": 10
        },
        "cursor": {
            "sessions": false,
            "watchWsl": false,
            "phoneApprovals": false
        },
        "bridge": {
            "clipboard": false,
            "notifications": false,
            "copyCodes": false
        },
        "computerNotifications": {
            "enabled": false,
            "apps": [],
            "titleOnly": false
        },
        "batteries": {
            "corsair": false
        },
        "pi": {
            "sessions": false,
            "shareSessionTitles": false,
            "phoneApprovals": false
        },
        "gentleShell": {
            "sessions": false,
            "shareSessionTitles": false,
            "phoneApprovals": false
        },
        "antigravity": {
            "sessions": false,
            "shareSessionTitles": false
        },
        "vibe": {
            "sessions": false,
            "shareSessionTitles": false,
            "phoneApprovals": false,
            "timeoutSec": 90
        },
        "zcode": {
            "sessions": false,
            "shareSessionTitles": false
        },
        "minimaxCode": {
            "sessions": false,
            "shareSessionTitles": false
        },
        "commandCode": {
            "sessions": false,
            "shareSessionTitles": false
        },
        "hermes": {
            "sessions": false,
            "shareSessionTitles": false,
            "office": false,
            "shareTaskTitles": false,
            "taskLimit": 24
        },
        "cline": {
            "sessions": false,
            "shareSessionTitles": false
        },
        "llamaSwap": {
            "url": "",
            "refreshSeconds": 60
        },
        "opencode": {
            "phoneApprovals": false,
            "sessions": false,
            "timeoutSec": 90,
            "onlyWhenAway": false,
            "alwaysCountdownSec": 10,
            "watchWsl": false,
            "shareSessionTitles": false
        },
        "pages": [],
        "shortcuts": [],
        "rules": [],
        "charge": {
            "enabled": false,
            "reminders": false,
            "reminderAutoDismiss": false,
            "min": 50,
            "max": 80,
            "method": "ha"
        },
        "phones": [],
        "blockedPhoneIds": [],
        "calendars": [],
        "feeds": [],
        "photos": {
            "source": "folder",
            "folder": "",
            "subfolders": true,
            "immichUrl": "",
            "immichAlbum": "",
            "immichAlbumName": ""
        },
        "cameras": {
            "ffmpeg": "",
            "sources": [],
            "desktop": false,
            "desktopOverWifi": false,
            "extensions": []
        },
        "homeAssistant": {},
        "obs": {
            "enabled": false,
            "url": "ws://127.0.0.1:4455"
        },
        "discord": {
            "enabled": false,
            "allowControl": false,
            "screenShare": false,
            "chat": false
        },
        "console": {
            "profiles": []
        },
        "steam": {
            "enabled": false
        },
        "slack": {
            "enabled": false
        },
        "ollama": {},
        "zai": {},
        "minimax": {},
        "mqtt": {
            "enabled": false,
            "port": 1883,
            "transport": "tcp",
            "webSocketPath": "/mqtt",
            "tls": false,
            "keepAliveSec": 60,
            "cleanSession": true,
            "willQos": 0,
            "willRetain": false,
            "subscriptions": [],
            "actions": []
        },
        "klipper": {
            "enabled": false,
            "printers": []
        },
        "bambu": {
            "enabled": false,
            "printers": []
        },
        "octoPrint": {
            "enabled": false,
            "printers": []
        },
        "websites": {
            "enabled": false,
            "everySec": 60,
            "sites": []
        },
        "trello": {
            "enabled": false
        },
        "gitea": {
            "enabled": false
        },
        "mail": {
            "enabled": false,
            "everySec": 120,
            "accounts": []
        },
        "jellyfin": {
            "enabled": false
        },
        "computerTime": {
            "enabled": false,
            "idleMin": 5,
            "ignore": []
        },
        "phoneMic": {
            "enabled": false,
            "source": "mic-camcorder",
            "endpoint": "CABLE Input",
            "latencyMs": 50,
            "maxBufferMs": 150,
            "gain": 1,
            "startMuted": false
        }
    }"##;
            let val: Value =
                serde_json::from_str(DEFAULT_CONFIG_JSON).expect("valid default config");
            match val {
                Value::Object(mut m) => {
                    m.get_mut("updates").expect("default update settings")["repo"] =
                        json!(paths::UPDATE_REPO);
                    m
                }
                _ => unreachable!(),
            }
        })
        .clone()
}

/// Deep-merges `src` into `dst` (case-insensitive key matching, preserving `dst`'s key order).
/// Omits `null` values (`DefaultIgnoreCondition = WhenWritingNull`).
fn merge_object(dst: &mut Map<String, Value>, src: &Map<String, Value>) {
    for (sk, sv) in src {
        if sv.is_null() {
            // Remove null optional fields (WhenWritingNull)
            if dst.contains_key(sk) {
                dst.shift_remove(sk);
            } else if let Some(existing_key) =
                dst.keys().find(|dk| dk.eq_ignore_ascii_case(sk)).cloned()
            {
                dst.shift_remove(&existing_key);
            }
            continue;
        }
        if let Some(slot) = dst.get_mut(sk) {
            match (slot, sv) {
                (Value::Object(d_obj), Value::Object(s_obj)) => {
                    merge_object(d_obj, s_obj);
                }
                (slot, new_v) => {
                    *slot = new_v.clone();
                }
            }
        } else if let Some(ek) = dst.keys().find(|dk| dk.eq_ignore_ascii_case(sk)).cloned() {
            match (dst.get_mut(&ek), sv) {
                (Some(Value::Object(d_obj)), Value::Object(s_obj)) => {
                    merge_object(d_obj, s_obj);
                }
                (Some(slot), new_v) => {
                    *slot = new_v.clone();
                }
                _ => {}
            }
        } else {
            dst.insert(sk.clone(), sv.clone());
        }
    }
}

fn strip_nulls_in_place(val: &mut Value) {
    match val {
        Value::Object(m) => {
            m.retain(|_, v| !v.is_null());
            for v in m.values_mut() {
                strip_nulls_in_place(v);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                strip_nulls_in_place(v);
            }
        }
        _ => {}
    }
}

// Persist the full local schema. Only the phone projection may discard private fields.
fn preserve_fields(out: &mut Map<String, Value>, raw: &Map<String, Value>) {
    for (k, v) in raw {
        if !out.contains_key(k) {
            out.insert(k.clone(), v.clone());
        }
    }
}

fn normalize_pages(raw_pages: Option<&Value>) -> Value {
    let input_list: Vec<Value> = match raw_pages {
        Some(Value::Array(arr)) if !arr.is_empty() => {
            arr.iter().filter(|p| p.is_object()).cloned().collect()
        }
        _ => [
            "home", "ai", "ai-usage", "work", "system", "thermal", "procs", "deck", "music",
        ]
        .into_iter()
        .map(|t| json!({ "template": t }))
        .collect(),
    };

    let bounds = widget_bounds();
    let mut page_ids = HashSet::new();
    let mut out_pages = Vec::with_capacity(input_list.len());

    for raw_p in input_list {
        let Some(p_obj) = raw_p.as_object() else {
            continue;
        };
        let tpl_id = p_obj
            .get("template")
            .or_else(|| p_obj.get("type"))
            .and_then(Value::as_str);
        let tpl = tpl_id.and_then(find_template);

        let title = p_obj
            .get("title")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| tpl.and_then(|t| t.get("title").and_then(Value::as_str)))
            .unwrap_or("Page")
            .trim()
            .to_string();

        let icon = p_obj
            .get("icon")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| tpl.and_then(|t| t.get("icon").and_then(Value::as_str)))
            .unwrap_or("▫️")
            .to_string();

        let enabled = p_obj
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);

        let raw_id = p_obj
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| tpl.and_then(|t| t.get("id").and_then(Value::as_str)))
            .unwrap_or(&title);
        let id_slug = {
            let s = slug(raw_id);
            if s.is_empty() { "page".to_string() } else { s }
        };
        let page_id = unique_id(&id_slug, &mut page_ids);

        let raw_widgets = match p_obj.get("widgets").and_then(Value::as_array) {
            Some(ws) if !ws.is_empty() => ws.clone(),
            _ => tpl
                .and_then(|t| t.get("widgets").and_then(Value::as_array))
                .cloned()
                .unwrap_or_default(),
        };

        let mut widget_ids = HashSet::new();
        let mut out_widgets = Vec::new();
        for rw in raw_widgets {
            let Some(w_obj) = rw.as_object() else {
                continue;
            };
            let Some(wtype) = w_obj.get("type").and_then(Value::as_str) else {
                continue;
            };
            let (min_w, min_h) = bounds.get(wtype).copied().unwrap_or((1, 1));
            let w_base = w_obj
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(wtype);
            let w_slug = {
                let s = slug(w_base);
                if s.is_empty() { wtype.to_string() } else { s }
            };
            let wid = unique_id(&w_slug, &mut widget_ids);

            let w = w_obj
                .get("w")
                .and_then(Value::as_i64)
                .unwrap_or(min_w)
                .clamp(min_w.min(12), 12);
            let h = w_obj
                .get("h")
                .and_then(Value::as_i64)
                .unwrap_or(min_h)
                .clamp(min_h.min(18), 18);
            let x = w_obj
                .get("x")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .clamp(0, 12 - w);
            let y = w_obj
                .get("y")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .clamp(0, 18 - h);

            let mut wm = Map::new();
            wm.insert("id".to_string(), Value::String(wid));
            wm.insert("type".to_string(), Value::String(wtype.to_string()));
            wm.insert("x".to_string(), Value::from(x));
            wm.insert("y".to_string(), Value::from(y));
            wm.insert("w".to_string(), Value::from(w));
            wm.insert("h".to_string(), Value::from(h));
            if let Some(opts) = w_obj.get("options")
                && !opts.is_null()
            {
                wm.insert("options".to_string(), opts.clone());
            }
            preserve_fields(&mut wm, w_obj);
            out_widgets.push(Value::Object(wm));
        }

        let mut pm = Map::new();
        pm.insert("id".to_string(), Value::String(page_id));
        pm.insert("title".to_string(), Value::String(title));
        pm.insert("icon".to_string(), Value::String(icon));
        pm.insert("enabled".to_string(), Value::Bool(enabled));
        pm.insert("widgets".to_string(), Value::Array(out_widgets));
        preserve_fields(&mut pm, p_obj);
        // An expanded template is a concrete page. Do not resurrect deleted widgets on reload.
        if tpl.is_some() {
            pm.shift_remove("template");
            pm.shift_remove("type");
        }
        normalize_page_photo_bg(&mut pm);
        out_pages.push(Value::Object(pm));
    }

    Value::Array(out_pages)
}

fn clamp_int_field(obj: &mut Map<String, Value>, key: &str, min: i64, max: i64, default: i64) {
    let v = obj
        .get(key)
        .and_then(|v| {
            v.as_i64().or_else(|| {
                v.as_f64()
                    .filter(|f| f.is_finite())
                    .map(|f| f.round() as i64)
            })
        })
        .unwrap_or(default)
        .clamp(min, max);
    obj.insert(key.to_string(), Value::from(v));
}

fn clamp_num_field(obj: &mut Map<String, Value>, key: &str, min: f64, max: f64, default: f64) {
    let v = obj
        .get(key)
        .and_then(Value::as_f64)
        .filter(|f| f.is_finite())
        .unwrap_or(default)
        .clamp(min, max);
    let val = if v.fract() == 0.0 && v >= (i64::MIN as f64) && v <= (i64::MAX as f64) {
        Value::from(v as i64)
    } else {
        json!(v)
    };
    obj.insert(key.to_string(), val);
}

fn normalize_page_photo_bg(pm: &mut Map<String, Value>) {
    let Some(Value::Object(mut bg)) = pm.shift_remove("photoBg") else {
        return;
    };
    let enabled = bg.get("enabled").and_then(Value::as_bool).unwrap_or(false);
    let source = if bg.get("source").and_then(Value::as_str) == Some("image") {
        "image"
    } else {
        "photos"
    };
    if !enabled && source != "image" {
        return;
    }
    bg.insert("enabled".to_string(), Value::Bool(enabled));
    bg.insert("source".to_string(), Value::String(source.to_string()));
    clamp_int_field(&mut bg, "dim", 0, 90, 45);
    clamp_int_field(&mut bg, "blur", 0, 20, 0);
    clamp_num_field(&mut bg, "cropX", 0.0, 100.0, 50.0);
    clamp_num_field(&mut bg, "cropY", 0.0, 100.0, 50.0);
    clamp_num_field(&mut bg, "cropZoom", 100.0, 400.0, 100.0);
    pm.insert("photoBg".to_string(), Value::Object(bg));
}

fn normalize_display_tier2(cfg: &mut Map<String, Value>) {
    let Some(Value::Object(disp)) = cfg.get_mut("display") else {
        return;
    };
    if let Some(Value::Object(wp)) = disp.get_mut("wallpaper") {
        clamp_int_field(wp, "dim", 0, 90, 45);
        clamp_int_field(wp, "blur", 0, 20, 0);
        clamp_num_field(wp, "cropX", 0.0, 100.0, 50.0);
        clamp_num_field(wp, "cropY", 0.0, 100.0, 50.0);
        clamp_num_field(wp, "cropZoom", 100.0, 400.0, 100.0);
    }
    if let Some(raw_w) = disp.shift_remove("customFontWeights")
        && let Value::Object(wobj) = raw_w
    {
        let rev = find_ci(&wobj, "rev")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let weight_of = |name: &str| {
            find_ci(&wobj, name)
                .and_then(Value::as_f64)
                .filter(|d| d.is_finite())
                .map(|d| d.clamp(-1e6, 1e6).round() as i64)
        };
        if let Some(rev) = rev {
            let mut clean = Map::new();
            clean.insert("rev".to_string(), Value::String(rev));
            if let Some(n) = weight_of("normal") {
                clean.insert("normal".to_string(), Value::from(n));
            }
            if let Some(b) = weight_of("bold") {
                clean.insert("bold".to_string(), Value::from(b));
            }
            if clean.len() > 1 {
                disp.insert("customFontWeights".to_string(), Value::Object(clean));
            }
        }
    }
}

fn normalize_shortcuts(raw: Option<&Value>) -> Value {
    let Some(Value::Array(arr)) = raw else {
        return Value::Array(Vec::new());
    };
    let mut used = HashSet::new();
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(m) = item.as_object() else {
            continue;
        };
        let label = m
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let raw_id = m
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&label);
        let id_slug = {
            let s = slug(raw_id);
            if s.is_empty() {
                "shortcut".to_string()
            } else {
                s
            }
        };
        let id = unique_id(&id_slug, &mut used);
        let icon = m
            .get("icon")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let color = m.get("color").and_then(Value::as_str).map(str::to_string);
        let cmd = m
            .get("cmd")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let args = m.get("args").and_then(Value::as_str).map(str::to_string);
        let toggle = m.get("toggle").and_then(Value::as_bool).unwrap_or(false);

        let mut sm = Map::new();
        sm.insert("id".to_string(), Value::String(id));
        sm.insert("label".to_string(), Value::String(label));
        sm.insert("icon".to_string(), Value::String(icon));
        if let Some(c) = color {
            sm.insert("color".to_string(), Value::String(c));
        }
        sm.insert("cmd".to_string(), Value::String(cmd));
        if let Some(a) = args {
            sm.insert("args".to_string(), Value::String(a));
        }
        sm.insert("toggle".to_string(), Value::Bool(toggle));
        preserve_fields(&mut sm, m);
        out.push(Value::Object(sm));
    }
    Value::Array(out)
}

/// Generates a 32-byte cryptographically random URL-safe base64 token (43 chars, no padding),
/// matching `ConfigStore.NewToken()` (`Config.cs:2181-2182`).
pub fn new_token() -> String {
    let mut bytes = [0u8; 32];
    if let Ok(mut f) = fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = f.read_exact(&mut bytes);
    } else {
        // Fallback only if /dev/urandom is unavailable.
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = ((t >> ((i % 16) * 8)) ^ (i as u128 * 0x9e)) as u8;
        }
    }
    encode_base64url_no_pad(&bytes)
}

fn encode_base64url_no_pad(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        }
    }
    out
}

/// Ensures `lan.token` and `lan.webhookToken` are non-empty (`Config.cs:1793-1794`).
/// Returns `true` if either token was generated.
pub fn ensure_lan_tokens(cfg: &mut Map<String, Value>) -> bool {
    let lan = cfg
        .entry("lan".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(lan_obj) = lan.as_object_mut() else {
        return false;
    };
    let mut generated = false;
    for key in ["token", "webhookToken"] {
        let missing = lan_obj
            .get(key)
            .and_then(Value::as_str)
            .map(|s| s.trim().is_empty())
            .unwrap_or(true);
        if missing {
            lan_obj.insert(key.to_string(), Value::String(new_token()));
            generated = true;
        }
    }
    generated
}

/// Loads and normalizes `config.json` into the exact `AgentConfig` JSON object shape.
pub fn load_normalized_config(path: &Path) -> (Map<String, Value>, i64) {
    let ticks = paths::file_mtime_dotnet_ticks(path);
    let mut cfg = default_config_object();
    if let Ok(raw) = fs::read_to_string(path) {
        let cleaned = jsonc::strip_jsonc(&raw);
        if let Ok(Value::Object(user_obj)) = serde_json::from_str::<Value>(&cleaned) {
            merge_object(&mut cfg, &user_obj);
        }
    }
    // Older Rust builds persisted the upstream .NET default. Resolve it in memory
    // without rewriting the user's file or changing a custom release repository.
    if let Some(repo) = cfg.get_mut("updates").and_then(|u| u.get_mut("repo"))
        && repo
            .as_str()
            .is_some_and(|r| r.trim().eq_ignore_ascii_case("ersinkoc/phonebox"))
    {
        *repo = json!(paths::UPDATE_REPO);
    }
    normalize_credentials(&mut cfg);
    ensure_lan_tokens(&mut cfg);
    normalize_display_tier2(&mut cfg);
    // Expand pages & normalize shortcuts
    let pages = normalize_pages(cfg.get("pages"));
    cfg.insert("pages".to_string(), pages);
    let shortcuts = normalize_shortcuts(cfg.get("shortcuts"));
    cfg.insert("shortcuts".to_string(), shortcuts);

    // Strip any null top-level/nested values (WhenWritingNull)
    let mut val = Value::Object(cfg);
    strip_nulls_in_place(&mut val);
    match val {
        Value::Object(m) => (m, ticks),
        _ => unreachable!(),
    }
}

type CachedConfig = Option<(i64, Arc<Map<String, Value>>)>;
type ChangeHook = dyn Fn() + Send + Sync;

type PublicCacheKey = (Option<String>, bool);

struct PublicCacheEntry {
    cfg_ver: i64,
    change_seq: u64,
    dir_mtimes: [Option<std::time::SystemTime>; 5],
    cached_at: std::time::Instant,
    json: Arc<String>,
}

pub struct ConfigStore {
    path: PathBuf,
    gate: RwLock<CachedConfig>,
    commit_gate: Mutex<()>,
    change_seq: AtomicU64,
    watchers: Mutex<Vec<Weak<ChangeHook>>>,
    public_cache: Mutex<HashMap<PublicCacheKey, PublicCacheEntry>>,
    wallpaper: media_assets::WallpaperStore,
    page_pictures: media_assets::PagePictures,
    font: media_assets::FontStore,
    sounds: media_assets::SoundUploads,
}

fn valid_hhmm(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 5 || b[2] != b':' {
        return false;
    }
    let Ok(h) = s[..2].parse::<u8>() else {
        return false;
    };
    let Ok(m) = s[3..5].parse::<u8>() else {
        return false;
    };
    h <= 23 && m <= 59
}

fn validate_merged_settings(merged: &Map<String, Value>) -> Option<String> {
    let local_port = merged
        .get("port")
        .and_then(Value::as_i64)
        .unwrap_or(i64::from(endpoint::DEFAULT_PORT));
    if let Some(lan) = merged.get("lan").and_then(Value::as_object) {
        let lan_enabled = lan.get("enabled").and_then(Value::as_bool) == Some(true);
        let lan_port = lan.get("port").and_then(Value::as_i64).unwrap_or(8766);
        if lan_enabled && lan_port == local_port {
            return Some("LAN port cannot be the same as the local agent port.".to_string());
        }
        let tok = lan.get("token").and_then(Value::as_str).unwrap_or("");
        let wtok = lan
            .get("webhookToken")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !tok.is_empty() && tok == wtok {
            return Some("LAN phone token and webhook token must be different.".to_string());
        }
    }
    if let Some(weather) = merged.get("weather").and_then(Value::as_object) {
        if let Some(lat) = weather.get("lat").and_then(Value::as_f64)
            && (!lat.is_finite() || !(-90.0..=90.0).contains(&lat))
        {
            return Some("Weather latitude must be between -90 and 90.".to_string());
        }
        if let Some(lon) = weather.get("lon").and_then(Value::as_f64)
            && (!lon.is_finite() || !(-180.0..=180.0).contains(&lon))
        {
            return Some("Weather longitude must be between -180 and 180.".to_string());
        }
    }
    if let Some(night) = merged.get("night").and_then(Value::as_object) {
        for field in ["start", "end"] {
            if let Some(s) = night.get(field).and_then(Value::as_str)
                && !valid_hhmm(s)
            {
                return Some(format!("Night {field} time must be HH:MM (00:00–23:59)."));
            }
        }
    }
    if let Some(shortcuts) = merged.get("shortcuts").and_then(Value::as_array) {
        for sc in shortcuts {
            if let Some(obj) = sc.as_object() {
                let cmd = obj.get("cmd").and_then(Value::as_str).unwrap_or("").trim();
                let has_steps = obj
                    .get("steps")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty());
                if cmd.is_empty() && !has_steps {
                    return Some("Shortcut command cannot be empty.".to_string());
                }
            }
        }
    }
    None
}

impl ConfigStore {
    pub fn new(path: PathBuf) -> Self {
        let dir = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(paths::config_dir);
        Self {
            path,
            gate: RwLock::new(None),
            commit_gate: Mutex::new(()),
            change_seq: AtomicU64::new(0),
            watchers: Mutex::new(Vec::new()),
            public_cache: Mutex::new(HashMap::new()),
            wallpaper: media_assets::WallpaperStore::new(dir.clone(), "wallpaper", "wallpaper"),
            page_pictures: media_assets::PagePictures::new(dir.join("page-pictures")),
            font: media_assets::FontStore::new(dir.clone()),
            sounds: media_assets::SoundUploads::new(dir.join("sounds")),
        }
    }

    /// Registers a weak callback invoked whenever settings are saved, touched, or reloaded.
    pub fn add_change_hook(&self, hook: Weak<ChangeHook>) {
        let mut w = self.watchers.lock().unwrap_or_else(|e| e.into_inner());
        w.retain(|h| h.strong_count() > 0);
        w.push(hook);
    }

    /// Monotonically increasing counter bumped on every settings change notification.
    pub fn change_seq(&self) -> u64 {
        self.change_seq.load(Ordering::Acquire)
    }

    /// Bumps `change_seq`, clears cached public projections, and wakes all live change hooks.
    pub fn notify_changed(&self) {
        self.change_seq.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut pc) = self.public_cache.lock() {
            pc.clear();
        }
        let hooks: Vec<Arc<ChangeHook>> = {
            let mut w = self.watchers.lock().unwrap_or_else(|e| e.into_inner());
            let mut live = Vec::with_capacity(w.len());
            w.retain(|h| match h.upgrade() {
                Some(arc) => {
                    live.push(arc);
                    true
                }
                None => false,
            });
            live
        };
        for h in hooks {
            h();
        }
    }

    pub fn wallpaper(&self) -> &media_assets::WallpaperStore {
        &self.wallpaper
    }

    pub fn page_pictures(&self) -> &media_assets::PagePictures {
        &self.page_pictures
    }

    pub fn font(&self) -> &media_assets::FontStore {
        &self.font
    }

    pub fn sounds(&self) -> &media_assets::SoundUploads {
        &self.sounds
    }

    pub fn lock_commit(&self) -> std::sync::MutexGuard<'_, ()> {
        self.commit_gate.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn version_conflict(&self, expected: Option<i64>) -> bool {
        let Some(exp) = expected else {
            return false;
        };
        exp != paths::file_mtime_dotnet_ticks(&self.path)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads live normalized config and `.NET` mtime ticks (`X-Config-Version`).
    pub fn get_live(&self) -> (Map<String, Value>, i64) {
        let (arc, ticks) = self.get_cached();
        ((*arc).clone(), ticks)
    }

    /// Returns a zero-copy cached config snapshot when `config.json` mtime is unchanged.
    /// Runs `stat()` and disk reload outside the lock so concurrent readers never block.
    pub fn get_cached(&self) -> (Arc<Map<String, Value>>, i64) {
        let ticks = paths::file_mtime_dotnet_ticks(&self.path);
        {
            let cache = self.gate.read().unwrap_or_else(|e| e.into_inner());
            if let Some((cached_ticks, ref cfg)) = *cache
                && cached_ticks == ticks
            {
                return (Arc::clone(cfg), ticks);
            }
        }
        let (cfg, loaded_ticks) = load_normalized_config(&self.path);
        let arc = Arc::new(cfg);
        let mut reloaded_existing = false;
        {
            let mut cache = self.gate.write().unwrap_or_else(|e| e.into_inner());
            if let Some((cached_ticks, ref existing)) = *cache
                && cached_ticks == loaded_ticks
            {
                return (Arc::clone(existing), loaded_ticks);
            }
            if cache.is_some() {
                reloaded_existing = true;
            }
            *cache = Some((loaded_ticks, Arc::clone(&arc)));
        }
        if reloaded_existing {
            self.notify_changed();
        }
        (arc, loaded_ticks)
    }

    /// Returns the last-known mtime version without re-reading the file body.
    pub fn cached_version(&self) -> i64 {
        let cache = self.gate.read().unwrap_or_else(|e| e.into_inner());
        if let Some((ticks, _)) = *cache {
            return ticks;
        }
        drop(cache);
        paths::file_mtime_dotnet_ticks(&self.path)
    }

    /// Formats `GET /api/settings` response body and `X-Config-Version` header value.
    pub fn get_settings_json(&self, caller_is_settings_page: bool) -> (String, i64) {
        let (mut cfg, version) = self.get_live();
        if !caller_is_settings_page {
            redact_secrets(&mut cfg);
        }
        redact_write_only(&mut cfg);
        let body = jsonc::to_dotnet_json(&Value::Object(cfg), true, false);
        (body, version)
    }
}

fn find_ci<'a>(m: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    m.iter()
        .rev()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

#[cfg(test)]
mod tests;
