//! Eastmoney Guba forum feed (`agent/PhoneBox.Agent/GubaFeed.cs`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pb_ai::time_util::now_epoch_ms;
use pb_config::ConfigStore;
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::net::{CurlOptions, curl_fetch};

const MAX_POSTS: usize = 15;
const MAX_CACHE: usize = 128;
const CACHE_MS: i64 = 600_000; // 10 min
const RETRY_MS: i64 = 300_000; // 5 min
const TIMEOUT: Duration = Duration::from_secs(3);
const MAX_BYTES: usize = 4 * 1024 * 1024;
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GubaPost {
    pub id: String,
    pub title: String,
    pub author: String,
    pub time: String,
    pub reads: i64,
    pub comments: i64,
}

#[derive(Debug, Clone)]
struct Entry {
    posts: Option<Vec<GubaPost>>,
    updated: i64,
    error: Option<String>,
}

enum Slot {
    InFlight(i64, broadcast::Sender<Entry>),
    Done(i64, Entry),
}

pub struct GubaFeed {
    cfg: Arc<ConfigStore>,
    cache: Mutex<HashMap<String, Slot>>,
}

impl GubaFeed {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// Exact port of `Program.cs:719-720` widget gate.
    pub fn widget_allows(&self, code: Option<&str>) -> bool {
        let Some(code) = code else {
            return false;
        };
        let (live, _) = self.cfg.get_cached();
        pb_ai::http_client::enabled_widgets(&live)
            .into_iter()
            .any(|w| {
                if w.wtype != "guba" {
                    return false;
                }
                let configured = w.opt_str("code").unwrap_or("002317").trim();
                configured == code
            })
    }

    pub async fn fetch(&self, raw_code: &str, count: usize) -> Result<Value, String> {
        let code = raw_code.trim().to_string();
        if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
            return Err("bad code".to_string());
        }
        let count = count.clamp(1, MAX_POSTS);

        let mut rx_opt = None;
        let mut prev_good: Option<Entry> = None;
        let tx_opt = {
            let mut g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let now = now_epoch_ms();
            match g.get(&code) {
                Some(Slot::Done(attempted, entry)) => {
                    let ttl = if entry.error.is_none() {
                        CACHE_MS
                    } else {
                        RETRY_MS
                    };
                    if now - *attempted < ttl {
                        return format_entry(entry, count);
                    }
                    if entry.posts.is_some() {
                        prev_good = Some(entry.clone());
                    }
                    let (tx, _) = broadcast::channel(1);
                    g.insert(code.clone(), Slot::InFlight(now, tx.clone()));
                    Some((now, tx))
                }
                Some(Slot::InFlight(_, tx)) => {
                    rx_opt = Some(tx.subscribe());
                    None
                }
                None => {
                    if g.len() >= MAX_CACHE
                        && let Some(oldest) = g
                            .iter()
                            .min_by_key(|(_, s)| match s {
                                Slot::InFlight(t, _) | Slot::Done(t, _) => *t,
                            })
                            .map(|(k, _)| k.clone())
                    {
                        g.remove(&oldest);
                    }
                    let (tx, _) = broadcast::channel(1);
                    g.insert(code.clone(), Slot::InFlight(now, tx.clone()));
                    Some((now, tx))
                }
            }
        };

        if let Some(mut rx) = rx_opt {
            return match rx.recv().await {
                Ok(entry) => format_entry(&entry, count),
                Err(_) => Err("fetch failed".to_string()),
            };
        }

        let (started, tx) = tx_opt.expect("in-flight tx");
        let code_c = code.clone();
        let posts_opt = tokio::task::spawn_blocking(move || fetch_guba_blocking(&code_c))
            .await
            .unwrap_or(None);

        let entry = match posts_opt {
            Some(posts) => Entry {
                posts: Some(posts),
                updated: now_epoch_ms(),
                error: None,
            },
            None => {
                if let Some(prev) = prev_good {
                    Entry {
                        posts: prev.posts,
                        updated: prev.updated,
                        error: Some("stale".to_string()),
                    }
                } else {
                    Entry {
                        posts: None,
                        updated: 0,
                        error: Some("fetch failed".to_string()),
                    }
                }
            }
        };

        {
            let mut g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            g.insert(code, Slot::Done(started, entry.clone()));
        }
        let _ = tx.send(entry.clone());
        format_entry(&entry, count)
    }
}

fn format_entry(entry: &Entry, count: usize) -> Result<Value, String> {
    let Some(ref posts) = entry.posts else {
        return Err(entry
            .error
            .clone()
            .unwrap_or_else(|| "no data".to_string()));
    };
    let slice: Vec<&GubaPost> = posts.iter().take(count).collect();
    Ok(json!({
        "posts": slice,
        "updated": entry.updated,
        "error": entry.error,
    }))
}

fn fetch_guba_blocking(code: &str) -> Option<Vec<GubaPost>> {
    // 1. Primary HTML page
    let html_url = format!("https://guba.eastmoney.com/list,{code},f.html");
    let mut opts = CurlOptions::get(&html_url);
    opts.user_agent = BROWSER_UA;
    opts.timeout = TIMEOUT;
    opts.connect_timeout = TIMEOUT;
    opts.max_body_bytes = MAX_BYTES;
    opts.allow_redirects = None;
    if let Ok(resp) = curl_fetch(&opts)
        && (200..300).contains(&resp.status)
    {
        let text = String::from_utf8_lossy(&resp.body);
        if let Some(posts) = parse_guba_html(&text) {
            return Some(posts);
        }
    }

    // 2. Backup JSON API
    let api_url = format!(
        "https://gbapi.eastmoney.com/webarticlelist/api/Article/Articlelist?code={code}&type=0&ps=15"
    );
    let mut opts2 = CurlOptions::get(&api_url);
    opts2.user_agent = BROWSER_UA;
    opts2.timeout = TIMEOUT;
    opts2.connect_timeout = TIMEOUT;
    opts2.max_body_bytes = MAX_BYTES;
    opts2.allow_redirects = None;
    if let Ok(resp) = curl_fetch(&opts2)
        && (200..300).contains(&resp.status)
        && let Ok(val) = serde_json::from_slice::<Value>(&resp.body)
    {
        return parse_guba_json(&val);
    }
    None
}

pub fn parse_guba_html(html: &str) -> Option<Vec<GubaPost>> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?s)var article_list\s*=\s*(\{.*?\});").expect("regex"));
    let json_str = re.captures(html)?.get(1)?.as_str();
    let val: Value = serde_json::from_str(json_str).ok()?;
    parse_guba_json(&val)
}

pub fn parse_guba_json(val: &Value) -> Option<Vec<GubaPost>> {
    let arr = val.as_object()?.get("re")?.as_array()?;
    let mut out = Vec::new();
    for item in arr.iter().take(MAX_POSTS) {
        let Some(obj) = item.as_object() else {
            continue;
        };
        if let Some(top) = obj.get("post_top_status").and_then(Value::as_i64)
            && top != 0
        {
            continue;
        }
        let id = match obj.get("post_id") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        };
        let str_f = |k: &str| {
            obj.get(k)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let num_f = |k: &str| obj.get(k).and_then(Value::as_i64).unwrap_or(0);
        out.push(GubaPost {
            id,
            title: str_f("post_title"),
            author: str_f("user_nickname"),
            time: str_f("post_publish_time"),
            reads: num_f("post_click_count"),
            comments: num_f("post_comment_count"),
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_guba_html_and_skips_pinned_posts() {
        let html = r#"<script>var article_list = {"re":[
            {"post_id":1,"post_title":"Pinned","post_top_status":1,"user_nickname":"mod","post_publish_time":"2026-12-12 09:00","post_click_count":99,"post_comment_count":2},
            {"post_id":"2","post_title":"Real post","post_top_status":0,"user_nickname":"alice","post_publish_time":"2026-12-12 10:00","post_click_count":42,"post_comment_count":5}
        ]};</script>"#;
        let posts = parse_guba_html(html).unwrap();
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].id, "2");
        assert_eq!(posts[0].title, "Real post");
        assert_eq!(posts[0].reads, 42);
    }
}
