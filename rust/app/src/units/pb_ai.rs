use std::sync::Arc;

use super::pb_gate::{ListenerCtx, ListenerKind};
use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct AiState {
    pub sessions: Arc<pb_ai::sessions::SessionMonitor>,
    pub quotas: Arc<pb_ai::quotas::QuotaMonitor>,
    pub usage: Arc<pb_ai::usage::UsageMonitor>,
    pub github_stars: Arc<pb_ai::github_stars::GitHubStarsMonitor>,
    pub approvals: Arc<pb_ai::approvals::ApprovalStore>,
    pub copilot: Arc<pb_ai::copilot::CopilotApprovals>,
    pub ai_activity: Arc<pb_ai::ai_activity::AiActivityTracker>,
    pub config: Arc<pb_config::ConfigStore>,
    pub local_port: u16,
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

fn claude_timeout(config: &pb_config::ConfigStore) -> i32 {
    let (live, _) = config.get_live();
    live.get("claude")
        .and_then(|c| c.get("timeoutSec"))
        .and_then(Value::as_i64)
        .unwrap_or(90) as i32
}

fn workbuddy_timeout(config: &pb_config::ConfigStore) -> i32 {
    let (live, _) = config.get_live();
    live.get("workBuddy")
        .and_then(|c| c.get("timeoutSec"))
        .and_then(Value::as_i64)
        .unwrap_or(90) as i32
}

fn hook_config_resp(res: Result<(), String>) -> Response {
    match res {
        Ok(()) => StatusCode::OK.into_response(),
        Err(error) => json_resp(StatusCode::BAD_REQUEST, &json!({ "error": error })),
    }
}

async fn read_json_body(req: Request) -> Option<Value> {
    let bytes = axum::body::to_bytes(req.into_body(), 1024 * 1024)
        .await
        .ok()?;
    serde_json::from_slice::<Value>(&bytes).ok()
}

fn optional_hook_output(output: Option<Value>) -> Response {
    match output {
        Some(v) => json_resp(StatusCode::OK, &v),
        None => Response::builder()
            .status(StatusCode::OK)
            .header(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::OK.into_response()),
    }
}

// ------------------------------------------------------------------ /api/work & /api/quotas

pub async fn get_work(State(st): State<AiState>) -> Response {
    let sessions = st.sessions.clone();
    let feed = tokio::task::spawn_blocking(move || {
        sessions.build_work_feed(pb_ai::hooks::workbuddy_installed_cached())
    })
    .await
    .unwrap_or_else(|_| json!({ "sessions": [] }));
    json_resp(StatusCode::OK, &feed)
}

pub async fn get_work_conversation(State(st): State<AiState>, req: Request) -> Response {
    let Some(id) = query_param(req.uri().query(), "id") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let sessions = st.sessions.clone();
    let payload = tokio::task::spawn_blocking(move || sessions.conversation_for_phone(&id))
        .await
        .unwrap_or_else(|_| json!({ "enabled": false }));
    json_resp(StatusCode::OK, &payload)
}

pub async fn post_quota_refresh(State(st): State<AiState>) -> Response {
    st.quotas.on_manual_refresh();
    json_resp(StatusCode::ACCEPTED, &json!({"ok": true}))
}

pub async fn get_quotas(State(st): State<AiState>) -> Response {
    let quotas = st.quotas.clone();
    let payload = tokio::task::spawn_blocking(move || quotas.api_response())
        .await
        .unwrap_or_else(|_| json!({ "providers": [], "overview": Value::Null }));
    json_resp(StatusCode::OK, &payload)
}

// Price administration is only available to the local settings UI.
pub async fn price_editor(Extension(listener): Extension<ListenerCtx>) -> Response {
    if listener.kind != ListenerKind::LocalHttp {
        return StatusCode::FORBIDDEN.into_response();
    }
    axum::response::Html(include_str!("ai-prices.html")).into_response()
}

pub async fn get_prices(
    State(st): State<AiState>,
    Extension(listener): Extension<ListenerCtx>,
) -> Response {
    if listener.kind != ListenerKind::LocalHttp {
        return StatusCode::FORBIDDEN.into_response();
    }
    match tokio::task::spawn_blocking(move || st.usage.price_settings()).await {
        Ok(value) => Json(value).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

pub async fn put_prices(
    State(st): State<AiState>,
    Extension(listener): Extension<ListenerCtx>,
    Json(input): Json<Value>,
) -> Response {
    if listener.kind != ListenerKind::LocalHttp {
        return StatusCode::FORBIDDEN.into_response();
    }
    match tokio::task::spawn_blocking(move || st.usage.save_prices(&input)).await {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(error)) => json_resp(StatusCode::BAD_REQUEST, &json!({"error":error})),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

pub async fn get_ai_usage(State(st): State<AiState>) -> Response {
    let usage = st.usage.clone();
    let quotas = st.quotas.clone();
    let payload = tokio::task::spawn_blocking(move || {
        let mut payload = usage.with_quotas(&quotas.snapshot());
        payload["quotaRefreshing"] = json!(quotas.refresh_pending());
        payload
    })
    .await
    .unwrap_or_else(|_| json!({ "daily": [], "heatmap": [], "sources": [] }));
    json_resp(StatusCode::OK, &payload)
}

pub async fn get_github_stars(State(st): State<AiState>) -> Response {
    let stars = st.github_stars.clone();
    let payload = tokio::task::spawn_blocking(move || {
        json!({
            "repos": stars.snapshot(),
            "at": pb_ai::time_util::now_epoch_ms(),
        })
    })
    .await
    .unwrap_or_else(|_| json!({ "repos": [], "at": pb_ai::time_util::now_epoch_ms() }));
    json_resp(StatusCode::OK, &payload)
}

// ------------------------------------------------------------------ /api/approvals

pub async fn get_approvals(State(st): State<AiState>, req: Request) -> Response {
    if req.headers().contains_key("x-phonebox-app") {
        st.approvals.mark_phone_seen();
    }
    let payload = json!({
        "items": st.approvals.snapshot(),
        "now": st.approvals.agent_now(),
    });
    json_resp(StatusCode::OK, &payload)
}

pub async fn post_approval_decide(
    State(st): State<AiState>,
    Path(id): Path<String>,
    req: Request,
) -> Response {
    let Some(decision) = query_param(req.uri().query(), "decision") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let value = query_param(req.uri().query(), "value");
    if st.approvals.decide(&id, &decision, value.as_deref()) {
        StatusCode::OK.into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

// ------------------------------------------------------------------ Hook status / install / remove

pub async fn get_claude_hook(State(st): State<AiState>) -> Response {
    let (live, _) = st.config.get_live();
    json_resp(StatusCode::OK, &pb_ai::hooks::claude_status(&live))
}

pub async fn post_claude_hook(State(st): State<AiState>) -> Response {
    let (live, _) = st.config.get_live();
    hook_config_resp(pb_ai::hooks::claude_configure_all(
        true,
        st.local_port,
        &live,
    ))
}

pub async fn delete_claude_hook(State(st): State<AiState>) -> Response {
    let (live, _) = st.config.get_live();
    hook_config_resp(pb_ai::hooks::claude_configure_all(
        false,
        st.local_port,
        &live,
    ))
}

pub async fn get_codex_hook() -> Response {
    json_resp(StatusCode::OK, &pb_ai::hooks::codex_status())
}

pub async fn post_codex_hook(State(st): State<AiState>) -> Response {
    hook_config_resp(pb_ai::hooks::codex_configure(
        true,
        st.local_port,
        claude_timeout(&st.config),
    ))
}

pub async fn delete_codex_hook(State(st): State<AiState>) -> Response {
    hook_config_resp(pb_ai::hooks::codex_configure(
        false,
        st.local_port,
        claude_timeout(&st.config),
    ))
}

pub async fn get_cursor_hook() -> Response {
    json_resp(StatusCode::OK, &pb_ai::hooks::cursor_status())
}

pub async fn post_cursor_hook(State(st): State<AiState>) -> Response {
    hook_config_resp(pb_ai::hooks::cursor_configure(
        true,
        st.local_port,
        claude_timeout(&st.config),
        &pb_ai::hooks::cursor_hooks_path(),
    ))
}

pub async fn delete_cursor_hook(State(st): State<AiState>) -> Response {
    hook_config_resp(pb_ai::hooks::cursor_configure(
        false,
        st.local_port,
        claude_timeout(&st.config),
        &pb_ai::hooks::cursor_hooks_path(),
    ))
}

pub async fn get_pi_hook() -> Response {
    json_resp(StatusCode::OK, &pb_ai::hooks::pi_status())
}

pub async fn post_pi_hook(State(st): State<AiState>) -> Response {
    hook_config_resp(pb_ai::hooks::pi_configure_all(
        true,
        st.local_port,
        claude_timeout(&st.config),
    ))
}

pub async fn delete_pi_hook(State(st): State<AiState>) -> Response {
    hook_config_resp(pb_ai::hooks::pi_configure_all(
        false,
        st.local_port,
        claude_timeout(&st.config),
    ))
}

pub async fn get_workbuddy_hook() -> Response {
    json_resp(StatusCode::OK, &pb_ai::hooks::workbuddy_status())
}

pub async fn post_workbuddy_hook(State(st): State<AiState>) -> Response {
    hook_config_resp(pb_ai::hooks::workbuddy_configure(
        true,
        st.local_port,
        workbuddy_timeout(&st.config),
    ))
}

pub async fn delete_workbuddy_hook(State(st): State<AiState>) -> Response {
    hook_config_resp(pb_ai::hooks::workbuddy_configure(
        false,
        st.local_port,
        workbuddy_timeout(&st.config),
    ))
}

/// `GET /api/workbuddy/always` (`Program.cs:1538`).
pub async fn get_workbuddy_always() -> Response {
    match pb_ai::always::for_settings(None) {
        Some(val) => json_resp(StatusCode::OK, &val),
        None => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// `DELETE /api/workbuddy/always?key=...` (`Program.cs:1540`).
pub async fn delete_workbuddy_always(req: Request) -> Response {
    let key = query_param(req.uri().query(), "key");
    if pb_ai::always::forget_from_settings(key.as_deref(), None) {
        StatusCode::OK.into_response()
    } else {
        StatusCode::INTERNAL_SERVER_ERROR.into_response()
    }
}

/// `GET /api/pet/hook` (`AiActivity.cs:208-212`).
pub async fn get_pet_hook(State(st): State<AiState>) -> Response {
    let (live, _) = st.config.get_live();
    json_resp(StatusCode::OK, &pb_ai::ai_activity::pet_status(&live))
}

/// `POST /api/pet/hook` (`AiActivity.cs:213`).
pub async fn post_pet_hook(State(st): State<AiState>) -> Response {
    let (live, _) = st.config.get_live();
    let res = pb_ai::ai_activity::pet_configure_all(true, st.local_port, &live);
    st.ai_activity.forget();
    hook_config_resp(res)
}

/// `DELETE /api/pet/hook` (`AiActivity.cs:214`).
pub async fn delete_pet_hook(State(st): State<AiState>) -> Response {
    let (live, _) = st.config.get_live();
    let res = pb_ai::ai_activity::pet_configure_all(false, st.local_port, &live);
    st.ai_activity.forget();
    if res.is_ok() {
        st.ai_activity.clear();
    }
    hook_config_resp(res)
}

// ------------------------------------------------------------------ Runtime Permission Callbacks

pub async fn post_hook_claude_permission(State(st): State<AiState>, req: Request) -> Response {
    let Some(input) = read_json_body(req).await else {
        return optional_hook_output(None);
    };
    let out = pb_ai::hooks::handle_claude_permission(
        &input,
        &st.config,
        &st.approvals,
        &st.sessions,
        "Claude Code",
        Some("claude:"),
    )
    .await;
    optional_hook_output(out)
}

pub async fn post_hook_claude_continued(State(st): State<AiState>, req: Request) -> Response {
    if let Some(input) = read_json_body(req).await {
        let _ = pb_ai::hooks::handle_claude_continued(&input, &st.approvals);
    }
    optional_hook_output(None)
}

pub async fn post_hook_codex_permission(State(st): State<AiState>, req: Request) -> Response {
    let Some(input) = read_json_body(req).await else {
        return optional_hook_output(None);
    };
    let out = pb_ai::hooks::handle_claude_permission(
        &input,
        &st.config,
        &st.approvals,
        &st.sessions,
        "Codex",
        None,
    )
    .await;
    optional_hook_output(out)
}

pub async fn post_hook_cursor_permission(State(st): State<AiState>, req: Request) -> Response {
    let Some(input) = read_json_body(req).await else {
        return optional_hook_output(None);
    };
    let out =
        pb_ai::hooks::handle_cursor_permission(&input, &st.config, &st.approvals, &st.sessions)
            .await;
    optional_hook_output(out)
}

pub async fn post_hook_pi_permission(State(st): State<AiState>, req: Request) -> Response {
    let Some(input) = read_json_body(req).await else {
        return optional_hook_output(None);
    };
    let out =
        pb_ai::hooks::handle_pi_permission(&input, &st.config, &st.approvals, &st.sessions).await;
    optional_hook_output(out)
}

pub async fn post_hook_workbuddy_permission(State(st): State<AiState>, req: Request) -> Response {
    let Some(input) = read_json_body(req).await else {
        return optional_hook_output(None);
    };
    let out =
        pb_ai::hooks::handle_workbuddy_permission(&input, &st.config, &st.approvals, &st.sessions)
            .await;
    optional_hook_output(out)
}

/// `POST /api/hooks/claude/stop` (`Program.cs:1437-1444`).
pub async fn post_hook_claude_stop(State(st): State<AiState>, req: Request) -> Response {
    let Some(input) = read_json_body(req).await else {
        return optional_hook_output(None);
    };
    let out =
        pb_ai::hooks::handle_claude_stop(&input, &st.config, &st.approvals, &st.sessions).await;
    optional_hook_output(out)
}

/// `POST /api/hooks/claude/activity` (`AiActivity.cs:195-206`).
pub async fn post_hook_claude_activity(State(st): State<AiState>, req: Request) -> Response {
    if !st.ai_activity.is_on(&st.config) {
        return optional_hook_output(None);
    }
    if let Some(input) = read_json_body(req).await {
        st.ai_activity.record(&input);
    }
    optional_hook_output(None)
}

/// `POST /api/hooks/workbuddy/elicitation` (`Program.cs:1522-1529`).
pub async fn post_hook_workbuddy_elicitation(State(st): State<AiState>, req: Request) -> Response {
    let Some(input) = read_json_body(req).await else {
        return optional_hook_output(None);
    };
    let out =
        pb_ai::hooks::handle_workbuddy_elicitation(&input, &st.config, &st.approvals, &st.sessions)
            .await;
    optional_hook_output(out)
}

/// `POST /api/hooks/copilot/permission` (`Program.cs:1545-1550`).
pub async fn post_hook_copilot_permission(State(st): State<AiState>, req: Request) -> Response {
    let too_large = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<usize>().ok())
        .is_some_and(|n| n > pb_ai::copilot::MAX_BODY);
    if too_large {
        return json_resp(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "the body must be JSON of at most 64 KB" }),
        );
    }
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), pb_ai::copilot::MAX_BODY).await else {
        return json_resp(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "the body must be JSON of at most 64 KB" }),
        );
    };
    match st.copilot.create(&bytes) {
        Ok(val) => json_resp(StatusCode::OK, &val),
        Err(e) => {
            let status = StatusCode::from_u16(e.status).unwrap_or(StatusCode::BAD_REQUEST);
            json_resp(status, &json!({ "error": e.message }))
        }
    }
}

/// `GET /api/hooks/copilot/permission/history` (`Program.cs:1551`).
pub async fn get_hook_copilot_history(State(st): State<AiState>) -> Response {
    json_resp(StatusCode::OK, &st.copilot.history())
}

/// `GET /api/hooks/copilot/permission/{id}` (`Program.cs:1552`).
pub async fn get_hook_copilot_poll(
    State(st): State<AiState>,
    Path(id): Path<String>,
    req: Request,
) -> Response {
    let session = query_param(req.uri().query(), "session").unwrap_or_default();
    match st.copilot.poll(&id, &session) {
        Some(val) => json_resp(StatusCode::OK, &val),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `DELETE /api/hooks/copilot/permission/{id}` (`Program.cs:1554`).
pub async fn delete_hook_copilot_cancel(
    State(st): State<AiState>,
    Path(id): Path<String>,
    req: Request,
) -> Response {
    let session = query_param(req.uri().query(), "session").unwrap_or_default();
    if st.copilot.cancel(&id, &session) {
        StatusCode::OK.into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}
