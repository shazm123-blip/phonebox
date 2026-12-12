//! Demand-gated native ICMP latency monitor (`PingMonitor.cs`).
//!
//! Zero background wakeups when `ping.host` is empty or no panel/rule is watching (60s idle window);
//! when active, uses macOS unprivileged `SOCK_DGRAM` `IPPROTO_ICMP` via `spawn_blocking` + `poll(2)`
//! (0 subprocess forks) with automatic `/sbin/ping` fallback for IPv6 or restricted environments.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::process::Stdio;
use std::sync::atomic::{AtomicI64, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use tokio::process::Command;
use tokio::sync::Notify;

const IDLE_WINDOW_MS: i64 = 60_000;
const DNS_CACHE_TTL: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PingSnapshot {
    pub host: String,
    pub ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub loss_pct: f64,
}

struct PingState {
    host: String,
    samples: VecDeque<Option<f64>>,
    snap: Option<PingSnapshot>,
}

struct DnsCache {
    host: String,
    ipv4: Option<Ipv4Addr>,
    at: Instant,
}

pub struct PingMonitor {
    config: Arc<pb_config::ConfigStore>,
    state: Mutex<PingState>,
    dns_cache: Mutex<Option<DnsCache>>,
    origin: Instant,
    last_wanted_ms: AtomicI64,
    demand_wake: Notify,
}

impl PingMonitor {
    pub fn new(config: Arc<pb_config::ConfigStore>) -> Arc<Self> {
        Arc::new(Self {
            config,
            state: Mutex::new(PingState {
                host: String::new(),
                samples: VecDeque::with_capacity(64),
                snap: None,
            }),
            dns_cache: Mutex::new(None),
            origin: Instant::now(),
            last_wanted_ms: AtomicI64::new(-IDLE_WINDOW_MS * 2),
            demand_wake: Notify::new(),
        })
    }

    fn elapsed_ms(&self) -> i64 {
        self.origin.elapsed().as_millis() as i64
    }

    fn current_host_and_rule(&self) -> (String, bool) {
        let (cfg, _) = self.config.get_cached();
        let host = cfg
            .get("ping")
            .and_then(Value::as_object)
            .and_then(|o| o.get("host"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let has_rule = cfg
            .get("rules")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter().any(|r| {
                    r.get("enabled").and_then(Value::as_bool) != Some(false)
                        && r.get("when")
                            .and_then(Value::as_str)
                            .is_some_and(|w| w.starts_with("ping"))
                })
            });
        (host, has_rule)
    }

    fn current_host(&self) -> String {
        self.current_host_and_rule().0
    }

    fn is_wanted(&self, has_ping_rule: bool) -> bool {
        has_ping_rule
            || self.elapsed_ms() - self.last_wanted_ms.load(Ordering::Relaxed) < IDLE_WINDOW_MS
    }

    pub fn snapshot(&self) -> Option<PingSnapshot> {
        let want = self.current_host();
        if want.is_empty() {
            return None;
        }
        self.last_wanted_ms
            .store(self.elapsed_ms(), Ordering::Relaxed);
        self.demand_wake.notify_one();
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.snap.clone().filter(|s| s.host == want)
    }

    async fn resolve_ipv4(&self, host: &str) -> Option<Ipv4Addr> {
        if let Ok(ip) = host.parse::<Ipv4Addr>() {
            return Some(ip);
        }
        if host.contains(':') {
            // IPv6 literal -> let subprocess fallback handle ping6/ping
            return None;
        }
        {
            let g = self.dns_cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ref c) = *g
                && c.host == host
                && c.at.elapsed() < DNS_CACHE_TTL
            {
                return c.ipv4;
            }
        }
        let h = host.to_string();
        let resolved = tokio::task::spawn_blocking(move || {
            (h.as_str(), 0)
                .to_socket_addrs()
                .ok()?
                .find_map(|sa| match sa.ip() {
                    IpAddr::V4(v4) => Some(v4),
                    IpAddr::V6(_) => None,
                })
        })
        .await
        .ok()
        .flatten();
        *self.dns_cache.lock().unwrap_or_else(|e| e.into_inner()) = Some(DnsCache {
            host: host.to_string(),
            ipv4: resolved,
            at: Instant::now(),
        });
        resolved
    }

    /// Starts the ping background task ONLY when a ping host is configured AND actively wanted
    /// by a connected panel or enabled ping rule (0 Hz wakeups while idle).
    pub fn spawn(self: &Arc<Self>) {
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let cfg_wake = Arc::new(Notify::new());
            let wake_cb = Arc::clone(&cfg_wake);
            let hook: Arc<dyn Fn() + Send + Sync> = Arc::new(move || wake_cb.notify_one());
            this.config.add_change_hook(Arc::downgrade(&hook));
            let _keep_hook = hook;
            loop {
                let seq = this.config.change_seq();
                let (host, has_rule) = this.current_host_and_rule();
                if host.is_empty() || !this.is_wanted(has_rule) {
                    if host.is_empty() {
                        let mut st = this.state.lock().unwrap_or_else(|e| e.into_inner());
                        if !st.host.is_empty() {
                            st.host.clear();
                            st.samples.clear();
                            st.snap = None;
                        }
                    }
                    let cfg_notified = cfg_wake.notified();
                    let dem_notified = this.demand_wake.notified();
                    tokio::pin!(cfg_notified);
                    tokio::pin!(dem_notified);
                    cfg_notified.as_mut().enable();
                    dem_notified.as_mut().enable();
                    if this.config.change_seq() == seq
                        && (host.is_empty() || !this.is_wanted(has_rule))
                    {
                        tokio::select! {
                            _ = cfg_notified => {}
                            _ = dem_notified => {}
                        }
                    }
                    continue;
                }
                {
                    let mut st = this.state.lock().unwrap_or_else(|e| e.into_inner());
                    if st.host != host {
                        st.host = host.clone();
                        st.samples.clear();
                        st.snap = None;
                    }
                }
                let ms = this.ping_once(&host).await;
                this.record_sample(&host, ms);
                let cfg_notified = cfg_wake.notified();
                tokio::pin!(cfg_notified);
                cfg_notified.as_mut().enable();
                if this.config.change_seq() == seq {
                    tokio::select! {
                        _ = cfg_notified => {}
                        _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                    }
                }
            }
        });
    }

    async fn ping_once(&self, host: &str) -> Option<f64> {
        if !is_safe_host(host) {
            return None;
        }
        if let Some(ipv4) = self.resolve_ipv4(host).await {
            match ping_native_icmp_v4(ipv4).await {
                NativeIcmp::Reply(ms) => return Some(ms),
                NativeIcmp::Timeout => return None,
                NativeIcmp::Unavailable => {}
            }
        }
        ping_once_macos_subprocess(host).await
    }

    pub fn record_sample(&self, host: &str, ms: Option<f64>) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.host != host {
            st.host = host.to_string();
            st.samples.clear();
        }
        st.samples.push_back(ms);
        while st.samples.len() > 60 {
            st.samples.pop_front();
        }
        let total = st.samples.len();
        let ok: Vec<f64> = st.samples.iter().copied().flatten().collect();
        let avg_ms = if ok.is_empty() {
            None
        } else {
            let avg = ok.iter().sum::<f64>() / ok.len() as f64;
            Some((avg * 10.0).round() / 10.0)
        };
        let loss_pct = if total == 0 {
            0.0
        } else {
            (((total - ok.len()) as f64 * 100.0 / total as f64) * 10.0).round() / 10.0
        };
        st.snap = Some(PingSnapshot {
            host: host.to_string(),
            ms,
            avg_ms,
            loss_pct,
        });
    }
}

/// Validates host string before passing to `/sbin/ping` (prevents option injection).
fn is_safe_host(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('-')
        && host.len() <= 253
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
}

enum NativeIcmp {
    Reply(f64),
    Timeout,
    Unavailable,
}

static ICMP_SEQ: AtomicU16 = AtomicU16::new(1);

pub fn icmp_checksum(data: &[u8]) -> u16 {
    let mut sum = 0u32;
    let (chunks, rem) = data.as_chunks::<2>();
    for &c in chunks {
        sum += u32::from(u16::from_be_bytes(c));
    }
    if let Some(&b) = rem.first() {
        sum += u32::from(b) << 8;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

pub fn build_icmp_echo_request(seq: u16) -> [u8; 16] {
    let mut pkt = [0u8; 16];
    pkt[0] = 8; // Echo Request
    pkt[1] = 0; // Code 0
    pkt[6..8].copy_from_slice(&seq.to_be_bytes());
    pkt[8..16].copy_from_slice(b"PhoneBox");
    let csum = icmp_checksum(&pkt);
    pkt[2..4].copy_from_slice(&csum.to_be_bytes());
    pkt
}

pub fn is_matching_icmp_echo_reply(buf: &[u8], expected_seq: u16) -> bool {
    // macOS SOCK_DGRAM IPPROTO_ICMP delivers IPv4 header + ICMP payload.
    let icmp = if buf.len() >= 28 && (buf[0] >> 4) == 4 {
        let ihl = ((buf[0] & 0x0F) as usize) * 4;
        if ihl < 20 || buf.len() < ihl + 8 {
            return false;
        }
        &buf[ihl..]
    } else if buf.len() >= 8 {
        buf
    } else {
        return false;
    };
    icmp[0] == 0 && icmp[1] == 0 && u16::from_be_bytes([icmp[6], icmp[7]]) == expected_seq
}

async fn ping_native_icmp_v4(dst: Ipv4Addr) -> NativeIcmp {
    tokio::task::spawn_blocking(move || ping_native_icmp_v4_blocking(dst))
        .await
        .unwrap_or(NativeIcmp::Unavailable)
}

fn ping_native_icmp_v4_blocking(dst: Ipv4Addr) -> NativeIcmp {
    // SAFETY: Creates an unprivileged macOS IPv4 ICMP datagram socket.
    let raw = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, libc::IPPROTO_ICMP) };
    if raw < 0 {
        return NativeIcmp::Unavailable;
    }
    // SAFETY: `raw >= 0` is a freshly opened socket descriptor.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    // SAFETY: Set non-blocking and close-on-exec on our owned socket descriptor.
    unsafe {
        let flags = libc::fcntl(fd.as_raw_fd(), libc::F_GETFL);
        if flags < 0 || libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return NativeIcmp::Unavailable;
        }
        libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
    }

    let seq = ICMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pkt = build_icmp_echo_request(seq);
    let octets = dst.octets();
    // SAFETY: Zero-initializing C `sockaddr_in` before filling its fields.
    let mut sin: libc::sockaddr_in = unsafe { std::mem::zeroed() };
    sin.sin_len = std::mem::size_of::<libc::sockaddr_in>() as u8;
    sin.sin_family = libc::AF_INET as libc::sa_family_t;
    sin.sin_port = 0;
    sin.sin_addr = libc::in_addr {
        s_addr: u32::from_ne_bytes(octets),
    };

    let started = Instant::now();
    // SAFETY: `pkt` and `sin` are valid initialized buffers for `sendto`.
    let sent = unsafe {
        libc::sendto(
            fd.as_raw_fd(),
            pkt.as_ptr().cast(),
            pkt.len(),
            0,
            (&sin as *const libc::sockaddr_in).cast(),
            std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
        )
    };
    if sent < 0 {
        return NativeIcmp::Unavailable;
    }

    let deadline = started + Duration::from_secs(2);
    let mut rx = [0u8; 256];
    loop {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return NativeIcmp::Timeout;
        }
        let timeout_ms = rem.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
        let mut pfd = libc::pollfd {
            fd: fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `pfd` points to a valid single-element `pollfd` struct.
        let ready = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        if ready < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return NativeIcmp::Timeout;
        }
        if ready == 0 {
            return NativeIcmp::Timeout;
        }
        // SAFETY: `rx` is a valid writable buffer for `recv`.
        let n = unsafe { libc::recv(fd.as_raw_fd(), rx.as_mut_ptr().cast(), rx.len(), 0) };
        if n > 0 {
            if is_matching_icmp_echo_reply(&rx[..n as usize], seq) {
                let ms = (started.elapsed().as_secs_f64() * 1000.0 * 10.0).round() / 10.0;
                return NativeIcmp::Reply(ms);
            }
            continue;
        }
        let err = std::io::Error::last_os_error();
        if matches!(
            err.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
        ) {
            continue;
        }
        return NativeIcmp::Timeout;
    }
}

async fn ping_once_macos_subprocess(host: &str) -> Option<f64> {
    if !is_safe_host(host) {
        return None;
    }
    let fut = Command::new("/sbin/ping")
        .args(["-c", "1", "-W", "2000", "--", host])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_millis(2500), fut)
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_ping_time_ms(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_ping_time_ms(stdout: &str) -> Option<f64> {
    let idx = stdout.find("time=")?;
    let rest = &stdout[idx + 5..];
    let num_str = rest.split_whitespace().next()?;
    let ms = num_str.parse::<f64>().ok()?;
    if ms.is_finite() && ms >= 0.0 {
        Some((ms * 10.0).round() / 10.0)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_macos_ping_output() {
        let sample = "PING 1.1.1.1 (1.1.1.1): 56 data bytes\n64 bytes from 1.1.1.1: icmp_seq=0 ttl=57 time=14.321 ms\n";
        assert_eq!(parse_ping_time_ms(sample), Some(14.3));
        assert!(is_safe_host("1.1.1.1"));
        assert!(!is_safe_host("-f 1.1.1.1"));
    }

    #[test]
    fn icmp_echo_packet_checksum_and_reply_match() {
        let pkt = build_icmp_echo_request(42);
        assert_eq!(pkt[0], 8);
        assert_eq!(icmp_checksum(&pkt), 0);

        // Simulated IPv4 header (20B, IHL=5) + ICMP Echo Reply (type=0, code=0, seq=42)
        let mut reply = [0u8; 36];
        reply[0] = 0x45;
        reply[20] = 0;
        reply[21] = 0;
        reply[26..28].copy_from_slice(&42u16.to_be_bytes());
        assert!(is_matching_icmp_echo_reply(&reply, 42));
        assert!(!is_matching_icmp_echo_reply(&reply, 43));
    }

    #[test]
    fn rolling_average_and_loss() {
        let tmp = std::env::temp_dir().join(format!("pb-ping-cfg-{}.json", std::process::id()));
        std::fs::write(&tmp, r#"{"ping":{"host":"1.1.1.1"}}"#).unwrap();
        let cfg = Arc::new(pb_config::ConfigStore::new(tmp.clone()));
        let mon = PingMonitor::new(cfg);
        mon.record_sample("1.1.1.1", Some(10.0));
        mon.record_sample("1.1.1.1", None);
        mon.record_sample("1.1.1.1", Some(20.0));
        let s = mon.snapshot().unwrap();
        assert_eq!(s.avg_ms, Some(15.0));
        assert_eq!(s.loss_pct, 33.3);
        let _ = std::fs::remove_file(tmp);
    }

    #[test]
    fn demand_gate_stays_idle_until_snapshot_or_rule() {
        let tmp = std::env::temp_dir().join(format!("pb-ping-dem-{}.json", std::process::id()));
        std::fs::write(&tmp, r#"{"ping":{"host":"1.1.1.1"}}"#).unwrap();
        let cfg = Arc::new(pb_config::ConfigStore::new(tmp.clone()));
        let mon = PingMonitor::new(cfg);
        assert!(!mon.is_wanted(false));
        assert!(mon.is_wanted(true));
        let _ = mon.snapshot();
        assert!(mon.is_wanted(false));
        let _ = std::fs::remove_file(tmp);
    }
}
