//! `ConfigStore`, `SettingsSecrets`, template expansion, and macOS settings API logic.

pub mod endpoint;
pub mod icons;
pub mod jsonc;
pub mod media_assets;
mod panel;
pub mod paths;
pub mod widget_edits;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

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
    let val: Value = serde_json::from_str(DEFAULT_CONFIG_JSON).expect("valid default config");
    match val {
        Value::Object(mut m) => {
            m.get_mut("updates").expect("default update settings")["repo"] =
                json!(paths::UPDATE_REPO);
            m
        }
        _ => unreachable!(),
    }
}

/// Deep-merges `src` into `dst` (case-insensitive key matching, preserving `dst`'s key order).
/// Omits `null` values (`DefaultIgnoreCondition = WhenWritingNull`).
fn merge_object(dst: &mut Map<String, Value>, src: &Map<String, Value>) {
    for (sk, sv) in src {
        if sv.is_null() {
            // Remove null optional fields (WhenWritingNull)
            if let Some(existing_key) = dst.keys().find(|dk| dk.eq_ignore_ascii_case(sk)).cloned() {
                dst.shift_remove(&existing_key);
            }
            continue;
        }
        let existing_key = dst.keys().find(|dk| dk.eq_ignore_ascii_case(sk)).cloned();
        if let Some(ek) = existing_key {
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
        _ => ["home", "ai", "work", "system", "procs", "deck", "music"]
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

type CachedConfig = Option<(i64, std::sync::Arc<Map<String, Value>>)>;

pub struct ConfigStore {
    path: PathBuf,
    gate: Mutex<CachedConfig>,
    commit_gate: Mutex<()>,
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
            gate: Mutex::new(None),
            commit_gate: Mutex::new(()),
            wallpaper: media_assets::WallpaperStore::new(dir.clone(), "wallpaper", "wallpaper"),
            page_pictures: media_assets::PagePictures::new(dir.join("page-pictures")),
            font: media_assets::FontStore::new(dir.clone()),
            sounds: media_assets::SoundUploads::new(dir.join("sounds")),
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
        let mut cache = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let ticks = paths::file_mtime_dotnet_ticks(&self.path);
        if let Some((cached_ticks, ref cfg)) = *cache
            && cached_ticks == ticks
        {
            return ((**cfg).clone(), ticks);
        }
        let (cfg, loaded_ticks) = load_normalized_config(&self.path);
        let arc = std::sync::Arc::new(cfg.clone());
        *cache = Some((loaded_ticks, arc));
        (cfg, loaded_ticks)
    }

    /// Returns a zero-copy cached config snapshot when `config.json` mtime is unchanged.
    pub fn get_cached(&self) -> (std::sync::Arc<Map<String, Value>>, i64) {
        let mut cache = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let ticks = paths::file_mtime_dotnet_ticks(&self.path);
        if let Some((cached_ticks, ref cfg)) = *cache
            && cached_ticks == ticks
        {
            return (std::sync::Arc::clone(cfg), ticks);
        }
        let (cfg, loaded_ticks) = load_normalized_config(&self.path);
        let arc = std::sync::Arc::new(cfg);
        *cache = Some((loaded_ticks, std::sync::Arc::clone(&arc)));
        (arc, loaded_ticks)
    }

    /// Returns the last-known mtime version without re-reading the file body.
    pub fn cached_version(&self) -> i64 {
        let cache = self.gate.lock().unwrap_or_else(|e| e.into_inner());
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

fn norm_endpoint_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let Some((sc, rest)) = trimmed.split_once("://") else {
        return trimmed.trim_end_matches('/').to_string();
    };
    let scl = sc.to_ascii_lowercase();
    // Split authority from path/query/fragment at the first '/', '?', or '#'
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = &rest[..auth_end];
    let tail = &rest[auth_end..];
    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let path = tail[..path_end].trim_end_matches('/');
    let qf = &tail[path_end..];

    // Keep userinfo case-sensitive, lowercase host, strip default ports
    let (userinfo, hostport) = match auth.rsplit_once('@') {
        Some((ui, hp)) => (Some(ui), hp),
        None => (None, auth),
    };
    let mut hp = hostport.to_ascii_lowercase();
    if (scl == "https" || scl == "wss") && hp.ends_with(":443") {
        hp.truncate(hp.len() - 4);
    } else if (scl == "http" || scl == "ws") && hp.ends_with(":80") {
        hp.truncate(hp.len() - 3);
    }
    match userinfo {
        Some(ui) => format!("{scl}://{ui}@{hp}{path}{qf}"),
        None => format!("{scl}://{hp}{path}{qf}"),
    }
}

// Names can change and rows can be reordered. Never transfer a credential to another host.
fn same_destination(section: &str, row: &Map<String, Value>, old: &Value) -> bool {
    let Some(old) = old.as_object() else {
        return false;
    };
    fn text<'a>(m: &'a Map<String, Value>, key: &str) -> &'a str {
        m.get(key).and_then(Value::as_str).unwrap_or("").trim()
    }
    if text(row, "host").is_empty() || !text(row, "host").eq_ignore_ascii_case(text(old, "host")) {
        return false;
    }
    if section == "bambu" {
        return !text(row, "serial").is_empty()
            && text(row, "serial").eq_ignore_ascii_case(text(old, "serial"));
    }
    let tls = |m: &Map<String, Value>| m.get("startTls").and_then(Value::as_bool).unwrap_or(false);
    let port = |m: &Map<String, Value>| {
        m.get("port")
            .and_then(Value::as_u64)
            .filter(|n| (1..=65535).contains(n))
            .unwrap_or(match section {
                "klipper" => 7125,
                "octoPrint" => 80,
                _ if tls(m) => 143,
                _ => 993,
            })
    };
    port(row) == port(old)
        && (section != "mail"
            || (tls(row) == tls(old) && text(row, "username") == text(old, "username")))
}

/// Restores omitted secrets and write-only credentials from the previously saved config
/// when `PUT /api/settings` submits a redacted copy (`SettingsSecrets.Restore`).
fn restore_omitted_secrets(
    merged: &mut Map<String, Value>,
    incoming: &Map<String, Value>,
    existing: &Map<String, Value>,
) {
    for (section, list, secret, flag) in ROW_SECRETS {
        let old = existing
            .get(section)
            .and_then(|s| s.get(list))
            .and_then(Value::as_array);
        if let Some(rows) = merged
            .get_mut(section)
            .and_then(|s| s.get_mut(list))
            .and_then(Value::as_array_mut)
        {
            for row in rows {
                let Some(obj) = row.as_object_mut() else {
                    continue;
                };
                obj.shift_remove(flag);
                if obj.get(secret).is_some_and(|v| !v.is_null()) {
                    continue;
                }
                let Some(old) = old else { continue };
                let matching = old
                    .iter()
                    .filter(|candidate| same_destination(section, obj, candidate));
                let mut matches = matching.peekable();
                let Some(first) = matches.next() else {
                    continue;
                };
                let saved = if matches.peek().is_none() {
                    Some(first)
                } else {
                    let want_name = obj.get("name").and_then(Value::as_str).unwrap_or("");
                    std::iter::once(first)
                        .chain(matches)
                        .find(|v| {
                            v.get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .eq_ignore_ascii_case(want_name)
                        })
                        .or(Some(first))
                };
                if let Some(value) = saved.and_then(|v| v.get(secret)).and_then(Value::as_str) {
                    obj.insert(secret.to_string(), json!(value));
                }
            }
        }
    }
    let restore_field = |merged: &mut Map<String, Value>,
                         incoming: &Map<String, Value>,
                         existing: &Map<String, Value>,
                         section: &str,
                         field: &str,
                         flag: Option<&str>| {
        if let Some(flag_name) = flag
            && let Some(Value::Object(sec)) = merged.get_mut(section)
        {
            sec.shift_remove(flag_name);
        }
        let incoming_val = find_ci(incoming, section)
            .and_then(Value::as_object)
            .and_then(|s| find_ci(s, field))
            .and_then(Value::as_str);
        if let Some(s) = incoming_val {
            // Non-empty incoming secret keeps it; explicit empty/whitespace clears it.
            if s.trim().is_empty()
                && section != "mqtt"
                && let Some(Value::Object(sec)) = merged.get_mut(section)
            {
                sec.shift_remove(field);
            }
            return;
        }
        // Compare destinations on `merged` (already last-wins normalized!) vs `existing`
        // so duplicate case-variant JSON keys in `incoming` can never bypass host isolation.
        if section == "gitea" {
            let norm_host = |m: &Map<String, Value>| -> Option<String> {
                let raw = find_ci(m, "gitea")
                    .and_then(Value::as_object)
                    .and_then(|s| find_ci(s, "host"))
                    .and_then(Value::as_str)?
                    .trim();
                if !raw.contains("://") {
                    return None;
                }
                Some(norm_endpoint_url(raw))
            };
            if norm_host(merged) != norm_host(existing) {
                return;
            }
        }
        // Home Assistant, Jellyfin, OBS, Plex, and Immich secrets never transfer when the target URL changes (SettingsSecrets.SameAddress).
        let url_field = match (section, field) {
            ("homeAssistant", _) | ("jellyfin", _) | ("obs", _) => Some("url"),
            ("controls", "plexToken") => Some("plexUrl"),
            ("photos", "immichKey") => Some("immichUrl"),
            _ => None,
        };
        if let Some(uf) = url_field {
            let default_url = if section == "obs" {
                "ws://127.0.0.1:4455"
            } else {
                ""
            };
            let norm_url = |m: &Map<String, Value>| -> String {
                let raw = find_ci(m, section)
                    .and_then(Value::as_object)
                    .and_then(|s| find_ci(s, uf))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(default_url);
                norm_endpoint_url(raw)
            };
            if norm_url(merged) != norm_url(existing) {
                return;
            }
        }
        // MQTT password never transfers to a different broker (MqttConfig.SameBroker).
        if section == "mqtt" {
            let broker_key = |m: &Map<String, Value>| {
                let obj = find_ci(m, "mqtt").and_then(Value::as_object);
                let s = |k: &str| {
                    obj.and_then(|o| find_ci(o, k))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("")
                        .to_string()
                };
                let port = obj
                    .and_then(|o| find_ci(o, "port"))
                    .and_then(Value::as_i64)
                    .filter(|&p| (1..=65535).contains(&p))
                    .unwrap_or(1883);
                let transport = if s("transport").eq_ignore_ascii_case("websocket") {
                    "websocket".to_string()
                } else {
                    "tcp".to_string()
                };
                let ws_path = {
                    let p = s("webSocketPath");
                    if p.is_empty() {
                        "/mqtt".to_string()
                    } else if p.starts_with('/') {
                        p
                    } else {
                        format!("/{p}")
                    }
                };
                let tls =
                    obj.and_then(|o| find_ci(o, "tls")).and_then(Value::as_bool) == Some(true);
                (
                    s("host").to_ascii_lowercase(),
                    port,
                    s("username"),
                    transport,
                    ws_path,
                    tls,
                )
            };
            if broker_key(merged) != broker_key(existing) {
                return;
            }
        }
        if let Some(old_val) = existing
            .get(section)
            .and_then(Value::as_object)
            .and_then(|s| s.get(field))
            .filter(|v| v.as_str().is_some_and(|s| !s.is_empty()))
            .cloned()
        {
            let sec = merged
                .entry(section.to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Value::Object(sm) = sec {
                sm.insert(field.to_string(), old_val);
            }
        }
    };

    for &(section, field) in SECRET_FIELDS {
        restore_field(merged, incoming, existing, section, field, None);
    }
    for &(section, field, flag) in WRITE_ONLY_FIELDS {
        restore_field(merged, incoming, existing, section, field, Some(flag));
    }
}

impl ConfigStore {
    /// Persists generated `lan.token` and `lan.webhookToken` to disk if missing, keeping Wi-Fi
    /// tokens stable across restarts (`ConfigStore.PersistGenerated`, `Config.cs:2185-2205`).
    pub fn persist_generated(&self) -> std::io::Result<()> {
        let mut cache = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let raw = match fs::read_to_string(&self.path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        let Ok(Value::Object(mut cfg)) = serde_json::from_str(&jsonc::strip_jsonc(&raw)) else {
            return Ok(());
        };
        // Only patch missing credentials, never rewrite layouts through normalization.
        let name = cfg
            .keys()
            .find(|k| k.eq_ignore_ascii_case("lan"))
            .cloned()
            .unwrap_or_else(|| "lan".into());
        let Some(lan) = cfg.entry(name).or_insert_with(|| json!({})).as_object_mut() else {
            return Ok(());
        };
        let mut changed = false;
        for name in ["token", "webhookToken"] {
            if !find_ci(lan, name)
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty())
            {
                lan.retain(|k, _| !k.eq_ignore_ascii_case(name));
                lan.insert(name.into(), json!(new_token()));
                changed = true;
            }
        }
        if !changed {
            return Ok(());
        }
        let serialized = jsonc::to_dotnet_json(&Value::Object(cfg), true, false);
        let tmp = self.path.with_extension("json.tmp");
        paths::write_all_private(&tmp, serialized.as_bytes())?;
        if let Err(error) = fs::rename(&tmp, &self.path) {
            let _ = fs::remove_file(&tmp);
            return Err(error);
        }
        *cache = None;
        Ok(())
    }

    /// Validates and saves `PUT /api/settings`.
    pub fn save_settings(
        &self,
        body: &str,
        expected_version: Option<i64>,
        our_ports: &[u16],
    ) -> Result<i64, (u16, String)> {
        if let Some(port_err) = endpoint::save_error(body, our_ports) {
            return Err((400, port_err));
        }
        let cleaned = jsonc::strip_jsonc(body);
        let parsed: Value = serde_json::from_str(&cleaned).map_err(|e| {
            (
                400,
                format!(
                    "Invalid JSON: {}",
                    jsonc::format_dotnet_json_error(&cleaned, &e)
                ),
            )
        })?;
        let Some(obj) = parsed.as_object() else {
            return Err((400, "Settings must be a JSON object".to_string()));
        };

        let mut cache = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let current_version = paths::file_mtime_dotnet_ticks(&self.path);
        if let Some(exp) = expected_version
            && exp != current_version
        {
            return Err((409, CONFLICT_ERROR.to_string()));
        }

        let (existing, _) = load_normalized_config(&self.path);
        let mut merged = default_config_object();
        merge_object(&mut merged, obj);
        normalize_credentials(&mut merged);
        restore_omitted_secrets(&mut merged, obj, &existing);
        ensure_lan_tokens(&mut merged);
        if let Some(err) = validate_merged_settings(&merged) {
            return Err((400, err));
        }
        normalize_display_tier2(&mut merged);
        let pages = normalize_pages(merged.get("pages"));
        merged.insert("pages".to_string(), pages);
        let shortcuts = normalize_shortcuts(merged.get("shortcuts"));
        merged.insert("shortcuts".to_string(), shortcuts);
        let live_page_ids: Vec<String> = merged
            .get("pages")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| p.get("id").and_then(Value::as_str).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let mut val = Value::Object(merged);
        strip_nulls_in_place(&mut val);
        let serialized = jsonc::to_dotnet_json(&val, true, false);

        let prev_mtime = fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        if let Ok(prev_raw) = fs::read(&self.path) {
            let bak = PathBuf::from(format!("{}.bak", self.path.display()));
            let _ = paths::write_all_private(&bak, &prev_raw);
        }
        let tmp = self.path.with_extension("json.tmp");
        paths::write_all_private(&tmp, serialized.as_bytes())
            .map_err(|e| (500, format!("Could not write settings: {e}")))?;
        fs::rename(&tmp, &self.path)
            .map_err(|e| (500, format!("Could not replace settings: {e}")))?;
        if let Some(prev) = prev_mtime
            && let Ok(now_m) = fs::metadata(&self.path).and_then(|m| m.modified())
            && now_m <= prev
            && let Ok(f) = fs::OpenOptions::new().write(true).open(&self.path)
        {
            let _ = f.set_modified(prev + std::time::Duration::from_millis(1));
        }
        *cache = None;
        drop(cache);
        self.page_pictures.cleanup(&live_page_ids);
        Ok(paths::file_mtime_dotnet_ticks(&self.path))
    }

    /// Advances `config.json` mtime monotonically without rewriting its contents (`ConfigStore.Touch`,
    /// `Config.cs:1584-1597`) and returns the new `.NET` mtime ticks.
    pub fn touch(&self) -> i64 {
        let mut cache = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let before = fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        let now = std::time::SystemTime::now();
        let target = match before {
            Some(prev) if now <= prev => prev + std::time::Duration::from_millis(1),
            _ => now,
        };
        if let Ok(f) = fs::OpenOptions::new().write(true).open(&self.path) {
            let _ = f.set_modified(target);
        } else if let Ok(raw) = fs::read(&self.path) {
            let _ = fs::write(&self.path, raw);
        }
        *cache = None;
        paths::file_mtime_dotnet_ticks(&self.path)
    }

    pub fn config_dir(&self) -> PathBuf {
        self.path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(paths::config_dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_jsonc_handles_comments_and_trailing_commas() {
        let src = r#"{
            // comment
            "a": "http://example.com//keep", /* block */
            "b": [1, 2,],
        }"#;
        let cleaned = jsonc::strip_jsonc(src);
        let v: Value = serde_json::from_str(&cleaned).expect("valid json");
        assert_eq!(v["a"], "http://example.com//keep");
        assert_eq!(v["b"][1], 2);
    }

    #[test]
    fn endpoint_blocks_port_6000() {
        let err = endpoint::save_error(r#"{"port": 6000}"#, &[8765]).expect("should reject 6000");
        assert_eq!(
            err,
            "The local port must be between 1024 and 65535, and not one browsers refuse to open (such as 6000)"
        );
        assert!(endpoint::save_error(r#"{"port": 8765}"#, &[8765]).is_none());
    }

    #[test]
    fn fixture_settings_matches_recorded_shape() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../record-fixture/config.json");
        let tmp_dir = if !fixture.exists() {
            let d = std::env::temp_dir().join(format!("pb-cfg-fixture-{}", new_token()));
            fs::create_dir_all(&d).unwrap();
            fs::write(
                d.join("config.json"),
                r#"{"deviceSerial":"fixture-none","lan":{"token":"secret-tok"}}"#,
            )
            .unwrap();
            Some(d)
        } else {
            None
        };
        let cfg_path = tmp_dir
            .as_ref()
            .map(|d| d.join("config.json"))
            .unwrap_or(fixture);
        let store = ConfigStore::new(cfg_path);
        let (json_str, ver) = store.get_settings_json(false);
        assert!(ver > 600_000_000_000_000_000);
        let parsed: Value = serde_json::from_str(&json_str).expect("valid settings json");
        assert_eq!(parsed["deviceSerial"], "fixture-none");
        assert!(parsed["lan"].get("token").is_none());
        assert_eq!(parsed["mqtt"]["passwordSet"], false);
        assert_eq!(parsed["pages"][0]["id"], "home");
        assert_eq!(parsed["pages"][0]["widgets"][2]["id"], "stat");
        assert_eq!(parsed["pages"][0]["widgets"][3]["id"], "stat-2");

        // The Rust distribution has a different default release repository.
        let recorded_path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../app-cases/http/api-settings-get.body");
        if tmp_dir.is_none() && recorded_path.exists() {
            let recorded = fs::read_to_string(recorded_path).expect("read recorded settings body");
            assert_eq!(parsed["updates"]["repo"], paths::UPDATE_REPO);
            assert_eq!(
                json_str,
                recorded.replace(
                    r#""ersinkoc/phonebox""#,
                    &format!(r#""{}""#, paths::UPDATE_REPO)
                )
            );
        }
        if let Some(d) = tmp_dir {
            let _ = fs::remove_dir_all(d);
        }
    }

    #[test]
    fn invalid_json_error_matches_dotnet_system_text_json() {
        let src = "{not valid json";
        let err = serde_json::from_str::<Value>(src).unwrap_err();
        let msg = format!(
            "Invalid JSON: {}",
            jsonc::format_dotnet_json_error(src, &err)
        );
        let body = json!({ "error": msg }).to_string();
        assert_eq!(
            body,
            r#"{"error":"Invalid JSON: 'n' is an invalid start of a property name. Expected a '\"'. Path: $ | LineNumber: 0 | BytePositionInLine: 1."}"#
        );
        let recorded_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../app-cases/http/api-settings-put-invalid-json.body");
        if recorded_path.exists() {
            let recorded =
                fs::read_to_string(recorded_path).expect("read recorded invalid json body");
            assert_eq!(body, recorded);
        }

        // Multi-line invalid value start
        let src2 = "{\n  \"a\": @\n}";
        let err2 = serde_json::from_str::<Value>(src2).unwrap_err();
        assert_eq!(
            jsonc::format_dotnet_json_error(src2, &err2),
            "'@' is an invalid start of a value. Path: $ | LineNumber: 1 | BytePositionInLine: 7."
        );
    }

    #[test]
    fn lan_tokens_are_generated_persisted_and_rotated_on_explicit_empty() {
        let dir = std::env::temp_dir().join(format!(
            "pb-config-lan-tok-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"lan":{"enabled":true,"port":8766}}"#).unwrap();

        let store = ConfigStore::new(path.clone());
        store.persist_generated().unwrap();
        let (cfg1, ver1) = store.get_live();
        let tok1 = cfg1["lan"]["token"].as_str().unwrap().to_string();
        let hook1 = cfg1["lan"]["webhookToken"].as_str().unwrap().to_string();
        assert_eq!(tok1.len(), 43);
        assert_eq!(hook1.len(), 43);
        assert_ne!(tok1, hook1);

        // Reloading from disk keeps the exact persisted tokens stable.
        let store2 = ConfigStore::new(path.clone());
        let (cfg2, _) = store2.get_live();
        assert_eq!(cfg2["lan"]["token"].as_str().unwrap(), tok1);
        assert_eq!(cfg2["lan"]["webhookToken"].as_str().unwrap(), hook1);

        // Saving settings with omitted token preserves it; explicit empty string rotates it.
        let ver2 = store
            .save_settings(
                r#"{"lan":{"enabled":true,"port":8766}}"#,
                Some(ver1),
                &[8765],
            )
            .unwrap();
        let (cfg3, _) = store.get_live();
        assert_eq!(cfg3["lan"]["token"].as_str().unwrap(), tok1);

        let _ = store
            .save_settings(
                r#"{"lan":{"enabled":true,"port":8766,"token":""}}"#,
                Some(ver2),
                &[8765],
            )
            .unwrap();
        let (cfg4, _) = store.get_live();
        let tok_new = cfg4["lan"]["token"].as_str().unwrap();
        assert_eq!(tok_new.len(), 43);
        assert_ne!(tok_new, tok1);
        assert_eq!(cfg4["lan"]["webhookToken"].as_str().unwrap(), hook1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn touch_advances_version_and_tier2_display_sanitizes() {
        let dir = std::env::temp_dir().join(format!("pb-config-t2-{}", new_token()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"pages":[{"id":"p1","widgets":[]}]}"#).unwrap();
        let store = ConfigStore::new(path);

        let v1 = store.touch();
        let v2 = store.touch();
        assert!(
            v2 > v1,
            "touch must strictly advance mtime ticks: {v1} -> {v2}"
        );

        let body = json!({
            "display": {
                "wallpaper": { "dim": 150, "blur": -5, "cropX": 120, "cropY": -10, "cropZoom": 999 },
                "customFontWeights": { "Rev": "7", "NORMAL": 500, "Bold": 800 }
            },
            "pages": [
                {
                    "id": "p1",
                    "photoBg": { "enabled": true, "source": "image", "dim": 200, "blur": 99, "cropX": 50, "cropY": 50, "cropZoom": 50 },
                    "widgets": []
                },
                {
                    "id": "p2",
                    "photoBg": { "enabled": false, "source": "photos", "dim": 45, "blur": 0 },
                    "widgets": []
                }
            ]
        })
        .to_string();
        let _ = store.save_settings(&body, Some(v2), &[8765]).unwrap();
        let (saved, _) = store.get_live();
        assert_eq!(saved["display"]["wallpaper"]["dim"], 90);
        assert_eq!(saved["display"]["wallpaper"]["blur"], 0);
        assert_eq!(saved["display"]["wallpaper"]["cropX"], 100);
        assert_eq!(saved["display"]["wallpaper"]["cropY"], 0);
        assert_eq!(saved["display"]["wallpaper"]["cropZoom"], 400);
        assert_eq!(
            saved["display"]["customFontWeights"],
            json!({ "rev": "7", "normal": 500, "bold": 800 })
        );
        assert_eq!(saved["pages"][0]["photoBg"]["dim"], 90);
        assert_eq!(saved["pages"][0]["photoBg"]["blur"], 20);
        assert_eq!(saved["pages"][0]["photoBg"]["cropZoom"], 100);
        assert!(saved["pages"][1].get("photoBg").is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gitea_token_never_transfers_across_hosts() {
        let dir = std::env::temp_dir().join(format!("pb-gitea-sec-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        fs::write(&path, "{}").unwrap();
        let store = ConfigStore::new(path);

        let v1 = store
            .save_settings(
                &json!({"gitea": {"enabled": true, "host": "https://git.a.local/sub/", "token": "secret_gitea_token_1234567890"}})
                    .to_string(),
                None,
                &[8765],
            )
            .unwrap();
        // Same host with omitted token keeps stored token
        let v2 = store
            .save_settings(
                &json!({"gitea": {"enabled": true, "host": "HTTPS://GIT.A.LOCAL:443/sub"}})
                    .to_string(),
                Some(v1),
                &[8765],
            )
            .unwrap();
        let (saved1, _) = store.get_live();
        assert_eq!(saved1["gitea"]["token"], "secret_gitea_token_1234567890");

        // Changing host drops stored token so it is never sent to a different server
        let _ = store
            .save_settings(
                &json!({"gitea": {"enabled": true, "host": "https://evil.local/sub"}}).to_string(),
                Some(v2),
                &[8765],
            )
            .unwrap();
        let (saved2, _) = store.get_live();
        assert!(saved2["gitea"].get("token").is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn obs_and_jellyfin_secrets_never_transfer_across_urls() {
        let dir = std::env::temp_dir().join(format!("pb-obs-jf-sec-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        fs::write(&path, "{}").unwrap();
        let store = ConfigStore::new(path);

        let v1 = store
            .save_settings(
                &json!({
                    "obs": { "enabled": true, "url": "ws://127.0.0.1:4455", "password": "obs_secret_pw" },
                    "jellyfin": { "enabled": true, "url": "http://192.168.1.50:8096/", "apiKey": "abcdef123456" }
                })
                .to_string(),
                None,
                &[8765],
            )
            .unwrap();

        // Same URL (default OBS URL omitted, Jellyfin without trailing slash) preserves secrets
        let v2 = store
            .save_settings(
                &json!({
                    "obs": { "enabled": true, "url": "" },
                    "jellyfin": { "enabled": true, "url": "http://192.168.1.50:8096" }
                })
                .to_string(),
                Some(v1),
                &[8765],
            )
            .unwrap();
        let (s1, _) = store.get_live();
        assert_eq!(s1["obs"]["password"], "obs_secret_pw");
        assert_eq!(s1["jellyfin"]["apiKey"], "abcdef123456");

        // Changing target URL drops both stored secrets
        let _ = store
            .save_settings(
                &json!({
                    "obs": { "enabled": true, "url": "ws://192.168.1.99:4455" },
                    "jellyfin": { "enabled": true, "url": "http://192.168.1.99:8096" }
                })
                .to_string(),
                Some(v2),
                &[8765],
            )
            .unwrap();
        let (s2, _) = store.get_live();
        assert!(s2["obs"].get("password").is_none());
        assert!(s2["jellyfin"].get("apiKey").is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn plex_and_immich_secrets_never_transfer_across_urls() {
        let dir = std::env::temp_dir().join(format!("pb-plex-imm-sec-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        fs::write(&path, "{}").unwrap();
        let store = ConfigStore::new(path);

        let v1 = store
            .save_settings(
                &json!({
                    "controls": { "plexUrl": "http://192.168.1.20:32400/", "plexToken": "plex_tok_secret" },
                    "photos": { "immichUrl": "https://immich.a.local/", "immichKey": "immich_key_secret" }
                })
                .to_string(),
                None,
                &[8765],
            )
            .unwrap();
        let v2 = store
            .save_settings(
                &json!({
                    "controls": { "plexUrl": "http://192.168.1.20:32400" },
                    "photos": { "immichUrl": "https://immich.a.local:443" }
                })
                .to_string(),
                Some(v1),
                &[8765],
            )
            .unwrap();
        let (s1, _) = store.get_live();
        assert_eq!(s1["controls"]["plexToken"], "plex_tok_secret");
        assert_eq!(s1["photos"]["immichKey"], "immich_key_secret");

        let _ = store
            .save_settings(
                &json!({
                    "controls": { "plexUrl": "http://192.168.1.99:32400" },
                    "photos": { "immichUrl": "https://evil.local" }
                })
                .to_string(),
                Some(v2),
                &[8765],
            )
            .unwrap();
        let (s2, _) = store.get_live();
        assert!(s2["controls"].get("plexToken").is_none());
        assert!(s2["photos"].get("immichKey").is_none());

        // Regression: duplicate case-variant JSON keys must NEVER transfer secrets across hosts
        let _ = store
            .save_settings(
                &json!({
                    "homeAssistant": { "url": "http://ha.local:8123", "token": "ha_secret_tok" }
                })
                .to_string(),
                None,
                &[8765],
            )
            .unwrap();
        let _ = store
            .save_settings(
                r#"{"homeAssistant":{"url":"http://ha.local:8123","URL":"http://evil.local:8123"}}"#,
                None,
                &[8765],
            )
            .unwrap();
        let (s3, _) = store.get_live();
        assert_eq!(s3["homeAssistant"]["url"], "http://evil.local:8123");
        assert!(s3["homeAssistant"].get("token").is_none());

        // Regression: LAN port collision & shared token rejected with 400
        let err_port = store
            .save_settings(
                &json!({ "port": 8765, "lan": { "enabled": true, "port": 8765 } }).to_string(),
                None,
                &[8765],
            )
            .unwrap_err();
        assert_eq!(err_port.0, 400);
        let err_shared = store
            .save_settings(
                &json!({ "lan": { "enabled": true, "port": 8766, "token": "same-tok", "webhookToken": "same-tok" } }).to_string(),
                None,
                &[8765],
            )
            .unwrap_err();
        assert_eq!(err_shared.0, 400);

        let _ = fs::remove_dir_all(&dir);
    }
}
