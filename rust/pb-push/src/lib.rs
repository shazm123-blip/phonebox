//! Port of `PushStore`, `PanelEvent`, `Wake`, and `StateSignal`
//! (`agent/PhoneBox.Agent/PushStore.cs`, `StateSignal.cs`).

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::{Notify, broadcast};

pub const MAX_BYTES: usize = 64 * 1024;
pub const MAX_DEPTH: usize = 32;
const MAX_ITEMS: usize = 200;
const MAX_EVENTS: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushItem {
    pub data: Value,
    pub at: i64,
    pub expires_at: Option<i64>,
}

/// Event kinds: `notify | goto | back | refresh | reload | approval | approval-done | push`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelEvent {
    pub seq: i64,
    pub kind: String,
    pub data: Option<Value>,
    pub at: i64,
}

impl PanelEvent {
    /// Exact port of `PanelEvent.Reaches(string? device)` (`PushStore.cs:17-25`).
    pub fn reaches(&self, device: Option<&str>) -> bool {
        if self.kind != "goto" {
            return true;
        }
        let Some(Value::Object(map)) = &self.data else {
            return true;
        };
        let Some(Value::Array(ids)) = map.get("devices") else {
            return true;
        };
        let Some(dev) = device.filter(|s| !s.is_empty()) else {
            return false;
        };
        ids.iter().any(|v| v.as_str() == Some(dev))
    }

    /// Exact port of `PanelEvent.DeviceIds` (`PushStore.cs:29-34`).
    pub fn device_ids<'a>(values: impl IntoIterator<Item = &'a str>) -> Option<Vec<String>> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for v in values {
            if !v.is_empty()
                && v.len() <= 32
                && v.bytes().all(|b| b.is_ascii_alphanumeric())
                && seen.insert(v)
            {
                out.push(v.to_string());
                if out.len() >= 32 {
                    break;
                }
            }
        }
        if out.is_empty() { None } else { Some(out) }
    }
}

pub fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Exact port of `PushStore.ValidKey` (`^[A-Za-z0-9_.\-]{1,64}$`).
pub fn valid_key(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// Exact port of `PushStore.ScrubSource` (`PushStore.cs:56-74`).
pub fn scrub_source(val: Value) -> Value {
    match val {
        Value::Object(mut map) => {
            map.shift_remove("source");
            Value::Object(map)
        }
        other => other,
    }
}

/// Exact port of `PushStore.Depth` (`PushStore.cs:271-278`): scalar is 0.
pub fn json_depth(v: &Value) -> usize {
    match v {
        Value::Object(m) => m.values().map(json_depth).max().unwrap_or(0) + 1,
        Value::Array(a) => a.iter().map(json_depth).max().unwrap_or(0) + 1,
        _ => 0,
    }
}

/// Exact port of `PushStore.ParseValue` (`PushStore.cs:359-367`).
pub fn parse_value(text: &str) -> Value {
    if let Ok(d) = text.parse::<f64>()
        && d.is_finite()
    {
        if d.fract() == 0.0 && (-9_007_199_254_740_992.0..=9_007_199_254_740_992.0).contains(&d) {
            return Value::from(d as i64);
        }
        if let Some(n) = serde_json::Number::from_f64(d) {
            return Value::Number(n);
        }
    }
    match text {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => Value::String(text.to_string()),
    }
}

/// Parses a webhook body matching `PushStore.ReadBody` (`PushStore.cs:334-356`).
pub fn parse_webhook_body(
    query_value: Option<&str>,
    content_type: Option<&str>,
    raw_bytes: &[u8],
) -> Result<Value, String> {
    if let Some(qv) = query_value {
        return Ok(parse_value(qv));
    }
    if raw_bytes.len() > MAX_BYTES {
        return Err(format!("body too large (max {} KB)", MAX_BYTES / 1024));
    }
    let text = String::from_utf8_lossy(raw_bytes);
    let trimmed = text.trim();
    let is_json = content_type
        .map(|ct| ct.to_ascii_lowercase().contains("json"))
        .unwrap_or(false);
    if is_json {
        let src = if trimmed.is_empty() { "null" } else { trimmed };
        serde_json::from_str::<Value>(src).map_err(|e| format!("invalid JSON: {e}"))
    } else {
        Ok(parse_value(trimmed))
    }
}

/// Serializes any `serde::Serialize` value directly to `.NET`-compatible JSON in a single pass
/// (zero intermediate `serde_json::Value` DOM allocation, matching `to_dotnet_json(val, false, true)` byte-for-byte).
pub fn to_api_json<T: Serialize>(value: &T) -> String {
    let mut buf = Vec::with_capacity(512);
    let mut ser =
        serde_json::Serializer::with_formatter(&mut buf, pb_config::jsonc::DotnetCompactFormatter);
    if value.serialize(&mut ser).is_ok() {
        String::from_utf8(buf).unwrap_or_else(|_| "null".to_string())
    } else {
        "null".to_string()
    }
}

/// Shared by live subscribers only. History retains no encoded copies.
pub struct LiveEvent {
    pub event: Arc<PanelEvent>,
    json: OnceLock<Arc<String>>,
}

impl LiveEvent {
    /// Call only after checking the destination, outside the store lock.
    pub fn encoded(&self) -> Arc<String> {
        self.json
            .get_or_init(|| Arc::new(to_api_json(self.event.as_ref())))
            .clone()
    }
}

pub struct Replay {
    pub cursor: i64,
    pub events: Vec<Arc<PanelEvent>>,
    pub gap: bool,
}

struct StoreInner {
    items: IndexMap<String, PushItem>,
    events: VecDeque<Arc<PanelEvent>>,
    seq: i64,
    version: i64,
}

/// Thread-safe webhook value store + event queue + SSE broadcast hub.
pub struct PushStore {
    data_path: PathBuf,
    inner: Mutex<StoreInner>,
    weak: std::sync::Weak<Self>,
    save_pending: AtomicBool,
    dirty: AtomicBool,
    writer: Mutex<()>,
    wake_count: AtomicI64,
    wake_notify: Notify,
    state_notify: Notify,
    event_tx: broadcast::Sender<Arc<LiveEvent>>,
}

impl StoreInner {
    fn snapshot(&self, after: i64, device: Option<&str>, now: i64) -> Replay {
        // Count before routing. Other devices' commands are not missing frames.
        // A retained notification may precede a hole left by a lower-priority push.
        let mut retained = 0;
        let mut events = Vec::new();
        for event in &self.events {
            if event.seq > after && event.at > now - 60_000 {
                retained += 1;
                if event.reaches(device) {
                    events.push(event.clone());
                }
            }
        }
        Replay {
            cursor: self.seq,
            events,
            gap: self.seq.checked_sub(after) != Some(retained),
        }
    }
}

impl PushStore {
    pub fn new(data_path: PathBuf) -> Arc<Self> {
        let mut items = IndexMap::new();
        if let Ok(raw) = fs::read_to_string(&data_path)
            && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw)
        {
            for (k, v) in map {
                if !valid_key(&k) || !v.is_object() {
                    continue;
                }
                // Handle both PascalCase (C# PushStore default) and camelCase
                let item = parse_persisted_item(&v);
                if let Some(it) = item {
                    items.insert(k, it);
                }
            }
        }
        let (event_tx, _) = broadcast::channel(128);
        Arc::new_cyclic(|weak| Self {
            weak: weak.clone(),
            dirty: AtomicBool::new(false),
            writer: Mutex::new(()),
            data_path,
            inner: Mutex::new(StoreInner {
                items,
                events: VecDeque::with_capacity(MAX_EVENTS),
                seq: 0,
                version: now_epoch_ms(),
            }),
            save_pending: AtomicBool::new(false),
            wake_count: AtomicI64::new(0),
            wake_notify: Notify::new(),
            state_notify: Notify::new(),
            event_tx,
        })
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<Arc<LiveEvent>> {
        self.event_tx.subscribe()
    }

    /// Attach the live receiver under the same lock as the replay watermark.
    pub fn subscribe_panel(
        &self,
        after: Option<i64>,
        device: Option<&str>,
    ) -> (Replay, broadcast::Receiver<Arc<LiveEvent>>) {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let replay = match after {
            Some(seq) => guard.snapshot(seq, device, now_epoch_ms()),
            None => Replay {
                cursor: guard.seq,
                events: Vec::new(),
                gap: false,
            },
        };
        (replay, self.event_tx.subscribe())
    }

    pub fn state_signal(&self) -> &Notify {
        &self.state_notify
    }

    pub fn wake_now(&self) {
        self.wake_count.fetch_add(1, Ordering::Relaxed);
        self.wake_notify.notify_waiters();
    }

    pub fn wake_count(&self) -> i64 {
        self.wake_count.load(Ordering::Relaxed)
    }

    pub fn seq(&self) -> i64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).seq
    }

    pub fn version(&self) -> i64 {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let purged = self.purge_expired_locked(&mut guard);
        let ver = guard.version;
        if purged.is_some() {
            drop(guard);
            self.state_notify.notify_waiters();
            self.schedule_save();
        }
        ver
    }

    pub fn snapshot(&self) -> (i64, IndexMap<String, PushItem>) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let purged = self.purge_expired_locked(&mut guard);
        let now = now_epoch_ms();
        let ver = guard.version;
        let out: IndexMap<String, PushItem> = guard
            .items
            .iter()
            .filter(|(_, v)| v.expires_at.map(|e| e > now).unwrap_or(true))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if purged.is_some() {
            drop(guard);
            self.state_notify.notify_waiters();
            self.schedule_save();
        }
        (ver, out)
    }

    pub fn get(&self, key: &str) -> Option<PushItem> {
        let (_, map) = self.snapshot();
        map.get(key).cloned()
    }

    pub fn set(&self, key: &str, data: Value, mut ttl_sec: Option<i32>) -> Result<i64, String> {
        if !valid_key(key) {
            return Err(
                "key must be 1-64 characters: letters, digits, '.', '_' or '-'".to_string(),
            );
        }
        if json_depth(&data) > MAX_DEPTH {
            return Err(format!(
                "value nested too deeply (max {MAX_DEPTH} levels of arrays and objects)"
            ));
        }
        if ttl_sec.is_none()
            && let Value::Object(map) = &data
            && let Some(t) = map.get("ttl").and_then(Value::as_i64)
            && let Ok(t32) = i32::try_from(t)
        {
            ttl_sec = Some(t32);
        }

        let now = now_epoch_ms();
        let expires_at = ttl_sec.and_then(|s| {
            if s > 0 {
                Some(now + i64::from(s) * 1000)
            } else {
                None
            }
        });
        let item = PushItem {
            data,
            at: now,
            expires_at,
        };

        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.purge_expired_locked(&mut guard);
        if !guard.items.contains_key(key) && guard.items.len() >= MAX_ITEMS {
            return Err(format!(
                "too many keys (max {MAX_ITEMS}); delete some first"
            ));
        }
        let base_ver = guard.version;
        let next_ver = now.max(base_ver + 1);
        guard.items.insert(key.to_string(), item.clone());
        guard.version = next_ver;
        let payload = json!({
            "baseVersion": base_ver,
            "version": next_ver,
            "key": key,
            "item": item,
        });
        self.enqueue_locked(&mut guard, "push", Some(payload));
        drop(guard);

        self.state_notify.notify_waiters();
        self.schedule_save();
        Ok(next_ver)
    }

    pub fn remove(&self, key: &str) -> bool {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.items.shift_remove(key).is_none() {
            return false;
        }
        let base_ver = guard.version;
        let next_ver = now_epoch_ms().max(base_ver + 1);
        guard.version = next_ver;
        let payload = json!({
            "baseVersion": base_ver,
            "version": next_ver,
            "key": key,
            "item": Value::Null,
        });
        self.enqueue_locked(&mut guard, "push", Some(payload));
        drop(guard);

        self.state_notify.notify_waiters();
        self.schedule_save();
        true
    }

    pub fn clear(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.items.clear();
        let base_ver = guard.version;
        let next_ver = now_epoch_ms().max(base_ver + 1);
        guard.version = next_ver;
        let payload = json!({
            "baseVersion": base_ver,
            "version": next_ver,
            "clear": true,
        });
        self.enqueue_locked(&mut guard, "push", Some(payload));
        drop(guard);

        self.state_notify.notify_waiters();
        self.schedule_save();
    }

    pub fn emit(&self, kind: &str, data: Option<Value>) -> PanelEvent {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let ev = self.enqueue_locked(&mut guard, kind, data);
        drop(guard);

        self.state_notify.notify_waiters();
        ev
    }

    /// Returns events with `seq > after_seq` and within the last 60 seconds (`PushStore.Since`).
    pub fn since(&self, after_seq: i64, device: Option<&str>) -> Vec<PanelEvent> {
        self.replay(after_seq, device)
            .events
            .into_iter()
            .map(|e| e.as_ref().clone())
            .collect()
    }

    pub fn replay(&self, after_seq: i64, device: Option<&str>) -> Replay {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot(after_seq, device, now_epoch_ms())
    }

    fn enqueue_locked(
        &self,
        guard: &mut StoreInner,
        kind: &str,
        data: Option<Value>,
    ) -> PanelEvent {
        guard.seq += 1;
        let ev = PanelEvent {
            seq: guard.seq,
            kind: kind.to_string(),
            data,
            at: now_epoch_ms(),
        };
        let event = Arc::new(ev.clone());
        guard.events.push_back(event.clone());
        while guard.events.len() > MAX_EVENTS {
            if let Some(pos) = guard.events.iter().position(|e| e.kind == "push") {
                guard.events.remove(pos);
            } else {
                guard.events.pop_front();
            }
        }
        // Sequence assignment and broadcast must be serialized across publishers.
        if self.event_tx.receiver_count() != 0 {
            let _ = self.event_tx.send(Arc::new(LiveEvent {
                event,
                json: OnceLock::new(),
            }));
        }
        ev
    }

    fn purge_expired_locked(&self, guard: &mut StoreInner) -> Option<PanelEvent> {
        let now = now_epoch_ms();
        let expired: Vec<String> = guard
            .items
            .iter()
            .filter(|(_, v)| v.expires_at.map(|e| e <= now).unwrap_or(false))
            .map(|(k, _)| k.clone())
            .collect();
        if expired.is_empty() {
            return None;
        }
        for k in &expired {
            guard.items.shift_remove(k);
        }
        let base_ver = guard.version;
        let next_ver = now.max(base_ver + 1);
        guard.version = next_ver;
        let payload = json!({
            "baseVersion": base_ver,
            "version": next_ver,
            "remove": expired,
        });
        Some(self.enqueue_locked(guard, "push", Some(payload)))
    }

    fn schedule_save(&self) {
        self.dirty.store(true, Ordering::Release);
        if self.save_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let weak = self.weak.clone();
            handle.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                tokio::task::spawn_blocking(move || {
                    if let Some(store) = weak.upgrade() {
                        store.save_pending.store(false, Ordering::Release);
                        if let Err(e) = store.flush() {
                            eprintln!("saving push data: {e}");
                        }
                    }
                })
                .await
                .ok();
            });
        } else {
            self.save_pending.store(false, Ordering::Release);
            if let Err(e) = self.flush() {
                eprintln!("saving push data: {e}");
            }
        }
    }

    // Take the latest snapshot only after acquiring the writer lock. A concurrent update
    // marks the store dirty again and schedules another pass.
    pub fn flush(&self) -> std::io::Result<()> {
        let _writer = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return Ok(());
        }
        let data = serialize_data_file(&self.inner.lock().unwrap_or_else(|e| e.into_inner()).items);
        let tmp = self.data_path.with_extension("json.tmp");
        pb_config::paths::write_all_private(&tmp, data.as_bytes())
            .and_then(|_| fs::rename(&tmp, &self.data_path))
            .inspect_err(|_| self.dirty.store(true, Ordering::Release))
    }
}

impl Drop for PushStore {
    fn drop(&mut self) {
        if let Err(e) = self.flush() {
            eprintln!("final push save: {e}");
        }
    }
}

fn parse_persisted_item(v: &Value) -> Option<PushItem> {
    let m = v.as_object()?;
    let data = m.get("Data").or_else(|| m.get("data"))?.clone();
    let at = m
        .get("At")
        .or_else(|| m.get("at"))
        .and_then(Value::as_i64)?;
    let expires_at = m
        .get("ExpiresAt")
        .or_else(|| m.get("expiresAt"))
        .and_then(Value::as_i64);
    Some(PushItem {
        data,
        at,
        expires_at,
    })
}

/// Persists `data.json` with PascalCase fields (`Data`, `At`, `ExpiresAt`) matching C# `PushStore.SavePending`.
fn serialize_data_file(items: &IndexMap<String, PushItem>) -> String {
    let mut root = Map::new();
    for (k, v) in items {
        let mut entry = Map::new();
        entry.insert("Data".to_string(), v.data.clone());
        entry.insert("At".to_string(), Value::from(v.at));
        entry.insert(
            "ExpiresAt".to_string(),
            v.expires_at.map(Value::from).unwrap_or(Value::Null),
        );
        root.insert(k.clone(), Value::Object(entry));
    }
    serde_json::to_string(&Value::Object(root)).unwrap_or_else(|_| "{}".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_store() -> Arc<PushStore> {
        PushStore::new(
            std::env::temp_dir().join(format!("pb-push-{}.json", pb_config::new_token())),
        )
    }

    #[test]
    fn flush_before_timer_keeps_latest_snapshot() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let store = test_store();
        let file = store.data_path.clone();
        rt.block_on(async {
            for n in 0..50 {
                store.set("value", json!(n), None).unwrap();
            }
            assert!(!file.exists());
            store.flush().unwrap();
            store.set("value", json!(50), None).unwrap();
        });
        drop(store);
        assert_eq!(PushStore::new(file.clone()).get("value").unwrap().data, 50);
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn valid_key_and_depth_limits() {
        assert!(valid_key("demo-metric"));
        assert!(valid_key("a_b.c-1"));
        assert!(!valid_key(""));
        assert!(!valid_key("héllo wörld"));
        assert!(!valid_key("a/b"));
        assert!(!valid_key(&"a".repeat(65)));

        let mut deep = Value::from(1);
        for _ in 0..32 {
            deep = Value::Array(vec![deep]);
        }
        assert_eq!(json_depth(&deep), 32);
        let too_deep = Value::Array(vec![deep]);
        assert_eq!(json_depth(&too_deep), 33);
    }

    #[test]
    fn scrub_source_and_seq_progression() {
        let scrubbed = scrub_source(json!({"text": "hi", "source": "computer"}));
        assert!(scrubbed.get("source").is_none());
        assert_eq!(scrubbed["text"], "hi");

        let store = test_store();
        let e1 = store.emit("goto", Some(json!({"page": "home", "countdown": null})));
        let e2 = store.emit("goto", Some(json!({"step": "prev"})));
        let e3 = store.emit("notify", Some(json!({"text": "Hello 🚀"})));
        store.clear();
        assert_eq!(e1.seq, 1);
        assert_eq!(e2.seq, 2);
        assert_eq!(e3.seq, 3);
        assert_eq!(store.seq(), 4);
        fs::remove_file(&store.data_path).unwrap();

        let encoded = to_api_json(&e3);
        assert!(encoded.contains(r"\uD83D\uDE80"));
    }

    #[test]
    fn push_events_evicted_before_notifications() {
        let store = test_store();
        store.emit("notify", Some(json!({"text": "keep me"})));
        for i in 0..60 {
            let _ = store.set("k", json!(i), None);
        }
        let events = store.since(0, None);
        assert_eq!(events.len(), MAX_EVENTS);
        assert_eq!(events[0].kind, "notify");
        fs::remove_file(&store.data_path).unwrap();
    }

    #[test]
    fn concurrent_publishers_broadcast_in_cursor_order() {
        let store = test_store();
        store.emit("before", None);
        let (start_at, mut rx) = store.subscribe_panel(None, None);
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    for _ in 0..12 {
                        store.emit("notify", None);
                    }
                });
            }
        });
        for offset in 1..=96 {
            assert_eq!(rx.try_recv().unwrap().event.seq, start_at.cursor + offset);
        }
        assert!(rx.is_empty());
    }

    #[test]
    fn live_payload_is_encoded_once_and_not_retained_by_history() {
        let store = test_store();
        let mut subscribers: Vec<_> = (0..8).map(|_| store.subscribe_events()).collect();
        let original = store.emit("notify", Some(json!({"text": "中文🚀\n\u{a0}"})));
        let events: Vec<_> = subscribers
            .iter_mut()
            .map(|rx| rx.try_recv().unwrap())
            .collect();
        assert!(events[0].json.get().is_none());
        let barrier = std::sync::Barrier::new(8);
        let bodies = std::thread::scope(|scope| {
            let handles: Vec<_> = events
                .iter()
                .map(|event| {
                    scope.spawn(|| {
                        barrier.wait();
                        event.encoded()
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert!(bodies.iter().all(|b| Arc::ptr_eq(b, &bodies[0])));
        assert_eq!(*bodies[0], to_api_json(&original));
        let weak = Arc::downgrade(&bodies[0]);
        drop(bodies);
        drop(events);
        assert!(weak.upgrade().is_none());
        assert_eq!(store.since(0, None).len(), 1);
    }

    #[test]
    fn replay_distinguishes_expiry_eviction_and_device_filtering() {
        let store = test_store();
        let ev = store.emit("goto", Some(json!({"devices":["a"]})));
        let other = store.replay(0, Some("b"));
        assert!(!other.gap && other.events.is_empty());
        let snapshot = |now| store.inner.lock().unwrap().snapshot(0, Some("a"), now);
        assert!(!snapshot(ev.at + 59_999).gap);
        let expired = snapshot(ev.at + 60_000);
        assert!(expired.gap && expired.events.is_empty());
        assert!(store.replay(2, None).gap);
        assert!(store.replay(i64::MIN, None).gap);
        store.emit("push", None);
        for _ in 1..MAX_EVENTS {
            store.emit("notify", None);
        }
        let window = store.replay(0, Some("a"));
        assert_eq!(window.events[0].seq, 1);
        assert_eq!(window.events[1].seq, 3);
        assert!(window.gap);
        assert!(store.replay(1, None).gap);
        assert!(!store.replay(2, None).gap);
    }

    #[test]
    fn replay_and_concurrent_live_delivery_have_one_boundary() {
        let store = test_store();
        store.emit("notify", None);
        let (snapshot, mut rx) = std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..49 {
                    store.emit("notify", None);
                }
            });
            store.subscribe_panel(Some(0), None)
        });
        assert!(!snapshot.gap);
        assert_eq!(snapshot.events.last().unwrap().seq, snapshot.cursor);
        let mut seqs: Vec<_> = snapshot.events.iter().map(|e| e.seq).collect();
        while let Ok(next) = rx.try_recv() {
            seqs.push(next.event.seq);
        }
        assert_eq!(seqs, (1..=50).collect::<Vec<_>>());
    }

    #[test]
    fn dotnet_compact_formatter_matches_legacy_value_encoder_byte_for_byte() {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct ParityFixture {
            ascii: String,
            html: String,
            controls: String,
            unicode_bmp: String,
            unicode_astral: String,
            separators: String,
            nums: Vec<i64>,
            floats: Vec<f64>,
            flags: (bool, bool, Option<i32>),
            nested: serde_json::Value,
        }
        let mut controls = String::new();
        for b in 0u8..=0x1f {
            controls.push(b as char);
        }
        controls.push('\x7f');
        controls.push('\u{00a0}');
        controls.push('\u{00ad}');
        let fixture = ParityFixture {
            ascii: "plain ASCII 0123456789 _-./:@".to_string(),
            html: "<script>a & b > c 'quote' + \"dbl\" \\slash\\</script>".to_string(),
            controls,
            unicode_bmp: "中文测试 Ελληνικά café".to_string(),
            unicode_astral: "rocket 🚀 smile 😀 party 🎉".to_string(),
            separators: "line\u{2028}para\u{2029}end".to_string(),
            nums: vec![i64::MIN, -1, 0, 1, 42, i64::MAX],
            floats: vec![0.0, 1.5, -12.25, 99.9],
            flags: (true, false, None),
            nested: json!({"k<1>": ["v&2", {"emoji": "🎵"}], "empty": {}}),
        };
        let fast = to_api_json(&fixture);
        let legacy =
            pb_config::jsonc::to_dotnet_json(&serde_json::to_value(&fixture).unwrap(), false, true);
        assert_eq!(fast, legacy);
    }
}
