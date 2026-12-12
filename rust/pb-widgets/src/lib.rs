//! Tier 3 optional widget monitors and safe proxies for PhoneBox.

use std::sync::Arc;
use std::time::Duration;

use pb_config::ConfigStore;
use tokio::sync::{Notify, watch};

/// Race-free zero-polling waiter hooked into `ConfigStore::add_change_hook`.
/// Automatically deregisters via `Weak` when the owning task stops.
pub(crate) struct ConfigWake {
    cfg: Arc<ConfigStore>,
    notify: Arc<Notify>,
    _hook: Arc<dyn Fn() + Send + Sync>,
    seen: u64,
}

impl ConfigWake {
    pub(crate) fn new(cfg: Arc<ConfigStore>) -> Self {
        let notify = Arc::new(Notify::new());
        let n = Arc::clone(&notify);
        let hook: Arc<dyn Fn() + Send + Sync> = Arc::new(move || n.notify_one());
        cfg.add_change_hook(Arc::downgrade(&hook));
        let seen = cfg.change_seq();
        Self {
            cfg,
            notify,
            _hook: hook,
            seen,
        }
    }

    /// Snapshot sequence before reading config so concurrent changes are never lost.
    pub(crate) fn mark(&mut self) {
        self.seen = self.cfg.change_seq();
    }

    /// Waits indefinitely (0 Hz wakeups) until config changes or shutdown triggers.
    /// Returns `false` on shutdown.
    pub(crate) async fn wait(&mut self, shutdown: &mut watch::Receiver<bool>) -> bool {
        loop {
            if *shutdown.borrow() {
                return false;
            }
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let now = self.cfg.change_seq();
            if now != self.seen {
                self.seen = now;
                return true;
            }
            tokio::select! {
                _ = notified => {
                    self.seen = self.cfg.change_seq();
                    return true;
                }
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        return false;
                    }
                }
            }
        }
    }

    /// Sleeps up to `dur`, waking immediately on config change or shutdown.
    /// Returns `false` on shutdown.
    pub(crate) async fn sleep_or_changed(
        &mut self,
        dur: Duration,
        shutdown: &mut watch::Receiver<bool>,
    ) -> bool {
        if *shutdown.borrow() {
            return false;
        }
        let notified = self.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let now = self.cfg.change_seq();
        if now != self.seen {
            self.seen = now;
            return true;
        }
        tokio::select! {
            _ = tokio::time::sleep(dur) => true,
            _ = notified => {
                self.seen = self.cfg.change_seq();
                true
            }
            _ = shutdown.changed() => !*shutdown.borrow(),
        }
    }

    /// Same as `wait`, also waking early when `extra` notifies. Returns `(continue, extra_fired)`.
    pub(crate) async fn wait_or_notify(
        &mut self,
        extra: &Notify,
        shutdown: &mut watch::Receiver<bool>,
    ) -> (bool, bool) {
        loop {
            if *shutdown.borrow() {
                return (false, false);
            }
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let now = self.cfg.change_seq();
            if now != self.seen {
                self.seen = now;
                return (true, false);
            }
            tokio::select! {
                _ = notified => {
                    self.seen = self.cfg.change_seq();
                    return (true, false);
                }
                _ = extra.notified() => {
                    return (true, true);
                }
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        return (false, false);
                    }
                }
            }
        }
    }

    /// Same as `sleep_or_changed`, also waking early when `extra` notifies.
    pub(crate) async fn sleep_or_notify(
        &mut self,
        dur: Duration,
        extra: &Notify,
        shutdown: &mut watch::Receiver<bool>,
    ) -> (bool, bool) {
        if *shutdown.borrow() {
            return (false, false);
        }
        let notified = self.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let now = self.cfg.change_seq();
        if now != self.seen {
            self.seen = now;
            return (true, false);
        }
        tokio::select! {
            _ = tokio::time::sleep(dur) => (true, false),
            _ = notified => {
                self.seen = self.cfg.change_seq();
                (true, false)
            }
            _ = extra.notified() => (true, true),
            _ = shutdown.changed() => (!*shutdown.borrow(), false),
        }
    }
}

pub mod bambu;
pub mod calendar;
pub mod camera;
pub mod charge;
pub mod command;
pub mod computer_time;
pub mod deck;
pub mod dictation;
pub mod discord;
pub mod docker;
pub mod feeds;
pub mod gitea;
pub mod guba;
pub mod ha;
pub mod jellyfin;
pub mod klipper;
pub mod llamaswap;
pub mod mail;
pub mod mqtt;
pub mod net;
pub mod obs;
pub mod octoprint;
pub mod pets;
pub mod photos;
pub mod plex;
pub mod proxy;
pub mod slack;
pub mod spotify;
pub mod steam;
pub mod stocks;
pub mod trello;
pub mod update;
pub mod websites;

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn config_wake_wakes_immediately_on_change_and_stops_on_shutdown() {
        let tmp = std::env::temp_dir().join(format!(
            "pb-widgets-wake-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&tmp).expect("mkdir");
        let cfg_path = tmp.join("config.json");
        std::fs::write(&cfg_path, r#"{"port":8787}"#).expect("seed");
        let cfg = Arc::new(ConfigStore::new(cfg_path));
        let (sd_tx, mut sd_rx) = watch::channel(false);

        let mut wake = ConfigWake::new(Arc::clone(&cfg));
        wake.mark();

        let cfg_bg = Arc::clone(&cfg);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            cfg_bg.notify_changed();
        });

        let woke = tokio::time::timeout(Duration::from_secs(1), wake.wait(&mut sd_rx))
            .await
            .expect("should wake promptly on config change");
        assert!(woke);

        wake.mark();
        let _ = sd_tx.send(true);
        let cont = wake.wait(&mut sd_rx).await;
        assert!(!cont);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
