//! Wave 5 native macOS routes: CoreAudio volume, Now Playing media & art, spectrum,
//! Quartz trackpad (WebSocket + HTTP POST), shortcuts/macros, automation rules, and 100% native `/api/state` & `/api/stream`.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRequestParts, Path, Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};
mod stream;
pub(crate) use stream::StateFrames;
use stream::{Kind, Outbox};
use tokio_stream::wrappers::ReceiverStream;

use crate::units::pb_gate::PhoneSession;
use tokio_stream::StreamExt;

#[derive(Clone)]
pub struct MacState {
    pub config: Arc<pb_config::ConfigStore>,
    pub push: Arc<pb_push::PushStore>,
    pub sys: Arc<pb_sys::monitor::SystemMonitor>,
    pub sessions: Arc<pb_ai::sessions::SessionMonitor>,
    pub approvals: Arc<pb_ai::approvals::ApprovalStore>,
    pub audio: Arc<pb_mac::audio::AudioControl>,
    pub media: Arc<pb_mac::media::MediaMonitor>,
    pub privacy: Arc<pb_mac::privacy::PrivacyMonitor>,
    pub spectrum: Arc<pb_mac::spectrum::SpectrumAnalyzer>,
    pub ping: Arc<pb_mac::ping::PingMonitor>,
    pub shortcuts: Arc<pb_mac::shortcuts::ShortcutRunner>,
    pub rules: Arc<pb_mac::rules::RuleEngine>,
    pub clipboard: Option<Arc<pb_mac::clipboard::ClipboardBridge>>,
    pub bridge_stream: Arc<pb_mac::clipboard::BridgeStream>,
    pub notifications: Arc<pb_mac::notify::NotificationBridge>,
    pub batteries: Arc<pb_mac::batteries::BatteryMonitor>,
    pub lyrics: Arc<pb_mac::lyrics::LyricsService>,
    pub phone_mic: Arc<pb_mac::phone_mic::PhoneMicState>,
    pub obs: Option<Arc<pb_widgets::obs::ObsMonitor>>,
    pub deck: Option<Arc<pb_widgets::deck::ControlDeck>>,
    pub update: Option<Arc<pb_widgets::update::UpdateService>>,
    pub state_poke: Arc<StateFrames>,
    pub shutdown: watch::Receiver<bool>,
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

fn parse_query(query: Option<&str>) -> Vec<(String, String)> {
    match query {
        Some(q) => form_urlencoded::parse(q.as_bytes())
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect(),
        None => Vec::new(),
    }
}

fn q_str<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

fn q_i32(pairs: &[(String, String)], key: &str) -> Option<i32> {
    q_str(pairs, key).and_then(|s| s.parse::<i32>().ok())
}

fn q_i64(pairs: &[(String, String)], key: &str) -> Option<i64> {
    q_str(pairs, key).and_then(|s| s.parse::<i64>().ok())
}

fn q_bool(pairs: &[(String, String)], key: &str) -> Option<bool> {
    match q_str(pairs, key)?.to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

fn media_volume_allowed(cfg: &serde_json::Map<String, Value>) -> bool {
    pb_mac::util::enabled_widgets(cfg).into_iter().any(|w| {
        pb_mac::util::widget_type(w) == "media"
            && pb_mac::util::widget_bool(w, "volume") == Some(true)
    })
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct FallbackPc {
    ram_used_gb: f64,
    ram_total_gb: f64,
    uptime_sec: i64,
}

#[derive(serde::Serialize)]
#[serde(untagged)]
enum StatePc<'a> {
    Full(&'a pb_sys::monitor::PcSnapshot),
    Fallback(FallbackPc),
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct StatePayload<'a> {
    update: Value,
    ts: i64,
    host: &'a str,
    os: &'static str,
    cfg_version: String,
    push_version: i64,
    ev_seq: i64,
    events: Vec<&'a pb_push::PanelEvent>,
    pc: StatePc<'a>,
    media: Option<pb_mac::media::MediaSnapshot>,
    audio: Option<pb_mac::audio::AudioSnapshot>,
    media_audio: Value,
    ping: Option<pb_mac::ping::PingSnapshot>,
    rules: Vec<String>,
    rules_paused: Option<i64>,
    privacy: Option<pb_mac::privacy::PrivacySnapshot>,
    obs: Value,
    toggles: Option<std::collections::HashMap<String, bool>>,
    cycles: Option<std::collections::HashMap<String, String>>,
    phone_mic: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    ev_gap: Option<bool>,
}

/// Builds and encodes the native `/api/state` payload directly to `.NET`-compatible JSON in one pass
/// (zero intermediate `serde_json::Value` DOM construction). Returns `(json, cpu_is_null)`.
fn build_state_json(
    ms: &MacState,
    ev_since: Option<i64>,
    device: Option<&str>,
    include_android: bool,
    override_seq: Option<i64>,
    force_gap: bool,
) -> (String, bool) {
    let (cfg, cfg_ver) = ms.config.get_cached();
    let replay = ev_since.map(|since| ms.push.replay(since, device));
    let seq =
        override_seq.unwrap_or_else(|| replay.as_ref().map_or_else(|| ms.push.seq(), |r| r.cursor));
    let events: Vec<&pb_push::PanelEvent> = replay
        .iter()
        .flat_map(|r| r.events.iter().map(Arc::as_ref))
        .collect();
    let pc_arc = ms.sys.read_arc();
    let (pc, waiting_cpu) = match pc_arc.as_deref() {
        Some(snap) => {
            let w = snap.cpu.is_none();
            (StatePc::Full(snap), w)
        }
        None => {
            // Absolute counters are meaningful immediately. Never invent a CPU delta.
            let (used, total) = pb_sys::cpu_mem::memory_bytes();
            (
                StatePc::Fallback(FallbackPc {
                    ram_used_gb: pb_sys::cpu_mem::bytes_to_gb_round1(used),
                    ram_total_gb: pb_sys::cpu_mem::bytes_to_gb_round1(total),
                    uptime_sec: pb_sys::cpu_mem::uptime_seconds(),
                }),
                true,
            )
        }
    };
    let audio_snap = ms.audio.snapshot();
    let raw_media = ms.media.peek();
    let media_snap = match ms.deck.as_ref() {
        Some(d) => d.effective_media(raw_media),
        None => raw_media,
    };
    let ping_snap = ms.ping.snapshot();
    let privacy_snap = ms.privacy.snapshot();
    let toggles = ms.shortcuts.states_with_audio(&cfg, &ms.push, audio_snap);
    let cycles = ms.shortcuts.cycle_states(&cfg);
    let update_val = ms
        .update
        .as_ref()
        .map(|u| u.state_summary(include_android))
        .unwrap_or(Value::Null);
    let ev_gap = if force_gap || replay.as_ref().is_some_and(|r| r.gap) {
        Some(true)
    } else {
        None
    };

    let payload = StatePayload {
        update: update_val,
        ts: pb_push::now_epoch_ms(),
        host: &ms.machine_name,
        os: pb_config::paths::os_name(),
        cfg_version: cfg_ver.to_string(),
        push_version: ms.push.version(),
        ev_seq: seq,
        events,
        pc,
        media: media_snap,
        audio: audio_snap,
        media_audio: Value::Null,
        ping: ping_snap,
        rules: ms.rules.active(),
        rules_paused: ms.rules.paused_until(),
        privacy: privacy_snap,
        obs: ms
            .obs
            .as_ref()
            .and_then(|o| o.state_summary())
            .unwrap_or(Value::Null),
        toggles,
        cycles,
        phone_mic: Value::Null,
        ev_gap,
    };
    (pb_push::to_api_json(&payload), waiting_cpu)
}

/// `GET /api/state` — 100% native Rust state endpoint.
pub async fn get_state(State(ms): State<MacState>, req: Request) -> Response {
    if req.headers().contains_key("x-phonebox-app") {
        ms.approvals.mark_phone_seen();
    }
    let pairs = parse_query(req.uri().query());
    let ev = q_i64(&pairs, "ev");
    let device = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let include_android = !pb_widgets::update::is_ios_app(
        req.headers()
            .get("x-phonebox-platform")
            .and_then(|v| v.to_str().ok()),
        req.headers()
            .get("x-phonebox-model")
            .and_then(|v| v.to_str().ok()),
    );
    let (body, _) = build_state_json(&ms, ev, device.as_deref(), include_android, None, false);
    Response::builder()
        .status(StatusCode::OK)
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        )
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

type Frame = Result<Event, Infallible>;

// Cancel producers even while they are blocked on a full channel, and recheck queued frames
// before yielding them. A local request does not carry a PhoneSession.
fn guarded_stream<F, Fut>(
    req: &Request,
    mut shutdown: watch::Receiver<bool>,
    produce: F,
) -> Response
where
    F: FnOnce(Outbox) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send,
{
    let session = req.extensions().get::<PhoneSession>().cloned();
    let guard = session.clone();
    let (tx, rx) = stream::channel();
    let closed = tx.sender();
    tokio::spawn(async move {
        if *shutdown.borrow() {
            return;
        }
        tokio::select! {
            biased;
            _ = shutdown.changed() => {},
            _ = PhoneSession::revoked(guard.as_ref()) => {},
            _ = closed.closed() => {},
            _ = produce(tx) => {},
        }
    });
    let frames = ReceiverStream::new(rx)
        .take_while(move |_| session.as_ref().is_none_or(PhoneSession::allowed))
        .map(stream::Slot::take);
    let mut resp = Sse::new(frames).into_response();
    resp.headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    resp
}

/// `GET /api/stream` — Native Rust SSE stream matching `Program.cs:1320-1425`:
/// emits `state` (1Hz + debounced state_poke), `work` (every 2s on diff), `spectrum` (when active),
/// instant `event` frames, tracks phone presence in `ApprovalStore`, and exits on revocation/shutdown.
pub async fn get_stream(State(ms): State<MacState>, req: Request) -> Response {
    let device = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let is_phone = req.headers().contains_key("x-phonebox-app");
    let include_android = !pb_widgets::update::is_ios_app(
        req.headers()
            .get("x-phonebox-platform")
            .and_then(|v| v.to_str().ok()),
        req.headers()
            .get("x-phonebox-model")
            .and_then(|v| v.to_str().ok()),
    );
    let phone = req.extensions().get::<PhoneSession>().cloned();
    let after = q_i64(&parse_query(req.uri().query()), "ev").filter(|&n| n >= 0);
    let (mut replay, mut events_rx) = ms.push.subscribe_panel(after, device.as_deref());
    let mut cursor = replay.cursor;
    guarded_stream(&req, ms.shutdown.clone(), move |mut tx| async move {
        let mut tick = tokio::time::interval(Duration::from_millis(1000));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut first = ms.sys.first_sample();
        let mut sys_tick = ms.sys.subscribe_ticks();
        let mut waiting = false;
        let next_frame = |cursor, sample| {
            let key = stream::Key {
                cursor,
                sample,
                config: ms.config.get_cached().1,
                push: ms.push.version(),
            };
            ms.state_poke.get_json(include_android, key, || {
                // Never advertise commands the connection has not consumed yet.
                build_state_json(&ms, None, None, include_android, Some(cursor), false)
            })
        };
        let mut work_task: Option<tokio::task::JoinHandle<Option<Arc<String>>>> = None;
        let mut tick_count: u64 = 0;
        let mut last_work: Option<Arc<String>> = None;
        let mut last_state_at: Option<tokio::time::Instant> = None;

        loop {
            tokio::select! {
                _ = async {
                    if tick_count == 0 {
                        tick.tick().await;
                    } else {
                        tokio::select! {
                            _ = sys_tick.changed() => {
                                // Align all concurrent panels onto SystemMonitor's shared 1 Hz sample beat.
                                tick.reset_after(Duration::from_millis(1200));
                            }
                            _ = first.changed(), if waiting => {
                                tick.reset_after(Duration::from_millis(1200));
                            }
                            _ = tick.tick() => {}
                        }
                    }
                } => {
                    if let Some(session) = &phone {
                        session.heartbeat();
                    }
                    if is_phone {
                        ms.approvals.mark_phone_seen();
                    }
                    // The first frame of a resume is private and must not be coalesced.
                    // Keep the old cursor until the ordered backlog is in the queue.
                    if tick_count == 0 && let Some(previous) = after {
                        let (body, needs_cpu) = build_state_json(
                            &ms,
                            None,
                            None,
                            include_android,
                            Some(previous.min(cursor)),
                            replay.gap,
                        );
                        waiting = needs_cpu;
                        tx.state(false);
                        let ev = Event::default().event("state").data(body);
                        if tx.send(Ok(ev)).await.is_err() { return; }
                        for event in replay.events.drain(..) {
                            if tx.command(Arc::new(pb_push::to_api_json(event.as_ref()))).await.is_err() { return; }
                        }
                    } else {
                        let (json, needs_cpu, shared) = next_frame(cursor, *first.borrow());
                        tx.state(shared);
                        waiting = needs_cpu;
                        if tx.latest_json(Kind::State, "state", json).await.is_err() { break; }
                    }
                    if tick_count == 0 {
                        // Leave room for the shared 1 Hz sample beat, with a 1.2s heartbeat fallback.
                        tick.reset_after(Duration::from_millis(1200));
                    }
                    last_state_at = Some(tokio::time::Instant::now());

                    if tick_count.is_multiple_of(2) && work_task.is_none() {
                        let (_, cfg_ver) = ms.config.get_cached();
                        let sessions = Arc::clone(&ms.sessions);
                        let cache = Arc::clone(&ms.state_poke);
                        work_task = Some(tokio::spawn(async move {
                            cache.work_frame(cfg_ver, &sessions).await
                        }));
                    }
                    tick_count = tick_count.wrapping_add(1);
                }
                // Filesystem scans must never delay the sample, revocation or event stream.
                result = async { work_task.as_mut().expect("guarded work task").await }, if work_task.is_some() => {
                    work_task = None;
                    if let Ok(Some(work_json)) = result {
                        let changed = last_work
                            .as_ref()
                            .is_none_or(|prev| !Arc::ptr_eq(prev, &work_json) && **prev != *work_json);
                        if changed {
                            last_work = Some(Arc::clone(&work_json));
                            if tx.latest_json(Kind::Work, "work", work_json).await.is_err() {
                                break;
                            }
                        }
                    }
                }
                _ = async {
                    if tick_count > 0 && ms.spectrum.active() {
                        tokio::time::sleep(Duration::from_millis(1000 / pb_mac::spectrum::FPS as u64)).await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                } => {
                    if let Some(bands) = ms.spectrum.frame() {
                        #[derive(serde::Serialize)]
                        struct SpecFrame<'a> {
                            b: &'a [i32],
                        }
                        let data = Arc::new(pb_push::to_api_json(&SpecFrame { b: &bands }));
                        if tx.latest_json(Kind::Spectrum, "spectrum", data).await.is_err() {
                            break;
                        }
                    }
                }
                _ = ms.state_poke.notified(), if tick_count > 0 => {
                    if last_state_at
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(100))
                    {
                        continue;
                    }
                    if is_phone {
                        ms.approvals.mark_phone_seen();
                    }
                    let (json, needs_cpu, shared) = next_frame(cursor, *first.borrow());
                    tx.state(shared);
                    waiting = needs_cpu;
                    if tx.latest_json(Kind::State, "state", json).await.is_err() {
                        break;
                    }
                    last_state_at = Some(tokio::time::Instant::now());
                }
                res = events_rx.recv(), if tick_count > 0 => {
                    match res {
                        Ok(panel_ev) => {
                            cursor = panel_ev.event.seq;
                            if !panel_ev.event.reaches(device.as_deref()) {
                                continue;
                            }
                            if tx.command(panel_ev.encoded()).await.is_err() {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(n)) => { tx.lagged(n); break; }, // reconnect and replay from the last client cursor
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    })
}

/// `GET /api/batteries` (`Program.cs:1246`).
pub async fn get_batteries(State(ms): State<MacState>) -> Response {
    let devices = ms.batteries.snapshot();
    json_resp(StatusCode::OK, &json!({ "devices": devices }))
}

/// `GET /api/lyrics?widget=...` (`Program.cs:1238`).
pub async fn get_lyrics(State(ms): State<MacState>, req: Request) -> Response {
    let pairs = parse_query(req.uri().query());
    let widget = q_str(&pairs, "widget").map(str::to_string);
    let device = req
        .headers()
        .get("x-phonebox-device")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let raw_media = ms.media.snapshot_async().await;
    let shown = match ms.deck.as_ref() {
        Some(d) => d.effective_media(raw_media),
        None => raw_media,
    }
    .filter(|m| m.app != "Internet Radio");
    let res = ms
        .lyrics
        .lookup_for(shown.as_ref(), device.as_deref(), widget.as_deref())
        .await;
    json_resp(
        StatusCode::OK,
        &serde_json::to_value(&res).unwrap_or(Value::Null),
    )
}

/// `GET /api/media` (`Program.cs:1710`).
pub async fn get_media(State(ms): State<MacState>) -> Response {
    let raw = ms.media.snapshot_async().await;
    let snap = match ms.deck.as_ref() {
        Some(d) => d.effective_media(raw),
        None => raw,
    };
    json_resp(StatusCode::OK, &json!({ "media": snap }))
}

/// `GET /api/art` (`Program.cs:1705`). Zero-copy `Bytes::from_owner` + `ETag` / `304 Not Modified`.
pub async fn get_art(State(ms): State<MacState>, req: Request) -> Response {
    match ms.media.art_with_id() {
        Some((art_id, art)) => {
            let etag = format!("\"art-{art_id}\"");
            if let Some(inm) = req
                .headers()
                .get(header::IF_NONE_MATCH)
                .and_then(|v| v.to_str().ok())
                && inm
                    .split(',')
                    .any(|tag| tag.trim() == etag || tag.trim() == "*")
            {
                return Response::builder()
                    .status(StatusCode::NOT_MODIFIED)
                    .header(header::ETAG, etag)
                    .header(
                        header::CACHE_CONTROL,
                        HeaderValue::from_static("private, no-cache"),
                    )
                    .body(Body::empty())
                    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
            }
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, HeaderValue::from_static(art.mime))
                .header(header::ETAG, etag)
                .header(
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("private, no-cache"),
                )
                .body(Body::from(axum::body::Bytes::from_owner(Arc::clone(
                    &art.bytes,
                ))))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `POST /api/media/{action}` (`Program.cs:1711`).
pub async fn post_media_action(
    State(ms): State<MacState>,
    Path(action): Path<String>,
    req: Request,
) -> Response {
    let pairs = parse_query(req.uri().query());
    let seek_ms = q_i64(&pairs, "ms");
    let (ok, snap) = match ms.deck.as_ref() {
        Some(d) => d.handle_media_action(&action, seek_ms).await,
        None => ms.media.control_async(&action, seek_ms).await,
    };
    ms.state_poke.notify_waiters();
    if ok {
        json_resp(StatusCode::OK, &json!({ "ok": true, "media": snap }))
    } else {
        StatusCode::BAD_REQUEST.into_response()
    }
}

/// `POST /api/media/select` (`Program.cs:1728` — Windows-only player cycling).
pub async fn post_media_select(State(ms): State<MacState>) -> Response {
    let (cfg, _) = ms.config.get_cached();
    if !media_volume_allowed(&cfg) {
        return StatusCode::NOT_FOUND.into_response();
    }
    StatusCode::BAD_REQUEST.into_response()
}

/// `POST /api/media/volume` (`Program.cs:1739` — macOS falls back to master CoreAudio volume).
pub async fn post_media_volume(State(ms): State<MacState>, req: Request) -> Response {
    let (cfg, _) = ms.config.get_cached();
    if !media_volume_allowed(&cfg) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let pairs = parse_query(req.uri().query());
    let op = q_str(&pairs, "op");
    let level = q_i32(&pairs, "level");
    let ok = match op {
        Some("mute") => ms.audio.toggle_mute(),
        Some("up") => ms.audio.step(5),
        Some("down") => ms.audio.step(-5),
        _ => match level {
            Some(l) => ms.audio.set_volume(l),
            None => false,
        },
    };
    if ok {
        ms.state_poke.notify_waiters();
        if let Some(a) = ms.audio.current() {
            return json_resp(
                StatusCode::OK,
                &json!({
                    "volume": a.volume,
                    "muted": a.muted,
                    "canControl": a.can_control,
                    "perApp": false,
                }),
            );
        }
    }
    StatusCode::BAD_REQUEST.into_response()
}

/// `POST /api/volume` (`Program.cs:1765`).
pub async fn post_volume(State(ms): State<MacState>, req: Request) -> Response {
    let pairs = parse_query(req.uri().query());
    let op = q_str(&pairs, "op");
    let level = q_i32(&pairs, "level");
    let ok = match op {
        Some("mute") => ms.audio.toggle_mute(),
        Some("up") => ms.audio.step(5),
        Some("down") => ms.audio.step(-5),
        _ => match level {
            Some(l) => ms.audio.set_volume(l),
            None => false,
        },
    };
    if ok {
        ms.state_poke.notify_waiters();
        let cur = serde_json::to_value(ms.audio.current()).unwrap_or(Value::Null);
        json_resp(StatusCode::OK, &cur)
    } else {
        StatusCode::BAD_REQUEST.into_response()
    }
}

/// `GET /api/spectrum` (`Program.cs:1593`).
pub async fn get_spectrum(State(ms): State<MacState>) -> Response {
    let val = serde_json::to_value(ms.spectrum.want()).unwrap_or(Value::Null);
    json_resp(StatusCode::OK, &val)
}

/// `POST /api/run/{id}` (`Program.cs:1858`, `RunShortcutForPhone`).
pub async fn post_run_shortcut(
    State(ms): State<MacState>,
    Path(id): Path<String>,
    req: Request,
) -> Response {
    let pairs = parse_query(req.uri().query());
    let hold = q_bool(&pairs, "hold") == Some(true);
    let raw_value = q_str(&pairs, "value").map(str::to_string);
    let (cfg, _) = ms.config.get_cached();

    let mut checked_value: Option<String> = None;
    if let Some(ref rv) = raw_value
        && let Some(sc) = pb_mac::shortcuts::load_shortcuts(&cfg)
            .into_iter()
            .find(|s| s.id == id)
    {
        if hold {
            return json_resp(
                StatusCode::BAD_REQUEST,
                &json!({ "error": "A long press takes no value." }),
            );
        }
        match pb_mac::shortcuts::check_value(&sc, rv) {
            Ok(v) => checked_value = Some(v),
            Err(refusal) => {
                return json_resp(StatusCode::BAD_REQUEST, &json!({ "error": refusal }));
            }
        }
        if !ms.shortcuts.try_take_value_slot(&id) {
            return json_resp(
                StatusCode::TOO_MANY_REQUESTS,
                &json!({
                    "error": format!(
                        "At most {} values a second for one shortcut.",
                        pb_mac::shortcuts::RATE_PER_SECOND
                    )
                }),
            );
        }
    }

    let runners = ms.shortcuts.clone();
    let push = ms.push.clone();
    let audio = ms.audio.clone();
    let res = tokio::task::spawn_blocking(move || {
        runners.run(&cfg, &id, &push, &audio, hold, checked_value.as_deref())
    })
    .await;

    match res {
        Ok(Ok(())) => {
            ms.state_poke.notify_waiters();
            StatusCode::OK.into_response()
        }
        Ok(Err(err)) => json_resp(
            StatusCode::INTERNAL_SERVER_ERROR,
            &json!({ "detail": pb_mac::shortcuts::hint_or_generic(&err) }),
        ),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// `POST /api/rules/pause` (`Program.cs:1305`).
pub async fn post_rules_pause(State(ms): State<MacState>, req: Request) -> Response {
    let pairs = parse_query(req.uri().query());
    let minutes = q_i32(&pairs, "minutes").unwrap_or(60);
    ms.rules.pause(minutes);
    ms.state_poke.notify_waiters();
    json_resp(
        StatusCode::OK,
        &json!({ "pausedUntil": ms.rules.paused_until() }),
    )
}

/// `POST /api/rules/test` (`Program.cs:1276`).
pub async fn post_rules_test(State(ms): State<MacState>, req: Request) -> Response {
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 64 * 1024).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(mut rule) = serde_json::from_slice::<pb_mac::rules::RuleConfig>(&bytes) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if !pb_mac::rules::RULE_ACTIONS.contains(&rule.then.as_str()) {
        return json_resp(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "unknown action" }),
        );
    }
    if rule.then == "night" {
        return json_resp(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "the night screen requires an active rule" }),
        );
    }
    if rule.id.trim().is_empty() {
        rule.id = "test".to_string();
    }
    ms.rules.test_rule(&rule);
    json_resp(StatusCode::OK, &json!({ "ok": true }))
}

/// `GET (WebSocket)` / `POST` `/api/trackpad` (`TrackpadHandler.cs`).
pub async fn handle_trackpad(State(ms): State<MacState>, req: Request) -> Response {
    let (cfg, _) = ms.config.get_cached();
    if !pb_mac::input::trackpad_allowed(&cfg) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let (mut parts, body) = req.into_parts();
    if let Ok(upgrade) = WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
        let config = ms.config.clone();
        let session = parts.extensions.get::<PhoneSession>().cloned();
        return upgrade
            .on_upgrade(move |socket| run_trackpad_ws(socket, config, session, ms.shutdown));
    }
    if parts.method == Method::POST {
        let Ok(bytes) = axum::body::to_bytes(body, 16 * 1024).await else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        if !bytes.is_empty()
            && let Ok(msg) = serde_json::from_slice::<pb_mac::input::TrackpadPayload>(&bytes)
        {
            let _ = pb_mac::input::execute_trackpad(&msg);
        }
        return StatusCode::OK.into_response();
    }
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}

async fn run_trackpad_ws(
    mut socket: WebSocket,
    config: Arc<pb_config::ConfigStore>,
    session: Option<PhoneSession>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut left_down = false;
    let revoked = PhoneSession::revoked(session.as_ref());
    tokio::pin!(revoked);
    let mut allowed = true;
    let mut last_seq = config.change_seq();
    let mut last_check = std::time::Instant::now();
    loop {
        let frame = tokio::select! {
            biased;
            _ = shutdown.changed() => break,
            _ = &mut revoked => break,
            frame = socket.recv() => frame,
        };
        let Some(Ok(frame)) = frame else { break };
        if !session.as_ref().is_none_or(PhoneSession::allowed) {
            break;
        }
        match frame {
            Message::Text(text) => {
                let seq = config.change_seq();
                if seq != last_seq || last_check.elapsed() >= Duration::from_millis(250) {
                    let (cfg, _) = config.get_cached();
                    allowed = pb_mac::input::trackpad_allowed(&cfg);
                    last_seq = config.change_seq();
                    last_check = std::time::Instant::now();
                }
                if !allowed {
                    break;
                }
                if let Ok(msg) = serde_json::from_str::<pb_mac::input::TrackpadPayload>(&text) {
                    let act = msg.kind.as_deref().or(msg.action.as_deref()).unwrap_or("");
                    if act.eq_ignore_ascii_case("mousedown") || act.eq_ignore_ascii_case("down") {
                        left_down = true;
                    } else if act.eq_ignore_ascii_case("mouseup")
                        || act.eq_ignore_ascii_case("up")
                        || act.eq_ignore_ascii_case("click")
                    {
                        left_down = false;
                    }
                    let _ = pb_mac::input::execute_trackpad(&msg);
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
    if left_down {
        let _ = pb_mac::input::mouse_up();
    }
}

fn valid_device_id(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    if !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Some(s.to_string())
    } else {
        None
    }
}

/// `POST /api/clipboard/clear` (`Program.cs:1256` — Windows-only widget; always 403 on macOS).
pub async fn post_clipboard_clear() -> Response {
    json_resp(
        StatusCode::FORBIDDEN,
        &json!({ "error": "This phone shows no Clipboard history widget" }),
    )
}

/// `POST /api/clipboard/{id}` (`Program.cs:1264` — Windows-only widget; always 403 on macOS).
pub async fn post_clipboard_use() -> Response {
    json_resp(
        StatusCode::FORBIDDEN,
        &json!({ "error": "This widget doesn't remember copies" }),
    )
}

/// `POST /api/bridge/clipboard` (`BridgeApi.cs:71-93`).
pub async fn post_bridge_clipboard(State(ms): State<MacState>, req: Request) -> Response {
    let Some(ref clip) = ms.clipboard else {
        return json_resp(
            StatusCode::NOT_IMPLEMENTED,
            &json!({ "error": "not supported on this system" }),
        );
    };
    if !clip.is_enabled() {
        return json_resp(StatusCode::FORBIDDEN, &json!({ "error": "off" }));
    }
    let device = valid_device_id(
        req.headers()
            .get("x-phonebox-device")
            .and_then(|v| v.to_str().ok()),
    );
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 512 * 1024 + 1).await else {
        return json_resp(
            StatusCode::PAYLOAD_TOO_LARGE,
            &json!({ "error": "request too large" }),
        );
    };
    if bytes.len() > 512 * 1024 {
        return json_resp(
            StatusCode::PAYLOAD_TOO_LARGE,
            &json!({ "error": "request too large" }),
        );
    }
    let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
        return json_resp(StatusCode::BAD_REQUEST, &json!({ "error": "invalid JSON" }));
    };
    let text = val
        .as_object()
        .and_then(|o| o.get("text"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let Some(text) = text else {
        return json_resp(StatusCode::BAD_REQUEST, &json!({ "error": "give a text" }));
    };
    match clip.receive_from_phone(text, device) {
        pb_mac::clipboard::ClipboardResult::Stored => {
            json_resp(StatusCode::OK, &json!({ "ok": true }))
        }
        pb_mac::clipboard::ClipboardResult::Off => {
            json_resp(StatusCode::FORBIDDEN, &json!({ "error": "off" }))
        }
        pb_mac::clipboard::ClipboardResult::TooLarge => json_resp(
            StatusCode::PAYLOAD_TOO_LARGE,
            &json!({ "error": "too large" }),
        ),
        pb_mac::clipboard::ClipboardResult::Failed => json_resp(
            StatusCode::INTERNAL_SERVER_ERROR,
            &json!({ "error": "could not write the clipboard" }),
        ),
    }
}

/// `POST /api/bridge/notification` (`BridgeApi.cs:52-60, 138-162`).
pub async fn post_bridge_notification(State(ms): State<MacState>, req: Request) -> Response {
    if !ms.notifications.enabled() {
        return json_resp(StatusCode::FORBIDDEN, &json!({ "error": "off" }));
    }
    let device = valid_device_id(
        req.headers()
            .get("x-phonebox-device")
            .and_then(|v| v.to_str().ok()),
    );
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 64 * 1024 + 1).await else {
        return json_resp(
            StatusCode::PAYLOAD_TOO_LARGE,
            &json!({ "error": "request too large" }),
        );
    };
    if bytes.len() > 64 * 1024 {
        return json_resp(
            StatusCode::PAYLOAD_TOO_LARGE,
            &json!({ "error": "request too large" }),
        );
    }
    let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
        return json_resp(StatusCode::BAD_REQUEST, &json!({ "error": "invalid JSON" }));
    };
    let Some(obj) = val.as_object() else {
        return json_resp(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "give a key and a title or a text" }),
        );
    };
    let key = obj.get("key").and_then(Value::as_str).unwrap_or("");
    let title = obj.get("title").and_then(Value::as_str).unwrap_or("");
    let text = obj.get("text").and_then(Value::as_str).unwrap_or("");
    if key.is_empty() || (title.is_empty() && text.is_empty()) {
        return json_resp(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "give a key and a title or a text" }),
        );
    }
    let category = obj
        .get("category")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 32)
        .unwrap_or("message");
    let notif = pb_mac::notify::PhoneNotification {
        key: key.chars().take(128).collect(),
        app: obj
            .get("app")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        package: obj
            .get("package")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        title: title.to_string(),
        text: text.to_string(),
        category: category.to_string(),
        time: obj.get("time").and_then(Value::as_i64).unwrap_or(0),
    };
    match ms.notifications.receive(&notif, device.as_deref()) {
        pb_mac::notify::NotifyResult::Queued | pb_mac::notify::NotifyResult::Duplicate => {
            json_resp(StatusCode::OK, &json!({ "ok": true }))
        }
        pb_mac::notify::NotifyResult::Off => {
            json_resp(StatusCode::FORBIDDEN, &json!({ "error": "off" }))
        }
    }
}

/// `POST /api/bridge/notification/test` (`BridgeApi.cs:171-177`).
pub async fn post_bridge_notification_test(State(ms): State<MacState>) -> Response {
    if !ms.notifications.enabled() {
        return json_resp(
            StatusCode::FORBIDDEN,
            &json!({ "error": "Show phone notifications is off: turn it on and save first" }),
        );
    }
    let now = pb_push::now_epoch_ms();
    let notif = pb_mac::notify::PhoneNotification {
        key: format!("test-{now}"),
        app: "PhoneBox".to_string(),
        package: "net.oxog.phonebox".to_string(),
        title: "PhoneBox test".to_string(),
        text: "If you can read this, the phone bridge works on this computer.".to_string(),
        category: "message".to_string(),
        time: now,
    };
    match ms.notifications.receive(&notif, Some("test")) {
        pb_mac::notify::NotifyResult::Queued | pb_mac::notify::NotifyResult::Duplicate => {
            json_resp(StatusCode::OK, &json!({ "ok": true }))
        }
        pb_mac::notify::NotifyResult::Off => {
            json_resp(StatusCode::FORBIDDEN, &json!({ "error": "off" }))
        }
    }
}

/// `POST /api/shortcuts/test` (`Program.cs:667`).
pub async fn post_shortcuts_test(State(ms): State<MacState>, req: Request) -> Response {
    let ct_ok = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.starts_with("application/json"))
        .unwrap_or(false);
    if !ct_ok {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), 64 * 1024).await else {
        return json_resp(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "command is empty" }),
        );
    };
    let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
        return json_resp(StatusCode::BAD_REQUEST, &json!({ "error": "invalid JSON" }));
    };
    let Some(sc) =
        pb_mac::shortcuts::ShortcutDef::from_test_json(&val).filter(|s| !s.cmd.trim().is_empty())
    else {
        return json_resp(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "command is empty" }),
        );
    };
    let (cfg, _) = ms.config.get_cached();
    let runner = ms.shortcuts.clone();
    let push = ms.push.clone();
    let audio = ms.audio.clone();
    let res = tokio::task::spawn_blocking(move || runner.execute_test(&cfg, &sc, &push, &audio))
        .await
        .unwrap_or_else(|_| Err("internal error".to_string()));
    match res {
        Ok(()) => {
            ms.state_poke.notify_waiters();
            StatusCode::OK.into_response()
        }
        Err(err) => json_resp(StatusCode::BAD_REQUEST, &json!({ "error": err })),
    }
}

/// `GET /api/bridge/stream` (`BridgeApi.cs:206-258`).
pub async fn get_bridge_stream(State(ms): State<MacState>, req: Request) -> Response {
    let Some(ref clip) = ms.clipboard else {
        return json_resp(
            StatusCode::NOT_IMPLEMENTED,
            &json!({ "error": "not supported on this system" }),
        );
    };
    if !clip.is_enabled() {
        return json_resp(StatusCode::FORBIDDEN, &json!({ "error": "off" }));
    }
    let device = valid_device_id(
        req.headers()
            .get("x-phonebox-device")
            .and_then(|v| v.to_str().ok()),
    );
    let last_id = req
        .headers()
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty() && s.len() <= 19 && s.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|s| s.parse::<i64>().ok());

    let clip = Arc::clone(clip);
    let stream = Arc::clone(&ms.bridge_stream);

    guarded_stream(&req, ms.shutdown.clone(), move |mut tx| async move {
        let _subscriber = stream.subscribe_guard();
        clip.wake_poll();
        let (mut seq, replay) = stream.resume(last_id, device.as_deref());
        // Initial SSE comment lets phone confirm stream is open
        if tx.send(Ok(Event::default().comment("ping"))).await.is_err() {
            return;
        }
        for e in replay {
            if !clip.is_enabled() {
                return;
            }
            if stream.still_queued(e.seq) {
                let data = pb_push::to_api_json(&json!({ "seq": e.seq, "text": e.text }));
                let ev = Event::default()
                    .id(e.seq.to_string())
                    .event(e.name)
                    .data(data);
                if tx.send(Ok(ev)).await.is_err() {
                    return;
                }
            }
        }
        let mut ping_interval = tokio::time::interval(Duration::from_secs(15));
        ping_interval.tick().await; // consume immediate tick
        loop {
            if !clip.is_enabled() {
                return;
            }
            for e in stream.since(seq, device.as_deref()) {
                if !clip.is_enabled() {
                    return;
                }
                if stream.still_queued(e.seq) {
                    let data = pb_push::to_api_json(&json!({ "seq": e.seq, "text": e.text }));
                    let ev = Event::default()
                        .id(e.seq.to_string())
                        .event(e.name)
                        .data(data);
                    if tx.send(Ok(ev)).await.is_err() {
                        return;
                    }
                }
                seq = e.seq;
            }
            let notified = stream.notified();
            if !clip.is_enabled() {
                return;
            }
            tokio::select! {
                _ = notified => {}
                _ = ping_interval.tick() => {
                    if tx.send(Ok(Event::default().comment("ping"))).await.is_err() {
                        return;
                    }
                }
            }
        }
    })
}

/// `GET /api/phone-mic` (`Program.cs:728`).
pub async fn get_phone_mic(State(ms): State<MacState>) -> Response {
    json_resp(StatusCode::OK, &ms.phone_mic.status_json())
}

/// `POST /api/phone-mic/mute` (`Program.cs:729-733`).
pub async fn post_phone_mic_mute(State(ms): State<MacState>, req: Request) -> Response {
    let pairs = parse_query(req.uri().query());
    let muted = match q_str(&pairs, "muted") {
        None => ms.phone_mic.toggle(),
        Some(raw) if raw.eq_ignore_ascii_case("true") => ms.phone_mic.set_muted(true),
        Some(raw) if raw.eq_ignore_ascii_case("false") => ms.phone_mic.set_muted(false),
        Some(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    json_resp(StatusCode::OK, &json!({ "muted": muted }))
}

/// `POST /api/phone-mic/setup` (`Program.cs:735-741`).
pub async fn post_phone_mic_setup() -> Response {
    json_resp(
        StatusCode::OK,
        &pb_mac::phone_mic::PhoneMicState::setup_json(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "phonebox-pbmac-test-{tag}-{}",
            pb_push::now_epoch_ms()
        ));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    #[tokio::test]
    async fn revoked_stream_drops_queued_frames_and_cancels_blocked_producer() {
        use crate::units::pb_gate::{GateState, ListenerCtx, ListenerKind, gate_middleware};
        use axum::{Extension, Router, middleware, routing::get};
        use tower::ServiceExt;
        let dir = temp_dir("revocation");
        let config = Arc::new(pb_config::ConfigStore::new(dir.join("config.json")));
        let gate = GateState {
            config: config.clone(),
            local_port: 8765,
            phones: Arc::default(),
            changed: Arc::default(),
            timings: Arc::default(),
            usb: Arc::new(pb_tls::usb::UsbLink::new(8767, "pin".into())),
            approvals: None,
            spotify: None,
            update: None,
        };
        let save = |enabled| {
            let cfg = json!({"lan":{"enabled":enabled,"token":"secret123456"}});
            config
                .save_settings(&cfg.to_string(), None, &[8765])
                .unwrap();
            gate.changed.notify_waiters();
        };
        save(true);
        let (_shutdown, rx) = watch::channel(false);
        let ready = Arc::new(tokio::sync::Notify::new());
        let signal = ready.clone();
        let (stopped, mut finished) = tokio::sync::oneshot::channel::<()>();
        let stopped = Arc::new(stopped);
        let app = Router::new()
            .route(
                "/api/stream",
                get(move |req: Request| async move {
                    guarded_stream(&req, rx, move |mut tx| async move {
                        let _on_drop = stopped;
                        let count = tx.capacity();
                        for _ in 0..count {
                            tx.send(Ok(Event::default().data("queued"))).await.unwrap();
                        }
                        signal.notify_one();
                        let _ = tx.send(Ok(Event::default().data("waiting"))).await;
                    })
                }),
            )
            .layer(middleware::from_fn_with_state(
                gate.clone(),
                gate_middleware,
            ))
            .layer(Extension(ListenerCtx {
                kind: ListenerKind::LanTls,
                is_https: true,
            }));
        let req = Request::builder()
            .uri("/api/stream")
            .header("authorization", "Bearer secret123456")
            .header("x-phonebox-device", "ios1")
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        tokio::time::timeout(Duration::from_secs(1), ready.notified())
            .await
            .unwrap();
        assert!(matches!(
            finished.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        ));
        save(false);
        // The receiver has never been polled. The producer must still exit on its own.
        assert!(
            tokio::time::timeout(Duration::from_millis(500), finished)
                .await
                .unwrap()
                .is_err()
        );
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        assert!(bytes.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn stream_emits_state_work_event_and_marks_phone_seen() {
        let dir = temp_dir("sse");
        let cfg_path = dir.join("config.json");
        std::fs::write(&cfg_path, r#"{"lan":{"enabled":false}}"#).unwrap();
        let data_path = dir.join("data.json");

        let config = Arc::new(pb_config::ConfigStore::new(cfg_path));
        let push = pb_push::PushStore::new(data_path);
        let sys = pb_sys::monitor::SystemMonitor::new(config.clone());
        let sessions = pb_ai::sessions::SessionMonitor::new(config.clone());
        let quotas = pb_ai::quotas::QuotaMonitor::new();
        let approvals = pb_ai::approvals::ApprovalStore::new(push.clone(), config.clone());
        let audio = pb_mac::audio::AudioControl::new();
        let media = pb_mac::media::MediaMonitor::new();
        let privacy = pb_mac::privacy::PrivacyMonitor::new(config.clone());
        let spectrum = pb_mac::spectrum::SpectrumAnalyzer::new(config.clone());
        let ping = pb_mac::ping::PingMonitor::new(config.clone());
        let shortcuts = pb_mac::shortcuts::ShortcutRunner::new();
        let bridge_stream = pb_mac::clipboard::BridgeStream::new();
        let notifications = pb_mac::notify::NotificationBridge::new(config.clone(), None);
        let rules = pb_mac::rules::RuleEngine::new(pb_mac::rules::RuleDeps {
            config: config.clone(),
            push: push.clone(),
            sessions: sessions.clone(),
            quotas,
            system: sys.clone(),
            media: media.clone(),
            privacy: privacy.clone(),
            ping: ping.clone(),
            audio: audio.clone(),
            shortcuts: shortcuts.clone(),
        });
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let ms = MacState {
            config: config.clone(),
            push: push.clone(),
            sys,
            sessions,
            approvals: approvals.clone(),
            audio,
            media,
            privacy,
            spectrum,
            ping,
            shortcuts,
            rules,
            clipboard: None,
            bridge_stream,
            notifications,
            batteries: pb_mac::batteries::BatteryMonitor::new(),
            lyrics: pb_mac::lyrics::LyricsService::new(config.clone()),
            phone_mic: pb_mac::phone_mic::PhoneMicState::new(config),
            obs: None,
            deck: None,
            update: None,
            state_poke: Arc::default(),
            shutdown: shutdown_rx,
            machine_name: "test-mac".to_string(),
        };

        assert!(!approvals.phone_connected());

        let req = Request::builder()
            .uri("/api/stream")
            .header("x-phonebox-app", "0.1.0")
            .header("x-phonebox-device", "iosphone14pro")
            .body(Body::empty())
            .unwrap();
        let resp = get_stream(State(ms), req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get("x-accel-buffering")
                .and_then(|v| v.to_str().ok()),
            Some("no")
        );

        let mut frames = resp.into_body().into_data_stream();
        // Synchronize with actual delivery. A cold work scan can outlive the
        // old fixed sleep, especially during a concurrent build.
        tokio::time::timeout(Duration::from_secs(5), async {
            let first = tokio_stream::StreamExt::next(&mut frames)
                .await
                .unwrap()
                .unwrap();
            assert!(first.starts_with(b"event: state\n"));
            assert!(approvals.phone_connected());
            push.emit("notify", Some(json!({ "title": "hello-ios" })));
            let (mut work, mut command) = (false, false);
            while !work || !command {
                let frame = tokio_stream::StreamExt::next(&mut frames)
                    .await
                    .unwrap()
                    .unwrap();
                let text = std::str::from_utf8(&frame).unwrap();
                work |= text.starts_with("event: work\n");
                command |= text.starts_with("event: event\n") && text.contains("hello-ios");
            }
        })
        .await
        .expect("state, work and instant command must arrive");
        shutdown_tx.send(true).unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            while let Some(frame) = tokio_stream::StreamExt::next(&mut frames).await {
                frame.unwrap();
            }
        })
        .await
        .expect("stream should close promptly on shutdown");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
