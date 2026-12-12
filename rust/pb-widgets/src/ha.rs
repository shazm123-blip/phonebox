//! Home Assistant REST, WebSocket dashboards, entity toggle & Voice Assist (`HomeAssistant.cs`).

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use pb_config::ConfigStore;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::Mutex as AsyncMutex;
use tokio_tungstenite::tungstenite::{
    Message as WsMessage, client::IntoClientRequest, protocol::WebSocketConfig,
};
use url::Url;

use crate::net::{CurlOptions, FetchError, PHONEBOX_UA, curl_fetch, system_tls_connector_async};

const REST_TIMEOUT: Duration = Duration::from_secs(10);
const VOICE_TIMEOUT: Duration = Duration::from_secs(30);
const WS_TIMEOUT: Duration = Duration::from_secs(15);
const WS_CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
const STATES_TTL: Duration = Duration::from_secs(3);
const MAX_REST_BYTES: usize = 16 * 1024 * 1024;
const WS_MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ITEMS_PER_WIDGET: usize = 200;
const VOICE_MAX_TEXT_CHARS: usize = 1000;
const VOICE_MAX_REPLY_CHARS: usize = 4000;
const VOICE_MAX_RESPONSE_BYTES: usize = 65_536;
const ALT_TTL_HIT: Duration = Duration::from_secs(10 * 60);
const ALT_TTL_MISS: Duration = Duration::from_secs(60);
const ALT_KEEP_FOUND: Duration = Duration::from_secs(6 * 3600);
const ALT_DNS_TIMEOUT: Duration = Duration::from_secs(2);

const SETUP_ERR: &str = "Set up Home Assistant in Settings › General";

const SWITCHABLE_DOMAINS: &[&str] = &[
    "light",
    "switch",
    "fan",
    "input_boolean",
    "automation",
    "siren",
    "humidifier",
    "group",
    "cover",
    "media_player",
    "scene",
    "script",
    "button",
    "input_button",
    "lock",
    "vacuum",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HaEntity {
    pub id: String,
    pub state: String,
    pub name: String,
    pub unit: Option<String>,
    pub device_class: Option<String>,
    pub icon: Option<String>,
    pub changed: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HaEntitySummary {
    pub id: String,
    pub name: String,
    pub switchable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HaDashboardView {
    pub path: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct SwitchOutcome {
    pub submitted: bool,
    pub error: Option<String>,
}

struct StatesCache {
    server: String,
    key: String,
    at: Option<Instant>,
    states: HashMap<String, HaEntity>,
    error: Option<String>,
}

struct AltCacheEntry {
    at: Instant,
    ips: Vec<String>,
    found_at: Option<Instant>,
}

pub struct HomeAssistant {
    cfg: Arc<ConfigStore>,
    states_lock: AsyncMutex<StatesCache>,
    alt_cache: Mutex<HashMap<String, AltCacheEntry>>,
}

pub fn is_switchable_domain(domain: &str) -> bool {
    SWITCHABLE_DOMAINS.contains(&domain)
}

pub fn read_ha_config(cfg: &serde_json::Map<String, Value>) -> (Option<String>, Option<String>) {
    let Some(obj) = cfg.get("homeAssistant").and_then(Value::as_object) else {
        return (None, None);
    };
    let url = obj
        .get("url")
        .and_then(Value::as_str)
        .map(|s| s.trim().trim_end_matches('/'))
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let token = obj
        .get("token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    (url, token)
}

fn validate_ha_base(url: &str) -> Option<String> {
    let trimmed = url.trim().trim_end_matches('/');
    let u = Url::parse(trimmed).ok()?;
    if (u.scheme() == "http" || u.scheme() == "https") && u.host_str().is_some() {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// Strips credentials from HA URL for phone display (`HaAddress.ForPhone`).
pub fn ha_url_for_phone(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    if s.is_empty() {
        return None;
    }
    let trailing = s.ends_with('/');
    let mut u = Url::parse(s).ok()?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return None;
    }
    if !u.username().is_empty() || u.password().is_some() {
        let _ = u.set_username("");
        let _ = u.set_password(None);
    }
    let mut out = u.to_string();
    if !trailing && out.ends_with('/') && u.path() == "/" {
        out.pop();
    } else if trailing && !out.ends_with('/') {
        out.push('/');
    }
    Some(out)
}

/// Extracts `(allowed_ids, controlled_ids)` from all enabled `ha` widgets (incl. Smart Stack children).
pub fn widget_entity_permissions(
    cfg: &serde_json::Map<String, Value>,
) -> (HashSet<String>, HashSet<String>) {
    let mut allowed = HashSet::new();
    let mut controlled = HashSet::new();

    for w in pb_ai::http_client::enabled_widgets(cfg) {
        if w.wtype != "ha" {
            continue;
        }
        let widget_control = w.opt_bool("control") == Some(true);
        let items_opt = w.options.get("items");
        let non_empty_items_array = match items_opt {
            Some(Value::Array(arr)) if !arr.is_empty() => Some(arr.clone()),
            Some(Value::String(s)) => serde_json::from_str::<Value>(s).ok().and_then(|v| match v {
                Value::Array(arr) if !arr.is_empty() => Some(arr),
                _ => None,
            }),
            _ => None,
        };

        if let Some(arr) = non_empty_items_array {
            let mut seen_in_widget = HashSet::new();
            let mut count = 0usize;
            for row in arr {
                if count >= MAX_ITEMS_PER_WIDGET {
                    break;
                }
                let Some(obj) = row.as_object() else { continue };
                let Some(id) = obj
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| s.contains('.'))
                else {
                    continue;
                };
                if !seen_in_widget.insert(id.to_string()) {
                    continue;
                }
                let ctl = obj
                    .get("control")
                    .and_then(Value::as_bool)
                    .unwrap_or(widget_control);
                allowed.insert(id.to_string());
                if ctl {
                    controlled.insert(id.to_string());
                }
                count += 1;
            }
        } else if let Some(ent_str) = w.opt_str("entities") {
            let mut seen_in_widget = HashSet::new();
            let mut count = 0usize;
            for tok in ent_str.split([',', '\n', ' ', ';']) {
                if count >= MAX_ITEMS_PER_WIDGET {
                    break;
                }
                let id = tok.trim();
                if !id.contains('.') || !seen_in_widget.insert(id.to_string()) {
                    continue;
                }
                allowed.insert(id.to_string());
                if widget_control {
                    controlled.insert(id.to_string());
                }
                count += 1;
            }
        }
    }

    (allowed, controlled)
}

fn find_panel_widget_options(
    cfg: &serde_json::Map<String, Value>,
    device_id: Option<&str>,
    widget: Option<&str>,
    want_type: &str,
) -> Option<serde_json::Map<String, Value>> {
    let raw = widget?.trim();
    let (page_id, widget_id) = raw.split_once('/')?;
    if page_id.is_empty() || widget_id.is_empty() {
        return None;
    }

    let pages = cfg.get("pages")?.as_array()?;
    let selected: Option<HashSet<&str>> = device_id
        .filter(|d| !d.is_empty())
        .and_then(|dev| {
            cfg.get("phones")?
                .as_array()?
                .iter()
                .find(|p| p.get("id").and_then(Value::as_str) == Some(dev))
        })
        .and_then(|p| p.get("pages").and_then(Value::as_array))
        .map(|arr| arr.iter().filter_map(Value::as_str).collect::<HashSet<_>>())
        .filter(|set| {
            pages.iter().any(|p| {
                p.get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| set.contains(id))
            })
        });

    let page = pages.iter().find(|p| {
        let pid = p.get("id").and_then(Value::as_str).unwrap_or("");
        pid == page_id
            && p.get("enabled").and_then(Value::as_bool) != Some(false)
            && selected.as_ref().is_none_or(|s| s.contains(pid))
    })?;

    let widgets = page.get("widgets")?.as_array()?;
    for w in widgets {
        let wid = w.get("id").and_then(Value::as_str).unwrap_or("");
        let wt = w.get("type").and_then(Value::as_str).unwrap_or("");
        if wid == widget_id && wt == want_type {
            return Some(
                w.get("options")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        if wt == "stack"
            && let Some(raw_children) = w
                .get("options")
                .and_then(|o| o.get("widgets"))
                .and_then(Value::as_str)
            && let Ok(Value::Array(children)) = serde_json::from_str::<Value>(raw_children)
        {
            for child in children {
                let cid = child.get("id").and_then(Value::as_str).unwrap_or("");
                let ctype = child.get("type").and_then(Value::as_str).unwrap_or("");
                let c_enabled = child.get("enabled").and_then(Value::as_bool) != Some(false);
                if c_enabled && ctype == want_type && format!("{wid}:{cid}") == widget_id {
                    return Some(
                        child
                            .get("options")
                            .and_then(Value::as_object)
                            .cloned()
                            .unwrap_or_default(),
                    );
                }
            }
        }
    }
    None
}

fn parse_ha_entity(obj: &serde_json::Map<String, Value>) -> Option<HaEntity> {
    let id = obj
        .get("entity_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?
        .to_string();
    let state = obj
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let attrs = obj.get("attributes").and_then(Value::as_object);
    let str_attr = |k: &str| -> Option<String> {
        attrs
            .and_then(|a| a.get(k))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let name = str_attr("friendly_name").unwrap_or_else(|| id.clone());
    let unit = str_attr("unit_of_measurement");
    let device_class = str_attr("device_class");
    let icon = str_attr("icon");
    let changed = obj
        .get("last_changed")
        .and_then(Value::as_str)
        .and_then(|s| s.trim().parse::<jiff::Timestamp>().ok())
        .map(|t| t.as_millisecond())
        .unwrap_or(0);
    Some(HaEntity {
        id,
        state,
        name,
        unit,
        device_class,
        icon,
        changed,
    })
}

fn fetch_all_states_sync(base_url: &str, token: &str) -> Result<Vec<HaEntity>, String> {
    let url = format!("{base_url}/api/states");
    let auth = format!("Bearer {token}");
    let headers = [("Authorization", auth.as_str())];
    let mut opts = CurlOptions::get(&url);
    opts.headers = &headers;
    opts.user_agent = PHONEBOX_UA;
    opts.timeout = REST_TIMEOUT;
    opts.connect_timeout = REST_TIMEOUT;
    opts.max_body_bytes = MAX_REST_BYTES;
    opts.compressed = true;
    let resp = curl_fetch(&opts).map_err(|e| match e {
        FetchError::Timeout => "Home Assistant did not answer".to_string(),
        other => other.to_string(),
    })?;
    if !(200..300).contains(&resp.status) {
        return Err(format!("Home Assistant answered {}", resp.status));
    }
    let arr: Vec<Value> = serde_json::from_slice(&resp.body)
        .map_err(|e| format!("Invalid Home Assistant JSON: {e}"))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        if let Some(obj) = item.as_object()
            && let Some(e) = parse_ha_entity(obj)
        {
            out.push(e);
        }
    }
    Ok(out)
}

fn post_service_sync(
    base_url: &str,
    token: &str,
    domain: &str,
    service: &str,
    entity_id: &str,
) -> Result<(), String> {
    let url = format!("{base_url}/api/services/{domain}/{service}");
    let auth = format!("Bearer {token}");
    let body = json!({ "entity_id": entity_id }).to_string();
    let headers = [
        ("Authorization", auth.as_str()),
        ("Content-Type", "application/json"),
    ];
    let mut opts = CurlOptions::get(&url);
    opts.method = "POST";
    opts.headers = &headers;
    opts.body = Some(body.as_bytes());
    opts.user_agent = PHONEBOX_UA;
    opts.timeout = REST_TIMEOUT;
    opts.connect_timeout = REST_TIMEOUT;
    opts.max_body_bytes = 2 * 1024 * 1024;
    let resp = curl_fetch(&opts).map_err(|e| match e {
        FetchError::Timeout => "Home Assistant did not answer".to_string(),
        other => other.to_string(),
    })?;
    if !(200..300).contains(&resp.status) {
        return Err(format!("Home Assistant answered {}", resp.status));
    }
    Ok(())
}

impl HomeAssistant {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            states_lock: AsyncMutex::new(StatesCache {
                server: String::new(),
                key: String::new(),
                at: None,
                states: HashMap::new(),
                error: None,
            }),
            alt_cache: Mutex::new(HashMap::new()),
        }
    }

    pub async fn invalidate_states(&self) {
        let mut g = self.states_lock.lock().await;
        g.at = None;
    }

    async fn read_states_cached(
        &self,
        base_url: &str,
        token: &str,
        allowed: &HashSet<String>,
        fresh: bool,
    ) -> (HashMap<String, HaEntity>, Option<String>) {
        let mut sorted: Vec<&str> = allowed.iter().map(String::as_str).collect();
        sorted.sort_unstable();
        let server = format!("{base_url}\n{token}");
        let key = format!("{server}\n{}", sorted.join(","));

        let mut g = self.states_lock.lock().await;
        let is_valid = !fresh && g.key == key && g.at.is_some_and(|t| t.elapsed() <= STATES_TTL);
        if is_valid {
            return (g.states.clone(), g.error.clone());
        }

        let u_s = base_url.to_string();
        let t_s = token.to_string();
        let res = tokio::task::spawn_blocking(move || fetch_all_states_sync(&u_s, &t_s))
            .await
            .unwrap_or_else(|_| Err("Home Assistant did not answer".to_string()));

        match res {
            Ok(all) => {
                let mut filtered = HashMap::new();
                for ent in all {
                    if allowed.contains(&ent.id) {
                        filtered.insert(ent.id.clone(), ent);
                    }
                }
                g.server = server;
                g.key = key;
                g.at = Some(Instant::now());
                g.states = filtered;
                g.error = None;
            }
            Err(err) => {
                if g.server != server {
                    g.states.clear();
                    g.server = server;
                }
                g.key = key;
                g.at = Some(Instant::now());
                g.error = Some(err);
            }
        }
        (g.states.clone(), g.error.clone())
    }

    /// `GET /api/ha/states?ids=a,b` (`HomeAssistant.cs`).
    pub async fn states(&self, ids_csv: Option<&str>) -> Value {
        let (live, _) = self.cfg.get_cached();
        let (url_opt, token_opt) = read_ha_config(&live);
        let (Some(raw_url), Some(token)) = (url_opt, token_opt) else {
            return json!({ "configured": false, "error": SETUP_ERR, "entities": [] });
        };
        let Some(base_url) = validate_ha_base(&raw_url) else {
            return json!({ "configured": false, "error": SETUP_ERR, "entities": [] });
        };

        let (allowed, _) = widget_entity_permissions(&live);
        let requested: Vec<String> = match ids_csv {
            Some(s) if !s.trim().is_empty() => s
                .split(',')
                .map(str::trim)
                .filter(|id| !id.is_empty() && allowed.contains(*id))
                .map(str::to_string)
                .collect(),
            _ => {
                let mut v: Vec<String> = allowed.iter().cloned().collect();
                v.sort();
                v
            }
        };

        if requested.is_empty() {
            return json!({ "configured": true, "error": Value::Null, "entities": [] });
        }

        let (map, error) = self
            .read_states_cached(&base_url, &token, &allowed, false)
            .await;
        let entities: Vec<HaEntity> = requested
            .into_iter()
            .map(|id| {
                map.get(&id).cloned().unwrap_or_else(|| HaEntity {
                    id: id.clone(),
                    state: "unknown".to_string(),
                    name: id,
                    unit: None,
                    device_class: None,
                    icon: None,
                    changed: 0,
                })
            })
            .collect();

        json!({
            "configured": true,
            "error": error,
            "entities": entities,
        })
    }

    /// `POST /api/ha/toggle/{id}` (`HomeAssistant.cs`).
    pub async fn toggle(&self, id: &str) -> Result<(), String> {
        let (live, _) = self.cfg.get_cached();
        let (_, controlled) = widget_entity_permissions(&live);
        if !controlled.contains(id) {
            return Err(
                "switching this entity is not allowed in the widget's settings".to_string(),
            );
        }
        let (url_opt, token_opt) = read_ha_config(&live);
        let (Some(raw_url), Some(token)) = (url_opt, token_opt) else {
            return Err(SETUP_ERR.to_string());
        };
        let Some(base_url) = validate_ha_base(&raw_url) else {
            return Err(SETUP_ERR.to_string());
        };
        let domain = id.split('.').next().unwrap_or("");
        if !is_switchable_domain(domain) {
            return Err(format!("{domain} entities cannot be switched"));
        }

        let (svc_domain, service) = match domain {
            "light" | "switch" | "fan" | "input_boolean" | "automation" | "siren"
            | "humidifier" | "group" => ("homeassistant", "toggle"),
            "cover" => ("cover", "toggle"),
            "media_player" => ("media_player", "media_play_pause"),
            "scene" => ("scene", "turn_on"),
            "script" => ("script", "turn_on"),
            "button" => ("button", "press"),
            "input_button" => ("input_button", "press"),
            "lock" | "vacuum" => {
                let mut one = HashSet::new();
                one.insert(id.to_string());
                let (map, err) = self.read_states_cached(&base_url, &token, &one, true).await;
                if let Some(e) = err {
                    return Err(e);
                }
                let st = map.get(id).map(|e| e.state.as_str()).unwrap_or("").trim();
                if st.is_empty() || st == "unavailable" || st == "unknown" {
                    return Err("Home Assistant does not report this entity's state".to_string());
                }
                // Re-check settings & control permission after awaiting state fetch
                let (now_live, _) = self.cfg.get_cached();
                let (_, now_ctrl) = widget_entity_permissions(&now_live);
                if !now_ctrl.contains(id) {
                    return Err(
                        "switching this entity is not allowed in the widget's settings".to_string(),
                    );
                }
                let (now_u, now_t) = read_ha_config(&now_live);
                if now_u.as_deref() != Some(raw_url.as_str())
                    || now_t.as_deref() != Some(token.as_str())
                {
                    return Err("Home Assistant settings changed; try again".to_string());
                }
                if domain == "lock" {
                    if st == "locked" {
                        ("lock", "unlock")
                    } else {
                        ("lock", "lock")
                    }
                } else if st == "cleaning" {
                    ("vacuum", "return_to_base")
                } else {
                    ("vacuum", "start")
                }
            }
            _ => return Err(format!("{domain} entities cannot be switched")),
        };

        let u_s = base_url.clone();
        let t_s = token.clone();
        let id_s = id.to_string();
        let res = tokio::task::spawn_blocking(move || {
            post_service_sync(&u_s, &t_s, svc_domain, service, &id_s)
        })
        .await
        .unwrap_or_else(|_| Err("Home Assistant did not answer".to_string()));
        self.invalidate_states().await;
        res
    }

    /// Used by `ChargeGuard` to switch a Home Assistant entity on or off.
    pub async fn switch_entity(
        &self,
        entity: &str,
        on: bool,
        raw_url: Option<&str>,
        raw_token: Option<&str>,
    ) -> SwitchOutcome {
        let ent = entity.trim();
        if ent.is_empty() {
            return SwitchOutcome {
                submitted: false,
                error: Some("no Home Assistant switch set".to_string()),
            };
        }
        if !ent.contains('.') {
            return SwitchOutcome {
                submitted: false,
                error: Some("not an entity id".to_string()),
            };
        }
        let Some(base_url) = raw_url.and_then(validate_ha_base) else {
            return SwitchOutcome {
                submitted: false,
                error: Some(
                    "Home Assistant address must be an absolute HTTP or HTTPS URL".to_string(),
                ),
            };
        };
        let Some(token) = raw_token.map(str::trim).filter(|s| !s.is_empty()) else {
            return SwitchOutcome {
                submitted: false,
                error: Some(SETUP_ERR.to_string()),
            };
        };

        let service = if on { "turn_on" } else { "turn_off" };
        let u_s = base_url.clone();
        let t_s = token.to_string();
        let e_s = ent.to_string();
        let res = tokio::task::spawn_blocking(move || {
            post_service_sync(&u_s, &t_s, "homeassistant", service, &e_s)
        })
        .await
        .unwrap_or_else(|_| Err("Home Assistant did not answer".to_string()));
        self.invalidate_states().await;
        match res {
            Ok(()) => SwitchOutcome {
                submitted: true,
                error: None,
            },
            Err(err) => SwitchOutcome {
                submitted: true,
                error: Some(err),
            },
        }
    }

    /// `GET /api/ha/entities` (local-only).
    pub async fn entities(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let (url_opt, token_opt) = read_ha_config(&live);
        let (Some(raw_url), Some(token)) = (url_opt, token_opt) else {
            return json!({ "configured": false, "error": SETUP_ERR, "entities": [] });
        };
        let Some(base_url) = validate_ha_base(&raw_url) else {
            return json!({ "configured": false, "error": SETUP_ERR, "entities": [] });
        };

        let res = tokio::task::spawn_blocking(move || fetch_all_states_sync(&base_url, &token))
            .await
            .unwrap_or_else(|_| Err("Home Assistant did not answer".to_string()));
        match res {
            Ok(all) => {
                let mut list: Vec<HaEntitySummary> = all
                    .into_iter()
                    .map(|e| {
                        let domain = e.id.split('.').next().unwrap_or("");
                        let switchable = is_switchable_domain(domain);
                        HaEntitySummary {
                            id: e.id,
                            name: e.name,
                            switchable,
                        }
                    })
                    .collect();
                list.sort_by(|a, b| a.id.cmp(&b.id));
                json!({ "configured": true, "error": Value::Null, "entities": list })
            }
            Err(err) => json!({ "configured": true, "error": err, "entities": [] }),
        }
    }

    /// Resolves `.local` HA host to non-loopback IPv4 alternative URLs (`HaAddress.Alternatives`).
    pub async fn alternatives(&self, raw_url: &str) -> Vec<String> {
        let s = raw_url.trim();
        let trailing = s.ends_with('/');
        let Ok(u) = Url::parse(s) else {
            return Vec::new();
        };
        if u.scheme() != "http" && u.scheme() != "https" {
            return Vec::new();
        }
        let Some(host) = u.host_str() else {
            return Vec::new();
        };
        if !host.to_ascii_lowercase().ends_with(".local") {
            return Vec::new();
        }
        let key = host.to_ascii_lowercase();
        let now = Instant::now();
        {
            let g = self.alt_cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ent) = g.get(&key) {
                let ttl = if ent.ips.is_empty() {
                    ALT_TTL_MISS
                } else {
                    ALT_TTL_HIT
                };
                if now.saturating_duration_since(ent.at) < ttl {
                    return rewrite_alt_urls(&u, &ent.ips, trailing);
                }
            }
        }

        let port = u.port_or_known_default().unwrap_or(80);
        let lookup =
            tokio::time::timeout(ALT_DNS_TIMEOUT, tokio::net::lookup_host((host, port))).await;
        let mut found_ips: Vec<String> = Vec::new();
        if let Ok(Ok(addrs)) = lookup {
            for sa in addrs {
                if let IpAddr::V4(v4) = sa.ip()
                    && !v4.is_loopback()
                {
                    let ip_s = v4.to_string();
                    if !found_ips.contains(&ip_s) {
                        found_ips.push(ip_s);
                    }
                }
            }
        }

        let ips = {
            const MAX_ALT_CACHE: usize = 64;
            let mut g = self.alt_cache.lock().unwrap_or_else(|e| e.into_inner());
            if g.len() >= MAX_ALT_CACHE && !g.contains_key(&key) {
                g.retain(|_, ent| {
                    let ttl = if ent.ips.is_empty() {
                        ALT_TTL_MISS
                    } else {
                        ALT_KEEP_FOUND
                    };
                    now.saturating_duration_since(ent.at) < ttl
                });
                if g.len() >= MAX_ALT_CACHE
                    && let Some(oldest) = g.iter().min_by_key(|(_, v)| v.at).map(|(k, _)| k.clone())
                {
                    g.remove(&oldest);
                }
            }
            if !found_ips.is_empty() {
                g.insert(
                    key,
                    AltCacheEntry {
                        at: now,
                        ips: found_ips.clone(),
                        found_at: Some(now),
                    },
                );
                found_ips
            } else if let Some(prev) = g.get_mut(&key)
                && !prev.ips.is_empty()
                && prev
                    .found_at
                    .is_some_and(|fa| now.saturating_duration_since(fa) < ALT_KEEP_FOUND)
            {
                // Keep last-found IPs for up to 6h, re-probing after 1 min
                prev.at = now.checked_sub(Duration::from_secs(9 * 60)).unwrap_or(now);
                prev.ips.clone()
            } else {
                g.insert(
                    key,
                    AltCacheEntry {
                        at: now,
                        ips: Vec::new(),
                        found_at: None,
                    },
                );
                Vec::new()
            }
        };
        rewrite_alt_urls(&u, &ips, trailing)
    }

    /// `GET /api/ha/dashboards` (local-only, WebSocket `/api/websocket`).
    pub async fn dashboards(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let (url_opt, token_opt) = read_ha_config(&live);
        let (Some(raw_url), Some(token)) = (url_opt, token_opt) else {
            return json!({ "configured": false, "error": SETUP_ERR, "views": [] });
        };
        let Some(base_url) = validate_ha_base(&raw_url) else {
            return json!({ "configured": false, "error": SETUP_ERR, "views": [] });
        };

        let phone_url = ha_url_for_phone(Some(&raw_url));
        let alts = self.alternatives(&raw_url).await;

        match tokio::time::timeout(WS_TIMEOUT, fetch_dashboards_ws(&base_url, &token)).await {
            Ok(Ok((views, problem))) => json!({
                "configured": true,
                "error": problem,
                "phoneUrl": phone_url,
                "alternatives": alts,
                "views": views,
            }),
            Ok(Err(err)) => json!({
                "configured": true,
                "error": err,
                "phoneUrl": phone_url,
                "alternatives": alts,
                "views": [],
            }),
            Err(_) => json!({
                "configured": true,
                "error": "Home Assistant did not answer",
                "phoneUrl": phone_url,
                "alternatives": alts,
                "views": [],
            }),
        }
    }

    /// `POST /api/ha/test` (local-only).
    pub async fn test(&self, raw_url: Option<&str>, raw_token: Option<&str>) -> Value {
        let Some(base_url) = raw_url.and_then(validate_ha_base) else {
            return json!({ "result": "Home Assistant address must be an absolute HTTP or HTTPS URL" });
        };
        let token = raw_token.unwrap_or("").trim().to_string();
        let result = tokio::task::spawn_blocking(move || {
            let url = format!("{base_url}/api/");
            let auth = format!("Bearer {token}");
            let headers = [("Authorization", auth.as_str())];
            let mut opts = CurlOptions::get(&url);
            opts.headers = &headers;
            opts.user_agent = PHONEBOX_UA;
            opts.timeout = REST_TIMEOUT;
            opts.connect_timeout = REST_TIMEOUT;
            opts.max_body_bytes = 256 * 1024;
            match curl_fetch(&opts) {
                Ok(resp) if (200..300).contains(&resp.status) => "Connected".to_string(),
                Ok(resp) if resp.status == 401 => "The token was rejected".to_string(),
                Ok(resp) => format!("Home Assistant answered {}", resp.status),
                Err(FetchError::Timeout) => "No answer (check the address)".to_string(),
                Err(e) => e.to_string(),
            }
        })
        .await
        .unwrap_or_else(|_| "No answer (check the address)".to_string());
        json!({ "result": result })
    }

    /// `POST /api/conversation/process?widget=...` (LAN/USB allowed).
    pub async fn conversation_process(
        &self,
        device_id: Option<&str>,
        widget: Option<&str>,
        raw_text: Option<&str>,
    ) -> Result<String, (u16, &'static str, &'static str)> {
        let (live, _) = self.cfg.get_cached();
        let Some(opts) = find_panel_widget_options(&live, device_id, widget, "ha-voice") else {
            return Err((
                403,
                "widgetDisabled",
                "the Home Assistant voice widget is not enabled",
            ));
        };
        if opts.get("control").and_then(Value::as_bool) != Some(true) {
            return Err((403, "widgetDisabled", "voice control is turned off"));
        }

        let normalized = normalize_voice_text(raw_text.unwrap_or(""));
        if normalized.is_empty() {
            return Err((400, "nothingRecognized", "nothing was recognized"));
        }
        if normalized.chars().count() > VOICE_MAX_TEXT_CHARS {
            return Err((413, "textTooLong", "the text is too long"));
        }

        let (url_opt, token_opt) = read_ha_config(&live);
        let (Some(raw_url), Some(token)) = (url_opt, token_opt) else {
            return Err((400, "setupRequired", SETUP_ERR));
        };
        let Some(base_url) = validate_ha_base(&raw_url) else {
            return Err((400, "setupRequired", SETUP_ERR));
        };

        let mut payload = json!({ "text": normalized });
        if let Some(lang) = opts
            .get("language")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|l| !l.is_empty() && l.chars().count() <= 20)
        {
            payload["language"] = json!(lang);
        }

        let body_bytes = payload.to_string().into_bytes();
        let res = tokio::time::timeout(
            VOICE_TIMEOUT,
            tokio::task::spawn_blocking(move || {
                let url = format!("{base_url}/api/conversation/process");
                let auth = format!("Bearer {token}");
                let headers = [
                    ("Authorization", auth.as_str()),
                    ("Content-Type", "application/json"),
                ];
                let mut curl = CurlOptions::get(&url);
                curl.method = "POST";
                curl.headers = &headers;
                curl.body = Some(&body_bytes);
                curl.user_agent = PHONEBOX_UA;
                curl.timeout = VOICE_TIMEOUT;
                curl.connect_timeout = REST_TIMEOUT;
                curl.max_body_bytes = VOICE_MAX_RESPONSE_BYTES;
                curl.allow_redirects = None;
                curl_fetch(&curl)
            }),
        )
        .await;

        let resp = match res {
            Err(_) => return Err((504, "timeout", "Home Assistant did not answer")),
            Ok(Err(_)) => return Err((502, "didNotAnswer", "Home Assistant did not answer")),
            Ok(Ok(Err(FetchError::Timeout))) => {
                return Err((504, "timeout", "Home Assistant did not answer"));
            }
            Ok(Ok(Err(FetchError::TooLarge))) => {
                return Err((
                    502,
                    "responseTooLarge",
                    "Home Assistant returned too much text",
                ));
            }
            Ok(Ok(Err(_))) => return Err((502, "didNotAnswer", "Home Assistant did not answer")),
            Ok(Ok(Ok(r))) => r,
        };

        if !(200..300).contains(&resp.status) {
            return Err((502, "upstream", "Home Assistant did not answer"));
        }
        let val: Value = serde_json::from_slice(&resp.body).map_err(|_| {
            (
                502,
                "unreadable",
                "Home Assistant returned an unreadable answer",
            )
        })?;
        let speech = val
            .get("response")
            .and_then(|r| r.get("speech"))
            .and_then(|s| s.get("plain"))
            .and_then(|p| p.get("speech"))
            .and_then(Value::as_str)
            .map(normalize_voice_text)
            .unwrap_or_default();
        if speech.is_empty() {
            return Err((502, "noReply", "Home Assistant returned no spoken reply"));
        }
        Ok(speech.chars().take(VOICE_MAX_REPLY_CHARS).collect())
    }
}

fn normalize_voice_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.chars() {
        if ch.is_control() || ch.is_whitespace() || ch == '\u{2028}' || ch == '\u{2029}' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

fn rewrite_alt_urls(base: &Url, ips: &[String], trailing: bool) -> Vec<String> {
    let mut out = Vec::with_capacity(ips.len());
    for ip in ips {
        let mut u = base.clone();
        if u.set_host(Some(ip)).is_ok() {
            let _ = u.set_username("");
            let _ = u.set_password(None);
            let mut s = u.to_string();
            if !trailing && s.ends_with('/') && u.path() == "/" {
                s.pop();
            } else if trailing && !s.ends_with('/') {
                s.push('/');
            }
            out.push(s);
        }
    }
    out
}

async fn fetch_dashboards_ws(
    base_url: &str,
    token: &str,
) -> Result<(Vec<HaDashboardView>, Option<String>), String> {
    let parsed = Url::parse(base_url).map_err(|_| SETUP_ERR.to_string())?;
    let is_tls = parsed.scheme() == "https";
    let ws_scheme = if is_tls { "wss" } else { "ws" };
    let host = parsed
        .host_str()
        .ok_or_else(|| SETUP_ERR.to_string())?
        .to_string();
    let port = parsed
        .port_or_known_default()
        .unwrap_or(if is_tls { 443 } else { 80 });
    let base_path = parsed.path().trim_end_matches('/');
    let ws_url = format!("{ws_scheme}://{host}:{port}{base_path}/api/websocket");

    let tcp = TcpStream::connect((host.as_str(), port))
        .await
        .map_err(|e| e.to_string())?;
    let _ = tcp.set_nodelay(true);
    let mut ws_cfg = WebSocketConfig::default();
    ws_cfg.max_message_size = Some(WS_MAX_BYTES);
    ws_cfg.max_frame_size = Some(WS_MAX_BYTES);

    let req = ws_url.into_client_request().map_err(|e| e.to_string())?;

    if is_tls {
        let connector = system_tls_connector_async().await?;
        let sni = rustls::pki_types::ServerName::try_from(host).map_err(|e| e.to_string())?;
        let tls = connector
            .connect(sni, tcp)
            .await
            .map_err(|e| e.to_string())?;
        let (ws, _) = tokio_tungstenite::client_async_with_config(req, tls, Some(ws_cfg))
            .await
            .map_err(|e| e.to_string())?;
        drive_ha_dashboards(ws, token).await
    } else {
        let (ws, _) = tokio_tungstenite::client_async_with_config(req, tcp, Some(ws_cfg))
            .await
            .map_err(|e| e.to_string())?;
        drive_ha_dashboards(ws, token).await
    }
}

async fn read_ws_json<S>(ws: &mut S) -> Result<Value, String>
where
    S: StreamExt<Item = Result<WsMessage, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    while let Some(item) = ws.next().await {
        match item {
            Ok(WsMessage::Text(txt)) => {
                if txt.len() > WS_MAX_BYTES {
                    return Err("Home Assistant sent too much".to_string());
                }
                return serde_json::from_str(&txt).map_err(|e| e.to_string());
            }
            Ok(WsMessage::Close(_)) => {
                return Err("Home Assistant closed the connection".to_string());
            }
            Ok(WsMessage::Ping(_)) | Ok(WsMessage::Pong(_)) => continue,
            Ok(WsMessage::Binary(_)) => continue,
            Ok(_) => continue,
            Err(e) => {
                let s = e.to_string();
                if s.to_ascii_lowercase().contains("too long")
                    || s.to_ascii_lowercase().contains("capacity")
                {
                    return Err("Home Assistant sent too much".to_string());
                }
                return Err(s);
            }
        }
    }
    Err("Home Assistant closed the connection".to_string())
}

async fn drive_ha_dashboards<S>(
    mut ws: S,
    token: &str,
) -> Result<(Vec<HaDashboardView>, Option<String>), String>
where
    S: StreamExt<Item = Result<WsMessage, tokio_tungstenite::tungstenite::Error>>
        + SinkExt<WsMessage, Error = tokio_tungstenite::tungstenite::Error>
        + Unpin,
{
    // 1) Auth handshake
    let first = read_ws_json(&mut ws).await?;
    if first.get("type").and_then(Value::as_str) == Some("auth_required") {
        ws.send(WsMessage::Text(
            json!({ "type": "auth", "access_token": token })
                .to_string()
                .into(),
        ))
        .await
        .map_err(|e| e.to_string())?;
        let auth_res = read_ws_json(&mut ws).await?;
        if auth_res.get("type").and_then(Value::as_str) != Some("auth_ok") {
            return Err("The token was rejected".to_string());
        }
    } else if first.get("type").and_then(Value::as_str) != Some("auth_ok") {
        return Err("The token was rejected".to_string());
    }

    // 2) List dashboards
    let mut seq = 1u64;
    let mut dashboards: Vec<(Option<String>, String)> = vec![(None, "Overview".to_string())];
    let mut problem: Option<String> = None;

    ws.send(WsMessage::Text(
        json!({ "id": seq, "type": "lovelace/dashboards/list" })
            .to_string()
            .into(),
    ))
    .await
    .map_err(|e| e.to_string())?;
    let list_msg = read_ws_json(&mut ws).await?;
    if list_msg.get("success").and_then(Value::as_bool) == Some(true) {
        if let Some(arr) = list_msg.get("result").and_then(Value::as_array) {
            for item in arr {
                let Some(up) = item
                    .get("url_path")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                let title = item
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(up)
                    .to_string();
                if up == "lovelace" {
                    dashboards[0].1 = title;
                } else {
                    dashboards.push((Some(up.to_string()), title));
                }
            }
        }
    } else {
        let msg = list_msg
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        problem = Some(format!("Home Assistant did not list its dashboards: {msg}"));
    }

    // 3) Fetch lovelace/config per dashboard
    let mut views = Vec::new();
    for (path_opt, name) in dashboards {
        seq += 1;
        let root = path_opt.as_deref().unwrap_or("lovelace");
        let mut req = json!({ "id": seq, "type": "lovelace/config" });
        if let Some(ref p) = path_opt {
            req["url_path"] = json!(p);
        }
        ws.send(WsMessage::Text(req.to_string().into()))
            .await
            .map_err(|e| e.to_string())?;
        let cfg_msg = read_ws_json(&mut ws).await?;
        if cfg_msg.get("success").and_then(Value::as_bool) != Some(true) {
            let code = cfg_msg
                .get("error")
                .and_then(|e| e.get("code"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if code != "config_not_found" && problem.is_none() {
                let msg = cfg_msg
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error");
                problem = Some(format!(
                    "Home Assistant did not give the views of {name}: {msg}"
                ));
            }
            continue;
        }
        let view_arr = cfg_msg
            .get("result")
            .and_then(|r| r.get("views"))
            .and_then(Value::as_array);
        let mut added = 0usize;
        if let Some(arr) = view_arr {
            for (idx, v) in arr.iter().enumerate() {
                let key = v
                    .get("path")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| idx.to_string());
                let title = v
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&key);
                views.push(HaDashboardView {
                    path: format!("{root}/{key}"),
                    name: format!("{name} › {title}"),
                });
                added += 1;
            }
        }
        if added == 0 {
            views.push(HaDashboardView {
                path: root.to_string(),
                name,
            });
        }
    }

    let _ = tokio::time::timeout(WS_CLOSE_TIMEOUT, ws.close()).await;
    Ok((views, problem))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_ha_widget_allowlists_and_for_phone_urls() {
        let cfg = serde_json::from_value::<serde_json::Map<String, Value>>(json!({
            "pages": [{
                "id": "p1",
                "enabled": true,
                "widgets": [
                    {
                        "id": "w1",
                        "type": "ha",
                        "options": {
                            "control": false,
                            "items": [
                                {"id": "light.desk", "control": true},
                                {"id": "sensor.temp"},
                                {"id": "bad_no_dot"}
                            ],
                            "entities": "switch.ignored_because_items_present"
                        }
                    },
                    {
                        "id": "w2",
                        "type": "ha",
                        "options": {
                            "control": true,
                            "entities": "switch.lamp, fan.room"
                        }
                    }
                ]
            }]
        }))
        .unwrap();
        let (allowed, ctrl) = widget_entity_permissions(&cfg);
        assert!(allowed.contains("light.desk"));
        assert!(allowed.contains("sensor.temp"));
        assert!(!allowed.contains("switch.ignored_because_items_present"));
        assert!(allowed.contains("switch.lamp"));
        assert!(ctrl.contains("light.desk"));
        assert!(!ctrl.contains("sensor.temp"));
        assert!(ctrl.contains("switch.lamp"));
        assert!(ctrl.contains("fan.room"));

        assert_eq!(
            ha_url_for_phone(Some("http://user:pass@ha.local:8123")).as_deref(),
            Some("http://ha.local:8123")
        );
        assert_eq!(
            ha_url_for_phone(Some("https://ha.local:8123/")).as_deref(),
            Some("https://ha.local:8123/")
        );
        assert_eq!(
            normalize_voice_text("  turn\non\u{2028}lights  "),
            "turn on lights"
        );
    }
}
