use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Extension, Path, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct ConfigState {
    pub gate: super::pb_gate::GateState,
    pub adb: Arc<pb_bridge::adb::AdbTracker>,
    pub store: Arc<pb_config::ConfigStore>,
    pub charge: Option<Arc<pb_widgets::charge::ChargeGuard>>,
    pub local_port: u16,
    pub active_lan_port: Option<u16>,
    pub on_saved: Option<Arc<dyn Fn() + Send + Sync>>,
    pub on_restart: Option<Arc<dyn Fn() + Send + Sync>>,
}

fn json_response(status: StatusCode, body: String) -> Response {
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

pub async fn get_settings(
    State(cfg): State<ConfigState>,
    Extension(listener): Extension<super::pb_gate::ListenerCtx>,
    req: Request,
) -> Response {
    let headers = req.headers();
    let is_page = pb_config::is_settings_page(
        listener.kind == super::pb_gate::ListenerKind::LocalHttp,
        headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()),
        headers.get("sec-fetch-mode").and_then(|v| v.to_str().ok()),
        headers.get("sec-fetch-dest").and_then(|v| v.to_str().ok()),
    );
    let (body, version) = cfg.store.get_settings_json(is_page);
    let mut resp = json_response(StatusCode::OK, body);
    if let Ok(hv) = HeaderValue::from_str(&version.to_string()) {
        resp.headers_mut().insert("x-config-version", hv);
    }
    resp
}

pub async fn put_settings(State(cfg): State<ConfigState>, req: Request) -> Response {
    let ct_ok = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.starts_with("application/json"))
        .unwrap_or(false);
    if !ct_ok {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    let expected = req
        .headers()
        .get("x-config-version")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<i64>().ok());

    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 4 * 1024 * 1024).await else {
        return json_response(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Unreadable request body" }).to_string(),
        );
    };
    let Ok(mut body) = String::from_utf8(bytes.to_vec()) else {
        return json_response(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Invalid UTF-8 body" }).to_string(),
        );
    };

    let (live_pre, _) = cfg.store.get_live();
    if let Ok(Value::Object(mut proposed)) =
        serde_json::from_str::<Value>(&pb_config::jsonc::strip_jsonc(&body))
    {
        if let Some(site_err) = pb_widgets::websites::validate_websites_settings(&proposed) {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": site_err }).to_string(),
            );
        }
        if let Some(jf_err) = pb_widgets::jellyfin::validate_jellyfin_settings(&proposed, &live_pre)
        {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": jf_err }).to_string(),
            );
        }
        if let Some(ct_err) = pb_widgets::computer_time::validate_computer_time_settings(&proposed)
        {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": ct_err }).to_string(),
            );
        }
        if let Some(cam_err) = pb_widgets::camera::validate_camera_settings(&proposed) {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": cam_err }).to_string(),
            );
        }
        if let Some(con_err) = pb_widgets::deck::validate_console_settings(&proposed) {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": con_err }).to_string(),
            );
        }
        // Resolve Steam custom profile URL / vanity name into a 17-digit SteamID64 before commit lock.
        if let Some(steam_obj) = proposed.get("steam").and_then(Value::as_object)
            && let Some(raw_sid) = steam_obj.get("steamId").and_then(Value::as_str)
        {
            let trimmed = raw_sid.trim();
            if !trimmed.is_empty() && !pb_widgets::steam::is_steam_id64(trimmed) {
                let steam_enabled = steam_obj
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !steam_enabled || !pb_widgets::steam::steam_widget_wanted(&proposed) {
                    return json_response(
                        StatusCode::BAD_REQUEST,
                        json!({
                            "error": "Add a Steam widget to an enabled page and enable Steam before saving a profile URL"
                        })
                        .to_string(),
                    );
                }
                let incoming_key = steam_obj.get("apiKey").and_then(Value::as_str);
                let resolved_key = match incoming_key {
                    Some(k) => {
                        let t = k.trim();
                        if t.is_empty() {
                            None
                        } else {
                            Some(t.to_string())
                        }
                    }
                    None => live_pre
                        .get("steam")
                        .and_then(Value::as_object)
                        .and_then(|s| s.get("apiKey"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string),
                };
                let Some(api_key) = resolved_key else {
                    return json_response(
                        StatusCode::BAD_REQUEST,
                        json!({
                            "error": "Enter your Steam Web API key before saving a profile URL"
                        })
                        .to_string(),
                    );
                };
                let profile = trimmed.to_string();
                let key_for_call = api_key.clone();
                match tokio::task::spawn_blocking(move || {
                    pb_widgets::steam::resolve_account_id_sync(&profile, &key_for_call)
                })
                .await
                {
                    Ok(Ok(resolved_id)) => {
                        if let Some(s) = proposed.get_mut("steam").and_then(Value::as_object_mut) {
                            s.insert("steamId".to_string(), Value::String(resolved_id));
                        }
                        body = Value::Object(proposed).to_string();
                    }
                    Ok(Err(err)) => {
                        let safe = pb_widgets::steam::redact_api_key(&err, &api_key);
                        return json_response(
                            StatusCode::BAD_REQUEST,
                            json!({ "error": safe }).to_string(),
                        );
                    }
                    Err(_) => {
                        return json_response(
                            StatusCode::BAD_REQUEST,
                            json!({ "error": "Steam profile resolution failed" }).to_string(),
                        );
                    }
                }
            }
        }
    }

    let _guard = cfg.store.lock_commit();
    let (live, _) = cfg.store.get_live();
    let saved_port = live
        .get("port")
        .and_then(|v| v.as_u64())
        .unwrap_or(pb_config::endpoint::DEFAULT_PORT as u64) as u16;
    let mut ours = vec![cfg.local_port, saved_port];
    let usb_port = cfg.gate.usb.port();
    if usb_port > 0 {
        ours.push(usb_port);
    }
    if let Some(lp) = cfg.active_lan_port {
        ours.push(lp);
    }

    match cfg.store.save_settings(&body, expected, &ours) {
        Ok(ver) => {
            if let Some(ref cb) = cfg.on_saved {
                cb();
            }
            let mut resp = json_response(
                StatusCode::OK,
                json!({ "ok": true, "version": ver.to_string() }).to_string(),
            );
            if let Ok(hv) = HeaderValue::from_str(&ver.to_string()) {
                resp.headers_mut().insert("x-config-version", hv);
            }
            resp
        }
        Err((code, msg)) => {
            let st = StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST);
            json_response(st, json!({ "error": msg }).to_string())
        }
    }
}

pub async fn get_config(
    State(cfg): State<ConfigState>,
    Extension(listener): Extension<super::pb_gate::ListenerCtx>,
    req: Request,
) -> Response {
    let device = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    let standby_allowed = if listener.kind == super::pb_gate::ListenerKind::UsbTls {
        let (live, _) = cfg.store.get_cached();
        let pinned = live
            .get("deviceSerial")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let auth = req
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok());
        pinned.is_some_and(|pin| cfg.gate.usb.serials_of(auth).iter().any(|s| s == pin))
    } else {
        false
    };
    json_response(
        StatusCode::OK,
        cfg.store
            .get_public_config_json_for(device, standby_allowed),
    )
}

pub async fn get_settings_font(State(cfg): State<ConfigState>) -> Response {
    let font = cfg.store.font().info().map(|f| f.to_public_json());
    json_response(StatusCode::OK, json!({ "font": font }).to_string())
}

pub async fn get_clipboard() -> Response {
    json_response(
        StatusCode::OK,
        r#"{"recording":false,"windows":false,"items":[]}"#.to_string(),
    )
}

/// `POST /api/restart` (`Program.cs:472`).
pub async fn post_restart(State(cfg): State<ConfigState>) -> Response {
    if let Some(ref cb) = cfg.on_restart {
        cb();
    }
    StatusCode::OK.into_response()
}

fn shortcut_exists(cfg: &pb_config::ConfigStore, id: &str) -> bool {
    let (live, _) = cfg.get_live();
    live.get("shortcuts")
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter()
                .any(|s| s.get("id").and_then(Value::as_str) == Some(id))
        })
}

/// `GET /api/shortcuts/icon?id=...&upload=true` (`Program.cs:1865-1872`).
pub async fn get_shortcut_icon(State(cfg): State<ConfigState>, req: Request) -> Response {
    let Some(id) = query_param(req.uri().query(), "id") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if !shortcut_exists(&cfg.store, &id) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(found) = pb_config::icons::read_upload(&cfg.store.config_dir(), &id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static(found.content_type),
        )
        .header(
            "content-security-policy",
            HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox"),
        )
        .header(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        )
        .body(Body::from(found.bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// `POST /api/settings/shortcut-icon?id=...` (`Program.cs:1877, 2063-2087`).
pub async fn post_shortcut_icon(State(cfg): State<ConfigState>, req: Request) -> Response {
    let Some(id) = query_param(req.uri().query(), "id") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if !shortcut_exists(&cfg.store, &id) {
        return json_response(
            StatusCode::NOT_FOUND,
            json!({ "error": "Unknown shortcut (save it once first)" }).to_string(),
        );
    }
    let expected = req
        .headers()
        .get("x-config-version")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<i64>().ok());
    if let Some(exp) = expected
        && exp != cfg.store.cached_version()
    {
        return json_response(
            StatusCode::CONFLICT,
            json!({ "error": pb_config::CONFLICT_ERROR }).to_string(),
        );
    }
    let ct = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let Ok(bytes) =
        axum::body::to_bytes(req.into_body(), pb_config::icons::MAX_ICON_BYTES + 1).await
    else {
        return json_response(
            StatusCode::BAD_REQUEST,
            json!({ "error": "icon too large (max 512 KB)" }).to_string(),
        );
    };
    if let Err(err) =
        pb_config::icons::save_upload(&cfg.store.config_dir(), &id, ct.as_deref(), &bytes)
    {
        return json_response(StatusCode::BAD_REQUEST, json!({ "error": err }).to_string());
    }
    let ver = cfg.store.touch();
    if let Some(ref cb) = cfg.on_saved {
        cb();
    }
    json_response(
        StatusCode::OK,
        json!({ "version": ver.to_string() }).to_string(),
    )
}

fn header_config_version(req: &Request) -> Option<i64> {
    req.headers()
        .get("x-config-version")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<i64>().ok())
}

fn page_exists(cfg: &pb_config::ConfigStore, page_id: &str) -> bool {
    let (live, _) = cfg.get_live();
    live.get("pages")
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter()
                .any(|p| p.get("id").and_then(Value::as_str) == Some(page_id))
        })
}

fn asset_response(bytes: Vec<u8>, content_type: &'static str, immutable: bool) -> Response {
    let cc = if immutable {
        "private, max-age=31536000, immutable"
    } else {
        "no-store"
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, HeaderValue::from_static(content_type))
        .header(header::CACHE_CONTROL, HeaderValue::from_static(cc))
        .header(
            "x-content-type-options",
            HeaderValue::from_static("nosniff"),
        )
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

const UNKNOWN_PAGE: &str = "Unknown page (save it once first)";

/// `GET /api/wallpaper?v=...&page=...` (`Program.cs:1646, 2119`).
pub async fn get_wallpaper(State(cfg): State<ConfigState>, req: Request) -> Response {
    let v = query_param(req.uri().query(), "v");
    let page = query_param(req.uri().query(), "page");
    if let Some(ref pid) = page
        && !page_exists(&cfg.store, pid)
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let found = match page.as_deref() {
        None => cfg.store.wallpaper().read(),
        Some(pid) => cfg.store.page_pictures().read(pid),
    };
    let Some(blob) = found else {
        let exists = match page.as_deref() {
            None => cfg.store.wallpaper().exists(),
            Some(pid) => cfg.store.page_pictures().exists(pid),
        };
        return if exists {
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        } else {
            StatusCode::NOT_FOUND.into_response()
        };
    };
    let immutable = v.as_deref()
        == Some(
            pb_config::media_assets::content_revision(&blob.bytes)
                .to_string()
                .as_str(),
        );
    asset_response(blob.bytes, blob.content_type, immutable)
}

/// `POST /api/settings/wallpaper?page=...` (`Program.cs:1650, 2139`).
pub async fn post_settings_wallpaper(State(cfg): State<ConfigState>, req: Request) -> Response {
    let page = query_param(req.uri().query(), "page");
    if let Some(ref pid) = page
        && !page_exists(&cfg.store, pid)
    {
        return json_response(
            StatusCode::NOT_FOUND,
            json!({ "error": UNKNOWN_PAGE }).to_string(),
        );
    }
    let expected = header_config_version(&req);
    if cfg.store.version_conflict(expected) {
        return json_response(
            StatusCode::CONFLICT,
            json!({ "error": pb_config::CONFLICT_ERROR }).to_string(),
        );
    }
    let max_bytes = pb_config::media_assets::MAX_WALLPAPER_BYTES;
    let body_opt = axum::body::to_bytes(req.into_body(), max_bytes + 1)
        .await
        .ok()
        .filter(|b| b.len() <= max_bytes);

    let _guard = cfg.store.lock_commit();
    if cfg.store.version_conflict(expected) {
        return json_response(
            StatusCode::CONFLICT,
            json!({ "error": pb_config::CONFLICT_ERROR }).to_string(),
        );
    }
    if let Some(ref pid) = page
        && !page_exists(&cfg.store, pid)
    {
        return json_response(
            StatusCode::NOT_FOUND,
            json!({ "error": UNKNOWN_PAGE }).to_string(),
        );
    }
    let rev_now = || match page.as_deref() {
        None => cfg.store.wallpaper().revision(),
        Some(pid) => cfg.store.page_pictures().revision(pid),
    };
    let before = rev_now();
    let res = match page.as_deref() {
        None => cfg.store.wallpaper().save(body_opt.as_deref()),
        Some(pid) => cfg.store.page_pictures().save(pid, body_opt.as_deref()),
    };
    if let Err(err) = res {
        if rev_now() == before {
            return json_response(StatusCode::BAD_REQUEST, json!({ "error": err }).to_string());
        }
        let ver = cfg.store.touch();
        if let Some(ref cb) = cfg.on_saved {
            cb();
        }
        return json_response(
            StatusCode::CONFLICT,
            json!({ "error": err, "version": ver.to_string() }).to_string(),
        );
    }
    let ver = cfg.store.touch();
    if let Some(ref cb) = cfg.on_saved {
        cb();
    }
    json_response(
        StatusCode::OK,
        json!({ "version": ver.to_string() }).to_string(),
    )
}

/// `DELETE /api/settings/wallpaper?page=...` (`Program.cs:1652`).
pub async fn delete_settings_wallpaper(State(cfg): State<ConfigState>, req: Request) -> Response {
    let page = query_param(req.uri().query(), "page");
    let expected = header_config_version(&req);
    let _guard = cfg.store.lock_commit();
    if let Some(ref pid) = page
        && !page_exists(&cfg.store, pid)
    {
        return json_response(
            StatusCode::NOT_FOUND,
            json!({ "error": UNKNOWN_PAGE }).to_string(),
        );
    }
    if cfg.store.version_conflict(expected) {
        return json_response(
            StatusCode::CONFLICT,
            json!({ "error": pb_config::CONFLICT_ERROR }).to_string(),
        );
    }
    let res = match page.as_deref() {
        None => cfg.store.wallpaper().remove(),
        Some(pid) => cfg.store.page_pictures().remove(pid),
    };
    let ver = cfg.store.touch();
    if let Some(ref cb) = cfg.on_saved {
        cb();
    }
    match res {
        Ok(()) => json_response(
            StatusCode::OK,
            json!({ "version": ver.to_string() }).to_string(),
        ),
        Err(err) => json_response(
            StatusCode::CONFLICT,
            json!({ "error": err, "version": ver.to_string() }).to_string(),
        ),
    }
}

/// `GET /api/font?v=...` (`Program.cs:1621`).
pub async fn get_font(State(cfg): State<ConfigState>, req: Request) -> Response {
    let v = query_param(req.uri().query(), "v");
    let Some(blob) = cfg.store.font().read(v.as_deref()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    asset_response(blob.bytes, blob.content_type, v.is_some())
}

/// `POST /api/settings/font` (`Program.cs:1631, 2178`).
pub async fn post_settings_font(State(cfg): State<ConfigState>, req: Request) -> Response {
    let expected = header_config_version(&req);
    if cfg.store.version_conflict(expected) {
        return json_response(
            StatusCode::CONFLICT,
            json!({ "error": pb_config::CONFLICT_ERROR }).to_string(),
        );
    }
    let max_bytes = pb_config::media_assets::MAX_FONT_BYTES;
    let body_opt = axum::body::to_bytes(req.into_body(), max_bytes + 1)
        .await
        .ok()
        .filter(|b| b.len() <= max_bytes);

    let _guard = cfg.store.lock_commit();
    if cfg.store.version_conflict(expected) {
        return json_response(
            StatusCode::CONFLICT,
            json!({ "error": pb_config::CONFLICT_ERROR }).to_string(),
        );
    }
    let before = cfg.store.font().info();
    if let Err(err) = cfg.store.font().save(body_opt.as_deref()) {
        if cfg.store.font().info() == before {
            return json_response(StatusCode::BAD_REQUEST, json!({ "error": err }).to_string());
        }
        let ver = cfg.store.touch();
        if let Some(ref cb) = cfg.on_saved {
            cb();
        }
        return json_response(
            StatusCode::CONFLICT,
            json!({ "error": err, "version": ver.to_string() }).to_string(),
        );
    }
    let ver = cfg.store.touch();
    if let Some(ref cb) = cfg.on_saved {
        cb();
    }
    json_response(
        StatusCode::OK,
        json!({ "version": ver.to_string() }).to_string(),
    )
}

/// `DELETE /api/settings/font` (`Program.cs:1632`).
pub async fn delete_settings_font(State(cfg): State<ConfigState>, req: Request) -> Response {
    let expected = header_config_version(&req);
    let _guard = cfg.store.lock_commit();
    if cfg.store.version_conflict(expected) {
        return json_response(
            StatusCode::CONFLICT,
            json!({ "error": pb_config::CONFLICT_ERROR }).to_string(),
        );
    }
    let res = cfg.store.font().remove();
    let ver = cfg.store.touch();
    if let Some(ref cb) = cfg.on_saved {
        cb();
    }
    match res {
        Ok(()) => json_response(
            StatusCode::OK,
            json!({ "version": ver.to_string() }).to_string(),
        ),
        Err(err) => json_response(
            StatusCode::CONFLICT,
            json!({ "error": err, "version": ver.to_string() }).to_string(),
        ),
    }
}

/// `GET /api/sound/{kind}?v=...` (`Program.cs:1895, 2089`).
pub async fn get_sound(
    State(cfg): State<ConfigState>,
    Path(kind): Path<String>,
    req: Request,
) -> Response {
    if !pb_config::media_assets::SoundUploads::is_valid_kind(&kind) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(blob) = cfg.store.sounds().read(&kind) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let v = query_param(req.uri().query(), "v");
    let immutable = v.as_deref()
        == Some(
            pb_config::media_assets::content_revision(&blob.bytes)
                .to_string()
                .as_str(),
        );
    asset_response(blob.bytes, blob.content_type, immutable)
}

/// `POST /api/settings/sound?kind=...` (`Program.cs:1899, 2099`).
pub async fn post_settings_sound(State(cfg): State<ConfigState>, req: Request) -> Response {
    let kind = query_param(req.uri().query(), "kind").unwrap_or_default();
    if !pb_config::media_assets::SoundUploads::is_valid_kind(&kind) {
        return json_response(
            StatusCode::NOT_FOUND,
            json!({ "error": "Unknown notification sound" }).to_string(),
        );
    }
    let expected = header_config_version(&req);
    if cfg.store.version_conflict(expected) {
        return json_response(
            StatusCode::CONFLICT,
            json!({ "error": pb_config::CONFLICT_ERROR }).to_string(),
        );
    }
    let ct = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let max_bytes = pb_config::media_assets::MAX_SOUND_BYTES;
    let body_opt = axum::body::to_bytes(req.into_body(), max_bytes + 1)
        .await
        .ok()
        .filter(|b| b.len() <= max_bytes);

    let _guard = cfg.store.lock_commit();
    if cfg.store.version_conflict(expected) {
        return json_response(
            StatusCode::CONFLICT,
            json!({ "error": pb_config::CONFLICT_ERROR }).to_string(),
        );
    }
    if let Err(err) = cfg
        .store
        .sounds()
        .save(&kind, ct.as_deref(), body_opt.as_deref())
    {
        return json_response(StatusCode::BAD_REQUEST, json!({ "error": err }).to_string());
    }
    let ver = cfg.store.touch();
    if let Some(ref cb) = cfg.on_saved {
        cb();
    }
    let rev = cfg.store.sounds().revision(&kind).map(|r| r.to_string());
    json_response(
        StatusCode::OK,
        json!({ "version": ver.to_string(), "rev": rev }).to_string(),
    )
}

/// `DELETE /api/settings/sound?kind=...` (`Program.cs:1903`).
pub async fn delete_settings_sound(State(cfg): State<ConfigState>, req: Request) -> Response {
    let kind = query_param(req.uri().query(), "kind").unwrap_or_default();
    if !pb_config::media_assets::SoundUploads::is_valid_kind(&kind) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let expected = header_config_version(&req);
    let _guard = cfg.store.lock_commit();
    if cfg.store.version_conflict(expected) {
        return json_response(
            StatusCode::CONFLICT,
            json!({ "error": pb_config::CONFLICT_ERROR }).to_string(),
        );
    }
    if !cfg.store.sounds().remove(&kind) {
        return json_response(
            StatusCode::CONFLICT,
            json!({ "error": "Could not remove the custom sound. Check that the file is writable and try again." })
                .to_string(),
        );
    }
    let ver = cfg.store.touch();
    if let Some(ref cb) = cfg.on_saved {
        cb();
    }
    json_response(
        StatusCode::OK,
        json!({ "version": ver.to_string() }).to_string(),
    )
}

/// `POST /api/widget/{pageId}/{widgetId}/note?text=...&version=...` (`Program.cs:617`).
pub async fn post_widget_note(
    State(cfg): State<ConfigState>,
    Path((page_id, widget_id)): Path<(String, String)>,
    req: Request,
) -> Response {
    let text = query_param(req.uri().query(), "text");
    let expected = query_param(req.uri().query(), "version").and_then(|s| s.parse::<i64>().ok());
    let _guard = cfg.store.lock_commit();
    let (live, _) = cfg.store.get_live();
    let saved_port = live
        .get("port")
        .and_then(|v| v.as_u64())
        .unwrap_or(pb_config::endpoint::DEFAULT_PORT as u64) as u16;
    let ours = [cfg.local_port, saved_port];
    let r = pb_config::widget_edits::apply_note_edit(
        &cfg.store,
        &page_id,
        &widget_id,
        text.as_deref(),
        expected,
        &ours,
    );
    if r.status == 200 {
        if let Some(ref cb) = cfg.on_saved {
            cb();
        }
        return json_response(StatusCode::OK, json!({ "version": r.version }).to_string());
    }
    let st = StatusCode::from_u16(r.status).unwrap_or(StatusCode::BAD_REQUEST);
    json_response(st, json!({ "error": r.error }).to_string())
}

/// `POST /api/widget/{pageId}/{widgetId}/checklist?op=...&index=...&text=...&expect=...&version=...` (`Program.cs:652`).
pub async fn post_widget_checklist(
    State(cfg): State<ConfigState>,
    Path((page_id, widget_id)): Path<(String, String)>,
    req: Request,
) -> Response {
    let q = req.uri().query();
    let op = query_param(q, "op");
    let index = query_param(q, "index");
    let text = query_param(q, "text");
    let expect = query_param(q, "expect");
    let expected = query_param(q, "version").and_then(|s| s.parse::<i64>().ok());
    let _guard = cfg.store.lock_commit();
    let (live, _) = cfg.store.get_live();
    let saved_port = live
        .get("port")
        .and_then(|v| v.as_u64())
        .unwrap_or(pb_config::endpoint::DEFAULT_PORT as u64) as u16;
    let ours = [cfg.local_port, saved_port];
    let r = pb_config::widget_edits::apply_checklist_edit(
        &cfg.store,
        &page_id,
        &widget_id,
        op.as_deref(),
        index.as_deref(),
        text.as_deref(),
        expect.as_deref(),
        expected,
        &ours,
    );
    if r.status == 200 {
        if let Some(ref cb) = cfg.on_saved {
            cb();
        }
        return json_response(
            StatusCode::OK,
            json!({ "version": r.version, "items": r.items }).to_string(),
        );
    }
    let st = StatusCode::from_u16(r.status).unwrap_or(StatusCode::BAD_REQUEST);
    json_response(st, json!({ "error": r.error }).to_string())
}

/// `DELETE /api/settings/shortcut-icon?id=...` (`Program.cs:1881`).
pub async fn delete_shortcut_icon(State(cfg): State<ConfigState>, req: Request) -> Response {
    let Some(id) = query_param(req.uri().query(), "id") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    pb_config::icons::delete_upload(&cfg.store.config_dir(), &id);
    let ver = cfg.store.touch();
    if let Some(ref cb) = cfg.on_saved {
        cb();
    }
    json_response(
        StatusCode::OK,
        json!({ "version": ver.to_string() }).to_string(),
    )
}
