//! Port of `AgentEndpoint` (`agent/PhoneBox.Agent/AgentEndpoint.cs`).

use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};

use serde_json::Value;

use crate::jsonc::strip_jsonc;

pub const DEFAULT_PORT: u16 = 8765;
pub const RULE: &str =
    "between 1024 and 65535, and not one browsers refuse to open (such as 6000)";

/// Fetch Standard bad-port list >= 1024 (`AgentEndpoint.BlockedByBrowsers`).
pub const BLOCKED_BY_BROWSERS: &[u16] = &[
    1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566, 6665, 6666, 6667, 6668,
    6669, 6679, 6697, 10080,
];

pub fn valid_port(port: i64) -> bool {
    if !(1024..=65535).contains(&port) {
        return false;
    }
    let p = port as u16;
    !BLOCKED_BY_BROWSERS.contains(&p)
}

/// Reads `"port"` (case-insensitive, last-wins) from a JSONC document.
/// Returns `Some(port)` when missing/valid (or root is not an object), or `None` when explicitly invalid.
pub fn try_read_port(jsonc: &str) -> Option<u16> {
    let cleaned = strip_jsonc(jsonc);
    let Ok(val) = serde_json::from_str::<Value>(&cleaned) else {
        // Parse errors are handled later by ConfigStore::save
        return Some(DEFAULT_PORT);
    };
    let Some(obj) = val.as_object() else {
        return Some(DEFAULT_PORT);
    };
    let mut port = DEFAULT_PORT;
    let mut ok = true;
    for (k, v) in obj {
        if !k.eq_ignore_ascii_case("port") {
            continue;
        }
        if let Some(n) = v.as_i64()
            && valid_port(n)
        {
            ok = true;
            port = n as u16;
        } else {
            ok = false;
            port = DEFAULT_PORT;
        }
    }
    if ok { Some(port) } else { None }
}

/// Exact port of `AgentEndpoint.SaveError` (`AgentEndpoint.cs:64-81`).
pub fn save_error(jsonc: &str, ours: &[u16]) -> Option<String> {
    let Some(port) = try_read_port(jsonc) else {
        return Some(format!("The local port must be {RULE}"));
    };
    if ours.contains(&port) {
        return None;
    }
    // Check whether 127.0.0.1:port can be bound
    match TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)) {
        Ok(_) => None,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            Some(format!("Port {port} is reserved by the system: choose another local port"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            Some(format!("Port {port} is used by another program: choose another local port"))
        }
        Err(_) => None,
    }
}
