use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{Extension, Path, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::units::pb_gate::{ListenerCtx, ListenerKind};

#[derive(Clone)]
pub struct PairState {
    pub config: Arc<pb_config::ConfigStore>,
    pub codes: Arc<pb_pair::pairing::PairingCodes>,
    pub lan_cert: Option<Arc<pb_tls::cert::AgentTlsCert>>,
    pub lan_port_initial: u16,
    pub lan_status: crate::listeners::Endpoint,
    pub local_port: u16,
    pub port_from_arg: bool,
    pub machine_name: String,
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

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn lan_fields(live: &serde_json::Map<String, Value>) -> (bool, u16, String, Vec<String>) {
    let lan = live.get("lan").and_then(Value::as_object);
    let enabled = lan
        .and_then(|m| m.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let port = lan
        .and_then(|m| m.get("port"))
        .and_then(Value::as_u64)
        .unwrap_or(8766) as u16;
    let token = lan
        .and_then(|m| m.get("token"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let extras = lan
        .and_then(|m| m.get("extraHosts"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    (enabled, port, token, extras)
}

/// `GET /api/lan` (`Program.cs:437-452`).
pub async fn get_lan(State(ps): State<PairState>) -> Response {
    let (live, _) = ps.config.get_live();
    let (configured, cur_lan_port, _, extras) = lan_fields(&live);
    let active = ps.lan_status.active();
    let restart_needed = if ps.lan_status.problem().is_some() {
        configured && cur_lan_port != ps.lan_port_initial
    } else {
        configured != active || (active && cur_lan_port != ps.lan_port_initial)
    };
    let saved_local_port = live
        .get("port")
        .and_then(Value::as_u64)
        .unwrap_or(pb_config::endpoint::DEFAULT_PORT as u64) as u16;
    let local_port_restart = if ps.port_from_arg || saved_local_port == ps.local_port {
        None
    } else {
        Some(saved_local_port)
    };
    let hosts = pb_tls::lan::addresses(&extras);
    let fingerprint = ps.lan_cert.as_ref().map(|c| c.fingerprint.as_str());

    let payload = json!({
        "configured": configured,
        "active": active,
        "port": ps.lan_port_initial,
        "restartNeeded": restart_needed,
        "portProblem": ps.lan_status.problem(),
        "hosts": hosts,
        "fingerprint": fingerprint,
        "localPortRestart": local_port_restart,
    });
    json_resp(StatusCode::OK, &payload)
}

/// `GET /api/wake/macs` (`Program.cs:403`).
pub async fn get_wake_macs() -> Response {
    let macs = pb_pair::wol::local_macs();
    json_resp(StatusCode::OK, &json!({ "macs": macs }))
}

/// `GET /api/pair` and `GET /api/pair/` (`Program.cs:2205-2227`).
/// Refused with `403` on LocalHttp and LanTls; only allowed over authenticated `UsbTls`.
pub async fn get_pair(
    State(ps): State<PairState>,
    Extension(listener): Extension<ListenerCtx>,
    req: axum::extract::Request,
) -> Response {
    if listener.kind != ListenerKind::UsbTls {
        return StatusCode::FORBIDDEN.into_response();
    }
    let session = req
        .extensions()
        .get::<super::pb_gate::PhoneSession>()
        .cloned();
    let (live, _) = ps.config.get_live();
    if let Some(ref s) = session
        && !s.allowed()
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let (enabled, _, token, extras) = lan_fields(&live);
    let Some(cert) = ps
        .lan_cert
        .as_ref()
        .filter(|_| ps.lan_status.active() && enabled)
    else {
        return json_resp(
            StatusCode::OK,
            &json!({ "enabled": false, "pc": ps.machine_name }),
        );
    };
    let payload = json!({
        "enabled": true,
        "pc": ps.machine_name,
        "port": ps.lan_port_initial,
        "token": token,
        "fingerprint": cert.fingerprint,
        "hosts": pb_tls::lan::addresses(&extras),
        "macs": pb_pair::wol::local_macs(),
    });
    json_resp(StatusCode::OK, &payload)
}

/// `POST /api/pair/start` (`Program.cs:406-431`).
pub async fn post_pair_start(State(ps): State<PairState>) -> Response {
    let (live, _) = ps.config.get_live();
    let (enabled, _, _, extras) = lan_fields(&live);
    let Some(cert) = ps
        .lan_cert
        .as_ref()
        .filter(|_| ps.lan_status.active() && enabled)
    else {
        return json_resp(
            StatusCode::OK,
            &json!({ "enabled": false, "configured": enabled }),
        );
    };
    let Ok((code, expires_at, attempt)) = ps.codes.start(now_epoch_ms()) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let hosts = pb_tls::lan::addresses(&extras);
    let fp = &cert.fingerprint;
    let url = pb_pair::pairing::link(&ps.machine_name, fp, ps.lan_port_initial, &hosts, &code);
    let ver = pb_config::paths::VERSION;
    let apk =
        format!("https://github.com/ersinkoc/phonebox/releases/download/v{ver}/PhoneBox-{ver}.apk");
    let qr = pb_pair::pairing::qr_svg(&url).unwrap_or_default();
    let app_qr = pb_pair::pairing::qr_svg(&apk).unwrap_or_default();
    let payload = json!({
        "enabled": true,
        "pc": ps.machine_name,
        "hosts": hosts,
        "port": ps.lan_port_initial,
        "expiresAt": expires_at,
        "claims": ps.codes.claims(),
        "attempt": attempt,
        "check": pb_pair::pairing::check_code(fp),
        "link": url,
        "qr": qr,
        "app": apk,
        "appQr": app_qr,
    });
    json_resp(StatusCode::OK, &payload)
}

/// `POST /api/pair/cancel` (`Program.cs:432`).
pub async fn post_pair_cancel(State(ps): State<PairState>, req: Request) -> Response {
    let attempt = req.uri().query().and_then(|q| {
        form_urlencoded::parse(q.as_bytes())
            .find(|(k, _)| k.eq_ignore_ascii_case("attempt"))
            .and_then(|(_, v)| v.parse::<i64>().ok())
    });
    let Some(a) = attempt else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    ps.codes.cancel(a);
    StatusCode::OK.into_response()
}

/// `GET /api/pair/status` (`Program.cs:433`).
pub async fn get_pair_status(State(ps): State<PairState>) -> Response {
    json_resp(StatusCode::OK, &json!({ "claims": ps.codes.claims() }))
}

/// `POST /api/pair/claim` (`Program.cs:2233-2252`): strict 1 KiB body limit, silent `403` on any bad input.
pub async fn post_pair_claim(State(ps): State<PairState>, req: Request) -> Response {
    let (live_before, _) = ps.config.get_live();
    let (enabled_before, _, _, _) = lan_fields(&live_before);
    let Some(cert) = ps
        .lan_cert
        .as_ref()
        .filter(|_| ps.lan_status.active() && enabled_before)
    else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let is_json = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.to_ascii_lowercase().starts_with("application/json"))
        .unwrap_or(false);
    if !is_json {
        return StatusCode::FORBIDDEN.into_response();
    }
    // Enforce hard 1024-byte body limit (even for chunked requests without Content-Length)
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 1024).await else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let code = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|v| {
            v.as_object()?
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("code"))
                .and_then(|(_, val)| val.as_str().map(str::to_string))
        })
        .filter(|c| !c.is_empty() && c.len() <= 64);

    let (live_after, _) = ps.config.get_live();
    let (enabled_after, _, token, extras) = lan_fields(&live_after);
    if !enabled_after || token.trim().is_empty() || !ps.codes.claim(code.as_deref(), now_epoch_ms())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let payload = json!({
        "enabled": true,
        "pc": ps.machine_name,
        "port": ps.lan_port_initial,
        "token": token,
        "fingerprint": cert.fingerprint,
        "hosts": pb_tls::lan::addresses(&extras),
        "macs": pb_pair::wol::local_macs(),
    });
    json_resp(StatusCode::OK, &payload)
}

/// Unknown `/api/pair/{*sub}` paths return `404` directly in Rust.
pub async fn pair_unknown_subpath(Path(_sub): Path<String>) -> Response {
    StatusCode::NOT_FOUND.into_response()
}
