//! macOS-native Computer Time tracker (`agent/PhoneBox.Agent/ComputerTime.cs` contract +
//! zero-permission macOS frontmost-app & idle tracking via `lsappinfo` + `ioreg` + CoreGraphics).
//!
//! Strictly opt-in (`computerTime.enabled == true`): when disabled, performs zero polling,
//! zero subprocess calls, and zero disk writes.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use pb_ai::http_client::run_command_bounded;
use pb_config::ConfigStore;
use pb_config::widget_edits::find_panel_widget_options;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const STEP: Duration = Duration::from_secs(5);
const MAX_GAP_SECS: f64 = 15.0;
const SAVE_EVERY: Duration = Duration::from_secs(60);
const KEEP_DAYS: i64 = 30;
const MAX_IGNORE: usize = 100;
const MAX_NAME_LEN: usize = 100;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUsageRow {
    pub name: String,
    pub sec: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayUsageRow {
    pub date: String,
    pub sec: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PersistedFile {
    #[serde(default)]
    days: BTreeMap<String, BTreeMap<String, BTreeMap<String, f64>>>,
}

struct TrackerState {
    loaded: bool,
    dirty: bool,
    save_now: bool,
    last_saved: Instant,
    last_tick: Option<Instant>,
    /// `days[yyyy-MM-dd][proc_key][display_title] = seconds`
    days: BTreeMap<String, BTreeMap<String, BTreeMap<String, f64>>>,
}

pub struct ComputerTime {
    cfg: Arc<ConfigStore>,
    file_path: PathBuf,
    state: Arc<Mutex<TrackerState>>,
}

/// Validates `computerTime` settings on `PUT /api/settings` (`ComputerTimeConfig.Invalid`).
pub fn validate_computer_time_settings(
    cfg: &serde_json::Map<String, Value>,
) -> Option<&'static str> {
    let ignore = cfg.get("computerTime")?.get("ignore")?.as_array()?;
    if ignore.len() > MAX_IGNORE {
        return Some("Too many ignored apps in Computer time (max 100)");
    }
    for item in ignore {
        if let Some(s) = item.as_str()
            && s.trim().chars().count() > MAX_NAME_LEN
        {
            return Some("An ignored app name in Computer time is too long (max 100 characters)");
        }
    }
    None
}

impl ComputerTime {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        let file_path = cfg.config_dir().join("computer-time.json");
        Self {
            cfg,
            file_path,
            state: Arc::new(Mutex::new(TrackerState {
                loaded: false,
                dirty: false,
                save_now: false,
                last_saved: Instant::now(),
                last_tick: None,
                days: BTreeMap::new(),
            })),
        }
    }

    /// `GET /api/computer-time?widget=<pageId/widgetId>` (`Program.cs:1032`).
    pub fn widget_snapshot(
        &self,
        device_id: Option<&str>,
        widget: Option<&str>,
    ) -> Result<Value, (u16, &'static str)> {
        let (live, _) = self.cfg.get_cached();
        let Some(opts) = find_panel_widget_options(&live, device_id, widget, "computer-time")
        else {
            return Err((
                404,
                "this Computer time widget isn't on an enabled page of this phone",
            ));
        };
        let (enabled, _, ignore) = read_ct_config(&live);
        if !enabled {
            return Ok(json!({ "supported": true, "enabled": false }));
        }

        let count = opts
            .get("count")
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(5)
            .clamp(1, 12) as usize;
        let show_chart = opts.get("chart").and_then(Value::as_bool) != Some(false);

        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !g.loaded && !self.try_load_locked(&mut g) {
            return Err((503, "the recorded times can't be read yet"));
        }
        let today = today_local();
        let today_str = today.to_string();
        let (today_total, today_apps) =
            summarize_range(&g.days, std::slice::from_ref(&today_str), &ignore, count);

        let mut week_keys = Vec::with_capacity(7);
        let mut day_rows = Vec::with_capacity(7);
        for offset in (0..7).rev() {
            let d = today
                .checked_sub(jiff::Span::new().days(offset))
                .unwrap_or(today);
            let k = d.to_string();
            let day_sec = sum_day(&g.days, &k, &ignore);
            day_rows.push(DayUsageRow {
                date: k.clone(),
                sec: day_sec,
            });
            week_keys.push(k);
        }
        let (week_total, week_apps) = summarize_range(&g.days, &week_keys, &ignore, count);

        Ok(json!({
            "supported": true,
            "enabled": true,
            "today": { "sec": today_total, "apps": today_apps },
            "week": { "sec": week_total, "apps": week_apps },
            "days": if show_chart { serde_json::to_value(day_rows).unwrap_or(Value::Null) } else { Value::Null },
        }))
    }

    /// `GET /api/computer-time/apps` (local-only, `Program.cs:1037`).
    pub fn list_apps(&self) -> Result<Value, (u16, &'static str)> {
        let (live, _) = self.cfg.get_cached();
        let (enabled, _, ignore) = read_ct_config(&live);
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !g.loaded && !self.try_load_locked(&mut g) {
            if !enabled {
                return Ok(json!({ "apps": [] }));
            }
            return Err((503, "The recorded times can't be read yet"));
        }
        let all_keys: Vec<String> = g.days.keys().cloned().collect();
        let (_, apps) = summarize_range(&g.days, &all_keys, &ignore, 200);
        Ok(json!({ "apps": apps }))
    }

    /// `POST /api/computer-time/clear` (local-only, `Program.cs:1040`).
    pub fn clear(&self) -> Result<(), &'static str> {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.days.clear();
        g.loaded = true;
        g.dirty = true;
        g.save_now = true;
        if self.file_path.exists() && fs::remove_file(&self.file_path).is_err() {
            return Err(
                "The recorded times could not be deleted from the disk yet; it tries again",
            );
        }
        g.dirty = false;
        g.save_now = false;
        g.last_saved = Instant::now();
        Ok(())
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: tokio::sync::watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if *shutdown.borrow() {
                    me.flush_on_stop();
                    break;
                }
                let (live, _) = me.cfg.get_cached();
                let (enabled, idle_min, ignore) = read_ct_config(&live);
                if enabled {
                    let me_bg = Arc::clone(&me);
                    let _ = tokio::task::spawn_blocking(move || {
                        me_bg.tick_blocking(idle_min, &ignore);
                    })
                    .await;
                } else {
                    let mut g = me.state.lock().unwrap_or_else(|e| e.into_inner());
                    g.last_tick = None;
                }

                tokio::select! {
                    _ = shutdown.changed() => {
                        if *shutdown.borrow() {
                            me.flush_on_stop();
                            break;
                        }
                    }
                    _ = tokio::time::sleep(STEP) => {}
                }
            }
        });
    }

    fn flush_on_stop(&self) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if g.loaded && g.dirty {
            let _ = self.persist_locked(&mut g);
        }
    }

    fn tick_blocking(&self, idle_min: i64, ignore: &HashSet<String>) {
        let now_inst = Instant::now();
        let today = today_local();
        if today.year() < 2026 {
            return;
        }

        let idle_secs = macos_idle_seconds();
        let locked = macos_session_locked();
        let active = !locked && idle_secs.is_some_and(|s| s < (idle_min as f64) * 60.0);
        let front = if active { macos_front_app() } else { None };

        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !g.loaded && !self.try_load_locked(&mut g) {
            return;
        }
        let dt_secs = g
            .last_tick
            .map(|prev| now_inst.saturating_duration_since(prev).as_secs_f64())
            .unwrap_or(0.0);
        g.last_tick = Some(now_inst);

        // Tidy old days and ignored apps
        let removed_ignored = tidy_days(&mut g.days, today, ignore);
        if removed_ignored {
            g.dirty = true;
            g.save_now = true;
        }

        if dt_secs > 0.0
            && dt_secs <= MAX_GAP_SECS
            && let Some((proc_key, title)) = front
        {
            let norm_proc = normalize_app_name(&proc_key);
            let norm_title = normalize_app_name(&title);
            if !ignore.contains(&norm_proc) && !ignore.contains(&norm_title) {
                let day_map = g.days.entry(today.to_string()).or_default();
                let proc_map = day_map.entry(proc_key).or_default();
                *proc_map.entry(title).or_insert(0.0) += dt_secs;
                g.dirty = true;
            }
        }

        let should_save =
            g.dirty && (g.save_now || !active || g.last_saved.elapsed() >= SAVE_EVERY);
        if should_save {
            let _ = self.persist_locked(&mut g);
        }
    }

    fn try_load_locked(&self, g: &mut TrackerState) -> bool {
        if !self.file_path.exists() {
            g.days.clear();
            g.loaded = true;
            return true;
        }
        let Ok(raw) = fs::read_to_string(&self.file_path) else {
            return false;
        };
        if let Ok(parsed) = serde_json::from_str::<PersistedFile>(&raw) {
            let mut clean: BTreeMap<String, BTreeMap<String, BTreeMap<String, f64>>> =
                BTreeMap::new();
            for (day, procs) in parsed.days {
                if day.parse::<Date>().is_err() {
                    continue;
                }
                for (p, titles) in procs {
                    for (t, sec) in titles {
                        if sec.is_finite() && sec > 0.0 && sec <= (KEEP_DAYS as f64) * 86400.0 {
                            *clean
                                .entry(day.clone())
                                .or_default()
                                .entry(p.clone())
                                .or_default()
                                .entry(t)
                                .or_insert(0.0) += sec;
                        }
                    }
                }
            }
            g.days = clean;
        } else {
            // Corrupt JSON resets cleanly (matches ComputerTime.cs)
            g.days.clear();
            g.dirty = true;
            g.save_now = true;
        }
        g.loaded = true;
        true
    }

    fn persist_locked(&self, g: &mut TrackerState) -> bool {
        if g.days.is_empty() {
            if self.file_path.exists() && fs::remove_file(&self.file_path).is_err() {
                return false;
            }
            g.dirty = false;
            g.save_now = false;
            g.last_saved = Instant::now();
            return true;
        }
        let mut rounded: BTreeMap<String, BTreeMap<String, BTreeMap<String, f64>>> =
            BTreeMap::new();
        for (d, procs) in &g.days {
            for (p, titles) in procs {
                for (t, &sec) in titles {
                    let r = sec.round();
                    if r > 0.0 {
                        rounded
                            .entry(d.clone())
                            .or_default()
                            .entry(p.clone())
                            .or_default()
                            .insert(t.clone(), r);
                    }
                }
            }
        }
        let Ok(json) = serde_json::to_string_pretty(&PersistedFile { days: rounded }) else {
            return false;
        };
        let tmp = self.file_path.with_extension("json.tmp");
        if pb_config::paths::write_all_private(&tmp, json.as_bytes()).is_err() {
            return false;
        }
        if fs::rename(&tmp, &self.file_path).is_err() {
            let _ = fs::remove_file(&tmp);
            return false;
        }
        g.dirty = false;
        g.save_now = false;
        g.last_saved = Instant::now();
        true
    }
}

fn read_ct_config(cfg: &serde_json::Map<String, Value>) -> (bool, i64, HashSet<String>) {
    let Some(ct) = cfg.get("computerTime").and_then(Value::as_object) else {
        return (false, 5, HashSet::new());
    };
    let enabled = ct.get("enabled").and_then(Value::as_bool) == Some(true);
    let raw_idle = ct.get("idleMin").and_then(Value::as_i64).unwrap_or(5);
    let idle_min = if raw_idle < 1 {
        5
    } else {
        raw_idle.clamp(1, 60)
    };
    let mut ignore = HashSet::new();
    if let Some(arr) = ct.get("ignore").and_then(Value::as_array) {
        for item in arr.iter().take(MAX_IGNORE) {
            if let Some(s) = item.as_str() {
                let norm = normalize_app_name(s);
                if !norm.is_empty() && norm.chars().count() <= MAX_NAME_LEN {
                    ignore.insert(norm);
                }
            }
        }
    }
    (enabled, idle_min, ignore)
}

pub fn normalize_app_name(raw: &str) -> String {
    let mut s = raw
        .trim()
        .trim_matches('"')
        .trim_start_matches('\\')
        .to_ascii_lowercase();
    if let Some(stripped) = s.strip_suffix(".exe") {
        s = stripped.to_string();
    }
    s
}

fn today_local() -> Date {
    Timestamp::now().to_zoned(TimeZone::system()).date()
}

fn tidy_days(
    days: &mut BTreeMap<String, BTreeMap<String, BTreeMap<String, f64>>>,
    today: Date,
    ignore: &HashSet<String>,
) -> bool {
    let mut changed = false;
    let tomorrow = today.tomorrow().unwrap_or(today);
    let oldest = today
        .checked_sub(jiff::Span::new().days(KEEP_DAYS - 1))
        .unwrap_or(today);

    let before_len = days.len();
    days.retain(|k, _| {
        k.parse::<Date>()
            .map(|d| d >= oldest && d <= tomorrow)
            .unwrap_or(false)
    });
    if days.len() != before_len {
        changed = true;
    }

    if !ignore.is_empty() {
        for procs in days.values_mut() {
            let p_before = procs.len();
            procs.retain(|p, _| !ignore.contains(&normalize_app_name(p)));
            if procs.len() != p_before {
                changed = true;
            }
            for titles in procs.values_mut() {
                let t_before = titles.len();
                titles.retain(|t, _| !ignore.contains(&normalize_app_name(t)));
                if titles.len() != t_before {
                    changed = true;
                }
            }
            procs.retain(|_, titles| !titles.is_empty());
        }
        days.retain(|_, procs| !procs.is_empty());
    }
    changed
}

fn sum_day(
    days: &BTreeMap<String, BTreeMap<String, BTreeMap<String, f64>>>,
    key: &str,
    ignore: &HashSet<String>,
) -> i64 {
    let Some(procs) = days.get(key) else {
        return 0;
    };
    let mut total = 0.0;
    for (p, titles) in procs {
        if ignore.contains(&normalize_app_name(p)) {
            continue;
        }
        for (t, &sec) in titles {
            if !ignore.contains(&normalize_app_name(t)) {
                total += sec;
            }
        }
    }
    total as i64
}

fn summarize_range(
    days: &BTreeMap<String, BTreeMap<String, BTreeMap<String, f64>>>,
    keys: &[String],
    ignore: &HashSet<String>,
    top_n: usize,
) -> (i64, Vec<AppUsageRow>) {
    let mut total = 0.0;
    let mut by_title: HashMap<String, (String, f64)> = HashMap::new();
    for k in keys {
        let Some(procs) = days.get(k) else {
            continue;
        };
        for (p, titles) in procs {
            if ignore.contains(&normalize_app_name(p)) {
                continue;
            }
            for (t, &sec) in titles {
                if ignore.contains(&normalize_app_name(t)) {
                    continue;
                }
                total += sec;
                let lk = t.to_ascii_lowercase();
                by_title
                    .entry(lk)
                    .and_modify(|e| e.1 += sec)
                    .or_insert_with(|| (t.clone(), sec));
            }
        }
    }
    let mut rows: Vec<AppUsageRow> = by_title
        .into_values()
        .map(|(name, sec)| AppUsageRow {
            name,
            sec: sec as i64,
        })
        .filter(|r| r.sec > 0)
        .collect();
    rows.sort_by(|a, b| b.sec.cmp(&a.sec).then_with(|| a.name.cmp(&b.name)));
    rows.truncate(top_n);
    (total as i64, rows)
}

// ------------------------------------------------------------------ macOS probes

/// Queries macOS frontmost application via `/usr/bin/lsappinfo` (no Accessibility permission needed).
pub fn macos_front_app() -> Option<(String, String)> {
    let front = run_command_bounded(
        Path::new("/usr/bin/lsappinfo"),
        &["front"],
        Duration::from_secs(2),
        1024,
        1024,
    )
    .ok()?;
    if front.exit_code != 0 {
        return None;
    }
    let asn = front.stdout.trim();
    if asn.is_empty() {
        return None;
    }
    let info = run_command_bounded(
        Path::new("/usr/bin/lsappinfo"),
        &["info", "-only", "name", "-only", "bundleid", asn],
        Duration::from_secs(2),
        4096,
        1024,
    )
    .ok()?;
    if info.exit_code != 0 {
        return None;
    }
    parse_lsappinfo(&info.stdout)
}

pub fn parse_lsappinfo(out: &str) -> Option<(String, String)> {
    // Line 1 looks like: `"Google Chrome" ASN:0x0-0x10010: (in front)`
    let first = out.lines().next()?.trim();
    let name = {
        let rest = first.strip_prefix('"')?;
        rest.split('"').next()?.trim().to_string()
    };
    if name.is_empty() || name.eq_ignore_ascii_case("loginwindow") {
        return None;
    }
    let mut bundle = None;
    for line in out.lines().skip(1) {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("bundleID=\"")
            && let Some(val) = rest.strip_suffix('"')
            && !val.is_empty()
        {
            bundle = Some(val.to_string());
        }
    }
    let proc_key = bundle.unwrap_or_else(|| name.clone());
    Some((proc_key, name))
}

fn macos_idle_seconds() -> Option<f64> {
    let out = run_command_bounded(
        Path::new("/usr/sbin/ioreg"),
        &["-c", "IOHIDSystem", "-d", "4"],
        Duration::from_secs(2),
        128 * 1024,
        4096,
    )
    .ok()?;
    if out.exit_code != 0 {
        return None;
    }
    for line in out.stdout.lines() {
        if let Some(pos) = line.find("\"HIDIdleTime\"")
            && let Some(eq) = line[pos..].find('=')
        {
            let num: String = line[pos + eq + 1..]
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(ns) = num.parse::<u64>() {
                return Some(ns as f64 / 1_000_000_000.0);
            }
        }
    }
    None
}

fn macos_session_locked() -> bool {
    let Ok(out) = run_command_bounded(
        Path::new("/usr/bin/lsappinfo"),
        &["front"],
        Duration::from_secs(1),
        512,
        512,
    ) else {
        return false;
    };
    let asn = out.stdout.trim();
    if asn.is_empty() {
        return true;
    }
    run_command_bounded(
        Path::new("/usr/bin/lsappinfo"),
        &["info", "-only", "bundleid", asn],
        Duration::from_secs(1),
        1024,
        512,
    )
    .ok()
    .is_some_and(|o| o.stdout.contains("com.apple.loginwindow"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lsappinfo_and_summarizes_computer_time() {
        let sample =
            "\"Google Chrome\" ASN:0x0-0x10010: (in front)\n    bundleID=\"com.google.Chrome\"\n";
        assert_eq!(
            parse_lsappinfo(sample),
            Some(("com.google.Chrome".to_string(), "Google Chrome".to_string()))
        );
        assert_eq!(normalize_app_name("  \"Code.EXE\" "), "code");

        let dir = std::env::temp_dir().join(format!("pb-ct-{}", pb_config::new_token()));
        fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        fs::write(
            &cfg_path,
            json!({
                "computerTime": { "enabled": true, "idleMin": 5, "ignore": [] },
                "pages": [{
                    "id": "p1",
                    "enabled": true,
                    "widgets": [{ "id": "ct1", "type": "computer-time", "options": { "count": 5 } }]
                }]
            })
            .to_string(),
        )
        .unwrap();
        let store = Arc::new(ConfigStore::new(cfg_path));
        let ct = ComputerTime::new(store);
        assert!(ct.widget_snapshot(None, Some("p1/missing")).is_err());
        let snap = ct.widget_snapshot(None, Some("p1/ct1")).unwrap();
        assert_eq!(snap["supported"], true);
        assert_eq!(snap["enabled"], true);
        assert_eq!(snap["days"].as_array().unwrap().len(), 7);
        let _ = fs::remove_dir_all(&dir);
    }
}
