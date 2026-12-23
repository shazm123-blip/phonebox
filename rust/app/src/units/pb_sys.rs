use std::collections::HashSet;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct SysState {
    pub procs: Arc<pb_sys::procs::ProcessMonitor>,
    pub apps: Arc<pb_sys::apps::AppCatalog>,
    pub thermal: Arc<pb_sys::thermal::ThermalMonitor>,
    pub config: Arc<pb_config::ConfigStore>,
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

fn query_param(query: Option<&str>, key: &str) -> Option<String> {
    let q = query?;
    form_urlencoded::parse(q.as_bytes())
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.into_owned())
}

fn allow_kill(live: &serde_json::Map<String, Value>) -> bool {
    live.get("pages")
        .and_then(Value::as_array)
        .map(|pages| {
            pages.iter().any(|p| {
                p.get("enabled").and_then(Value::as_bool) != Some(false)
                    && p.get("widgets")
                        .and_then(Value::as_array)
                        .is_some_and(|ws| {
                            ws.iter().any(|w| {
                                w.get("type").and_then(Value::as_str) == Some("processes")
                                    && w.get("allowKill").and_then(Value::as_bool) != Some(false)
                            })
                        })
            })
        })
        .unwrap_or(false)
}

/// `GET /api/procs?top=40` (`Program.cs:1817-1825`).
pub async fn get_procs(State(st): State<SysState>, req: Request) -> Response {
    let top_opt = match query_param(req.uri().query(), "top") {
        Some(s) if !s.is_empty() => match s.parse::<i32>() {
            Ok(v) => Some(v),
            Err(_) => return StatusCode::BAD_REQUEST.into_response(),
        },
        _ => None,
    };
    let limit = top_opt.unwrap_or(40).clamp(1, 200) as usize;
    let all = st.procs.snapshot();
    let total: usize = all.iter().map(|g| g.count).sum();
    let group_count = all.len();
    let groups = if all.len() <= limit {
        all
    } else {
        let mut by_mem = all.clone();
        by_mem.sort_by(|a, b| b.mem_mb.total_cmp(&a.mem_mb));
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for g in all
            .into_iter()
            .take(limit)
            .chain(by_mem.into_iter().take(limit.min(50)))
        {
            if seen.insert(g.name.clone()) {
                out.push(g);
            }
        }
        out
    };
    let payload = json!({
        "total": total,
        "groupCount": group_count,
        "groups": groups,
    });
    json_resp(StatusCode::OK, &payload)
}

/// `GET /api/procs/detail?name=...` (`Program.cs:1830`).
pub async fn get_procs_detail(State(st): State<SysState>, req: Request) -> Response {
    let Some(name) = query_param(req.uri().query(), "name") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let procs = st.procs.clone();
    let detail = tokio::task::spawn_blocking(move || procs.detail(&name))
        .await
        .unwrap_or_else(|_| pb_sys::procs::ProcDetail {
            name: String::new(),
            title: String::new(),
            locked: true,
            instances: Vec::new(),
        });
    let val = serde_json::to_value(&detail).unwrap_or(Value::Null);
    json_resp(StatusCode::OK, &val)
}

/// `GET /api/procs/icon?name=...` (`Program.cs:1827-1828`).
pub async fn get_procs_icon(State(st): State<SysState>, req: Request) -> Response {
    let Some(name) = query_param(req.uri().query(), "name") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let procs = st.procs.clone();
    let png = tokio::task::spawn_blocking(move || procs.icon(&name))
        .await
        .ok()
        .flatten();
    match png {
        Some(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, HeaderValue::from_static("image/png"))
            .body(Body::from(bytes))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `POST /api/procs/kill?name=...&pid=...` (`Program.cs:1849-1855`).
pub async fn post_procs_kill(State(st): State<SysState>, req: Request) -> Response {
    let (live, _) = st.config.get_live();
    if !allow_kill(&live) {
        let payload = json!({
            "killed": 0,
            "failed": 0,
            "error": "Terminating processes is disabled in the settings",
        });
        return json_resp(StatusCode::FORBIDDEN, &payload);
    }
    let pid_opt = match query_param(req.uri().query(), "pid") {
        Some(s) if !s.is_empty() => match s.parse::<i32>() {
            Ok(v) => Some(v),
            Err(_) => return StatusCode::BAD_REQUEST.into_response(),
        },
        _ => None,
    };
    let name_opt = query_param(req.uri().query(), "name").unwrap_or_default();
    let procs = st.procs.clone();
    let res = tokio::task::spawn_blocking(move || match pid_opt {
        Some(pid) => procs.kill_pid(pid),
        None => procs.kill_name(&name_opt),
    })
    .await
    .unwrap_or_else(|_| pb_sys::procs::KillResult {
        killed: 0,
        failed: 0,
        error: Some("internal error".to_string()),
    });
    let status = if res.killed > 0 {
        StatusCode::OK
    } else {
        StatusCode::CONFLICT
    };
    let val = serde_json::to_value(&res).unwrap_or(Value::Null);
    json_resp(status, &val)
}

/// `GET /api/apps` (`Program.cs:1833-1838`).
pub async fn get_apps(State(st): State<SysState>) -> Response {
    let apps = st.apps.clone();
    let (can_open, list) = tokio::task::spawn_blocking(move || (apps.open_allowed(), apps.list()))
        .await
        .unwrap_or((false, Vec::new()));
    let payload = json!({
        "supported": true,
        "canOpen": can_open,
        "apps": list,
    });
    json_resp(StatusCode::OK, &payload)
}

/// `GET /api/apps/icon?id=...` (`Program.cs:1839-1844`).
pub async fn get_apps_icon(State(st): State<SysState>, req: Request) -> Response {
    let Some(id) = query_param(req.uri().query(), "id") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let apps = st.apps.clone();
    let png = tokio::task::spawn_blocking(move || apps.icon(&id))
        .await
        .ok()
        .flatten();
    match png {
        Some(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, HeaderValue::from_static("image/png"))
            .header(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, max-age=86400"),
            )
            .body(Body::from(bytes))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `POST /api/apps/open?id=...` (`Program.cs:1845-1846`).
pub async fn post_apps_open(State(st): State<SysState>, req: Request) -> Response {
    let Some(id) = query_param(req.uri().query(), "id") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let apps = st.apps.clone();
    let res = tokio::task::spawn_blocking(move || apps.open(&id))
        .await
        .unwrap_or_else(|_| Err("internal error".to_string()));
    match res {
        Ok(()) => json_resp(StatusCode::OK, &json!({ "ok": true })),
        Err(error) => json_resp(StatusCode::BAD_REQUEST, &json!({ "error": error })),
    }
}

/// `GET /api/network/adapters` (`Program.cs:920`).
pub async fn get_network_adapters() -> Response {
    let list = pb_sys::net::adapters();
    let val = serde_json::to_value(&list).unwrap_or_else(|_| json!([]));
    json_resp(StatusCode::OK, &val)
}

/// `GET /api/thermal[?window=10m|30m|1h]` — rootless macOS fans, temperatures, per-core CPU, memory, disk I/O, power & top apps.
/// Hot requests return pre-serialized JSON directly without `spawn_blocking` or `serde_json::Value` re-encoding.
pub async fn get_thermal(State(st): State<SysState>, req: Request) -> Response {
    let window = query_param(req.uri().query(), "window")
        .and_then(|w| pb_sys::thermal::ThermalWindow::parse(&w));
    let body = if let Some(cached) = st.thermal.try_read_cached_json(window) {
        cached
    } else {
        let thermal = st.thermal.clone();
        match tokio::task::spawn_blocking(move || thermal.read_blocking_json(window)).await {
            Ok(json) => json,
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        )
        .body(Body::from((*body).clone()))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}
