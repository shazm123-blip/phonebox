//! Exact macOS 64-bit network byte counter & adapter discovery via `NET_RT_IFLIST2` + `SIOCGIFMEDIA`.
//! Direct port of `Unix/MacNetwork.cs`, `NetworkRateSampler.cs`, and `SystemMonitor.cs:809-913`.

use std::collections::HashMap;
use std::io;
use std::os::fd::RawFd;
use std::ptr;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use serde::Serialize;

const MAX_BUFFER_BYTES: usize = 4 * 1024 * 1024;
const RTM_IFINFO2: u8 = 18;
const IFF_UP: i32 = 0x1;
const IFF_RUNNING: i32 = 0x40;
const RTA_IFP: i32 = 0x10;
const AF_LINK_BYTE: u8 = 18;
const SIOCGIFMEDIA: libc::c_ulong = 0xc02c_6938;
const IFM_AVALID: i32 = 0x1;
const IFM_ACTIVE: i32 = 0x2;

unsafe extern "C" {
    // Non-variadic Darwin syscall entry avoiding arm64 varargs ABI mismatch (`MacNetwork.cs:126`).
    #[link_name = "__ioctl"]
    fn darwin_ioctl(fd: libc::c_int, request: libc::c_ulong, arg: *mut libc::c_void)
    -> libc::c_int;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IfaceKind {
    Ethernet,
    Wifi,
    Loopback,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdapterInfo {
    pub name: String,
    pub description: String,
    pub auto: bool,
}

fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return true;
    }
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

/// Matches `SystemMonitor.Counted` (`SystemMonitor.cs:809-823`) on macOS (zero allocations).
pub fn counted(name: &str, description: &str, kind: IfaceKind, chosen: &[String]) -> bool {
    if !chosen.is_empty() {
        return chosen.iter().any(|c| c.eq_ignore_ascii_case(name));
    }
    if !matches!(kind, IfaceKind::Ethernet | IfaceKind::Wifi) {
        return false;
    }
    if name.starts_with("docker")
        || name.starts_with("veth")
        || name.starts_with("br-")
        || name.starts_with("virbr")
        || name.starts_with("utun")
        || name.starts_with("awdl")
        || name.starts_with("llw")
    {
        return false;
    }
    let has_excluded = |s: &str| {
        contains_ascii_ci(s, "virtual")
            || contains_ascii_ci(s, "hyper-v")
            || contains_ascii_ci(s, "vethernet")
            || contains_ascii_ci(s, "vmware")
            || contains_ascii_ci(s, "wsl")
            || s.contains("TAP")
            || contains_ascii_ci(s, "bluetooth")
    };
    !(has_excluded(description) || has_excluded(name))
}

pub fn has_link_fallback(errno: i32, flags: i32) -> bool {
    matches!(errno, libc::EINVAL | libc::ENOTSUP | libc::EOPNOTSUPP) && (flags & IFF_RUNNING) != 0
}

fn has_link(sock: RawFd, name: &str, flags: i32, media_req: &mut [u8; 44]) -> bool {
    media_req.fill(0);
    let nb = name.as_bytes();
    if nb.len() >= 16 {
        return false; // IFNAMSIZ includes NUL
    }
    media_req[..nb.len()].copy_from_slice(nb);
    // SAFETY: `media_req` is a 44-byte `struct ifmediareq` matching `SIOCGIFMEDIA` (`0xc02c6938`).
    let rc = unsafe { darwin_ioctl(sock, SIOCGIFMEDIA, media_req.as_mut_ptr().cast()) };
    if rc < 0 {
        let err = io::Error::last_os_error().raw_os_error().unwrap_or(0);
        return has_link_fallback(err, flags);
    }
    let status = i32::from_le_bytes([media_req[24], media_req[25], media_req[26], media_req[27]]);
    (status & IFM_AVALID) != 0 && (status & IFM_ACTIVE) != 0
}

struct NetState {
    buf: Vec<u8>,
    sock: RawFd,
    media_req: [u8; 44],
}

fn net_state() -> &'static Mutex<NetState> {
    static STATE: OnceLock<Mutex<NetState>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(NetState {
            buf: vec![0u8; 32 * 1024],
            sock: -1,
            media_req: [0u8; 44],
        })
    })
}

#[derive(Debug, Clone)]
struct ParsedIface {
    name: String,
    kind: IfaceKind,
    flags: i32,
    rx: u64,
    tx: u64,
}

fn read_iflist2_raw(st: &mut NetState) -> Option<usize> {
    let mut mib: [libc::c_int; 6] = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];
    let mut len = st.buf.len();
    // SAFETY: `mib` has 6 elements; `st.buf` has `len` writable bytes.
    let mut rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            6,
            st.buf.as_mut_ptr().cast(),
            &mut len,
            ptr::null_mut(),
            0,
        )
    };
    if rc == -1 && io::Error::last_os_error().raw_os_error() == Some(libc::ENOMEM) {
        let mut needed: usize = 0;
        // SAFETY: querying required buffer size with NULL `oldp`.
        if unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                6,
                ptr::null_mut(),
                &mut needed,
                ptr::null_mut(),
                0,
            )
        } != 0
            || needed == 0
        {
            return None;
        }
        let basis = needed.max(st.buf.len() + 1);
        let grown = basis + basis.div_ceil(4);
        if grown > MAX_BUFFER_BYTES {
            return None;
        }
        st.buf.resize(grown, 0);
        len = st.buf.len();
        // SAFETY: `st.buf` resized to `grown` bytes.
        rc = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                6,
                st.buf.as_mut_ptr().cast(),
                &mut len,
                ptr::null_mut(),
                0,
            )
        };
    }
    if rc == 0 && len <= st.buf.len() {
        Some(len)
    } else {
        None
    }
}

/// Pure parser for `NET_RT_IFLIST2` buffer (`MacNetwork.cs:56-106`), exposed for unit testing.
pub fn parse_iflist2_entries(buf: &[u8]) -> Vec<(String, IfaceKind, i32, u64, u64)> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 4 <= buf.len() {
        let msglen = u16::from_le_bytes([buf[off], buf[off + 1]]) as usize;
        if msglen < 4 || off + msglen > buf.len() {
            break;
        }
        let end = off + msglen;
        if buf[off + 3] == RTM_IFINFO2 && msglen >= 160 {
            let flags =
                i32::from_le_bytes([buf[off + 8], buf[off + 9], buf[off + 10], buf[off + 11]]);
            let addrs =
                i32::from_le_bytes([buf[off + 4], buf[off + 5], buf[off + 6], buf[off + 7]]);
            if (flags & IFF_UP) != 0 && (addrs & RTA_IFP) != 0 {
                let mut sa = off + 160;
                let mut bit = 1i32;
                while bit < RTA_IFP {
                    if (addrs & bit) != 0 {
                        if sa >= end {
                            sa = end;
                            break;
                        }
                        let sa_len = buf[sa] as usize;
                        sa += if sa_len == 0 { 4 } else { (sa_len + 3) & !3 };
                    }
                    bit <<= 1;
                }
                if sa + 8 <= end && buf[sa + 1] == AF_LINK_BYTE {
                    let name_len = buf[sa + 5] as usize;
                    if sa + 8 + name_len <= end {
                        let raw_name = &buf[sa + 8..sa + 8 + name_len];
                        let name = String::from_utf8_lossy(raw_name)
                            .trim_end_matches('\0')
                            .to_string();
                        if !name.is_empty() {
                            let kind = match buf[off + 32] {
                                0x6 | 0x7 => IfaceKind::Ethernet,
                                0x47 => IfaceKind::Wifi,
                                0x18 => IfaceKind::Loopback,
                                _ => IfaceKind::Unknown,
                            };
                            let rx = u64::from_le_bytes(
                                buf[off + 96..off + 104].try_into().expect("8B"),
                            );
                            let tx = u64::from_le_bytes(
                                buf[off + 104..off + 112].try_into().expect("8B"),
                            );
                            out.push((name, kind, flags, rx, tx));
                        }
                    }
                }
            }
        }
        off = end;
    }
    out
}

fn read_live_ifaces<F>(mut want: F) -> Option<Vec<ParsedIface>>
where
    F: FnMut(&str, IfaceKind) -> bool,
{
    let mut st = net_state().lock().unwrap_or_else(|e| e.into_inner());
    if st.sock < 0 {
        // SAFETY: creating a plain UDP socket fd kept for SIOCGIFMEDIA ioctls.
        st.sock = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) };
        if st.sock < 0 {
            return None;
        }
    }
    let len = read_iflist2_raw(&mut st)?;
    let sock = st.sock;
    let entries = parse_iflist2_entries(&st.buf[..len]);
    let mut media_req = st.media_req;
    let mut live = Vec::with_capacity(entries.len());
    for (name, kind, flags, rx, tx) in entries {
        // Apply pure predicate BEFORE issuing `SIOCGIFMEDIA` ioctl (~80% fewer ioctls/s).
        if want(&name, kind) && has_link(sock, &name, flags, &mut media_req) {
            live.push(ParsedIface {
                name,
                kind,
                flags,
                rx,
                tx,
            });
        }
    }
    st.media_req = media_req;
    Some(live)
}

/// Reads current 64-bit `(rx, tx)` byte counters for counted active adapters.
pub fn read_bytes(chosen: &[String]) -> Option<HashMap<String, (u64, u64)>> {
    let live = read_live_ifaces(|name, kind| counted(name, name, kind, chosen))?;
    let mut map = HashMap::with_capacity(live.len());
    for iface in live {
        let _ = iface.flags;
        map.insert(iface.name, (iface.rx, iface.tx));
    }
    Some(map)
}

/// Lists active non-loopback adapters for `GET /api/network/adapters` (`SystemMonitor.Adapters`).
pub fn adapters() -> Vec<AdapterInfo> {
    let Some(live) = read_live_ifaces(|_, kind| kind != IfaceKind::Loopback) else {
        return Vec::new();
    };
    live.into_iter()
        .map(|i| {
            let auto = counted(&i.name, &i.name, i.kind, &[]);
            AdapterInfo {
                description: i.name.clone(),
                name: i.name,
                auto,
            }
        })
        .collect()
}

/// Computes `(down_bps, up_bps)` between two counter snapshots (`SystemMonitor.NetworkRates`).
pub fn network_rates(
    before: &HashMap<String, (u64, u64)>,
    after: &HashMap<String, (u64, u64)>,
    seconds: f64,
) -> (f64, f64) {
    let secs = seconds.max(0.001);
    let mut rx = 0.0f64;
    let mut tx = 0.0f64;
    for (id, &(now_rx, now_tx)) in after {
        if let Some(&(prev_rx, prev_tx)) = before.get(id) {
            if now_rx >= prev_rx {
                rx += (now_rx - prev_rx) as f64;
            }
            if now_tx >= prev_tx {
                tx += (now_tx - prev_tx) as f64;
            }
        }
    }
    (rx / secs, tx / secs)
}

type CounterMap = HashMap<String, (u64, u64)>;

/// Stateful per-tick rate tracker matching `NetworkRateSampler.cs`.
#[derive(Default)]
pub struct NetworkRateSampler {
    before: Option<(CounterMap, Instant)>,
    rate: (f64, f64),
}

impl NetworkRateSampler {
    pub fn sample(&mut self, chosen: &[String], now: Instant) -> (f64, f64) {
        let Some(current) = read_bytes(chosen) else {
            return self.rate;
        };
        if let Some((ref prev, prev_at)) = self.before {
            let secs = now.saturating_duration_since(prev_at).as_secs_f64();
            self.rate = network_rates(prev, &current, secs);
        }
        self.before = Some((current, now));
        self.rate
    }

    pub fn reset(&mut self) {
        self.before = None;
        self.rate = (0.0, 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counted_filters_virtual_and_loopback_case_insensitively() {
        let none: &[String] = &[];
        assert!(counted("en0", "", IfaceKind::Wifi, none));
        assert!(counted("en1", "", IfaceKind::Ethernet, none));
        assert!(!counted("lo0", "", IfaceKind::Loopback, none));
        assert!(!counted("utun4", "", IfaceKind::Ethernet, none));
        assert!(!counted("awdl0", "", IfaceKind::Wifi, none));
        assert!(!counted("llw0", "", IfaceKind::Wifi, none));
        assert!(!counted("en5", "VMware Adapter", IfaceKind::Ethernet, none));
        assert!(!counted("en6", "Bluetooth PAN", IfaceKind::Ethernet, none));
        assert!(!counted("en7", "OpenVPN TAP", IfaceKind::Ethernet, none));
        assert!(counted(
            "en0",
            "Wi-Fi",
            IfaceKind::Wifi,
            &["EN0".to_string()]
        ));
        assert!(!counted(
            "en1",
            "",
            IfaceKind::Ethernet,
            &["en0".to_string()]
        ));
    }
}
