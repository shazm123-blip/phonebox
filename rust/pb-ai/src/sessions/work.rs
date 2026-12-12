//! Read only the opted-in local metadata. No transcript bodies, diffs or absolute
//! paths are part of the published work frame.
use super::{AgentSession, now_epoch_ms, pid_alive, system_time_to_epoch_ms};
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

#[derive(Default, Clone)]
pub(super) struct Extra {
    pub rows: Vec<AgentSession>,
    pub office: Value,
    pub usage: Value,
    pub progress: Map<String, Value>,
    pub changes: Map<String, Value>,
}

#[derive(Default)]
pub(super) struct Cache(Option<(Instant, Value, Extra)>);
impl Cache {
    pub fn get(&mut self, home: &Path, cfg: &Map<String, Value>) -> Extra {
        let wb = cfg.get("workBuddy").unwrap_or(&Value::Null);
        let h = cfg.get("hermes").unwrap_or(&Value::Null);
        if wb["sessions"] != true && h["office"] != true && h["sessions"] != true {
            self.0 = None;
            return Extra::default();
        }
        // A changed privacy switch invalidates the entire published view immediately.
        let key = json!([wb, h]);
        if let Some((at, k, extra)) = &self.0
            && *k == key
            && at.elapsed() < Duration::from_secs(2)
        {
            return extra.clone();
        }
        let mut extra = Extra::default();
        if wb["sessions"] == true {
            extra.workbuddy(&home.join(".workbuddy"), wb);
        }
        if h["office"] == true || h["sessions"] == true {
            super::hermes::read(&mut extra, home, h);
        }
        self.0 = Some((Instant::now(), key, extra.clone()));
        extra
    }
}

pub(super) fn entries(dir: &Path) -> Vec<PathBuf> {
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return vec![];
    }
    let mut paths: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.file_type().is_ok_and(|t| !t.is_symlink()))
        .map(|e| e.path())
        .collect();
    paths.sort();
    paths
}
pub(super) fn read(path: &Path, cap: u64) -> Option<Value> {
    if !path
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= cap)
    {
        return None;
    }
    let mut data = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(cap + 1)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() as u64 > cap {
        return None;
    }
    serde_json::from_slice(&data).ok()
}
fn usable(id: &str) -> bool {
    !id.trim().is_empty()
        && !matches!(id, "." | "..")
        && !id.contains(['/', '\\', '\0', ':'])
        && id.len() <= 250
}
fn leaf(name: &str) -> &str {
    name.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
}
fn count(v: &Value) -> i64 {
    v.as_i64().unwrap_or(0).max(0)
}
fn credit(v: &Value) -> f64 {
    v["credit"].as_f64().unwrap_or(0.).max(0.)
}
fn usage(data: &Value, day: &str) -> Option<Value> {
    let mut today = json!({"calls":0,"tokens":0,"credit":0});
    let (mut calls, mut tokens, mut cost) = (0i64, 0i64, 0.);
    let mut dated = false;
    for entry in data["byDay"].as_array()? {
        let Some(date) = entry["date"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        dated = true;
        if !date.starts_with(day.get(..7)?) {
            continue;
        }
        let c = count(&entry["calls"]);
        let t = count(&entry["total"]);
        if date == day {
            today = json!({"calls":c,"tokens":t,"credit":credit(entry)})
        }
        calls = calls.saturating_add(c);
        tokens = tokens.saturating_add(t);
        cost += credit(entry);
    }
    if !dated || !cost.is_finite() {
        return None;
    }
    let mut models:Vec<_>=data["byModel"].as_array().into_iter().flatten().filter_map(|e|{
        let name=e["model"].as_str().filter(|s|!s.is_empty())?;
        let safe=if name.starts_with(['~','/']) || name.contains(['\\',':']) || name.matches('/').count()>1 {
            name.rsplit(['/','\\',':']).next()?
        }else{name};
        Some(json!({"name":safe.chars().take(40).collect::<String>(),"calls":count(&e["calls"]),"tokens":count(&e["total"]),"credit":credit(e)}))
    }).collect();
    models.sort_by_key(|v| std::cmp::Reverse(count(&v["calls"])));
    models.truncate(3);
    Some(
        json!({"today":today,"month":{"calls":calls,"tokens":tokens,"credit":cost},"models":models}),
    )
}
fn changes(data: &Value, titles: bool) -> Option<Value> {
    let turn = data["changes"]
        .as_array()?
        .iter()
        .filter(|v| v.is_object())
        .max_by_key(|v| count(&v["createdAt"]))?;
    let mut names = Vec::new();
    let (mut files, mut add, mut del) = (0i64, 0i64, 0i64);
    for f in turn["files"].as_array().into_iter().flatten() {
        let Some(name) = f["filePath"].as_str().map(leaf).filter(|s| !s.is_empty()) else {
            continue;
        };
        let a = count(&f["additions"]);
        let d = count(&f["deletions"]);
        files += 1;
        add = add.saturating_add(a);
        del = del.saturating_add(d);
        if titles && names.len() < 50 {
            names.push(
                json!({"name":name,"action":f["action"].as_str(),"additions":a,"deletions":d}),
            );
        }
    }
    let n = count(&turn["fileCount"]);
    if n.max(files) == 0 {
        return None;
    }
    let total = |k: &str, fallback| {
        if n > 0 && count(&turn[k]) > 0 {
            count(&turn[k])
        } else {
            fallback
        }
    };
    Some(
        json!({"files":n.max(files),"additions":total("additions",add),"deletions":total("deletions",del),"at":count(&turn["createdAt"]),"names":names}),
    )
}
fn progress(root: &Path, id: &str, titles: bool, detail: bool) -> Option<Value> {
    let mut dir = root.join("tasks").join(id);
    if !dir.is_dir() {
        let team = entries(&root.join("teams"))
            .into_iter()
            .take(200)
            .find(|dir| {
                dir.is_dir()
                    && read(&dir.join("config.json"), 65536)
                        .is_some_and(|v| v["leadSessionId"] == id)
            })?;
        dir = root.join("tasks").join(team.file_name()?);
    }
    let mut paths = entries(&dir);
    paths.retain(|p| p.extension().is_some_and(|e| e == "json"));
    paths.sort_by_key(|p| {
        p.file_stem()
            .and_then(|s| s.to_str()?.parse::<u64>().ok())
            .unwrap_or(u64::MAX)
    });
    let (mut total, mut done, mut current, mut latest) = (0, 0, None, i64::MIN);
    let mut steps = vec![];
    for file in paths.iter().take(200) {
        let Some(v) = read(file, 256 * 1024) else {
            continue;
        };
        let Some(status) = v["status"].as_str() else {
            continue;
        };
        if !matches!(status, "pending" | "in_progress" | "completed") {
            continue;
        }
        total += 1;
        if status == "completed" {
            done += 1;
        }
        let subject = v["subject"]
            .as_str()
            .filter(|s| titles && !s.trim().is_empty())
            .map(|s| {
                let mut clipped = s.chars().take(40).collect::<String>();
                if clipped.len() < s.len() {
                    clipped.push('…');
                }
                clipped
            });
        if status == "in_progress" && subject.is_some() && count(&v["updatedAt"]) > latest {
            latest = count(&v["updatedAt"]);
            current = subject.clone();
        }
        if detail && steps.len() < 50 {
            steps.push(json!({"subject":subject,"status":status}));
        }
    }
    (total > 0).then(|| json!({"done":done,"total":total,"current":current,"steps":steps}))
}

#[derive(Clone)]
struct CachedTranscript {
    mtime_ms: i64,
    len: u64,
    titles: bool,
    found: bool,
    cwd: Option<String>,
    title: Option<String>,
    /// `(timestamp_ms, ok)` from the last terminal event (only applied when `now - written >= 90_000`).
    terminal: Option<(i64, bool)>,
    started_at: i64,
}

fn transcript_cache() -> &'static Mutex<HashMap<PathBuf, CachedTranscript>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedTranscript>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn transcript(path: &Path, now: i64, titles: bool) -> Option<AgentSession> {
    let id = path.file_stem()?.to_str()?;
    if !usable(id) || path.extension()? != "jsonl" {
        return None;
    }
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let written = system_time_to_epoch_ms(meta.modified().ok()?);
    if !(0..10_800_000).contains(&(now - written)) {
        return None;
    }
    let file_len = meta.len();

    let parsed = {
        let hit = transcript_cache()
            .lock()
            .ok()
            .and_then(|g| g.get(path).cloned())
            .filter(|c| c.mtime_ms == written && c.len == file_len && c.titles == titles);
        if let Some(c) = hit {
            c
        } else {
            let mut file = fs::File::open(path).ok()?;
            let offset = file_len.saturating_sub(512 * 1024);
            file.seek(SeekFrom::Start(offset)).ok()?;
            let mut data = Vec::new();
            file.take(512 * 1024).read_to_end(&mut data).ok()?;
            let mut cwd = None;
            let mut title = None;
            let mut terminal = None;
            let mut turn = false;
            let mut found = false;
            for line in data.rsplit(|&b| b == b'\n') {
                if offset > 0 && line.as_ptr() == data.as_ptr() {
                    break;
                }
                let Ok(v) = serde_json::from_slice::<Value>(line) else {
                    continue;
                };
                let Some(kind) = v["type"].as_str() else {
                    continue;
                };
                found = true;
                if cwd.is_none() {
                    cwd = v["cwd"]
                        .as_str()
                        .map(leaf)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned);
                }
                if titles && kind == "ai-title" && title.is_none() {
                    title = super::clean_title(v["aiTitle"].as_str());
                }
                if !turn
                    && matches!(
                        kind,
                        "acp-terminal-state" | "message" | "function_call" | "function_call_result"
                    )
                {
                    turn = true;
                    if let Some(at) = v["timestamp"].as_i64() {
                        let at = if (1..100_000_000_000).contains(&at) {
                            at * 1000
                        } else {
                            at
                        };
                        if kind == "acp-terminal-state" {
                            terminal = Some((at, v["stopReason"] != "error"))
                        } else if kind == "message"
                            && v["role"] == "assistant"
                            && v["status"] == "incomplete"
                        {
                            terminal = Some((at, false))
                        }
                    }
                }
            }
            let entry = CachedTranscript {
                mtime_ms: written,
                len: file_len,
                titles,
                found,
                cwd,
                title,
                terminal,
                started_at: meta
                    .created()
                    .map(system_time_to_epoch_ms)
                    .unwrap_or(written),
            };
            if let Ok(mut g) = transcript_cache().lock() {
                if g.len() >= 128 && !g.contains_key(path) {
                    g.clear();
                }
                g.insert(path.to_path_buf(), entry.clone());
            }
            entry
        }
    };

    if !parsed.found {
        return None;
    }
    let end = if now - written >= 90_000 {
        parsed.terminal
    } else {
        None
    };
    let project = parsed.title.or(parsed.cwd).unwrap_or_else(|| {
        path.parent()
            .and_then(Path::file_name)
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    });
    let status = end
        .map(|(_, ok)| if ok { "completed" } else { "failed" })
        .unwrap_or("busy");
    Some(AgentSession {
        id: format!("workbuddy:{id}"),
        tool: "workbuddy".into(),
        name: project.clone(),
        project,
        status: status.into(),
        started_at: parsed.started_at,
        since: end
            .map(|e| e.0)
            .filter(|t| *t <= written && *t > now - 10_800_000)
            .unwrap_or(written),
        recent: Some(now - written < 90_000),
        heartbeat: Some(written),
        outcome: end.map(|_| status.into()),
        ..Default::default()
    })
}
impl Extra {
    fn workbuddy(&mut self, root: &Path, cfg: &Value) {
        let now = now_epoch_ms();
        let mut seen = HashSet::new();
        let titles = cfg["shareSessionTitles"] == true;
        for path in entries(&root.join("sessions")) {
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let Some(v) = read(&path, 256 * 1024) else {
                continue;
            };
            let Some(pid) = v["pid"].as_i64().and_then(|p| i32::try_from(p).ok()) else {
                continue;
            };
            if v["kind"] == "prewarm" || !pid_alive(pid) {
                continue;
            }
            let pid_id = pid.to_string();
            let id = v["sessionId"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&pid_id);
            if !usable(id) || !seen.insert(id.to_string()) {
                continue;
            }
            let project = leaf(v["cwd"].as_str().unwrap_or("workbuddy")).to_owned();
            let started = count(&v["startedAt"]);
            let heartbeat = v["lastHeartbeat"]
                .as_i64()
                .or(v["updatedAt"].as_i64())
                .unwrap_or(started);
            let recent = heartbeat > 0 && heartbeat <= now && now - heartbeat < 90_000;
            let outcome = v["status"]
                .as_str()
                .or(v["outcome"].as_str())
                .filter(|s| matches!(*s, "completed" | "failed" | "stopped"));
            self.rows.push(AgentSession {
                id: format!("workbuddy:{id}"),
                tool: "workbuddy".into(),
                name: project.clone(),
                project,
                pid: Some(pid),
                model: v["model"].as_str().map(|n| leaf(n).to_owned()),
                status: outcome
                    .unwrap_or(if recent { "busy" } else { "unknown" })
                    .into(),
                outcome: outcome.map(str::to_owned),
                since: v["updatedAt"].as_i64().unwrap_or(heartbeat),
                started_at: started,
                heartbeat: Some(heartbeat),
                recent: Some(recent),
                ..Default::default()
            });
        }
        for dir in entries(&root.join("projects")) {
            for p in entries(&dir) {
                if let Some(row) = transcript(&p, now, titles)
                    && let Some(id) = row.id.strip_prefix("workbuddy:")
                    && seen.insert(id.to_owned())
                {
                    self.rows.push(row);
                }
            }
        }
        if self.rows.is_empty() {
            return;
        }
        if cfg["showUsage"] == true
            && let Some(data) = read(&root.join("model-usage-transcripts.json"), 4194304)
        {
            let day = time::OffsetDateTime::now_local()
                .unwrap_or_else(|_| time::OffsetDateTime::now_utc())
                .date()
                .to_string();
            self.usage = usage(&data, &day).unwrap_or_default();
        }
        if cfg["showProgress"] != true {
            return;
        }
        let detail = cfg["progressDetail"]
            .as_str()
            .is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "compact" | "full"));
        for row in &self.rows {
            let Some(id) = row.id.strip_prefix("workbuddy:") else {
                continue;
            };
            if let Some(p) = progress(root, id, titles, detail) {
                self.progress.insert(row.id.clone(), p);
            }
            if let Some(c) = read(
                &root.join("changes-index").join(format!("{id}.json")),
                4194304,
            )
            .and_then(|v| changes(&v, titles))
            {
                self.changes.insert(row.id.clone(), c);
            }
        }
    }
}
