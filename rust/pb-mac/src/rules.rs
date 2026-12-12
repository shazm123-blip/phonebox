//! Automation rules engine (`RuleEngine.cs` macOS subset).
//!
//! Evaluates configured rules every 1 s ONLY when `config.rules` has enabled entries (quiescent when empty).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::audio::AudioControl;
use crate::media::MediaMonitor;
use crate::ping::PingMonitor;
use crate::privacy::PrivacyMonitor;
use crate::shortcuts::{ShortcutRunner, data_is_on, load_shortcuts};
use crate::util::{monotonic_ms, now_epoch_ms, running_process_names};

const CPU_SUSTAIN_SEC: i32 = 15;
const RELEASE_SEC: i64 = 4;

pub const RULE_ACTIONS: &[&str] = &["goto", "notify", "push", "shortcut", "night"];

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleConfig {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub when: String,
    #[serde(default)]
    pub r#match: Option<String>,
    #[serde(default)]
    pub op: Option<String>,
    #[serde(default)]
    pub arg: Option<String>,
    #[serde(default)]
    pub value: Option<f64>,
    #[serde(default)]
    pub for_sec: i32,
    #[serde(default)]
    pub cooldown_min: i32,
    #[serde(default)]
    pub then: String,
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub while_active: bool,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub countdown_sec: i32,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub level: Option<String>,
    #[serde(default)]
    pub sound: bool,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub push_value: Option<String>,
    #[serde(default)]
    pub shortcut: Option<String>,
}

fn default_true() -> bool {
    true
}

struct RuleRuntime {
    rule: RuleConfig,
    active: bool,
    true_since: i64,
    false_since: i64,
}

struct EngineState {
    states: HashMap<String, RuleRuntime>,
    fired: HashMap<String, i64>,
    active_ids: Vec<String>,
    cached_cfg_ver: i64,
    cached_rules: Arc<Vec<(String, RuleConfig)>>,
}

pub struct RuleEngine {
    config: Arc<pb_config::ConfigStore>,
    push: Arc<pb_push::PushStore>,
    sessions: Arc<pb_ai::sessions::SessionMonitor>,
    quotas: Arc<pb_ai::quotas::QuotaMonitor>,
    system: Arc<pb_sys::monitor::SystemMonitor>,
    media: Arc<MediaMonitor>,
    privacy: Arc<PrivacyMonitor>,
    ping: Arc<PingMonitor>,
    audio: Arc<AudioControl>,
    shortcuts: Arc<ShortcutRunner>,
    paused_until: AtomicI64,
    started_at_ms: i64,
    state: Mutex<EngineState>,
}

pub struct RuleDeps {
    pub config: Arc<pb_config::ConfigStore>,
    pub push: Arc<pb_push::PushStore>,
    pub sessions: Arc<pb_ai::sessions::SessionMonitor>,
    pub quotas: Arc<pb_ai::quotas::QuotaMonitor>,
    pub system: Arc<pb_sys::monitor::SystemMonitor>,
    pub media: Arc<MediaMonitor>,
    pub privacy: Arc<PrivacyMonitor>,
    pub ping: Arc<PingMonitor>,
    pub audio: Arc<AudioControl>,
    pub shortcuts: Arc<ShortcutRunner>,
}

impl RuleEngine {
    pub fn new(d: RuleDeps) -> Arc<Self> {
        Arc::new(Self {
            config: d.config,
            push: d.push,
            sessions: d.sessions,
            quotas: d.quotas,
            system: d.system,
            media: d.media,
            privacy: d.privacy,
            ping: d.ping,
            audio: d.audio,
            shortcuts: d.shortcuts,
            paused_until: AtomicI64::new(0),
            started_at_ms: now_epoch_ms(),
            state: Mutex::new(EngineState {
                states: HashMap::new(),
                fired: HashMap::new(),
                active_ids: Vec::new(),
                cached_cfg_ver: -1,
                cached_rules: Arc::new(Vec::new()),
            }),
        })
    }

    pub fn active(&self) -> Vec<String> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active_ids
            .clone()
    }

    pub fn paused_until(&self) -> Option<i64> {
        let t = self.paused_until.load(Ordering::Relaxed);
        (t > now_epoch_ms()).then_some(t)
    }

    pub fn pause(&self, minutes: i32) {
        let until = if minutes <= 0 {
            0
        } else {
            now_epoch_ms() + (minutes.min(24 * 60) as i64) * 60_000
        };
        self.paused_until.store(until, Ordering::Relaxed);
    }

    /// Runs a rule's action once (`POST /api/rules/test`).
    pub fn test_rule(&self, rule: &RuleConfig) {
        self.do_action(rule, "test");
    }

    pub fn spawn(self: &Arc<Self>) {
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let wake = Arc::new(tokio::sync::Notify::new());
            let w = Arc::clone(&wake);
            let hook: Arc<dyn Fn() + Send + Sync> = Arc::new(move || w.notify_one());
            this.config.add_change_hook(Arc::downgrade(&hook));
            let _keep_hook = hook;
            let mut warmed = false;
            loop {
                let seen = this.config.change_seq();
                let has_rules = {
                    let (cfg, _) = this.config.get_cached();
                    cfg.get("rules").and_then(Value::as_array).is_some_and(|a| {
                        a.iter()
                            .any(|r| r.get("enabled").and_then(Value::as_bool) != Some(false))
                    })
                };
                if has_rules {
                    if !warmed {
                        warmed = true;
                        tokio::time::sleep(Duration::from_secs(3)).await;
                    }
                    this.evaluate();
                    let notified = wake.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    if this.config.change_seq() == seen {
                        tokio::select! {
                            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                            _ = notified => {}
                        }
                    }
                } else {
                    {
                        let mut st = this.state.lock().unwrap_or_else(|e| e.into_inner());
                        if !st.active_ids.is_empty() {
                            st.active_ids.clear();
                            st.states.clear();
                        }
                    }
                    // No enabled rules: sleep with 0 Hz wakeups until config changes.
                    let notified = wake.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    if this.config.change_seq() == seen {
                        notified.await;
                    }
                }
            }
        });
    }

    fn load_enabled_rules(&self) -> Arc<Vec<(String, RuleConfig)>> {
        let (cfg, ver) = self.config.get_cached();
        {
            let eng = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if eng.cached_cfg_ver == ver {
                return Arc::clone(&eng.cached_rules);
            }
        }
        let mut parsed: Vec<(String, RuleConfig)> = Vec::new();
        let mut seen = HashSet::new();
        if let Some(arr) = cfg.get("rules").and_then(Value::as_array) {
            for v in arr {
                if let Ok(r) = serde_json::from_value::<RuleConfig>(v.clone())
                    && r.enabled
                    && let Ok(k) = serde_json::to_string(&r)
                    && seen.insert(k.clone())
                {
                    parsed.push((k, r));
                }
            }
        }
        let arc = Arc::new(parsed);
        let mut eng = self.state.lock().unwrap_or_else(|e| e.into_inner());
        eng.cached_cfg_ver = ver;
        eng.cached_rules = Arc::clone(&arc);
        arc
    }

    pub fn evaluate(&self) {
        let rules = self.load_enabled_rules();
        let paused = self.paused_until().is_some();

        // Evaluate predicates OUTSIDE `self.state` lock and compute running process names at most once per tick.
        let mut procs_cache: Option<HashSet<String>> = None;
        let evals: Vec<(&str, &RuleConfig, bool, String)> = if paused {
            Vec::new()
        } else {
            rules
                .iter()
                .map(|(key, rule)| {
                    let (holds, detail) = self.check(rule, &mut procs_cache);
                    (key.as_str(), rule, holds, detail)
                })
                .collect()
        };

        let mut to_undo = Vec::new();
        let mut to_do = Vec::new();
        let now = monotonic_ms();

        {
            let mut eng = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let EngineState {
                states,
                fired,
                active_ids,
                ..
            } = &mut *eng;
            let live_keys: HashSet<&str> = rules.iter().map(|(k, _)| k.as_str()).collect();
            let stale_keys: Vec<String> = states
                .keys()
                .filter(|k| paused || !live_keys.contains(k.as_str()))
                .cloned()
                .collect();
            for k in stale_keys {
                if let Some(rt) = states.remove(&k)
                    && rt.active
                    && rt.rule.while_active
                {
                    fired.remove(&rt.rule.id);
                    to_undo.push(rt.rule);
                }
            }
            if paused {
                active_ids.clear();
            } else {
                let mut active = Vec::new();
                for (key, rule, holds, detail) in evals {
                    let rt = states
                        .entry(key.to_string())
                        .or_insert_with(|| RuleRuntime {
                            rule: rule.clone(),
                            active: false,
                            true_since: 0,
                            false_since: 0,
                        });
                    if holds {
                        rt.false_since = 0;
                        if rt.true_since == 0 {
                            rt.true_since = now;
                        }
                    } else {
                        rt.true_since = 0;
                        if rt.false_since == 0 {
                            rt.false_since = now;
                        }
                    }
                    let sustain_sec = if rule.for_sec > 0 {
                        rule.for_sec
                    } else if matches!(rule.when.as_str(), "cpu-above" | "cpu-temp-above") {
                        CPU_SUSTAIN_SEC
                    } else {
                        0
                    };
                    let sustained = holds && now - rt.true_since >= sustain_sec as i64 * 1000;
                    let cooled = fired
                        .get(&rule.id)
                        .is_none_or(|&last| now - last >= rule.cooldown_min as i64 * 60_000);

                    if sustained && !rt.active && cooled {
                        rt.active = true;
                        fired.insert(rule.id.clone(), now);
                        to_do.push((rule.clone(), detail));
                    } else if !holds && rt.active && now - rt.false_since >= RELEASE_SEC * 1000 {
                        rt.active = false;
                        if rule.while_active {
                            to_undo.push(rule.clone());
                        }
                    }
                    if rt.active {
                        active.push(rule.id.clone());
                    }
                }
                *active_ids = active;
            }
        }

        for r in to_undo {
            self.undo_action(&r);
        }
        for (r, detail) in to_do {
            self.do_action(&r, &detail);
        }
    }

    fn check(&self, r: &RuleConfig, procs_cache: &mut Option<HashSet<String>>) -> (bool, String) {
        let match_str = r.r#match.as_deref().unwrap_or("").trim();
        let names: Vec<&str> = match_str
            .split('|')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();

        match r.when.as_str() {
            "session-waiting" | "session-busy" => {
                let want = if r.when == "session-waiting" {
                    "waiting"
                } else {
                    "busy"
                };
                for s in self.sessions.snapshot() {
                    if s.status != want {
                        continue;
                    }
                    let matched = names.is_empty()
                        || names.iter().any(|n| {
                            s.project
                                .to_ascii_lowercase()
                                .contains(&n.to_ascii_lowercase())
                                || s.tool.eq_ignore_ascii_case(n)
                        });
                    if matched {
                        let detail = if want == "waiting" {
                            format!(
                                "{}: {}",
                                s.project,
                                s.waiting_for.as_deref().unwrap_or("needs you")
                            )
                        } else {
                            format!("{} is working", s.project)
                        };
                        return (true, detail);
                    }
                }
                (false, String::new())
            }
            "media-playing" => {
                if let Some(m) = self.media.peek()
                    && m.playing
                    && (names.is_empty()
                        || names
                            .iter()
                            .any(|n| m.app.to_ascii_lowercase().contains(&n.to_ascii_lowercase())))
                {
                    let detail = if m.artist.is_empty() {
                        m.title
                    } else {
                        format!("{} · {}", m.title, m.artist)
                    };
                    return (true, detail);
                }
                (false, String::new())
            }
            "process-running" => {
                let procs = procs_cache.get_or_insert_with(|| {
                    running_process_names()
                        .into_iter()
                        .map(|p| p.to_ascii_lowercase())
                        .collect()
                });
                for n in names {
                    let clean = n.strip_suffix(".exe").unwrap_or(n).to_ascii_lowercase();
                    if procs.contains(&clean) {
                        return (true, n.to_string());
                    }
                }
                (false, String::new())
            }
            "mic-in-use" | "camera-in-use" => {
                if let Some(p) = self.privacy.snapshot() {
                    let apps = if r.when == "mic-in-use" {
                        &p.mic_apps
                    } else {
                        &p.camera_apps
                    };
                    for a in apps {
                        if names.is_empty()
                            || names
                                .iter()
                                .any(|n| a.to_ascii_lowercase().contains(&n.to_ascii_lowercase()))
                        {
                            return (true, a.clone());
                        }
                    }
                }
                (false, String::new())
            }
            "cpu-temp-above" => {
                let limit = r.value.unwrap_or(85.0);
                if let Some(sys) = self.system.snapshot()
                    && let Some(t) = sys.cpu_temp
                    && t >= limit
                {
                    return (true, format!("CPU {t:.0} °C"));
                }
                (false, String::new())
            }
            "cpu-above" => {
                let limit = r.value.unwrap_or(85.0);
                if let Some(sys) = self.system.snapshot()
                    && let Some(cpu) = sys.cpu
                    && cpu >= limit
                {
                    return (true, format!("CPU {cpu:.0}%"));
                }
                (false, String::new())
            }
            "idle" => {
                let mins = r.value.unwrap_or(5.0);
                let idle = pb_ai::approvals::macos_idle_seconds();
                if idle >= mins * 60.0 {
                    (true, format!("away for {mins:.0} min"))
                } else {
                    (false, String::new())
                }
            }
            "quota-above" => {
                let limit = r.value.unwrap_or(80.0);
                for q in self.quotas.snapshot() {
                    if !names.is_empty()
                        && !names.iter().any(|n| {
                            let nl = n.to_ascii_lowercase();
                            q.id.to_ascii_lowercase().contains(&nl)
                                || q.name.to_ascii_lowercase().contains(&nl)
                        })
                    {
                        continue;
                    }
                    if let Some(hit) = q.limits.iter().find(|l| l.percent >= limit) {
                        return (
                            true,
                            format!("{} {} {:.0}%", q.name, hit.label, hit.percent),
                        );
                    }
                }
                (false, String::new())
            }
            "ping-high" => {
                let limit = r.value.unwrap_or(150.0);
                if let Some(p) = self.ping.snapshot() {
                    if p.ms.is_none() || p.loss_pct >= 50.0 {
                        return (true, format!("{} unreachable", p.host));
                    }
                    if let Some(ms) = p.ms
                        && ms >= limit
                    {
                        return (true, format!("{} {ms:.0} ms", p.host));
                    }
                }
                (false, String::new())
            }
            "always" => (true, String::new()),
            "push" => {
                if match_str.is_empty() {
                    return (false, String::new());
                }
                if r.op.as_deref() == Some("stale") {
                    if let Some(sec) = r
                        .arg
                        .as_deref()
                        .and_then(|s| s.parse::<f64>().ok())
                        .filter(|s| s.is_finite() && *s > 0.0)
                    {
                        let item = self.push.get(match_str);
                        let since = item
                            .as_ref()
                            .map(|i| i.at)
                            .unwrap_or(0)
                            .max(self.started_at_ms);
                        if now_epoch_ms() - since >= (sec * 1000.0) as i64 {
                            return (true, format!("{match_str}: stale"));
                        }
                    }
                    return (false, String::new());
                }
                if let Some(item) = self.push.get(match_str)
                    && data_is_on(&item.data)
                {
                    let detail = item
                        .data
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| item.data.to_string());
                    return (true, detail);
                }
                (false, String::new())
            }
            _ => (false, String::new()),
        }
    }

    fn do_action(&self, r: &RuleConfig, detail: &str) {
        match r.then.as_str() {
            "goto" => {
                if let Some(ref page) = r.page
                    && !page.trim().is_empty()
                {
                    let name = if r.name.is_empty() {
                        Value::Null
                    } else {
                        Value::String(r.name.clone())
                    };
                    self.push.emit(
                        "goto",
                        Some(json!({
                            "page": page,
                            "rule": r.id,
                            "hold": r.while_active,
                            "name": name,
                            "detail": detail,
                            "priority": r.priority,
                            "countdown": r.countdown_sec,
                        })),
                    );
                }
            }
            "notify" => {
                let title = if r.name.is_empty() {
                    "PhoneBox".to_string()
                } else {
                    r.name.clone()
                };
                let text = match r.text.as_deref() {
                    Some(t) if !t.trim().is_empty() => t.replace("{detail}", detail),
                    _ => detail.to_string(),
                };
                let level = r.level.as_deref().unwrap_or("info");
                let wake = matches!(level, "warn" | "error");
                let sound = if r.sound {
                    Value::Bool(true)
                } else {
                    Value::Null
                };
                self.push.emit(
                    "notify",
                    Some(json!({
                        "title": title,
                        "text": text,
                        "level": level,
                        "wake": wake,
                        "sound": sound,
                    })),
                );
            }
            "push" => {
                if let Some(ref key) = r.key
                    && pb_push::valid_key(key)
                {
                    let val_str = r
                        .push_value
                        .as_deref()
                        .unwrap_or("true")
                        .replace("{detail}", detail);
                    let parsed =
                        serde_json::from_str::<Value>(&val_str).unwrap_or(Value::String(val_str));
                    let _ = self.push.set(key, parsed, None);
                }
            }
            "shortcut" => {
                if let Some(ref sc_id) = r.shortcut
                    && !sc_id.trim().is_empty()
                {
                    let (cfg, _) = self.config.get_cached();
                    if r.while_active
                        && let Some(sc) = load_shortcuts(&cfg).into_iter().find(|s| s.id == *sc_id)
                        && (sc.toggle || sc.cmd == "builtin:mute")
                        && self.shortcuts.state(&sc, &self.push, &self.audio) == Some(true)
                    {
                        return;
                    }
                    let runners = Arc::clone(&self.shortcuts);
                    let push = Arc::clone(&self.push);
                    let audio = Arc::clone(&self.audio);
                    let sc_id = sc_id.clone();
                    if let Ok(handle) = tokio::runtime::Handle::try_current() {
                        handle.spawn_blocking(move || {
                            let _ = runners.run(&cfg, &sc_id, &push, &audio, false, None);
                        });
                    } else {
                        let _ = runners.run(&cfg, &sc_id, &push, &audio, false, None);
                    }
                }
            }
            "night" => {}
            _ => {}
        }
    }

    fn undo_action(&self, r: &RuleConfig) {
        match r.then.as_str() {
            "goto" => {
                self.push.emit("back", Some(json!({ "rule": r.id })));
            }
            "push" => {
                if let Some(ref key) = r.key
                    && !key.trim().is_empty()
                {
                    let _ = self.push.remove(key);
                }
            }
            "shortcut" => {
                if let Some(ref sc_id) = r.shortcut {
                    let (cfg, _) = self.config.get_cached();
                    if let Some(sc) = load_shortcuts(&cfg).into_iter().find(|s| s.id == *sc_id)
                        && (sc.toggle || sc.cmd == "builtin:mute")
                        && self.shortcuts.state(&sc, &self.push, &self.audio) == Some(true)
                    {
                        let runners = Arc::clone(&self.shortcuts);
                        let push = Arc::clone(&self.push);
                        let audio = Arc::clone(&self.audio);
                        let sc_id = sc_id.clone();
                        if let Ok(handle) = tokio::runtime::Handle::try_current() {
                            handle.spawn_blocking(move || {
                                let _ = runners.run(&cfg, &sc_id, &push, &audio, false, None);
                            });
                        } else {
                            let _ = runners.run(&cfg, &sc_id, &push, &audio, false, None);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_and_resume_window() {
        let tmp_cfg =
            std::env::temp_dir().join(format!("pb-rules-cfg-{}.json", std::process::id()));
        let tmp_data =
            std::env::temp_dir().join(format!("pb-rules-data-{}.json", std::process::id()));
        std::fs::write(&tmp_cfg, r#"{"ping":{"host":""}}"#).unwrap();
        let config = Arc::new(pb_config::ConfigStore::new(tmp_cfg.clone()));
        let push = pb_push::PushStore::new(tmp_data.clone());
        let engine = RuleEngine::new(RuleDeps {
            sessions: pb_ai::sessions::SessionMonitor::new(config.clone()),
            quotas: pb_ai::quotas::QuotaMonitor::new(),
            system: pb_sys::monitor::SystemMonitor::new(config.clone()),
            media: MediaMonitor::new(),
            privacy: PrivacyMonitor::new(config.clone()),
            ping: PingMonitor::new(config.clone()),
            audio: AudioControl::new(),
            shortcuts: ShortcutRunner::new(),
            config,
            push,
        });
        assert!(engine.active().is_empty());
        assert!(engine.paused_until().is_none());
        engine.pause(15);
        assert!(engine.paused_until().is_some());
        engine.pause(0);
        assert!(engine.paused_until().is_none());
        let _ = std::fs::remove_file(tmp_cfg);
        let _ = std::fs::remove_file(tmp_data);
    }
}
