//! Demand-gated internet latency monitor (`PingMonitor.cs`).
//!
//! Zero background wakeups when `ping.host` is empty (such as in the recorded fixture);
//! when configured with a target host, measures ICMP RTT every 5 s with 5-minute rolling average & packet loss.

use std::collections::VecDeque;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tokio::process::Command;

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

pub struct PingMonitor {
    config: Arc<pb_config::ConfigStore>,
    state: Mutex<PingState>,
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
        })
    }

    fn current_host(&self) -> String {
        let (cfg, _) = self.config.get_cached();
        cfg.get("ping")
            .and_then(Value::as_object)
            .and_then(|o| o.get("host"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    }

    pub fn snapshot(&self) -> Option<PingSnapshot> {
        let want = self.current_host();
        if want.is_empty() {
            return None;
        }
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.snap.clone().filter(|s| s.host == want)
    }

    /// Starts the ping background task ONLY when a ping host is actually configured.
    /// Re-checks config lazily; when host is empty sleeps longer so idle CPU/wakeups stay negligible.
    pub fn spawn(self: &Arc<Self>) {
        let this = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                let host = this.current_host();
                if host.is_empty() {
                    {
                        let mut st = this.state.lock().unwrap_or_else(|e| e.into_inner());
                        if !st.host.is_empty() {
                            st.host.clear();
                            st.samples.clear();
                            st.snap = None;
                        }
                    }
                    // No host configured: stay quiescent (only check every 60s if user edits config)
                    tokio::time::sleep(Duration::from_secs(60)).await;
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
                let ms = ping_once_macos(&host).await;
                this.record_sample(&host, ms);
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        });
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

async fn ping_once_macos(host: &str) -> Option<f64> {
    if !is_safe_host(host) {
        return None;
    }
    let fut = Command::new("/sbin/ping")
        .args(["-c", "1", "-W", "2000", "--", host])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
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
}
