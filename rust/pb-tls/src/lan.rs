//! Port of `Lan.cs`: LAN IPv4/Tailscale address discovery via macOS `getifaddrs`,
//! port probing, constant-time token checks, and Wi-Fi path authorization.

use std::collections::HashSet;
use std::ffi::CStr;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};

use pb_gate::starts_with_segment;
use subtle::ConstantTimeEq;

pub const MAX_HOSTS: usize = 8;
pub const MAX_EXTRA_HOSTS: usize = 6;
const COPILOT_ENDPOINT: &str = "/api/hooks/copilot/permission";

/// Checks whether a TCP port can be opened on `bind_addr` (`Lan.PortProblem`, `Lan.cs:78-97`).
pub fn port_problem(port: u16, bind_addr: IpAddr) -> Option<&'static str> {
    match TcpListener::bind(SocketAddr::new(bind_addr, port)) {
        Ok(_) => None,
        Err(e) => Some(match e.kind() {
            std::io::ErrorKind::PermissionDenied => "reserved",
            std::io::ErrorKind::AddrInUse => "in-use",
            _ => "failed",
        }),
    }
}

pub fn accepted_extra_address(ip: Ipv4Addr) -> bool {
    let b = ip.octets();
    b[0] == 10
        || (b[0] == 172 && (16..=31).contains(&b[1]))
        || (b[0] == 192 && b[1] == 168)
        || (b[0] == 100 && (64..=127).contains(&b[1]))
}

pub fn normalize_extra_hosts(hosts: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in hosts {
        let Ok(ip) = raw.trim().parse::<Ipv4Addr>() else {
            continue;
        };
        if !accepted_extra_address(ip) {
            continue;
        }
        let s = ip.to_string();
        if !out.contains(&s) {
            out.push(s);
            if out.len() == MAX_EXTRA_HOSTS {
                break;
            }
        }
    }
    out
}

/// Exact port of `Lan.MergeAddresses` (`Lan.cs:136-144`).
pub fn merge_addresses(
    lan: &[String],
    tailscale: &[String],
    extra_hosts: &[String],
) -> Vec<String> {
    let extras = normalize_extra_hosts(extra_hosts);
    let mut seen: HashSet<String> = extras.iter().cloned().collect();
    let cap = MAX_HOSTS.saturating_sub(extras.len());
    let mut detected = Vec::new();
    for addr in lan.iter().chain(tailscale.iter()) {
        if detected.len() >= cap {
            break;
        }
        if seen.insert(addr.clone()) {
            detected.push(addr.clone());
        }
    }
    if let Some(vpn) = tailscale.iter().find(|a| !extras.contains(*a))
        && detected.len() > 1
        && !detected.contains(vpn)
        && let Some(last) = detected.last_mut()
    {
        *last = vpn.clone();
    }
    let mut res = extras;
    res.extend(detected);
    res
}

/// Exact port of `Lan.ShouldSkipAdapter` (`Lan.cs:176-179`).
pub fn should_skip_adapter(desc: &str, has_ipv4_gateway: bool) -> bool {
    if has_ipv4_gateway {
        return false;
    }
    let lower = desc.to_ascii_lowercase();
    [
        "virtual",
        "vethernet",
        "hyper-v",
        "wsl",
        "vmware",
        "bluetooth",
    ]
    .iter()
    .any(|pat| lower.contains(pat))
}

/// Discovers active private LAN IPv4 and Tailscale (`100.64.0.0/10`) addresses via `getifaddrs` (zero subprocesses).
pub fn addresses(extra_hosts: &[String]) -> Vec<String> {
    let mut lan = Vec::new();
    let mut tailscale = Vec::new();
    let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();

    // SAFETY: `getifaddrs` initializes `ifap` on success (`ret == 0`), and `freeifaddrs` frees it before return.
    let ret = unsafe { libc::getifaddrs(&mut ifap) };
    if ret == 0 && !ifap.is_null() {
        let mut cur = ifap;
        while !cur.is_null() {
            // SAFETY: `cur` is a valid node in the linked list returned by `getifaddrs`.
            let ifa = unsafe { &*cur };
            cur = ifa.ifa_next;

            let flags = ifa.ifa_flags as i32;
            let is_up = (flags & libc::IFF_UP) != 0;
            let is_loopback = (flags & libc::IFF_LOOPBACK) != 0;
            if !is_up || is_loopback || ifa.ifa_addr.is_null() {
                continue;
            }
            // SAFETY: `ifa_addr` is non-null; `sa_family` is always readable.
            let family = unsafe { (*ifa.ifa_addr).sa_family as i32 };
            if family != libc::AF_INET {
                continue;
            }
            let name = if ifa.ifa_name.is_null() {
                ""
            } else {
                // SAFETY: `ifa_name` is a NUL-terminated C string from the kernel.
                unsafe { CStr::from_ptr(ifa.ifa_name).to_str().unwrap_or("") }
            };
            let is_tailscale = name.to_ascii_lowercase().contains("tailscale");
            if !is_tailscale && should_skip_adapter(name, false) {
                continue;
            }
            // SAFETY: `sa_family == AF_INET`, so `ifa_addr` points to `libc::sockaddr_in`.
            let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
            let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
            let b = ip.octets();
            if b[0] == 100 && (64..=127).contains(&b[1]) {
                tailscale.push(ip.to_string());
            } else if b[0] == 10
                || (b[0] == 172 && (16..=31).contains(&b[1]))
                || (b[0] == 192 && b[1] == 168)
            {
                lan.push(ip.to_string());
            }
        }
        // SAFETY: `ifap` was returned by `getifaddrs` with `ret == 0`.
        unsafe { libc::freeifaddrs(ifap) };
    }

    merge_addresses(&lan, &tailscale, extra_hosts)
}

/// Constant-time string comparison matching `CryptographicOperations.FixedTimeEquals`.
pub fn fixed_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    bool::from(ab.ct_eq(bb))
}

pub fn matches_bearer(header: Option<&str>, token: &str) -> bool {
    let Some(h) = header else {
        return false;
    };
    let Some(given) = h.strip_prefix("Bearer ") else {
        return false;
    };
    fixed_time_eq(given, token)
}

pub fn matches_query(given: Option<&str>, token: &str) -> bool {
    let Some(g) = given.filter(|s| !s.is_empty()) else {
        return false;
    };
    fixed_time_eq(g, token)
}

pub fn is_pairing_claim(method: &str, path: &str) -> bool {
    method == "POST" && path == "/api/pair/claim"
}

fn is_copilot_bridge(path: &str) -> bool {
    if path.eq_ignore_ascii_case(COPILOT_ENDPOINT) {
        return true;
    }
    if !starts_with_segment(path, COPILOT_ENDPOINT) {
        return false;
    }
    let rest = &path[COPILOT_ENDPOINT.len()..];
    let Some(id) = rest.strip_prefix('/') else {
        return false;
    };
    !id.is_empty() && !id.contains('/') && !id.eq_ignore_ascii_case("history")
}

pub fn is_webhook(path: &str) -> bool {
    starts_with_segment(path, "/api/push")
        || starts_with_segment(path, "/api/notify")
        || starts_with_segment(path, "/api/goto")
        || starts_with_segment(path, "/api/refresh")
        || is_copilot_bridge(path)
}

/// Exact port of `Lan.AllowedOverLan` (`Lan.cs:194-254`).
pub fn allowed_over_lan(path: &str) -> bool {
    const EXACT: &[&str] = &[
        "/api/controls/spotify/state",
        "/api/controls/spotify/library",
        "/api/controls/plex/state",
        "/api/controls/state",
        "/api/controls/levels",
        "/api/controls/listen",
        "/api/stocks",
        "/api/stocks/minutes",
        "/api/guba",
        "/api/conversation/process",
        "/api/lyrics",
        "/api/wallpaper",
        "/api/font",
        "/api/llamaswap",
        "/api/mqtt/status",
        "/api/klipper",
        "/api/github-stars",
        "/api/bambu",
        "/api/bambu/camera",
        "/api/octoprint",
        "/api/websites",
        "/api/trello",
        "/api/trello/open",
        "/api/gitea",
        "/api/mail",
        "/api/jellyfin",
        "/api/jellyfin/poster",
        "/api/computer-time",
        "/api/app/apk",
        "/api/dictate",
        "/api/steam/library",
        "/api/steam/cover",
        "/api/steam/launch",
        "/api/camera",
        "/api/spectrum",
        "/api/steam",
        "/api/steam/avatar",
        "/api/slack",
        "/api/slack/refresh",
        "/api/pair/claim",
        "/api/wake/macs",
        "/api/bridge/clipboard",
        "/api/bridge/stream",
        "/api/bridge/notification",
    ];
    if EXACT.iter().any(|e| e.eq_ignore_ascii_case(path)) {
        return true;
    }
    if starts_with_segment(path, "/api/pets")
        && !path.eq_ignore_ascii_case("/api/pets")
        && !path.eq_ignore_ascii_case("/api/pets/")
    {
        return true;
    }
    const SEGMENTS: &[&str] = &[
        "/api/controls/spotify/action",
        "/api/controls/plex/action",
        "/api/controls/radio-logo",
        "/api/controls/command",
        "/api/controls/obs",
        "/api/state",
        "/api/config",
        "/api/art",
        "/api/media",
        "/api/volume",
        "/api/quotas",
        "/api/ai-usage",
        "/api/thermal",
        "/api/mqtt/action",
        "/api/work",
        "/api/procs",
        "/api/run",
        "/api/apps",
        "/api/shortcuts/icon",
        "/api/sound",
        "/api/console",
        "/api/widget",
        "/api/calendar",
        "/api/feeds",
        "/api/photos",
        "/api/docker",
        "/api/obs",
        "/api/discord",
        "/api/batteries",
        "/api/clipboard",
        "/api/ha/states",
        "/api/ha/toggle",
        "/api/approvals",
        "/api/rules/pause",
        "/api/phone/battery",
        "/api/stream",
        "/api/trackpad",
    ];
    SEGMENTS.iter().any(|s| starts_with_segment(path, s)) || is_webhook(path)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanAccess {
    Denied,
    Phone,
    Webhook,
    PairingClaim,
}

#[derive(Debug, Clone)]
pub struct LanAuthConfig {
    pub enabled: bool,
    pub token: String,
    pub webhook_token: String,
}

/// Exact port of `Lan.AuthorizeRequest` (`Lan.cs:279-291`).
pub fn authorize_request(
    lan: &LanAuthConfig,
    method: &str,
    path: &str,
    origin: &str,
    authorization: Option<&str>,
    query_token: Option<&str>,
) -> LanAccess {
    if !lan.enabled || !origin.is_empty() || !allowed_over_lan(path) {
        return LanAccess::Denied;
    }
    let shared_key = lan.token == lan.webhook_token;
    if !shared_key && !lan.token.is_empty() && matches_bearer(authorization, &lan.token) {
        return LanAccess::Phone;
    }
    if is_webhook(path)
        && !lan.webhook_token.is_empty()
        && (matches_bearer(authorization, &lan.webhook_token)
            || matches_query(query_token, &lan.webhook_token))
    {
        return LanAccess::Webhook;
    }
    if is_pairing_claim(method, path) {
        return LanAccess::PairingClaim;
    }
    LanAccess::Denied
}
