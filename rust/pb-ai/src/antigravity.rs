//! Antigravity quota discovery & collection (`agent/PhoneBox.Agent/QuotaMonitor.Antigravity.cs`
//! & `ListeningPorts.cs` macOS path).
//!
//! Demand-driven (zero background wakeups when idle):
//! 1. Local loopback RPC to running Antigravity `language_server` (`RetrieveUserQuotaSummary` +
//!    `GetUserStatus`), supporting both HTTP and self-signed loopback HTTPS with dynamic port
//!    discovery via `lsof`.
//! 2. Non-interactive `agy -p /usage --output-format json --print-timeout 15s` CLI fallback with
//!    early auth-prompt termination and 30-minute failure backoff.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, Error as TlsError, SignatureScheme,
    StreamOwned,
};
use serde_json::{Map, Value};

use crate::quotas::{QuotaLimit, QuotaProvider};
use crate::time_util::{now_epoch_ms, parse_iso_ms};

const ANTIGRAVITY_PROCESS_NAMES: &[&str] = &[
    "agy",
    "language_server",
    "language-server",
    "Antigravity",
    "Antigravity IDE",
    "language_server_macos",
    "language_server_macos_arm",
    "language_server_linux",
    "language_server_windows_x64",
    "language_server_linux_x64",
    "language_server_linux_arm",
];

const MAX_ENDPOINTS: usize = 8;
const MAX_CLI_STDOUT_BYTES: usize = 1 << 20;
const MAX_CLI_STDERR_BYTES: usize = 64 * 1024;
const CLI_RETRY_BACKOFF: Duration = Duration::from_secs(30 * 60);
const CLI_MANUAL_REFRESH_COOLDOWN: Duration = Duration::from_secs(60);
const OK_TTL: Duration = Duration::from_secs(60);
const ERROR_TTL: Duration = Duration::from_secs(30);
const MAX_ABSENT_BACKOFF: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AntigravityEndpoint {
    pub port: u16,
    pub csrf_token: String,
    pub scheme: String,
    pub host: String,
}

impl AntigravityEndpoint {
    pub fn http(port: u16, csrf_token: String) -> Self {
        Self {
            port,
            csrf_token,
            scheme: "http".to_string(),
            host: "127.0.0.1".to_string(),
        }
    }

    pub fn https(port: u16, csrf_token: String, host: String) -> Self {
        Self {
            port,
            csrf_token,
            scheme: "https".to_string(),
            host,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AntigravityCliOutcome {
    Ok,
    AuthRequired,
    Unavailable,
}

#[derive(Debug, Clone)]
pub struct AntigravityCliRead {
    pub outcome: AntigravityCliOutcome,
    pub provider: Option<QuotaProvider>,
}

/// Demand-cached Antigravity quota state (matches `QuotaMonitor.Antigravity.cs`).
pub struct AntigravityState {
    cached: Option<QuotaProvider>,
    next_refresh: Option<Instant>,
    cli_failed_at: Option<Instant>,
    needs_sign_in: bool,
    absent_misses: u32,
}

impl Default for AntigravityState {
    fn default() -> Self {
        Self::new()
    }
}

impl AntigravityState {
    pub fn new() -> Self {
        Self {
            cached: None,
            next_refresh: None,
            cli_failed_at: None,
            needs_sign_in: false,
            absent_misses: 0,
        }
    }

    pub fn reset(&mut self) {
        self.cached = None;
        self.next_refresh = None;
        self.cli_failed_at = None;
        self.needs_sign_in = false;
        self.absent_misses = 0;
    }

    pub fn on_manual_refresh(&mut self) {
        self.next_refresh = None;
        self.absent_misses = 0;
        if let Some(failed_at) = self.cli_failed_at
            && failed_at.elapsed() >= CLI_MANUAL_REFRESH_COOLDOWN
        {
            self.cli_failed_at = None;
        }
    }

    pub fn is_due(&self) -> bool {
        self.next_refresh.is_none_or(|t| Instant::now() >= t)
    }

    pub fn get_or_refresh(&mut self, enabled: bool) -> Option<QuotaProvider> {
        if !enabled {
            self.reset();
            return None;
        }
        let now = Instant::now();
        if let Some(next) = self.next_refresh
            && now < next
        {
            return self.cached.clone();
        }
        self.refresh_once(now);
        self.cached.clone()
    }

    fn refresh_once(&mut self, now: Instant) {
        let endpoints = find_antigravity_endpoints();
        let has_endpoints = !endpoints.is_empty();
        if has_endpoints
            && let Some(provider) = read_antigravity_endpoints(&endpoints, Duration::from_secs(3))
        {
            self.cached = Some(provider);
            self.cli_failed_at = None;
            self.needs_sign_in = false;
            self.absent_misses = 0;
            self.next_refresh = Some(now + OK_TTL);
            return;
        }

        let cli = find_antigravity_cli();
        let present = has_endpoints || cli.is_some() || antigravity_installed_here();

        if let Some(ref cli_path) = cli {
            let cli_due = self
                .cli_failed_at
                .is_none_or(|t| now.saturating_duration_since(t) >= CLI_RETRY_BACKOFF);
            if cli_due {
                let cli_read = read_antigravity_cli(cli_path);
                if cli_read.outcome == AntigravityCliOutcome::Ok
                    && let Some(provider) = cli_read.provider
                {
                    self.cached = Some(provider);
                    self.cli_failed_at = None;
                    self.needs_sign_in = false;
                    self.absent_misses = 0;
                    self.next_refresh = Some(now + OK_TTL);
                    return;
                }
                self.cli_failed_at = Some(now);
                self.needs_sign_in = cli_read.outcome == AntigravityCliOutcome::AuthRequired;
            }
        } else {
            self.cli_failed_at = None;
            self.needs_sign_in = false;
        }

        if !has_endpoints && cli.is_none() {
            if let Some(ref mut prev) = self.cached
                && !prev.limits.is_empty()
            {
                prev.error = Some("Antigravity process not running".to_string());
            } else {
                self.cached = None;
            }
            self.next_refresh = Some(now + self.next_delay(false, present));
            return;
        }

        let err = if self.needs_sign_in {
            "Not signed in to Antigravity CLI"
        } else {
            "Could not read local Antigravity quotas"
        };
        if let Some(ref mut prev) = self.cached
            && !prev.limits.is_empty()
        {
            prev.error = Some(err.to_string());
        } else {
            self.cached = Some(QuotaProvider {
                id: "antigravity".to_string(),
                name: "Antigravity".to_string(),
                plan: String::new(),
                limits: Vec::new(),
                extra: None,
                updated_at: Some(now_epoch_ms()),
                error: Some(err.to_string()),
                codex: None,
                source: "local".to_string(),
            });
        }
        self.next_refresh = Some(now + self.next_delay(false, present));
    }

    fn next_delay(&mut self, ok: bool, present: bool) -> Duration {
        if ok || present {
            self.absent_misses = 0;
            return if ok { OK_TTL } else { ERROR_TTL };
        }
        let miss = self.absent_misses.min(4);
        let delay = Duration::from_secs(30u64 << miss).min(MAX_ABSENT_BACKOFF);
        self.absent_misses = (self.absent_misses + 1).min(4);
        delay
    }
}

/// Checks whether any enabled page widget displays Antigravity quotas (`Config.ShowAntigravityQuota`).
pub fn show_antigravity_quota(cfg: &Map<String, Value>) -> bool {
    let default_providers: Vec<&str> = cfg
        .get("codexBar")
        .and_then(Value::as_object)
        .and_then(|cb| cb.get("providers"))
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).collect())
        .unwrap_or_else(|| vec!["claude", "codex", "antigravity", "grok", "vibe"]);

    let Some(pages) = cfg.get("pages").and_then(Value::as_array) else {
        return false;
    };
    for page in pages {
        let Some(pobj) = page.as_object() else {
            continue;
        };
        if pobj.get("enabled").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        if let Some(widgets) = pobj.get("widgets").and_then(Value::as_array)
            && widgets_show_provider(widgets, "antigravity", &default_providers)
        {
            return true;
        }
    }
    false
}

fn widgets_show_provider(widgets: &[Value], id: &str, default_providers: &[&str]) -> bool {
    for w in widgets {
        let Some(wobj) = w.as_object() else {
            continue;
        };
        let wtype = wobj.get("type").and_then(Value::as_str).unwrap_or("");
        let opts = wobj.get("options").and_then(Value::as_object);
        let matched = match wtype {
            "codexbar" | "quotas" => widget_includes_provider(opts, id, default_providers),
            "clock" => {
                opts.and_then(|o| o.get("status")).and_then(Value::as_bool) != Some(false)
                    && widget_includes_provider(opts, id, default_providers)
            }
            "quotaring" => opts.and_then(|o| o.get("provider")).and_then(Value::as_str) == Some(id),
            "stack" => {
                // Smart Stack nested widgets
                opts.and_then(|o| o.get("items"))
                    .and_then(Value::as_array)
                    .is_some_and(|items| {
                        let active_children: Vec<Value> = items
                            .iter()
                            .filter(|c| {
                                c.as_object()
                                    .and_then(|m| m.get("enabled"))
                                    .and_then(Value::as_bool)
                                    != Some(false)
                            })
                            .cloned()
                            .collect();
                        widgets_show_provider(&active_children, id, default_providers)
                    })
            }
            _ => false,
        };
        if matched {
            return true;
        }
    }
    false
}

fn widget_includes_provider(
    opts: Option<&Map<String, Value>>,
    id: &str,
    default_providers: &[&str],
) -> bool {
    if let Some(arr) = opts
        .and_then(|o| o.get("providers"))
        .and_then(Value::as_array)
    {
        return arr.iter().any(|e| e.as_str() == Some(id));
    }
    default_providers.contains(&id)
}

// ------------------------------------------------------------------ Process & lsof discovery

fn canonical_process_order(name: &str) -> Option<(usize, &'static str)> {
    let base = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(name);
    for (idx, &cand) in ANTIGRAVITY_PROCESS_NAMES.iter().enumerate() {
        if base.eq_ignore_ascii_case(cand) {
            return Some((idx, cand));
        }
    }
    None
}

/// Extracts the value of the last occurrence of the first matching `--<name>` flag.
pub fn antigravity_flag(cmd: &str, names: &[&str]) -> Option<String> {
    let tokens = scan_flag_tokens(cmd);
    for &target in names {
        if let Some((_, val)) = tokens
            .iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case(target))
        {
            return Some(val.clone());
        }
    }
    None
}

fn scan_flag_tokens(cmd: &str) -> Vec<(String, String)> {
    let bytes = cmd.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut out = Vec::new();
    while i < len {
        // Require start-of-string or whitespace before `--`
        if (i == 0 || bytes[i - 1].is_ascii_whitespace())
            && i + 2 < len
            && bytes[i] == b'-'
            && bytes[i + 1] == b'-'
        {
            let name_start = i + 2;
            let mut j = name_start;
            while j < len
                && (bytes[j].is_ascii_alphabetic() || bytes[j] == b'_' || bytes[j] == b'-')
            {
                j += 1;
            }
            if j == name_start || j >= len {
                i += 1;
                continue;
            }
            let name = &cmd[name_start..j];
            let sep = bytes[j];
            if sep != b'=' && !sep.is_ascii_whitespace() {
                i = j;
                continue;
            }
            j += 1;
            if sep != b'=' {
                while j < len && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
            }
            if j >= len {
                break;
            }
            let (val, next_i) = if bytes[j] == b'"' || bytes[j] == b'\'' {
                let quote = bytes[j];
                let v_start = j + 1;
                let mut k = v_start;
                while k < len && bytes[k] != quote {
                    k += 1;
                }
                if k < len {
                    (Some(&cmd[v_start..k]), k + 1)
                } else {
                    (None, len)
                }
            } else {
                let v_start = j;
                if v_start + 1 < len && bytes[v_start] == b'-' && bytes[v_start + 1] == b'-' {
                    (None, v_start)
                } else {
                    let mut k = v_start;
                    while k < len
                        && !bytes[k].is_ascii_whitespace()
                        && bytes[k] != b'"'
                        && bytes[k] != b'\''
                    {
                        k += 1;
                    }
                    (Some(&cmd[v_start..k]), k)
                }
            };
            if let Some(v) = val
                && (next_i == len || bytes[next_i].is_ascii_whitespace())
            {
                out.push((name.to_string(), v.to_string()));
            }
            i = next_i;
        } else {
            i += 1;
        }
    }
    out
}

pub fn parse_endpoint_from_cmdline(cmd: &str) -> Option<(u16, String)> {
    if cmd.trim().is_empty() {
        return None;
    }
    let hub_port = antigravity_flag(cmd, &["hub-port", "hub_port", "port"]);
    let csrf = if hub_port.is_none() {
        antigravity_flag(
            cmd,
            &["extension_server_csrf_token", "csrf_token", "csrfToken"],
        )
    } else {
        antigravity_flag(cmd, &["csrf_token", "csrfToken"])
    }?;
    let port_str = hub_port.or_else(|| antigravity_flag(cmd, &["extension_server_port"]))?;
    let port: u16 = port_str.parse().ok()?;
    if port == 0 || csrf.trim().is_empty() {
        return None;
    }
    Some((port, csrf))
}

pub fn parse_https_server_from_cmdline(cmd: &str) -> Option<(u16, String)> {
    if cmd.trim().is_empty() {
        return None;
    }
    let csrf = antigravity_flag(
        cmd,
        &["csrf_token", "csrfToken", "extension_server_csrf_token"],
    )?;
    let port_str = antigravity_flag(cmd, &["https_server_port", "https-server-port"])?;
    let port: u16 = port_str.parse().ok()?;
    if csrf.trim().is_empty() {
        return None;
    }
    Some((port, csrf))
}

/// Parses `lsof -nP -a -p <pid> -iTCP -sTCP:LISTEN -Ftn` output into `(url_host, port)` loopback listeners.
pub fn parse_lsof_listeners(output: &str) -> Vec<(String, u16)> {
    let mut found: Vec<(IpAddr, u16)> = Vec::new();
    let mut sock_type: Option<&str> = None;
    for raw in output.lines() {
        let line = raw.trim_end_matches('\r');
        if let Some(first) = line.as_bytes().first() {
            match first {
                b'p' | b'f' => {
                    sock_type = None;
                }
                b't' if line.len() > 1 => {
                    sock_type = Some(&line[1..]);
                }
                b'n' if line.len() > 1 => {
                    let name = &line[1..];
                    if name.contains("->") {
                        continue;
                    }
                    let Some(colon) = name.rfind(':') else {
                        continue;
                    };
                    if colon == 0 {
                        continue;
                    }
                    let host = name[..colon].trim_matches(|c| c == '[' || c == ']');
                    let Ok(port) = name[colon + 1..].parse::<u16>() else {
                        continue;
                    };
                    if port == 0 {
                        continue;
                    }
                    let addr = if host == "*" {
                        if sock_type == Some("IPv6") {
                            Some(IpAddr::V6(Ipv6Addr::LOCALHOST))
                        } else {
                            Some(IpAddr::V4(Ipv4Addr::LOCALHOST))
                        }
                    } else if host.eq_ignore_ascii_case("localhost") {
                        Some(IpAddr::V4(Ipv4Addr::LOCALHOST))
                    } else if let Ok(ip) = host.parse::<IpAddr>() {
                        loopback_for(ip)
                    } else {
                        None
                    };
                    if let Some(ip) = addr {
                        found.push((ip, port));
                    }
                }
                _ => {}
            }
        }
    }
    found.sort_by_key(|&(ip, port)| (port, matches!(ip, IpAddr::V6(_))));
    found.dedup();
    found
        .into_iter()
        .take(MAX_ENDPOINTS)
        .map(|(ip, port)| {
            let host = match ip {
                IpAddr::V4(v4) => v4.to_string(),
                IpAddr::V6(v6) => format!("[{v6}]"),
            };
            (host, port)
        })
        .collect()
}

fn loopback_for(ip: IpAddr) -> Option<IpAddr> {
    let plain = match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        v4 => v4,
    };
    if plain.is_loopback() {
        Some(plain)
    } else if plain.is_unspecified() {
        match plain {
            IpAddr::V4(_) => Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            IpAddr::V6(_) => Some(IpAddr::V6(Ipv6Addr::LOCALHOST)),
        }
    } else {
        None
    }
}

fn lsof_for_pid(pid: i32) -> Vec<(String, u16)> {
    if pid <= 0 {
        return Vec::new();
    }
    let lsof = if Path::new("/usr/sbin/lsof").is_file() {
        "/usr/sbin/lsof"
    } else {
        "lsof"
    };
    let Some(res) = run_command_bounded(
        lsof,
        &[
            "-nP",
            "-a",
            "-p",
            &pid.to_string(),
            "-iTCP",
            "-sTCP:LISTEN",
            "-Ftn",
        ],
        &[],
        Duration::from_secs(2),
        128 * 1024,
        false,
    ) else {
        return Vec::new();
    };
    parse_lsof_listeners(&res.stdout)
}

fn list_antigravity_processes() -> Vec<(&'static str, i32, String)> {
    let Some(res) = run_command_bounded(
        "/bin/ps",
        &["-axww", "-o", "pid=,comm=,args="],
        &[],
        Duration::from_secs(2),
        2 * 1024 * 1024,
        false,
    ) else {
        return Vec::new();
    };

    let mut matched: Vec<(usize, &'static str, i32, String)> = Vec::new();
    let mut seen: HashSet<(usize, i32)> = HashSet::new();
    for line in res.stdout.lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        let Some(pid_end) = trimmed.find(char::is_whitespace) else {
            continue;
        };
        let Ok(pid) = trimmed[..pid_end].parse::<i32>() else {
            continue;
        };
        let after_pid = trimmed[pid_end..].trim_start();
        let Some(comm_end) = after_pid.find(char::is_whitespace) else {
            continue;
        };
        let comm = &after_pid[..comm_end];
        let args = after_pid[comm_end..].trim();
        let Some((order, canonical)) = canonical_process_order(comm) else {
            continue;
        };
        if !seen.insert((order, pid)) {
            continue;
        }
        matched.push((order, canonical, pid, args.to_string()));
    }
    matched.sort_by_key(|(order, _, _, _)| *order);
    matched
        .into_iter()
        .map(|(_, canonical, pid, args)| (canonical, pid, args))
        .collect()
}

pub fn find_antigravity_endpoints() -> Vec<AntigravityEndpoint> {
    let procs = list_antigravity_processes();
    find_antigravity_endpoints_from(&procs, lsof_for_pid)
}

pub fn find_antigravity_endpoints_from<F>(
    candidates: &[(&str, i32, String)],
    mut listeners_for_pid: F,
) -> Vec<AntigravityEndpoint>
where
    F: FnMut(i32) -> Vec<(String, u16)>,
{
    let mut out = Vec::new();
    let mut seen_ep: HashSet<AntigravityEndpoint> = HashSet::new();
    let mut named: HashSet<(String, u16)> = HashSet::new();
    let mut dynamic: Vec<(i32, String)> = Vec::new();

    for (name, pid, cmd) in candidates {
        if *name != "agy" && !cmd.to_ascii_lowercase().contains("antigravity") {
            continue;
        }
        if let Some((port, csrf)) = parse_endpoint_from_cmdline(cmd) {
            named.insert(("127.0.0.1".to_string(), port));
            let ep = AntigravityEndpoint::http(port, csrf);
            if seen_ep.insert(ep.clone()) {
                out.push(ep);
            }
        }
        if let Some((port, csrf)) = parse_https_server_from_cmdline(cmd) {
            if port > 0 {
                named.insert(("127.0.0.1".to_string(), port));
                let ep = AntigravityEndpoint::https(port, csrf, "127.0.0.1".to_string());
                if seen_ep.insert(ep.clone()) {
                    out.push(ep);
                }
            } else if *pid > 0 {
                dynamic.push((*pid, csrf));
            }
        }
    }

    for (pid, csrf) in dynamic {
        for (host, port) in listeners_for_pid(pid) {
            if !named.contains(&(host.clone(), port)) {
                let ep = AntigravityEndpoint::https(port, csrf.clone(), host);
                if seen_ep.insert(ep.clone()) {
                    out.push(ep);
                }
            }
        }
    }
    out.truncate(MAX_ENDPOINTS);
    out
}

// ------------------------------------------------------------------ Loopback HTTP/HTTPS RPC

#[derive(Debug)]
struct LoopbackSelfSignedVerifier;

impl ServerCertVerifier for LoopbackSelfSignedVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        let allowed = match server_name {
            ServerName::IpAddress(ip) => IpAddr::from(*ip).is_loopback(),
            ServerName::DnsName(dns) => dns.as_ref().eq_ignore_ascii_case("localhost"),
            _ => false,
        };
        if allowed {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(TlsError::General(
                "refusing self-signed certificate for non-loopback host".to_string(),
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }

    #[allow(deprecated)]
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn is_loopback_host(host: &str) -> Option<IpAddr> {
    let bare = host.trim_matches(|c| c == '[' || c == ']');
    if bare.eq_ignore_ascii_case("localhost") {
        return Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
    }
    let ip: IpAddr = bare.parse().ok()?;
    ip.is_loopback().then_some(ip)
}

fn post_loopback_rpc(ep: &AntigravityEndpoint, method: &str, timeout: Duration) -> Option<Value> {
    let ip = is_loopback_host(&ep.host)?;
    let addr = SocketAddr::new(ip, ep.port);
    let stream = TcpStream::connect_timeout(&addr, timeout).ok()?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let req = format!(
        "POST /exa.language_server_pb.LanguageServerService/{method} HTTP/1.1\r\n\
         Host: {}:{}\r\n\
         X-Codeium-Csrf-Token: {}\r\n\
         Connect-Protocol-Version: 1\r\n\
         Content-Type: application/json\r\n\
         Content-Length: 2\r\n\
         Connection: close\r\n\r\n{{}}",
        ep.host, ep.port, ep.csrf_token
    );

    let raw_resp = match ep.scheme.as_str() {
        "http" => {
            let mut s = stream;
            s.write_all(req.as_bytes()).ok()?;
            s.flush().ok()?;
            read_bounded(&mut s, MAX_CLI_STDOUT_BYTES)
        }
        "https" => {
            #[allow(deprecated)]
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let cfg = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .ok()?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(LoopbackSelfSignedVerifier))
                .with_no_client_auth();
            let server_name = ServerName::from(ip);
            let conn = ClientConnection::new(Arc::new(cfg), server_name).ok()?;
            let mut tls = StreamOwned::new(conn, stream);
            tls.write_all(req.as_bytes()).ok()?;
            tls.flush().ok()?;
            read_bounded(&mut tls, MAX_CLI_STDOUT_BYTES)
        }
        _ => return None,
    }?;

    parse_http_json_body(&raw_resp)
}

fn read_bounded<R: Read>(r: &mut R, limit: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let take = n.min(limit.saturating_sub(out.len()));
                out.extend_from_slice(&buf[..take]);
                if out.len() >= limit {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => {
                if out.is_empty() {
                    return None;
                }
                break;
            }
        }
    }
    Some(out)
}

fn parse_http_json_body(raw: &[u8]) -> Option<Value> {
    let header_end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..header_end]).ok()?;
    let status_line = head.lines().next()?;
    let status: u16 = status_line.split_whitespace().nth(1)?.parse().ok()?;
    if !(200..300).contains(&status) {
        return None;
    }
    let is_chunked = head.lines().any(|l| {
        let lower = l.to_ascii_lowercase();
        lower.starts_with("transfer-encoding:") && lower.contains("chunked")
    });
    let body = &raw[header_end + 4..];
    if is_chunked {
        let decoded = decode_chunked(body)?;
        serde_json::from_slice::<Value>(&decoded).ok()
    } else {
        serde_json::from_slice::<Value>(body).ok()
    }
}

fn decode_chunked(mut data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    while !data.is_empty() {
        let crlf = data.windows(2).position(|w| w == b"\r\n")?;
        let size_str = std::str::from_utf8(&data[..crlf])
            .ok()?
            .split(';')
            .next()?
            .trim();
        let size = usize::from_str_radix(size_str, 16).ok()?;
        data = &data[crlf + 2..];
        if size == 0 {
            break;
        }
        if data.len() < size {
            return None;
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size..];
        if data.starts_with(b"\r\n") {
            data = &data[2..];
        }
    }
    Some(out)
}

pub fn read_antigravity_endpoints(
    endpoints: &[AntigravityEndpoint],
    per_endpoint: Duration,
) -> Option<QuotaProvider> {
    let budget = (per_endpoint * 2).max(Duration::from_secs(10));
    let started = Instant::now();
    for ep in endpoints.iter().take(MAX_ENDPOINTS) {
        if started.elapsed() >= budget {
            break;
        }
        let rem = budget.saturating_sub(started.elapsed()).min(per_endpoint);
        let summary = post_loopback_rpc(ep, "RetrieveUserQuotaSummary", rem);
        let mut limits = summary
            .as_ref()
            .map(parse_antigravity_limits)
            .unwrap_or_default();
        let rem2 = budget.saturating_sub(started.elapsed()).min(per_endpoint);
        let status = if rem2 > Duration::from_millis(50) {
            post_loopback_rpc(ep, "GetUserStatus", rem2)
        } else {
            None
        };
        let plan = status.as_ref().and_then(parse_antigravity_plan);
        if limits.is_empty()
            && let Some(ref st) = status
        {
            limits = parse_antigravity_legacy_limits(st);
        }
        if !limits.is_empty() {
            return Some(QuotaProvider {
                id: "antigravity".to_string(),
                name: "Antigravity".to_string(),
                plan: plan.unwrap_or_else(|| "Antigravity".to_string()),
                limits,
                extra: None,
                updated_at: Some(now_epoch_ms()),
                error: None,
                codex: None,
                source: "local".to_string(),
            });
        }
    }
    None
}

// ------------------------------------------------------------------ agy CLI fallback

pub fn find_antigravity_cli() -> Option<PathBuf> {
    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let cand = dir.join("agy");
            if is_executable(&cand) {
                return Some(cand);
            }
        }
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut candidates = Vec::new();
    if let Some(ref h) = home {
        candidates.push(h.join(".local/bin/agy"));
        candidates.push(h.join(".gemini/bin/agy"));
    }
    candidates.push(PathBuf::from("/opt/homebrew/bin/agy"));
    candidates.push(PathBuf::from("/usr/local/bin/agy"));
    candidates.push(PathBuf::from(
        "/Applications/Antigravity.app/Contents/Resources/app/bin/agy",
    ));
    candidates.into_iter().find(|p| is_executable(p))
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
}

fn antigravity_installed_here() -> bool {
    if find_antigravity_cli().is_some() {
        return true;
    }
    if Path::new("/Applications/Antigravity.app").is_dir() {
        return true;
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from)
        && (home.join(".gemini/antigravity").is_dir()
            || home.join(".gemini/antigravity-cli").is_dir()
            || home.join("Applications/Antigravity.app").is_dir())
    {
        return true;
    }
    false
}

pub fn is_antigravity_auth_prompt(text: &str, allow_json: bool) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    if !allow_json && trimmed.starts_with('{') {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.contains("authentication required")
        || lower.contains("please visit the url to log in")
        || lower.contains("waiting for authentication")
        || lower.contains("paste the authorization code")
}

fn parse_version_ge_1_1_11(raw: &str) -> bool {
    let cleaned = raw.trim().trim_start_matches('v');
    let mut parts = cleaned
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .next()
        .unwrap_or("")
        .split('.');
    let major: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let minor: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let patch: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (major, minor, patch) >= (1, 1, 11)
}

struct CmdOutput {
    exit_code: Option<i32>,
    stdout: String,
    stderr: String,
    auth_detected: bool,
}

fn run_command_bounded(
    program: &str,
    args: &[&str],
    envs: &[(&str, &str)],
    timeout: Duration,
    max_stdout: usize,
    detect_auth: bool,
) -> Option<CmdOutput> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .current_dir("/tmp");
    for &(k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().ok()?;
    let mut out_pipe = child.stdout.take()?;
    let mut err_pipe = child.stderr.take()?;

    let auth_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stdout_is_json = Arc::new(std::sync::atomic::AtomicBool::new(false));

    let af1 = Arc::clone(&auth_flag);
    let sj1 = Arc::clone(&stdout_is_json);
    let out_handle = std::thread::spawn(move || {
        read_pipe_watch(&mut out_pipe, max_stdout, false, detect_auth, &af1, &sj1)
    });
    let af2 = Arc::clone(&auth_flag);
    let sj2 = Arc::clone(&stdout_is_json);
    let err_handle = std::thread::spawn(move || {
        read_pipe_watch(
            &mut err_pipe,
            MAX_CLI_STDERR_BYTES,
            true,
            detect_auth,
            &af2,
            &sj2,
        )
    });

    let start = Instant::now();
    let mut exit_code = None;
    loop {
        if let Ok(Some(st)) = child.try_wait() {
            exit_code = st.code();
            break;
        }
        if (detect_auth && auth_flag.load(std::sync::atomic::Ordering::Relaxed))
            || start.elapsed() >= timeout
        {
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    Some(CmdOutput {
        exit_code,
        stdout,
        stderr,
        auth_detected: auth_flag.load(std::sync::atomic::Ordering::Relaxed),
    })
}

fn read_pipe_watch<R: Read>(
    pipe: &mut R,
    max_bytes: usize,
    allow_json: bool,
    detect_auth: bool,
    auth_flag: &std::sync::atomic::AtomicBool,
    stdout_is_json: &std::sync::atomic::AtomicBool,
) -> String {
    let mut buf = [0u8; 4096];
    let mut acc = Vec::new();
    let mut checked_json = false;
    loop {
        match pipe.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let take = n.min(max_bytes.saturating_sub(acc.len()));
                acc.extend_from_slice(&buf[..take]);
                if detect_auth && !allow_json && !checked_json {
                    let s = String::from_utf8_lossy(&acc);
                    let trimmed = s.trim_start();
                    if !trimmed.is_empty() {
                        checked_json = true;
                        if trimmed.starts_with('{') {
                            stdout_is_json.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                }
                if detect_auth
                    && !auth_flag.load(std::sync::atomic::Ordering::Relaxed)
                    && (allow_json || !stdout_is_json.load(std::sync::atomic::Ordering::Relaxed))
                {
                    let tail_start = acc.len().saturating_sub(512);
                    let tail = String::from_utf8_lossy(&acc[tail_start..]);
                    if is_antigravity_auth_prompt(&tail, true)
                        && !stdout_is_json.load(std::sync::atomic::Ordering::Relaxed)
                    {
                        auth_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                        break;
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&acc).into_owned()
}

pub fn read_antigravity_cli(cli_path: &Path) -> AntigravityCliRead {
    let prog = cli_path.to_string_lossy();
    let envs = [
        ("AGY_CLI_DISABLE_AUTO_UPDATE", "true"),
        ("BROWSER", "false"),
        ("SSH_CONNECTION", "127.0.0.1 1 127.0.0.1 22"),
        ("SSH_CLIENT", "127.0.0.1 1 22"),
    ];

    let Some(ver) = run_command_bounded(
        &prog,
        &["--version"],
        &envs,
        Duration::from_secs(3),
        4096,
        true,
    ) else {
        return AntigravityCliRead {
            outcome: AntigravityCliOutcome::Unavailable,
            provider: None,
        };
    };
    if ver.auth_detected
        || is_antigravity_auth_prompt(&ver.stdout, false)
        || is_antigravity_auth_prompt(&ver.stderr, true)
    {
        return AntigravityCliRead {
            outcome: AntigravityCliOutcome::AuthRequired,
            provider: None,
        };
    }
    if ver.exit_code != Some(0) || !parse_version_ge_1_1_11(&ver.stdout) {
        return AntigravityCliRead {
            outcome: AntigravityCliOutcome::Unavailable,
            provider: None,
        };
    }

    let Some(usage) = run_command_bounded(
        &prog,
        &[
            "-p",
            "/usage",
            "--output-format",
            "json",
            "--print-timeout",
            "15s",
        ],
        &envs,
        Duration::from_secs(20),
        MAX_CLI_STDOUT_BYTES,
        true,
    ) else {
        return AntigravityCliRead {
            outcome: AntigravityCliOutcome::Unavailable,
            provider: None,
        };
    };

    // Valid structured usage reply wins over any sign-in wording on stderr (#1535).
    if let Some(limits) = parse_antigravity_cli_usage(&usage.stdout) {
        return AntigravityCliRead {
            outcome: AntigravityCliOutcome::Ok,
            provider: Some(QuotaProvider {
                id: "antigravity".to_string(),
                name: "Antigravity".to_string(),
                plan: "Antigravity".to_string(),
                limits,
                extra: None,
                updated_at: Some(now_epoch_ms()),
                error: None,
                codex: None,
                source: "local".to_string(),
            }),
        };
    }

    if usage.auth_detected
        || is_antigravity_auth_prompt(&usage.stdout, false)
        || is_antigravity_auth_prompt(&usage.stderr, true)
    {
        return AntigravityCliRead {
            outcome: AntigravityCliOutcome::AuthRequired,
            provider: None,
        };
    }

    AntigravityCliRead {
        outcome: AntigravityCliOutcome::Unavailable,
        provider: None,
    }
}

pub fn parse_antigravity_cli_usage(output: &str) -> Option<Vec<QuotaLimit>> {
    let trimmed = output.trim_start();
    if trimmed.is_empty() || output.len() > MAX_CLI_STDOUT_BYTES || !trimmed.starts_with('{') {
        return None;
    }
    let doc: Value = serde_json::from_str(trimmed).ok()?;
    if doc.get("status").and_then(Value::as_str) != Some("SUCCESS") {
        return None;
    }
    if doc
        .get("command")
        .and_then(|c| c.get("name"))
        .and_then(Value::as_str)
        != Some("usage")
    {
        return None;
    }
    let limits = parse_antigravity_limits(&doc);
    (!limits.is_empty()).then_some(limits)
}

// ------------------------------------------------------------------ JSON parsers

pub fn parse_antigravity_plan(root: &Value) -> Option<String> {
    let u = root
        .get("userStatus")
        .filter(|v| v.is_object())
        .unwrap_or(root);
    let plan_name = u
        .get("planStatus")
        .and_then(|p| p.get("planInfo"))
        .and_then(|i| i.get("planName"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(name) = plan_name {
        return Some(name.to_string());
    }
    u.get("userTier")
        .and_then(|t| t.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub fn parse_antigravity_limits(root: &Value) -> Vec<QuotaLimit> {
    let mut resp = root
        .get("response")
        .filter(|v| v.is_object())
        .unwrap_or(root);
    if let Some(command) = root.get("command") {
        if root.get("status").and_then(Value::as_str) != Some("SUCCESS")
            || command.get("name").and_then(Value::as_str) != Some("usage")
        {
            return Vec::new();
        }
        resp = match command.get("data") {
            Some(d) => d,
            None => return Vec::new(),
        };
    }

    let Some(groups) = resp.get("groups").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut list = Vec::new();

    for g in groups {
        let group_name = g
            .get("displayName")
            .or_else(|| g.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let lower_group = group_name.to_ascii_lowercase();
        let group_prefix = if lower_group.contains("gemini") {
            "Gemini"
        } else if lower_group.contains("claude") || lower_group.contains("gpt") {
            "Claude/GPT"
        } else {
            group_name.trim()
        };

        let Some(buckets) = g.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        for b in buckets {
            if b.get("disabled").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let bucket_id = b
                .get("bucketId")
                .or_else(|| b.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let window = b.get("window").and_then(Value::as_str).unwrap_or("");
            let id_lower = bucket_id.to_ascii_lowercase();
            let is_5h = window == "5h" || id_lower.contains("5h");
            let is_weekly = window == "weekly" || id_lower.contains("weekly");

            let (label, window_sec) = if is_5h {
                let lbl = if !group_prefix.is_empty() {
                    format!("5-hour ({group_prefix})")
                } else {
                    "5-hour session".to_string()
                };
                (lbl, Some(5 * 3600))
            } else if is_weekly {
                let lbl = if !group_prefix.is_empty() {
                    format!("Weekly ({group_prefix})")
                } else {
                    "Weekly".to_string()
                };
                (lbl, Some(7 * 86400))
            } else {
                let lbl = b
                    .get("displayName")
                    .or_else(|| b.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or(bucket_id)
                    .to_string();
                (lbl, None)
            };

            let rem = b
                .get("remaining")
                .and_then(|r| r.get("remainingFraction"))
                .and_then(Value::as_f64)
                .or_else(|| b.get("remainingFraction").and_then(Value::as_f64))
                .or_else(|| b.get("remaining_fraction").and_then(Value::as_f64));
            let Some(rem) = rem.filter(|&r| r.is_finite() && (0.0..=1.0).contains(&r)) else {
                continue;
            };
            let used_pct = (((1.0 - rem) * 100.0) * 10.0).round() / 10.0;
            let resets_at = b
                .get("resetTime")
                .or_else(|| b.get("reset_time"))
                .and_then(Value::as_str)
                .and_then(parse_iso_ms);
            let severity = if used_pct >= 95.0 {
                "critical"
            } else if used_pct >= 80.0 {
                "warning"
            } else {
                "normal"
            };

            list.push(QuotaLimit {
                label,
                percent: used_pct,
                resets_at,
                window_sec,
                severity: severity.to_string(),
                reset_description: None,
                delta_percent: None,
                expected_percent: None,
                pace_on_track: None,
            });
        }
    }

    list.sort_by_key(|l| {
        let lower = l.label.to_ascii_lowercase();
        let group_rank = if lower.contains("claude") || lower.contains("gpt") {
            1u8
        } else {
            0u8
        };
        (group_rank, l.window_sec.unwrap_or(i64::MAX))
    });
    list
}

pub fn parse_antigravity_legacy_limits(root: &Value) -> Vec<QuotaLimit> {
    let Some(models) = root
        .get("userStatus")
        .and_then(|u| u.get("cascadeModelConfigData"))
        .and_then(|c| c.get("clientModelConfigs"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for model in models {
        let Some(label) = model
            .get("label")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(quota) = model.get("quotaInfo") else {
            continue;
        };
        let Some(rem) = quota
            .get("remainingFraction")
            .and_then(Value::as_f64)
            .filter(|&r| r.is_finite() && (0.0..=1.0).contains(&r))
        else {
            continue;
        };
        let pct = (((1.0 - rem) * 100.0) * 10.0).round() / 10.0;
        let resets_at = quota
            .get("resetTime")
            .and_then(Value::as_str)
            .and_then(parse_iso_ms);
        let severity = if pct >= 95.0 {
            "critical"
        } else if pct >= 80.0 {
            "warning"
        } else {
            "normal"
        };
        list.push(QuotaLimit {
            label: label.to_string(),
            percent: pct,
            resets_at,
            window_sec: None,
            severity: severity.to_string(),
            reset_description: None,
            delta_percent: None,
            expected_percent: None,
            pace_on_track: None,
        });
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn parses_cli_usage_groups_and_skips_disabled_buckets() {
        let raw = r#"{
            "status":"SUCCESS",
            "command":{
                "name":"usage",
                "data":{
                    "groups":[
                        {
                            "name":"Gemini Models",
                            "buckets":[
                                {"id":"gemini-weekly","window":"weekly","remaining_fraction":0.8148,"reset_time":"2026-12-13T00:09:03Z"},
                                {"id":"gemini-5h","window":"5h","remaining_fraction":0.9073,"reset_time":"2026-12-12T06:49:42Z"},
                                {"id":"gemini-paused","window":"5h","disabled":true,"remaining_fraction":0.0}
                            ]
                        },
                        {
                            "name":"Claude and GPT models",
                            "buckets":[
                                {"id":"3p-weekly","window":"weekly","remaining_fraction":1},
                                {"id":"3p-5h","window":"5h","remaining_fraction":0.15}
                            ]
                        }
                    ]
                }
            }
        }"#;
        let limits = parse_antigravity_cli_usage(raw).expect("limits");
        assert_eq!(limits.len(), 4);
        assert_eq!(limits[0].label, "5-hour (Gemini)");
        assert_eq!(limits[0].percent, 9.3);
        assert_eq!(limits[0].window_sec, Some(18000));
        assert_eq!(limits[1].label, "Weekly (Gemini)");
        assert_eq!(limits[1].percent, 18.5);
        assert_eq!(limits[1].window_sec, Some(604800));
        assert_eq!(limits[2].label, "5-hour (Claude/GPT)");
        assert_eq!(limits[2].percent, 85.0);
        assert_eq!(limits[2].severity, "warning");
        assert_eq!(limits[3].label, "Weekly (Claude/GPT)");
        assert_eq!(limits[3].percent, 0.0);
    }

    #[test]
    fn parses_cmdline_flags_and_lsof_listeners_and_priority() {
        let cmd1 = "/bin/language_server --override_ide_name antigravity --hub-port 51234 --csrf_token tok123 --https_server_port 0";
        assert_eq!(
            parse_endpoint_from_cmdline(cmd1),
            Some((51234, "tok123".to_string()))
        );
        assert_eq!(
            parse_https_server_from_cmdline(cmd1),
            Some((0, "tok123".to_string()))
        );

        let lsof = "p1086\nf3\ntIPv4\nn127.0.0.1:51234\nf4\ntIPv6\nn[::1]:52000\nf5\ntIPv4\nn*:51999\nf6\ntIPv4\nn127.0.0.1:51999->127.0.0.1:60000\n";
        let listeners = parse_lsof_listeners(lsof);
        assert_eq!(
            listeners,
            vec![
                ("127.0.0.1".to_string(), 51234),
                ("127.0.0.1".to_string(), 51999),
                ("[::1]".to_string(), 52000),
            ]
        );

        let eps =
            find_antigravity_endpoints_from(&[("language_server", 1086, cmd1.to_string())], |_| {
                listeners.clone()
            });
        // Named 127.0.0.1:51234 comes first as HTTP; dynamic skips already-named 51234 and adds 51999 & [::1]:52000 as HTTPS
        assert_eq!(eps.len(), 3);
        assert_eq!(
            eps[0],
            AntigravityEndpoint::http(51234, "tok123".to_string())
        );
        assert_eq!(
            eps[1],
            AntigravityEndpoint::https(51999, "tok123".to_string(), "127.0.0.1".to_string())
        );
        assert_eq!(
            eps[2],
            AntigravityEndpoint::https(52000, "tok123".to_string(), "[::1]".to_string())
        );
    }

    #[test]
    fn reads_local_http_rpc_endpoint_end_to_end() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                assert!(req.contains("X-Codeium-Csrf-Token: secret-csrf"));
                let body = if req.contains("RetrieveUserQuotaSummary") {
                    r#"{"response":{"groups":[{"displayName":"Gemini Models","buckets":[{"bucketId":"5h","window":"5h","remaining":{"remainingFraction":0.75},"resetTime":"2026-12-12T10:00:00Z"}]}]}}"#
                } else {
                    r#"{"userStatus":{"planStatus":{"planInfo":{"planName":"Ultra"}}}}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let ep = AntigravityEndpoint::http(port, "secret-csrf".to_string());
        let provider =
            read_antigravity_endpoints(&[ep], Duration::from_secs(2)).expect("rpc provider");
        server.join().unwrap();

        assert_eq!(provider.id, "antigravity");
        assert_eq!(provider.plan, "Ultra");
        assert_eq!(provider.limits.len(), 1);
        assert_eq!(provider.limits[0].label, "5-hour (Gemini)");
        assert_eq!(provider.limits[0].percent, 25.0);
    }

    #[test]
    fn auth_prompt_and_version_check_and_config_gate_work() {
        assert!(is_antigravity_auth_prompt(
            "Authentication required. Please visit the URL to log in.",
            false
        ));
        assert!(!is_antigravity_auth_prompt(
            r#"{"status":"SUCCESS"}"#,
            false
        ));
        assert!(parse_version_ge_1_1_11("1.5.29"));
        assert!(parse_version_ge_1_1_11("v1.1.11"));
        assert!(!parse_version_ge_1_1_11("1.1.10"));

        let cfg: Value = serde_json::json!({
            "codexBar": { "providers": ["claude", "codex", "antigravity"] },
            "pages": [{ "enabled": true, "widgets": [{ "type": "codexbar" }] }]
        });
        assert!(show_antigravity_quota(cfg.as_object().unwrap()));

        let cfg_off: Value = serde_json::json!({
            "codexBar": { "providers": ["claude", "codex"] },
            "pages": [{ "enabled": true, "widgets": [{ "type": "codexbar" }] }]
        });
        assert!(!show_antigravity_quota(cfg_off.as_object().unwrap()));
    }
}
