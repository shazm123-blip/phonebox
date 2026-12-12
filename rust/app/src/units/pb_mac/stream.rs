//! State is cached per platform. Command routing stays per connection.
use super::{Event, Frame};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, mpsc};

const CAPACITY: usize = 32;
const SHARE_WINDOW: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Key {
    pub cursor: i64,
    pub config: i64,
    pub sample: i64,
    pub push: i64,
}

struct Cached {
    at: Instant,
    version: u64,
    key: Key,
    state: Event,
    waiting: bool,
}

#[derive(Default)]
pub(crate) struct StateFrames {
    signal: Notify,
    version: AtomicU64,
    platforms: [Mutex<Option<Cached>>; 2],
}

impl StateFrames {
    pub(crate) fn notify_waiters(&self) {
        self.version.fetch_add(1, Ordering::Release);
        self.signal.notify_waiters();
    }

    pub(super) async fn notified(&self) {
        self.signal.notified().await;
    }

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
}

pub(super) enum Kind {
    State,
    Work,
    Spectrum,
}
type Latest = Arc<Mutex<Option<Frame>>>;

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
            Self::Latest(slot) => slot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .expect("one receiver per slot"),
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

    pub(super) async fn latest(&mut self, kind: Kind, event: Event) -> Result<(), ()> {
        let index = kind as usize;
        if let Some(slot) = &self.pending[index] {
            let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
            if held.is_some() {
                *held = Some(Ok(event));
                self.stats.merged += 1;
                return Ok(());
            }
        }
        let slot = Arc::new(Mutex::new(Some(Ok(event))));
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
