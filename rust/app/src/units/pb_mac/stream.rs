//! State is cached per platform. Command routing stays per connection.
use super::{Event, Frame};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex as AsyncMutex, Notify, mpsc};

const CAPACITY: usize = 32;
const SHARE_WINDOW: Duration = Duration::from_millis(150);
const WORK_CACHE_TTL: Duration = Duration::from_millis(1800);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Key {
    pub cursor: i64,
    pub config: i64,
    pub sample: i64,
    pub push: i64,
}

#[cfg(test)]
struct Cached {
    at: Instant,
    version: u64,
    key: Key,
    state: Event,
    waiting: bool,
}

struct CachedJson {
    at: Instant,
    version: u64,
    key: Key,
    json: Arc<String>,
    waiting: bool,
}

struct CachedWork {
    at: Instant,
    version: u64,
    cfg_ver: i64,
    json: Arc<String>,
}

#[derive(Default)]
pub(crate) struct StateFrames {
    signal: Notify,
    version: AtomicU64,
    #[cfg(test)]
    platforms: [Mutex<Option<Cached>>; 2],
    platforms_json: [Mutex<Option<CachedJson>>; 2],
    work: Mutex<Option<CachedWork>>,
    work_flight: AsyncMutex<()>,
}

impl StateFrames {
    pub(crate) fn notify_waiters(&self) {
        self.version.fetch_add(1, Ordering::Release);
        self.signal.notify_waiters();
    }

    pub(super) async fn notified(&self) {
        self.signal.notified().await;
    }

    #[cfg(test)]
    pub(super) fn get(
        &self,
        android: bool,
        key: Key,
        build: impl FnOnce() -> (Event, bool),
    ) -> (Event, bool, bool) {
        // Keep the build synchronous and single-flight. A change during construction
        // invalidates the result for the next reader even if this reader missed the poke.
        let mut cached = self.platforms[usize::from(android)]
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let version = self.version.load(Ordering::Acquire);
        if let Some(c) = cached.as_ref()
            && c.key == key
            && c.version == version
            && c.at.elapsed() < SHARE_WINDOW
        {
            return (c.state.clone(), c.waiting, true);
        }
        let at = Instant::now();
        let (state, waiting) = build();
        *cached = Some(Cached {
            at,
            version,
            key,
            state: state.clone(),
            waiting,
        });
        (state, waiting, false)
    }

    /// Zero-copy shared state JSON cache (`Arc<String>`): avoids cloning `Event` buffers across panels
    /// and skips building `Event` altogether for overwritten frames on slow readers.
    pub(super) fn get_json(
        &self,
        android: bool,
        key: Key,
        build: impl FnOnce() -> (String, bool),
    ) -> (Arc<String>, bool, bool) {
        let mut cached = self.platforms_json[usize::from(android)]
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let version = self.version.load(Ordering::Acquire);
        if let Some(c) = cached.as_ref()
            && c.key == key
            && c.version == version
            && c.at.elapsed() < SHARE_WINDOW
        {
            return (Arc::clone(&c.json), c.waiting, true);
        }
        let at = Instant::now();
        let (json_str, waiting) = build();
        let json = Arc::new(json_str);
        *cached = Some(CachedJson {
            at,
            version,
            key,
            json: Arc::clone(&json),
            waiting,
        });
        (json, waiting, false)
    }

    /// Coalesced single-flight `work` SSE frame shared across all concurrent panels (`Arc<String>`).
    /// Keyed by `(cfg_ver, state_poke version)` so external `config.json` edits or privacy toggles
    /// invalidate cached frames immediately.
    pub(super) async fn work_frame(
        &self,
        cfg_ver: i64,
        sessions: &Arc<pb_ai::sessions::SessionMonitor>,
    ) -> Option<Arc<String>> {
        let ver = self.version.load(Ordering::Acquire);
        if let Some(hit) = self
            .work
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|c| c.cfg_ver == cfg_ver && c.version == ver && c.at.elapsed() < WORK_CACHE_TTL)
            .map(|c| Arc::clone(&c.json))
        {
            return Some(hit);
        }
        let _guard = self.work_flight.lock().await;
        let ver = self.version.load(Ordering::Acquire);
        if let Some(hit) = self
            .work
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|c| c.cfg_ver == cfg_ver && c.version == ver && c.at.elapsed() < WORK_CACHE_TTL)
            .map(|c| Arc::clone(&c.json))
        {
            return Some(hit);
        }
        let sess = Arc::clone(sessions);
        let built = tokio::task::spawn_blocking(move || {
            let work = sess.build_work_feed(pb_ai::hooks::workbuddy_installed_cached());
            pb_push::to_api_json(&work)
        })
        .await
        .ok()?;
        let shared = Arc::new(built);
        *self.work.lock().unwrap_or_else(|e| e.into_inner()) = Some(CachedWork {
            at: Instant::now(),
            version: ver,
            cfg_ver,
            json: Arc::clone(&shared),
        });
        Some(shared)
    }
}

pub(super) enum Kind {
    State,
    Work,
    Spectrum,
}

pub(super) enum LatestValue {
    #[cfg(test)]
    Frame(Frame),
    Json(&'static str, Arc<String>),
}

type Latest = Arc<Mutex<Option<LatestValue>>>;

pub(super) enum Slot {
    Ordered(Frame),
    Command(Arc<String>),
    Latest(Latest),
}

impl Slot {
    pub(super) fn take(self) -> Frame {
        match self {
            Self::Ordered(frame) => frame,
            Self::Command(json) => Ok(Event::default().event("event").data(json.as_str())),
            Self::Latest(slot) => match slot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .expect("one receiver per slot")
            {
                #[cfg(test)]
                LatestValue::Frame(frame) => frame,
                LatestValue::Json(name, json) => {
                    Ok(Event::default().event(name).data(json.as_str()))
                }
            },
        }
    }
}

#[derive(Default)]
struct Stats {
    peak: usize,
    merged: usize,
    built: usize,
    shared: usize,
    lagged: u64,
}

pub(super) struct Outbox {
    tx: mpsc::Sender<Slot>,
    pending: [Option<Latest>; 3],
    stats: Stats,
    trace: bool,
}

pub(super) fn channel() -> (Outbox, mpsc::Receiver<Slot>) {
    let (tx, rx) = mpsc::channel(CAPACITY);
    (
        Outbox {
            tx,
            pending: Default::default(),
            stats: Stats::default(),
            trace: std::env::var_os("PHONEBOX_STREAM_STATS").as_deref() == Some("1".as_ref()),
        },
        rx,
    )
}

impl Outbox {
    pub(super) fn sender(&self) -> mpsc::Sender<Slot> {
        self.tx.clone()
    }

    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        self.tx.capacity()
    }

    async fn enqueue(&mut self, item: Slot) -> Result<(), ()> {
        let permit = self.tx.reserve().await.map_err(|_| ())?;
        self.stats.peak = self.stats.peak.max(CAPACITY - self.tx.capacity());
        permit.send(item);
        Ok(())
    }

    // Commands and bridge frames are barriers: never rewrite a state on the other side.
    pub(super) async fn send(&mut self, frame: Frame) -> Result<(), ()> {
        self.pending = Default::default();
        self.enqueue(Slot::Ordered(frame)).await
    }

    pub(super) async fn command(&mut self, json: Arc<String>) -> Result<(), ()> {
        self.pending = Default::default();
        self.enqueue(Slot::Command(json)).await
    }

    #[cfg(test)]
    pub(super) async fn latest(&mut self, kind: Kind, event: Event) -> Result<(), ()> {
        self.latest_value(kind, LatestValue::Frame(Ok(event))).await
    }

    pub(super) async fn latest_json(
        &mut self,
        kind: Kind,
        event_name: &'static str,
        json: Arc<String>,
    ) -> Result<(), ()> {
        self.latest_value(kind, LatestValue::Json(event_name, json))
            .await
    }

    async fn latest_value(&mut self, kind: Kind, value: LatestValue) -> Result<(), ()> {
        let index = kind as usize;
        if let Some(slot) = &self.pending[index] {
            let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
            if held.is_some() {
                *held = Some(value);
                self.stats.merged += 1;
                return Ok(());
            }
        }
        let slot = Arc::new(Mutex::new(Some(value)));
        self.pending[index] = Some(slot.clone());
        self.enqueue(Slot::Latest(slot)).await
    }

    pub(super) fn state(&mut self, shared: bool) {
        if shared {
            self.stats.shared += 1;
        } else {
            self.stats.built += 1;
        }
    }

    pub(super) fn lagged(&mut self, missed: u64) {
        self.stats.lagged += missed;
    }
}

impl Drop for Outbox {
    fn drop(&mut self) {
        if self.trace {
            let s = &self.stats;
            eprintln!(
                "stream_stats peak={} merged={} built={} shared={} lagged={}",
                s.peak, s.merged, s.built, s.shared, s.lagged
            );
        }
    }
}

#[cfg(test)]
mod tests;
