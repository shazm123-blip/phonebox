use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Extension, Path, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::pb_gate::{ListenerCtx, ListenerKind};

#[derive(Clone)]
pub struct WidgetsState {
    pub stocks: Arc<pb_widgets::stocks::StockService>,
    pub guba: Arc<pb_widgets::guba::GubaFeed>,
    pub command: Arc<pb_widgets::command::CommandRunner>,
    pub calendar: Arc<pb_widgets::calendar::CalendarMonitor>,
    pub feeds: Arc<pb_widgets::feeds::FeedMonitor>,
    pub websites: Arc<pb_widgets::websites::WebsiteMonitor>,
    pub photos: Arc<pb_widgets::photos::PhotoFrame>,
    pub computer_time: Arc<pb_widgets::computer_time::ComputerTime>,
    pub docker: Arc<pb_widgets::docker::DockerMonitor>,
    pub mail: Arc<pb_widgets::mail::MailMonitor>,
    pub llamaswap: Arc<pb_widgets::llamaswap::LlamaSwapMonitor>,
    pub slack: Arc<pb_widgets::slack::SlackMonitor>,
    pub trello: Arc<pb_widgets::trello::TrelloMonitor>,
    pub gitea: Arc<pb_widgets::gitea::GiteaMonitor>,
    pub ha: Arc<pb_widgets::ha::HomeAssistant>,
    pub charge: Arc<pb_widgets::charge::ChargeGuard>,
    pub mqtt: Arc<pb_widgets::mqtt::MqttService>,
    pub obs: Arc<pb_widgets::obs::ObsMonitor>,
    pub jellyfin: Arc<pb_widgets::jellyfin::JellyfinMonitor>,
    pub steam: Arc<pb_widgets::steam::SteamMonitor>,
    pub steam_library: Arc<pb_widgets::steam::SteamLibrary>,
    pub discord: Arc<pb_widgets::discord::DiscordMonitor>,
    pub klipper: Arc<pb_widgets::klipper::KlipperMonitor>,
    pub octoprint: Arc<pb_widgets::octoprint::OctoPrintMonitor>,
    pub bambu: Arc<pb_widgets::bambu::BambuMonitor>,
    pub bambu_camera: Arc<pb_widgets::bambu::BambuCamera>,
    pub spotify: Arc<pb_widgets::spotify::SpotifyControl>,
    pub plex: Arc<pb_widgets::plex::PlexControl>,
    pub deck: Arc<pb_widgets::deck::ControlDeck>,
    pub camera: Arc<pb_widgets::camera::CameraFeeds>,
    pub dictation: Arc<pb_widgets::dictation::DictationService>,
    pub update: Arc<pb_widgets::update::UpdateService>,
    pub pets: Arc<pb_widgets::pets::PetSpritesStore>,
    pub usb: Arc<pb_tls::usb::UsbLink>,
    pub config: Arc<pb_config::ConfigStore>,
    pub local_port: u16,
    pub on_saved: Option<Arc<dyn Fn() + Send + Sync>>,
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

fn json_value(status: StatusCode, val: &Value) -> Response {
    json_response(status, val.to_string())
}

fn json_serialize<T: serde::Serialize>(status: StatusCode, val: &T) -> Response {
    match serde_json::to_string(val) {
        Ok(s) => json_response(status, s),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn query_param(query: Option<&str>, key: &str) -> Option<String> {
    let q = query?;
    form_urlencoded::parse(q.as_bytes())
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.into_owned())
}

fn parse_bool_query(raw: Option<&str>) -> bool {
    raw.is_some_and(|s| s.eq_ignore_ascii_case("true") || s == "1")
}

fn parse_opt_bool_query(raw: Option<&str>) -> Option<bool> {
    let s = raw?.trim();
    if s.eq_ignore_ascii_case("true") || s == "1" {
        Some(true)
    } else if s.eq_ignore_ascii_case("false") || s == "0" {
        Some(false)
    } else {
        None
    }
}

/// `GET /api/stocks` (`Program.cs:700`).
pub async fn get_stocks(State(w): State<WidgetsState>) -> Response {
    if !w.stocks.has_widget(false) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let stocks = Arc::clone(&w.stocks);
    let snap = tokio::task::spawn_blocking(move || stocks.snapshot())
        .await
        .unwrap_or(pb_widgets::stocks::StockSnapshot {
            quotes: Vec::new(),
            updated: 0,
            error: Some("fetch failed".to_string()),
        });
    json_serialize(StatusCode::OK, &snap)
}

/// `GET /api/stocks/minutes?code=...` (`Program.cs:707`).
pub async fn get_stocks_minutes(State(w): State<WidgetsState>, req: Request) -> Response {
    if !w.stocks.has_widget(true) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let code = query_param(req.uri().query(), "code");
    match w.stocks.minutes(code.as_deref()).await {
        Ok(res) => {
            if res.points.is_none() {
                let err = res.error.unwrap_or_else(|| "no data".to_string());
                json_value(StatusCode::NOT_FOUND, &json!({ "error": err }))
            } else {
                json_value(StatusCode::OK, &res.to_ok_json())
            }
        }
        Err(err) => json_value(StatusCode::NOT_FOUND, &json!({ "error": err })),
    }
}

/// `GET /api/guba?code=...&count=...` (`Program.cs:717`).
pub async fn get_guba(State(w): State<WidgetsState>, req: Request) -> Response {
    let q = req.uri().query();
    let code = query_param(q, "code");
    if !w.guba.widget_allows(code.as_deref()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let count = query_param(q, "count")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(10);
    match w.guba.fetch(code.as_deref().unwrap_or(""), count).await {
        Ok(val) => json_value(StatusCode::OK, &val),
        Err(err) => json_value(StatusCode::NOT_FOUND, &json!({ "error": err })),
    }
}

/// `GET /api/proxy?url=...` (`Program.cs:1815`).
pub async fn get_proxy(req: Request) -> Response {
    let url = query_param(req.uri().query(), "url");
    match pb_widgets::proxy::fetch_proxy(url.as_deref()).await {
        Ok(reply) => {
            let status = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::BAD_GATEWAY);
            let ct = HeaderValue::from_str(&reply.content_type)
                .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
            Response::builder()
                .status(status)
                .header(header::CONTENT_TYPE, ct)
                .body(Body::from(reply.body))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        Err((code, msg)) => {
            let status = StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_GATEWAY);
            match msg {
                Some(m) => json_value(status, &json!({ "error": m })),
                None => status.into_response(),
            }
        }
    }
}

/// `GET /api/widget/{page}/{widget}?force=...` (`Program.cs:1600`).
pub async fn get_command_widget(
    State(w): State<WidgetsState>,
    Path((page, widget)): Path<(String, String)>,
    req: Request,
) -> Response {
    let force = parse_bool_query(query_param(req.uri().query(), "force").as_deref());
    match w.command.read(&page, &widget, force) {
        Some(res) => json_serialize(StatusCode::OK, &res),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `GET /api/calendar` (`Program.cs:834`).
pub async fn get_calendar(State(w): State<WidgetsState>) -> Response {
    let snap = w.calendar.snapshot();
    json_serialize(StatusCode::OK, &snap)
}

/// `GET /api/feeds` (`Program.cs:837`).
pub async fn get_feeds(State(w): State<WidgetsState>) -> Response {
    let snap = w.feeds.snapshot();
    json_serialize(StatusCode::OK, &snap)
}

/// `POST /api/feeds/open?id=...` (`Program.cs:905`).
pub async fn post_feeds_open(State(w): State<WidgetsState>, req: Request) -> Response {
    let id = query_param(req.uri().query(), "id");
    let feeds = Arc::clone(&w.feeds);
    let res = tokio::task::spawn_blocking(move || feeds.open_article(id.as_deref())).await;
    match res {
        Ok(Ok(())) => json_value(StatusCode::OK, &json!({ "ok": true })),
        Ok(Err(err)) => json_value(StatusCode::BAD_REQUEST, &json!({ "error": err })),
        Err(_) => json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "Could not open it on the computer" }),
        ),
    }
}

/// `GET /api/websites` (`Program.cs:981`).
pub async fn get_websites(State(w): State<WidgetsState>) -> Response {
    let snap = w.websites.snapshot();
    json_serialize(StatusCode::OK, &snap)
}

fn parse_website_site(bytes: &[u8]) -> Option<pb_widgets::websites::WebsiteSite> {
    let val: Value = serde_json::from_slice(bytes).ok()?;
    let obj = val.as_object()?;
    let str_field = |k: &str| {
        obj.iter()
            .find(|(ek, _)| ek.eq_ignore_ascii_case(k))
            .and_then(|(_, v)| v.as_str())
            .map(str::to_string)
    };
    let expect_status = obj
        .iter()
        .find(|(ek, _)| ek.eq_ignore_ascii_case("expectStatus"))
        .and_then(|(_, v)| {
            v.as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u16>().ok()))
        });
    Some(pb_widgets::websites::WebsiteSite {
        id: str_field("id").unwrap_or_default(),
        name: str_field("name").unwrap_or_default(),
        url: str_field("url").unwrap_or_default(),
        expect_status,
        contains: str_field("contains"),
        fingerprint: str_field("fingerprint"),
    })
}

/// `POST /api/websites/test` (`Program.cs:1013`).
pub async fn post_websites_test(req: Request) -> Response {
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 256 * 1024).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let site = parse_website_site(&bytes);
    let res = pb_widgets::websites::WebsiteMonitor::test_site(site).await;
    json_serialize(StatusCode::OK, &res)
}

/// `GET /api/photos` (`Program.cs:843`).
pub async fn get_photos(State(w): State<WidgetsState>) -> Response {
    let res = w.photos.list();
    json_serialize(StatusCode::OK, &res)
}

/// `GET /api/photos/{id}` (`Program.cs:848`).
pub async fn get_photo_by_id(State(w): State<WidgetsState>, Path(id): Path<String>) -> Response {
    match w.photos.fetch(&id).await {
        Ok(payload) => Response::builder()
            .status(StatusCode::OK)
            .header(
                header::CONTENT_TYPE,
                HeaderValue::from_static(payload.content_type),
            )
            .header(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, max-age=86400"),
            )
            .header(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            )
            .body(Body::from(payload.bytes))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        Err(error) => json_value(StatusCode::NOT_FOUND, &json!({ "error": error })),
    }
}

/// `GET /api/photos/{id}/name?widget=...` (`Program.cs:857`).
pub async fn get_photo_name(
    State(w): State<WidgetsState>,
    Path(id): Path<String>,
    req: Request,
) -> Response {
    let device = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    let widget = query_param(req.uri().query(), "widget");
    let name = w.photos.photo_name(&id, device, widget.as_deref());
    let mut resp = json_value(StatusCode::OK, &json!({ "name": name }));
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

/// `POST /api/immich/albums` (`Program.cs:1048`).
pub async fn post_immich_albums(State(w): State<WidgetsState>, req: Request) -> Response {
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 256 * 1024).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let parsed: pb_widgets::photos::ImmichAlbumsRequest =
        serde_json::from_slice(&bytes).unwrap_or(pb_widgets::photos::ImmichAlbumsRequest {
            url: None,
            key: None,
        });
    let val = w.photos.immich_albums(parsed).await;
    json_value(StatusCode::OK, &val)
}

/// `GET /api/computer-time?widget=...` (`Program.cs:1032`).
pub async fn get_computer_time(State(w): State<WidgetsState>, req: Request) -> Response {
    let device = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    let widget = query_param(req.uri().query(), "widget");
    match w.computer_time.widget_snapshot(device, widget.as_deref()) {
        Ok(val) => json_value(StatusCode::OK, &val),
        Err((code, msg)) => {
            let status = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            json_value(status, &json!({ "error": msg }))
        }
    }
}

/// `GET /api/computer-time/apps` (`Program.cs:1037`).
pub async fn get_computer_time_apps(State(w): State<WidgetsState>) -> Response {
    match w.computer_time.list_apps() {
        Ok(val) => json_value(StatusCode::OK, &val),
        Err((code, msg)) => {
            let status = StatusCode::from_u16(code).unwrap_or(StatusCode::SERVICE_UNAVAILABLE);
            json_value(status, &json!({ "error": msg }))
        }
    }
}

/// `POST /api/computer-time/clear` (`Program.cs:1040`).
pub async fn post_computer_time_clear(State(w): State<WidgetsState>) -> Response {
    match w.computer_time.clear() {
        Ok(()) => json_value(StatusCode::OK, &json!({ "ok": true })),
        Err(msg) => json_value(StatusCode::SERVICE_UNAVAILABLE, &json!({ "error": msg })),
    }
}

fn no_store(mut resp: Response) -> Response {
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

/// `GET /api/docker` (`Program.cs:909`).
pub async fn get_docker(State(w): State<WidgetsState>) -> Response {
    let resp = w.docker.snapshot().await;
    json_serialize(StatusCode::OK, &resp)
}

/// `POST /api/docker/{id}/{action}` (`Program.cs:911`).
pub async fn post_docker_action(
    State(w): State<WidgetsState>,
    Path((id, action)): Path<(String, String)>,
) -> Response {
    match w.docker.act(&id, &action).await {
        Ok(()) => json_value(StatusCode::OK, &json!({ "ok": true })),
        Err(error) => json_value(StatusCode::BAD_REQUEST, &json!({ "error": error })),
    }
}

/// `GET /api/mail` (`Program.cs:1005`).
pub async fn get_mail(State(w): State<WidgetsState>) -> Response {
    let snap = w.mail.snapshot();
    no_store(json_serialize(StatusCode::OK, &snap))
}

fn parse_mail_account_input(bytes: &[u8]) -> pb_widgets::mail::MailAccountInput {
    let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(bytes) else {
        return pb_widgets::mail::MailAccountInput::default();
    };
    let str_opt = |k: &str| {
        obj.iter()
            .find(|(ek, _)| ek.eq_ignore_ascii_case(k))
            .and_then(|(_, v)| v.as_str())
            .map(str::to_string)
    };
    let port = obj
        .iter()
        .find(|(ek, _)| ek.eq_ignore_ascii_case("port"))
        .and_then(|(_, v)| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
        });
    let start_tls = obj
        .iter()
        .find(|(ek, _)| ek.eq_ignore_ascii_case("startTls"))
        .and_then(|(_, v)| v.as_bool())
        .unwrap_or(false);
    pb_widgets::mail::MailAccountInput {
        name: str_opt("name"),
        host: str_opt("host"),
        port,
        start_tls,
        username: str_opt("username"),
        password: str_opt("password"),
        folders: str_opt("folders"),
    }
}

/// `POST /api/mail/test` (local-only, `Program.cs:1011`).
pub async fn post_mail_test(State(w): State<WidgetsState>, req: Request) -> Response {
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 256 * 1024).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let inp = parse_mail_account_input(&bytes);
    let res = w.mail.test_account(inp).await;
    json_serialize(StatusCode::OK, &res)
}

/// `GET /api/llamaswap` (`Program.cs`).
pub async fn get_llamaswap(State(w): State<WidgetsState>) -> Response {
    let val = w.llamaswap.snapshot_json();
    no_store(json_value(StatusCode::OK, &val))
}

/// `GET /api/slack` (`Program.cs`).
pub async fn get_slack(State(w): State<WidgetsState>) -> Response {
    let val = w.slack.snapshot_json();
    no_store(json_value(StatusCode::OK, &val))
}

/// `GET /api/slack/scopes` (local-only, `Program.cs`).
pub async fn get_slack_scopes(State(w): State<WidgetsState>) -> Response {
    let scopes = w.slack.extra_scopes();
    no_store(json_value(
        StatusCode::OK,
        &json!({ "extraScopes": scopes }),
    ))
}

/// `POST /api/slack/refresh` (`Program.cs`).
pub async fn post_slack_refresh(State(w): State<WidgetsState>) -> Response {
    let res = w.slack.refresh();
    no_store(json_serialize(StatusCode::OK, &res))
}

/// `GET /api/trello` (`Program.cs:987`).
pub async fn get_trello(State(w): State<WidgetsState>) -> Response {
    let val = w.trello.snapshot_json();
    no_store(json_value(StatusCode::OK, &val))
}

/// `POST /api/trello/open?id=...&page=...&widget=...` (`Program.cs`).
pub async fn post_trello_open(State(w): State<WidgetsState>, req: Request) -> Response {
    let q = req.uri().query();
    let id = query_param(q, "id");
    let page = query_param(q, "page");
    let widget = query_param(q, "widget");
    let trello = Arc::clone(&w.trello);
    let res = tokio::task::spawn_blocking(move || {
        trello.open_card(id.as_deref(), page.as_deref(), widget.as_deref())
    })
    .await;
    match res {
        Ok(Ok(())) => json_value(StatusCode::OK, &json!({ "ok": true })),
        Ok(Err(error)) => json_value(StatusCode::BAD_REQUEST, &json!({ "error": error })),
        Err(_) => json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "Could not open it on the computer" }),
        ),
    }
}

/// `GET /api/gitea` (`Program.cs`).
pub async fn get_gitea(State(w): State<WidgetsState>) -> Response {
    let val = w.gitea.snapshot_json();
    no_store(json_value(StatusCode::OK, &val))
}

/// `GET /api/ha/states?ids=a,b` (`HomeAssistant.cs`).
pub async fn get_ha_states(State(w): State<WidgetsState>, req: Request) -> Response {
    let ids = query_param(req.uri().query(), "ids");
    let val = w.ha.states(ids.as_deref()).await;
    no_store(json_value(StatusCode::OK, &val))
}

/// `GET /api/ha/entities` (local-only).
pub async fn get_ha_entities(State(w): State<WidgetsState>) -> Response {
    let val = w.ha.entities().await;
    no_store(json_value(StatusCode::OK, &val))
}

/// `GET /api/ha/dashboards` (local-only).
pub async fn get_ha_dashboards(State(w): State<WidgetsState>) -> Response {
    let val = w.ha.dashboards().await;
    no_store(json_value(StatusCode::OK, &val))
}

/// `POST /api/ha/toggle/{id}`.
pub async fn post_ha_toggle(State(w): State<WidgetsState>, Path(id): Path<String>) -> Response {
    match w.ha.toggle(&id).await {
        Ok(()) => no_store(json_value(StatusCode::OK, &json!({ "ok": true }))),
        Err(error) => no_store(json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": error }),
        )),
    }
}

/// `POST /api/ha/test` (local-only).
pub async fn post_ha_test(State(w): State<WidgetsState>, req: Request) -> Response {
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 256 * 1024).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let (url, token) = match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(obj)) => (
            obj.get("url").and_then(Value::as_str).map(str::to_string),
            obj.get("token").and_then(Value::as_str).map(str::to_string),
        ),
        _ => (None, None),
    };
    let val = w.ha.test(url.as_deref(), token.as_deref()).await;
    no_store(json_value(StatusCode::OK, &val))
}

/// `POST /api/conversation/process?widget=...` (HA Voice Assist).
pub async fn post_conversation_process(State(w): State<WidgetsState>, req: Request) -> Response {
    let media_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| {
            s.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    let json_ct = media_type == "application/json"
        || (media_type.starts_with("application/") && media_type.ends_with("+json"));
    if !json_ct {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    let device = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string());
    let widget = query_param(req.uri().query(), "widget");
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 64 * 1024).await else {
        return no_store(json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "invalid request", "errorCode": "invalidRequest" }),
        ));
    };
    let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(&bytes) else {
        return no_store(json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "invalid request", "errorCode": "invalidRequest" }),
        ));
    };
    let text = obj.get("text").and_then(Value::as_str);
    match w
        .ha
        .conversation_process(device.as_deref(), widget.as_deref(), text)
        .await
    {
        Ok(reply) => no_store(json_value(
            StatusCode::OK,
            &json!({ "ok": true, "reply": reply }),
        )),
        Err((code, err_code, msg)) => {
            let status = StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_GATEWAY);
            no_store(json_value(
                status,
                &json!({ "error": msg, "errorCode": err_code, "status": code }),
            ))
        }
    }
}

/// `POST /api/charge/test?action=on|off` (local-only).
pub async fn post_charge_test(State(w): State<WidgetsState>, req: Request) -> Response {
    let action = query_param(req.uri().query(), "action").unwrap_or_default();
    match w.charge.test_switch(&action).await {
        Ok(()) => no_store(json_value(StatusCode::OK, &json!({ "ok": true }))),
        Err(error) => no_store(json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": error }),
        )),
    }
}

/// `GET /api/mqtt/status`.
pub async fn get_mqtt_status(State(w): State<WidgetsState>) -> Response {
    let st = w.mqtt.status();
    no_store(json_serialize(StatusCode::OK, &st))
}

/// `POST /api/mqtt/test` (local-only).
pub async fn post_mqtt_test(State(w): State<WidgetsState>, req: Request) -> Response {
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 256 * 1024).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let obj = match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    let res = w.mqtt.test_connection(&obj).await;
    no_store(json_serialize(StatusCode::OK, &res))
}

/// `POST /api/mqtt/action/{id}?widget=...&value=...`.
pub async fn post_mqtt_action(
    State(w): State<WidgetsState>,
    Path(id): Path<String>,
    req: Request,
) -> Response {
    let device = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    let q = req.uri().query();
    let widget = query_param(q, "widget");
    let value = query_param(q, "value");
    match w
        .mqtt
        .run_action(&id, device, widget.as_deref(), value.as_deref())
        .await
    {
        Ok(()) => no_store(json_value(StatusCode::OK, &json!({ "ok": true }))),
        Err((status_u16, code, msg)) => {
            let status = StatusCode::from_u16(status_u16).unwrap_or(StatusCode::BAD_REQUEST);
            no_store(json_value(status, &json!({ "error": msg, "code": code })))
        }
    }
}

// ---------------------------------------------------------------------------
// Batch 3D: OBS Studio, Jellyfin, Steam, Discord
// ---------------------------------------------------------------------------

/// `GET /api/obs`.
pub async fn get_obs(State(w): State<WidgetsState>) -> Response {
    let val = w.obs.snapshot_json();
    no_store(json_value(StatusCode::OK, &val))
}

/// `POST /api/obs/{action}?scene=...`.
pub async fn post_obs_action(
    State(w): State<WidgetsState>,
    Path(action): Path<String>,
    req: Request,
) -> Response {
    let scene = query_param(req.uri().query(), "scene");
    match w.obs.act(&action, scene.as_deref()).await {
        Ok(()) => no_store(json_value(StatusCode::OK, &json!({ "ok": true }))),
        Err(error) => no_store(json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": error }),
        )),
    }
}

/// `POST /api/obs-test` (local-only).
pub async fn post_obs_test(req: Request) -> Response {
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 256 * 1024).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let (url, password) = match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(obj)) => (
            obj.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("url"))
                .and_then(|(_, v)| v.as_str())
                .map(str::to_string),
            obj.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("password"))
                .and_then(|(_, v)| v.as_str())
                .map(str::to_string),
        ),
        _ => (None, None),
    };
    let val =
        pb_widgets::obs::ObsMonitor::test_connection(url.as_deref(), password.as_deref()).await;
    no_store(json_value(StatusCode::OK, &val))
}

/// `GET /api/controls/obs`.
pub async fn get_controls_obs(State(w): State<WidgetsState>) -> Response {
    let val = w.obs.deck_snapshot_json().await;
    no_store(json_value(StatusCode::OK, &val))
}

/// `POST /api/controls/obs/{action}?id=&value=&enabled=`.
pub async fn post_controls_obs_action(
    State(w): State<WidgetsState>,
    Path(action): Path<String>,
    req: Request,
) -> Response {
    let q = req.uri().query();
    let id = query_param(q, "id");
    let value = query_param(q, "value").and_then(|s| s.parse::<i64>().ok());
    let enabled = parse_opt_bool_query(query_param(q, "enabled").as_deref());
    let res = w.obs.deck_act(&action, id.as_deref(), value, enabled).await;
    no_store(json_serialize(StatusCode::OK, &res))
}

/// `GET /api/jellyfin`.
pub async fn get_jellyfin(State(w): State<WidgetsState>) -> Response {
    let snap = w.jellyfin.snapshot().await;
    no_store(json_serialize(StatusCode::OK, &snap))
}

/// `GET /api/jellyfin/poster?id=...`.
pub async fn get_jellyfin_poster(State(w): State<WidgetsState>, req: Request) -> Response {
    let id = query_param(req.uri().query(), "id");
    match w.jellyfin.poster(id.as_deref()).await {
        Some(p) => Response::builder()
            .status(StatusCode::OK)
            .header(
                header::CONTENT_TYPE,
                HeaderValue::from_static(p.content_type),
            )
            .header(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))
            .header(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            )
            .body(Body::from(axum::body::Bytes::from_owner(p.data)))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `POST /api/jellyfin/test` (local-only).
pub async fn post_jellyfin_test(State(w): State<WidgetsState>, req: Request) -> Response {
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 256 * 1024).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let (url, api_key) = match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(obj)) => (
            obj.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("url"))
                .and_then(|(_, v)| v.as_str())
                .map(str::to_string),
            obj.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("apiKey"))
                .and_then(|(_, v)| v.as_str())
                .map(str::to_string),
        ),
        _ => (None, None),
    };
    let res = w
        .jellyfin
        .test_connection(url.as_deref(), api_key.as_deref())
        .await;
    no_store(json_serialize(StatusCode::OK, &res))
}

/// `GET /api/steam`.
pub async fn get_steam(State(w): State<WidgetsState>) -> Response {
    let val = w.steam.snapshot_json();
    no_store(json_value(StatusCode::OK, &val))
}

/// `GET /api/steam/avatar?id=...`.
pub async fn get_steam_avatar(State(w): State<WidgetsState>, req: Request) -> Response {
    let id = query_param(req.uri().query(), "id");
    match w.steam.avatar(id.as_deref()).await {
        Some(av) => {
            let ct = HeaderValue::from_str(&av.content_type)
                .unwrap_or_else(|_| HeaderValue::from_static("image/jpeg"));
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, ct)
                .header(
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("private, max-age=3600"),
                )
                .header(
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                )
                .body(Body::from(axum::body::Bytes::from_owner(av.data)))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `GET /api/steam/library`.
pub async fn get_steam_library(State(w): State<WidgetsState>) -> Response {
    let val = w.steam_library.library_json().await;
    no_store(json_value(StatusCode::OK, &val))
}

/// `GET /api/steam/games` (local-only).
pub async fn get_steam_games(State(w): State<WidgetsState>) -> Response {
    let val = w.steam_library.games_picker_json().await;
    no_store(json_value(StatusCode::OK, &val))
}

/// `GET /api/steam/cover?id=...`.
pub async fn get_steam_cover(State(w): State<WidgetsState>, req: Request) -> Response {
    let id = query_param(req.uri().query(), "id");
    match w.steam_library.cover(id.as_deref()).await {
        Some((data, ct)) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, HeaderValue::from_static(ct))
            .header(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, max-age=86400"),
            )
            .header(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            )
            .body(Body::from(data))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `POST /api/steam/launch?id=...&widget=...`.
pub async fn post_steam_launch(State(w): State<WidgetsState>, req: Request) -> Response {
    let device = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    let q = req.uri().query();
    let id = query_param(q, "id");
    let widget = query_param(q, "widget");
    match w
        .steam_library
        .launch(id.as_deref(), device, widget.as_deref())
        .await
    {
        Ok(()) => no_store(json_value(StatusCode::OK, &json!({ "ok": true }))),
        Err((code, msg)) => no_store(json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": msg, "code": code }),
        )),
    }
}

/// `GET /api/discord`.
pub async fn get_discord(State(w): State<WidgetsState>) -> Response {
    let val = w.discord.snapshot_json();
    no_store(json_value(StatusCode::OK, &val))
}

/// `POST /api/discord/{action}?channel=...`.
pub async fn post_discord_action(
    State(w): State<WidgetsState>,
    Path(action): Path<String>,
    req: Request,
) -> Response {
    let channel = query_param(req.uri().query(), "channel");
    match w.discord.act(&action, channel.as_deref()).await {
        Ok(()) => no_store(json_value(StatusCode::OK, &json!({ "ok": true }))),
        Err(error) => no_store(json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": error }),
        )),
    }
}

/// `GET /api/discord/share?apps=...`.
pub async fn get_discord_share(State(w): State<WidgetsState>, req: Request) -> Response {
    let apps = parse_bool_query(query_param(req.uri().query(), "apps").as_deref());
    let val = w.discord.share_json(apps);
    no_store(json_value(StatusCode::OK, &val))
}

/// `POST /api/discord/share/{action}?pid=...`.
pub async fn post_discord_share_action(
    State(w): State<WidgetsState>,
    Path(action): Path<String>,
    req: Request,
) -> Response {
    let pid = query_param(req.uri().query(), "pid").and_then(|s| s.parse::<i64>().ok());
    match w.discord.share_act(&action, pid).await {
        Ok(()) => no_store(json_value(StatusCode::OK, &json!({ "ok": true }))),
        Err((code, error)) => no_store(json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": error, "code": code }),
        )),
    }
}

/// `GET /api/discord/chat?guild=&picker=&peek=`.
pub async fn get_discord_chat(State(w): State<WidgetsState>, req: Request) -> Response {
    let q = req.uri().query();
    let guild = query_param(q, "guild");
    let picker = parse_bool_query(query_param(q, "picker").as_deref());
    let peek = parse_bool_query(query_param(q, "peek").as_deref());
    let val = w.discord.chat_json(guild.as_deref(), picker, peek);
    no_store(json_value(StatusCode::OK, &val))
}

/// `POST /api/discord/chat/choose?channel=...`.
pub async fn post_discord_chat_choose(State(w): State<WidgetsState>, req: Request) -> Response {
    let channel = query_param(req.uri().query(), "channel");
    match w.discord.chat_choose(channel.as_deref()) {
        Ok(()) => no_store(json_value(StatusCode::OK, &json!({ "ok": true }))),
        Err(error) => no_store(json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": error }),
        )),
    }
}

/// `POST /api/discord/chat/open`.
pub async fn post_discord_chat_open(State(w): State<WidgetsState>) -> Response {
    match w.discord.chat_open().await {
        Ok(()) => no_store(json_value(StatusCode::OK, &json!({ "ok": true }))),
        Err(error) => no_store(json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": error }),
        )),
    }
}

/// `GET /api/discord/sounds`.
pub async fn get_discord_sounds(State(w): State<WidgetsState>) -> Response {
    let val = w.discord.sounds_json().await;
    no_store(json_value(StatusCode::OK, &val))
}

/// `POST /api/discord/sound?id=&guild=`.
pub async fn post_discord_sound(State(w): State<WidgetsState>, req: Request) -> Response {
    let q = req.uri().query();
    let id = query_param(q, "id");
    let guild = query_param(q, "guild");
    match w.discord.play_sound(id.as_deref(), guild.as_deref()).await {
        Ok(()) => no_store(json_value(StatusCode::OK, &json!({ "ok": true }))),
        Err((code, error)) => no_store(json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": error, "code": code }),
        )),
    }
}

/// `GET /api/discord/img?kind=&id=&hash=`.
pub async fn get_discord_img(State(w): State<WidgetsState>, req: Request) -> Response {
    let q = req.uri().query();
    let kind = query_param(q, "kind");
    let id = query_param(q, "id");
    let hash = query_param(q, "hash");
    match w
        .discord
        .image(kind.as_deref(), id.as_deref(), hash.as_deref())
        .await
    {
        Some(img) => Response::builder()
            .status(StatusCode::OK)
            .header(
                header::CONTENT_TYPE,
                HeaderValue::from_static(img.content_type),
            )
            .header(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, max-age=86400"),
            )
            .header(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            )
            .body(Body::from(axum::body::Bytes::from_owner(img.data)))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `POST /api/discord/watch?guilds=...`.
pub async fn post_discord_watch(State(w): State<WidgetsState>, req: Request) -> Response {
    let guilds = query_param(req.uri().query(), "guilds");
    let val = w.discord.watch_guilds(guilds.as_deref());
    no_store(json_value(StatusCode::OK, &val))
}

/// `POST /api/widget/{pageId}/{widgetId}/discord-favorite?kind=&id=&on=&version=`.
pub async fn post_widget_discord_favorite(
    State(w): State<WidgetsState>,
    Path((page_id, widget_id)): Path<(String, String)>,
    req: Request,
) -> Response {
    let q = req.uri().query();
    let kind = query_param(q, "kind");
    let id = query_param(q, "id");
    let on = parse_bool_query(query_param(q, "on").as_deref());
    let version = query_param(q, "version")
        .or_else(|| {
            req.headers()
                .get("x-config-version")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        })
        .and_then(|s| s.parse::<i64>().ok());
    let (live, _) = w.config.get_cached();
    let saved_port = live
        .get("port")
        .and_then(|v| v.as_u64())
        .unwrap_or(pb_config::endpoint::DEFAULT_PORT as u64) as u16;
    let ours = [w.local_port, saved_port];
    let (code, body) = w.discord.edit_favorite(
        (&page_id, &widget_id),
        kind.as_deref(),
        id.as_deref(),
        on,
        version,
        &ours,
    );
    if code == 200
        && let Some(ref cb) = w.on_saved
    {
        cb();
    }
    let status = StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST);
    no_store(json_value(status, &body))
}

// ---------------------------------------------------------------------------
// Batch 3E: 3D Printers (Klipper, Bambu, OctoPrint), Control Deck
// (Spotify, Plex, Radio, Tasks, AppConsole), Camera, Dictation, Update
// ---------------------------------------------------------------------------

fn text_response(status: StatusCode, text: impl Into<String>) -> Response {
    Response::builder()
        .status(status)
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        )
        .header(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))
        .body(Body::from(text.into()))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn is_ios_req(req: &Request) -> bool {
    let plat = req
        .headers()
        .get("x-phonebox-platform")
        .and_then(|v| v.to_str().ok());
    let model = req
        .headers()
        .get("x-phonebox-model")
        .and_then(|v| v.to_str().ok());
    pb_widgets::update::is_ios_app(plat, model)
}

/// `GET /api/klipper`.
pub async fn get_klipper(State(w): State<WidgetsState>) -> Response {
    no_store(json_value(StatusCode::OK, &w.klipper.snapshot_json()))
}

/// `POST /api/klipper/test` (local-only).
pub async fn post_klipper_test(State(w): State<WidgetsState>, req: Request) -> Response {
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 256 * 1024).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let obj = match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    let res = w.klipper.test_printer(&obj).await;
    no_store(json_serialize(StatusCode::OK, &res))
}

/// `GET /api/octoprint`.
pub async fn get_octoprint(State(w): State<WidgetsState>) -> Response {
    no_store(json_value(StatusCode::OK, &w.octoprint.snapshot_json()))
}

/// `POST /api/octoprint/test` (local-only).
pub async fn post_octoprint_test(State(w): State<WidgetsState>, req: Request) -> Response {
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 256 * 1024).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let obj = match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    let res = w.octoprint.test_printer(&obj).await;
    no_store(json_serialize(StatusCode::OK, &res))
}

/// `GET /api/bambu`.
pub async fn get_bambu(State(w): State<WidgetsState>) -> Response {
    no_store(json_value(StatusCode::OK, &w.bambu.snapshot_json()))
}

/// `POST /api/bambu/test` (local-only).
pub async fn post_bambu_test(State(w): State<WidgetsState>, req: Request) -> Response {
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 256 * 1024).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let obj = match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    let res = w.bambu.test_printer(&obj).await;
    no_store(json_serialize(StatusCode::OK, &res))
}

/// `GET /api/bambu/camera?widget=&printer=&fresh=`.
pub async fn get_bambu_camera(State(w): State<WidgetsState>, req: Request) -> Response {
    let device = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    let q = req.uri().query();
    let widget = query_param(q, "widget");
    let printer = query_param(q, "printer");
    let fresh = parse_bool_query(query_param(q, "fresh").as_deref());
    match w
        .bambu_camera
        .frame(device, widget.as_deref(), printer.as_deref(), fresh)
    {
        pb_widgets::bambu::BambuCameraReply::Jpeg(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"))
            .header(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))
            .header(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            )
            .body(Body::from(axum::body::Bytes::from_owner(bytes)))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        pb_widgets::bambu::BambuCameraReply::NoContent => Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))
            .header(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            )
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        pb_widgets::bambu::BambuCameraReply::Error(code, state) => {
            let st = StatusCode::from_u16(code).unwrap_or(StatusCode::SERVICE_UNAVAILABLE);
            let mut r = no_store(json_value(st, &json!({ "state": state })));
            r.headers_mut().insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            r
        }
    }
}

/// `GET /api/controls/state`.
pub async fn get_controls_state(State(w): State<WidgetsState>) -> Response {
    let val = w.deck.state_json().await;
    no_store(json_value(StatusCode::OK, &val))
}

/// `GET /api/controls/levels`.
pub async fn get_controls_levels(State(w): State<WidgetsState>) -> Response {
    no_store(json_value(StatusCode::OK, &w.deck.levels_json()))
}

/// `GET /api/controls/listen` (macOS always returns 403).
pub async fn get_controls_listen() -> Response {
    StatusCode::FORBIDDEN.into_response()
}

/// `POST /api/controls/command/{kind}?id=&op=&value=&muted=&lease=`.
pub async fn post_controls_command(
    State(w): State<WidgetsState>,
    Path(kind): Path<String>,
    req: Request,
) -> Response {
    let q = req.uri().query();
    let id = query_param(q, "id");
    let op = query_param(q, "op");
    let value = query_param(q, "value").and_then(|s| s.parse::<i64>().ok());
    let muted = parse_opt_bool_query(query_param(q, "muted").as_deref());
    let lease = query_param(q, "lease");
    let res = w
        .deck
        .command(
            &kind,
            id.as_deref(),
            op.as_deref(),
            value,
            muted,
            lease.as_deref(),
        )
        .await;
    no_store(json_serialize(StatusCode::OK, &res))
}

/// `POST /api/controls/capture` (local-only).
pub async fn post_controls_capture(State(w): State<WidgetsState>) -> Response {
    match w.deck.capture_profile() {
        Ok(val) => no_store(json_value(StatusCode::OK, &val)),
        Err(msg) => no_store(json_value(
            StatusCode::INTERNAL_SERVER_ERROR,
            &json!({ "error": msg }),
        )),
    }
}

/// `GET /api/controls/task-output/{id}` (local-only).
pub async fn get_controls_task_output(
    State(w): State<WidgetsState>,
    Path(id): Path<String>,
) -> Response {
    text_response(StatusCode::OK, w.deck.task_output(&id))
}

/// `GET /api/controls/radio-logo?id=`.
pub async fn get_controls_radio_logo(State(w): State<WidgetsState>, req: Request) -> Response {
    let id = query_param(req.uri().query(), "id");
    match w.deck.radio_logo(id.as_deref()).await {
        Some(logo) => {
            let cc = if logo.is_fallback {
                "no-store"
            } else {
                "public, max-age=3600"
            };
            Response::builder()
                .status(StatusCode::OK)
                .header(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static(logo.content_type),
                )
                .header(header::CACHE_CONTROL, HeaderValue::from_static(cc))
                .header(
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                )
                .header(
                    "content-security-policy",
                    HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'"),
                )
                .body(Body::from(axum::body::Bytes::from_owner(logo.data)))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `GET /api/controls/radio-directory/countries` (local-only).
pub async fn get_radio_directory_countries() -> Response {
    match pb_widgets::deck::ControlDeck::radio_directory_countries().await {
        Ok(val) => no_store(json_value(StatusCode::OK, &val)),
        Err(error) => no_store(json_value(
            StatusCode::BAD_GATEWAY,
            &json!({ "ok": false, "error": error }),
        )),
    }
}

/// `GET /api/controls/radio-directory/stations?country=&limit=` (local-only).
pub async fn get_radio_directory_stations(req: Request) -> Response {
    let q = req.uri().query();
    let country = query_param(q, "country");
    let limit = query_param(q, "limit")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(40);
    match pb_widgets::deck::ControlDeck::radio_directory_stations(country.as_deref(), limit).await {
        Ok(val) => no_store(json_value(StatusCode::OK, &val)),
        Err(error) => no_store(json_value(
            StatusCode::BAD_GATEWAY,
            &json!({ "ok": false, "error": error }),
        )),
    }
}

/// `POST /api/controls/radio-directory/check` (local-only).
pub async fn post_radio_directory_check(req: Request) -> Response {
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 512 * 1024).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let mut stations = Vec::new();
    if let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(&bytes)
        && let Some(arr) = obj.get("stations").and_then(Value::as_array)
    {
        for item in arr.iter().take(100) {
            if let Some(o) = item.as_object() {
                let id = o
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let url = o
                    .get("streamUrl")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                stations.push((id, url));
            }
        }
    }
    let val = pb_widgets::deck::ControlDeck::radio_directory_check(stations).await;
    no_store(json_value(StatusCode::OK, &val))
}

/// `GET /api/controls/spotify/state`.
pub async fn get_spotify_state(State(w): State<WidgetsState>) -> Response {
    no_store(json_value(StatusCode::OK, &w.spotify.state_json().await))
}

/// `GET /api/controls/spotify/library?view=&id=&page=`.
pub async fn get_spotify_library(State(w): State<WidgetsState>, req: Request) -> Response {
    let q = req.uri().query();
    let view = query_param(q, "view");
    let id = query_param(q, "id");
    let page = query_param(q, "page")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    let val = w
        .spotify
        .library_json(view.as_deref(), id.as_deref(), page)
        .await;
    no_store(json_value(StatusCode::OK, &val))
}

/// `POST /api/controls/spotify/action/{action}?id=&playlist=`.
pub async fn post_spotify_action(
    State(w): State<WidgetsState>,
    Path(action): Path<String>,
    req: Request,
) -> Response {
    let q = req.uri().query();
    let id = query_param(q, "id");
    let playlist = query_param(q, "playlist");
    let res = w
        .deck
        .spotify_act(&action, id.as_deref(), playlist.as_deref())
        .await;
    no_store(json_serialize(StatusCode::OK, &res))
}

/// `GET /api/controls/spotify/connect` (local-only).
pub async fn get_spotify_connect(State(w): State<WidgetsState>) -> Response {
    match w.spotify.connect_json() {
        Ok(val) => no_store(json_value(StatusCode::OK, &val)),
        Err(error) => no_store(json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": error }),
        )),
    }
}

/// `POST /api/controls/spotify/disconnect` (local-only).
pub async fn post_spotify_disconnect(State(w): State<WidgetsState>) -> Response {
    w.spotify.disconnect();
    StatusCode::OK.into_response()
}

/// `GET /api/controls/spotify/callback?state=&code=` (local-only + cross-site OAuth exemption).
pub async fn get_spotify_callback(State(w): State<WidgetsState>, req: Request) -> Response {
    let q = req.uri().query();
    let state = query_param(q, "state");
    let code = query_param(q, "code");
    let (code_u16, msg) = w
        .spotify
        .complete_callback(state.as_deref(), code.as_deref())
        .await;
    let st = StatusCode::from_u16(code_u16).unwrap_or(StatusCode::BAD_REQUEST);
    text_response(st, msg)
}

/// `GET /api/controls/plex/state`.
pub async fn get_plex_state(State(w): State<WidgetsState>) -> Response {
    no_store(json_value(StatusCode::OK, &w.plex.state_json(true).await))
}

/// `POST /api/controls/plex/action/{action}?id=`.
pub async fn post_plex_action(
    State(w): State<WidgetsState>,
    Path(action): Path<String>,
    req: Request,
) -> Response {
    let id = query_param(req.uri().query(), "id");
    let res = w.deck.plex_act(&action, id.as_deref()).await;
    no_store(json_serialize(StatusCode::OK, &res))
}

/// `GET /api/controls/plex/check` (local-only).
pub async fn get_plex_check(State(w): State<WidgetsState>) -> Response {
    no_store(json_value(StatusCode::OK, &w.plex.state_json(false).await))
}

/// `GET /api/controls/plex/playlists` (local-only).
pub async fn get_plex_playlists(State(w): State<WidgetsState>) -> Response {
    no_store(json_value(StatusCode::OK, &w.plex.playlists_json().await))
}

/// `GET /api/console?widget=`.
pub async fn get_console(State(w): State<WidgetsState>, req: Request) -> Response {
    let device = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    let widget = query_param(req.uri().query(), "widget");
    let (live, _) = w.config.get_cached();
    let (code, body) = pb_widgets::deck::console_state(&live, device, widget.as_deref());
    let st = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);
    no_store(json_value(st, &body))
}

/// `POST /api/console/{profile}/{slot}?widget=&times=`.
pub async fn post_console_act(
    State(w): State<WidgetsState>,
    Path((_profile, _slot)): Path<(String, String)>,
    req: Request,
) -> Response {
    let device = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    let widget = query_param(req.uri().query(), "widget");
    let (live, _) = w.config.get_cached();
    let (code, body) = pb_widgets::deck::console_act(&live, device, widget.as_deref());
    let st = StatusCode::from_u16(code).unwrap_or(StatusCode::CONFLICT);
    no_store(json_value(st, &body))
}

/// `GET /api/camera?widget=&fresh=&screen=`.
pub async fn get_camera(
    State(w): State<WidgetsState>,
    Extension(listener): Extension<ListenerCtx>,
    req: Request,
) -> Response {
    let device = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    let auth = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    let route = match listener.kind {
        ListenerKind::LocalHttp => pb_widgets::camera::CameraRoute::Local,
        ListenerKind::UsbTls => {
            let serials = w.usb.serials_of(auth);
            if !serials.is_empty() && !serials.iter().any(|s| pb_tls::usb::is_network_serial(s)) {
                pb_widgets::camera::CameraRoute::Usb
            } else {
                pb_widgets::camera::CameraRoute::Wifi
            }
        }
        ListenerKind::LanTls => pb_widgets::camera::CameraRoute::Wifi,
    };
    let q = req.uri().query();
    let widget = query_param(q, "widget");
    let fresh = parse_bool_query(query_param(q, "fresh").as_deref());
    let screen = query_param(q, "screen").as_deref() == Some("1");
    match w
        .camera
        .frame(device, widget.as_deref(), fresh, screen, route)
    {
        pb_widgets::camera::CameraReply::Jpeg(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"))
            .header(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))
            .header(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            )
            .body(Body::from(axum::body::Bytes::from_owner(bytes)))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        pb_widgets::camera::CameraReply::NoContent => Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))
            .header(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            )
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        pb_widgets::camera::CameraReply::Error(code, state) => {
            let st = StatusCode::from_u16(code).unwrap_or(StatusCode::SERVICE_UNAVAILABLE);
            let mut r = no_store(json_value(st, &json!({ "state": state })));
            r.headers_mut().insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            r
        }
    }
}

/// `POST /api/camera/tab?id=...` (local-only + listed Chrome extensions).
pub async fn post_camera_tab(
    State(w): State<WidgetsState>,
    Extension(listener): Extension<ListenerCtx>,
    req: Request,
) -> Response {
    if listener.kind != ListenerKind::LocalHttp {
        return StatusCode::NOT_FOUND.into_response();
    }
    if let Some(cl) = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<usize>().ok())
        && cl > pb_widgets::camera::MAX_TAB_FRAME
    {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    }
    let id = query_param(req.uri().query(), "id");
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), pb_widgets::camera::MAX_TAB_FRAME).await
    else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    let jpeg = if bytes.is_empty() {
        None
    } else {
        Some(bytes.to_vec())
    };
    let (code, body) = w.camera.push_tab(id.as_deref(), jpeg);
    let st = StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST);
    no_store(json_value(st, &body))
}

/// `GET /api/camera/tabs` (local-only + listed Chrome extensions).
pub async fn get_camera_tabs(
    State(w): State<WidgetsState>,
    Extension(listener): Extension<ListenerCtx>,
) -> Response {
    if listener.kind != ListenerKind::LocalHttp {
        return StatusCode::NOT_FOUND.into_response();
    }
    no_store(json_value(StatusCode::OK, &w.camera.tabs_json()))
}

/// `POST /api/dictate?widget=&text=&key=&mods=`.
pub async fn post_dictate(State(w): State<WidgetsState>, req: Request) -> Response {
    let device = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    let q = req.uri().query();
    let widget = query_param(q, "widget");
    let text = query_param(q, "text");
    let key = query_param(q, "key");
    let mods = query_param(q, "mods");
    let (code, body) = w
        .dictation
        .handle(
            device,
            widget.as_deref(),
            text.as_deref(),
            key.as_deref(),
            mods.as_deref(),
        )
        .await;
    let st = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    no_store(json_value(st, &body))
}

/// `GET /api/update` (local-only).
pub async fn get_update(State(w): State<WidgetsState>, req: Request) -> Response {
    let include_android = !is_ios_req(&req);
    no_store(json_value(
        StatusCode::OK,
        &w.update.update_endpoint_json(include_android),
    ))
}

/// `POST /api/update/check` (local-only).
pub async fn post_update_check(State(w): State<WidgetsState>) -> Response {
    let st = w.update.check_now().await;
    no_store(json_serialize(StatusCode::OK, &st))
}

/// `GET /api/update/changelog` (local-only).
pub async fn get_update_changelog(State(w): State<WidgetsState>, req: Request) -> Response {
    let include_android = !is_ios_req(&req);
    match w.update.changelog(include_android).await {
        Ok(cl) => no_store(json_serialize(StatusCode::OK, &cl)),
        Err(_) => no_store(json_value(
            StatusCode::BAD_GATEWAY,
            &json!({ "error": "Could not read the release notes from GitHub." }),
        )),
    }
}

/// `POST /api/update/apply` (local-only).
pub async fn post_update_apply(State(w): State<WidgetsState>) -> Response {
    w.update.trigger_apply();
    StatusCode::ACCEPTED.into_response()
}

/// `POST /api/phone/install` (local-only).
pub async fn post_phone_install(State(w): State<WidgetsState>) -> Response {
    match w.update.install_phone_app().await {
        Ok(()) => no_store(json_value(StatusCode::OK, &json!({ "ok": true }))),
        Err(error) => no_store(json_value(
            StatusCode::BAD_REQUEST,
            &json!({ "error": error }),
        )),
    }
}

/// `GET /api/app/apk` (Phone LAN/USB/Local, Android only).
pub async fn get_app_apk(State(w): State<WidgetsState>, req: Request) -> Response {
    if is_ios_req(&req) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let app_ver = req
        .headers()
        .get("x-phonebox-app")
        .and_then(|v| v.to_str().ok());
    match w.update.phone_apk_for(app_ver) {
        pb_widgets::update::PhoneApkResult::Ready { path, filename } => {
            let Ok(bytes) = tokio::fs::read(&path).await else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let cd = format!("attachment; filename=\"{filename}\"");
            let cd_val = HeaderValue::from_str(&cd).unwrap_or_else(|_| {
                HeaderValue::from_static("attachment; filename=\"PhoneBox.apk\"")
            });
            Response::builder()
                .status(StatusCode::OK)
                .header(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/vnd.android.package-archive"),
                )
                .header(header::CONTENT_DISPOSITION, cd_val)
                .header(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))
                .header(
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                )
                .body(Body::from(bytes))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        pb_widgets::update::PhoneApkResult::Preparing => no_store(json_value(
            StatusCode::SERVICE_UNAVAILABLE,
            &json!({
                "error": "The computer is preparing the update; try again in a minute.",
                "preparing": true,
            }),
        )),
        pb_widgets::update::PhoneApkResult::Failed => no_store(json_value(
            StatusCode::SERVICE_UNAVAILABLE,
            &json!({
                "error": "The computer could not prepare the update; it will try again later.",
                "preparing": false,
            }),
        )),
        pb_widgets::update::PhoneApkResult::None => StatusCode::NOT_FOUND.into_response(),
    }
}

// ------------------------------------------------------------------ Pet Sprites (`PetSprites.cs`)

/// `GET /api/pets` (`PetSprites.cs:148`).
pub async fn get_pets(State(w): State<WidgetsState>) -> Response {
    let pets = w.pets.clone();
    let list = tokio::task::spawn_blocking(move || pets.list())
        .await
        .unwrap_or_default();
    no_store(json_value(StatusCode::OK, &json!({ "pets": list })))
}

/// `GET /api/pets/{name}` (`PetSprites.cs:149-154`).
pub async fn get_pet_manifest(State(w): State<WidgetsState>, Path(name): Path<String>) -> Response {
    let pets = w.pets.clone();
    let manifest = tokio::task::spawn_blocking(move || pets.manifest(&name))
        .await
        .ok()
        .flatten();
    match manifest {
        Some(v) => no_store(json_value(StatusCode::OK, &v)),
        None => no_store(StatusCode::NOT_FOUND.into_response()),
    }
}

/// `GET /api/pets/{name}/{file}` (`PetSprites.cs:155-167`).
pub async fn get_pet_frame(
    State(w): State<WidgetsState>,
    Path((name, file)): Path<(String, String)>,
    req: Request,
) -> Response {
    let v = query_param(req.uri().query(), "v").unwrap_or_default();
    let pets = w.pets.clone();
    let bytes = tokio::task::spawn_blocking(move || pets.frame_bytes(&name, &file))
        .await
        .ok()
        .flatten();
    let Some(data) = bytes else {
        return no_store(StatusCode::NOT_FOUND.into_response());
    };
    let cache = if v.is_empty() {
        HeaderValue::from_static("no-cache")
    } else {
        HeaderValue::from_static("private, max-age=31536000, immutable")
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, HeaderValue::from_static("image/png"))
        .header(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        )
        .header(header::CACHE_CONTROL, cache)
        .body(Body::from(data))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}
