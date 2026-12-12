//! Allowlisted, SSRF-safe HTTPS passthrough proxy for panel data widgets (`WidgetFeedProxy.cs`).

use std::time::Duration;

use url::Url;

use crate::net::{
    CurlOptions, FetchError, PHONEBOX_FEED_UA, curl_fetch, is_public_address, resolve_filtered,
};

const MAX_URL_LEN: usize = 2048;
const MAX_RESPONSE_BYTES: usize = 1_048_576; // 1 MiB
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const NORMAL_TIMEOUT: Duration = Duration::from_secs(10);
const SLOW_TIMEOUT: Duration = Duration::from_secs(15);

const ALLOWED_HOSTS: &[&str] = &[
    "api.open-meteo.com",
    "air-quality-api.open-meteo.com",
    "hacker-news.firebaseio.com",
    "api.frankfurter.dev",
    "api.coingecko.com",
    "www.cbr.ru",
    "api.bcra.gob.ar",
    "totoro.banrep.gov.co",
];

const SLOW_HOSTS: &[&str] = &[
    "www.cbr.ru",
    "api.bcra.gob.ar",
    "totoro.banrep.gov.co",
];

pub struct ProxyReply {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

/// Validates target URL against `WidgetFeedProxy.TryValidateTarget`.
pub fn validate_target(raw: Option<&str>) -> Option<Url> {
    let s = raw?.trim();
    if s.is_empty() || s.len() > MAX_URL_LEN {
        return None;
    }
    let parsed = Url::parse(s).ok()?;
    if !parsed.scheme().eq_ignore_ascii_case("https") {
        return None;
    }
    if parsed.port().is_some_and(|p| p != 443) {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    if !ALLOWED_HOSTS.iter().any(|h| *h == host) {
        return None;
    }
    Some(parsed)
}

/// Executes a validated `GET /api/proxy?url=...` request with DNS-pinned public IP check.
pub async fn fetch_proxy(raw_url: Option<&str>) -> Result<ProxyReply, (u16, Option<&'static str>)> {
    let Some(target) = validate_target(raw_url) else {
        return Err((400, Some("Disallowed or invalid feed URL")));
    };
    let host = target.host_str().unwrap_or_default().to_ascii_lowercase();
    let timeout = if SLOW_HOSTS.iter().any(|h| *h == host) {
        SLOW_TIMEOUT
    } else {
        NORMAL_TIMEOUT
    };
    let url_str = target.to_string();

    tokio::task::spawn_blocking(move || {
        let ips = resolve_filtered(&host, 443, is_public_address).map_err(|_| (502, None))?;
        let mut last_err = FetchError::Other("no addresses".into());
        for ip in ips {
            let mut opts = CurlOptions::get(&url_str);
            opts.user_agent = PHONEBOX_FEED_UA;
            opts.timeout = timeout;
            opts.connect_timeout = CONNECT_TIMEOUT;
            opts.max_body_bytes = MAX_RESPONSE_BYTES;
            opts.allow_redirects = None;
            opts.no_proxy = true;
            opts.compressed = true;
            opts.resolve_ip = Some((host.clone(), 443, ip));

            match curl_fetch(&opts) {
                Ok(resp) => {
                    if (300..400).contains(&resp.status) {
                        return Err((502, None));
                    }
                    let ct = resp
                        .content_type()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("application/json; charset=utf-8")
                        .to_string();
                    return Ok(ProxyReply {
                        status: resp.status,
                        content_type: ct,
                        body: resp.body,
                    });
                }
                Err(FetchError::Timeout) => return Err((504, None)),
                Err(FetchError::TooLarge) => return Err((502, None)),
                Err(e) => last_err = e,
            }
        }
        let _ = last_err;
        Err((502, None))
    })
    .await
    .unwrap_or(Err((502, None)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_strict_host_and_https_port_allowlist() {
        assert!(validate_target(Some("https://api.open-meteo.com/v1/forecast?lat=1")).is_some());
        assert!(validate_target(Some("https://api.coingecko.com:443/api/v3/ping")).is_some());
        assert!(validate_target(Some("http://api.open-meteo.com/v1/forecast")).is_none());
        assert!(validate_target(Some("https://api.open-meteo.com:8443/v1/forecast")).is_none());
        assert!(validate_target(Some("https://user@api.open-meteo.com/v1/forecast")).is_none());
        assert!(validate_target(Some("https://evil.api.open-meteo.com/v1/forecast")).is_none());
        assert!(validate_target(Some("https://127.0.0.1/")).is_none());
    }
}
