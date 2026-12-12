//! Website uptime & content monitor (`agent/PhoneBox.Agent/WebsiteConfig.cs` + `WebsiteMonitor.cs`).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use encoding_rs::Encoding;
use pb_ai::time_util::now_epoch_ms;
use pb_config::ConfigStore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use subtle::ConstantTimeEq;
use url::Url;

use crate::net::{CurlOptions, FetchError, PHONEBOX_UA, curl_fetch, inspect_tls_cert_sha256};

const MAX_SITES: usize = 8;
const MAX_BODY_BYTES: usize = 65_536;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const CHECK_LIMIT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebsiteSite {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub expect_status: Option<u16>,
    #[serde(default)]
    pub contains: Option<String>,
    #[serde(default)]
    pub fingerprint: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteStatus {
    pub id: String,
    pub name: String,
    pub state: String,
    pub code: Option<u16>,
    pub ms: Option<i64>,
    pub error_kind: Option<String>,
    pub checked: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebsitesSnapshot {
    pub enabled: bool,
    pub sites: Vec<SiteStatus>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebsiteTestResult {
    pub ok: bool,
    pub code: Option<u16>,
    pub ms: Option<i64>,
    pub error_kind: Option<String>,
    pub fingerprint: Option<String>,
}

/// Cleans a SHA-256 certificate fingerprint (`MqttConfig.CleanFingerprint`).
/// Returns `Ok(None)` if empty, `Ok(Some(64 lowercase hex))` if valid, `Err(())` if malformed.
fn clean_fingerprint(raw: Option<&str>) -> Result<Option<String>, ()> {
    let Some(s) = raw else { return Ok(None) };
    let cleaned: String = s
        .chars()
        .filter(|&c| !matches!(c, ':' | ' ' | '-' | '\t' | '\r' | '\n'))
        .collect::<String>()
        .to_ascii_lowercase();
    if cleaned.is_empty() {
        return Ok(None);
    }
    if cleaned.len() == 64 && cleaned.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(Some(cleaned))
    } else {
        Err(())
    }
}

pub fn validate_site_url(raw: &str) -> Option<Url> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 2048 || s.chars().any(char::is_control) {
        return None;
    }
    let u = Url::parse(s).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    if u.host_str().is_none() || !u.username().is_empty() || u.password().is_some() {
        return None;
    }
    Some(u)
}

/// Exact port of `WebsiteConfig.Invalid` for `PUT /api/settings` validation.
pub fn validate_websites_settings(cfg: &serde_json::Map<String, Value>) -> Option<&'static str> {
    let arr = cfg.get("websites")?.get("sites")?.as_array()?;
    for row in arr {
        let Some(obj) = row.as_object() else {
            continue;
        };
        let url = obj.get("url").and_then(Value::as_str).unwrap_or("").trim();
        let name = obj.get("name").and_then(Value::as_str).unwrap_or("").trim();
        let fp = obj
            .get("fingerprint")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let contains = obj
            .get("contains")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let expect = obj.get("expectStatus").and_then(Value::as_u64);
        // Skip completely blank draft rows
        if url.is_empty()
            && name.is_empty()
            && fp.is_empty()
            && contains.is_empty()
            && expect.is_none()
        {
            continue;
        }
        if validate_site_url(url).is_none() {
            return Some("A site has no http or https address");
        }
        if !fp.is_empty() && clean_fingerprint(Some(fp)).is_err() {
            return Some("A site's pinned certificate is not a SHA-256 fingerprint");
        }
    }
    None
}

fn normalized_sites(cfg: &serde_json::Map<String, Value>) -> (bool, u64, Vec<WebsiteSite>) {
    let Some(w) = cfg.get("websites").and_then(Value::as_object) else {
        return (false, 60, Vec::new());
    };
    let enabled = w.get("enabled").and_then(Value::as_bool) == Some(true);
    let every_raw = w.get("everySec").and_then(Value::as_i64).unwrap_or(60);
    let every_sec = if every_raw <= 0 {
        60
    } else {
        every_raw.clamp(30, 3600) as u64
    };
    let mut used_ids = HashSet::new();
    let mut used_names = HashSet::new();
    let mut out = Vec::new();
    if let Some(arr) = w.get("sites").and_then(Value::as_array) {
        for item in arr {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let url = obj.get("url").and_then(Value::as_str).unwrap_or("").trim();
            if validate_site_url(url).is_none() {
                continue;
            }
            let fp = match clean_fingerprint(obj.get("fingerprint").and_then(Value::as_str)) {
                Ok(v) => v,
                Err(()) => continue,
            };
            let raw_name: String = obj
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .trim()
                .chars()
                .take(40)
                .collect();
            let base_name = if raw_name.is_empty() {
                "Website".to_string()
            } else {
                raw_name
            };
            let mut name = base_name.clone();
            let mut n = 2usize;
            while !used_names.insert(name.to_ascii_lowercase()) {
                name = format!("{base_name} {n}");
                n += 1;
            }
            let slug_stem = site_slug(&name);
            let saved_id = obj
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.starts_with(&slug_stem));
            let base_id = saved_id.unwrap_or(&slug_stem).to_string();
            let mut id = base_id.clone();
            let mut k = 2usize;
            while !used_ids.insert(id.clone()) {
                id = format!("{slug_stem}-{k}");
                k += 1;
            }
            let expect_status = obj
                .get("expectStatus")
                .and_then(Value::as_u64)
                .filter(|&c| (100..=599).contains(&c))
                .map(|c| c as u16);
            let contains: Option<String> = obj
                .get("contains")
                .and_then(Value::as_str)
                .map(|s| {
                    s.chars()
                        .filter(|c| !c.is_control())
                        .collect::<String>()
                        .trim()
                        .chars()
                        .take(100)
                        .collect::<String>()
                })
                .filter(|s| !s.is_empty());

            out.push(WebsiteSite {
                id,
                name,
                url: url.to_string(),
                expect_status,
                contains,
                fingerprint: fp,
            });
            if out.len() >= MAX_SITES {
                break;
            }
        }
    }
    (enabled, every_sec, out)
}

fn site_slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "site".to_string()
    } else {
        out
    }
}

fn sites_in_use(cfg: &serde_json::Map<String, Value>, sites: &[WebsiteSite]) -> HashSet<String> {
    let mut wanted = HashSet::new();
    let pick_list = |tokens: Vec<&str>, target: &mut HashSet<String>| {
        if tokens.is_empty() {
            for s in sites {
                target.insert(s.id.clone());
            }
            return;
        }
        for tok in tokens {
            if let Some(s) = sites
                .iter()
                .find(|s| s.id.eq_ignore_ascii_case(tok))
                .or_else(|| sites.iter().find(|s| s.name.eq_ignore_ascii_case(tok)))
            {
                target.insert(s.id.clone());
            }
        }
    };

    for w in pb_ai::http_client::enabled_widgets(cfg) {
        if w.wtype == "websites" {
            let raw = w.opt_str("sites").unwrap_or("");
            let toks: Vec<&str> = raw
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            pick_list(toks, &mut wanted);
        }
    }
    if let Some(rules) = cfg.get("rules").and_then(Value::as_array) {
        for r in rules {
            if r.get("enabled").and_then(Value::as_bool) != Some(false)
                && r.get("when").and_then(Value::as_str) == Some("website-down")
            {
                let raw = r.get("match").and_then(Value::as_str).unwrap_or("");
                let toks: Vec<&str> = raw
                    .split('|')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                pick_list(toks, &mut wanted);
            }
        }
    }
    wanted
}

struct WorkerSlot {
    sig: String,
    cancel: tokio::sync::watch::Sender<bool>,
    status: Option<SiteStatus>,
}

pub struct WebsiteMonitor {
    cfg: Arc<ConfigStore>,
    workers: Arc<Mutex<HashMap<String, WorkerSlot>>>,
}

impl WebsiteMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            workers: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn snapshot(&self) -> WebsitesSnapshot {
        let (live, _) = self.cfg.get_cached();
        let (enabled, every_sec, sites) = normalized_sites(&live);
        let in_use = if enabled {
            sites_in_use(&live, &sites)
        } else {
            HashSet::new()
        };
        let g = self.workers.lock().unwrap_or_else(|e| e.into_inner());
        let rows = sites
            .iter()
            .map(|s| {
                if !enabled || !in_use.contains(&s.id) {
                    return SiteStatus {
                        id: s.id.clone(),
                        name: s.name.clone(),
                        state: "off".to_string(),
                        code: None,
                        ms: None,
                        error_kind: None,
                        checked: None,
                    };
                }
                let sig = site_signature(s, every_sec);
                if let Some(slot) = g.get(&s.id)
                    && slot.sig == sig
                    && let Some(ref st) = slot.status
                {
                    return SiteStatus {
                        id: s.id.clone(),
                        name: s.name.clone(),
                        state: st.state.clone(),
                        code: st.code,
                        ms: st.ms,
                        error_kind: st.error_kind.clone(),
                        checked: st.checked,
                    };
                }
                SiteStatus {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    state: "checking".to_string(),
                    code: None,
                    ms: None,
                    error_kind: None,
                    checked: None,
                }
            })
            .collect();
        WebsitesSnapshot {
            enabled,
            sites: rows,
        }
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: tokio::sync::watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let mut cfg_wake = crate::ConfigWake::new(Arc::clone(&me.cfg));
            loop {
                if *shutdown.borrow() {
                    let mut g = me.workers.lock().unwrap_or_else(|e| e.into_inner());
                    for (_, slot) in g.drain() {
                        let _ = slot.cancel.send(true);
                    }
                    break;
                }
                cfg_wake.mark();
                me.reconcile();
                if !cfg_wake.wait(&mut shutdown).await {
                    let mut g = me.workers.lock().unwrap_or_else(|e| e.into_inner());
                    for (_, slot) in g.drain() {
                        let _ = slot.cancel.send(true);
                    }
                    break;
                }
            }
        });
    }

    fn reconcile(&self) {
        let (live, _) = self.cfg.get_cached();
        let (enabled, every_sec, sites) = normalized_sites(&live);
        let in_use = if enabled {
            sites_in_use(&live, &sites)
        } else {
            HashSet::new()
        };

        let mut g = self.workers.lock().unwrap_or_else(|e| e.into_inner());
        let active_map: HashMap<String, (&WebsiteSite, String)> = sites
            .iter()
            .filter(|s| enabled && in_use.contains(&s.id))
            .map(|s| (s.id.clone(), (s, site_signature(s, every_sec))))
            .collect();

        // Cancel removed or changed workers
        let to_remove: Vec<String> = g
            .iter()
            .filter(|(id, slot)| active_map.get(*id).is_none_or(|(_, sig)| sig != &slot.sig))
            .map(|(id, _)| id.clone())
            .collect();
        for id in to_remove {
            if let Some(slot) = g.remove(&id) {
                let _ = slot.cancel.send(true);
            }
        }

        // Start new workers
        for (id, (site, sig)) in active_map {
            if g.contains_key(&id) {
                continue;
            }
            let (tx, mut rx) = tokio::sync::watch::channel(false);
            g.insert(
                id.clone(),
                WorkerSlot {
                    sig: sig.clone(),
                    cancel: tx,
                    status: None,
                },
            );
            let workers = Arc::clone(&self.workers);
            let site_owned = site.clone();
            let sig_owned = sig;
            tokio::spawn(async move {
                loop {
                    if *rx.borrow() {
                        break;
                    }
                    let s_clone = site_owned.clone();
                    let res =
                        tokio::task::spawn_blocking(move || check_site_blocking(&s_clone, false))
                            .await
                            .unwrap_or(WebsiteTestResult {
                                ok: false,
                                code: None,
                                ms: None,
                                error_kind: Some("other".to_string()),
                                fingerprint: None,
                            });
                    if *rx.borrow() {
                        break;
                    }
                    let st = SiteStatus {
                        id: site_owned.id.clone(),
                        name: site_owned.name.clone(),
                        state: if res.ok { "up" } else { "down" }.to_string(),
                        code: res.code,
                        ms: res.ms,
                        error_kind: res.error_kind,
                        checked: Some(now_epoch_ms()),
                    };
                    {
                        let mut wg = workers.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(slot) = wg.get_mut(&site_owned.id)
                            && slot.sig == sig_owned
                        {
                            slot.status = Some(st);
                        }
                    }
                    tokio::select! {
                        _ = rx.changed() => {
                            if *rx.borrow() { break; }
                        }
                        _ = tokio::time::sleep(Duration::from_secs(every_sec)) => {}
                    }
                }
            });
        }
    }

    /// `POST /api/websites/test` (local-only).
    pub async fn test_site(raw: Option<WebsiteSite>) -> WebsiteTestResult {
        let Some(mut site) = raw else {
            return config_error();
        };
        if validate_site_url(&site.url).is_none() {
            return config_error();
        }
        site.url = site.url.trim().to_string();
        match clean_fingerprint(site.fingerprint.as_deref()) {
            Ok(fp) => site.fingerprint = fp,
            Err(()) => return config_error(),
        }
        if let Some(code) = site.expect_status
            && !(100..=599).contains(&code)
        {
            site.expect_status = None;
        }
        site.contains = site
            .contains
            .map(|s| {
                s.chars()
                    .filter(|c| !c.is_control())
                    .collect::<String>()
                    .trim()
                    .chars()
                    .take(100)
                    .collect::<String>()
            })
            .filter(|s| !s.is_empty());

        tokio::task::spawn_blocking(move || check_site_blocking(&site, true))
            .await
            .unwrap_or(WebsiteTestResult {
                ok: false,
                code: None,
                ms: None,
                error_kind: Some("other".to_string()),
                fingerprint: None,
            })
    }
}

fn config_error() -> WebsiteTestResult {
    WebsiteTestResult {
        ok: false,
        code: None,
        ms: None,
        error_kind: Some("config".to_string()),
        fingerprint: None,
    }
}

fn site_signature(s: &WebsiteSite, every_sec: u64) -> String {
    json!([s.url, s.expect_status, s.contains, s.fingerprint, every_sec]).to_string()
}

fn check_site_blocking(site: &WebsiteSite, capture_fp: bool) -> WebsiteTestResult {
    let started = Instant::now();
    let Some(parsed) = validate_site_url(&site.url) else {
        return config_error();
    };
    let is_https = parsed.scheme().eq_ignore_ascii_case("https");
    let host = parsed.host_str().unwrap_or("");
    let port = parsed
        .port_or_known_default()
        .unwrap_or(if is_https { 443 } else { 80 });

    let mut presented_fp: Option<String> = None;
    let mut use_insecure_after_pin = false;

    if is_https && (site.fingerprint.is_some() || capture_fp) {
        match inspect_tls_cert_sha256(host, port, CONNECT_TIMEOUT) {
            Ok(fp) => {
                if let Some(ref pinned) = site.fingerprint {
                    let matched: bool = fp.as_bytes().ct_eq(pinned.as_bytes()).into();
                    presented_fp = Some(fp);
                    if !matched {
                        return WebsiteTestResult {
                            ok: false,
                            code: None,
                            ms: Some(started.elapsed().as_millis() as i64),
                            error_kind: Some("tls".to_string()),
                            fingerprint: presented_fp,
                        };
                    }
                    // Pin verified cryptographically via rustls leaf DER SHA-256!
                    use_insecure_after_pin = true;
                } else {
                    presented_fp = Some(fp);
                }
            }
            Err(e) => {
                if site.fingerprint.is_some() {
                    return WebsiteTestResult {
                        ok: false,
                        code: None,
                        ms: Some(started.elapsed().as_millis() as i64),
                        error_kind: Some(error_kind_of(&e).to_string()),
                        fingerprint: None,
                    };
                }
            }
        }
    }

    let mut opts = CurlOptions::get(&site.url);
    opts.user_agent = PHONEBOX_UA;
    opts.timeout = CHECK_LIMIT;
    opts.connect_timeout = CONNECT_TIMEOUT;
    opts.max_body_bytes = MAX_BODY_BYTES;
    opts.allow_redirects = Some(3);
    opts.compressed = true;
    opts.insecure_tls = use_insecure_after_pin;
    opts.allow_body_truncation = true;

    let resp = match curl_fetch(&opts) {
        Ok(r) => r,
        Err(e) => {
            return WebsiteTestResult {
                ok: false,
                code: None,
                ms: Some(started.elapsed().as_millis() as i64),
                error_kind: Some(error_kind_of(&e).to_string()),
                fingerprint: presented_fp,
            };
        }
    };

    let ms = started.elapsed().as_millis() as i64;
    let status_ok = match site.expect_status {
        Some(expected) => resp.status == expected,
        None => (200..400).contains(&resp.status),
    };
    if !status_ok {
        return WebsiteTestResult {
            ok: false,
            code: Some(resp.status),
            ms: Some(ms),
            error_kind: Some("status".to_string()),
            fingerprint: presented_fp,
        };
    }

    if let Some(ref needle) = site.contains {
        let slice = &resp.body[..resp.body.len().min(MAX_BODY_BYTES)];
        let decoded = decode_with_charset(slice, resp.content_type());
        if !decoded
            .to_ascii_lowercase()
            .contains(&needle.to_ascii_lowercase())
            && !decoded.to_lowercase().contains(&needle.to_lowercase())
        {
            return WebsiteTestResult {
                ok: false,
                code: Some(resp.status),
                ms: Some(ms),
                error_kind: Some("word".to_string()),
                fingerprint: presented_fp,
            };
        }
    }

    WebsiteTestResult {
        ok: true,
        code: Some(resp.status),
        ms: Some(ms),
        error_kind: None,
        fingerprint: presented_fp,
    }
}

fn error_kind_of(e: &FetchError) -> &'static str {
    match e {
        FetchError::Dns(_) => "dns",
        FetchError::Refused(_) => "refused",
        FetchError::Timeout => "timeout",
        FetchError::Tls(_) => "tls",
        _ => "other",
    }
}

fn decode_with_charset(bytes: &[u8], content_type: Option<&str>) -> String {
    if let Some(ct) = content_type
        && let Some(pos) = ct.to_ascii_lowercase().find("charset=")
    {
        let label = ct[pos + 8..]
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"');
        if let Some(enc) = Encoding::for_label(label.as_bytes()) {
            let (s, _, _) = enc.decode(bytes);
            return s.into_owned();
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_website_config_and_fingerprints() {
        assert_eq!(clean_fingerprint(Some("")), Ok(None));
        let good_fp = "AA:BB:".repeat(10) + "CC:DD:EE:FF:00:11:22:33:44:55:66:77";
        assert_eq!(
            clean_fingerprint(Some(&good_fp)).unwrap().unwrap().len(),
            64
        );
        assert!(clean_fingerprint(Some("not-hex")).is_err());

        let bad_url_cfg = json!({
            "websites": { "sites": [{ "name": "Bad", "url": "ftp://example.com" }] }
        });
        assert_eq!(
            validate_websites_settings(bad_url_cfg.as_object().unwrap()),
            Some("A site has no http or https address")
        );

        let bad_fp_cfg = json!({
            "websites": { "sites": [{ "name": "Ok", "url": "https://example.com", "fingerprint": "1234" }] }
        });
        assert_eq!(
            validate_websites_settings(bad_fp_cfg.as_object().unwrap()),
            Some("A site's pinned certificate is not a SHA-256 fingerprint")
        );
    }
}
