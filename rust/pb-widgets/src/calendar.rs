//! ICS calendar feed monitor with RRULE recurrence & Windows/IANA TZID resolution
//! (`agent/PhoneBox.Agent/CalendarMonitor.cs` + `WindowsZones.cs`).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use jiff::civil::{Date, DateTime, Weekday};
use jiff::tz::{Disambiguation, TimeZone};
use pb_ai::time_util::now_epoch_ms;
use pb_config::ConfigStore;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::Notify;

use crate::net::{CurlOptions, curl_fetch};

const MAX_CALENDARS: usize = 20;
const DAYS_AHEAD: i64 = 14;
const REFRESH_INTERVAL: Duration = Duration::from_secs(10 * 60);
const POLL_STEP: Duration = Duration::from_secs(3);
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_ICS_BYTES: usize = 8 * 1024 * 1024;
const MAX_PERIODS: usize = 3_000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEvent {
    pub title: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub location: Option<String>,
    pub calendar: String,
    pub color: String,
    #[serde(skip)]
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarSnapshot {
    pub events: Vec<CalendarEvent>,
    pub updated: i64,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone)]
struct CalSource {
    name: String,
    url: String,
    color: String,
}

struct CalState {
    snapshot: CalendarSnapshot,
    last_good: HashMap<String, Vec<CalendarEvent>>,
    last_source_key: String,
    last_refresh: Option<Instant>,
}

pub struct CalendarMonitor {
    cfg: Arc<ConfigStore>,
    state: Arc<Mutex<CalState>>,
    wake: Arc<Notify>,
}

impl CalendarMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            state: Arc::new(Mutex::new(CalState {
                snapshot: CalendarSnapshot {
                    events: Vec::new(),
                    updated: 0,
                    errors: Vec::new(),
                },
                last_good: HashMap::new(),
                last_source_key: String::new(),
                last_refresh: None,
            })),
            wake: Arc::new(Notify::new()),
        }
    }

    pub fn wake_now(&self) {
        self.wake.notify_waiters();
    }

    pub fn snapshot(&self) -> CalendarSnapshot {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot
            .clone()
    }

    /// Non-all-day events active right now (`start <= now < end`), optionally filtered by calendar names.
    pub fn current(&self, names: Option<&[String]>) -> Vec<CalendarEvent> {
        let now = now_epoch_ms();
        self.snapshot()
            .events
            .into_iter()
            .filter(|e| !e.all_day && e.start <= now && now < e.end && matches_names(e, names))
            .collect()
    }

    /// Non-all-day events starting in `(now, now + minutes * 60_000]` sharing the earliest `start`.
    pub fn starting_soon(&self, names: Option<&[String]>, minutes: i64) -> Vec<CalendarEvent> {
        let now = now_epoch_ms();
        let limit = now + minutes.max(1) * 60_000;
        let matching: Vec<CalendarEvent> = self
            .snapshot()
            .events
            .into_iter()
            .filter(|e| !e.all_day && e.start > now && e.start <= limit && matches_names(e, names))
            .collect();
        let Some(first) = matching.iter().map(|e| e.start).min() else {
            return Vec::new();
        };
        matching.into_iter().filter(|e| e.start == first).collect()
    }

    /// Spawns background refresh loop (sleeps cleanly with 0 Hz wakeups when no calendars are configured).
    pub fn spawn(self: &Arc<Self>, mut shutdown: tokio::sync::watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let mut cfg_wake = crate::ConfigWake::new(Arc::clone(&me.cfg));
            let mut forced = true;
            loop {
                if *shutdown.borrow() {
                    break;
                }
                cfg_wake.mark();
                let sources = me.read_sources();
                let key = sources
                    .iter()
                    .map(|s| format!("{}\x1f{}\x1f{}", s.url, s.name, s.color))
                    .collect::<Vec<_>>()
                    .join("|");
                let due = {
                    let g = me.state.lock().unwrap_or_else(|e| e.into_inner());
                    forced
                        || key != g.last_source_key
                        || g.last_refresh
                            .is_none_or(|t| t.elapsed() >= REFRESH_INTERVAL)
                };
                forced = false;

                if due {
                    if sources.is_empty() {
                        let mut g = me.state.lock().unwrap_or_else(|e| e.into_inner());
                        g.last_source_key = key;
                        g.last_refresh = Some(Instant::now());
                        g.last_good.clear();
                        g.snapshot = CalendarSnapshot {
                            events: Vec::new(),
                            updated: now_epoch_ms(),
                            errors: Vec::new(),
                        };
                    } else {
                        let me_bg = Arc::clone(&me);
                        let srcs = sources.clone();
                        let k = key.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            me_bg.refresh_blocking(&srcs, k);
                        })
                        .await;
                    }
                }

                if sources.is_empty() {
                    let (cont, extra) = cfg_wake.wait_or_notify(&me.wake, &mut shutdown).await;
                    if !cont {
                        break;
                    }
                    if extra {
                        forced = true;
                    }
                } else {
                    let wait = {
                        let g = me.state.lock().unwrap_or_else(|e| e.into_inner());
                        g.last_refresh
                            .map(|t| REFRESH_INTERVAL.saturating_sub(t.elapsed()))
                            .unwrap_or(POLL_STEP)
                            .max(POLL_STEP)
                    };
                    let (cont, extra) = cfg_wake
                        .sleep_or_notify(wait, &me.wake, &mut shutdown)
                        .await;
                    if !cont {
                        break;
                    }
                    if extra {
                        forced = true;
                    }
                }
            }
        });
    }

    fn read_sources(&self) -> Vec<CalSource> {
        let (live, _) = self.cfg.get_cached();
        let Some(arr) = live.get("calendars").and_then(Value::as_array) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in arr {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let url = obj
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if url.is_empty() {
                continue;
            }
            let name = obj
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Calendar")
                .to_string();
            let color = obj
                .get("color")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("#60a5fa")
                .to_string();
            out.push(CalSource { name, url, color });
            if out.len() >= MAX_CALENDARS {
                break;
            }
        }
        out
    }

    fn refresh_blocking(&self, sources: &[CalSource], source_key: String) {
        let today_utc = Timestamp::now().to_zoned(TimeZone::UTC).date();
        let from_utc = today_utc
            .yesterday()
            .unwrap_or(today_utc)
            .at(0, 0, 0, 0)
            .to_zoned(TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_millisecond();
        let to_utc = from_utc + (DAYS_AHEAD + 1) * 86_400_000;

        let mut all_events = Vec::new();
        let mut errors = Vec::new();
        let mut fetched_good: HashMap<String, Vec<CalendarEvent>> = HashMap::new();
        let live_urls: HashSet<&str> = sources.iter().map(|s| s.url.as_str()).collect();

        type CalFetchOutcome = Result<Vec<CalendarEvent>, String>;
        const MAX_WORKERS: usize = 4;
        let workers = sources.len().min(MAX_WORKERS);
        let outcomes: Mutex<Vec<Option<CalFetchOutcome>>> = Mutex::new(vec![None; sources.len()]);
        let next_idx = AtomicUsize::new(0);
        let run_worker = || {
            loop {
                let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                let Some(src) = sources.get(idx) else {
                    break;
                };
                let fetch_url = rewrite_webcal(&src.url);
                let mut opts = CurlOptions::get(&fetch_url);
                opts.user_agent = "PhoneBox";
                opts.timeout = FETCH_TIMEOUT;
                opts.connect_timeout = Duration::from_secs(10);
                opts.max_body_bytes = MAX_ICS_BYTES;
                opts.allow_redirects = Some(5);

                let res = match curl_fetch(&opts) {
                    Ok(resp) if (200..300).contains(&resp.status) => {
                        let text = String::from_utf8_lossy(&resp.body);
                        let src_id =
                            hex::encode(Sha256::digest(src.url.as_bytes()))[..16].to_string();
                        Ok(parse_ics(
                            &text, &src.name, &src.color, &src_id, from_utc, to_utc,
                        ))
                    }
                    Ok(resp) => Err(format!("{}: HTTP {}", src.name, resp.status)),
                    Err(err) => Err(format!("{}: {err}", src.name)),
                };
                outcomes.lock().unwrap_or_else(|e| e.into_inner())[idx] = Some(res);
            }
        };
        if workers <= 1 {
            run_worker();
        } else {
            std::thread::scope(|s| {
                for _ in 1..workers {
                    s.spawn(run_worker);
                }
                run_worker();
            });
        }

        let ordered = outcomes.into_inner().unwrap_or_else(|e| e.into_inner());
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        for (src, outcome) in sources.iter().zip(ordered) {
            match outcome {
                Some(Ok(evs)) => {
                    all_events.extend(evs.clone());
                    fetched_good.insert(src.url.clone(), evs);
                }
                Some(Err(err_msg)) => {
                    errors.push(err_msg);
                    if let Some(prev) = g.last_good.get(&src.url) {
                        all_events.extend(prev.clone());
                    }
                }
                None => {}
            }
        }

        all_events.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.title.cmp(&b.title)));
        g.last_good.retain(|u, _| live_urls.contains(u.as_str()));
        for (u, evs) in fetched_good {
            g.last_good.insert(u, evs);
        }
        g.last_source_key = source_key;
        g.last_refresh = Some(Instant::now());
        g.snapshot = CalendarSnapshot {
            events: all_events,
            updated: now_epoch_ms(),
            errors,
        };
    }
}

fn matches_names(ev: &CalendarEvent, names: Option<&[String]>) -> bool {
    let Some(list) = names else { return true };
    if list.is_empty() {
        return true;
    }
    list.iter().any(|n| n.eq_ignore_ascii_case(&ev.calendar))
}

fn rewrite_webcal(url: &str) -> String {
    if url.len() >= 9 && url[..9].eq_ignore_ascii_case("webcal://") {
        format!("https://{}", &url[9..])
    } else {
        url.to_string()
    }
}

// ------------------------------------------------------------------ ICS parser

#[derive(Debug, Clone)]
struct RawEvent {
    uid: String,
    summary: String,
    location: Option<String>,
    cancelled: bool,
    dtstart_val: String,
    dtstart_params: HashMap<String, String>,
    dtend_val: Option<String>,
    dtend_params: HashMap<String, String>,
    duration: Option<String>,
    rrule: Option<String>,
    recurrence_id_val: Option<String>,
    recurrence_id_params: HashMap<String, String>,
    exdates: Vec<(String, HashMap<String, String>)>,
}

/// Exact port of `Ics.Parse` (`CalendarMonitor.cs`).
pub fn parse_ics(
    text: &str,
    calendar_name: &str,
    color: &str,
    source_id: &str,
    from_utc_ms: i64,
    to_utc_ms: i64,
) -> Vec<CalendarEvent> {
    let lines = unfold_ics(text);
    let mut raw_events = Vec::new();
    let mut in_vevent = false;
    let mut nested_depth: usize = 0;
    let mut cur: Option<RawEvent> = None;

    for line in lines {
        if line.eq_ignore_ascii_case("BEGIN:VEVENT") {
            in_vevent = true;
            nested_depth = 0;
            cur = Some(RawEvent {
                uid: String::new(),
                summary: String::new(),
                location: None,
                cancelled: false,
                dtstart_val: String::new(),
                dtstart_params: HashMap::new(),
                dtend_val: None,
                dtend_params: HashMap::new(),
                duration: None,
                rrule: None,
                recurrence_id_val: None,
                recurrence_id_params: HashMap::new(),
                exdates: Vec::new(),
            });
            continue;
        }
        if !in_vevent {
            continue;
        }
        if line.eq_ignore_ascii_case("END:VEVENT") && nested_depth == 0 {
            if let Some(ev) = cur.take() {
                raw_events.push(ev);
            }
            in_vevent = false;
            continue;
        }
        if line.len() > 6 && line[..6].eq_ignore_ascii_case("BEGIN:") {
            nested_depth += 1;
            continue;
        }
        if line.len() > 4 && line[..4].eq_ignore_ascii_case("END:") {
            nested_depth = nested_depth.saturating_sub(1);
            continue;
        }
        if nested_depth > 0 {
            continue;
        }
        let Some((name, params, val)) = parse_ics_line(&line) else {
            continue;
        };
        let Some(ref mut ev) = cur else {
            continue;
        };
        match name.as_str() {
            "UID" => ev.uid = val.trim().to_string(),
            "SUMMARY" => ev.summary = unescape_ics(&val),
            "LOCATION" => {
                let s = unescape_ics(&val);
                if !s.is_empty() {
                    ev.location = Some(s);
                }
            }
            "STATUS" => {
                if val.trim().eq_ignore_ascii_case("CANCELLED") {
                    ev.cancelled = true;
                }
            }
            "DTSTART" => {
                ev.dtstart_val = val.trim().to_string();
                ev.dtstart_params = params;
            }
            "DTEND" => {
                ev.dtend_val = Some(val.trim().to_string());
                ev.dtend_params = params;
            }
            "DURATION" => ev.duration = Some(val.trim().to_string()),
            "RRULE" => ev.rrule = Some(val.trim().to_string()),
            "RECURRENCE-ID" => {
                ev.recurrence_id_val = Some(val.trim().to_string());
                ev.recurrence_id_params = params;
            }
            "EXDATE" => ev.exdates.push((val.trim().to_string(), params)),
            _ => {}
        }
    }

    // Collect RECURRENCE-ID overrides (even cancelled ones suppress master occurrences)
    let mut overrides: HashSet<(String, i64)> = HashSet::new();
    for ev in &raw_events {
        if !ev.uid.is_empty()
            && let Some(ref rid_val) = ev.recurrence_id_val
            && let Some((start_ms, _, _, _)) = parse_ics_datetime(rid_val, &ev.recurrence_id_params)
        {
            overrides.insert((ev.uid.clone(), start_ms));
        }
    }

    let mut out = Vec::new();
    for ev in raw_events {
        if ev.cancelled || ev.dtstart_val.is_empty() {
            continue;
        }
        let Some((start_ms, all_day, local_dt, tz)) =
            parse_ics_datetime(&ev.dtstart_val, &ev.dtstart_params)
        else {
            continue;
        };
        let duration_ms = if let Some(ref end_val) = ev.dtend_val
            && let Some((end_ms, _, _, _)) = parse_ics_datetime(end_val, &ev.dtend_params)
        {
            (end_ms - start_ms).max(0)
        } else if let Some(ref dur) = ev.duration {
            parse_ics_duration_ms(dur).unwrap_or(if all_day { 86_400_000 } else { 0 })
        } else if all_day {
            86_400_000
        } else {
            0
        };

        let title = if ev.summary.is_empty() {
            "(no title)".to_string()
        } else {
            ev.summary.clone()
        };

        let mut ex_set: HashSet<i64> = HashSet::new();
        for (raw_ex, ex_params) in &ev.exdates {
            for part in raw_ex.split(',') {
                if let Some((ms, _, _, _)) = parse_ics_datetime(part.trim(), ex_params) {
                    ex_set.insert(ms);
                }
            }
        }

        let instances: Vec<i64> = if ev.recurrence_id_val.is_none()
            && let Some(ref rule_str) = ev.rrule
        {
            expand_rrule(
                rule_str,
                local_dt,
                all_day,
                &tz,
                start_ms,
                duration_ms,
                from_utc_ms,
                to_utc_ms,
            )
        } else {
            vec![start_ms]
        };

        for inst_start in instances {
            if ev.recurrence_id_val.is_none() {
                if ex_set.contains(&inst_start) {
                    continue;
                }
                if !ev.uid.is_empty() && overrides.contains(&(ev.uid.clone(), inst_start)) {
                    continue;
                }
            }
            let inst_end = inst_start + duration_ms;
            let in_window = (inst_end > from_utc_ms
                || (duration_ms == 0 && inst_start >= from_utc_ms))
                && inst_start < to_utc_ms;
            if in_window {
                out.push(CalendarEvent {
                    title: title.clone(),
                    start: inst_start,
                    end: inst_end,
                    all_day,
                    location: ev.location.clone(),
                    calendar: calendar_name.to_string(),
                    color: color.to_string(),
                    source: source_id.to_string(),
                });
            }
        }
    }
    out
}

fn unfold_ics(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(last) = out.last_mut() {
                last.push_str(rest);
            }
        } else if !line.is_empty() {
            out.push(line.to_string());
        }
    }
    out
}

fn parse_ics_line(line: &str) -> Option<(String, HashMap<String, String>, String)> {
    let mut in_quotes = false;
    let mut colon_pos = None;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ':' if !in_quotes => {
                colon_pos = Some(idx);
                break;
            }
            _ => {}
        }
    }
    let pos = colon_pos?;
    let head = &line[..pos];
    let val = line[pos + 1..].to_string();
    let mut parts = head.split(';');
    let name = parts.next()?.trim().to_ascii_uppercase();
    let mut params = HashMap::new();
    for p in parts {
        if let Some((k, v)) = p.split_once('=') {
            params.insert(
                k.trim().to_ascii_uppercase(),
                v.trim().trim_matches('"').to_string(),
            );
        }
    }
    Some((name, params, val))
}

fn unescape_ics(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push(' '),
                Some('\\') => out.push('\\'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

fn parse_ics_datetime(
    raw: &str,
    params: &HashMap<String, String>,
) -> Option<(i64, bool, DateTime, TimeZone)> {
    let s = raw.trim();
    let is_date = params
        .get("VALUE")
        .is_some_and(|v| v.eq_ignore_ascii_case("DATE"))
        || s.len() == 8;
    if is_date && s.len() >= 8 {
        let y: i16 = s[0..4].parse().ok()?;
        let m: i8 = s[4..6].parse().ok()?;
        let d: i8 = s[6..8].parse().ok()?;
        let date = Date::new(y, m, d).ok()?;
        let dt = date.at(0, 0, 0, 0);
        let ms = dt
            .to_zoned(TimeZone::UTC)
            .ok()?
            .timestamp()
            .as_millisecond();
        return Some((ms, true, dt, TimeZone::UTC));
    }
    if s.len() < 15 || s.as_bytes()[8] != b'T' {
        return None;
    }
    let y: i16 = s[0..4].parse().ok()?;
    let m: i8 = s[4..6].parse().ok()?;
    let d: i8 = s[6..8].parse().ok()?;
    let hh: i8 = s[9..11].parse().ok()?;
    let mm: i8 = s[11..13].parse().ok()?;
    let ss: i8 = s[13..15].parse().ok()?;
    let dt = DateTime::new(y, m, d, hh, mm, ss, 0).ok()?;
    let tz = if s.ends_with('Z') || s.ends_with('z') {
        TimeZone::UTC
    } else if let Some(tzid) = params.get("TZID") {
        resolve_timezone(tzid)
    } else {
        TimeZone::system()
    };
    let ms = safe_to_utc_ms(dt, &tz)?;
    Some((ms, false, dt, tz))
}

/// Safe DST local -> UTC conversion (`Ics.SafeToUtc`):
/// - ambiguous time: earlier UTC instant (`Disambiguation::Earlier`, max offset)
/// - gap (nonexistent spring-forward time): shifts forward by gap (`Disambiguation::Later` / +1h)
fn safe_to_utc_ms(dt: DateTime, tz: &TimeZone) -> Option<i64> {
    tz.to_ambiguous_zoned(dt)
        .disambiguate(Disambiguation::Compatible)
        .ok()
        .map(|z| z.timestamp().as_millisecond())
}

fn parse_ics_duration_ms(raw: &str) -> Option<i64> {
    let mut s = raw.trim();
    let sign = if let Some(rest) = s.strip_prefix('-') {
        s = rest;
        -1i64
    } else {
        if let Some(rest) = s.strip_prefix('+') {
            s = rest;
        }
        1i64
    };
    let rest = s.strip_prefix('P')?;
    let mut total_secs: i64 = 0;
    let mut num = String::new();
    let mut in_time = false;
    for ch in rest.chars() {
        if ch == 'T' {
            in_time = true;
            num.clear();
            continue;
        }
        if ch.is_ascii_digit() {
            num.push(ch);
            continue;
        }
        let n: i64 = num.parse().ok()?;
        num.clear();
        match (in_time, ch) {
            (false, 'W') => total_secs += n * 7 * 86400,
            (false, 'D') => total_secs += n * 86400,
            (true, 'H') => total_secs += n * 3600,
            (true, 'M') => total_secs += n * 60,
            (true, 'S') => total_secs += n,
            _ => return None,
        }
    }
    Some((sign * total_secs * 1000).max(0))
}

#[allow(clippy::too_many_arguments)]
fn expand_rrule(
    rule: &str,
    first_dt: DateTime,
    all_day: bool,
    tz: &TimeZone,
    first_utc_ms: i64,
    duration_ms: i64,
    from_utc_ms: i64,
    to_utc_ms: i64,
) -> Vec<i64> {
    let mut parts: HashMap<String, String> = HashMap::new();
    for seg in rule.split(';') {
        if seg.trim().is_empty() {
            continue;
        }
        let Some((k, v)) = seg.split_once('=') else {
            return vec![first_utc_ms];
        };
        let key = k.trim().to_ascii_uppercase();
        if parts.contains_key(&key) {
            // Duplicate rule part aborts expansion (matches CalendarMonitor.cs)
            return vec![first_utc_ms];
        }
        parts.insert(key, v.trim().to_string());
    }

    let Some(freq) = parts.get("FREQ").map(|s| s.to_ascii_uppercase()) else {
        return vec![first_utc_ms];
    };
    let interval: i32 = parts
        .get("INTERVAL")
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|&i| i >= 1)
        .unwrap_or(1);
    let count: Option<usize> = parts
        .get("COUNT")
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&c| c >= 1);
    let until_ms: Option<i64> = parts.get("UNTIL").and_then(|u| {
        let mut p = HashMap::new();
        if u.len() == 8 {
            p.insert("VALUE".into(), "DATE".into());
        }
        parse_ics_datetime(u, &p).map(|(ms, is_d, _, _)| if is_d { ms + 86_399_999 } else { ms })
    });
    let byday: Vec<(Option<i32>, Weekday)> = parts
        .get("BYDAY")
        .map(|s| parse_byday(s))
        .unwrap_or_default();
    let bymonthday: Vec<i32> = parts
        .get("BYMONTHDAY")
        .map(|s| {
            s.split(',')
                .filter_map(|x| x.trim().parse::<i32>().ok())
                .filter(|&d| d != 0 && (-31..=31).contains(&d))
                .collect()
        })
        .unwrap_or_default();
    let bymonth: Vec<i8> = parts
        .get("BYMONTH")
        .map(|s| {
            s.split(',')
                .filter_map(|x| x.trim().parse::<i8>().ok())
                .filter(|&m| (1..=12).contains(&m))
                .collect()
        })
        .unwrap_or_default();
    let bysetpos: Vec<i32> = parts
        .get("BYSETPOS")
        .map(|s| {
            s.split(',')
                .filter_map(|x| x.trim().parse::<i32>().ok())
                .filter(|&p| p != 0)
                .collect()
        })
        .unwrap_or_default();
    let wkst = parts
        .get("WKST")
        .and_then(|s| parse_weekday(s))
        .unwrap_or(Weekday::Monday);

    let effective_to = match until_ms {
        Some(u) => to_utc_ms.min(u + 1),
        None => to_utc_ms,
    };

    let mut out = Vec::new();
    let mut emitted_total = 0usize;
    let first_date = first_dt.date();
    let time = first_dt.time();

    // Fast-forward period index when no COUNT and window starts well after DTSTART
    let mut period: i64 = 0;
    if count.is_none() && from_utc_ms > first_utc_ms + duration_ms {
        let diff_days = ((from_utc_ms - first_utc_ms - duration_ms) / 86_400_000).max(0);
        let iv = interval as i64;
        period = match freq.as_str() {
            "DAILY" => (diff_days / iv).saturating_sub(2),
            "WEEKLY" => (diff_days / (7 * iv)).saturating_sub(2),
            "MONTHLY" => (diff_days / (31 * iv)).saturating_sub(2),
            "YEARLY" => (diff_days / (366 * iv)).saturating_sub(2),
            _ => 0,
        };
    }

    for _ in 0..MAX_PERIODS {
        let mut cand_dates: Vec<Date> = match freq.as_str() {
            "DAILY" => {
                let Some(d) = add_days(first_date, period * interval as i64) else {
                    break;
                };
                if (!bymonth.is_empty() && !bymonth.contains(&d.month()))
                    || (!bymonthday.is_empty() && !matches_monthday(d, &bymonthday))
                    || (!byday.is_empty() && !byday.iter().any(|(_, wd)| *wd == d.weekday()))
                {
                    Vec::new()
                } else {
                    vec![d]
                }
            }
            "WEEKLY" => {
                let week_start = start_of_week(first_date, wkst);
                let Some(ws) = add_days(week_start, period * 7 * interval as i64) else {
                    break;
                };
                let target_wds: Vec<Weekday> = if byday.is_empty() {
                    vec![first_date.weekday()]
                } else {
                    byday.iter().map(|(_, wd)| *wd).collect()
                };
                let mut list = Vec::new();
                for off in 0..7 {
                    if let Some(d) = add_days(ws, off)
                        && target_wds.contains(&d.weekday())
                        && (bymonth.is_empty() || bymonth.contains(&d.month()))
                        && (bymonthday.is_empty() || matches_monthday(d, &bymonthday))
                    {
                        list.push(d);
                    }
                }
                list
            }
            "MONTHLY" => {
                let total_m = (first_date.year() as i64) * 12
                    + (first_date.month() as i64 - 1)
                    + period * interval as i64;
                let y = total_m.div_euclid(12) as i16;
                let m = (total_m.rem_euclid(12) + 1) as i8;
                if !bymonth.is_empty() && !bymonth.contains(&m) {
                    Vec::new()
                } else {
                    dates_in_month(y, m, first_date.day(), &byday, &bymonthday)
                }
            }
            "YEARLY" => {
                let y = first_date.year() as i64 + period * interval as i64;
                if y > 9999 {
                    break;
                }
                let y = y as i16;
                let months: Vec<i8> = if bymonth.is_empty() {
                    vec![first_date.month()]
                } else {
                    bymonth.clone()
                };
                let mut list = Vec::new();
                for m in months {
                    list.extend(dates_in_month(y, m, first_date.day(), &byday, &bymonthday));
                }
                list
            }
            _ => break,
        };

        cand_dates.sort();
        cand_dates.dedup();
        if !bysetpos.is_empty() && !cand_dates.is_empty() {
            let n = cand_dates.len() as i32;
            let mut filtered = Vec::new();
            for &pos in &bysetpos {
                let idx = if pos > 0 { pos - 1 } else { n + pos };
                if idx >= 0 && (idx as usize) < cand_dates.len() {
                    filtered.push(cand_dates[idx as usize]);
                }
            }
            filtered.sort();
            filtered.dedup();
            cand_dates = filtered;
        }

        let mut past_end = false;
        for d in cand_dates {
            let dt = DateTime::new(
                d.year(),
                d.month(),
                d.day(),
                time.hour(),
                time.minute(),
                time.second(),
                0,
            );
            let Ok(dt) = dt else { continue };
            let Some(ms) = (if all_day {
                dt.to_zoned(TimeZone::UTC)
                    .ok()
                    .map(|z| z.timestamp().as_millisecond())
            } else {
                safe_to_utc_ms(dt, tz)
            }) else {
                continue;
            };
            if ms < first_utc_ms {
                continue;
            }
            if let Some(u) = until_ms
                && ms > u
            {
                past_end = true;
                break;
            }
            if ms >= effective_to {
                past_end = true;
                break;
            }
            emitted_total += 1;
            if ms + duration_ms >= from_utc_ms {
                out.push(ms);
            }
            if let Some(max_c) = count
                && emitted_total >= max_c
            {
                return out;
            }
        }
        if past_end {
            break;
        }
        period += 1;
    }
    out
}

fn add_days(date: Date, days: i64) -> Option<Date> {
    date.checked_add(jiff::Span::new().days(days)).ok()
}

fn start_of_week(date: Date, wkst: Weekday) -> Date {
    let diff =
        (date.weekday().to_monday_zero_offset() - wkst.to_monday_zero_offset()).rem_euclid(7);
    add_days(date, -(diff as i64)).unwrap_or(date)
}

fn days_in_month(y: i16, m: i8) -> i8 {
    Date::new(y, m, 1).map(|d| d.days_in_month()).unwrap_or(28)
}

fn matches_monthday(d: Date, days: &[i32]) -> bool {
    let dim = d.days_in_month() as i32;
    let cur = d.day() as i32;
    days.iter().any(|&md| {
        if md > 0 {
            md == cur
        } else {
            dim + 1 + md == cur
        }
    })
}

fn dates_in_month(
    y: i16,
    m: i8,
    default_day: i8,
    byday: &[(Option<i32>, Weekday)],
    bymonthday: &[i32],
) -> Vec<Date> {
    let dim = days_in_month(y, m);
    if byday.is_empty() && bymonthday.is_empty() {
        return Date::new(y, m, default_day).ok().into_iter().collect();
    }
    let mut out = Vec::new();
    if !byday.is_empty() {
        for &(ord, wd) in byday {
            let matching: Vec<Date> = (1..=dim)
                .filter_map(|day| Date::new(y, m, day).ok())
                .filter(|d| d.weekday() == wd)
                .collect();
            match ord {
                None => out.extend(matching),
                Some(n) if n > 0 => {
                    if let Some(&d) = matching.get((n - 1) as usize) {
                        out.push(d);
                    }
                }
                Some(n) if n < 0 => {
                    let idx = matching.len() as i32 + n;
                    if idx >= 0 && (idx as usize) < matching.len() {
                        out.push(matching[idx as usize]);
                    }
                }
                _ => {}
            }
        }
        if !bymonthday.is_empty() {
            out.retain(|d| matches_monthday(*d, bymonthday));
        }
    } else {
        for &md in bymonthday {
            let day = if md > 0 { md } else { dim as i32 + 1 + md };
            if (1..=dim as i32).contains(&day)
                && let Ok(d) = Date::new(y, m, day as i8)
            {
                out.push(d);
            }
        }
    }
    out
}

fn parse_weekday(s: &str) -> Option<Weekday> {
    match s.trim().to_ascii_uppercase().as_str() {
        "MO" => Some(Weekday::Monday),
        "TU" => Some(Weekday::Tuesday),
        "WE" => Some(Weekday::Wednesday),
        "TH" => Some(Weekday::Thursday),
        "FR" => Some(Weekday::Friday),
        "SA" => Some(Weekday::Saturday),
        "SU" => Some(Weekday::Sunday),
        _ => None,
    }
}

fn parse_byday(raw: &str) -> Vec<(Option<i32>, Weekday)> {
    let mut out = Vec::new();
    for item in raw.split(',') {
        let s = item.trim();
        if s.len() < 2 {
            continue;
        }
        let wd_str = &s[s.len() - 2..];
        let ord_str = &s[..s.len() - 2];
        let Some(wd) = parse_weekday(wd_str) else {
            continue;
        };
        let ord = if ord_str.is_empty() {
            None
        } else {
            match ord_str.parse::<i32>() {
                Ok(n) if n != 0 => Some(n),
                _ => continue,
            }
        };
        out.push((ord, wd));
    }
    out
}

/// Resolves IANA or Windows TZIDs (`WindowsZones.cs` + `/prefix/Area/City` stripping).
pub fn resolve_timezone(tzid: &str) -> TimeZone {
    let clean = tzid.trim().trim_matches('"');
    if let Ok(tz) = TimeZone::get(clean) {
        return tz;
    }
    if let Some(iana) = windows_to_iana(clean)
        && let Ok(tz) = TimeZone::get(iana)
    {
        return tz;
    }
    // Strip Mozilla/Apple prefixes like "/mozilla.org/20050126_1/Europe/Tallinn"
    let segs: Vec<&str> = clean.split('/').filter(|s| !s.is_empty()).collect();
    if segs.len() >= 2 {
        let tail2 = format!("{}/{}", segs[segs.len() - 2], segs[segs.len() - 1]);
        if let Ok(tz) = TimeZone::get(&tail2) {
            return tz;
        }
    }
    if segs.len() >= 3 {
        let tail3 = format!(
            "{}/{}/{}",
            segs[segs.len() - 3],
            segs[segs.len() - 2],
            segs[segs.len() - 1]
        );
        if let Ok(tz) = TimeZone::get(&tail3) {
            return tz;
        }
    }
    TimeZone::system()
}

fn windows_to_iana(win: &str) -> Option<&'static str> {
    const MAP: &[(&str, &str)] = &[
        ("UTC", "Etc/UTC"),
        ("GMT Standard Time", "Europe/London"),
        ("Greenwich Standard Time", "Atlantic/Reykjavik"),
        ("W. Europe Standard Time", "Europe/Berlin"),
        ("Central Europe Standard Time", "Europe/Budapest"),
        ("Romance Standard Time", "Europe/Paris"),
        ("Central European Standard Time", "Europe/Warsaw"),
        ("FLE Standard Time", "Europe/Kyiv"),
        ("GTB Standard Time", "Europe/Bucharest"),
        ("E. Europe Standard Time", "Europe/Chisinau"),
        ("Turkey Standard Time", "Europe/Istanbul"),
        ("Russian Standard Time", "Europe/Moscow"),
        ("Israel Standard Time", "Asia/Jerusalem"),
        ("Arabian Standard Time", "Asia/Dubai"),
        ("India Standard Time", "Asia/Kolkata"),
        ("SE Asia Standard Time", "Asia/Bangkok"),
        ("Singapore Standard Time", "Asia/Singapore"),
        ("China Standard Time", "Asia/Shanghai"),
        ("Taipei Standard Time", "Asia/Taipei"),
        ("Tokyo Standard Time", "Asia/Tokyo"),
        ("Korea Standard Time", "Asia/Seoul"),
        ("AUS Eastern Standard Time", "Australia/Sydney"),
        ("New Zealand Standard Time", "Pacific/Auckland"),
        ("Pacific Standard Time", "America/Los_Angeles"),
        ("Mountain Standard Time", "America/Denver"),
        ("US Mountain Standard Time", "America/Phoenix"),
        ("Central Standard Time", "America/Chicago"),
        ("Eastern Standard Time", "America/New_York"),
        ("Atlantic Standard Time", "America/Halifax"),
        ("Hawaiian Standard Time", "Pacific/Honolulu"),
        ("Alaskan Standard Time", "America/Anchorage"),
        ("E. South America Standard Time", "America/Sao_Paulo"),
        ("Argentina Standard Time", "America/Buenos_Aires"),
    ];
    MAP.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(win))
        .map(|(_, v)| *v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ics_all_day_windows_tz_rrule_exdate_and_override() {
        let ics = "\
BEGIN:VCALENDAR\r
VERSION:2.0\r
BEGIN:VEVENT\r
UID:ev1\r
SUMMARY:Daily Standup\r
LOCATION:Room\\, A\r
DTSTART;TZID=\"China Standard Time\":20261212T093000\r
DURATION:PT30M\r
RRULE:FREQ=DAILY;COUNT=4\r
EXDATE;TZID=Asia/Shanghai:20261213T093000\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:ev1\r
RECURRENCE-ID;TZID=Asia/Shanghai:20261214T093000\r
SUMMARY:Standup Moved\r
DTSTART;TZID=Asia/Shanghai:20261214T110000\r
DTEND;TZID=Asia/Shanghai:20261214T113000\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:ev2\r
SUMMARY:Holiday\r
DTSTART;VALUE=DATE:20261215\r
END:VEVENT\r
END:VCALENDAR\r
";
        let from = Date::new(2026, 12, 11)
            .unwrap()
            .at(0, 0, 0, 0)
            .to_zoned(TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_millisecond();
        let to = from + 10 * 86_400_000;
        let evs = parse_ics(ics, "Work", "#60a5fa", "abc", from, to);
        assert_eq!(evs.len(), 4); // Dec 12, Dec 14 override, Dec 15 standup, Dec 15 all-day
        assert!(
            evs.iter()
                .any(|e| e.title == "Daily Standup" && e.location.as_deref() == Some("Room, A"))
        );
        assert!(evs.iter().any(|e| e.title == "Standup Moved"));
        assert!(evs.iter().any(|e| e.title == "Holiday" && e.all_day));
    }
}
