//! Per-response metadata. Never persist per-request records, titles, SQL blobs or errors.
use super::*;
use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Default)]
pub(super) struct Detail {
    pub status: Option<&'static str>,
    pub duration: Option<i64>,
    pub first: Option<i64>,
    pub estimated: bool,
    pub turn_duration: Option<i64>,
    pub turn_first: Option<i64>,
    pub turn_status: Option<&'static str>,
    pub step: Option<i64>,
    timing_attempts: u8,
    next_timing_ms: i64,
    pub has_input: bool,
    pub has_output: bool,
    pub has_read: bool,
    pub has_write: bool,
}

impl Detail {
    pub fn tokens(v: &Value, keys: [&str; 4]) -> Self {
        let [has_input, has_output, has_read, has_write] =
            keys.map(|key| v[key].as_u64().is_some());
        Self {
            has_input,
            has_output,
            has_read,
            has_write,
            ..Self::default()
        }
    }
}

pub(super) fn request_rows(
    entries: Vec<(&RecentTurn, &str, &str, &str, bool)>,
    book: &price_book::PriceBook,
) -> Vec<Value> {
    let mut result = Vec::with_capacity(entries.len());
    let mut sessions = HashMap::new();
    let mut ordinals = HashMap::new();
    for (row, sid, origin, tool, subagent) in entries {
        let session = sessions
            .entry(sid)
            .or_insert_with(|| hex::encode(&Sha256::digest(sid.as_bytes())[..10]));
        let t = &row.totals;
        let d = &row.detail;
        let estimate = t.estimate(&row.model, book);
        let n = ordinals.entry((sid, row.ts_ms)).or_insert(0);
        *n += 1;
        let mut value = json!({
            "session": session, "ordinal": *n,"time":row.ts_ms, "origin":origin, "tool":tool, "model":row.model,
            "input":d.has_input.then_some(t.input), "output":d.has_output.then_some(t.output),
            "cacheRead":d.has_read.then_some(t.cache_read), "cacheWrite":d.has_write.then_some(t.cache_write),
            "durationMs":d.duration, "firstMs":d.first, "status":d.status,
            "estimated":d.estimated.then_some(true),
            "subagent":subagent.then_some(true),
            "estimateUsd":estimate.total(),
            "priceExcluded":(estimate.excluded_tokens > 0).then_some(true),
            "turnDurationMs":d.turn_duration, "turnFirstMs":d.turn_first, "turnStatus":d.turn_status,
        });
        value.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        result.push(value);
    }
    result.sort_by(|a, b| {
        b["time"]
            .as_i64()
            .cmp(&a["time"].as_i64())
            .then_with(|| a["session"].as_str().cmp(&b["session"].as_str()))
            .then_with(|| b["ordinal"].as_i64().cmp(&a["ordinal"].as_i64()))
    });
    result
}

fn read_only(path: &Path) -> Option<Connection> {
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    // Closed WAL-mode archives may not have shared-memory sidecars. In that
    // case open a short-lived read-only snapshot without creating sidecars.
    // Never use immutable mode when a writer has an outstanding journal.
    let db = if path.is_absolute()
        && ["db-wal", "db-journal"].iter().all(|ext| {
            match path.with_extension(ext).symlink_metadata() {
                Ok(m) => m.is_file() && m.len() == 0,
                Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            }
        }) {
        let name = path
            .to_str()?
            .replace('%', "%25")
            .replace('?', "%3F")
            .replace('#', "%23");
        Connection::open_with_flags(
            format!("file:{name}?mode=ro&immutable=1"),
            flags | OpenFlags::SQLITE_OPEN_URI,
        )
    } else {
        Connection::open_with_flags(path, flags)
    }
    .ok()?;
    db.busy_timeout(Duration::ZERO).ok()?;
    Some(db)
}

pub(super) fn claude_sessions(home: &Path) -> HashSet<String> {
    let mut ids = HashSet::new();
    for base in [
        "Library/Application Support/CindyGlobal",
        "Library/Application Support/Cindy",
    ] {
        let Some(root) = discovery::directory(home, base) else {
            continue;
        };
        for f in fs::read_dir(root).into_iter().flatten().flatten() {
            let name = f.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("cindy-") || !name.ends_with(".db") {
                continue;
            }
            let Some(db) = read_only(&f.path()) else {
                continue;
            };
            let Ok(mut stmt)=db.prepare("SELECT sdk_session_id FROM sessions WHERE agent_kind IN ('cc','claude-code') AND sdk_session_id IS NOT NULL") else {continue};
            if let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) {
                ids.extend(rows.flatten().map(|id| format!("claude:{id}")));
            }
        }
    }
    ids
}

// Only inspect length-delimited protobuf timestamps. An unfamiliar schema, mismatched
// start time or unfinished step leaves the fields absent, never a guessed duration.
fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let (&b, rest) = bytes.split_first()?;
        *bytes = rest;
        if shift == 63 && b > 1 {
            return None;
        }
        n |= u64::from(b & 127) << shift;
        if b < 128 {
            return Some(n);
        }
    }
    None
}
fn timing(mut bytes: &[u8], created: i64) -> Option<(i64, Option<i64>)> {
    let mut times = [None; 3];
    while !bytes.is_empty() {
        let tag = varint(&mut bytes)?;
        let size = match tag & 7 {
            0 => {
                varint(&mut bytes)?;
                continue;
            }
            1 => 8,
            2 => usize::try_from(varint(&mut bytes)?).ok()?,
            5 => 4,
            _ => return None,
        };
        let (mut field, rest) = bytes.split_at_checked(size)?;
        bytes = rest;
        let index = match tag {
            10 => 0,
            50 => 1,
            58 => 2,
            _ => continue,
        };
        if varint(&mut field)? != 8 {
            return None;
        }
        let seconds = varint(&mut field)?;
        let ns = if field.is_empty() {
            0
        } else if varint(&mut field)? == 16 {
            varint(&mut field)?
        } else {
            return None;
        };
        if ns >= 1_000_000_000 || !field.is_empty() {
            return None;
        }
        times[index] = Some(seconds.checked_mul(1_000_000_000)?.checked_add(ns)?);
    }
    let start = times[0]?;
    let end = times[2]?;
    if start / 1_000_000_000 != u64::try_from(created / 1000).ok()? || end < start {
        return None;
    }
    let elapsed = |t: u64| ((t - start) / 1_000_000) as i64;
    Some((
        elapsed(end),
        times[1].filter(|t| (start..=end).contains(t)).map(elapsed),
    ))
}

// A transcript append reparses the file. Keep timing results and retry
// budgets only for matching steps in the same conversation.
pub(super) fn reuse_timings(previous: &[RecentTurn], turns: &mut [RecentTurn]) {
    let old: HashMap<_, _> = previous
        .iter()
        .filter_map(|t| Some(((t.detail.step?, t.ts_ms), &t.detail)))
        .collect();
    for turn in turns {
        let detail = &mut turn.detail;
        if let Some(step) = detail.step
            && let Some(saved) = old.get(&(step, turn.ts_ms))
        {
            detail.duration = saved.duration;
            detail.first = saved.first;
            detail.timing_attempts = saved.timing_attempts;
            detail.next_timing_ms = saved.next_timing_ms;
        }
    }
}

pub(super) fn enrich_steps(path: &Path, turns: &mut [RecentTurn], now_ms: i64) {
    // Poll-driven only. Charge attempts before opening SQLite so a missing
    // database or a busy writer is subject to the same backoff as a missing row.
    const DELAYS_MS: [i64; 4] = [2_000, 5_000, 15_000, 60_000];
    const RETRY_AGE_MS: i64 = 10 * 60 * 1000;
    let mut due = Vec::new();
    for turn in turns {
        let detail = &mut turn.detail;
        let Some(step) = detail.step else { continue };
        if detail.duration.is_some()
            || now_ms < detail.next_timing_ms
            || (detail.timing_attempts > 0 && now_ms.saturating_sub(turn.ts_ms) > RETRY_AGE_MS)
            || detail.timing_attempts as usize > DELAYS_MS.len()
        {
            continue;
        }
        if let Some(delay) = DELAYS_MS.get(detail.timing_attempts as usize) {
            detail.next_timing_ms = now_ms.saturating_add(*delay);
        }
        detail.timing_attempts += 1;
        due.push((step, turn));
    }
    if due.is_empty() {
        return;
    }
    let Some(conv) = path.ancestors().nth(3) else {
        return;
    };
    let Some(root) = conv.ancestors().nth(2) else {
        return;
    };
    let Some(dir) = discovery::directory(root, "conversations") else {
        return;
    };
    let Some(id) = conv.file_name() else { return };
    let Some(db) = read_only(&dir.join(id).with_extension("db")) else {
        return;
    };
    let Ok(mut stmt) = db.prepare(
        "SELECT metadata FROM steps WHERE idx=? AND step_type=15 AND length(metadata)<=65536",
    ) else {
        return;
    };
    for (idx, turn) in due {
        let Ok(data) = stmt.query_row([idx], |row| row.get::<_, Vec<u8>>(0)) else {
            continue;
        };
        if let Some((duration, first)) = timing(&data, turn.ts_ms) {
            turn.detail.duration = Some(duration);
            turn.detail.first = first;
        }
    }
}

pub(super) fn pi_file(
    path: &Path,
    mtime_ms: i64,
    len: u64,
    now_ms: i64,
    cindy: bool,
    threshold: i64,
) -> CachedFileSummary {
    let mut daily = BTreeMap::<(i64, String), TokenTotals>::new();
    let mut turns = Vec::new();
    let mut ultra_days = BTreeMap::<i64, i64>::new();
    let mut id = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if let Ok(mut file) = File::open(path) {
        for_each_line(&mut file, MAX_LINE_BYTES, |line| {
            if !bytes_contains(line, b"\"assistant\"") && !bytes_contains(line, b"\"session\"") {
                return;
            }
            let Ok(v) = serde_json::from_slice::<Value>(line) else {
                return;
            };
            if v["type"] == "session"
                && let Some(s) = v["id"].as_str()
            {
                id = s.to_owned()
            }
            let msg = &v["message"];
            if v["type"] != "message" || msg["role"] != "assistant" {
                return;
            }
            let Some(ts_ms) = v["timestamp"]
                .as_str()
                .and_then(parse_iso_ms)
                .or_else(|| msg["timestamp"].as_i64())
            else {
                return;
            };
            let u = &msg["usage"];
            let mut detail = Detail::tokens(u, ["input", "output", "cacheRead", "cacheWrite"]);
            detail.duration = msg["durationMs"].as_i64().filter(|n| *n >= 0);
            detail.status = match msg["stopReason"].as_str() {
                Some("error") => Some("failed"),
                Some("aborted") => Some("cancelled"),
                Some("toolUse" | "stop" | "length") => Some("done"),
                _ => None,
            };
            let count = |k: &str| u[k].as_i64().unwrap_or(0).max(0);
            let totals = TokenTotals {
                input: count("input"),
                output: count("output"),
                cache_read: count("cacheRead"),
                cache_write: count("cacheWrite"),
                turns: 1,
                ..Default::default()
            }
            .mark_request(threshold);
            let (day, hour, _) = local_day_and_hour(ts_ms);
            let model = normalize_model_name(msg["model"].as_str().unwrap_or("unknown"));
            if totals.total() > 0 {
                if msg["provider"] == "google-ai-ultra" {
                    let n = ultra_days.entry(day).or_default();
                    *n = n.saturating_add(totals.total());
                }
                daily.entry((day, model.clone())).or_default().add(&totals);
            }
            if ts_ms < now_ms - LIVE_LOOKBACK_MS {
                return;
            }
            turns.push(RecentTurn {
                ts_ms,
                day,
                hour,
                model,
                totals,
                detail,
            });
        });
    }
    let sid = format!("pi:{id}");
    CachedFileSummary {
        mtime_ms,
        len,
        dedup_key: Some(sid.clone()),
        session_id: Some(sid),
        is_cindy_originator: cindy,
        codex_account: None,
        spawned_conv_ids: vec![],
        codex_subagent: false,
        day_buckets: daily
            .into_iter()
            .map(|((day, model), totals)| DayModelBucket { day, model, totals })
            .collect(),
        pi_ultra_days: Some(ultra_days),
        recent_turns: Some(turns),
    }
}
