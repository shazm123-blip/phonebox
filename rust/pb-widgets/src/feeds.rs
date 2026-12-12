//! RSS / Atom news feed monitor with SSRF-safe manual redirect handling & browser open
//! (`agent/PhoneBox.Agent/FeedMonitor.cs`).

use std::collections::{HashMap, HashSet};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use encoding_rs::Encoding;
use pb_ai::time_util::now_epoch_ms;
use pb_config::ConfigStore;
use quick_xml::Reader;
use quick_xml::events::Event;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use url::Url;

use crate::net::{
    CurlOptions, FetchError, PHONEBOX_UA, curl_fetch, is_feed_allowed_address, is_local_hostname,
    resolve_filtered,
};

const MAX_FEEDS: usize = 30;
const MAX_PER_FEED: usize = 50;
const MAX_ITEMS: usize = 200;
const MAX_URL_LEN: usize = 2048;
const MAX_LINK_LEN: usize = 4096;
const MAX_REDIRECTS: usize = 5;
const MAX_FEED_BYTES: usize = 4 * 1024 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const FEED_INTERVAL: Duration = Duration::from_secs(15 * 60);
const TICK_INTERVAL: Duration = Duration::from_secs(5);
const ACCEPT_HDR: &str =
    "application/rss+xml, application/atom+xml, application/xml;q=0.9, text/xml;q=0.8, */*;q=0.1";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedItem {
    pub id: String,
    pub title: String,
    pub source: String,
    pub published: i64,
    pub category: String,
    pub openable: bool,
    #[serde(skip)]
    pub link: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedSnapshot {
    pub items: Vec<FeedItem>,
    pub updated: i64,
    pub errors: Vec<String>,
    pub can_open: bool,
}

#[derive(Debug, Clone)]
struct FeedSource {
    name: String,
    url: String,
    category: String,
}

#[derive(Debug, Clone)]
struct FeedSlot {
    items: Vec<FeedItem>,
    etag: Option<String>,
    last_modified: Option<String>,
    error: Option<String>,
    next_at: Instant,
}

struct FeedState {
    slots: HashMap<String, FeedSlot>,
    items: Vec<FeedItem>,
    links: HashMap<String, Option<String>>,
    errors: Vec<String>,
    updated: i64,
}

pub struct FeedMonitor {
    cfg: Arc<ConfigStore>,
    state: Arc<Mutex<FeedState>>,
}

impl FeedMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            state: Arc::new(Mutex::new(FeedState {
                slots: HashMap::new(),
                items: Vec::new(),
                links: HashMap::new(),
                errors: Vec::new(),
                updated: 0,
            })),
        }
    }

    pub fn snapshot(&self) -> FeedSnapshot {
        let can_open = self.can_open();
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        FeedSnapshot {
            items: g.items.clone(),
            updated: g.updated,
            errors: g.errors.clone(),
            can_open,
        }
    }

    /// `POST /api/feeds/open?id=...` (`FeedMonitor.cs`).
    pub fn open_article(&self, id: Option<&str>) -> Result<(), &'static str> {
        if !self.can_open() {
            return Err(
                "Opening articles is off: turn on \"Open articles on the PC\" in the News feeds widget's settings",
            );
        }
        let id = id.unwrap_or("").trim();
        let link_opt = {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.links.get(id).cloned()
        };
        let Some(maybe_link) = link_opt else {
            return Err("That headline is no longer in the list");
        };
        let Some(link) = maybe_link.filter(|l| is_safe_link(l)) else {
            return Err("This headline has no link");
        };
        open_in_macos_browser(&link).map_err(|_| "Could not open it on the computer")
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: tokio::sync::watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let mut cfg_wake = crate::ConfigWake::new(Arc::clone(&me.cfg));
            loop {
                if *shutdown.borrow() {
                    break;
                }
                cfg_wake.mark();
                let (sources, shown) = me.read_sources_and_shown();
                if shown && !sources.is_empty() {
                    let me_bg = Arc::clone(&me);
                    let _ = tokio::task::spawn_blocking(move || {
                        me_bg.poll_due_blocking(&sources);
                    })
                    .await;
                    if !cfg_wake
                        .sleep_or_changed(TICK_INTERVAL, &mut shutdown)
                        .await
                    {
                        break;
                    }
                } else {
                    if sources.is_empty() {
                        let mut g = me.state.lock().unwrap_or_else(|e| e.into_inner());
                        if !g.slots.is_empty() || !g.items.is_empty() {
                            g.slots.clear();
                            g.items.clear();
                            g.links.clear();
                            g.errors.clear();
                        }
                    }
                    if !cfg_wake.wait(&mut shutdown).await {
                        break;
                    }
                }
            }
        });
    }

    fn can_open(&self) -> bool {
        let (live, _) = self.cfg.get_cached();
        pb_ai::http_client::enabled_widgets(&live)
            .into_iter()
            .any(|w| w.wtype == "feeds" && w.opt_bool("open") == Some(true))
    }

    fn read_sources_and_shown(&self) -> (Vec<FeedSource>, bool) {
        let (live, _) = self.cfg.get_cached();
        let shown = pb_ai::http_client::enabled_widgets(&live)
            .into_iter()
            .any(|w| w.wtype == "feeds");
        let Some(arr) = live.get("feeds").and_then(Value::as_array) else {
            return (Vec::new(), shown);
        };
        let mut seen = HashSet::new();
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
            if url.is_empty() || !seen.insert(url.clone()) {
                continue;
            }
            let name = truncate_chars(
                obj.get("name").and_then(Value::as_str).unwrap_or("").trim(),
                60,
            );
            let category = truncate_chars(
                obj.get("category")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim(),
                40,
            );
            out.push(FeedSource {
                name: if name.is_empty() { url.clone() } else { name },
                url,
                category,
            });
            if out.len() >= MAX_FEEDS {
                break;
            }
        }
        (out, shown)
    }

    fn poll_due_blocking(&self, sources: &[FeedSource]) {
        let now = Instant::now();
        let live_urls: HashSet<&str> = sources.iter().map(|s| s.url.as_str()).collect();
        let mut due_list: Vec<(FeedSource, Option<String>, Option<String>)> = Vec::new();

        {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.slots.retain(|k, _| live_urls.contains(k.as_str()));
            for src in sources {
                let slot = g.slots.entry(src.url.clone()).or_insert_with(|| FeedSlot {
                    items: Vec::new(),
                    etag: None,
                    last_modified: None,
                    error: None,
                    next_at: now - Duration::from_secs(1),
                });
                if now >= slot.next_at {
                    // Schedule next_at BEFORE fetching so failed feeds also wait 15 min
                    slot.next_at = now + FEED_INTERVAL;
                    due_list.push((src.clone(), slot.etag.clone(), slot.last_modified.clone()));
                }
            }
        }

        if due_list.is_empty() {
            return;
        }

        const MAX_WORKERS: usize = 4;
        let workers = due_list.len().min(MAX_WORKERS);
        let next_idx = AtomicUsize::new(0);
        let run_worker = || {
            loop {
                let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                let Some((src, etag, last_mod)) = due_list.get(idx) else {
                    break;
                };
                let outcome = fetch_and_parse_feed(src, etag.as_deref(), last_mod.as_deref());
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(slot) = g.slots.get_mut(&src.url) {
                    match outcome {
                        FeedFetchOutcome::NotModified => {
                            slot.error = None;
                        }
                        FeedFetchOutcome::Updated {
                            items,
                            etag,
                            last_modified,
                        } => {
                            slot.items = items;
                            if etag.is_some() {
                                slot.etag = etag;
                            }
                            if last_modified.is_some() {
                                slot.last_modified = last_modified;
                            }
                            slot.error = None;
                        }
                        FeedFetchOutcome::Error(msg) => {
                            slot.error = Some(msg);
                        }
                    }
                }
            }
        };
        if workers <= 1 {
            run_worker();
        } else {
            thread::scope(|s| {
                for _ in 1..workers {
                    s.spawn(run_worker);
                }
                run_worker();
            });
        }

        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut combined: Vec<(usize, usize, FeedItem)> = Vec::new();
        let mut errors = Vec::new();
        for (fi, src) in sources.iter().enumerate() {
            if let Some(slot) = g.slots.get(&src.url) {
                if let Some(ref err) = slot.error {
                    errors.push(format!("{}: {err}", src.name));
                }
                for (ii, it) in slot.items.iter().enumerate() {
                    combined.push((fi, ii, it.clone()));
                }
            }
        }
        // Sort by published desc (undated 0 at bottom), tie-broken by feed/item order
        combined.sort_by(|a, b| {
            let pa = a.2.published;
            let pb = b.2.published;
            match (pa > 0, pb > 0) {
                (true, false) => std::cmp::Ordering::Less,
                (false, true) => std::cmp::Ordering::Greater,
                (true, true) => pb
                    .cmp(&pa)
                    .then_with(|| a.0.cmp(&b.0))
                    .then_with(|| a.1.cmp(&b.1)),
                (false, false) => a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)),
            }
        });
        combined.truncate(MAX_ITEMS);
        let mut links = HashMap::with_capacity(combined.len());
        let items: Vec<FeedItem> = combined
            .into_iter()
            .map(|(_, _, it)| {
                links.insert(it.id.clone(), it.link.clone());
                it
            })
            .collect();
        g.items = items;
        g.links = links;
        g.errors = errors;
        g.updated = now_epoch_ms();
    }
}

enum FeedFetchOutcome {
    NotModified,
    Updated {
        items: Vec<FeedItem>,
        etag: Option<String>,
        last_modified: Option<String>,
    },
    Error(String),
}

pub fn parse_feed_target(raw: &str) -> Result<Url, String> {
    let s = raw.trim();
    if s.is_empty() || s.len() > MAX_URL_LEN {
        return Err("invalid feed URL".to_string());
    }
    let normalized = if s.len() >= 7 && s[..7].eq_ignore_ascii_case("feed://") {
        format!("https://{}", &s[7..])
    } else {
        s.to_string()
    };
    let parsed = Url::parse(&normalized).map_err(|_| "invalid feed URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("only http and https feeds are supported".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("feed URL must not include credentials".to_string());
    }
    if parsed.host_str().is_none() {
        return Err("invalid feed host".to_string());
    }
    Ok(parsed)
}

fn fetch_and_parse_feed(
    src: &FeedSource,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> FeedFetchOutcome {
    let first_url = match parse_feed_target(&src.url) {
        Ok(u) => u,
        Err(e) => return FeedFetchOutcome::Error(e),
    };
    let first_host = first_url.host_str().unwrap_or("").to_string();
    let first_is_local = is_local_hostname(&first_host);
    let deadline = Instant::now() + FETCH_TIMEOUT;
    let mut cur_url = first_url;

    for hop in 0..=MAX_REDIRECTS {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return FeedFetchOutcome::Error("no answer in 20 s".to_string());
        }
        let host = cur_url.host_str().unwrap_or("").to_string();
        let port = cur_url.port_or_known_default().unwrap_or(80);
        let allow_private = first_is_local && host.eq_ignore_ascii_case(&first_host);
        let ips =
            match resolve_filtered(&host, port, |ip| is_feed_allowed_address(ip, allow_private)) {
                Ok(v) => v,
                Err(FetchError::BlockedIp) => {
                    return FeedFetchOutcome::Error("blocked address".to_string());
                }
                Err(e) => return FeedFetchOutcome::Error(e.to_string()),
            };

        let mut hdrs: Vec<(&str, &str)> = vec![("Accept", ACCEPT_HDR)];
        if hop == 0 {
            if let Some(et) = etag {
                hdrs.push(("If-None-Match", et));
            }
            if let Some(lm) = last_modified {
                hdrs.push(("If-Modified-Since", lm));
            }
        }
        let url_s = cur_url.to_string();
        let mut resp_opt = None;
        let mut last_err = FetchError::Other("fetch failed".into());
        for ip in ips {
            let mut opts = CurlOptions::get(&url_s);
            opts.headers = &hdrs;
            opts.user_agent = PHONEBOX_UA;
            opts.timeout = rem.min(FETCH_TIMEOUT);
            opts.connect_timeout = rem.min(CONNECT_TIMEOUT);
            opts.max_body_bytes = MAX_FEED_BYTES;
            opts.allow_redirects = None;
            opts.no_proxy = true;
            opts.compressed = true;
            opts.resolve_ip = Some((host.clone(), port, ip));

            match curl_fetch(&opts) {
                Ok(r) => {
                    resp_opt = Some(r);
                    break;
                }
                Err(FetchError::Timeout) => {
                    return FeedFetchOutcome::Error("no answer in 20 s".to_string());
                }
                Err(e) => last_err = e,
            }
        }
        let Some(resp) = resp_opt else {
            return FeedFetchOutcome::Error(last_err.to_string());
        };

        if matches!(resp.status, 301 | 302 | 303 | 307 | 308) {
            if hop >= MAX_REDIRECTS {
                return FeedFetchOutcome::Error("too many redirects".to_string());
            }
            let Some(loc) = resp.header("location") else {
                return FeedFetchOutcome::Error("redirect without location".to_string());
            };
            let Ok(next) = cur_url.join(loc.trim()) else {
                return FeedFetchOutcome::Error("invalid redirect URL".to_string());
            };
            if !matches!(next.scheme(), "http" | "https")
                || !next.username().is_empty()
                || next.password().is_some()
            {
                return FeedFetchOutcome::Error("invalid redirect target".to_string());
            }
            cur_url = next;
            continue;
        }

        if resp.status == 304 {
            return FeedFetchOutcome::NotModified;
        }
        if !(200..300).contains(&resp.status) {
            return FeedFetchOutcome::Error(format!("HTTP {}", resp.status));
        }

        let new_etag = resp.header("etag").map(str::to_string);
        let new_lm = resp.header("last-modified").map(str::to_string);
        return match parse_feed_xml(&resp.body, &cur_url, &src.url, &src.name, &src.category) {
            Ok(items) => FeedFetchOutcome::Updated {
                items,
                etag: new_etag,
                last_modified: new_lm,
            },
            Err(msg) => FeedFetchOutcome::Error(msg),
        };
    }
    FeedFetchOutcome::Error("too many redirects".to_string())
}

// ------------------------------------------------------------------ XML parser

pub fn parse_feed_xml(
    bytes: &[u8],
    base_url: &Url,
    source_url: &str,
    source_name: &str,
    category: &str,
) -> Result<Vec<FeedItem>, String> {
    let text = decode_xml_bytes(bytes);
    let mut reader = Reader::from_str(&text);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = false;

    let mut root_kind: Option<&'static str> = None; // "rss" | "atom"
    let mut in_item = false;
    let mut item_depth: usize = 0;
    let mut cur_tag = String::new();
    let mut cur_title_is_html = false;
    let mut base_stack: Vec<Option<Url>> = vec![Some(base_url.clone())];

    let mut title = String::new();
    let mut link = String::new();
    let mut guid = String::new();
    let mut guid_permalink = true;
    let mut pub_date = String::new();
    let mut items = Vec::new();

    let flush_item = |items: &mut Vec<FeedItem>,
                      title: &mut String,
                      link: &mut String,
                      guid: &mut String,
                      guid_permalink: &mut bool,
                      pub_date: &mut String,
                      item_base: &Url,
                      is_atom: bool,
                      title_is_html: bool| {
        if items.len() >= MAX_PER_FEED {
            title.clear();
            link.clear();
            guid.clear();
            *guid_permalink = true;
            pub_date.clear();
            return;
        }
        let clean_t = sanitize_feed_title(title, !is_atom || title_is_html);
        if !clean_t.is_empty() {
            let candidate_link = if !link.trim().is_empty() {
                Some(link.trim())
            } else if !is_atom && *guid_permalink && !guid.trim().is_empty() {
                Some(guid.trim())
            } else {
                None
            };
            let resolved_link = candidate_link
                .and_then(|href| item_base.join(href).ok())
                .map(|u| u.to_string())
                .filter(|u| is_safe_link(u));
            let key_part = if !guid.trim().is_empty() {
                guid.trim()
            } else if let Some(ref l) = resolved_link {
                l.as_str()
            } else {
                clean_t.as_str()
            };
            let id = hex::encode(Sha256::digest(
                format!("{source_url}\n{key_part}").as_bytes(),
            ))[..16]
                .to_string();
            let published = parse_feed_date(pub_date.trim()).unwrap_or(0);
            items.push(FeedItem {
                id,
                title: clean_t,
                source: source_name.to_string(),
                published,
                category: category.to_string(),
                openable: resolved_link.is_some(),
                link: resolved_link,
            });
        }
        title.clear();
        link.clear();
        guid.clear();
        *guid_permalink = true;
        pub_date.clear();
    };

    let mut depth: usize = 0;
    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => {
                depth += 1;
                let local = local_name(e.name().as_ref());
                let cur_base = base_stack
                    .last()
                    .and_then(|b| b.as_ref())
                    .cloned()
                    .unwrap_or_else(|| base_url.clone());
                let next_base = attr_value(e, b"xml:base")
                    .and_then(|v| cur_base.join(&v).ok())
                    .unwrap_or(cur_base);
                base_stack.push(Some(next_base));

                if root_kind.is_none() {
                    if local.eq_ignore_ascii_case("rss") || local.eq_ignore_ascii_case("rdf") {
                        root_kind = Some("rss");
                    } else if local.eq_ignore_ascii_case("feed") {
                        root_kind = Some("atom");
                    } else {
                        return Err("not an RSS or Atom feed".to_string());
                    }
                    continue;
                }

                let is_atom = root_kind == Some("atom");
                if !in_item && ((is_atom && local == "entry") || (!is_atom && local == "item")) {
                    in_item = true;
                    item_depth = depth;
                    title.clear();
                    link.clear();
                    guid.clear();
                    guid_permalink = true;
                    pub_date.clear();
                    cur_tag.clear();
                    continue;
                }

                if in_item && depth == item_depth + 1 {
                    cur_tag = local.clone();
                    if is_atom && local == "title" {
                        let ty = attr_value(e, b"type").unwrap_or_default();
                        cur_title_is_html = ty.eq_ignore_ascii_case("html");
                    } else if !is_atom && local == "guid" {
                        if let Some(ip) = attr_value(e, b"isPermaLink")
                            && ip.eq_ignore_ascii_case("false")
                        {
                            guid_permalink = false;
                        }
                    } else if is_atom && local == "link" {
                        let rel = attr_value(e, b"rel").unwrap_or_else(|| "alternate".into());
                        if (rel.is_empty() || rel.eq_ignore_ascii_case("alternate"))
                            && link.is_empty()
                            && let Some(href) = attr_value(e, b"href")
                        {
                            link = href;
                        }
                    }
                }
            }
            Ok(Event::Empty(ref e)) => {
                let local = local_name(e.name().as_ref());
                if in_item && depth == item_depth && root_kind == Some("atom") && local == "link" {
                    let rel = attr_value(e, b"rel").unwrap_or_else(|| "alternate".into());
                    if (rel.is_empty() || rel.eq_ignore_ascii_case("alternate"))
                        && link.is_empty()
                        && let Some(href) = attr_value(e, b"href")
                    {
                        link = href;
                    }
                }
            }
            Ok(Event::Text(ref e)) => {
                if in_item && depth == item_depth + 1 {
                    let txt = e.decode().unwrap_or_default();
                    let decoded = decode_xml_entities(&txt);
                    append_field(
                        &cur_tag,
                        root_kind == Some("atom"),
                        &decoded,
                        &mut title,
                        &mut link,
                        &mut guid,
                        &mut pub_date,
                    );
                }
            }
            Ok(Event::GeneralRef(ref e)) => {
                if in_item && depth == item_depth + 1 {
                    let raw_ref = String::from_utf8_lossy(e.as_ref());
                    let resolved = decode_xml_entities(&format!("&{raw_ref};"));
                    append_field(
                        &cur_tag,
                        root_kind == Some("atom"),
                        &resolved,
                        &mut title,
                        &mut link,
                        &mut guid,
                        &mut pub_date,
                    );
                }
            }
            Ok(Event::CData(ref e)) => {
                if in_item && depth == item_depth + 1 {
                    let txt = String::from_utf8_lossy(e.as_ref());
                    append_field(
                        &cur_tag,
                        root_kind == Some("atom"),
                        &txt,
                        &mut title,
                        &mut link,
                        &mut guid,
                        &mut pub_date,
                    );
                }
            }
            Ok(Event::End(_)) => {
                let item_base = base_stack
                    .last()
                    .and_then(|b| b.as_ref())
                    .cloned()
                    .unwrap_or_else(|| base_url.clone());
                if in_item && depth == item_depth {
                    flush_item(
                        &mut items,
                        &mut title,
                        &mut link,
                        &mut guid,
                        &mut guid_permalink,
                        &mut pub_date,
                        &item_base,
                        root_kind == Some("atom"),
                        cur_title_is_html,
                    );
                    in_item = false;
                    cur_tag.clear();
                } else if in_item && depth == item_depth + 1 {
                    cur_tag.clear();
                }
                if base_stack.len() > 1 {
                    base_stack.pop();
                }
                depth = depth.saturating_sub(1);
            }
            Ok(Event::Eof) => break,
            Err(_) => {
                if root_kind.is_none() {
                    return Err("not an RSS or Atom feed".to_string());
                }
                break;
            }
            _ => {}
        }
    }

    if root_kind.is_none() {
        return Err("not an RSS or Atom feed".to_string());
    }
    Ok(items)
}

fn append_field(
    tag: &str,
    is_atom: bool,
    text: &str,
    title: &mut String,
    link: &mut String,
    guid: &mut String,
    pub_date: &mut String,
) {
    match (is_atom, tag) {
        (_, "title") if title.len() < 2400 => title.push_str(text),
        (false, "link") if link.is_empty() => link.push_str(text),
        (false, "guid") | (true, "id") => guid.push_str(text),
        (false, "pubdate" | "date") | (true, "published" | "updated") if pub_date.is_empty() => {
            pub_date.push_str(text)
        }
        _ => {}
    }
}

fn local_name(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    let tail = s.rsplit(':').next().unwrap_or(&s);
    tail.to_ascii_lowercase()
}

fn attr_value(e: &quick_xml::events::BytesStart<'_>, name: &[u8]) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref().eq_ignore_ascii_case(name) {
            return Some(decode_xml_entities(&String::from_utf8_lossy(&attr.value)));
        }
    }
    None
}

fn decode_xml_bytes(bytes: &[u8]) -> String {
    // Sniff XML declaration encoding if present in first 256 bytes.
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]);
    if let Some(pos) = head.to_ascii_lowercase().find("encoding=") {
        let rest = &head[pos + 9..];
        let q = rest.chars().next();
        if let Some(quote @ ('"' | '\'')) = q
            && let Some(end) = rest[1..].find(quote)
        {
            let label = &rest[1..1 + end];
            if let Some(enc) = Encoding::for_label(label.as_bytes()) {
                let (decoded, _, _) = enc.decode(bytes);
                return decoded.into_owned();
            }
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn decode_xml_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp + 1..];
        if let Some(semi) = rest.find(';').filter(|&i| i <= 12) {
            let ent = &rest[..semi];
            let decoded = match ent {
                "amp" => Some("&".to_string()),
                "lt" => Some("<".to_string()),
                "gt" => Some(">".to_string()),
                "quot" => Some("\"".to_string()),
                "apos" => Some("'".to_string()),
                "nbsp" => Some(" ".to_string()),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| c.to_string())
                }
                _ if ent.starts_with('#') => ent[1..]
                    .parse::<u32>()
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string()),
                _ => None,
            };
            if let Some(val) = decoded {
                out.push_str(&val);
                rest = &rest[semi + 1..];
            } else {
                out.push('&');
            }
        } else {
            out.push('&');
        }
    }
    out.push_str(rest);
    out
}

pub fn sanitize_feed_title(raw: &str, decode_html: bool) -> String {
    let capped: String = raw.chars().take(2400).collect();
    let mut stripped = String::with_capacity(capped.len());
    let mut in_tag = false;
    for ch in capped.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => stripped.push(ch),
            _ => {}
        }
    }
    let text = if decode_html {
        decode_xml_entities(&stripped)
    } else {
        stripped
    };
    let clean: String = text
        .chars()
        .filter(|&c| {
            !c.is_control()
                && !matches!(
                    c,
                    '\u{202A}'..='\u{202E}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{200E}'
                        | '\u{200F}'
                        | '\u{061C}'
                        | '\u{FEFF}'
                )
        })
        .collect();
    let collapsed = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > 300 {
        let mut s: String = collapsed.chars().take(300).collect();
        s.push('…');
        s
    } else {
        collapsed
    }
}

fn is_safe_link(s: &str) -> bool {
    if s.len() > MAX_LINK_LEN {
        return false;
    }
    Url::parse(s)
        .map(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        .unwrap_or(false)
}

fn parse_feed_date(s: &str) -> Option<i64> {
    if s.is_empty() {
        return None;
    }
    if let Ok(ts) = s.parse::<jiff::Timestamp>() {
        return Some(ts.as_millisecond());
    }
    if let Ok(z) = jiff::fmt::rfc2822::parse(s) {
        return Some(z.timestamp().as_millisecond());
    }
    // RFC 3339 with offset
    if let Ok(z) = jiff::Zoned::strptime("%Y-%m-%dT%H:%M:%S%:z", s) {
        return Some(z.timestamp().as_millisecond());
    }
    None
}

fn truncate_chars(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

fn open_in_macos_browser(url: &str) -> Result<(), ()> {
    let mut child = Command::new("/usr/bin/open")
        .arg(url)
        .spawn()
        .map_err(|_| ())?;
    thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => break,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rss_and_atom_with_sanitization_and_safe_links() {
        let rss = br#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel>
  <item>
    <title>Hello &lt;b&gt;Rust&lt;/b&gt; &amp; World</title>
    <link>/post/1</link>
    <guid isPermaLink="false">g-1</guid>
    <pubDate>Sat, 12 Dec 2026 10:00:00 GMT</pubDate>
  </item>
  <item>
    <title>Bad Scheme</title>
    <link>javascript:alert(1)</link>
  </item>
</channel></rss>"#;
        let base = Url::parse("https://example.com/feed.xml").unwrap();
        let items =
            parse_feed_xml(rss, &base, "https://example.com/feed.xml", "Ex", "Tech").unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "Hello Rust & World");
        assert_eq!(items[0].link.as_deref(), Some("https://example.com/post/1"));
        assert!(items[0].openable);
        assert!(items[0].published > 0);
        assert!(!items[1].openable);
        assert!(items[1].link.is_none());
    }
}
