//! Port of `UsbLink.cs`: loopback USB tunnel authorization, `401` vs `403` semantics,
//! `usb-phones.json` / `blocked-usb.json` persistence, and ADB key/provider parsing.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use regex::Regex;

use crate::lan;

pub const PACKAGE: &str = "net.oxog.phonebox.deskpanel";
pub const KEY_URI: &str = "content://net.oxog.phonebox.deskpanel.usb/key";
pub const PIN_URI: &str = "content://net.oxog.phonebox.deskpanel.usb/pin";
const MAX_DEVICES_PER_SERIAL: usize = 16;
const MAX_SERIALS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsbAccess {
    Allowed,
    Unauthorized,
    Forbidden,
}

/// Pre-binds a free `127.0.0.1:0` socket (avoiding `avoid_port`) so there is zero TOCTOU race.
pub fn bind_free_loopback(avoid_port: u16) -> std::io::Result<(TcpListener, u16)> {
    loop {
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        if port != avoid_port {
            listener.set_nonblocking(true)?;
            return Ok((listener, port));
        }
    }
}

/// Exact port of `PhoneRegistry.IsValidId`: 1–32 ASCII alphanumeric characters.
pub fn is_valid_device_id(id: Option<&str>) -> bool {
    let Some(s) = id else {
        return false;
    };
    (1..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub fn is_network_serial(serial: &str) -> bool {
    serial.contains(':') || serial.to_ascii_lowercase().ends_with("._tcp")
}

/// Exact port of `UsbLink.Allowed` (`UsbLink.cs:283-284`).
pub fn allowed_over_usb(method: &str, path: &str) -> bool {
    lan::allowed_over_lan(path)
        || (method.eq_ignore_ascii_case("GET") && (path == "/api/pair" || path == "/api/proxy"))
}

pub fn parse_key(output: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re =
        RE.get_or_init(|| Regex::new(r"(?m)\bkey=([A-Za-z0-9_-]{32,128})\s*$").expect("regex"));
    re.captures(output)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

pub fn owns_key_provider(dumpsys: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r"(?m)^\s*\[net\.oxog\.phonebox\.deskpanel\.usb\]:\s*\r?\n\s*Provider\{[0-9a-f]+ net\.oxog\.phonebox\.deskpanel/(?:\.|net\.oxog\.phonebox\.deskpanel\.)UsbKeyProvider\}",
        )
        .expect("regex")
    });
    re.is_match(dumpsys)
}

pub fn parse_version_name(output: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re =
        RE.get_or_init(|| Regex::new(r"versionName=([0-9][0-9A-Za-z.+-]{0,30})").expect("regex"));
    re.captures(output)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

struct UsbState {
    keys: HashMap<String, String>,
    wireless: HashMap<String, String>,
    devices_by_serial: HashMap<String, Vec<String>>,
    blocked_serials: HashMap<String, String>,
    devices_file: Option<PathBuf>,
    blocked_file: Option<PathBuf>,
    blocked_file_unreadable: bool,
}

pub struct UsbLink {
    port: u16,
    pin: String,
    unknown_key: AtomicBool,
    state: Mutex<UsbState>,
}

impl UsbLink {
    pub fn new(port: u16, pin: String) -> Self {
        Self {
            port,
            pin,
            unknown_key: AtomicBool::new(false),
            state: Mutex::new(UsbState {
                keys: HashMap::new(),
                wireless: HashMap::new(),
                devices_by_serial: HashMap::new(),
                blocked_serials: HashMap::new(),
                devices_file: None,
                blocked_file: None,
                blocked_file_unreadable: false,
            }),
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn pin(&self) -> &str {
        &self.pin
    }

    pub fn has_key(&self, serial: &str) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys
            .contains_key(serial)
    }

    pub fn set_key(&self, serial: &str, key: &str) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.blocked_serials.contains_key(serial) {
            return;
        }
        st.keys.insert(serial.to_string(), key.to_string());
        if is_network_serial(serial) {
            st.wireless.insert(serial.to_string(), key.to_string());
        }
    }

    pub fn forget(&self, serial: &str) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys
            .remove(serial);
    }

    pub fn retain(&self, serials: &HashSet<String>) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.keys.retain(|k, _| serials.contains(k));
    }

    pub fn attached(&self, all_serials: &HashSet<String>) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.wireless.retain(|k, _| all_serials.contains(k));
    }

    pub fn take_unknown_key(&self) -> bool {
        self.unknown_key.swap(false, Ordering::SeqCst)
    }

    /// Exact port of `UsbLink.Authorize` (`UsbLink.cs:267-280`):
    /// - Non-empty `Origin` -> `Forbidden` (403)
    /// - Unknown key (after checking ALL keys in constant time) -> `Unauthorized` (401) + sets `unknown_key`
    /// - Disallowed path -> `Forbidden` (403)
    pub fn authorize(
        &self,
        method: &str,
        path: &str,
        origin: &str,
        authorization: Option<&str>,
    ) -> UsbAccess {
        if !origin.is_empty() {
            return UsbAccess::Forbidden;
        }
        let known = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let mut found = false;
            for key in st.keys.values() {
                found |= lan::matches_bearer(authorization, key);
            }
            found
        };
        if !known {
            self.unknown_key.store(true, Ordering::SeqCst);
            return UsbAccess::Unauthorized;
        }
        if allowed_over_usb(method, path) {
            UsbAccess::Allowed
        } else {
            UsbAccess::Forbidden
        }
    }

    pub fn serials_of(&self, authorization: Option<&str>) -> Vec<String> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        for (serial, key) in st.keys.iter().chain(st.wireless.iter()) {
            if lan::matches_bearer(authorization, key) && !out.contains(serial) {
                out.push(serial.clone());
            }
        }
        out
    }

    pub fn devices_of(&self, authorization: Option<&str>) -> Vec<String> {
        let serials = self.serials_of(authorization);
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        for s in serials {
            if let Some(ids) = st.devices_by_serial.get(&s) {
                for id in ids {
                    if !out.contains(id) {
                        out.push(id.clone());
                    }
                }
            }
        }
        out
    }

    pub fn remember_device(&self, authorization: Option<&str>, device_id: &str) {
        if authorization.is_none() || !is_valid_device_id(Some(device_id)) {
            return;
        }
        let serials = self.serials_of(authorization);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut changed = false;
        for serial in serials {
            let is_new_serial = !st.devices_by_serial.contains_key(&serial);
            if is_new_serial && st.devices_by_serial.len() >= MAX_SERIALS {
                continue;
            }
            let entry = st.devices_by_serial.entry(serial).or_default();
            if entry.iter().any(|x| x == device_id) || entry.len() >= MAX_DEVICES_PER_SERIAL {
                continue;
            }
            entry.push(device_id.to_string());
            changed = true;
        }
        if changed && let Some(path) = st.devices_file.clone() {
            let _ = save_json_private(&path, &st.devices_by_serial);
        }
    }

    pub fn use_devices_file(&self, path: PathBuf) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(saved) = serde_json::from_str::<HashMap<String, Vec<String>>>(&raw)
        {
            for (serial, ids) in saved.into_iter().take(MAX_SERIALS) {
                if serial.trim().is_empty() {
                    continue;
                }
                let mut valid = Vec::new();
                for id in ids {
                    if is_valid_device_id(Some(&id)) && !valid.contains(&id) {
                        valid.push(id);
                        if valid.len() >= MAX_DEVICES_PER_SERIAL {
                            break;
                        }
                    }
                }
                if !valid.is_empty() {
                    st.devices_by_serial.insert(serial, valid);
                }
            }
        }
        st.devices_file = Some(path);
    }

    pub fn use_blocked_file<F>(&self, path: PathBuf, still_blocked: F)
    where
        F: Fn(&str) -> bool,
    {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut loaded = false;
        if path.is_file() {
            if let Ok(raw) = fs::read_to_string(&path)
                && let Ok(saved) = serde_json::from_str::<HashMap<String, String>>(&raw)
            {
                for (serial, id) in saved {
                    if !serial.trim().is_empty()
                        && is_valid_device_id(Some(&id))
                        && still_blocked(&id)
                    {
                        st.blocked_serials.insert(serial, id);
                    }
                }
                loaded = true;
            }
        } else {
            loaded = true;
        }
        st.blocked_file_unreadable = !loaded && path.is_file();
        st.blocked_file = Some(path);
        // Rebuild missing entries after an interrupted save. Loading must not erase the file.
        Self::apply_blocks(&mut st, still_blocked);
    }

    fn apply_blocks(st: &mut UsbState, is_blocked: impl Fn(&str) -> bool) {
        // After reinstalling the app, a single serial may have several device IDs.
        st.blocked_serials.retain(|_, id| is_blocked(id));
        for (serial, ids) in &st.devices_by_serial {
            if let Some(id) = ids.iter().find(|id| is_blocked(id)) {
                st.blocked_serials.insert(serial.clone(), id.clone());
            }
        }
        st.keys
            .retain(|serial, _| !st.blocked_serials.contains_key(serial));
        st.wireless
            .retain(|serial, _| !st.blocked_serials.contains_key(serial));
    }

    pub fn sync_blocks(&self, is_blocked: impl Fn(&str) -> bool) -> bool {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::apply_blocks(&mut st, is_blocked);
        !st.blocked_file_unreadable
            && st
                .blocked_file
                .as_ref()
                .is_none_or(|p| save_blocked_locked(&st, p))
    }

    pub fn is_serial_blocked(&self, serial: &str) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .blocked_serials
            .contains_key(serial)
    }

    pub fn forget_authorization(&self, authorization: Option<&str>, device_id: &str) {
        if authorization.is_none() || !is_valid_device_id(Some(device_id)) {
            return;
        }
        let serials = self.serials_of(authorization);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        for s in serials {
            st.blocked_serials.insert(s.clone(), device_id.to_string());
            st.wireless.remove(&s);
            st.keys.remove(&s);
        }
        if let Some(path) = st.blocked_file.clone()
            && !st.blocked_file_unreadable
        {
            save_blocked_locked(&st, &path);
        }
    }
}

fn save_blocked_locked(st: &UsbState, path: &Path) -> bool {
    if st.blocked_serials.is_empty() {
        fs::remove_file(path).is_ok() || !path.exists()
    } else {
        save_json_private(path, &st.blocked_serials).is_ok()
    }
}

fn save_json_private<T: serde::Serialize>(path: &Path, val: &T) -> std::io::Result<()> {
    let json = serde_json::to_string(val).unwrap_or_else(|_| "{}".to_string());
    let tmp = path.with_extension("json.tmp");
    pb_config::paths::write_all_private(&tmp, json.as_bytes())?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn allowing_one_id_keeps_other_blocks_for_the_same_serial() {
        let usb = UsbLink::new(8767, "pin".into());
        usb.set_key("serial", "key");
        for id in ["first", "second"] {
            usb.remember_device(Some("Bearer key"), id);
        }
        assert!(usb.sync_blocks(|_| true));
        assert!(!usb.has_key("serial"));
        assert!(usb.sync_blocks(|id| id == "second"));
        usb.set_key("serial", "key");
        assert!(!usb.has_key("serial"));
        assert!(usb.sync_blocks(|_| false));
        assert!(!usb.has_key("serial"));
        usb.set_key("serial", "new");
        assert!(usb.has_key("serial"));
    }
}
