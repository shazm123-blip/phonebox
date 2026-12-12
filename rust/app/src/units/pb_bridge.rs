use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

#[derive(Clone)]
pub struct BridgeState {
    pub listeners: crate::listeners::Listeners,
    pub phones: Arc<super::phones::Registry>,
    pub adb: Arc<pb_bridge::adb::AdbTracker>,
    pub wifi_adb: Arc<pb_bridge::wifi_adb::WifiAdbManager>,
    pub approvals: Arc<pb_ai::approvals::ApprovalStore>,
    pub config: Arc<pb_config::ConfigStore>,
    pub clipboard: Option<Arc<pb_mac::clipboard::ClipboardBridge>>,
}

fn json_resp(status: StatusCode, val: &Value) -> Response {
    let body = pb_config::jsonc::to_dotnet_json(val, false, true);
    Response::builder()
        .status(status)
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        )
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn full_path(p: &std::path::Path) -> String {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut normalized = std::path::PathBuf::new();
    for comp in abs.components() {
        match comp {
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            std::path::Component::CurDir => {}
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized.to_string_lossy().into_owned()
}

/// `GET /api/info` (`Program.cs:677-697`).
pub async fn get_info(State(bs): State<BridgeState>) -> Response {
    let snap = bs.adb.snapshot();
    let wifi_adb = bs.wifi_adb.info_json_with(&snap);

    let config_path = full_path(bs.config.path());
    let log_path = pb_config::paths::log_path().to_string_lossy().into_owned();
    let via = bs
        .approvals
        .link_via(snap.connected || bs.phones.usb_connected());

    let payload = json!({
        "version": pb_config::paths::VERSION,
        "os": pb_config::paths::os_name(),
        "sensors": { "lhm": Value::Null },
        "configPath": config_path,
        "logPath": log_path,
        "adb": snap.adb,
        "connected": via.is_some(),
        "via": via,
        "devices": snap.devices,
        "unauthorized": snap.unauthorized,
        "wifiAdb": wifi_adb,
        "appMissing": snap.app_missing,
        "listeners":bs.listeners.json(),
        "usbProblem": bs.listeners.usb.problem().map(|problem|format!("USB TLS unavailable ({problem}). Check certificate permissions and restart.")),
        "webviewProblem": Value::Null,
        "bridgeRefused": bs.clipboard.as_ref().is_some_and(|c| c.refused()),
    });
    json_resp(StatusCode::OK, &payload)
}

async fn read_json_object(req: Request) -> Option<Map<String, Value>> {
    let bytes = axum::body::to_bytes(req.into_body(), 64 * 1024)
        .await
        .ok()?;
    let val: Value = serde_json::from_slice(&bytes).ok()?;
    val.as_object().cloned()
}

fn ci_get<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    obj.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

fn ci_str<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    ci_get(obj, key).and_then(Value::as_str)
}

fn ci_bool(obj: &Map<String, Value>, key: &str) -> Option<bool> {
    ci_get(obj, key).and_then(Value::as_bool)
}

/// `POST /api/adb/wifi/pair` (`WifiAdb.cs:58-59`).
pub async fn post_adb_wifi_pair(State(bs): State<BridgeState>, req: Request) -> Response {
    let Some(obj) = read_json_object(req).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let (status, body) = bs
        .wifi_adb
        .pair(ci_str(&obj, "address"), ci_str(&obj, "code"))
        .await;
    json_resp(
        StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST),
        &body,
    )
}

/// `POST /api/adb/wifi/connect` (`WifiAdb.cs:60-61`).
pub async fn post_adb_wifi_connect(State(bs): State<BridgeState>, req: Request) -> Response {
    let Some(obj) = read_json_object(req).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let remember = ci_bool(&obj, "remember").unwrap_or(false);
    let (status, body) = bs.wifi_adb.connect(ci_str(&obj, "address"), remember).await;
    json_resp(
        StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST),
        &body,
    )
}

/// `POST /api/adb/wifi/phone` (`WifiAdb.cs:63-64`).
pub async fn post_adb_wifi_phone(State(bs): State<BridgeState>, req: Request) -> Response {
    let Some(obj) = read_json_object(req).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let (status, body) = bs.wifi_adb.update_phone(
        ci_str(&obj, "hwSerial"),
        ci_bool(&obj, "autoConnect"),
        ci_str(&obj, "prefer"),
    );
    let code = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    match body {
        Some(v) => json_resp(code, &v),
        None => code.into_response(),
    }
}

/// `POST /api/adb/wifi/forget` (`WifiAdb.cs:65-66`).
pub async fn post_adb_wifi_forget(State(bs): State<BridgeState>, req: Request) -> Response {
    let Some(obj) = read_json_object(req).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let (status, body) = bs.wifi_adb.forget(ci_str(&obj, "hwSerial"));
    let code = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    match body {
        Some(v) => json_resp(code, &v),
        None => code.into_response(),
    }
}

/// `POST /api/adb/wifi/disconnect` (`WifiAdb.cs:67-74`).
pub async fn post_adb_wifi_disconnect(State(bs): State<BridgeState>, req: Request) -> Response {
    let Some(obj) = read_json_object(req).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let (status, body) = bs.wifi_adb.disconnect(ci_str(&obj, "hwSerial")).await;
    let code = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    match body {
        Some(v) => json_resp(code, &v),
        None => code.into_response(),
    }
}

/// `POST /api/phone/open` (`Program.cs:742`).
pub async fn post_phone_open(State(bs): State<BridgeState>) -> Response {
    match bs.adb.open_panel().await {
        Ok(()) => StatusCode::OK.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
