//! Native async Tokio `usbmuxd` iOS USB bridge (`agent/PhoneBox.Agent/IosUsbBridge.cs`).
//!
//! Speaks `/var/run/usbmuxd` directly with XML plist framing, `htons(8765)` port byte order,
//! byte-by-byte unbuffered `PhoneBox-USB 1` + HMAC-SHA256 handshake, and bidirectional TLS forwarding.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::Duration;

use hmac::{Hmac, Mac};
use sha2::Sha256;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, UnixStream};

pub const PHONE_PORT: u16 = 8765;
/// `usbmuxd` expects `PortNumber` in network byte order (`htons(8765) == 0x3D22 == 15650`).
pub const SWAPPED_PHONE_PORT: u16 = PHONE_PORT.swap_bytes();
pub const PIPE_COUNT: usize = 12;
const USBMUXD_SOCKETS: &[&str] = &["/var/run/usbmuxd", "/run/usbmuxd"];
const RETRY_DELAY: Duration = Duration::from_secs(4);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const AGENT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

type HmacSha256 = Hmac<Sha256>;

pub fn usbmuxd_present() -> bool {
    USBMUXD_SOCKETS.iter().any(|p| Path::new(p).exists())
}

/// Encodes a `usbmuxd` v1 XML plist message (`IosUsbBridge.cs:237-248`).
pub fn encode_plist_message(xml: &str, tag: u32) -> Vec<u8> {
    let payload = xml.as_bytes();
    let total_len = (16 + payload.len()) as u32;
    let mut buf = Vec::with_capacity(16 + payload.len());
    buf.extend_from_slice(&total_len.to_le_bytes());
    buf.extend_from_slice(&1u32.to_le_bytes()); // version 1: XML plist
    buf.extend_from_slice(&8u32.to_le_bytes()); // message type 8: plist
    buf.extend_from_slice(&tag.to_le_bytes());
    buf.extend_from_slice(payload);
    buf
}

pub async fn read_message<R: AsyncRead + Unpin>(reader: &mut R) -> Result<(u32, Vec<u8>), String> {
    let mut header = [0u8; 16];
    reader
        .read_exact(&mut header)
        .await
        .map_err(|e| format!("usbmuxd header read: {e}"))?;
    let length = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    if !(16..=4_194_304).contains(&length) {
        return Err(format!("invalid usbmuxd message length: {length}"));
    }
    let msg_type = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    let payload_len = (length - 16) as usize;
    let mut payload = vec![0u8; payload_len];
    if payload_len > 0 {
        reader
            .read_exact(&mut payload)
            .await
            .map_err(|e| format!("usbmuxd payload read: {e}"))?;
    }
    Ok((msg_type, payload))
}

pub const LIST_DEVICES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>MessageType</key><string>ListDevices</string>
<key>ClientVersionString</key><string>PhoneBox</string>
<key>ProgName</key><string>PhoneBox</string>
<key>kLibUSBMuxVersion</key><integer>3</integer>
</dict></plist>"#;

pub fn connect_plist(device_id: i32) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>MessageType</key><string>Connect</string>
<key>DeviceID</key><integer>{device_id}</integer>
<key>PortNumber</key><integer>{SWAPPED_PHONE_PORT}</integer>
<key>ClientVersionString</key><string>PhoneBox</string>
<key>ProgName</key><string>PhoneBox</string>
</dict></plist>"#
    )
}

/// Parses `ListDevices` XML plist returning USB `DeviceID`s first, then entries without `ConnectionType`,
/// skipping explicit `Network` devices (`IosUsbBridge.cs:286-311`).
pub fn parse_usb_devices(xml: &str) -> Vec<i32> {
    let Some(list_start) = xml.find("<key>DeviceList</key>") else {
        return Vec::new();
    };
    let rest = &xml[list_start..];
    let Some(arr_start) = rest.find("<array>") else {
        return Vec::new();
    };
    let Some(arr_end) = rest[arr_start..].find("</array>") else {
        return Vec::new();
    };
    let array_body = &rest[arr_start + "<array>".len()..arr_start + arr_end];

    let mut usb = Vec::new();
    let mut fallback = Vec::new();

    // Split top-level `<dict>...</dict>` entries tracking nesting depth (Properties is a nested `<dict>`)
    let mut pos = 0;
    while let Some(rel_open) = array_body[pos..].find("<dict>") {
        let start = pos + rel_open;
        let mut depth = 0usize;
        let mut cursor = start;
        let mut end = None;
        while cursor < array_body.len() {
            if array_body[cursor..].starts_with("<dict>") {
                depth += 1;
                cursor += "<dict>".len();
            } else if array_body[cursor..].starts_with("</dict>") {
                depth -= 1;
                cursor += "</dict>".len();
                if depth == 0 {
                    end = Some(cursor);
                    break;
                }
            } else {
                cursor += 1;
            }
        }
        let Some(entry_end) = end else {
            break;
        };
        let entry = &array_body[start..entry_end];
        pos = entry_end;

        if let Some(id) = extract_plist_int(entry, "DeviceID")
            && id > 0
        {
            match extract_plist_string(entry, "ConnectionType").as_deref() {
                Some("USB") => {
                    if !usb.contains(&id) {
                        usb.push(id);
                    }
                }
                Some(_) => {} // explicitly Network or other transport
                None => {
                    if !fallback.contains(&id) {
                        fallback.push(id);
                    }
                }
            }
        }
    }

    for id in fallback {
        if !usb.contains(&id) {
            usb.push(id);
        }
    }
    usb
}

/// Checks whether a `usbmuxd` Connect reply succeeded (`IosUsbBridge.cs:314-330`).
pub fn connect_succeeded(msg_type: u32, payload: &[u8]) -> bool {
    if msg_type == 1 {
        return payload.len() >= 4
            && u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) == 0;
    }
    if msg_type != 8 {
        return false;
    }
    let xml = String::from_utf8_lossy(payload);
    extract_plist_string(&xml, "MessageType").as_deref() == Some("Result")
        && extract_plist_int(&xml, "Number") == Some(0)
}

fn extract_plist_string(xml: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{key}</key>");
    let idx = xml.find(&needle)? + needle.len();
    let rest = xml[idx..].trim_start();
    let after_open = rest.strip_prefix("<string>")?;
    let end = after_open.find("</string>")?;
    Some(after_open[..end].trim().to_string())
}

fn extract_plist_int(xml: &str, key: &str) -> Option<i32> {
    let needle = format!("<key>{key}</key>");
    let idx = xml.find(&needle)? + needle.len();
    let rest = xml[idx..].trim_start();
    let after_open = rest.strip_prefix("<integer>")?;
    let end = after_open.find("</integer>")?;
    after_open[..end].trim().parse::<i32>().ok()
}

/// Parses `"PhoneBox-USB 1 <64-hex>"` challenge line (`IosUsbBridge.cs:334-343`).
pub fn parse_challenge(line: &str) -> Option<String> {
    let rest = line.strip_prefix("PhoneBox-USB 1 ")?.trim();
    if rest.len() == 64 && rest.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(rest.to_ascii_lowercase())
    } else {
        None
    }
}

/// Computes `HMAC-SHA256(token, nonce)` as 64 lowercase hex digits (`IosUsbBridge.cs:345-349`).
pub fn compute_auth(token: &str, nonce: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(token.as_bytes()).expect("HMAC accepts any key size");
    mac.update(nonce.as_bytes());
    let digest = mac.finalize().into_bytes();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Reads a single `\n`-terminated control line ONE BYTE AT A TIME so the first TLS ClientHello
/// byte after `GO\n` is never buffered/swallowed (`IosUsbBridge.cs:354-366`).
pub async fn read_line_unbuffered<R: AsyncRead + Unpin>(
    reader: &mut R,
    limit: usize,
) -> Option<String> {
    let mut one = [0u8; 1];
    let mut buf = Vec::with_capacity(limit);
    while buf.len() < limit {
        match reader.read(&mut one).await {
            Ok(0) | Err(_) => return None,
            Ok(_) => {
                if one[0] == b'\n' {
                    if buf.last() == Some(&b'\r') {
                        buf.pop();
                    }
                    return Some(String::from_utf8_lossy(&buf).into_owned());
                }
                buf.push(one[0]);
            }
        }
    }
    None
}

async fn connect_usbmuxd() -> Result<UnixStream, String> {
    let mut last_err = None;
    for path in USBMUXD_SOCKETS {
        match UnixStream::connect(path).await {
            Ok(s) => return Ok(s),
            Err(e) => last_err = Some(e.to_string()),
        }
    }
    Err(last_err.unwrap_or_else(|| "usbmuxd socket unavailable".to_string()))
}

async fn write_all_flush<W: AsyncWrite + Unpin>(w: &mut W, data: &[u8]) -> Result<(), String> {
    w.write_all(data).await.map_err(|e| format!("write: {e}"))?;
    w.flush().await.map_err(|e| format!("flush: {e}"))
}

/// Spawns the iOS USB bridge workers ONLY when `active_lan_port` is `Some(port)`.
/// When Wi-Fi is off, spawns zero background tasks (zero idle wakeups).
pub fn spawn_if_enabled(config: Arc<pb_config::ConfigStore>, active_lan_port: Option<u16>) {
    let Some(target_port) = active_lan_port.filter(|&p| p > 0) else {
        return;
    };
    let preferred = Arc::new(AtomicI32::new(0));
    for idx in 0..PIPE_COUNT {
        let cfg = Arc::clone(&config);
        let pref = Arc::clone(&preferred);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis((idx as u64) * 150)).await;
            loop {
                let (live, _) = cfg.get_live();
                let lan_obj = live.get("lan").and_then(|v| v.as_object());
                let enabled = lan_obj
                    .and_then(|m| m.get("enabled"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let token = lan_obj
                    .and_then(|m| m.get("token"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();

                if enabled && !token.is_empty() && usbmuxd_present() {
                    let _ = run_one_pipe(idx, target_port, &token, &pref, &cfg).await;
                }
                tokio::time::sleep(RETRY_DELAY).await;
            }
        });
    }
}

async fn run_one_pipe(
    index: usize,
    target_port: u16,
    token: &str,
    preferred: &AtomicI32,
    config: &pb_config::ConfigStore,
) -> Result<(), String> {
    let mut mux = tokio::time::timeout(HANDSHAKE_TIMEOUT, connect_usbmuxd())
        .await
        .map_err(|_| "usbmuxd connect timeout".to_string())??;
    write_all_flush(&mut mux, &encode_plist_message(LIST_DEVICES_XML, 1)).await?;
    let (mtype, payload) = tokio::time::timeout(HANDSHAKE_TIMEOUT, read_message(&mut mux))
        .await
        .map_err(|_| "usbmuxd list timeout".to_string())??;
    drop(mux);
    if mtype != 8 {
        return Ok(());
    }
    let mut candidates = parse_usb_devices(&String::from_utf8_lossy(&payload));
    if candidates.is_empty() {
        return Ok(());
    }
    let pref = preferred.load(Ordering::Relaxed);
    let first = candidates.get(index).copied().unwrap_or(pref);
    candidates.sort_by_key(|&id| (id != first, id != pref));

    let rotate_idle = candidates.len() > PIPE_COUNT;
    for device_id in candidates {
        let Ok(Ok(mut phone)) = tokio::time::timeout(HANDSHAKE_TIMEOUT, connect_usbmuxd()).await
        else {
            continue;
        };
        if write_all_flush(
            &mut phone,
            &encode_plist_message(&connect_plist(device_id), 2),
        )
        .await
        .is_err()
        {
            continue;
        }
        let Ok(Ok((rt, rp))) =
            tokio::time::timeout(HANDSHAKE_TIMEOUT, read_message(&mut phone)).await
        else {
            continue;
        };
        if !connect_succeeded(rt, &rp) {
            continue;
        }
        let Ok(Some(challenge)) =
            tokio::time::timeout(HANDSHAKE_TIMEOUT, read_line_unbuffered(&mut phone, 256)).await
        else {
            continue;
        };
        let Some(nonce) = parse_challenge(&challenge) else {
            continue;
        };
        let auth_line = format!("AUTH {}\n", compute_auth(token, &nonce));
        if write_all_flush(&mut phone, auth_line.as_bytes())
            .await
            .is_err()
        {
            continue;
        }
        let go_line = if rotate_idle {
            tokio::time::timeout(
                Duration::from_secs(30),
                read_line_unbuffered(&mut phone, 16),
            )
            .await
            .ok()
            .flatten()
        } else {
            read_line_unbuffered(&mut phone, 16).await
        };
        if go_line.as_deref() != Some("GO") {
            continue;
        }
        // Re-check lan.enabled after receiving GO before opening loopback connection
        let still_enabled = {
            let (live, _) = config.get_cached();
            live.get("lan")
                .and_then(|v| v.as_object())
                .and_then(|m| m.get("enabled"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        };
        if !still_enabled {
            return Ok(());
        }
        preferred.store(device_id, Ordering::Relaxed);
        let mut agent = tokio::time::timeout(
            AGENT_CONNECT_TIMEOUT,
            TcpStream::connect(("127.0.0.1", target_port)),
        )
        .await
        .map_err(|_| "agent connect timeout".to_string())?
        .map_err(|e| format!("agent connect: {e}"))?;
        let _ = agent.set_nodelay(true);
        let _ = tokio::io::copy_bidirectional(&mut phone, &mut agent).await;
        return Ok(());
    }
    Ok(())
}
