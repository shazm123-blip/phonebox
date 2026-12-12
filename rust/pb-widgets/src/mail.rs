//! IMAP unread mail monitor (`MailConfig.cs`, `MailMonitor.cs`).
//! Pure-Rust async IMAP4rev1 client over TLS (`993`) and `STARTTLS` (`143`) using macOS system
//! root certificates. Counts unread messages with `STATUS <mailbox> (UNSEEN)` only — never
//! opens or modifies message flags.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use hmac::{Hmac, Mac};
use pb_config::ConfigStore;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::watch;

use crate::net::system_tls_connector_async;

pub const DEFAULT_EVERY_SEC: i64 = 120;
pub const MIN_EVERY_SEC: i64 = 60;
pub const MAX_EVERY_SEC: i64 = 3600;
pub const MAX_ACCOUNTS: usize = 4;
pub const MAX_NAME: usize = 40;
pub const MAX_FOLDERS: usize = 5;
pub const DEFAULT_PORT: u16 = 993;
pub const STARTTLS_PORT: u16 = 143;

const COUNT_LIMIT: Duration = Duration::from_secs(30);
const IO_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MailAccountInput {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub port: Option<i64>,
    #[serde(default)]
    pub start_tls: bool,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub folders: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MailAccount {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub start_tls: bool,
    pub username: String,
    pub password: Option<String>,
    pub folders: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct MailConfigNormalized {
    pub enabled: bool,
    pub every_sec: i64,
    pub accounts: Vec<MailAccount>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FolderUnread {
    pub name: String,
    pub unread: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    pub name: String,
    pub state: String,
    pub error_kind: Option<String>,
    pub unread: i64,
    pub folders: Vec<FolderUnread>,
    pub checked: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailSnapshot {
    pub enabled: bool,
    pub accounts: Vec<AccountStatus>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailTestResult {
    pub ok: bool,
    pub error_kind: Option<String>,
    pub folders: Vec<FolderUnread>,
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn strip_controls(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

pub fn clean_host(raw: Option<&str>) -> Option<String> {
    let mut h = raw?.trim();
    if h.starts_with('[') && h.ends_with(']') && h.len() >= 2 {
        h = &h[1..h.len() - 1];
    }
    if h.is_empty() || h.len() > 253 {
        return None;
    }
    if h.chars().any(|c| {
        c.is_control()
            || matches!(c, '/' | '\\' | '@' | '?' | '#' | ' ' | '[' | ']')
            || c.is_whitespace()
    }) {
        return None;
    }
    if h.contains(':') {
        h.parse::<IpAddr>().ok()?;
        return Some(h.to_string());
    }
    // Validate DNS hostname or IPv4
    if h.parse::<IpAddr>().is_ok() {
        return Some(h.to_string());
    }
    if h.split('.').all(|lab| {
        !lab.is_empty()
            && lab.len() <= 63
            && !lab.starts_with('-')
            && !lab.ends_with('-')
            && lab
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    }) {
        Some(h.to_string())
    } else {
        None
    }
}

fn valid_password(p: &str) -> bool {
    p.len() <= 256 && !p.chars().any(char::is_control)
}

fn clean_account_name(raw: Option<&str>) -> String {
    static SEP_RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = SEP_RE.get_or_init(|| Regex::new(r"\s*[,|]\s*").unwrap());
    let s = raw.unwrap_or("");
    let replaced = re.replace_all(s, " ");
    let cleaned = strip_controls(&replaced).trim().to_string();
    let truncated: String = cleaned.chars().take(MAX_NAME).collect();
    if truncated.is_empty() {
        "Mail".to_string()
    } else {
        truncated
    }
}

fn parse_folders(raw: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(s) = raw {
        let cleaned = strip_controls(s);
        let bounded: String = cleaned.trim().chars().take(400).collect();
        for part in bounded.split(',') {
            let p = part.trim();
            if p.is_empty() || p.len() > 200 || p.chars().any(char::is_control) {
                continue;
            }
            let norm = if p.eq_ignore_ascii_case("INBOX") {
                "INBOX".to_string()
            } else {
                p.to_string()
            };
            if !out.contains(&norm) {
                out.push(norm);
                if out.len() >= MAX_FOLDERS {
                    break;
                }
            }
        }
    }
    if out.is_empty() {
        out.push("INBOX".to_string());
    }
    out
}

pub fn normalize_account(inp: &MailAccountInput) -> Option<MailAccount> {
    let host = clean_host(inp.host.as_deref())?;
    let user_raw = strip_controls(inp.username.as_deref().unwrap_or(""));
    let username: String = user_raw.trim().chars().take(320).collect();
    if username.is_empty() {
        return None;
    }
    let port = inp
        .port
        .filter(|&p| (1..=65535).contains(&p))
        .map(|p| p as u16)
        .unwrap_or(if inp.start_tls {
            STARTTLS_PORT
        } else {
            DEFAULT_PORT
        });
    let password = match inp.password.as_deref() {
        None => None,
        Some("") => Some(String::new()),
        Some(p) if valid_password(p) => Some(p.to_string()),
        Some(_) => None,
    };
    Some(MailAccount {
        name: clean_account_name(inp.name.as_deref()),
        host,
        port,
        start_tls: inp.start_tls,
        username,
        password,
        folders: parse_folders(inp.folders.as_deref()),
    })
}

pub fn normalize_mail_config(cfg: &serde_json::Map<String, Value>) -> MailConfigNormalized {
    let Some(obj) = cfg.get("mail").and_then(Value::as_object) else {
        return MailConfigNormalized {
            enabled: false,
            every_sec: DEFAULT_EVERY_SEC,
            accounts: Vec::new(),
        };
    };
    // OptInBool: only exact JSON true enables
    let enabled = matches!(obj.get("enabled"), Some(Value::Bool(true)));
    let every_raw = obj
        .get("everySec")
        .and_then(Value::as_i64)
        .unwrap_or(DEFAULT_EVERY_SEC);
    let every_sec = if every_raw <= 0 {
        DEFAULT_EVERY_SEC
    } else {
        every_raw.clamp(MIN_EVERY_SEC, MAX_EVERY_SEC)
    };

    let mut raw_accounts = Vec::new();
    if let Some(arr) = obj.get("accounts").and_then(Value::as_array) {
        for item in arr {
            if let Ok(inp) = serde_json::from_value::<MailAccountInput>(item.clone())
                && let Some(acc) = normalize_account(&inp)
            {
                raw_accounts.push(acc);
                if raw_accounts.len() >= MAX_ACCOUNTS {
                    break;
                }
            }
        }
    }

    // Deduplicate account names case-insensitively without colliding with later reserved names
    let reserved: HashSet<String> = raw_accounts
        .iter()
        .map(|a| a.name.to_ascii_lowercase())
        .collect();
    let mut used: HashSet<String> = HashSet::new();
    for acc in &mut raw_accounts {
        let lower = acc.name.to_ascii_lowercase();
        if used.insert(lower) {
            continue;
        }
        let base = acc.name.clone();
        let mut n = 2usize;
        loop {
            let suffix = format!(" {n}");
            let max_base = MAX_NAME.saturating_sub(suffix.len());
            let head: String = base.chars().take(max_base).collect();
            let cand = format!("{head}{suffix}");
            let cl = cand.to_ascii_lowercase();
            if !used.contains(&cl) && !reserved.contains(&cl) {
                used.insert(cl);
                acc.name = cand;
                break;
            }
            n += 1;
        }
    }

    MailConfigNormalized {
        enabled,
        every_sec,
        accounts: raw_accounts,
    }
}

/// Resolves stored password for `POST /api/mail/test` (`MailConfig.ForTest`).
/// Never leaks a saved password to a different host, port, TLS mode, or username.
pub fn account_for_test(
    sent: &MailAccountInput,
    stored: &MailConfigNormalized,
) -> Option<MailAccount> {
    let typed = sent.password.is_some();
    let mut acc = normalize_account(sent)?;
    if typed {
        return Some(acc);
    }
    let same = |s: &&MailAccount| {
        s.port == acc.port
            && s.start_tls == acc.start_tls
            && s.host.eq_ignore_ascii_case(&acc.host)
            && s.username == acc.username
    };
    let found = stored
        .accounts
        .iter()
        .filter(same)
        .find(|s| s.name.eq_ignore_ascii_case(&acc.name))
        .or_else(|| stored.accounts.iter().find(same));
    acc.password = found.and_then(|s| s.password.clone());
    Some(acc)
}

fn account_signature(a: &MailAccount, every_sec: i64) -> String {
    json!([
        a.host,
        a.port,
        a.start_tls,
        a.username,
        a.password.as_deref().unwrap_or(""),
        a.folders.join("\n"),
        every_sec
    ])
    .to_string()
}

fn wanted_accounts(
    cfg: &serde_json::Map<String, Value>,
    mail: &MailConfigNormalized,
) -> HashSet<String> {
    let mut wanted = HashSet::new();
    if !mail.enabled || mail.accounts.is_empty() {
        return wanted;
    }
    let all_names = || -> HashSet<String> {
        mail.accounts
            .iter()
            .map(|a| a.name.to_ascii_lowercase())
            .collect()
    };

    for w in pb_ai::http_client::enabled_widgets(cfg) {
        if w.wtype != "mail" {
            continue;
        }
        let filter = w.opt_str("accounts").unwrap_or("").trim();
        if filter.is_empty() {
            return all_names();
        }
        for part in filter.split(',') {
            let p = part.trim();
            if !p.is_empty() {
                wanted.insert(p.to_ascii_lowercase());
            }
        }
    }

    if let Some(rules) = cfg.get("rules").and_then(Value::as_array) {
        for r in rules {
            if r.get("enabled").and_then(Value::as_bool) != Some(true) {
                continue;
            }
            if r.get("when").and_then(Value::as_str) != Some("mail-unread") {
                continue;
            }
            let m = r.get("match").and_then(Value::as_str).unwrap_or("").trim();
            if m.is_empty() {
                return all_names();
            }
            for part in m.split('|') {
                let p = part.trim();
                if !p.is_empty() {
                    wanted.insert(p.to_ascii_lowercase());
                }
            }
        }
    }
    wanted
}

// ---------------------------------------------------------------------------
// Native Async IMAP4rev1 Unread Counter (`STATUS <folder> (UNSEEN)` only)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum ImapErr {
    Auth,
    Tls,
    Dns,
    Refused,
    Timeout,
    Server,
    Other,
}

impl ImapErr {
    fn kind(&self) -> &'static str {
        match self {
            ImapErr::Auth => "auth",
            ImapErr::Tls => "tls",
            ImapErr::Dns => "dns",
            ImapErr::Refused => "refused",
            ImapErr::Timeout => "timeout",
            ImapErr::Server => "server",
            ImapErr::Other => "other",
        }
    }
}

struct ImapOutcome {
    ok: bool,
    error_kind: Option<&'static str>,
    folders: Vec<FolderUnread>,
}

fn imap_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        if ch == '"' || ch == '\\' {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

/// Encodes non-ASCII mailbox names using RFC 3501 Section 5.1.3 Modified UTF-7.
fn encode_imap_mutf7(name: &str) -> String {
    let mut out = String::new();
    let mut non_ascii: Vec<u16> = Vec::new();
    let flush = |buf: &mut Vec<u16>, out: &mut String| {
        if buf.is_empty() {
            return;
        }
        let mut bytes = Vec::with_capacity(buf.len() * 2);
        for &u in buf.iter() {
            bytes.push((u >> 8) as u8);
            bytes.push((u & 0xff) as u8);
        }
        let b64 = base64::engine::general_purpose::STANDARD_NO_PAD
            .encode(&bytes)
            .replace('/', ",");
        out.push('&');
        out.push_str(&b64);
        out.push('-');
        buf.clear();
    };
    for ch in name.chars() {
        let code = ch as u32;
        if (0x20..=0x7e).contains(&code) {
            flush(&mut non_ascii, &mut out);
            if ch == '&' {
                out.push_str("&-");
            } else {
                out.push(ch);
            }
        } else {
            let mut u16buf = [0u16; 2];
            for &mut unit in ch.encode_utf16(&mut u16buf) {
                non_ascii.push(unit);
            }
        }
    }
    flush(&mut non_ascii, &mut out);
    out
}

fn parse_capabilities(lines: &[String]) -> HashSet<String> {
    let mut caps = HashSet::new();
    for line in lines {
        let upper = line.to_ascii_uppercase();
        // Either `* CAPABILITY ...` or `... [CAPABILITY ...]`
        let slice = if let Some(rest) = upper.strip_prefix("* CAPABILITY ") {
            Some(rest)
        } else if let Some(start) = upper.find("[CAPABILITY ") {
            let after = &upper[start + "[CAPABILITY ".len()..];
            after.split(']').next()
        } else {
            None
        };
        if let Some(s) = slice {
            for tok in s.split_whitespace() {
                caps.insert(tok.to_string());
            }
        }
    }
    caps
}

fn choose_auth_mechanism(caps: &HashSet<String>) -> Option<String> {
    let offered: Vec<String> = caps
        .iter()
        .filter_map(|c| c.strip_prefix("AUTH="))
        .map(str::to_string)
        .collect();
    for pref in ["PLAIN", "SCRAM-SHA-256", "SCRAM-SHA-1", "LOGIN"] {
        if offered.iter().any(|m| m == pref) {
            return Some(pref.to_string());
        }
    }
    if offered.iter().any(|m| m == "CRAM-MD5") {
        // Fallback non-OAuth mechanism; we skip CRAM-MD5 unless needed, or fall back to IMAP LOGIN
    }
    None
}

fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    type HmacSha256 = Hmac<Sha256>;
    let mut u = {
        let mut mac = HmacSha256::new_from_slice(password).unwrap();
        mac.update(salt);
        mac.update(&1u32.to_be_bytes());
        let mut out = [0u8; 32];
        out.copy_from_slice(&mac.finalize().into_bytes());
        out
    };
    let mut res = u;
    for _ in 1..iterations {
        let mut mac = HmacSha256::new_from_slice(password).unwrap();
        mac.update(&u);
        u.copy_from_slice(&mac.finalize().into_bytes());
        for i in 0..32 {
            res[i] ^= u[i];
        }
    }
    res
}

fn pbkdf2_hmac_sha1(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 20] {
    type HmacSha1 = Hmac<Sha1>;
    let mut u = {
        let mut mac = HmacSha1::new_from_slice(password).unwrap();
        mac.update(salt);
        mac.update(&1u32.to_be_bytes());
        let mut out = [0u8; 20];
        out.copy_from_slice(&mac.finalize().into_bytes());
        out
    };
    let mut res = u;
    for _ in 1..iterations {
        let mut mac = HmacSha1::new_from_slice(password).unwrap();
        mac.update(&u);
        u.copy_from_slice(&mac.finalize().into_bytes());
        for i in 0..20 {
            res[i] ^= u[i];
        }
    }
    res
}

fn scram_escape_user(u: &str) -> String {
    u.replace('=', "=3D").replace(',', "=2C")
}

fn parse_status_unseen(lines: &[String]) -> Option<i64> {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)\bUNSEEN\s+(\d+)").unwrap());
    for line in lines {
        if line.to_ascii_uppercase().starts_with("* STATUS ")
            && let Some(cap) = re.captures(line)
            && let Some(m) = cap.get(1)
            && let Ok(n) = m.as_str().parse::<i64>()
        {
            return Some(n);
        }
    }
    None
}

struct ImapSession<S> {
    reader: BufReader<S>,
    tag_seq: u32,
}

impl<S: AsyncRead + AsyncWrite + Unpin> ImapSession<S> {
    fn new(stream: S) -> Self {
        Self {
            reader: BufReader::new(stream),
            tag_seq: 0,
        }
    }

    fn next_tag(&mut self) -> String {
        self.tag_seq += 1;
        format!("A{:04}", self.tag_seq)
    }

    async fn read_line_bounded(&mut self) -> Result<String, ImapErr> {
        let mut buf = Vec::with_capacity(256);
        let n = tokio::time::timeout(IO_TIMEOUT, self.reader.read_until(b'\n', &mut buf))
            .await
            .map_err(|_| ImapErr::Timeout)?
            .map_err(|e| classify_io_err(&e))?;
        if n == 0 {
            return Err(ImapErr::Server);
        }
        if buf.len() > 64 * 1024 {
            return Err(ImapErr::Server);
        }
        let s = String::from_utf8_lossy(&buf)
            .trim_end_matches(['\r', '\n'])
            .to_string();
        Ok(s)
    }

    async fn write_line(&mut self, line: &str) -> Result<(), ImapErr> {
        let data = format!("{line}\r\n");
        tokio::time::timeout(IO_TIMEOUT, self.reader.get_mut().write_all(data.as_bytes()))
            .await
            .map_err(|_| ImapErr::Timeout)?
            .map_err(|e| classify_io_err(&e))?;
        tokio::time::timeout(IO_TIMEOUT, self.reader.get_mut().flush())
            .await
            .map_err(|_| ImapErr::Timeout)?
            .map_err(|e| classify_io_err(&e))
    }

    async fn command(&mut self, cmd: &str) -> Result<(bool, String, Vec<String>), ImapErr> {
        let tag = self.next_tag();
        self.write_line(&format!("{tag} {cmd}")).await?;
        self.read_until_tag(&tag).await
    }

    async fn read_until_tag(&mut self, tag: &str) -> Result<(bool, String, Vec<String>), ImapErr> {
        let mut lines = Vec::new();
        let prefix = format!("{tag} ");
        for _ in 0..512 {
            let line = self.read_line_bounded().await?;
            if let Some(rest) = line.strip_prefix(&prefix) {
                let ok = rest.to_ascii_uppercase().starts_with("OK");
                return Ok((ok, rest.to_string(), lines));
            }
            lines.push(line);
        }
        Err(ImapErr::Server)
    }

    async fn authenticate_once(
        &mut self,
        caps: &HashSet<String>,
        user: &str,
        pass: &str,
    ) -> Result<(), ImapErr> {
        match choose_auth_mechanism(caps).as_deref() {
            Some("PLAIN") => {
                let payload = format!("\0{user}\0{pass}");
                let b64 = base64::engine::general_purpose::STANDARD.encode(payload.as_bytes());
                let tag = self.next_tag();
                if caps.contains("SASL-IR") {
                    self.write_line(&format!("{tag} AUTHENTICATE PLAIN {b64}"))
                        .await?;
                } else {
                    self.write_line(&format!("{tag} AUTHENTICATE PLAIN"))
                        .await?;
                    let cont = self.read_line_bounded().await?;
                    if !cont.starts_with('+') {
                        return Err(ImapErr::Auth);
                    }
                    self.write_line(&b64).await?;
                }
                let (ok, _, _) = self.read_until_tag(&tag).await?;
                if ok { Ok(()) } else { Err(ImapErr::Auth) }
            }
            Some("LOGIN") => {
                let tag = self.next_tag();
                self.write_line(&format!("{tag} AUTHENTICATE LOGIN"))
                    .await?;
                let c1 = self.read_line_bounded().await?;
                if !c1.starts_with('+') {
                    return Err(ImapErr::Auth);
                }
                self.write_line(&base64::engine::general_purpose::STANDARD.encode(user.as_bytes()))
                    .await?;
                let c2 = self.read_line_bounded().await?;
                if !c2.starts_with('+') {
                    return Err(ImapErr::Auth);
                }
                self.write_line(&base64::engine::general_purpose::STANDARD.encode(pass.as_bytes()))
                    .await?;
                let (ok, _, _) = self.read_until_tag(&tag).await?;
                if ok { Ok(()) } else { Err(ImapErr::Auth) }
            }
            Some(mech @ ("SCRAM-SHA-256" | "SCRAM-SHA-1")) => {
                self.auth_scram(mech == "SCRAM-SHA-256", user, pass).await
            }
            _ => {
                // Direct IMAP LOGIN command (using literals if needed or quoted strings)
                let cmd = format!("LOGIN {} {}", imap_quote(user), imap_quote(pass));
                let (ok, _, _) = self.command(&cmd).await?;
                if ok { Ok(()) } else { Err(ImapErr::Auth) }
            }
        }
    }

    async fn auth_scram(&mut self, sha256: bool, user: &str, pass: &str) -> Result<(), ImapErr> {
        let mech = if sha256 {
            "SCRAM-SHA-256"
        } else {
            "SCRAM-SHA-1"
        };
        let c_nonce = pb_config::new_token();
        let bare = format!("n={},r={c_nonce}", scram_escape_user(user));
        let first_msg = format!("n,,{bare}");
        let first_b64 = base64::engine::general_purpose::STANDARD.encode(first_msg.as_bytes());
        let tag = self.next_tag();
        self.write_line(&format!("{tag} AUTHENTICATE {mech}"))
            .await?;
        let c0 = self.read_line_bounded().await?;
        if !c0.starts_with('+') {
            return Err(ImapErr::Auth);
        }
        self.write_line(&first_b64).await?;

        let c1 = self.read_line_bounded().await?;
        let srv_b64 = c1
            .strip_prefix("+ ")
            .or_else(|| c1.strip_prefix('+'))
            .ok_or(ImapErr::Auth)?
            .trim();
        let srv_bytes = base64::engine::general_purpose::STANDARD
            .decode(srv_b64)
            .map_err(|_| ImapErr::Server)?;
        let srv_first = String::from_utf8(srv_bytes).map_err(|_| ImapErr::Server)?;

        let mut s_nonce = "";
        let mut salt_b64 = "";
        let mut iter: u32 = 0;
        for part in srv_first.split(',') {
            if let Some(v) = part.strip_prefix("r=") {
                s_nonce = v;
            } else if let Some(v) = part.strip_prefix("s=") {
                salt_b64 = v;
            } else if let Some(v) = part.strip_prefix("i=") {
                iter = v.parse().unwrap_or(0);
            }
        }
        if !s_nonce.starts_with(&c_nonce) || salt_b64.is_empty() || iter == 0 || iter > 500_000 {
            return Err(ImapErr::Server);
        }
        let salt = base64::engine::general_purpose::STANDARD
            .decode(salt_b64)
            .map_err(|_| ImapErr::Server)?;
        let final_wo_proof = format!("c=biws,r={s_nonce}");
        let auth_msg = format!("{bare},{srv_first},{final_wo_proof}");

        let proof_b64 = if sha256 {
            type HmacSha256 = Hmac<Sha256>;
            let salted = pbkdf2_hmac_sha256(pass.as_bytes(), &salt, iter);
            let mut ck = HmacSha256::new_from_slice(&salted).unwrap();
            ck.update(b"Client Key");
            let client_key = ck.finalize().into_bytes();
            let stored_key = Sha256::digest(client_key);
            let mut cs = HmacSha256::new_from_slice(&stored_key).unwrap();
            cs.update(auth_msg.as_bytes());
            let sig = cs.finalize().into_bytes();
            let proof: Vec<u8> = client_key
                .iter()
                .zip(sig.iter())
                .map(|(a, b)| a ^ b)
                .collect();
            base64::engine::general_purpose::STANDARD.encode(proof)
        } else {
            type HmacSha1 = Hmac<Sha1>;
            let salted = pbkdf2_hmac_sha1(pass.as_bytes(), &salt, iter);
            let mut ck = HmacSha1::new_from_slice(&salted).unwrap();
            ck.update(b"Client Key");
            let client_key = ck.finalize().into_bytes();
            let stored_key = Sha1::digest(client_key);
            let mut cs = HmacSha1::new_from_slice(&stored_key).unwrap();
            cs.update(auth_msg.as_bytes());
            let sig = cs.finalize().into_bytes();
            let proof: Vec<u8> = client_key
                .iter()
                .zip(sig.iter())
                .map(|(a, b)| a ^ b)
                .collect();
            base64::engine::general_purpose::STANDARD.encode(proof)
        };

        let final_msg = format!("{final_wo_proof},p={proof_b64}");
        self.write_line(&base64::engine::general_purpose::STANDARD.encode(final_msg.as_bytes()))
            .await?;

        // Read optional server-final `+ ...` challenge, then tagged OK/NO
        let tag_prefix = format!("{tag} ");
        for _ in 0..8 {
            let line = self.read_line_bounded().await?;
            if line.starts_with('+') {
                self.write_line("").await?;
            } else if let Some(rest) = line.strip_prefix(&tag_prefix) {
                return if rest.to_ascii_uppercase().starts_with("OK") {
                    Ok(())
                } else {
                    Err(ImapErr::Auth)
                };
            }
        }
        Err(ImapErr::Auth)
    }

    async fn count_folders(
        &mut self,
        user: &str,
        pass: &str,
        folders: &[String],
        initial_caps: Option<HashSet<String>>,
    ) -> Result<ImapOutcome, ImapErr> {
        let mut caps = initial_caps.unwrap_or_default();
        if caps.is_empty() {
            let greeting = self.read_line_bounded().await?;
            if !greeting.to_ascii_uppercase().starts_with("* OK") {
                return Err(ImapErr::Server);
            }
            caps.extend(parse_capabilities(&[greeting]));
            let (ok, rest, lines) = self.command("CAPABILITY").await?;
            if ok {
                caps.extend(parse_capabilities(&lines));
                caps.extend(parse_capabilities(&[rest]));
            }
        }

        self.authenticate_once(&caps, user, pass).await?;

        let mut results = Vec::new();
        let mut folder_error: Option<&'static str> = None;
        for f in folders {
            let encoded = encode_imap_mutf7(f);
            let cmd = format!("STATUS {} (UNSEEN)", imap_quote(&encoded));
            match self.command(&cmd).await {
                Ok((true, _, lines)) => {
                    if let Some(unseen) = parse_status_unseen(&lines) {
                        results.push(FolderUnread {
                            name: f.clone(),
                            unread: unseen,
                        });
                    } else {
                        folder_error = Some("folder");
                    }
                }
                Ok((false, _, _)) => {
                    folder_error = Some("folder");
                }
                Err(e) => return Err(e),
            }
        }

        let _ = self.command("LOGOUT").await;
        match folder_error {
            None => Ok(ImapOutcome {
                ok: true,
                error_kind: None,
                folders: results,
            }),
            Some(fe) => Ok(ImapOutcome {
                ok: !results.is_empty(),
                error_kind: Some(fe),
                folders: results,
            }),
        }
    }
}

fn classify_io_err(e: &std::io::Error) -> ImapErr {
    use std::io::ErrorKind;
    match e.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => ImapErr::Timeout,
        ErrorKind::ConnectionRefused => ImapErr::Refused,
        ErrorKind::InvalidData => ImapErr::Tls,
        _ => {
            let msg = e.to_string().to_ascii_lowercase();
            if msg.contains("certificate") || msg.contains("tls") || msg.contains("handshake") {
                ImapErr::Tls
            } else if msg.contains("dns") || msg.contains("lookup") || msg.contains("nodename") {
                ImapErr::Dns
            } else if msg.contains("refused") {
                ImapErr::Refused
            } else if msg.contains("timed out") || msg.contains("unreachable") {
                ImapErr::Timeout
            } else {
                ImapErr::Other
            }
        }
    }
}

async fn count_account_imap(acc: &MailAccount) -> ImapOutcome {
    let Some(pass) = acc.password.as_deref().filter(|p| !p.is_empty()) else {
        return ImapOutcome {
            ok: false,
            error_kind: Some("auth"),
            folders: Vec::new(),
        };
    };

    match tokio::time::timeout(COUNT_LIMIT, count_account_inner(acc, pass)).await {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(e)) => ImapOutcome {
            ok: false,
            error_kind: Some(e.kind()),
            folders: Vec::new(),
        },
        Err(_) => ImapOutcome {
            ok: false,
            error_kind: Some("timeout"),
            folders: Vec::new(),
        },
    }
}

async fn count_account_inner(acc: &MailAccount, pass: &str) -> Result<ImapOutcome, ImapErr> {
    let addrs: Vec<std::net::SocketAddr> = tokio::time::timeout(
        IO_TIMEOUT,
        tokio::net::lookup_host((acc.host.as_str(), acc.port)),
    )
    .await
    .map_err(|_| ImapErr::Timeout)?
    .map_err(|_| ImapErr::Dns)?
    .collect();
    if addrs.is_empty() {
        return Err(ImapErr::Dns);
    }

    let mut tcp_opt = None;
    let mut last_err = ImapErr::Refused;
    for sa in addrs {
        match tokio::time::timeout(IO_TIMEOUT, TcpStream::connect(sa)).await {
            Ok(Ok(s)) => {
                tcp_opt = Some(s);
                break;
            }
            Ok(Err(e)) => last_err = classify_io_err(&e),
            Err(_) => last_err = ImapErr::Timeout,
        }
    }
    let tcp = tcp_opt.ok_or(last_err)?;
    let _ = tcp.set_nodelay(true);

    let connector = system_tls_connector_async()
        .await
        .map_err(|_| ImapErr::Tls)?;
    let sni =
        rustls::pki_types::ServerName::try_from(acc.host.clone()).map_err(|_| ImapErr::Tls)?;

    if acc.start_tls {
        let mut plain = ImapSession::new(tcp);
        let greeting = plain.read_line_bounded().await?;
        if !greeting.to_ascii_uppercase().starts_with("* OK") {
            return Err(ImapErr::Server);
        }
        let mut caps = parse_capabilities(&[greeting]);
        if !caps.contains("STARTTLS") {
            let (ok, rest, lines) = plain.command("CAPABILITY").await?;
            if ok {
                caps.extend(parse_capabilities(&lines));
                caps.extend(parse_capabilities(&[rest]));
            }
        }
        if !caps.contains("STARTTLS") {
            // Strictly refuse cleartext auth when STARTTLS is not offered
            return Err(ImapErr::Tls);
        }
        let (ok, _, _) = plain.command("STARTTLS").await?;
        if !ok {
            return Err(ImapErr::Tls);
        }
        let raw_tcp = plain.reader.into_inner();
        let tls = tokio::time::timeout(IO_TIMEOUT, connector.connect(sni, raw_tcp))
            .await
            .map_err(|_| ImapErr::Timeout)?
            .map_err(|_| ImapErr::Tls)?;
        let mut sess = ImapSession::new(tls);
        let (ok, rest, lines) = sess.command("CAPABILITY").await?;
        let mut post_caps = HashSet::new();
        if ok {
            post_caps.extend(parse_capabilities(&lines));
            post_caps.extend(parse_capabilities(&[rest]));
        }
        sess.count_folders(&acc.username, pass, &acc.folders, Some(post_caps))
            .await
    } else {
        let tls = tokio::time::timeout(IO_TIMEOUT, connector.connect(sni, tcp))
            .await
            .map_err(|_| ImapErr::Timeout)?
            .map_err(|_| ImapErr::Tls)?;
        let mut sess = ImapSession::new(tls);
        sess.count_folders(&acc.username, pass, &acc.folders, None)
            .await
    }
}

// ---------------------------------------------------------------------------
// MailMonitor background scheduler & lockout guard
// ---------------------------------------------------------------------------

struct AccountState {
    signature: String,
    status: AccountStatus,
}

struct WorkerHandle {
    signature: String,
    cancel_tx: watch::Sender<bool>,
}

struct MailState {
    results: HashMap<String, AccountState>,
    refused: HashMap<String, AccountState>,
    workers: HashMap<String, WorkerHandle>,
}

pub struct MailMonitor {
    cfg: Arc<ConfigStore>,
    state: Mutex<MailState>,
}

impl MailMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            state: Mutex::new(MailState {
                results: HashMap::new(),
                refused: HashMap::new(),
                workers: HashMap::new(),
            }),
        }
    }

    /// `GET /api/mail` (`Program.cs:1005`).
    pub fn snapshot(&self) -> MailSnapshot {
        let (live, _) = self.cfg.get_cached();
        let mail = normalize_mail_config(&live);
        let wanted = wanted_accounts(&live, &mail);
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut accounts = Vec::with_capacity(mail.accounts.len());
        for a in &mail.accounts {
            let key = a.name.to_ascii_lowercase();
            let sig = account_signature(a, mail.every_sec);
            if !mail.enabled || !wanted.contains(&key) {
                accounts.push(AccountStatus {
                    name: a.name.clone(),
                    state: "off".to_string(),
                    error_kind: None,
                    unread: 0,
                    folders: Vec::new(),
                    checked: None,
                });
                continue;
            }
            if let Some(ref_st) = g.refused.get(&key)
                && ref_st.signature == sig
            {
                let mut st = ref_st.status.clone();
                st.name = a.name.clone();
                accounts.push(st);
                continue;
            }
            if let Some(res_st) = g.results.get(&key)
                && res_st.signature == sig
            {
                let mut st = res_st.status.clone();
                st.name = a.name.clone();
                accounts.push(st);
                continue;
            }
            accounts.push(AccountStatus {
                name: a.name.clone(),
                state: "checking".to_string(),
                error_kind: None,
                unread: 0,
                folders: Vec::new(),
                checked: None,
            });
        }
        MailSnapshot {
            enabled: mail.enabled,
            accounts,
        }
    }

    /// Rule helper: sums unread across `"ok"` accounts matching `names` (empty = all).
    pub fn unread(&self, names: Option<&[String]>) -> i64 {
        let snap = self.snapshot();
        if !snap.enabled {
            return 0;
        }
        snap.accounts
            .into_iter()
            .filter(|a| a.state == "ok" && a.unread > 0)
            .filter(|a| match names {
                None | Some([]) => true,
                Some(ns) => ns.iter().any(|n| n.eq_ignore_ascii_case(&a.name)),
            })
            .map(|a| a.unread)
            .sum()
    }

    /// `POST /api/mail/test` (local-only, `Program.cs:1011`).
    pub async fn test_account(&self, sent: MailAccountInput) -> MailTestResult {
        let (live, _) = self.cfg.get_cached();
        let stored = normalize_mail_config(&live);
        let Some(acc) = account_for_test(&sent, &stored) else {
            return MailTestResult {
                ok: false,
                error_kind: Some("config".to_string()),
                folders: Vec::new(),
            };
        };
        let out = count_account_imap(&acc).await;
        // `TestAsync` requires BOTH `ok && error_kind.is_none()`
        MailTestResult {
            ok: out.ok && out.error_kind.is_none(),
            error_kind: out.error_kind.map(str::to_string),
            folders: out.folders,
        }
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let mut cfg_wake = crate::ConfigWake::new(Arc::clone(&me.cfg));
            loop {
                if *shutdown.borrow() {
                    me.stop_all_workers();
                    break;
                }
                cfg_wake.mark();
                me.reconcile(&shutdown);
                if !cfg_wake.wait(&mut shutdown).await {
                    me.stop_all_workers();
                    break;
                }
            }
        });
    }

    fn stop_all_workers(&self) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        for (_, w) in g.workers.drain() {
            let _ = w.cancel_tx.send(true);
        }
    }

    fn reconcile(self: &Arc<Self>, shutdown: &watch::Receiver<bool>) {
        let (live, _) = self.cfg.get_cached();
        let mail = normalize_mail_config(&live);
        let wanted = wanted_accounts(&live, &mail);

        let mut active_sigs: HashMap<String, (MailAccount, String, i64)> = HashMap::new();
        let mut all_sigs: HashMap<String, String> = HashMap::new();
        for a in mail.accounts {
            let key = a.name.to_ascii_lowercase();
            let sig = account_signature(&a, mail.every_sec);
            all_sigs.insert(key.clone(), sig.clone());
            if mail.enabled && wanted.contains(&key) {
                active_sigs.insert(key, (a, sig, mail.every_sec));
            }
        }

        let mut to_spawn = Vec::new();
        {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            // Keep refused entries as long as account still exists with same signature
            g.refused
                .retain(|k, st| all_sigs.get(k).is_some_and(|s| s == &st.signature));
            g.results.retain(|k, st| {
                active_sigs
                    .get(k)
                    .is_some_and(|(_, s, _)| s == &st.signature)
            });

            let dead_keys: Vec<String> = g
                .workers
                .iter()
                .filter(|(k, w)| {
                    !active_sigs
                        .get(*k)
                        .is_some_and(|(_, s, _)| s == &w.signature)
                        || g.refused
                            .get(*k)
                            .is_some_and(|r| r.signature == w.signature)
                })
                .map(|(k, _)| k.clone())
                .collect();
            for k in dead_keys {
                if let Some(w) = g.workers.remove(&k) {
                    let _ = w.cancel_tx.send(true);
                }
            }

            for (k, (acc, sig, every_sec)) in active_sigs {
                if g.refused.get(&k).is_some_and(|r| r.signature == sig) {
                    continue;
                }
                if g.workers.contains_key(&k) {
                    continue;
                }
                let (tx, rx) = watch::channel(false);
                g.workers.insert(
                    k.clone(),
                    WorkerHandle {
                        signature: sig.clone(),
                        cancel_tx: tx,
                    },
                );
                to_spawn.push((k, acc, sig, every_sec, rx));
            }
        }

        for (key, acc, sig, every_sec, cancel_rx) in to_spawn {
            let me = Arc::clone(self);
            let sd = shutdown.clone();
            tokio::spawn(async move {
                me.run_account_worker(key, acc, sig, every_sec, cancel_rx, sd)
                    .await;
            });
        }
    }

    async fn run_account_worker(
        self: Arc<Self>,
        key: String,
        acc: MailAccount,
        sig: String,
        every_sec: i64,
        mut cancel: watch::Receiver<bool>,
        mut shutdown: watch::Receiver<bool>,
    ) {
        let mut failures: u32 = 0;
        loop {
            if *cancel.borrow() || *shutdown.borrow() {
                break;
            }
            let out = tokio::select! {
                res = count_account_imap(&acc) => res,
                _ = cancel.changed() => break,
                _ = shutdown.changed() => break,
            };
            if *cancel.borrow() || *shutdown.borrow() {
                break;
            }

            let unread: i64 = out.folders.iter().map(|f| f.unread).sum();
            let status = AccountStatus {
                name: acc.name.clone(),
                state: if out.ok {
                    "ok".to_string()
                } else {
                    "error".to_string()
                },
                error_kind: out.error_kind.map(str::to_string),
                unread,
                folders: out.folders,
                checked: Some(now_epoch_ms()),
            };

            let is_auth_fail = status.error_kind.as_deref() == Some("auth");
            {
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let entry = AccountState {
                    signature: sig.clone(),
                    status: status.clone(),
                };
                if is_auth_fail {
                    g.refused.insert(key.clone(), entry);
                    g.results.remove(&key);
                    g.workers.remove(&key);
                    break;
                }
                g.results.insert(key.clone(), entry);
            }

            let wait_secs = if out.ok && out.error_kind.is_none() {
                failures = 0;
                every_sec as u64
            } else {
                failures = failures.saturating_add(1);
                let exp = (failures - 1).min(10);
                let backoff = 60i64.saturating_mul(1i64 << exp);
                backoff.min(every_sec) as u64
            };

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(wait_secs)) => {}
                _ = cancel.changed() => break,
                _ = shutdown.changed() => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn normalizes_accounts_dedups_names_and_isolates_test_passwords() {
        let cfg = serde_json::from_value::<serde_json::Map<String, Value>>(json!({
            "mail": {
                "enabled": true,
                "everySec": 30,
                "accounts": [
                    {"name": "Work, Inc", "host": "imap.example.com", "port": 993, "username": "alice", "password": "secret1", "folders": "inbox, Alerts, INBOX"},
                    {"name": "Work Inc", "host": "imap.example.org", "startTls": true, "username": "bob", "password": "secret2"}
                ]
            }
        }))
        .unwrap();
        let norm = normalize_mail_config(&cfg);
        assert!(norm.enabled);
        assert_eq!(norm.every_sec, 60);
        assert_eq!(norm.accounts.len(), 2);
        assert_eq!(norm.accounts[0].name, "Work Inc");
        assert_eq!(norm.accounts[0].folders, vec!["INBOX", "Alerts"]);
        assert_eq!(norm.accounts[1].name, "Work Inc 2");
        assert_eq!(norm.accounts[1].port, 143);

        // Same destination restores saved password; different host does NOT
        let same_test = account_for_test(
            &MailAccountInput {
                name: Some("Work Inc".into()),
                host: Some("imap.example.com".into()),
                port: Some(993),
                username: Some("alice".into()),
                ..Default::default()
            },
            &norm,
        )
        .unwrap();
        assert_eq!(same_test.password.as_deref(), Some("secret1"));

        let diff_host = account_for_test(
            &MailAccountInput {
                name: Some("Work Inc".into()),
                host: Some("evil.example.com".into()),
                port: Some(993),
                username: Some("alice".into()),
                ..Default::default()
            },
            &norm,
        )
        .unwrap();
        assert_eq!(diff_host.password, None);
    }

    #[tokio::test]
    async fn imap_session_counts_unseen_via_status_and_handles_missing_folder() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(sock);
            reader
                .get_mut()
                .write_all(b"* OK [CAPABILITY IMAP4rev1 AUTH=PLAIN SASL-IR] Mock IMAP\r\n")
                .await
                .unwrap();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let parts: Vec<&str> = line.trim().splitn(3, ' ').collect();
                if parts.len() < 2 {
                    continue;
                }
                let tag = parts[0];
                let cmd = parts[1].to_ascii_uppercase();
                let arg = parts.get(2).copied().unwrap_or("");
                match cmd.as_str() {
                    "AUTHENTICATE" => {
                        reader
                            .get_mut()
                            .write_all(format!("{tag} OK Authenticated\r\n").as_bytes())
                            .await
                            .unwrap();
                    }
                    "STATUS" => {
                        if arg.contains("INBOX") {
                            reader
                                .get_mut()
                                .write_all(
                                    format!(
                                        "* STATUS \"INBOX\" (UNSEEN 7)\r\n{tag} OK STATUS done\r\n"
                                    )
                                    .as_bytes(),
                                )
                                .await
                                .unwrap();
                        } else {
                            reader
                                .get_mut()
                                .write_all(format!("{tag} NO Mailbox not found\r\n").as_bytes())
                                .await
                                .unwrap();
                        }
                    }
                    "LOGOUT" => {
                        reader
                            .get_mut()
                            .write_all(format!("* BYE\r\n{tag} OK Logout\r\n").as_bytes())
                            .await
                            .unwrap();
                        break;
                    }
                    _ => {
                        reader
                            .get_mut()
                            .write_all(format!("{tag} OK\r\n").as_bytes())
                            .await
                            .unwrap();
                    }
                }
            }
        });

        let stream = TcpStream::connect(addr).await.unwrap();
        let mut sess = ImapSession::new(stream);
        let outcome = sess
            .count_folders(
                "alice",
                "pw",
                &["INBOX".to_string(), "Missing".to_string()],
                None,
            )
            .await
            .unwrap();
        server.await.unwrap();

        assert!(outcome.ok);
        assert_eq!(outcome.error_kind, Some("folder"));
        assert_eq!(
            outcome.folders,
            vec![FolderUnread {
                name: "INBOX".to_string(),
                unread: 7
            }]
        );
    }
}
