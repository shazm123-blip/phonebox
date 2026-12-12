//! Shared SSRF-safe outbound HTTP utilities (`/usr/bin/curl -K -` with `--resolve` DNS pinning,
//! streaming byte caps, and wall-clock deadlines) plus `rustls` TLS leaf certificate SHA-256
//! inspection for Website Status certificate pinning.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};
use sha2::{Digest, Sha256};

pub const PHONEBOX_VERSION: &str = "0.11.0";
pub const PHONEBOX_UA: &str = "PhoneBox/0.11.0";
pub const PHONEBOX_FEED_UA: &str = "PhoneBox/0.11.0 (+https://github.com/ersinkoc/phonebox)";

#[derive(Debug, Clone)]
pub struct RawHttpResponse {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl RawHttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    pub fn content_type(&self) -> Option<&str> {
        self.header("content-type")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    Dns(String),
    BlockedIp,
    Timeout,
    TooLarge,
    Tls(String),
    Refused(String),
    Other(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::Dns(m)
            | FetchError::Tls(m)
            | FetchError::Refused(m)
            | FetchError::Other(m) => f.write_str(m),
            FetchError::BlockedIp => f.write_str("blocked target address"),
            FetchError::Timeout => f.write_str("request timed out"),
            FetchError::TooLarge => f.write_str("response too large"),
        }
    }
}

/// Exact port of `WidgetFeedProxy.IsPublicAddress` (`WidgetFeedProxy.cs`).
pub fn is_public_address(ip: IpAddr) -> bool {
    match unwrap_v4_mapped(ip) {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

/// Exact port of `FeedHttp.Allowed(IPAddress, bool allowPrivate)` (`FeedMonitor.cs`).
pub fn is_feed_allowed_address(ip: IpAddr, allow_private: bool) -> bool {
    let ip = unwrap_v4_mapped(ip);
    if is_public_address(ip) {
        return true;
    }
    if !allow_private {
        return false;
    }
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, _, _] = v4.octets();
            a == 10
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && b == 168)
                || (a == 100 && (64..=127).contains(&b))
        }
        IpAddr::V6(v6) => {
            let b = v6.octets();
            (b[0] & 0xfe) == 0xfc // fc00::/7 ULA
        }
    }
}

/// Exact port of `FeedHttp.IsLocalName` (`FeedMonitor.cs`).
pub fn is_local_hostname(host: &str) -> bool {
    let h = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    if h.is_empty() {
        return false;
    }
    if h.parse::<IpAddr>().is_ok() {
        return true;
    }
    if !h.contains('.') {
        return true;
    }
    let lc = h.to_ascii_lowercase();
    [
        ".local",
        ".lan",
        ".home",
        ".internal",
        ".home.arpa",
        ".ts.net",
    ]
    .iter()
    .any(|suf| lc.ends_with(suf))
}

fn unwrap_v4_mapped(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                IpAddr::V4(v4)
            } else {
                IpAddr::V6(v6)
            }
        }
        other => other,
    }
}

fn is_public_v4(v4: Ipv4Addr) -> bool {
    let [a, b, c, _] = v4.octets();
    if a == 0 || a == 10 || a == 127 || a >= 224 {
        return false;
    }
    if a == 100 && (64..=127).contains(&b) {
        return false;
    }
    if a == 169 && b == 254 {
        return false;
    }
    if a == 172 && (16..=31).contains(&b) {
        return false;
    }
    if a == 192 && b == 168 {
        return false;
    }
    if a == 192 && b == 0 && (c == 0 || c == 2) {
        return false;
    }
    if a == 198 && (b == 18 || b == 19) {
        return false;
    }
    if a == 198 && b == 51 && c == 100 {
        return false;
    }
    if a == 203 && b == 0 && c == 113 {
        return false;
    }
    true
}

fn is_public_v6(v6: Ipv6Addr) -> bool {
    if v6.is_unspecified() || v6.is_loopback() || v6.is_multicast() {
        return false;
    }
    let b = v6.octets();
    // Link-local fe80::/10, site-local fec0::/10, ULA fc00::/7, anything outside 2000::/3
    if (b[0] & 0xe0) != 0x20 {
        return false;
    }
    // 2001:0000::/32 (Teredo)
    if b[0] == 0x20 && b[1] == 0x01 && b[2] == 0x00 && b[3] == 0x00 {
        return false;
    }
    // 2001:0002:0000::/48 (benchmarking)
    if b[0] == 0x20 && b[1] == 0x01 && b[2] == 0x00 && b[3] == 0x02 && b[4] == 0x00 && b[5] == 0x00
    {
        return false;
    }
    // 2001:0db8::/32 (documentation)
    if b[0] == 0x20 && b[1] == 0x01 && b[2] == 0x0d && b[3] == 0xb8 {
        return false;
    }
    // 3fff::/20 (RFC 9637 documentation)
    if b[0] == 0x3f && b[1] == 0xff && (b[2] & 0xf0) == 0x00 {
        return false;
    }
    // 2002::/16 (6to4): embedded IPv4 must be public
    if b[0] == 0x20 && b[1] == 0x02 {
        return is_public_v4(Ipv4Addr::new(b[2], b[3], b[4], b[5]));
    }
    true
}

/// Resolves `host:port` and returns addresses filtered by `pred`, IPv4 before IPv6.
pub fn resolve_filtered<F>(host: &str, port: u16, pred: F) -> Result<Vec<IpAddr>, FetchError>
where
    F: Fn(IpAddr) -> bool,
{
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return if pred(ip) {
            Ok(vec![ip])
        } else {
            Err(FetchError::BlockedIp)
        };
    }
    let addrs: Vec<SocketAddr> = (bare, port)
        .to_socket_addrs()
        .map_err(|e| FetchError::Dns(format!("DNS failed: {e}")))?
        .collect();
    if addrs.is_empty() {
        return Err(FetchError::Dns("no DNS records".to_string()));
    }
    let mut v4 = Vec::new();
    let mut v6 = Vec::new();
    for sa in addrs {
        let ip = sa.ip();
        if pred(ip) {
            match ip {
                IpAddr::V4(_) => {
                    if !v4.contains(&ip) {
                        v4.push(ip);
                    }
                }
                IpAddr::V6(_) => {
                    if !v6.contains(&ip) {
                        v6.push(ip);
                    }
                }
            }
        }
    }
    v4.extend(v6);
    if v4.is_empty() {
        Err(FetchError::BlockedIp)
    } else {
        Ok(v4)
    }
}

pub struct CurlOptions<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: Option<&'a [u8]>,
    pub user_agent: &'a str,
    pub timeout: Duration,
    pub connect_timeout: Duration,
    pub max_body_bytes: usize,
    pub allow_redirects: Option<u32>,
    pub no_proxy: bool,
    pub compressed: bool,
    pub resolve_ip: Option<(String, u16, IpAddr)>,
    pub insecure_tls: bool,
    pub allow_body_truncation: bool,
}

impl<'a> CurlOptions<'a> {
    pub fn get(url: &'a str) -> Self {
        Self {
            method: "GET",
            url,
            headers: &[],
            body: None,
            user_agent: PHONEBOX_UA,
            timeout: Duration::from_secs(15),
            connect_timeout: Duration::from_secs(8),
            max_body_bytes: 2 * 1024 * 1024,
            allow_redirects: None,
            no_proxy: false,
            compressed: true,
            resolve_ip: None,
            insecure_tls: false,
            allow_body_truncation: false,
        }
    }
}

fn curl_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\r' | '\n' | '\0' => {}
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Runs `/usr/bin/curl -K -` with strict wall-clock deadline, streaming stdout byte cap,
/// optional `--resolve` IP pinning, and optional body upload via temporary private file when needed.
pub fn curl_fetch(opts: &CurlOptions<'_>) -> Result<RawHttpResponse, FetchError> {
    let connect_secs = opts.connect_timeout.as_secs().clamp(1, 30);
    let max_secs = opts.timeout.as_secs().max(1);

    let mut cfg = String::new();
    cfg.push_str(&format!("url = {}\n", curl_quote(opts.url)));
    if !opts.method.eq_ignore_ascii_case("GET") {
        cfg.push_str(&format!("request = {}\n", curl_quote(opts.method)));
    }
    if !opts.user_agent.is_empty() {
        cfg.push_str(&format!("user-agent = {}\n", curl_quote(opts.user_agent)));
    }
    for (k, v) in opts.headers {
        let hv = format!("{k}: {v}");
        cfg.push_str(&format!("header = {}\n", curl_quote(&hv)));
    }
    if let Some((ref host, port, ip)) = opts.resolve_ip {
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        let ip_s = match ip {
            IpAddr::V4(v4) => v4.to_string(),
            IpAddr::V6(v6) => format!("[{v6}]"),
        };
        let entry = format!("{bare}:{port}:{ip_s}");
        cfg.push_str(&format!("resolve = {}\n", curl_quote(&entry)));
    }
    if opts.no_proxy {
        cfg.push_str("noproxy = \"*\"\n");
    }
    if opts.compressed {
        cfg.push_str("compressed\n");
    }
    if let Some(max_redirs) = opts.allow_redirects {
        cfg.push_str("location\n");
        cfg.push_str(&format!("max-redirs = {max_redirs}\n"));
    }
    if opts.insecure_tls {
        cfg.push_str("insecure\n");
    }
    cfg.push_str(&format!("connect-timeout = {connect_secs}\n"));
    cfg.push_str(&format!("max-time = {max_secs}\n"));
    cfg.push_str("silent\nshow-error\ninclude\n");

    let mut body_tmp: Option<std::path::PathBuf> = None;
    if let Some(body) = opts.body {
        let tmp = std::env::temp_dir().join(format!(
            "pb-curl-body-{}-{}.bin",
            std::process::id(),
            pb_config::new_token()
        ));
        pb_config::paths::write_all_private(&tmp, body)
            .map_err(|e| FetchError::Other(format!("temp body failed: {e}")))?;
        let data_arg = format!("@{}", tmp.to_string_lossy());
        cfg.push_str(&format!("data-binary = {}\n", curl_quote(&data_arg)));
        body_tmp = Some(tmp);
    }

    let res = run_curl_process(
        &cfg,
        opts.timeout + Duration::from_secs(2),
        opts.max_body_bytes,
        opts.allow_body_truncation,
    );
    if let Some(tmp) = body_tmp {
        let _ = std::fs::remove_file(tmp);
    }
    res
}

fn run_curl_process(
    cfg: &str,
    wall_timeout: Duration,
    max_body_bytes: usize,
    allow_body_truncation: bool,
) -> Result<RawHttpResponse, FetchError> {
    let mut child = Command::new("/usr/bin/curl")
        .args(["-K", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| FetchError::Other(format!("failed to start curl: {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(cfg.as_bytes());
    }

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let cap = max_body_bytes.saturating_add(64 * 1024);

    let out_h = thread::spawn(move || read_bounded_flag(stdout_pipe, cap));
    let err_h = thread::spawn(move || read_bounded_flag(stderr_pipe, 16 * 1024));

    let deadline = Instant::now() + wall_timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(FetchError::Timeout);
                }
                thread::sleep(Duration::from_millis(15));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(FetchError::Other(format!("curl wait failed: {e}")));
            }
        }
    };

    let (raw_out, overflow) = out_h.join().unwrap_or_default();
    let (raw_err, _) = err_h.join().unwrap_or_default();
    let st = status?;
    let exit = st.code().unwrap_or(-1);
    let err_txt = String::from_utf8_lossy(&raw_err).trim().to_string();

    if exit != 0 {
        return Err(classify_curl_exit(exit, err_txt));
    }

    let mut parsed = parse_raw_http_response(&raw_out)?;
    if allow_body_truncation {
        if parsed.body.len() > max_body_bytes {
            parsed.body.truncate(max_body_bytes);
        }
        return Ok(parsed);
    }
    if overflow || parsed.body.len() > max_body_bytes {
        return Err(FetchError::TooLarge);
    }
    if let Some(cl) = parsed
        .header("content-length")
        .and_then(|s| s.trim().parse::<usize>().ok())
        && cl > max_body_bytes
    {
        return Err(FetchError::TooLarge);
    }
    Ok(parsed)
}

fn classify_curl_exit(exit: i32, msg: String) -> FetchError {
    match exit {
        6 => FetchError::Dns(if msg.is_empty() {
            "DNS resolution failed".into()
        } else {
            msg
        }),
        7 => FetchError::Refused(if msg.is_empty() {
            "connection refused".into()
        } else {
            msg
        }),
        28 => FetchError::Timeout,
        35 | 51 | 58 | 60 | 77 | 83 | 90 | 91 => FetchError::Tls(if msg.is_empty() {
            "TLS error".into()
        } else {
            msg
        }),
        _ => FetchError::Other(if msg.is_empty() {
            format!("curl exit {exit}")
        } else {
            msg
        }),
    }
}

fn read_bounded_flag<R: Read>(pipe: Option<R>, limit: usize) -> (Vec<u8>, bool) {
    let Some(mut reader) = pipe else {
        return (Vec::new(), false);
    };
    let mut out = Vec::new();
    let mut overflow = false;
    let mut buf = [0u8; 16384];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let rem = limit.saturating_sub(out.len());
                if n > rem {
                    out.extend_from_slice(&buf[..rem]);
                    overflow = true;
                } else {
                    out.extend_from_slice(&buf[..n]);
                }
            }
            Err(_) => break,
        }
    }
    (out, overflow)
}

/// Parses `curl --include` output, skipping intermediate `100 Continue`, proxy `200 Connection established`,
/// and redirect response header blocks when `-L` is enabled.
fn parse_raw_http_response(raw: &[u8]) -> Result<RawHttpResponse, FetchError> {
    let mut rest = raw;
    loop {
        let Some((head_bytes, tail)) = split_headers_body(rest) else {
            return Err(FetchError::Other("malformed HTTP response".to_string()));
        };
        let head_str = String::from_utf8_lossy(head_bytes);
        let mut lines = head_str.lines();
        let status_line = lines.next().unwrap_or("");
        let status: u16 = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| FetchError::Other("missing HTTP status".to_string()))?;

        // Skip intermediate HTTP blocks (1xx, proxy CONNECT, or followed redirects) when another HTTP/ block follows.
        if (status < 200 || ((300..400).contains(&status) && tail.starts_with(b"HTTP/")))
            && tail.starts_with(b"HTTP/")
        {
            rest = tail;
            continue;
        }
        if status_line
            .to_ascii_lowercase()
            .contains("connection established")
            && tail.starts_with(b"HTTP/")
        {
            rest = tail;
            continue;
        }

        let mut headers = HashMap::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }
        return Ok(RawHttpResponse {
            status,
            headers,
            body: tail.to_vec(),
        });
    }
}

fn split_headers_body(raw: &[u8]) -> Option<(&[u8], &[u8])> {
    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
        return Some((&raw[..pos], &raw[pos + 4..]));
    }
    if let Some(pos) = raw.windows(2).position(|w| w == b"\n\n") {
        return Some((&raw[..pos], &raw[pos + 2..]));
    }
    None
}

/// Captures the leaf server certificate SHA-256 hex digest during a TLS handshake using `rustls`.
/// Used by `WebsiteMonitor` for explicit SHA-256 certificate pinning and `POST /api/websites/test`.
pub fn inspect_tls_cert_sha256(
    host: &str,
    port: u16,
    timeout: Duration,
) -> Result<String, FetchError> {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let addrs: Vec<SocketAddr> = (bare, port)
        .to_socket_addrs()
        .map_err(|e| FetchError::Dns(format!("DNS failed: {e}")))?
        .collect();
    if addrs.is_empty() {
        return Err(FetchError::Dns("no DNS records".to_string()));
    }

    let mut tcp_opt = None;
    let mut last_err = None;
    for sa in addrs {
        match std::net::TcpStream::connect_timeout(&sa, timeout) {
            Ok(s) => {
                tcp_opt = Some(s);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let tcp = tcp_opt.ok_or_else(|| {
        let e = last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "connect failed".to_string());
        if e.to_ascii_lowercase().contains("timed out") {
            FetchError::Timeout
        } else {
            FetchError::Refused(e)
        }
    })?;
    let _ = tcp.set_read_timeout(Some(timeout));
    let _ = tcp.set_write_timeout(Some(timeout));

    #[derive(Debug)]
    struct CaptureVerifier {
        captured: Arc<Mutex<Option<String>>>,
    }

    impl ServerCertVerifier for CaptureVerifier {
        fn verify_server_cert(
            &self,
            end_entity: &CertificateDer<'_>,
            _intermediates: &[CertificateDer<'_>],
            _server_name: &ServerName<'_>,
            _ocsp_response: &[u8],
            _now: UnixTime,
        ) -> Result<ServerCertVerified, rustls::Error> {
            let digest = hex::encode(Sha256::digest(end_entity.as_ref()));
            *self.captured.lock().unwrap_or_else(|e| e.into_inner()) = Some(digest);
            Ok(ServerCertVerified::assertion())
        }

        fn verify_tls12_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }

        fn verify_tls13_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }

        #[allow(deprecated)]
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            rustls::crypto::ring::default_provider()
                .signature_verification_algorithms
                .supported_schemes()
        }
    }

    let captured = Arc::new(Mutex::new(None));
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| FetchError::Tls(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(CaptureVerifier {
            captured: Arc::clone(&captured),
        }))
        .with_no_client_auth();

    let server_name = ServerName::try_from(bare.to_string())
        .map_err(|_| FetchError::Tls("invalid TLS server name".to_string()))?;
    let conn = ClientConnection::new(Arc::new(config), server_name)
        .map_err(|e| FetchError::Tls(e.to_string()))?;
    let mut tls = StreamOwned::new(conn, tcp);
    let _ = tls.flush();
    // Drive the TLS handshake to completion.
    while tls.conn.is_handshaking() {
        match tls.conn.complete_io(&mut tls.sock) {
            Ok(_) => {}
            Err(e) => {
                if let Some(fp) = captured.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                    return Ok(fp);
                }
                if e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::WouldBlock
                {
                    return Err(FetchError::Timeout);
                }
                return Err(FetchError::Tls(e.to_string()));
            }
        }
    }
    captured
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or_else(|| FetchError::Tls("no server certificate presented".to_string()))
}

fn load_macos_root_certs() -> rustls::RootCertStore {
    use base64::Engine as _;
    let mut store = rustls::RootCertStore::empty();
    let keychains = [
        "/System/Library/Keychains/SystemRootCertificates.keychain",
        "/Library/Keychains/System.keychain",
    ];
    for kc in keychains {
        let Ok(out) = Command::new("/usr/bin/security")
            .args(["find-certificate", "-a", "-p", kc])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let pem = String::from_utf8_lossy(&out.stdout);
        let mut in_cert = false;
        let mut b64 = String::new();
        for line in pem.lines() {
            let l = line.trim();
            if l == "-----BEGIN CERTIFICATE-----" {
                in_cert = true;
                b64.clear();
            } else if l == "-----END CERTIFICATE-----" {
                if in_cert {
                    if let Ok(der) = base64::engine::general_purpose::STANDARD.decode(&b64) {
                        let _ = store.add(CertificateDer::from(der));
                    }
                    in_cert = false;
                    b64.clear();
                }
            } else if in_cert {
                b64.push_str(l);
            }
        }
    }
    store
}

/// Returns a cached `tokio_rustls::TlsConnector` backed by macOS system root certificates
/// with strict hostname & certificate chain verification.
pub fn system_tls_connector() -> Result<tokio_rustls::TlsConnector, String> {
    static CONNECTOR: std::sync::OnceLock<Result<tokio_rustls::TlsConnector, String>> =
        std::sync::OnceLock::new();
    CONNECTOR
        .get_or_init(|| {
            let roots = load_macos_root_certs();
            if roots.is_empty() {
                return Err("no system root certificates loaded".to_string());
            }
            #[allow(deprecated)]
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let cfg = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_root_certificates(roots)
                .with_no_client_auth();
            Ok(tokio_rustls::TlsConnector::from(Arc::new(cfg)))
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_and_feed_ssrf_filters_match_dotnet() {
        assert!(is_public_address("1.1.1.1".parse().unwrap()));
        assert!(is_public_address("8.8.8.8".parse().unwrap()));
        assert!(!is_public_address("127.0.0.1".parse().unwrap()));
        assert!(!is_public_address("10.0.0.1".parse().unwrap()));
        assert!(!is_public_address("100.64.0.1".parse().unwrap()));
        assert!(!is_public_address("169.254.169.254".parse().unwrap()));
        assert!(!is_public_address("172.16.0.1".parse().unwrap()));
        assert!(!is_public_address("192.168.1.1".parse().unwrap()));
        assert!(!is_public_address("::ffff:127.0.0.1".parse().unwrap()));
        assert!(!is_public_address("fe80::1".parse().unwrap()));
        assert!(!is_public_address("fc00::1".parse().unwrap()));
        assert!(!is_public_address("2001:db8::1".parse().unwrap()));
        assert!(!is_public_address("2002:0a00:0001::1".parse().unwrap()));
        assert!(is_public_address("2606:4700:4700::1111".parse().unwrap()));

        assert!(is_feed_allowed_address(
            "192.168.1.50".parse().unwrap(),
            true
        ));
        assert!(is_feed_allowed_address(
            "100.100.1.2".parse().unwrap(),
            true
        ));
        assert!(is_feed_allowed_address("fd12::1".parse().unwrap(), true));
        assert!(!is_feed_allowed_address(
            "192.168.1.50".parse().unwrap(),
            false
        ));
        assert!(!is_feed_allowed_address("127.0.0.1".parse().unwrap(), true));
        assert!(!is_feed_allowed_address(
            "169.254.1.1".parse().unwrap(),
            true
        ));

        assert!(is_local_hostname("nas.local"));
        assert!(is_local_hostname("freshrss"));
        assert!(is_local_hostname("box.ts.net."));
        assert!(!is_local_hostname("news.ycombinator.com"));
    }
}
