//! Native in-process HTTP/1.1 Keep-Alive + `rustls` TLS 1.3 session-resumption connection pool.
//!
//! Eliminates per-request `/usr/bin/curl` subprocess forks, 2 OS reader threads per request, and
//! disk temp files for POST bodies while preserving 100% of PhoneBox's SSRF IP pinning,
//! streaming byte caps, redirect header scrubbing, and system proxy compatibility.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rustls::client::Resumption;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};

use crate::http_client::run_command_bounded;

const POOL_IDLE_TTL: Duration = Duration::from_secs(45);
const MAX_IDLE_PER_KEY: usize = 4;
const MAX_IDLE_TOTAL: usize = 32;
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_HEADERS: usize = 256;
const IO_CHUNK: usize = 16 * 1024;

#[derive(Debug, Clone)]
pub struct NativeRequest<'a> {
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
    pub resolve_ip: Option<(&'a str, u16, IpAddr)>,
    pub insecure_tls: bool,
    pub allow_body_truncation: bool,
}

impl<'a> NativeRequest<'a> {
    pub fn get(url: &'a str) -> Self {
        Self {
            method: "GET",
            url,
            headers: &[],
            body: None,
            user_agent: "PhoneBox",
            timeout: Duration::from_secs(10),
            connect_timeout: Duration::from_secs(5),
            max_body_bytes: 2 * 1024 * 1024,
            allow_redirects: None,
            no_proxy: false,
            resolve_ip: None,
            insecure_tls: false,
            allow_body_truncation: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NativeResponse {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone)]
pub enum NativeError {
    Dns(String),
    Timeout,
    TooLarge,
    Tls(String),
    Refused(String),
    Other(String),
    /// Signals caller to fall back cleanly to `/usr/bin/curl` (e.g., proxy env var, forced gzip).
    FallbackToCurl,
}

// ------------------------------------------------------------------ Shared TLS Config & Roots

#[derive(Debug)]
struct AcceptAnyCertVerifier;

impl ServerCertVerifier for AcceptAnyCertVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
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

fn decode_pem_base64(input: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for &b in bytes {
        if b.is_ascii_whitespace() || b == b'=' {
            continue;
        }
        let v = val(b)?;
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn load_macos_root_certs() -> rustls::RootCertStore {
    let mut store = rustls::RootCertStore::empty();
    let keychains = [
        "/System/Library/Keychains/SystemRootCertificates.keychain",
        "/Library/Keychains/System.keychain",
    ];
    for kc in keychains {
        let Ok(out) = run_command_bounded(
            Path::new("/usr/bin/security"),
            &["find-certificate", "-a", "-p", kc],
            Duration::from_secs(10),
            4 * 1024 * 1024,
            64 * 1024,
        ) else {
            continue;
        };
        if out.exit_code != 0 {
            continue;
        }
        let mut in_cert = false;
        let mut b64 = String::new();
        for line in out.stdout.lines() {
            let l = line.trim();
            if l == "-----BEGIN CERTIFICATE-----" {
                in_cert = true;
                b64.clear();
            } else if l == "-----END CERTIFICATE-----" {
                if in_cert {
                    if let Some(der) = decode_pem_base64(&b64) {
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

/// Returns a process-shared `rustls::ClientConfig` with TLS 1.3/1.2 session resumption (`256` tickets).
/// Never permanently caches transient macOS keychain load failures.
pub fn shared_tls_client_config(insecure: bool) -> Result<Arc<ClientConfig>, String> {
    if insecure {
        static INSECURE: OnceLock<Arc<ClientConfig>> = OnceLock::new();
        let cfg = INSECURE.get_or_init(|| {
            #[allow(deprecated)]
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let mut c = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .expect("safe TLS versions")
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(AcceptAnyCertVerifier))
                .with_no_client_auth();
            c.resumption = Resumption::in_memory_sessions(256);
            Arc::new(c)
        });
        return Ok(Arc::clone(cfg));
    }

    static STRICT: OnceLock<Mutex<Option<Arc<ClientConfig>>>> = OnceLock::new();
    let gate = STRICT.get_or_init(|| Mutex::new(None));
    if let Ok(g) = gate.lock()
        && let Some(ref cfg) = *g
    {
        return Ok(Arc::clone(cfg));
    }

    let roots = load_macos_root_certs();
    if roots.is_empty() {
        return Err("no system root certificates loaded".to_string());
    }
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut c = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    c.resumption = Resumption::in_memory_sessions(256);
    let arc = Arc::new(c);
    if let Ok(mut g) = gate.lock() {
        *g = Some(Arc::clone(&arc));
    }
    Ok(arc)
}

// ------------------------------------------------------------------ URL & Proxy Helpers

#[derive(Debug, Clone)]
struct ParsedUrl {
    https: bool,
    host: String,
    port: u16,
    path_and_query: String,
    host_header: String,
}

fn parse_http_url(raw: &str) -> Result<ParsedUrl, NativeError> {
    let trimmed = raw.trim();
    if trimmed
        .bytes()
        .any(|b| b == b'\r' || b == b'\n' || b == b'\0')
    {
        return Err(NativeError::Other("invalid control chars in URL".into()));
    }
    let (https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else if trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("https://") {
        (true, &trimmed[8..])
    } else if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("http://") {
        (false, &trimmed[7..])
    } else {
        return Err(NativeError::FallbackToCurl);
    };

    let no_frag = rest.split('#').next().unwrap_or(rest);
    let (authority, path_and_query) = match no_frag.find(['/', '?']) {
        Some(idx) if no_frag.as_bytes()[idx] == b'?' => {
            (&no_frag[..idx], format!("/{}", &no_frag[idx..]))
        }
        Some(idx) => (&no_frag[..idx], no_frag[idx..].to_string()),
        None => (no_frag, "/".to_string()),
    };
    if authority.is_empty() {
        return Err(NativeError::Other("missing host".into()));
    }
    if authority.contains('@') {
        // Defer rare embedded URL userinfo Basic Auth to curl.
        return Err(NativeError::FallbackToCurl);
    }

    let default_port = if https { 443 } else { 80 };
    let (host, port, host_header) = if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open
            .find(']')
            .ok_or_else(|| NativeError::Other("unterminated IPv6 host".into()))?;
        let h = &after_open[..close];
        let rem = &after_open[close + 1..];
        let p = if rem.is_empty() {
            default_port
        } else if let Some(ps) = rem.strip_prefix(':') {
            ps.parse::<u16>()
                .map_err(|_| NativeError::Other("invalid port".into()))?
        } else {
            return Err(NativeError::Other("malformed authority".into()));
        };
        let hh = if p == default_port {
            format!("[{h}]")
        } else {
            format!("[{h}]:{p}")
        };
        (h.to_string(), p, hh)
    } else if let Some((h, ps)) = authority.rsplit_once(':') {
        let p = ps
            .parse::<u16>()
            .map_err(|_| NativeError::Other("invalid port".into()))?;
        let hh = if p == default_port {
            h.to_string()
        } else {
            format!("{h}:{p}")
        };
        (h.to_string(), p, hh)
    } else {
        (authority.to_string(), default_port, authority.to_string())
    };
    if host.is_empty() {
        return Err(NativeError::Other("empty host".into()));
    }
    Ok(ParsedUrl {
        https,
        host,
        port,
        path_and_query,
        host_header,
    })
}

fn resolve_redirect_location(base: &ParsedUrl, location: &str) -> Option<String> {
    let loc = location.trim();
    if loc.is_empty() {
        return None;
    }
    if loc.len() >= 7
        && (loc[..7].eq_ignore_ascii_case("http://")
            || (loc.len() >= 8 && loc[..8].eq_ignore_ascii_case("https://")))
    {
        return Some(loc.to_string());
    }
    let scheme = if base.https { "https" } else { "http" };
    if loc.starts_with("//") {
        return Some(format!("{scheme}:{loc}"));
    }
    if loc.starts_with('/') {
        return Some(format!("{scheme}://{}{loc}", base.host_header));
    }
    let base_path = base.path_and_query.split('?').next().unwrap_or("/");
    let dir = match base_path.rfind('/') {
        Some(idx) => &base_path[..=idx],
        None => "/",
    };
    Some(format!("{scheme}://{}{dir}{loc}", base.host_header))
}

fn proxy_env_applies(parsed: &ParsedUrl, no_proxy: bool) -> bool {
    if no_proxy {
        return false;
    }
    let keys: &[&str] = if parsed.https {
        &["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]
    } else {
        &["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"]
    };
    let has_proxy = keys
        .iter()
        .any(|k| std::env::var(k).is_ok_and(|v| !v.trim().is_empty()));
    if !has_proxy {
        return false;
    }
    let no_proxy_val = std::env::var("NO_PROXY")
        .or_else(|_| std::env::var("no_proxy"))
        .unwrap_or_default();
    if !no_proxy_val.trim().is_empty() {
        let host_lc = parsed.host.to_ascii_lowercase();
        for raw in no_proxy_val.split(',') {
            let pat = raw.trim().to_ascii_lowercase();
            if pat.is_empty() {
                continue;
            }
            if pat == "*" {
                return false;
            }
            let pat_host = pat
                .split_once(':')
                .map_or(pat.as_str(), |(h, _)| h)
                .trim_start_matches('.');
            if host_lc == pat_host || host_lc.ends_with(&format!(".{pat_host}")) {
                return false;
            }
        }
    }
    true
}

// ------------------------------------------------------------------ Keep-Alive Connection Pool

enum HttpStream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl HttpStream {
    fn set_timeouts(&self, dur: Duration) {
        let tcp = match self {
            Self::Plain(s) => s,
            Self::Tls(s) => s.get_ref(),
        };
        let d = dur.max(Duration::from_millis(1));
        let _ = tcp.set_read_timeout(Some(d));
        let _ = tcp.set_write_timeout(Some(d));
    }
}

impl Read for HttpStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }
}

impl Write for HttpStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

#[derive(Hash, PartialEq, Eq, Clone)]
struct PoolKey {
    https: bool,
    host: String,
    port: u16,
    pinned_ip: Option<IpAddr>,
    insecure_tls: bool,
}

struct PooledConn {
    reader: BufReader<HttpStream>,
    last_used: Instant,
}

#[derive(Default)]
struct ConnPool {
    buckets: HashMap<PoolKey, Vec<PooledConn>>,
}

impl ConnPool {
    fn prune(&mut self) {
        let now = Instant::now();
        self.buckets.retain(|_, list| {
            list.retain(|c| now.saturating_duration_since(c.last_used) < POOL_IDLE_TTL);
            !list.is_empty()
        });
    }

    fn total_len(&self) -> usize {
        self.buckets.values().map(Vec::len).sum()
    }

    fn checkout(&mut self, key: &PoolKey) -> Option<PooledConn> {
        self.prune();
        let list = self.buckets.get_mut(key)?;
        let conn = list.pop();
        if list.is_empty() {
            self.buckets.remove(key);
        }
        conn
    }

    fn checkin(&mut self, key: PoolKey, conn: PooledConn) {
        self.prune();
        if self.total_len() >= MAX_IDLE_TOTAL {
            // Evict the oldest idle connection across all buckets.
            let oldest = self
                .buckets
                .iter()
                .filter_map(|(k, v)| v.first().map(|c| (k.clone(), c.last_used)))
                .min_by_key(|(_, t)| *t)
                .map(|(k, _)| k);
            if let Some(old_k) = oldest
                && let Some(list) = self.buckets.get_mut(&old_k)
            {
                if !list.is_empty() {
                    list.remove(0);
                }
                if list.is_empty() {
                    self.buckets.remove(&old_k);
                }
            }
        }
        let list = self.buckets.entry(key).or_default();
        if list.len() >= MAX_IDLE_PER_KEY {
            list.remove(0);
        }
        list.push(conn);
    }
}

fn global_pool() -> &'static Mutex<ConnPool> {
    static POOL: OnceLock<Mutex<ConnPool>> = OnceLock::new();
    POOL.get_or_init(|| Mutex::new(ConnPool::default()))
}

pub fn pool_idle_count() -> usize {
    global_pool()
        .lock()
        .map(|mut p| {
            p.prune();
            p.total_len()
        })
        .unwrap_or(0)
}

pub fn clear_pool() {
    if let Ok(mut p) = global_pool().lock() {
        p.buckets.clear();
    }
}

// ------------------------------------------------------------------ Wire I/O

fn classify_io_err(e: io::Error) -> NativeError {
    if let Some(tls_err) = e.get_ref().and_then(|r| r.downcast_ref::<rustls::Error>()) {
        return NativeError::Tls(tls_err.to_string());
    }
    match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => NativeError::Timeout,
        io::ErrorKind::ConnectionRefused => NativeError::Refused(e.to_string()),
        _ => NativeError::Other(e.to_string()),
    }
}

fn is_stale_io_err(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::UnexpectedEof
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionAborted
    )
}

fn connect_stream(
    parsed: &ParsedUrl,
    pinned_ip: Option<IpAddr>,
    insecure_tls: bool,
    connect_timeout: Duration,
    deadline: Instant,
) -> Result<BufReader<HttpStream>, NativeError> {
    let addrs: Vec<SocketAddr> = if let Some(ip) = pinned_ip {
        vec![SocketAddr::new(ip, parsed.port)]
    } else if let Ok(ip) = parsed.host.parse::<IpAddr>() {
        vec![SocketAddr::new(ip, parsed.port)]
    } else {
        let mut v4 = Vec::new();
        let mut v6 = Vec::new();
        let iter = (parsed.host.as_str(), parsed.port)
            .to_socket_addrs()
            .map_err(|e| NativeError::Dns(format!("DNS failed: {e}")))?;
        for sa in iter {
            if sa.is_ipv4() {
                v4.push(sa);
            } else {
                v6.push(sa);
            }
        }
        v4.extend(v6);
        v4.truncate(4);
        if v4.is_empty() {
            return Err(NativeError::Dns("no DNS records".to_string()));
        }
        v4
    };

    let mut tcp_opt = None;
    let mut last_err: Option<io::Error> = None;
    for addr in addrs {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return Err(NativeError::Timeout);
        }
        let step_timeout = rem.min(connect_timeout);
        match TcpStream::connect_timeout(&addr, step_timeout) {
            Ok(s) => {
                tcp_opt = Some(s);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let tcp = tcp_opt.ok_or_else(|| {
        last_err
            .map(classify_io_err)
            .unwrap_or_else(|| NativeError::Refused("connect failed".into()))
    })?;
    let _ = tcp.set_nodelay(true);

    let stream = if parsed.https {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return Err(NativeError::Timeout);
        }
        let _ = tcp.set_read_timeout(Some(rem));
        let _ = tcp.set_write_timeout(Some(rem));
        let cfg = shared_tls_client_config(insecure_tls).map_err(NativeError::Tls)?;
        let server_name = ServerName::try_from(parsed.host.clone())
            .map_err(|_| NativeError::Tls("invalid TLS server name".to_string()))?;
        let conn =
            ClientConnection::new(cfg, server_name).map_err(|e| NativeError::Tls(e.to_string()))?;
        let mut tls = StreamOwned::new(conn, tcp);
        while tls.conn.is_handshaking() {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return Err(NativeError::Timeout);
            }
            let _ = tls.get_ref().set_read_timeout(Some(rem));
            let _ = tls.get_ref().set_write_timeout(Some(rem));
            tls.conn
                .complete_io(&mut tls.sock)
                .map_err(classify_io_err)?;
        }
        HttpStream::Tls(Box::new(tls))
    } else {
        HttpStream::Plain(tcp)
    };
    Ok(BufReader::with_capacity(8192, stream))
}

fn sanitize_hdr(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\0')
        .collect()
}

fn build_request_bytes(
    method: &str,
    parsed: &ParsedUrl,
    headers: &[(&str, &str)],
    user_agent: &str,
    body: Option<&[u8]>,
) -> Vec<u8> {
    let mut has_host = false;
    let mut has_ua = false;
    let mut has_accept = false;
    let mut has_ae = false;
    let mut has_conn = false;

    for (k, _) in headers {
        if k.eq_ignore_ascii_case("host") {
            has_host = true;
        } else if k.eq_ignore_ascii_case("user-agent") {
            has_ua = true;
        } else if k.eq_ignore_ascii_case("accept") {
            has_accept = true;
        } else if k.eq_ignore_ascii_case("accept-encoding") {
            has_ae = true;
        } else if k.eq_ignore_ascii_case("connection") {
            has_conn = true;
        }
    }

    let body_len = body.map_or(0, <[u8]>::len);
    let mut buf = Vec::with_capacity(256 + body_len);
    let _ = write!(buf, "{method} {} HTTP/1.1\r\n", parsed.path_and_query);
    if !has_host {
        let _ = write!(buf, "Host: {}\r\n", parsed.host_header);
    }
    if !has_ua && !user_agent.is_empty() {
        let _ = write!(buf, "User-Agent: {}\r\n", sanitize_hdr(user_agent));
    }
    if !has_accept {
        buf.extend_from_slice(b"Accept: */*\r\n");
    }
    if !has_ae {
        buf.extend_from_slice(b"Accept-Encoding: identity\r\n");
    }
    if !has_conn {
        buf.extend_from_slice(b"Connection: keep-alive\r\n");
    }
    for (k, v) in headers {
        if k.eq_ignore_ascii_case("content-length") {
            continue;
        }
        let _ = write!(buf, "{}: {}\r\n", sanitize_hdr(k), sanitize_hdr(v));
    }
    if body.is_some()
        || method.eq_ignore_ascii_case("POST")
        || method.eq_ignore_ascii_case("PUT")
        || method.eq_ignore_ascii_case("PATCH")
    {
        let _ = write!(buf, "Content-Length: {body_len}\r\n");
    }
    buf.extend_from_slice(b"\r\n");
    if let Some(b) = body {
        buf.extend_from_slice(b);
    }
    buf
}

fn read_line_bounded(
    reader: &mut BufReader<HttpStream>,
    limit: usize,
    deadline: Instant,
) -> Result<String, io::Error> {
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() {
        return Err(io::Error::new(io::ErrorKind::TimedOut, "request timed out"));
    }
    reader.get_ref().set_timeouts(rem);
    let mut raw = Vec::new();
    loop {
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            if raw.is_empty() {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "EOF"));
            }
            break;
        }
        if let Some(nl) = avail.iter().position(|&b| b == b'\n') {
            let take = nl + 1;
            if raw.len() + take > limit {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "header line too large",
                ));
            }
            raw.extend_from_slice(&avail[..take]);
            reader.consume(take);
            break;
        }
        let len = avail.len();
        if raw.len() + len > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "header line too large",
            ));
        }
        raw.extend_from_slice(avail);
        reader.consume(len);
    }
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

struct ParsedHeaders {
    status: u16,
    keep_alive: bool,
    headers: HashMap<String, String>,
}

fn read_response_headers(
    reader: &mut BufReader<HttpStream>,
    deadline: Instant,
) -> Result<ParsedHeaders, io::Error> {
    loop {
        let status_line = read_line_bounded(reader, 8192, deadline)?;
        let trimmed = status_line.trim_end_matches(['\r', '\n']);
        let mut parts = trimmed.split_whitespace();
        let ver = parts
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "malformed status line"))?;
        if !ver.starts_with("HTTP/") {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "missing HTTP/ prefix",
            ));
        }
        let status: u16 = parts
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing HTTP status"))?;

        let mut headers = HashMap::new();
        let mut total_bytes = status_line.len();
        let mut count = 0usize;
        loop {
            let line = read_line_bounded(reader, 16 * 1024, deadline)?;
            total_bytes += line.len();
            if total_bytes > MAX_HEADER_BYTES || count > MAX_HEADERS {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "response headers too large",
                ));
            }
            let lt = line.trim_end_matches(['\r', '\n']);
            if lt.is_empty() {
                break;
            }
            if let Some((k, v)) = lt.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                count += 1;
            }
        }
        if (100..200).contains(&status) && status != 101 {
            continue;
        }
        let conn_hdr = headers
            .get("connection")
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let keep_alive = if ver == "HTTP/1.1" {
            !conn_hdr.split(',').any(|t| t.trim() == "close")
        } else {
            conn_hdr.split(',').any(|t| t.trim() == "keep-alive")
        };
        return Ok(ParsedHeaders {
            status,
            keep_alive,
            headers,
        });
    }
}

fn read_exact_bounded(
    reader: &mut BufReader<HttpStream>,
    len: usize,
    deadline: Instant,
) -> Result<Vec<u8>, NativeError> {
    let mut out = Vec::with_capacity(len.min(256 * 1024));
    let mut rem_bytes = len;
    let mut buf = [0u8; IO_CHUNK];
    while rem_bytes > 0 {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return Err(NativeError::Timeout);
        }
        reader.get_ref().set_timeouts(rem);
        let want = rem_bytes.min(buf.len());
        let n = reader.read(&mut buf[..want]).map_err(classify_io_err)?;
        if n == 0 {
            return Err(NativeError::Other("unexpected EOF reading body".into()));
        }
        out.extend_from_slice(&buf[..n]);
        rem_bytes -= n;
    }
    Ok(out)
}

fn read_chunked_bounded(
    reader: &mut BufReader<HttpStream>,
    max_body_bytes: usize,
    allow_truncation: bool,
    deadline: Instant,
) -> Result<(Vec<u8>, bool), NativeError> {
    let mut out = Vec::new();
    let mut buf = [0u8; IO_CHUNK];
    loop {
        let size_line = read_line_bounded(reader, 4096, deadline).map_err(classify_io_err)?;
        let hex_part = size_line
            .trim_end_matches(['\r', '\n'])
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let chunk_size = usize::from_str_radix(hex_part, 16)
            .map_err(|_| NativeError::Other("invalid chunk size".into()))?;
        if chunk_size == 0 {
            // Drain trailer lines until blank line so connection remains cleanly framed.
            loop {
                let trailer = read_line_bounded(reader, 8192, deadline).map_err(classify_io_err)?;
                if trailer.trim_end_matches(['\r', '\n']).is_empty() {
                    break;
                }
            }
            return Ok((out, true));
        }
        let budget = max_body_bytes.saturating_sub(out.len());
        if chunk_size > budget && !allow_truncation {
            return Err(NativeError::TooLarge);
        }
        let to_take = chunk_size.min(budget);
        let mut left = to_take;
        while left > 0 {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return Err(NativeError::Timeout);
            }
            reader.get_ref().set_timeouts(rem);
            let want = left.min(buf.len());
            let n = reader.read(&mut buf[..want]).map_err(classify_io_err)?;
            if n == 0 {
                return Err(NativeError::Other("unexpected EOF in chunk".into()));
            }
            out.extend_from_slice(&buf[..n]);
            left -= n;
        }
        if chunk_size > budget {
            // Truncated cleanly; do NOT reuse this socket.
            return Ok((out, false));
        }
        // Consume trailing CRLF after chunk payload
        let _ = read_line_bounded(reader, 16, deadline).map_err(classify_io_err)?;
    }
}

fn read_eof_bounded(
    reader: &mut BufReader<HttpStream>,
    max_body_bytes: usize,
    allow_truncation: bool,
    deadline: Instant,
) -> Result<Vec<u8>, NativeError> {
    let mut out = Vec::new();
    let mut buf = [0u8; IO_CHUNK];
    loop {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return Err(NativeError::Timeout);
        }
        reader.get_ref().set_timeouts(rem);
        let n = reader.read(&mut buf).map_err(classify_io_err)?;
        if n == 0 {
            return Ok(out);
        }
        let budget = max_body_bytes.saturating_sub(out.len());
        if n > budget {
            if allow_truncation {
                out.extend_from_slice(&buf[..budget]);
                return Ok(out);
            }
            return Err(NativeError::TooLarge);
        }
        out.extend_from_slice(&buf[..n]);
    }
}

enum AttemptOutcome {
    Done(NativeResponse),
    RetryFresh,
}

#[allow(clippy::too_many_arguments)]
fn execute_single_hop(
    method: &str,
    parsed: &ParsedUrl,
    headers: &[(&str, &str)],
    user_agent: &str,
    body: Option<&[u8]>,
    pinned_ip: Option<IpAddr>,
    insecure_tls: bool,
    connect_timeout: Duration,
    max_body_bytes: usize,
    allow_truncation: bool,
    deadline: Instant,
    allow_pool: bool,
) -> Result<AttemptOutcome, NativeError> {
    let key = PoolKey {
        https: parsed.https,
        host: parsed.host.to_ascii_lowercase(),
        port: parsed.port,
        pinned_ip,
        insecure_tls,
    };

    let (mut reader, reused) = if allow_pool {
        if let Ok(mut pool) = global_pool().lock()
            && let Some(c) = pool.checkout(&key)
        {
            (c.reader, true)
        } else {
            (
                connect_stream(parsed, pinned_ip, insecure_tls, connect_timeout, deadline)?,
                false,
            )
        }
    } else {
        (
            connect_stream(parsed, pinned_ip, insecure_tls, connect_timeout, deadline)?,
            false,
        )
    };

    let wire = build_request_bytes(method, parsed, headers, user_agent, body);
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() {
        return Err(NativeError::Timeout);
    }
    reader.get_ref().set_timeouts(rem);
    if let Err(e) = reader
        .get_mut()
        .write_all(&wire)
        .and_then(|_| reader.get_mut().flush())
    {
        if reused && is_stale_io_err(&e) {
            return Ok(AttemptOutcome::RetryFresh);
        }
        return Err(classify_io_err(e));
    }

    let hdrs = match read_response_headers(&mut reader, deadline) {
        Ok(h) => h,
        Err(e) => {
            if reused && is_stale_io_err(&e) {
                return Ok(AttemptOutcome::RetryFresh);
            }
            return Err(classify_io_err(e));
        }
    };

    // If an origin forces compressed transfer despite `Accept-Encoding: identity`, defer to curl.
    if let Some(ce) = hdrs.headers.get("content-encoding") {
        let ce_l = ce.trim().to_ascii_lowercase();
        if !ce_l.is_empty() && ce_l != "identity" {
            return Err(NativeError::FallbackToCurl);
        }
    }

    let no_body = method.eq_ignore_ascii_case("HEAD") || hdrs.status == 204 || hdrs.status == 304;
    let is_chunked = hdrs
        .headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let content_len = hdrs
        .headers
        .get("content-length")
        .and_then(|s| s.trim().parse::<usize>().ok());

    let (resp_body, clean_framing) = if no_body {
        (Vec::new(), true)
    } else if is_chunked {
        read_chunked_bounded(&mut reader, max_body_bytes, allow_truncation, deadline)?
    } else if let Some(cl) = content_len {
        if cl > max_body_bytes && !allow_truncation {
            return Err(NativeError::TooLarge);
        }
        let to_read = cl.min(max_body_bytes);
        let b = read_exact_bounded(&mut reader, to_read, deadline)?;
        (b, cl <= max_body_bytes)
    } else {
        let b = read_eof_bounded(&mut reader, max_body_bytes, allow_truncation, deadline)?;
        (b, false)
    };

    if hdrs.keep_alive
        && clean_framing
        && reader.buffer().is_empty()
        && let Ok(mut pool) = global_pool().lock()
    {
        pool.checkin(
            key,
            PooledConn {
                reader,
                last_used: Instant::now(),
            },
        );
    }

    Ok(AttemptOutcome::Done(NativeResponse {
        status: hdrs.status,
        headers: hdrs.headers,
        body: resp_body,
    }))
}

/// Executes an HTTP/HTTPS request using the native Keep-Alive + `rustls` session pool.
/// Returns `Err(NativeError::FallbackToCurl)` only when system proxy env vars, embedded URL
/// credentials, or forced compressed responses require `/usr/bin/curl`.
pub fn native_fetch(req: &NativeRequest<'_>) -> Result<NativeResponse, NativeError> {
    if req.resolve_ip.is_some() && req.allow_redirects.is_some() {
        return Err(NativeError::FallbackToCurl);
    }
    let deadline = Instant::now() + req.timeout;
    let max_hops = req.allow_redirects.unwrap_or(0);

    let mut cur_url = req.url.to_string();
    let mut cur_method = req.method.to_string();
    let mut cur_body = req.body;
    let mut cur_headers: Vec<(String, String)> = req
        .headers
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();

    for hop in 0..=max_hops {
        let parsed = parse_http_url(&cur_url)?;
        if proxy_env_applies(&parsed, req.no_proxy) {
            return Err(NativeError::FallbackToCurl);
        }
        let pinned_ip = req.resolve_ip.and_then(|(h, p, ip)| {
            let bare = h.trim_start_matches('[').trim_end_matches(']');
            (bare.eq_ignore_ascii_case(&parsed.host) && p == parsed.port).then_some(ip)
        });
        let hdr_refs: Vec<(&str, &str)> = cur_headers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();

        let resp = match execute_single_hop(
            &cur_method,
            &parsed,
            &hdr_refs,
            req.user_agent,
            cur_body,
            pinned_ip,
            req.insecure_tls,
            req.connect_timeout,
            req.max_body_bytes,
            req.allow_body_truncation,
            deadline,
            true,
        )? {
            AttemptOutcome::Done(r) => r,
            AttemptOutcome::RetryFresh => match execute_single_hop(
                &cur_method,
                &parsed,
                &hdr_refs,
                req.user_agent,
                cur_body,
                pinned_ip,
                req.insecure_tls,
                req.connect_timeout,
                req.max_body_bytes,
                req.allow_body_truncation,
                deadline,
                false,
            )? {
                AttemptOutcome::Done(r) => r,
                AttemptOutcome::RetryFresh => {
                    return Err(NativeError::Other("connection closed".into()));
                }
            },
        };

        if req.allow_redirects.is_some()
            && matches!(resp.status, 301 | 302 | 303 | 307 | 308)
            && let Some(loc) = resp.headers.get("location")
        {
            if hop >= max_hops {
                return Err(NativeError::Other("too many redirects".into()));
            }
            let Some(next_url) = resolve_redirect_location(&parsed, loc) else {
                return Ok(resp);
            };
            let next_parsed = parse_http_url(&next_url)?;
            let cross_origin = next_parsed.https != parsed.https
                || !next_parsed.host.eq_ignore_ascii_case(&parsed.host)
                || next_parsed.port != parsed.port;
            if cross_origin {
                cur_headers.retain(|(k, _)| {
                    !k.eq_ignore_ascii_case("authorization")
                        && !k.eq_ignore_ascii_case("cookie")
                        && !k.eq_ignore_ascii_case("proxy-authorization")
                });
            }
            if resp.status == 303
                || ((resp.status == 301 || resp.status == 302)
                    && cur_method.eq_ignore_ascii_case("POST"))
            {
                cur_method = "GET".to_string();
                cur_body = None;
            }
            cur_url = next_url;
            continue;
        }
        return Ok(resp);
    }
    Err(NativeError::Other("too many redirects".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    fn read_http_request(
        stream: &mut TcpStream,
    ) -> Option<(String, HashMap<String, String>, Vec<u8>)> {
        let mut reader = BufReader::new(stream.try_clone().ok()?);
        let mut req_line = String::new();
        if reader.read_line(&mut req_line).ok()? == 0 {
            return None;
        }
        let mut headers = HashMap::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).ok()? == 0 {
                break;
            }
            let lt = line.trim_end_matches(['\r', '\n']);
            if lt.is_empty() {
                break;
            }
            if let Some((k, v)) = lt.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }
        let cl = headers
            .get("content-length")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        let mut body = vec![0u8; cl];
        if cl > 0 {
            reader.read_exact(&mut body).ok()?;
        }
        Some((req_line.trim().to_string(), headers, body))
    }

    #[test]
    fn keep_alive_pool_reuses_single_tcp_connection_across_requests() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let accepts = Arc::new(AtomicUsize::new(0));
        let accepts_bg = Arc::clone(&accepts);

        let srv = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            accepts_bg.fetch_add(1, Ordering::SeqCst);
            let _ = sock.set_read_timeout(Some(Duration::from_secs(5)));
            for i in 0..5 {
                let Some((req_line, _hdrs, _body)) = read_http_request(&mut sock) else {
                    break;
                };
                assert!(req_line.starts_with("GET /ping"));
                let payload = format!("pong-{i}");
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                sock.write_all(resp.as_bytes()).unwrap();
                sock.flush().unwrap();
            }
        });

        let url = format!("http://{addr}/ping");
        for i in 0..5 {
            let mut req = NativeRequest::get(&url);
            req.no_proxy = true;
            req.timeout = Duration::from_secs(5);
            let resp = native_fetch(&req).unwrap();
            assert_eq!(resp.status, 200);
            assert_eq!(resp.body, format!("pong-{i}").as_bytes());
        }
        assert_eq!(accepts.load(Ordering::SeqCst), 1);
        assert!(pool_idle_count() >= 1);
        srv.join().unwrap();
    }

    #[test]
    fn chunked_encoding_and_in_memory_post_body_without_temp_files() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let srv = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let (req_line, hdrs, body) = read_http_request(&mut sock).unwrap();
            assert!(req_line.starts_with("POST /echo "));
            assert_eq!(
                hdrs.get("content-type").map(String::as_str),
                Some("application/json")
            );
            let half = body.len() / 2;
            let chunk1 = &body[..half];
            let chunk2 = &body[half..];
            let header =
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            sock.write_all(header.as_bytes()).unwrap();
            write!(sock, "{:x}\r\n", chunk1.len()).unwrap();
            sock.write_all(chunk1).unwrap();
            sock.write_all(b"\r\n").unwrap();
            write!(sock, "{:x}\r\n", chunk2.len()).unwrap();
            sock.write_all(chunk2).unwrap();
            sock.write_all(b"\r\n0\r\n\r\n").unwrap();
            sock.flush().unwrap();
        });

        let payload = br#"{"hello":"world","nums":[1,2,3,4,5]}"#;
        let url = format!("http://{addr}/echo");
        let mut req = NativeRequest::get(&url);
        req.method = "POST";
        req.headers = &[("Content-Type", "application/json")];
        req.body = Some(payload);
        req.no_proxy = true;
        let resp = native_fetch(&req).unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, payload);
        srv.join().unwrap();
    }

    #[test]
    fn max_body_bytes_aborts_immediately_and_supports_truncation() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let srv = thread::spawn(move || {
            for _ in 0..3 {
                let (mut sock, _) = listener.accept().unwrap();
                let Some((req_line, _, _)) = read_http_request(&mut sock) else {
                    continue;
                };
                if req_line.contains("/cl") {
                    let body = vec![b'A'; 128];
                    let _ = write!(
                        sock,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(&body);
                } else {
                    let _ = sock.write_all(
                        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n40\r\n",
                    );
                    let _ = sock.write_all(&[b'B'; 64]);
                    let _ = sock.write_all(b"\r\n0\r\n\r\n");
                }
                let _ = sock.flush();
            }
        });

        let url_cl = format!("http://{addr}/cl");
        let mut req1 = NativeRequest::get(&url_cl);
        req1.no_proxy = true;
        req1.max_body_bytes = 32;
        assert!(matches!(native_fetch(&req1), Err(NativeError::TooLarge)));

        let mut req2 = NativeRequest::get(&url_cl);
        req2.no_proxy = true;
        req2.max_body_bytes = 32;
        req2.allow_body_truncation = true;
        let truncated = native_fetch(&req2).unwrap();
        assert_eq!(truncated.body.len(), 32);
        assert!(truncated.body.iter().all(|&b| b == b'A'));

        let url_chunk = format!("http://{addr}/chunk");
        let mut req3 = NativeRequest::get(&url_chunk);
        req3.no_proxy = true;
        req3.max_body_bytes = 32;
        assert!(matches!(native_fetch(&req3), Err(NativeError::TooLarge)));

        srv.join().unwrap();
    }

    #[test]
    fn redirects_strip_sensitive_headers_across_origins_and_enforce_limit() {
        let origin_srv = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin_addr = origin_srv.local_addr().unwrap();
        let target_srv = TcpListener::bind("127.0.0.1:0").unwrap();
        let target_addr = target_srv.local_addr().unwrap();

        let h1 = thread::spawn(move || {
            for _ in 0..2 {
                let (mut sock, _) = origin_srv.accept().unwrap();
                let Some((req_line, _, _)) = read_http_request(&mut sock) else {
                    continue;
                };
                if req_line.contains("/loop") {
                    let resp = format!(
                        "HTTP/1.1 302 Found\r\nLocation: http://{origin_addr}/loop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = sock.write_all(resp.as_bytes());
                } else {
                    let resp = format!(
                        "HTTP/1.1 303 See Other\r\nLocation: http://{target_addr}/dest\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = sock.write_all(resp.as_bytes());
                }
                let _ = sock.flush();
            }
        });

        let h2 = thread::spawn(move || {
            let (mut sock, _) = target_srv.accept().unwrap();
            let (req_line, hdrs, body) = read_http_request(&mut sock).unwrap();
            assert!(
                req_line.starts_with("GET /dest "),
                "expected GET after 303, got {req_line}"
            );
            assert!(body.is_empty());
            assert!(!hdrs.contains_key("authorization"));
            assert!(!hdrs.contains_key("cookie"));
            assert_eq!(hdrs.get("x-safe").map(String::as_str), Some("keep-me"));
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
            let _ = sock.flush();
        });

        let start_url = format!("http://{origin_addr}/start");
        let mut req = NativeRequest::get(&start_url);
        req.method = "POST";
        req.body = Some(b"secret-body");
        req.headers = &[
            ("Authorization", "Bearer top-secret"),
            ("Cookie", "sid=abc"),
            ("X-Safe", "keep-me"),
        ];
        req.allow_redirects = Some(3);
        req.no_proxy = true;
        let resp = native_fetch(&req).unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, b"ok");

        let loop_url = format!("http://{origin_addr}/loop");
        let mut loop_req = NativeRequest::get(&loop_url);
        loop_req.allow_redirects = Some(0);
        loop_req.no_proxy = true;
        assert!(matches!(
            native_fetch(&loop_req),
            Err(NativeError::Other(_))
        ));

        h1.join().unwrap();
        h2.join().unwrap();
    }

    #[test]
    fn resolve_ip_pins_target_while_preserving_host_header() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let srv = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let (_, hdrs, _) = read_http_request(&mut sock).unwrap();
            let expected_host = format!("pinned.example.test:{}", addr.port());
            assert_eq!(
                hdrs.get("host").map(String::as_str),
                Some(expected_host.as_str())
            );
            let _ = sock.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\npinned",
            );
            let _ = sock.flush();
        });

        let url = format!("http://pinned.example.test:{}/check", addr.port());
        let mut req = NativeRequest::get(&url);
        req.no_proxy = true;
        req.resolve_ip = Some(("pinned.example.test", addr.port(), addr.ip()));
        let resp = native_fetch(&req).unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, b"pinned");
        srv.join().unwrap();
    }

    #[test]
    fn stale_keep_alive_connection_retries_transparently_on_fresh_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let accepts = Arc::new(AtomicUsize::new(0));
        let accepts_bg = Arc::clone(&accepts);

        let srv = thread::spawn(move || {
            // 1st connection: advertise keep-alive, then immediately close socket so pooled conn is stale.
            let (mut s1, _) = listener.accept().unwrap();
            accepts_bg.fetch_add(1, Ordering::SeqCst);
            let _ = read_http_request(&mut s1);
            let _ = s1.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: keep-alive\r\n\r\nfirst",
            );
            let _ = s1.flush();
            drop(s1);

            // 2nd connection: handle transparent retry on fresh socket.
            let (mut s2, _) = listener.accept().unwrap();
            accepts_bg.fetch_add(1, Ordering::SeqCst);
            let _ = read_http_request(&mut s2);
            let _ = s2.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsecond",
            );
            let _ = s2.flush();
        });

        let url = format!("http://{addr}/retry");
        let mut req = NativeRequest::get(&url);
        req.no_proxy = true;
        let r1 = native_fetch(&req).unwrap();
        assert_eq!(r1.body, b"first");
        // Give the kernel a brief moment to deliver the FIN before 2nd request.
        thread::sleep(Duration::from_millis(20));
        let r2 = native_fetch(&req).unwrap();
        assert_eq!(r2.body, b"second");
        assert_eq!(accepts.load(Ordering::SeqCst), 2);
        srv.join().unwrap();
    }
}
