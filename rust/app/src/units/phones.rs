use super::pb_config::ConfigState;
use super::pb_gate::{ListenerKind, PhoneSession, blocked};
use axum::{
    Json,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Mutex};

#[derive(Default)]
pub struct Registry {
    seen: Mutex<BTreeMap<String, Value>>,
    battery: Mutex<Option<(String, Value)>>,
    pub(super) access: Mutex<()>,
}

impl Registry {
    pub fn heartbeat(&self, id: &str) {
        if let Some(row) = self.seen.lock().unwrap().get_mut(id) {
            row["lastSeen"] = json!(pb_push::now_epoch_ms());
        }
    }

    pub fn usb_connected(&self) -> bool {
        let cutoff = pb_push::now_epoch_ms() - 5000;
        self.seen.lock().unwrap().values().any(|row| {
            row["via"] == "USB" && row["lastSeen"].as_i64().is_some_and(|at| at >= cutoff)
        })
    }

    pub fn touch(&self, id: &str, kind: ListenerKind, headers: &HeaderMap) {
        let field = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("");
        let via = if kind == ListenerKind::UsbTls
            || (field("x-phonebox-platform") == "ios" && field("x-phonebox-transport") == "usb")
        {
            "USB"
        } else if kind == ListenerKind::LocalHttp {
            "local"
        } else {
            "Wi-Fi"
        };
        let clean_ascii = |raw: &str, max_len: usize| -> String {
            raw.chars()
                .filter(|c| !c.is_control() && c.is_ascii())
                .collect::<String>()
                .trim()
                .chars()
                .take(max_len)
                .collect()
        };
        let model = {
            let m = clean_ascii(field("x-phonebox-model"), 40);
            if m.is_empty() {
                "Android phone".to_string()
            } else {
                m
            }
        };
        let web_view = {
            let w: String = field("x-phonebox-webview")
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .trim()
                .chars()
                .take(120)
                .collect();
            (!w.is_empty()).then_some(w)
        };
        let chromium = field("x-phonebox-webview-engine")
            .trim()
            .split('.')
            .next()
            .and_then(|s| s.parse::<u32>().ok());
        let mut seen = self.seen.lock().unwrap();
        let item = seen.entry(id.into()).or_insert_with(|| json!({"id":id}));
        item["lastSeen"] = json!(pb_push::now_epoch_ms());
        item["via"] = json!(via);
        item["model"] = json!(model);
        item["webView"] = json!(web_view);
        item["chromium"] = json!(chromium);
    }
}

pub async fn get_phones(State(cfg): State<ConfigState>) -> Json<Vec<Value>> {
    let (settings, _) = cfg.store.get_cached();
    let mut seen = cfg.gate.phones.seen.lock().unwrap().clone();
    if let Some(saved) = settings.get("phones").and_then(Value::as_array) {
        for p in saved {
            if let Some(id) = p["id"].as_str() {
                let row = seen.entry(id.into()).or_insert_with(|| json!({"id":id}));
                for k in ["name", "pages"] {
                    row[k] = p[k].clone();
                }
            }
        }
    }
    let mut out: Vec<_> = seen
        .into_iter()
        .filter(|(id, _)| !blocked(&settings, id))
        .map(|(_, p)| p)
        .collect();
    out.sort_by_key(|p| std::cmp::Reverse(p["lastSeen"].as_i64().unwrap_or(0)));
    Json(out)
}

type Reply = (StatusCode, Json<Value>);
fn error(status: StatusCode, msg: &str) -> Reply {
    (status, Json(json!({"error":msg})))
}

pub async fn disconnect(
    State(cfg): State<ConfigState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Reply {
    change_access(&cfg, id, headers, true)
}
pub async fn allow(
    State(cfg): State<ConfigState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Reply {
    change_access(&cfg, id, headers, false)
}
fn change_access(cfg: &ConfigState, id: String, headers: HeaderMap, deny: bool) -> Reply {
    if !pb_tls::usb::is_valid_device_id(Some(&id)) {
        return error(StatusCode::BAD_REQUEST, "invalid phone id");
    }
    let registry = &cfg.gate.phones;
    let _lock = registry.access.lock().unwrap();
    let (live, version) = cfg.store.get_live();
    if let Some(v) = headers.get("x-config-version")
        && v.to_str().ok().and_then(|v| v.parse().ok()) != Some(version)
    {
        return error(StatusCode::CONFLICT, pb_config::CONFLICT_ERROR);
    }
    let mut value = Value::Object(live);
    let Some(ids) = value
        .get_mut("blockedPhoneIds")
        .and_then(Value::as_array_mut)
    else {
        return error(StatusCode::BAD_REQUEST, "invalid block list");
    };
    ids.retain(|v| v != &id);
    if deny {
        if ids.len() >= 50 {
            return error(StatusCode::BAD_REQUEST, "too many blocked phones");
        }
        ids.push(json!(id));
        if let Some(phones) = value["phones"].as_array_mut() {
            phones.retain(|p| p["id"] != id);
        }
        if !value["lan"].is_object() {
            return error(StatusCode::BAD_REQUEST, "invalid LAN settings");
        }
        value["lan"]["token"] = json!(pb_config::new_token());
    }
    let saved = match cfg.store.save_settings(
        &value.to_string(),
        Some(version),
        &[
            cfg.local_port,
            value["port"].as_u64().unwrap_or(8765) as u16,
        ],
    ) {
        Ok(ver) => ver,
        Err((code, msg)) => {
            return error(
                StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST),
                &msg,
            );
        }
    };
    let durable = cfg.gate.usb.sync_blocks(|device| {
        value["blockedPhoneIds"]
            .as_array()
            .is_some_and(|ids| ids.iter().any(|v| v == device))
    });
    if deny {
        registry.seen.lock().unwrap().remove(&id);
        let mut report = registry.battery.lock().unwrap();
        if report.as_ref().is_some_and(|(phone, _)| phone == &id) {
            *report = None;
        }
        if let Some(ref cg) = cfg.charge {
            cg.clear_battery_for(&id);
        }
    } else {
        cfg.adb.trigger_recheck();
    }
    if let Some(cb) = &cfg.on_saved {
        cb();
    }
    (
        StatusCode::OK,
        Json(
            json!({"ok":true,"version":saved.to_string(),"warning":(!durable).then_some("usb-block-not-saved"),
        "phones":value["phones"],"blockedPhoneIds":value["blockedPhoneIds"]}),
        ),
    )
}

pub async fn battery(State(cfg): State<ConfigState>, req: Request) -> StatusCode {
    let args: BTreeMap<_, _> =
        form_urlencoded::parse(req.uri().query().unwrap_or("").as_bytes()).collect();
    let get = |key: &str| args.get(key).map(|v| v.as_ref()).unwrap_or("");
    let (Ok(level), Ok(plugged)) = (get("level").parse::<i32>(), get("plugged").parse::<bool>())
    else {
        return StatusCode::BAD_REQUEST;
    };
    let id = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    let registry = &cfg.gate.phones;
    // A disconnect may have completed after the gate passed this request.
    let _lock = registry.access.lock().unwrap();
    if req
        .extensions()
        .get::<PhoneSession>()
        .is_some_and(|s| !s.allowed())
    {
        return StatusCode::FORBIDDEN;
    }
    let field = |key: &str| Some(get(key)).filter(|s| !s.is_empty() && s.len() <= 48);
    let clamped = level.clamp(0, 100);
    let at = pb_push::now_epoch_ms();
    let temp = get("temp").parse::<f64>().ok();
    let source = field("source").map(|s| s.trim().to_ascii_lowercase());
    let usb = field("usb").map(|s| s.trim().to_ascii_lowercase());
    let report = json!({"level":clamped,"plugged":plugged,"at":at,
        "temp":temp,"source":source,"usb":usb});
    *registry.battery.lock().unwrap() = Some((id.to_owned(), report));
    if let Some(ref cg) = cfg.charge {
        cg.record_battery(
            id,
            pb_widgets::charge::PhoneBatteryReport {
                level: clamped,
                plugged,
                temp,
                at,
                source,
                usb,
            },
        );
    }
    let dimension = |k: &str| {
        get(k)
            .parse::<u32>()
            .ok()
            .filter(|n| (100..=8192).contains(n))
    };
    if let (Some(width), Some(height)) = (dimension("viewWidth"), dimension("viewHeight"))
        && let Some(row) = registry.seen.lock().unwrap().get_mut(id)
    {
        row["viewport"] = json!({"width":width,"height":height});
    }
    StatusCode::OK
}

pub async fn get_charge(State(cfg): State<ConfigState>) -> Json<Value> {
    if let Some(ref cg) = cfg.charge {
        return Json(cg.status_json());
    }
    let report = cfg.gate.phones.battery.lock().unwrap();
    Json(json!({"phone":report.as_ref().map(|(_,v)|v),"power":null,"switchedAt":null,"error":null}))
}
