use std::sync::Arc;
use std::time::Instant;

use axum::body::Body;
use axum::extract::{Extension, Request, State};
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenerKind {
    LocalHttp,
    UsbTls,
    LanTls,
}

#[derive(Debug, Clone, Copy)]
pub struct ListenerCtx {
    pub kind: ListenerKind,
    pub is_https: bool,
}

#[derive(Clone)]
pub struct GateState {
    pub local_port: u16,
    pub timings: Arc<pb_gate::RequestTimings>,
    pub usb: Arc<pb_tls::usb::UsbLink>,
    pub config: Arc<pb_config::ConfigStore>,
    pub phones: Arc<super::phones::Registry>,
    pub changed: Arc<tokio::sync::Notify>,
    pub approvals: Option<Arc<pb_ai::approvals::ApprovalStore>>,
    pub spotify: Option<Arc<pb_widgets::spotify::SpotifyControl>>,
    pub update: Option<Arc<pb_widgets::update::UpdateService>>,
}

fn query_param(query: Option<&str>, key: &str) -> Option<String> {
    let q = query?;
    form_urlencoded::parse(q.as_bytes())
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.into_owned())
}

// Wrap the router as a service: a layer on the inner routes runs too late for URI rewriting.
pub fn local_router(router: axum::Router) -> axum::Router {
    axum::Router::new()
        .fallback_service(router)
        .layer(axum::middleware::map_request(rewrite_local))
}

async fn rewrite_local(mut req: Request) -> Request {
    if let Some(rewritten) = pb_gate::rewrite_agent_api_path(req.uri().path()) {
        let new_pq = match req.uri().query() {
            Some(q) => format!("{rewritten}?{q}"),
            None => rewritten,
        };
        if let Ok(pq) = new_pq.parse::<axum::http::uri::PathAndQuery>() {
            let mut parts = req.uri().clone().into_parts();
            parts.path_and_query = Some(pq);
            if let Ok(uri) = Uri::from_parts(parts) {
                *req.uri_mut() = uri;
            }
        }
    }

    req
}

pub fn blocked(cfg: &serde_json::Map<String, serde_json::Value>, id: &str) -> bool {
    cfg.get("blockedPhoneIds")
        .and_then(|v| v.as_array())
        .is_some_and(|ids| ids.iter().any(|v| v == id))
}

#[derive(Clone)]
pub struct PhoneSession {
    gate: GateState,
    kind: ListenerKind,
    auth: Option<String>,
    id: String,
    method: String,
    path: String,
}

impl PhoneSession {
    pub fn heartbeat(&self) {
        self.gate.phones.heartbeat(&self.id);
    }

    pub fn allowed(&self) -> bool {
        let (cfg, _) = self.gate.config.get_cached();
        if blocked(&cfg, &self.id) {
            return false;
        }
        match self.kind {
            ListenerKind::LocalHttp => false,
            ListenerKind::LanTls => {
                let Some(lan) = cfg.get("lan") else {
                    return false;
                };
                lan["enabled"] == true
                    && lan["token"] != lan["webhookToken"]
                    && lan["token"].as_str().is_some_and(|token| {
                        !token.is_empty()
                            && pb_tls::lan::matches_bearer(self.auth.as_deref(), token)
                    })
            }
            ListenerKind::UsbTls => {
                self.gate
                    .usb
                    .authorize(&self.method, &self.path, "", self.auth.as_deref())
                    == pb_tls::usb::UsbAccess::Allowed
            }
        }
    }
    pub async fn revoked(session: Option<&Self>) {
        let Some(s) = session else {
            return std::future::pending().await;
        };
        let wake = Arc::new(tokio::sync::Notify::new());
        let w = Arc::clone(&wake);
        let hook: Arc<dyn Fn() + Send + Sync> = Arc::new(move || w.notify_one());
        s.gate.config.add_change_hook(Arc::downgrade(&hook));
        s.gate.usb.add_revoke_hook(Arc::downgrade(&hook));
        let _keep_hook = hook;
        loop {
            let changed = s.gate.changed.notified();
            let hooked = wake.notified();
            tokio::pin!(changed);
            tokio::pin!(hooked);
            changed.as_mut().enable();
            hooked.as_mut().enable();
            if !s.allowed() {
                return;
            }
            tokio::select! {
                _ = changed => {},
                _ = hooked => {},
            }
        }
    }
}

impl GateState {
    fn attach_phone(
        &self,
        req: &mut Request,
        kind: ListenerKind,
        id: &str,
        auth: Option<&str>,
    ) -> bool {
        let _lock = self.phones.access.lock().unwrap();
        if kind == ListenerKind::UsbTls {
            let is_blocked = blocked(&self.config.get_cached().0, id);
            if self.usb.authorize_and_remember(
                req.method().as_str(),
                req.uri().path(),
                "",
                auth,
                id,
                is_blocked,
            ) != pb_tls::usb::UsbAccess::Allowed
            {
                return false;
            }
            let session = PhoneSession {
                gate: self.clone(),
                kind,
                id: id.to_owned(),
                auth: auth.map(str::to_owned),
                method: req.method().as_str().to_owned(),
                path: req.uri().path().to_owned(),
            };
            self.phones.touch(id, kind, req.headers());
            req.extensions_mut().insert(session);
            return true;
        }
        let session = PhoneSession {
            gate: self.clone(),
            kind,
            id: id.to_owned(),
            auth: auth.map(str::to_owned),
            method: req.method().as_str().to_owned(),
            path: req.uri().path().to_owned(),
        };
        if !session.allowed() {
            return false;
        }
        self.phones.touch(id, kind, req.headers());
        req.extensions_mut().insert(session);
        true
    }
}

fn record_phone_presence(gate: &GateState, headers: &axum::http::HeaderMap) {
    let Some(ver) = headers.get("x-phonebox-app").and_then(|v| v.to_str().ok()) else {
        return;
    };
    if let Some(appr) = gate.approvals.as_ref() {
        appr.mark_phone_seen();
    }
    if let Some(upd) = gate.update.as_ref() {
        let platform_hdr = headers
            .get("x-phonebox-platform")
            .and_then(|v| v.to_str().ok());
        let model_hdr = headers
            .get("x-phonebox-model")
            .and_then(|v| v.to_str().ok());
        if !pb_widgets::update::is_ios_app(platform_hdr, model_hdr) {
            upd.record_android_app_version(ver);
        }
    }
}

pub async fn gate_middleware(
    State(gate): State<GateState>,
    Extension(listener): Extension<ListenerCtx>,
    mut req: Request,
    next: Next,
) -> Response {
    let (route_label, frame_opts) = {
        let path = req.uri().path();
        let track = pb_gate::RequestTimings::should_track(path);
        let label = if track {
            pb_gate::canonical_api_route(req.method().as_str(), path)
        } else {
            None
        };
        (label, pb_gate::x_frame_options(path))
    };
    let started = Instant::now();

    let resp = match listener.kind {
        ListenerKind::UsbTls => {
            if !listener.is_https {
                StatusCode::FORBIDDEN.into_response()
            } else {
                let origin = req
                    .headers()
                    .get(header::ORIGIN)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if !origin.is_empty() {
                    StatusCode::FORBIDDEN.into_response()
                } else {
                    let valid_id = req
                        .headers()
                        .get("x-phonebox-device")
                        .and_then(|v| v.to_str().ok())
                        .map(str::trim)
                        .filter(|v| pb_tls::usb::is_valid_device_id(Some(v)))
                        .map(str::to_owned);
                    if let Some(id) = valid_id {
                        let outcome = {
                            let _lock = gate.phones.access.lock().unwrap();
                            let auth = req
                                .headers()
                                .get(header::AUTHORIZATION)
                                .and_then(|v| v.to_str().ok());
                            let is_blocked = blocked(&gate.config.get_cached().0, &id);
                            let res = gate.usb.authorize_and_remember(
                                req.method().as_str(),
                                req.uri().path(),
                                origin,
                                auth,
                                &id,
                                is_blocked,
                            );
                            if res == pb_tls::usb::UsbAccess::Allowed {
                                let session = PhoneSession {
                                    gate: gate.clone(),
                                    kind: listener.kind,
                                    id: id.clone(),
                                    auth: auth.map(str::to_owned),
                                    method: req.method().as_str().to_owned(),
                                    path: req.uri().path().to_owned(),
                                };
                                gate.phones.touch(&id, listener.kind, req.headers());
                                req.extensions_mut().insert(session);
                            }
                            res
                        };
                        match outcome {
                            pb_tls::usb::UsbAccess::Unauthorized => {
                                StatusCode::UNAUTHORIZED.into_response()
                            }
                            pb_tls::usb::UsbAccess::Forbidden => {
                                StatusCode::FORBIDDEN.into_response()
                            }
                            pb_tls::usb::UsbAccess::Allowed => {
                                record_phone_presence(&gate, req.headers());
                                let mut r = next.run(req).await;
                                apply_std_headers(&mut r, frame_opts);
                                r
                            }
                        }
                    } else {
                        let auth = req
                            .headers()
                            .get(header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok());
                        let device_empty = req
                            .headers()
                            .get("x-phonebox-device")
                            .and_then(|v| v.to_str().ok())
                            .map(str::trim)
                            .unwrap_or("")
                            .is_empty();
                        match gate.usb.authorize(
                            req.method().as_str(),
                            req.uri().path(),
                            origin,
                            auth,
                        ) {
                            pb_tls::usb::UsbAccess::Unauthorized => {
                                StatusCode::UNAUTHORIZED.into_response()
                            }
                            pb_tls::usb::UsbAccess::Forbidden => {
                                StatusCode::FORBIDDEN.into_response()
                            }
                            pb_tls::usb::UsbAccess::Allowed => {
                                let allowed = if device_empty
                                    && req.method().as_str() == "GET"
                                    && req.uri().path() == "/api/pair"
                                {
                                    let _lock = gate.phones.access.lock().unwrap();
                                    let ids = gate.usb.devices_of(auth);
                                    let (cfg, _) = gate.config.get_cached();
                                    if let Some(bad) = ids.iter().find(|id| blocked(&cfg, id)) {
                                        gate.usb.forget_authorization(auth, bad);
                                        false
                                    } else {
                                        !ids.is_empty()
                                    }
                                } else {
                                    false
                                };
                                if !allowed {
                                    StatusCode::FORBIDDEN.into_response()
                                } else {
                                    record_phone_presence(&gate, req.headers());
                                    let mut r = next.run(req).await;
                                    apply_std_headers(&mut r, frame_opts);
                                    r
                                }
                            }
                        }
                    }
                }
            }
        }
        ListenerKind::LanTls => {
            if !listener.is_https {
                StatusCode::FORBIDDEN.into_response()
            } else {
                let (live, _) = gate.config.get_cached();
                let lan_obj = live.get("lan").and_then(|v| v.as_object());
                let lan_auth = pb_tls::lan::LanAuthConfig {
                    enabled: lan_obj
                        .and_then(|m| m.get("enabled"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    token: lan_obj
                        .and_then(|m| m.get("token"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    webhook_token: lan_obj
                        .and_then(|m| m.get("webhookToken"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                };
                let q_token = query_param(req.uri().query(), "token");
                let access = {
                    let origin = req
                        .headers()
                        .get(header::ORIGIN)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    let auth = req
                        .headers()
                        .get(header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok());
                    pb_tls::lan::authorize_request(
                        &lan_auth,
                        req.method().as_str(),
                        req.uri().path(),
                        origin,
                        auth,
                        q_token.as_deref(),
                    )
                };
                match access {
                    pb_tls::lan::LanAccess::Denied => StatusCode::FORBIDDEN.into_response(),
                    pb_tls::lan::LanAccess::PairingClaim | pb_tls::lan::LanAccess::Webhook => {
                        let mut r = next.run(req).await;
                        r.headers_mut()
                            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                        r
                    }
                    pb_tls::lan::LanAccess::Phone => {
                        let device_id = req
                            .headers()
                            .get("x-phonebox-device")
                            .and_then(|v| v.to_str().ok())
                            .map(|s| s.trim().to_string());
                        let auth = req
                            .headers()
                            .get(header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_string);
                        if !pb_tls::usb::is_valid_device_id(device_id.as_deref())
                            || !gate.attach_phone(
                                &mut req,
                                listener.kind,
                                device_id.as_deref().unwrap_or_default(),
                                auth.as_deref(),
                            )
                        {
                            StatusCode::FORBIDDEN.into_response()
                        } else {
                            record_phone_presence(&gate, req.headers());
                            let mut r = next.run(req).await;
                            apply_std_headers(&mut r, frame_opts);
                            r
                        }
                    }
                }
            }
        }
        ListenerKind::LocalHttp => {
            let local_allowed = {
                let path = req.uri().path();
                let method = req.method().as_str();
                let headers = req.headers();
                let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
                let origin = headers
                    .get(header::ORIGIN)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                let sec_site = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok());
                let sec_mode = headers.get("sec-fetch-mode").and_then(|v| v.to_str().ok());

                let is_tab_path = path.eq_ignore_ascii_case("/api/camera/tab")
                    || path.eq_ignore_ascii_case("/api/camera/tabs");
                let host_bare = host.map(pb_gate::host_without_port).unwrap_or("");
                let host_local = host_bare == "127.0.0.1" || host_bare == "localhost";
                let ext_ok =
                    if host_local && is_tab_path && origin.starts_with("chrome-extension://") {
                        let (live, _) = gate.config.get_cached();
                        pb_widgets::camera::is_allowed_extension_origin(&live, origin)
                    } else {
                        false
                    };

                if ext_ok {
                    Some(true)
                } else {
                    let spotify_cb_ok = method.eq_ignore_ascii_case("GET")
                        && path.eq_ignore_ascii_case("/api/controls/spotify/callback")
                        && gate.spotify.as_ref().is_some_and(|s| {
                            s.has_pending_state(query_param(req.uri().query(), "state").as_deref())
                        });

                    let decision = pb_gate::check_local_request(
                        gate.local_port,
                        host,
                        (!origin.is_empty()).then_some(origin),
                        if spotify_cb_ok { None } else { sec_site },
                        if spotify_cb_ok { None } else { sec_mode },
                        method,
                        path,
                    );
                    if decision == pb_gate::LocalGateDecision::Forbidden {
                        None
                    } else {
                        Some(false)
                    }
                }
            };

            match local_allowed {
                None => StatusCode::FORBIDDEN.into_response(),
                Some(is_ext) => {
                    if !is_ext {
                        if let Some(id) = req
                            .headers()
                            .get("x-phonebox-device")
                            .and_then(|v| v.to_str().ok())
                            .map(str::trim)
                            .filter(|v| pb_tls::usb::is_valid_device_id(Some(v)))
                        {
                            gate.phones
                                .touch(id, ListenerKind::LocalHttp, req.headers());
                        }
                        record_phone_presence(&gate, req.headers());
                    }
                    let mut r = next.run(req).await;
                    apply_std_headers(&mut r, frame_opts);
                    r
                }
            }
        }
    };

    if let Some(label) = route_label {
        let ms = started.elapsed().as_millis() as i64;
        gate.timings.add(label, ms);
    }

    resp
}

fn apply_std_headers(r: &mut Response, frame_opts: &'static str) {
    if !r.headers().contains_key(header::CACHE_CONTROL) {
        r.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    r.headers_mut().insert(
        header::X_FRAME_OPTIONS,
        HeaderValue::from_static(frame_opts),
    );
}

/// `GET /api/latency` served directly from Rust `RequestTimings`.
pub async fn get_latency(State(gate): State<GateState>) -> Response {
    let summary = gate.timings.summary();
    match serde_json::to_vec(&summary) {
        Ok(body) => Response::builder()
            .status(StatusCode::OK)
            .header(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json; charset=utf-8"),
            )
            .body(Body::from(body))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn live_sessions_end_on_key_change_or_disconnect() {
        let dir = std::env::temp_dir().join(pb_config::new_token());
        let gate = GateState {
            local_port: 8765,
            timings: Arc::default(),
            phones: Arc::default(),
            changed: Arc::default(),
            usb: Arc::new(pb_tls::usb::UsbLink::new(8767, "pin".into())),
            config: Arc::new(pb_config::ConfigStore::new(dir.join("config.json"))),
            approvals: None,
            spotify: None,
            update: None,
        };
        let save = |token: &str, ids: Vec<&str>| {
            let body =
                serde_json::json!({"lan":{"enabled":true,"token":token},"blockedPhoneIds":ids});
            gate.config
                .save_settings(&body.to_string(), None, &[8765])
                .unwrap();
            gate.changed.notify_waiters();
        };
        save("secret123456", vec![]);
        let mut req = Request::builder()
            .uri("/api/stream")
            .body(Body::empty())
            .unwrap();
        assert!(!gate.attach_phone(&mut req, ListenerKind::LanTls, "phone", None));
        assert!(gate.attach_phone(
            &mut req,
            ListenerKind::LanTls,
            "phone",
            Some("Bearer secret123456")
        ));
        let session = req.extensions().get::<PhoneSession>().unwrap().clone();
        let task = tokio::spawn(async move {
            PhoneSession::revoked(Some(&session)).await;
        });
        tokio::task::yield_now().await;
        save("changed123456", vec![]);
        tokio::time::timeout(std::time::Duration::from_millis(500), task)
            .await
            .unwrap()
            .unwrap();
        gate.usb.set_key("serial", "test-key");
        assert!(gate.attach_phone(
            &mut req,
            ListenerKind::UsbTls,
            "phone",
            Some("Bearer test-key")
        ));
        save("changed123456", vec!["phone"]);
        assert!(!req.extensions().get::<PhoneSession>().unwrap().allowed());
        assert!(!gate.attach_phone(
            &mut req,
            ListenerKind::LanTls,
            "phone",
            Some("Bearer changed123456")
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod route_tests {
    use super::*;
    use crate::units::{config_router, pb_config::ConfigState};
    use axum::{Router, body::to_bytes, middleware};
    use serde_json::{Value, json};
    use tower::ServiceExt;

    async fn call(
        app: &Router,
        method: &str,
        path: &str,
        version: Option<i64>,
        expected: u16,
    ) -> Value {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "127.0.0.1:8765")
            .header("authorization", "Bearer secret123456")
            .header("x-phonebox-device", "ios1")
            .header("x-phonebox-platform", "ios")
            .header("x-phonebox-transport", "usb");
        if let Some(v) = version {
            req = req.header("x-config-version", v);
        }
        let res = app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status().as_u16(), expected, "{method} {path}");
        let bytes = to_bytes(res.into_body(), 1024 * 1024).await.unwrap();
        if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        }
    }

    #[tokio::test]
    async fn local_proxy_and_phone_access_lifecycle() {
        let dir = std::env::temp_dir().join(pb_config::new_token());
        let store = Arc::new(pb_config::ConfigStore::new(dir.join("config.json")));
        let body = json!({"lan":{"enabled":true,"token":"secret123456"},"phones":[{"id":"ios1","name":"First"}]});
        let version = store
            .save_settings(&body.to_string(), None, &[8765])
            .unwrap();
        let usb = Arc::new(pb_tls::usb::UsbLink::new(8767, "pin".into()));
        usb.use_devices_file(dir.join("devices.json"));
        usb.use_blocked_file(dir.join("blocked.json"), |_| false);
        usb.set_key("serial", "test-key");
        usb.remember_device(Some("Bearer test-key"), "ios1");
        let gate = GateState {
            local_port: 8765,
            timings: Arc::default(),
            phones: Arc::default(),
            changed: Arc::default(),
            usb: usb.clone(),
            config: store.clone(),
            approvals: None,
            spotify: None,
            update: None,
        };
        let cfg = ConfigState {
            store: store.clone(),
            charge: None,
            gate: gate.clone(),
            local_port: 8765,
            active_lan_port: None,
            adb: pb_bridge::adb::AdbTracker::new(store.clone(), usb.clone()),
            on_saved: None,
            on_restart: None,
        };
        let app = config_router(cfg).layer(middleware::from_fn_with_state(
            gate.clone(),
            gate_middleware,
        ));
        let local = local_router(app.clone()).layer(Extension(ListenerCtx {
            kind: ListenerKind::LocalHttp,
            is_https: false,
        }));
        let phone = app.layer(Extension(ListenerCtx {
            kind: ListenerKind::LanTls,
            is_https: true,
        }));
        let config = call(&local, "GET", "/agent/api/config", None, 200).await;
        assert!(!config.to_string().contains("secret123456"));
        call(
            &local,
            "POST",
            "/agent/api/phone/battery?level=42&plugged=false",
            None,
            200,
        )
        .await;
        assert_eq!(
            call(&local, "GET", "/api/charge", None, 200).await["phone"]["level"],
            42
        );
        call(
            &phone,
            "POST",
            "/api/phone/battery?level=64&plugged=true&viewWidth=450&viewHeight=720",
            None,
            200,
        )
        .await;
        let list = call(&local, "GET", "/api/phones", None, 200).await;
        assert_eq!(list[0]["via"], "USB");
        assert!(gate.phones.usb_connected());
        assert_eq!(list[0]["viewport"]["width"], 450);
        assert_eq!(list[0]["name"], "First");
        assert_eq!(
            call(&local, "GET", "/api/charge", None, 200).await["phone"]["level"],
            64
        );
        let disconnect = "/api/phones/ios1/disconnect";
        call(&local, "POST", disconnect, Some(version - 1), 409).await;
        call(&local, "POST", disconnect, Some(version), 200).await;
        assert!(usb.is_serial_blocked("serial"));
        assert!(!gate.phones.usb_connected());
        assert!(blocked(&store.get_cached().0, "ios1"));
        assert_ne!(store.get_cached().0["lan"]["token"], "secret123456");
        assert_eq!(
            call(&local, "GET", "/api/phones", None, 200).await,
            json!([])
        );
        assert!(call(&local, "GET", "/api/charge", None, 200).await["phone"].is_null());
        call(&phone, "GET", "/api/config", None, 403).await;
        let restored = pb_tls::usb::UsbLink::new(8767, "pin".into());
        restored.use_blocked_file(dir.join("blocked.json"), |id| {
            blocked(&store.get_cached().0, id)
        });
        assert!(restored.is_serial_blocked("serial"));
        call(
            &local,
            "POST",
            "/api/phones/ios1/allow",
            Some(store.get_cached().1),
            200,
        )
        .await;
        assert!(!usb.is_serial_blocked("serial"));
        assert!(!blocked(&store.get_cached().0, "ios1"));
        call(&phone, "GET", "/api/config", None, 403).await;
        std::fs::remove_dir_all(dir).unwrap();
    }
}
