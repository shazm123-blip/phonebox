use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct PushState {
    pub store: Arc<pb_push::PushStore>,
    pub on_refresh: Option<Arc<dyn Fn() + Send + Sync>>,
}

fn json_resp(status: StatusCode, body: String) -> Response {
    Response::builder()
        .status(status)
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        )
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn parse_query_pairs(query: Option<&str>) -> Vec<(String, String)> {
    match query {
        Some(q) => form_urlencoded::parse(q.as_bytes())
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect(),
        None => Vec::new(),
    }
}

fn query_i32(pairs: &[(String, String)], key: &str) -> Result<Option<i32>, ()> {
    let Some((_, v)) = pairs.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) else {
        return Ok(None);
    };
    if v.is_empty() {
        return Ok(None);
    }
    v.parse::<i32>().map(Some).map_err(|_| ())
}

fn query_bool(pairs: &[(String, String)], key: &str) -> Result<Option<bool>, ()> {
    let Some((_, v)) = pairs.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) else {
        return Ok(None);
    };
    if v.is_empty() {
        return Ok(None);
    }
    match v.to_ascii_lowercase().as_str() {
        "true" | "1" => Ok(Some(true)),
        "false" | "0" => Ok(Some(false)),
        _ => Err(()),
    }
}

pub async fn get_push_all(State(ps): State<PushState>) -> Response {
    let (version, items) = ps.store.snapshot();
    let payload = json!({ "version": version, "items": items });
    json_resp(StatusCode::OK, pb_push::to_api_json(&payload))
}

pub async fn delete_push_all(State(ps): State<PushState>) -> Response {
    ps.store.clear();
    StatusCode::OK.into_response()
}

pub async fn push_root_method_not_allowed() -> Response {
    Response::builder()
        .status(StatusCode::METHOD_NOT_ALLOWED)
        .header(header::ALLOW, HeaderValue::from_static("DELETE, GET"))
        .body(Body::empty())
        .unwrap_or_else(|_| StatusCode::METHOD_NOT_ALLOWED.into_response())
}

pub async fn get_push_key(State(ps): State<PushState>, Path(key): Path<String>) -> Response {
    match ps.store.get(&key) {
        Some(item) => json_resp(StatusCode::OK, pb_push::to_api_json(&item)),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

pub async fn set_push_key(
    State(ps): State<PushState>,
    Path(key): Path<String>,
    req: Request,
) -> Response {
    let pairs = parse_query_pairs(req.uri().query());
    let Ok(ttl) = query_i32(&pairs, "ttl") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let q_val = pairs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("value"))
        .map(|(_, v)| v.as_str());
    let content_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    let Ok(bytes) = axum::body::to_bytes(req.into_body(), pb_push::MAX_BYTES + 1).await else {
        return json_resp(
            StatusCode::BAD_REQUEST,
            pb_push::to_api_json(&json!({ "error": "body too large (max 64 KB)" })),
        );
    };
    let data = match pb_push::parse_webhook_body(q_val, content_type.as_deref(), &bytes) {
        Ok(d) => d,
        Err(error) => {
            return json_resp(
                StatusCode::BAD_REQUEST,
                pb_push::to_api_json(&json!({ "error": error })),
            );
        }
    };
    match ps.store.set(&key, data, ttl) {
        Ok(version) => json_resp(
            StatusCode::OK,
            pb_push::to_api_json(&json!({ "ok": true, "key": key, "version": version })),
        ),
        Err(error) => json_resp(
            StatusCode::BAD_REQUEST,
            pb_push::to_api_json(&json!({ "error": error })),
        ),
    }
}

pub async fn delete_push_key(State(ps): State<PushState>, Path(key): Path<String>) -> Response {
    if ps.store.remove(&key) {
        StatusCode::OK.into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

pub async fn post_notify(State(ps): State<PushState>, req: Request) -> Response {
    let pairs = parse_query_pairs(req.uri().query());
    let q_val = pairs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("value"))
        .map(|(_, v)| v.as_str());
    let content_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    let Ok(bytes) = axum::body::to_bytes(req.into_body(), pb_push::MAX_BYTES + 1).await else {
        return json_resp(
            StatusCode::BAD_REQUEST,
            pb_push::to_api_json(&json!({ "error": "body too large (max 64 KB)" })),
        );
    };
    let data = match pb_push::parse_webhook_body(q_val, content_type.as_deref(), &bytes) {
        Ok(d) => d,
        Err(error) => {
            return json_resp(
                StatusCode::BAD_REQUEST,
                pb_push::to_api_json(&json!({ "error": error })),
            );
        }
    };
    let payload = match data {
        Value::Object(_) => data,
        Value::String(s) => json!({ "text": s }),
        other => json!({ "text": other.to_string() }),
    };
    let has_text_or_title = payload
        .as_object()
        .map(|m| m.contains_key("text") || m.contains_key("title"))
        .unwrap_or(false);
    if !has_text_or_title {
        return json_resp(
            StatusCode::BAD_REQUEST,
            pb_push::to_api_json(&json!({ "error": "give a text or a title" })),
        );
    }
    let scrubbed = pb_push::scrub_source(payload);
    let ev = ps.store.emit("notify", Some(scrubbed));
    json_resp(StatusCode::OK, pb_push::to_api_json(&ev))
}

pub async fn post_goto_next(State(ps): State<PushState>) -> Response {
    let ev = ps.store.emit("goto", Some(json!({ "step": "next" })));
    json_resp(StatusCode::OK, pb_push::to_api_json(&ev))
}

pub async fn post_goto_prev(State(ps): State<PushState>) -> Response {
    let ev = ps.store.emit("goto", Some(json!({ "step": "prev" })));
    json_resp(StatusCode::OK, pb_push::to_api_json(&ev))
}

pub async fn post_goto_empty() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

pub async fn post_goto_page(
    State(ps): State<PushState>,
    Path(page): Path<String>,
    req: Request,
) -> Response {
    let pairs = parse_query_pairs(req.uri().query());
    let Ok(countdown_raw) = query_i32(&pairs, "countdown") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let count = countdown_raw.map(|c| c.clamp(0, 30));
    let device_vals: Vec<&str> = pairs
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("device"))
        .map(|(_, v)| v.as_str())
        .collect();
    let devices = pb_push::PanelEvent::device_ids(device_vals);
    let data = match devices {
        Some(devs) => json!({ "page": page, "countdown": count, "devices": devs }),
        None => json!({ "page": page, "countdown": count }),
    };
    let ev = ps.store.emit("goto", Some(data));
    json_resp(StatusCode::OK, pb_push::to_api_json(&ev))
}

pub async fn post_refresh(State(ps): State<PushState>, req: Request) -> Response {
    let pairs = parse_query_pairs(req.uri().query());
    let Ok(reload) = query_bool(&pairs, "reload") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    ps.store.wake_now();
    if let Some(ref cb) = ps.on_refresh {
        cb();
    }
    let kind = if reload == Some(true) {
        "reload"
    } else {
        "refresh"
    };
    let ev = ps.store.emit(kind, None);
    json_resp(StatusCode::OK, pb_push::to_api_json(&ev))
}
