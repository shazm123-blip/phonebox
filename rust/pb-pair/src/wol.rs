//! Exact port of `WakeOnLan.cs` using native macOS `getifaddrs` (`AF_LINK` + `AF_INET`), zero subprocesses.

use std::collections::HashMap;
use std::ffi::CStr;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

use regex::Regex;

pub const PORT: u16 = 9;
const REPEATS: usize = 3;
const REPEAT_DELAY_MS: u64 = 100;
const MAX_REPORTED_MACS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanNic {
    pub name: String,
    pub address: Ipv4Addr,
    pub broadcast: Ipv4Addr,
    pub mac: [u8; 6],
    pub wired: bool,
}

pub fn try_parse_mac(text: Option<&str>) -> Option<[u8; 6]> {
    let t = text?.trim();
    if t.is_empty() {
        return None;
    }
    let hex: String = t.chars().filter(|&c| c != ':' && c != '-').collect();
    if hex.len() != 12 {
        return None;
    }
    let mut mac = [0u8; 6];
    for i in 0..6 {
        mac[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    if mac.iter().all(|&b| b == 0x00) || mac.iter().all(|&b| b == 0xFF) {
        return None;
    }
    Some(mac)
}

pub fn format_mac(mac: [u8; 6]) -> String {
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
    )
}

pub fn build_packet(mac: [u8; 6]) -> [u8; 102] {
    let mut packet = [0u8; 102];
    packet[..6].fill(0xFF);
    for i in 0..16 {
        packet[6 + i * 6..6 + (i + 1) * 6].copy_from_slice(&mac);
    }
    packet
}

pub fn is_local_broadcast(ip: Ipv4Addr) -> bool {
    if ip == Ipv4Addr::BROADCAST {
        return true;
    }
    let a = ip.octets();
    a[0] == 10 || (a[0] == 172 && (16..=31).contains(&a[1])) || (a[0] == 192 && a[1] == 168)
}

pub fn parse_args(args: Option<&str>) -> Result<([u8; 6], Option<Ipv4Addr>), String> {
    let parts: Vec<&str> = args.unwrap_or("").split_whitespace().collect();
    let Some(&first) = parts.first() else {
        return Err("not a valid MAC address (use AA:BB:CC:DD:EE:FF)".to_string());
    };
    let Some(mac) = try_parse_mac(Some(first)) else {
        return Err("not a valid MAC address (use AA:BB:CC:DD:EE:FF)".to_string());
    };
    if parts.len() > 2 {
        return Err(
            "too many values: use the MAC address and, optionally, a broadcast address".to_string(),
        );
    }
    let broadcast = if parts.len() == 2 {
        let raw_ip = parts[1];
        if raw_ip.bytes().filter(|&b| b == b'.').count() != 3 {
            return Err("not a local broadcast address (use this network's, such as 192.168.1.255, or 255.255.255.255)".to_string());
        }
        let Ok(ip) = raw_ip.parse::<Ipv4Addr>() else {
            return Err("not a local broadcast address (use this network's, such as 192.168.1.255, or 255.255.255.255)".to_string());
        };
        if !is_local_broadcast(ip) {
            return Err("not a local broadcast address (use this network's, such as 192.168.1.255, or 255.255.255.255)".to_string());
        }
        Some(ip)
    } else {
        None
    };
    Ok((mac, broadcast))
}

pub fn is_vpn_or_container_adapter(desc: &str) -> bool {
    const VPN_PARTS: &[&str] = &[
        "vpn",
        "wireguard",
        "wintun",
        "tailscale",
        "zerotier",
        "hamachi",
        "nordlynx",
        "anyconnect",
        "globalprotect",
        "pangp",
        "fortinet",
        "check point",
        "juniper",
    ];
    let lower = desc.to_ascii_lowercase();
    if VPN_PARTS.iter().any(|p| lower.contains(p)) {
        return true;
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:tun|tap|utun|wg)\d*\b|\b(?:docker|virbr)\w*|\bveth[0-9a-f]*\b|\bbr-[0-9a-f]{12}\b")
            .expect("wol regex")
    });
    re.is_match(desc)
}

fn subnet_broadcast(ip: Ipv4Addr, mask: Ipv4Addr) -> Ipv4Addr {
    let a = ip.octets();
    let m = mask.octets();
    Ipv4Addr::new(a[0] | !m[0], a[1] | !m[1], a[2] | !m[2], a[3] | !m[3])
}

/// Discovers eligible private-LAN macOS NICs (with MAC + subnet broadcast) via `libc::getifaddrs`.
pub fn eligible_nics() -> Vec<LanNic> {
    let mut macs: HashMap<String, [u8; 6]> = HashMap::new();
    let mut ipv4s: Vec<(String, Ipv4Addr, Ipv4Addr)> = Vec::new();
    let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();

    // SAFETY: `getifaddrs` initializes `ifap` on success; `freeifaddrs` frees it before exit.
    let ret = unsafe { libc::getifaddrs(&mut ifap) };
    if ret == 0 && !ifap.is_null() {
        let mut cur = ifap;
        while !cur.is_null() {
            // SAFETY: `cur` is a valid node from `getifaddrs`.
            let ifa = unsafe { &*cur };
            cur = ifa.ifa_next;

            let flags = ifa.ifa_flags as i32;
            let is_up = (flags & libc::IFF_UP) != 0;
            let is_loopback = (flags & libc::IFF_LOOPBACK) != 0;
            let is_ptp = (flags & libc::IFF_POINTOPOINT) != 0;
            if !is_up || is_loopback || is_ptp || ifa.ifa_addr.is_null() || ifa.ifa_name.is_null() {
                continue;
            }
            // SAFETY: `ifa_name` is a kernel NUL-terminated string.
            let name = unsafe { CStr::from_ptr(ifa.ifa_name).to_str().unwrap_or("") }.to_string();
            // SAFETY: `ifa_addr` is non-null.
            let family = unsafe { (*ifa.ifa_addr).sa_family as i32 };

            if family == libc::AF_LINK {
                // SAFETY: `sa_family == AF_LINK`, so `ifa_addr` points to `libc::sockaddr_dl` on macOS.
                let sdl = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_dl) };
                if sdl.sdl_alen == 6 {
                    let nlen = sdl.sdl_nlen as usize;
                    let base = sdl.sdl_data.as_ptr().cast::<u8>();
                    // SAFETY: `sdl_data` holds `sdl_nlen` name bytes followed by `sdl_alen == 6` MAC bytes.
                    let slice = unsafe { std::slice::from_raw_parts(base.add(nlen), 6) };
                    let mut mac = [0u8; 6];
                    mac.copy_from_slice(slice);
                    if mac.iter().any(|&b| b != 0) {
                        macs.insert(name, mac);
                    }
                }
            } else if family == libc::AF_INET && !ifa.ifa_netmask.is_null() {
                // SAFETY: `sa_family == AF_INET`, both addr and netmask are `sockaddr_in`.
                let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
                let mask_sin = unsafe { &*(ifa.ifa_netmask as *const libc::sockaddr_in) };
                let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                let mask = Ipv4Addr::from(u32::from_be(mask_sin.sin_addr.s_addr));
                ipv4s.push((name, ip, mask));
            }
        }
        // SAFETY: `ifap` was returned by `getifaddrs` with `ret == 0`.
        unsafe { libc::freeifaddrs(ifap) };
    }

    let mut out = Vec::new();
    for (name, ip, mask) in ipv4s {
        let Some(&mac) = macs.get(&name) else {
            continue;
        };
        if is_vpn_or_container_adapter(&name) || pb_tls::lan::should_skip_adapter(&name, false) {
            continue;
        }
        let o = ip.octets();
        let private_lan = o[0] == 10
            || (o[0] == 172 && (16..=31).contains(&o[1]))
            || (o[0] == 192 && o[1] == 168);
        if !private_lan || mask == Ipv4Addr::BROADCAST {
            continue;
        }
        // On macOS en0 is typically Wi-Fi on MacBooks; en1+ / bridge are often wired docks/Ethernet
        let wired = name != "en0";
        out.push(LanNic {
            name,
            address: ip,
            broadcast: subnet_broadcast(ip, mask),
            mac,
            wired,
        });
    }
    out
}

/// Exact port of `WakeOnLan.LocalMacs()` (`WakeOnLan.cs:166-169`): wired first, dedup, max 4.
pub fn local_macs() -> Vec<String> {
    local_macs_from(&eligible_nics())
}

pub fn local_macs_from(nics: &[LanNic]) -> Vec<String> {
    let mut ordered: Vec<&LanNic> = nics.iter().collect();
    ordered.sort_by_key(|n| !n.wired);
    let mut out = Vec::new();
    for n in ordered {
        let f = format_mac(n.mac);
        if !out.contains(&f) {
            out.push(f);
            if out.len() >= MAX_REPORTED_MACS {
                break;
            }
        }
    }
    out
}

/// Sends WoL magic packets (3 rounds, 100ms apart) over UDP port 9.
pub fn wake(args: Option<&str>) -> Result<(), String> {
    let (mac, broadcast) = parse_args(args)?;
    let nics = eligible_nics();
    if nics.is_empty() {
        return Err(
            "no network interface to send from (a private LAN address is needed; Tailscale and VPN adapters do not count)".to_string(),
        );
    }
    if let Some(bcast) = broadcast
        && bcast != Ipv4Addr::BROADCAST
        && !nics.iter().any(|n| n.broadcast == bcast)
    {
        let known: Vec<String> = nics.iter().map(|n| n.broadcast.to_string()).collect();
        return Err(format!(
            "{bcast} is not the broadcast address of any of this computer's networks ({}) or 255.255.255.255",
            known.join(", ")
        ));
    }
    let packet = build_packet(mac);
    let mut delivered = false;
    let mut first_err: Option<String> = None;
    for round in 0..REPEATS {
        if round > 0 {
            thread::sleep(Duration::from_millis(REPEAT_DELAY_MS));
        }
        for nic in &nics {
            let targets: Vec<Ipv4Addr> = match broadcast {
                Some(b) => vec![b],
                None => vec![nic.broadcast, Ipv4Addr::BROADCAST],
            };
            for target in targets {
                match UdpSocket::bind(SocketAddrV4::new(nic.address, 0)).and_then(|s| {
                    s.set_broadcast(true)?;
                    s.send_to(&packet, SocketAddrV4::new(target, PORT))
                }) {
                    Ok(_) => delivered = true,
                    Err(e) => {
                        if first_err.is_none() {
                            first_err = Some(e.to_string());
                        }
                    }
                }
            }
        }
    }
    if delivered {
        Ok(())
    } else {
        Err(first_err.unwrap_or_else(|| "no packet could be sent".to_string()))
    }
}
