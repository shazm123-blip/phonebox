//! Zero-dependency RFC 3339 / ISO-8601 timestamp parser & epoch millisecond helpers.

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn system_time_to_epoch_ms(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Howard Hinnant's exact civil-date to days-since-1970-01-01 algorithm.
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let m = u64::from(m);
    let d = u64::from(d);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

/// Inverse of `days_from_civil`: days since 1970-01-01 -> `(year, month, day)`.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + i64::from(m <= 2), m as u32, d as u32)
}

/// Parses `"YYYY-MM-DD"` into days since 1970-01-01.
pub fn parse_ymd_days(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let y: i64 = s.get(0..4)?.parse().ok()?;
    let m: u32 = s.get(5..7)?.parse().ok()?;
    let d: u32 = s.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(days_from_civil(y, m, d))
}

/// Formats days since 1970-01-01 as `"YYYY-MM-DD"`.
pub fn format_ymd_days(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Converts UTC epoch ms into `(local_days_since_epoch, local_hour_0_23, tz_offset_sec)`.
pub fn local_day_and_hour(epoch_ms: i64) -> (i64, u8, i64) {
    let secs = epoch_ms.div_euclid(1000) as libc::time_t;
    let mut tm = std::mem::MaybeUninit::<libc::tm>::zeroed();
    // SAFETY: `localtime_r` writes into stack-owned `tm` and is thread-safe.
    let ptr = unsafe { libc::localtime_r(&secs, tm.as_mut_ptr()) };
    if ptr.is_null() {
        let day = epoch_ms.div_euclid(86_400_000);
        let hour = ((epoch_ms.rem_euclid(86_400_000)) / 3_600_000) as u8;
        return (day, hour, 0);
    }
    // SAFETY: `localtime_r` returned non-null, initializing `tm`.
    let tm = unsafe { tm.assume_init() };
    let y = i64::from(tm.tm_year) + 1900;
    let m = (tm.tm_mon + 1).clamp(1, 12) as u32;
    let d = tm.tm_mday.clamp(1, 31) as u32;
    let hour = tm.tm_hour.clamp(0, 23) as u8;
    let offset = tm.tm_gmtoff as i64;
    (days_from_civil(y, m, d), hour, offset)
}

/// Parses RFC 3339 / ISO-8601 timestamps (`2026-12-12T01:47:42.716Z`, `...+08:00`) to UTC epoch ms.
pub fn parse_iso_ms(s: &str) -> Option<i64> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() < 19
        || b[4] != b'-'
        || b[7] != b'-'
        || (b[10] != b'T' && b[10] != b't' && b[10] != b' ')
    {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(5..7)?.parse().ok()?;
    let day: u32 = s.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let hour: i64 = s.get(11..13)?.parse().ok()?;
    let min: i64 = s.get(14..16)?.parse().ok()?;
    let sec: i64 = s.get(17..19)?.parse().ok()?;
    if !(0..=23).contains(&hour) || !(0..=59).contains(&min) || !(0..=60).contains(&sec) {
        return None;
    }

    let mut pos = 19usize;
    let mut ms: i64 = 0;
    if pos < b.len() && b[pos] == b'.' {
        pos += 1;
        let frac_start = pos;
        while pos < b.len() && b[pos].is_ascii_digit() {
            pos += 1;
        }
        let frac = &s[frac_start..pos];
        if !frac.is_empty() {
            let mut val = 0i64;
            let mut digits = 0;
            for ch in frac.bytes().take(3) {
                val = val * 10 + i64::from(ch - b'0');
                digits += 1;
            }
            while digits < 3 {
                val *= 10;
                digits += 1;
            }
            ms = val;
        }
    }

    let mut tz_offset_sec: i64 = 0;
    if pos < b.len() {
        match b[pos] {
            b'Z' | b'z' => {}
            b'+' | b'-' => {
                let sign: i64 = if b[pos] == b'+' { 1 } else { -1 };
                let rest = &s[pos + 1..];
                let (th, tm) = if rest.len() >= 5 && rest.as_bytes()[2] == b':' {
                    (
                        rest[0..2].parse::<i64>().ok()?,
                        rest[3..5].parse::<i64>().ok()?,
                    )
                } else if rest.len() >= 4 {
                    (
                        rest[0..2].parse::<i64>().ok()?,
                        rest[2..4].parse::<i64>().ok()?,
                    )
                } else {
                    return None;
                };
                tz_offset_sec = sign * (th * 3600 + tm * 60);
            }
            _ => return None,
        }
    }

    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + hour * 3600 + min * 60 + sec - tz_offset_sec;
    Some(secs * 1000 + ms)
}
