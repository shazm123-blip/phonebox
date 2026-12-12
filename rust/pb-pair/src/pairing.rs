//! Exact port of `PairingCodes` (`agent/PhoneBox.Agent/Pairing.cs`).

use std::fmt::Write as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};

use base64::Engine;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use qrcode::{Color, EcLevel, QrCode};
use subtle::ConstantTimeEq;

pub const LIFETIME_MS: i64 = 5 * 60_000;
pub const MAX_FAILURES: u32 = 10;

/// RFC 3986 unreserved set (`-`, `_`, `.`, `~` stay unencoded; spaces become `%20`, never `+`).
const URI_DATA_ESCAPE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

struct Inner {
    code: Option<Vec<u8>>,
    expires_at: i64,
    failures: u32,
    attempt: i64,
}

pub struct PairingCodes {
    inner: Mutex<Inner>,
    claims: AtomicI64,
}

impl Default for PairingCodes {
    fn default() -> Self {
        Self::new()
    }
}

impl PairingCodes {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                code: None,
                expires_at: 0,
                failures: 0,
                attempt: 0,
            }),
            claims: AtomicI64::new(0),
        }
    }

    pub fn claims(&self) -> i64 {
        self.claims.load(Ordering::Relaxed)
    }

    /// Starts a new 5-minute single-use pairing code (`Pairing.cs:30-41`).
    pub fn start(&self, now_ms: i64) -> Result<(String, i64, i64), String> {
        let mut raw = [0u8; 16];
        getrandom::fill(&mut raw).map_err(|e| format!("random pairing code: {e}"))?;
        let code = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw);
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.code = Some(code.as_bytes().to_vec());
        guard.expires_at = now_ms + LIFETIME_MS;
        guard.failures = 0;
        guard.attempt += 1;
        Ok((code, guard.expires_at, guard.attempt))
    }

    /// Cancels only if `attempt` matches the active pairing dialog (`Pairing.cs:44`).
    pub fn cancel(&self, attempt: i64) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.attempt == attempt {
            guard.code = None;
        }
    }

    /// Claims the active code once in constant time (`Pairing.cs:47-62`).
    pub fn claim(&self, code: Option<&str>, now_ms: i64) -> bool {
        let Some(given) = code.filter(|s| !s.is_empty()) else {
            return false;
        };
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(expected) = guard.code.as_ref() else {
            return false;
        };
        if now_ms > guard.expires_at {
            guard.code = None;
            return false;
        }
        let eq = given.len() == expected.len() && bool::from(given.as_bytes().ct_eq(expected));
        if !eq {
            guard.failures += 1;
            if guard.failures >= MAX_FAILURES {
                guard.code = None;
            }
            return false;
        }
        guard.code = None;
        self.claims.fetch_add(1, Ordering::Relaxed);
        true
    }
}

/// Exact port of `PairingCodes.Link` (`Pairing.cs:83-89`): fragment `#v=1&...`, `%20` not `+`.
pub fn link(pc: &str, fingerprint: &str, port: u16, hosts: &[String], code: &str) -> String {
    let pc_enc = utf8_percent_encode(pc, URI_DATA_ESCAPE);
    let hosts_enc: Vec<String> = hosts
        .iter()
        .map(|h| utf8_percent_encode(h, URI_DATA_ESCAPE).to_string())
        .collect();
    format!(
        "https://ersinkoc.github.io/phonebox/pair/#v=1&pc={pc_enc}&fp={fingerprint}&port={port}&h={}&c={code}",
        hosts_enc.join(",")
    )
}

/// Exact port of `PairingCodes.Check` (`Pairing.cs:95-96`): `"AB12 CD34"`.
pub fn check_code(fingerprint: &str) -> String {
    if fingerprint.len() < 8 {
        fingerprint.to_ascii_uppercase()
    } else {
        format!(
            "{} {}",
            fingerprint[..4].to_ascii_uppercase(),
            fingerprint[4..8].to_ascii_uppercase()
        )
    }
}

/// Exact port of `PairingCodes.Svg` (`Pairing.cs:99-104`):
/// `EcLevel::M`, 8 px/module, 4-module quiet zone, mandatory `xmlns` + `viewBox`, no `<?xml` prolog.
pub fn qr_svg(text: &str) -> Result<String, String> {
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M)
        .map_err(|e| format!("qr encode: {e}"))?;
    let quiet = 4usize;
    let ppm = 8usize;
    let w = code.width();
    let total = (w + quiet * 2) * ppm;
    let mut svg = String::with_capacity(4096);
    let _ = write!(
        svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" version="1.1" baseProfile="full" shape-rendering="crispEdges" viewBox="0 0 {total} {total}" width="{total}" height="{total}"><rect width="{total}" height="{total}" fill="#ffffff"/><path fill="#000000" d=""##,
    );
    for y in 0..w {
        let mut x = 0;
        while x < w {
            if code[(x, y)] == Color::Dark {
                let start = x;
                while x < w && code[(x, y)] == Color::Dark {
                    x += 1;
                }
                let px = (start + quiet) * ppm;
                let py = (y + quiet) * ppm;
                let rw = (x - start) * ppm;
                let _ = write!(svg, "M{px} {py}h{rw}v{ppm}h-{rw}z");
            } else {
                x += 1;
            }
        }
    }
    svg.push_str(r##""/></svg>"##);
    Ok(svg)
}
