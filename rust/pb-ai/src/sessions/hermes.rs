//! Read-only Hermes session stores and Office boards. Do not select title
//! columns unless the matching sharing switch is on.
use super::{
    AgentSession, clean_title, now_epoch_ms, pid_alive,
    work::{self, Extra},
};
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, SystemTime},
};

type DbStamp = (Option<SystemTime>, u64, Option<SystemTime>, u64);

fn file_stamp(p: &Path) -> (Option<SystemTime>, u64) {
    fs::symlink_metadata(p)
        .ok()
        .filter(|m| m.is_file())
        .map(|m| (m.modified().ok(), m.len()))
        .unwrap_or((None, 0))
}

/// Fingerprints a SQLite database together with its `-wal` sidecar (`mtime + len`).
fn sqlite_stamp(db: &Path) -> Option<DbStamp> {
    let meta = db.symlink_metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut wal_os = db.as_os_str().to_os_string();
    wal_os.push("-wal");
    let (wal_mt, wal_len) = file_stamp(Path::new(&wal_os));
    Some((meta.modified().ok(), meta.len(), wal_mt, wal_len))
}

#[derive(Clone)]
struct CachedBoard {
    stamp: DbStamp,
    meta_stamp: (Option<SystemTime>, u64),
    titles: bool,
    limit: i64,
    value: Option<Value>,
}

fn board_cache() -> &'static Mutex<HashMap<PathBuf, CachedBoard>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedBoard>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn open(path: &Path) -> Option<Connection> {
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return None;
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_PRIVATE_CACHE,
    )
    .ok()?;
    conn.busy_timeout(Duration::from_millis(100)).ok()?;
    conn.execute_batch("PRAGMA query_only=1; PRAGMA trusted_schema=OFF;")
        .ok()?;
    Some(conn)
}
fn sessions(
    conn: &Connection,
    now: i64,
    titles: bool,
    rows: &mut HashMap<String, AgentSession>,
) -> rusqlite::Result<()> {
    let title = if titles { "title" } else { "NULL" };
    let mut stmt=conn.prepare(&format!("SELECT id,model,cwd,started_at,coalesce(last_activity_at,started_at),{title},
        input_tokens,output_tokens,cache_read_tokens,reasoning_tokens,
        EXISTS(SELECT 1 FROM session_admissions a WHERE a.target_session_id=s.id AND a.status IN ('queued','started'))
        FROM sessions s WHERE hidden=0 AND archived=0 AND message_count>0 AND parent_session_id IS NULL
        AND source NOT IN ('cron','kanban','subagent','webhook','push','tool','one-shot','oneshot')
        AND coalesce(last_activity_at,started_at)>=?1 ORDER BY coalesce(last_activity_at,started_at) DESC LIMIT 50"))?;
    for row in stmt
        .query_map([(now - 86400000) as f64 / 1000.], |r| {
            let id: String = r.get(0)?;
            let project = r
                .get::<_, Option<String>>(2)?
                .as_deref()
                .and_then(|s| Path::new(s).file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("hermes")
                .to_owned();
            let started = (r.get::<_, f64>(3)? * 1000.).round() as i64;
            let since = (r.get::<_, f64>(4)? * 1000.).round() as i64;
            let input: Option<i64> = r.get(6)?;
            let output: Option<i64> = r.get(7)?;
            let suffix: String = id
                .chars()
                .skip(id.chars().count().saturating_sub(6))
                .collect();
            Ok(AgentSession {
                id: format!("hermes:{id}"),
                tool: "hermes".into(),
                name: format!("{}-{suffix}", project.to_lowercase()),
                project,
                status: if r.get::<_, bool>(10)? {
                    "busy".into()
                } else {
                    "idle".into()
                },
                since,
                started_at: started,
                model: r.get(1)?,
                title: clean_title(r.get::<_, Option<String>>(5)?.as_deref()),
                total_tokens: input.zip(output).map(|(a, b)| a.saturating_add(b)),
                input_tokens: input,
                output_tokens: output,
                cached_input_tokens: r.get(8)?,
                reasoning_tokens: r.get(9)?,
                heartbeat: Some(since),
                recent: Some(since > now - 180000),
                ..Default::default()
            })
        })?
        .flatten()
    {
        if rows.get(&row.id).is_none_or(|r| r.since < row.since) {
            rows.insert(row.id.clone(), row);
        }
    }
    Ok(())
}
fn agent(conn: &Connection, name: &str, profile: bool, online: bool, now: i64) -> Value {
    let filter = if profile { " AND profile_name=?1" } else { "" };
    let args = if profile { params![name] } else { params![] };
    let (n,tokens,cost,last):(i64,i64,f64,Option<f64>)=conn.query_row(&format!(
        "SELECT count(*),coalesce(sum(input_tokens),0)+coalesce(sum(output_tokens),0),
        coalesce(sum(coalesce(actual_cost_usd,estimated_cost_usd,0)),0),max(coalesce(last_activity_at,started_at,ended_at))
        FROM sessions WHERE hidden=0 AND archived=0{filter}"),args,|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap_or_default();
    let model:Option<String>=conn.query_row(&format!("SELECT model FROM sessions WHERE hidden=0 AND archived=0 AND model IS NOT NULL{filter} ORDER BY coalesce(last_activity_at,started_at) DESC LIMIT 1"),args,|r|r.get(0)).ok();
    let ms = last.filter(|t| *t > 0.).map(|t| (t * 1000.).round() as i64);
    let status = match ms.filter(|_| online) {
        Some(at) if at >= now - 90000 => "busy",
        Some(at) if at >= now - 86400000 => "idle",
        _ => "offline",
    };
    json!({"name":name,"status":status,"sessions":n,"tokens":tokens,"cost":(cost*10000.).round()/10000.,"lastActive":ms,"model":model})
}
fn board(dir: &Path, titles: bool, limit: i64) -> Option<Value> {
    let db_path = dir.join("kanban.db");
    let stamp = sqlite_stamp(&db_path)?;
    let meta_path = dir.join("board.json");
    let meta_stamp = file_stamp(&meta_path);
    if let Ok(g) = board_cache().lock()
        && let Some(c) = g.get(dir)
        && c.stamp == stamp
        && c.meta_stamp == meta_stamp
        && c.titles == titles
        && c.limit == limit
    {
        return c.value.clone();
    }
    let conn = open(&db_path)?;
    let slug = dir.file_name()?.to_str()?;
    let meta = work::read(&meta_path, 65536).unwrap_or_default();
    let counts: Map<String, Value> = conn
        .prepare("SELECT status,count(*) FROM tasks GROUP BY status")
        .ok()?
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, json!(r.get::<_, i64>(1)?)))
        })
        .ok()?
        .flatten()
        .collect();
    let title = if titles { "title" } else { "NULL" };
    let mut stmt=conn.prepare(&format!("SELECT id,status,{title},assignee,priority FROM tasks
        ORDER BY CASE status WHEN 'blocked' THEN 0 WHEN 'todo' THEN 1 WHEN 'ready' THEN 2
        WHEN 'doing' THEN 3 WHEN 'in_progress' THEN 3 WHEN 'running' THEN 3 WHEN 'review' THEN 4 ELSE 5 END,
        priority DESC,coalesce(completed_at,started_at,created_at) DESC LIMIT ?1")).ok()?;
    let tasks:Vec<_>=stmt.query_map([limit],|r|{
        let title=r.get::<_,Option<String>>(2)?.map(|s|s.replace(['\r','\n']," ").trim().chars().take(120).collect::<String>());
        Ok(json!({"id":r.get::<_,String>(0)?,"status":r.get::<_,Option<String>>(1)?.as_deref().unwrap_or("todo"),
            "title":title,"assignee":r.get::<_,Option<String>>(3)?,"priority":r.get::<_,Option<i64>>(4)?.unwrap_or(0)}))
    }).ok()?.flatten().collect();
    let val = Some(
        json!({"slug":slug,"name":meta["name"].as_str().unwrap_or(slug),"icon":meta["icon"].as_str(),"color":meta["color"].as_str(),"counts":counts,"tasks":tasks}),
    );
    if let Ok(mut g) = board_cache().lock() {
        if g.len() >= 32 && !g.contains_key(dir) {
            g.clear();
        }
        g.insert(
            dir.to_path_buf(),
            CachedBoard {
                stamp,
                meta_stamp,
                titles,
                limit,
                value: val.clone(),
            },
        );
    }
    val
}

pub(super) fn read(extra: &mut Extra, home: &Path, cfg: &Value) {
    let now = now_epoch_ms();
    let root = std::env::var("HERMES_HOME")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|s| PathBuf::from(s.trim()))
        .unwrap_or_else(|| home.join(".hermes"));
    let office = cfg["office"] == true;
    let online = office
        && work::read(&root.join("gateway_state.json"), 65536).is_some_and(|v| {
            v["gateway_state"] == "running"
                && v["pid"]
                    .as_i64()
                    .filter(|p| *p > 0)
                    .is_none_or(|p| i32::try_from(p).is_ok_and(pid_alive))
        });
    let mut agents = vec![];
    let mut rows = HashMap::new();
    for dir in work::entries(&root.join("profiles"))
        .iter()
        .chain(std::iter::once(&root))
    {
        let Some(conn) = open(&dir.join("state.db")) else {
            continue;
        };
        if cfg["sessions"] == true {
            // An incompatible store must not suppress the other profiles or office.
            let _ = sessions(&conn, now, cfg["shareSessionTitles"] == true, &mut rows);
        }
        if !office {
            continue;
        }
        if dir!=&root{
            if let Some(name)=dir.file_name().and_then(|n|n.to_str()){agents.push(agent(&conn,name,false,online,now));}
        }else if let Ok(mut stmt)=conn.prepare("SELECT DISTINCT profile_name FROM sessions WHERE profile_name IS NOT NULL AND profile_name<>''")
            && let Ok(names)=stmt.query_map([],|r|r.get::<_,String>(0)){
            for name in names.flatten(){
                if !agents.iter().any(|a|a["name"].as_str().is_some_and(|s|s.eq_ignore_ascii_case(&name))){
                    agents.push(agent(&conn,&name,true,online,now));
                }
            }
        }
    }
    let mut sessions: Vec<_> = rows.into_values().collect();
    sessions.sort_by(|a, b| b.since.cmp(&a.since).then_with(|| a.id.cmp(&b.id)));
    extra.rows.extend(sessions.into_iter().take(50));
    if office {
        agents.sort_by(|a, b| {
            a["status"]
                .as_str()
                .cmp(&b["status"].as_str())
                .then_with(|| b["lastActive"].as_i64().cmp(&a["lastActive"].as_i64()))
                .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
        });
        let titles = cfg["shareTaskTitles"] == true;
        let limit = cfg["taskLimit"]
            .as_i64()
            .filter(|n| *n > 0)
            .unwrap_or(24)
            .min(200);
        let boards: Vec<_> = work::entries(&root.join("kanban/boards"))
            .iter()
            .filter_map(|d| board(d, titles, limit))
            .collect();
        extra.office = json!({"online":online,"titles":titles,"agents":agents,"boards":boards});
    }
}
