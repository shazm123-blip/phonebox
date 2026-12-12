//! Shared CLI resolution, bounded subprocess execution, secure HTTPS GET via `/usr/bin/curl -K -`
//! (passing secrets only through stdin, never in `argv`), SHA-256 fingerprinting, atomic 0600 file
//! writes, and Smart-Stack-aware widget config inspection (`Config.cs` + `StackWidgets.cs`).

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::time_util::now_epoch_ms;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

pub const USER_AGENT: &str = concat!("PhoneBox/", "0.11.0");

/// Finds an executable by name across `PATH` plus common macOS Homebrew / user bin locations
/// so Finder-launched `/Applications/PhoneBox.app` finds `gh`, `codex`, `codexbar`, `agy`, etc.
pub fn resolve_cli_path(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            if !dir.as_os_str().is_empty() {
                dirs.push(dir);
            }
        }
    }
    let home = pb_config::paths::home_dir();
    for extra in [
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        home.join(".local").join("bin"),
        home.join(".antigravity").join("antigravity").join("bin"),
        home.join(".npm-global").join("bin"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/bin"),
    ] {
        if !dirs.contains(&extra) {
            dirs.push(extra);
        }
    }
    for dir in dirs {
        let candidate = dir.join(name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .map(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Output of a bounded subprocess invocation.
#[derive(Debug, Clone)]
pub struct CmdOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Runs a subprocess with a wall-clock timeout and bounded stdout/stderr buffers, killing it on timeout.
/// Blocks event-driven on pipe EOF (zero polling wakeups while the child executes).
pub fn run_command_bounded(
    exe: &Path,
    args: &[&str],
    timeout: Duration,
    max_stdout: usize,
    max_stderr: usize,
) -> Result<CmdOutput, String> {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn {}: {e}", exe.display()))?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let (out_tx, out_rx) = std::sync::mpsc::sync_channel(1);
    let (err_tx, err_rx) = std::sync::mpsc::sync_channel(1);
    let out_handle = thread::spawn(move || {
        let _ = out_tx.send(read_pipe_bounded(stdout_pipe, max_stdout));
    });
    let err_handle = thread::spawn(move || {
        let _ = err_tx.send(read_pipe_bounded(stderr_pipe, max_stderr));
    });

    let deadline = Instant::now() + timeout;
    let out_bytes = match out_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(b) => b,
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_handle.join();
            let _ = err_handle.join();
            return Err("command timed out".to_string());
        }
    };
    let err_bytes = match err_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(b) => b,
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_handle.join();
            let _ = err_handle.join();
            return Err("command timed out".to_string());
        }
    };
    let _ = out_handle.join();
    let _ = err_handle.join();

    let st = wait_child_after_eof(&mut child, deadline).map_err(|timed_out| {
        if timed_out {
            "command timed out".to_string()
        } else {
            "wait failed".to_string()
        }
    })?;
    Ok(CmdOutput {
        exit_code: st.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&err_bytes).into_owned(),
    })
}

/// Reaps `child` after stdout & stderr pipes reached EOF (typically immediate on the first `try_wait`).
fn wait_child_after_eof(
    child: &mut std::process::Child,
    deadline: Instant,
) -> Result<std::process::ExitStatus, bool> {
    let mut backoff_ms = 1u64;
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return Ok(st),
            Ok(None) => {
                let rem = deadline.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(true);
                }
                thread::sleep(rem.min(Duration::from_millis(backoff_ms)));
                backoff_ms = (backoff_ms * 2).min(20);
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(false);
            }
        }
    }
}

fn read_pipe_bounded<R: Read>(pipe: Option<R>, max_bytes: usize) -> Vec<u8> {
    let Some(mut reader) = pipe else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                let rem = max_bytes.saturating_sub(out.len());
                if rem > 0 {
                    out.extend_from_slice(&chunk[..n.min(rem)]);
                }
            }
            Err(_) => break,
        }
    }
    out
}

/// Runs macOS `security find-generic-password` read-only with a short timeout.
pub fn macos_keychain_find_generic_password(
    service: &str,
    account: Option<&str>,
) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let mut args = vec!["find-generic-password", "-s", service];
        if let Some(acc) = account {
            args.push("-a");
            args.push(acc);
        }
        args.push("-w");
        let out = run_command_bounded(
            Path::new("/usr/bin/security"),
            &args,
            Duration::from_secs(4),
            64 * 1024,
            8 * 1024,
        )
        .ok()?;
        if out.exit_code != 0 {
            return None;
        }
        let trimmed = out.stdout.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (service, account);
        None
    }
}

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: String,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    pub fn retry_after(&self) -> Option<Duration> {
        self.header("retry-after").and_then(parse_retry_after)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    Offline(String),
    TooLarge,
    Other(String),
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HttpError::Offline(m) | HttpError::Other(m) => f.write_str(m),
            HttpError::TooLarge => f.write_str("response exceeded maximum size"),
        }
    }
}

/// Performs an outbound HTTP/HTTPS GET using the native Keep-Alive + `rustls` session pool
/// (0 subprocess forks, 0 disk temp files), falling back transparently to `/usr/bin/curl -K -`
/// only when a system proxy environment variable or forced compressed response applies.
pub fn http_get(
    url: &str,
    headers: &[(&str, &str)],
    timeout: Duration,
    max_body_bytes: usize,
) -> Result<HttpResponse, HttpError> {
    let connect_timeout = Duration::from_secs(timeout.as_secs().clamp(1, 10));
    let native_req = crate::http_pool::NativeRequest {
        method: "GET",
        url,
        headers,
        body: None,
        user_agent: USER_AGENT,
        timeout,
        connect_timeout,
        max_body_bytes,
        allow_redirects: None,
        no_proxy: false,
        resolve_ip: None,
        insecure_tls: false,
        allow_body_truncation: false,
    };
    match crate::http_pool::native_fetch(&native_req) {
        Ok(resp) => {
            return Ok(HttpResponse {
                status: resp.status,
                headers: resp.headers,
                body: String::from_utf8_lossy(&resp.body).into_owned(),
            });
        }
        Err(crate::http_pool::NativeError::FallbackToCurl) => {}
        Err(crate::http_pool::NativeError::TooLarge) => return Err(HttpError::TooLarge),
        Err(crate::http_pool::NativeError::Timeout) => {
            return Err(HttpError::Offline("request timed out".to_string()));
        }
        Err(
            crate::http_pool::NativeError::Dns(msg) | crate::http_pool::NativeError::Refused(msg),
        ) => return Err(HttpError::Offline(msg)),
        Err(
            crate::http_pool::NativeError::Tls(msg) | crate::http_pool::NativeError::Other(msg),
        ) => return Err(HttpError::Other(msg)),
    }

    let connect_secs = timeout.as_secs().clamp(1, 10);
    let max_secs = timeout.as_secs().max(1);

    let mut cfg = String::new();
    cfg.push_str(&format!("url = {}\n", curl_quote(url)));
    let has_ua = headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("user-agent"));
    if !has_ua {
        cfg.push_str(&format!("user-agent = {}\n", curl_quote(USER_AGENT)));
    }
    for (k, v) in headers {
        let hv = format!("{k}: {v}");
        cfg.push_str(&format!("header = {}\n", curl_quote(&hv)));
    }

    let mut child = Command::new("/usr/bin/curl")
        .args([
            "-sS",
            "-i",
            "--no-buffer",
            "--max-redirs",
            "0",
            "--connect-timeout",
            &connect_secs.to_string(),
            "--max-time",
            &max_secs.to_string(),
            "-K",
            "-",
        ])
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| HttpError::Other(format!("could not spawn curl: {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(cfg.as_bytes());
    }

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    // Allow up to 32 KiB for response headers plus max_body_bytes + 1 sentinel byte.
    let read_cap = max_body_bytes.saturating_add(32 * 1024 + 1);
    let (out_tx, out_rx) = std::sync::mpsc::sync_channel(1);
    let (err_tx, err_rx) = std::sync::mpsc::sync_channel(1);
    let out_handle = thread::spawn(move || {
        let _ = out_tx.send(read_pipe_bounded(stdout_pipe, read_cap));
    });
    let err_handle = thread::spawn(move || {
        let _ = err_tx.send(read_pipe_bounded(stderr_pipe, 16 * 1024));
    });

    let hard_deadline = Instant::now() + timeout + Duration::from_secs(3);
    let raw = match out_rx.recv_timeout(hard_deadline.saturating_duration_since(Instant::now())) {
        Ok(b) => b,
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_handle.join();
            let _ = err_handle.join();
            return Err(HttpError::Offline("request timed out".to_string()));
        }
    };
    let err_bytes =
        match err_rx.recv_timeout(hard_deadline.saturating_duration_since(Instant::now())) {
            Ok(b) => b,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(HttpError::Offline("request timed out".to_string()));
            }
        };
    let _ = out_handle.join();
    let _ = err_handle.join();

    let st = wait_child_after_eof(&mut child, hard_deadline).map_err(|timed_out| {
        if timed_out {
            HttpError::Offline("request timed out".to_string())
        } else {
            HttpError::Other("curl wait error".to_string())
        }
    })?;
    let code = st.code().unwrap_or(-1);
    if code != 0 {
        let msg = String::from_utf8_lossy(&err_bytes)
            .lines()
            .next()
            .unwrap_or("network error")
            .trim()
            .to_string();
        // curl exit codes: 6=DNS, 7=connect failed, 28=timeout, 56=recv failure
        return if matches!(code, 6 | 7 | 28 | 56) {
            Err(HttpError::Offline(msg))
        } else {
            Err(HttpError::Other(msg))
        };
    }

    parse_raw_http_response(&raw, max_body_bytes)
}

fn curl_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\r' | '\n' => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Parses `curl -i` output, skipping intermediate proxy `200 Connection established` or `1xx` header blocks.
pub fn parse_raw_http_response(
    raw: &[u8],
    max_body_bytes: usize,
) -> Result<HttpResponse, HttpError> {
    let mut offset = 0usize;
    let (final_status, final_headers) = loop {
        let rest = &raw[offset..];
        let Some((hdr_end, sep_len)) = find_header_end(rest) else {
            return Err(HttpError::Other("malformed HTTP response".to_string()));
        };
        let hdr_text = String::from_utf8_lossy(&rest[..hdr_end]);
        let mut lines = hdr_text.lines();
        let status_line = lines.next().unwrap_or("").trim();
        let status = parse_http_status_line(status_line)
            .ok_or_else(|| HttpError::Other("invalid HTTP status line".to_string()))?;

        let mut headers = HashMap::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim().to_string();
                headers.insert(key, val);
            }
        }
        offset += hdr_end + sep_len;
        let is_intermediate = (100..200).contains(&status)
            || (status == 200
                && status_line
                    .to_ascii_lowercase()
                    .contains("connection established"));
        if is_intermediate && raw[offset..].starts_with(b"HTTP/") {
            continue;
        }
        break (status, headers);
    };

    let body_bytes = &raw[offset..];
    if body_bytes.len() > max_body_bytes {
        return Err(HttpError::TooLarge);
    }
    Ok(HttpResponse {
        status: final_status,
        headers: final_headers,
        body: String::from_utf8_lossy(body_bytes).into_owned(),
    })
}

fn find_header_end(buf: &[u8]) -> Option<(usize, usize)> {
    for i in 0..buf.len() {
        if i + 4 <= buf.len() && &buf[i..i + 4] == b"\r\n\r\n" {
            return Some((i, 4));
        }
        if i + 2 <= buf.len() && &buf[i..i + 2] == b"\n\n" {
            return Some((i, 2));
        }
    }
    None
}

fn parse_http_status_line(line: &str) -> Option<u16> {
    let mut parts = line.split_whitespace();
    let proto = parts.next()?;
    if !proto.starts_with("HTTP/") {
        return None;
    }
    parts.next()?.parse::<u16>().ok()
}

/// Parses an HTTP `Retry-After` header (delta seconds or RFC 2822 / IMF-fixdate).
pub fn parse_retry_after(raw: &str) -> Option<Duration> {
    let s = raw.trim();
    if let Ok(secs) = s.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    if let Ok(dt) = time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc2822) {
        let target_ms = dt.unix_timestamp() * 1000;
        let now_ms = now_epoch_ms();
        let diff = (target_ms - now_ms).max(0) as u64;
        return Some(Duration::from_millis(diff));
    }
    None
}

/// SHA-256 hex digest prefix (never logs or stores raw credentials).
pub fn sha256_hex_prefix(input: &str, chars: usize, upper: bool) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let encoded = if upper {
        hex::encode_upper(digest)
    } else {
        hex::encode(digest)
    };
    encoded.chars().take(chars).collect()
}

/// Atomically writes `text` to `path` with mode 0600 on Unix.
pub fn write_atomic_private(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("pb-{}-{seq}.tmp", std::process::id()));
    let write_res = (|| -> std::io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(format!("write failed: {e}"));
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("rename failed: {e}"));
    }
    Ok(())
}

/// Formats epoch milliseconds as local `HH:mm` for rate-limit messages.
pub fn format_local_hhmm(epoch_ms: i64) -> String {
    let secs = epoch_ms.div_euclid(1000);
    let Ok(utc) = time::OffsetDateTime::from_unix_timestamp(secs) else {
        return "--:--".to_string();
    };
    let local = match time::UtcOffset::current_local_offset() {
        Ok(off) => utc.to_offset(off),
        Err(_) => utc,
    };
    format!("{:02}:{:02}", local.hour(), local.minute())
}

/// Returns today's local `YYYY-MM-DD` date (`time::Date`).
pub fn local_today() -> time::Date {
    let now = time::OffsetDateTime::now_utc();
    match time::UtcOffset::current_local_offset() {
        Ok(off) => now.to_offset(off).date(),
        Err(_) => now.date(),
    }
}

/// Normalized widget view including Smart Stack child cards (`Config.cs` + `StackWidgets.cs`).
#[derive(Debug, Clone)]
pub struct ActiveWidget {
    pub wtype: String,
    pub options: Map<String, Value>,
}

impl ActiveWidget {
    pub fn opt(&self, key: &str) -> Option<&Value> {
        self.options.get(key)
    }

    pub fn opt_bool(&self, key: &str) -> Option<bool> {
        self.options.get(key).and_then(Value::as_bool)
    }

    pub fn opt_str(&self, key: &str) -> Option<&str> {
        self.options.get(key).and_then(Value::as_str)
    }
}

/// Returns every enabled widget across enabled pages, expanding Smart Stack (`type == "stack"`) children.
pub fn enabled_widgets(cfg: &Map<String, Value>) -> Vec<ActiveWidget> {
    let mut out = Vec::new();
    let Some(pages) = cfg.get("pages").and_then(Value::as_array) else {
        return out;
    };
    for page in pages {
        let Some(pobj) = page.as_object() else {
            continue;
        };
        if pobj.get("enabled").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let Some(widgets) = pobj.get("widgets").and_then(Value::as_array) else {
            continue;
        };
        for w in widgets {
            let Some(wobj) = w.as_object() else {
                continue;
            };
            let Some(wtype) = wobj.get("type").and_then(Value::as_str) else {
                continue;
            };
            let opts = wobj
                .get("options")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if wtype == "stack" {
                let raw_children = opts.get("widgets").cloned();
                let children_val = match raw_children {
                    Some(Value::String(s)) => serde_json::from_str::<Value>(&s).ok(),
                    other => other,
                };
                if let Some(Value::Array(arr)) = children_val {
                    for child in arr.into_iter().take(12) {
                        let Some(cobj) = child.as_object() else {
                            continue;
                        };
                        let enabled = cobj.get("enabled").and_then(Value::as_bool) != Some(false)
                            && cobj.get("active").and_then(Value::as_bool) != Some(false);
                        if !enabled {
                            continue;
                        }
                        let Some(ctype) = cobj.get("type").and_then(Value::as_str) else {
                            continue;
                        };
                        if ctype == "stack" || ctype == "command" {
                            continue;
                        }
                        let copts = cobj
                            .get("options")
                            .and_then(Value::as_object)
                            .cloned()
                            .unwrap_or_default();
                        out.push(ActiveWidget {
                            wtype: ctype.to_string(),
                            options: copts,
                        });
                    }
                }
            } else {
                out.push(ActiveWidget {
                    wtype: wtype.to_string(),
                    options: opts,
                });
            }
        }
    }
    out
}

fn widget_includes_provider(cfg: &Map<String, Value>, w: &ActiveWidget, provider_id: &str) -> bool {
    if let Some(arr) = w.opt("providers").and_then(Value::as_array) {
        return arr.iter().any(|v| v.as_str() == Some(provider_id));
    }
    cfg.get("codexBar")
        .and_then(|cb| cb.get("providers"))
        .and_then(Value::as_array)
        .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some(provider_id)))
}

/// Exact port of `AgentConfig.ShowProviderQuota(id)` (`Config.cs:344-352`).
pub fn show_provider_quota(cfg: &Map<String, Value>, provider_id: &str) -> bool {
    enabled_widgets(cfg).iter().any(|w| match w.wtype.as_str() {
        "codexbar" | "quotas" => widget_includes_provider(cfg, w, provider_id),
        "clock" => {
            w.opt_bool("status") != Some(false) && widget_includes_provider(cfg, w, provider_id)
        }
        "quotaring" => w.opt_str("provider") == Some(provider_id),
        _ => false,
    })
}

/// Exact port of `AgentConfig.ShowQuotaOverview()` (`Config.cs:285-286`).
pub fn show_quota_overview(cfg: &Map<String, Value>) -> bool {
    enabled_widgets(cfg).iter().any(|w| {
        matches!(w.wtype.as_str(), "codexbar" | "quotas")
            && w.opt_bool("showOverview") == Some(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::net::TcpListener;

    #[test]
    fn parses_proxy_tunnel_and_retry_after_and_http_get_loopback() {
        let raw = b"HTTP/1.1 200 Connection established\r\n\r\nHTTP/2 429\r\nRetry-After: 120\r\nContent-Type: application/json\r\n\r\n{\"err\":1}";
        let resp = parse_raw_http_response(raw, 1024).unwrap();
        assert_eq!(resp.status, 429);
        assert_eq!(resp.retry_after(), Some(Duration::from_secs(120)));
        assert_eq!(resp.body, r#"{"err":1}"#);

        // Live loopback test with curl -K - confirming Authorization header is sent cleanly
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req_buf = [0u8; 4096];
            let n = sock.read(&mut req_buf).unwrap_or(0);
            let req_text = String::from_utf8_lossy(&req_buf[..n]).into_owned();
            assert!(req_text.contains("Authorization: Bearer secret-xyz"));
            let _ = sock.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-RateLimit-Remaining: 42\r\nContent-Length: 11\r\n\r\n{\"ok\":true}",
            );
        });
        let resp = http_get(
            &format!("http://127.0.0.1:{port}/test"),
            &[("Authorization", "Bearer secret-xyz")],
            Duration::from_secs(5),
            4096,
        )
        .unwrap();
        srv.join().unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.header("x-ratelimit-remaining"), Some("42"));
        assert_eq!(resp.body, r#"{"ok":true}"#);
    }

    #[test]
    fn enabled_widgets_expands_smart_stack_and_checks_quota_providers() {
        let cfg_val = json!({
            "codexBar": { "providers": ["claude", "codex", "grok"] },
            "pages": [
                {
                    "enabled": true,
                    "widgets": [
                        {
                            "type": "stack",
                            "options": {
                                "widgets": [
                                    { "type": "quotas", "enabled": true, "options": { "providers": ["vibe"], "showOverview": true } },
                                    { "type": "github", "enabled": false, "options": {} }
                                ]
                            }
                        }
                    ]
                },
                {
                    "enabled": false,
                    "widgets": [
                        { "type": "quotaring", "options": { "provider": "grok" } }
                    ]
                }
            ]
        });
        let map = cfg_val.as_object().unwrap();
        assert!(show_provider_quota(map, "vibe"));
        assert!(!show_provider_quota(map, "grok"));
        assert!(show_quota_overview(map));
    }
}
