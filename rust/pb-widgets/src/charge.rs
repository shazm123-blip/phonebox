//! Battery Charge Guard (`ChargeGuard.cs`).
//! Protects docked phone batteries by switching a Home Assistant plug or running shortcuts
//! between `min` and `max` percent, with 10-minute lost-phone fail-safe recovery.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pb_config::ConfigStore;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, watch};

use crate::ha::{HomeAssistant, read_ha_config};

const STARTUP_DELAY: Duration = Duration::from_secs(5);
const CHECK_EVERY: Duration = Duration::from_secs(30);
const RETRY_MS: i64 = 600_000;
const SILENT_MS: i64 = 600_000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneBatteryReport {
    pub level: i32,
    pub plugged: bool,
    pub temp: Option<f64>,
    pub at: i64,
    pub source: Option<String>,
    pub usb: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChargeConfig {
    pub enabled: bool,
    pub min: i32,
    pub max: i32,
    pub method: String, // "ha" | "shortcuts"
    pub entity: Option<String>,
    pub on_shortcut: Option<String>,
    pub off_shortcut: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HaTarget {
    entity: String,
    url: String,
    token: Option<String>,
}

impl HaTarget {
    fn same_supply(&self, other: &HaTarget) -> bool {
        self.entity == other.entity && self.url == other.url
    }

    fn recovery_target(&self, current: Option<&HaTarget>) -> HaTarget {
        let token = match current {
            Some(cur) if cur.url == self.url && cur.token.is_some() => cur.token.clone(),
            _ => self.token.clone(),
        };
        HaTarget {
            entity: self.entity.clone(),
            url: self.url.clone(),
            token,
        }
    }
}

struct GuardState {
    phone_id: Option<String>,
    report: Option<PhoneBatteryReport>,
    last_action: Option<String>, // "on" | "off"
    last_at: i64,
    error: Option<String>,
    off_ha: Option<HaTarget>,
}

pub type ShortcutExecFn = Arc<dyn Fn(&str) -> (bool, Option<String>) + Send + Sync>;

pub struct ChargeGuard {
    cfg: Arc<ConfigStore>,
    ha: Arc<HomeAssistant>,
    run_shortcut: ShortcutExecFn,
    state: Mutex<GuardState>,
    switch_gate: AsyncMutex<()>,
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn read_charge_config(cfg: &serde_json::Map<String, Value>) -> ChargeConfig {
    let obj = cfg.get("charge").and_then(Value::as_object);
    let enabled = obj.and_then(|o| o.get("enabled")).and_then(Value::as_bool) == Some(true);
    let min = obj
        .and_then(|o| o.get("min"))
        .and_then(Value::as_i64)
        .unwrap_or(50)
        .clamp(5, 95) as i32;
    let max = obj
        .and_then(|o| o.get("max"))
        .and_then(Value::as_i64)
        .unwrap_or(80)
        .clamp((min + 5) as i64, 100) as i32;
    let method = match obj.and_then(|o| o.get("method")).and_then(Value::as_str) {
        Some("shortcuts") => "shortcuts".to_string(),
        _ => "ha".to_string(),
    };
    let clean_opt = |k: &str| {
        obj.and_then(|o| o.get(k))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    ChargeConfig {
        enabled,
        min,
        max,
        method,
        entity: clean_opt("entity"),
        on_shortcut: clean_opt("onShortcut"),
        off_shortcut: clean_opt("offShortcut"),
    }
}

/// Pure decision function (`ChargeGuard.Decide`).
pub fn decide(
    c: &ChargeConfig,
    r: Option<&PhoneBatteryReport>,
    now: i64,
    last: Option<&str>,
    last_at: i64,
) -> Option<&'static str> {
    let Some(rep) = r else {
        return if last == Some("off") {
            Some("on")
        } else {
            None
        };
    };
    if now - rep.at < 0 || now - rep.at > SILENT_MS {
        return if last == Some("off") {
            Some("on")
        } else {
            None
        };
    }
    let retry = now - last_at > RETRY_MS;
    if rep.level >= c.max && rep.plugged && (last != Some("off") || retry) {
        return Some("off");
    }
    if rep.level <= c.min && !rep.plugged && (last != Some("on") || retry) {
        return Some("on");
    }
    None
}

impl ChargeGuard {
    pub fn new(
        cfg: Arc<ConfigStore>,
        ha: Arc<HomeAssistant>,
        run_shortcut: ShortcutExecFn,
    ) -> Self {
        Self {
            cfg,
            ha,
            run_shortcut,
            state: Mutex::new(GuardState {
                phone_id: None,
                report: None,
                last_action: None,
                last_at: 0,
                error: None,
                off_ha: None,
            }),
            switch_gate: AsyncMutex::new(()),
        }
    }

    pub fn record_battery(&self, phone_id: &str, report: PhoneBatteryReport) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.phone_id = Some(phone_id.to_string());
        g.report = Some(report);
    }

    pub fn clear_battery_for(&self, phone_id: &str) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if g.phone_id.as_deref() == Some(phone_id) {
            g.phone_id = None;
            g.report = None;
        }
    }

    /// `GET /api/charge` (local-only, `Program.cs`).
    pub fn status_json(&self) -> Value {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        json!({
            "phone": g.report,
            "power": g.last_action,
            "switchedAt": if g.last_at == 0 { Value::Null } else { json!(g.last_at) },
            "error": g.error,
        })
    }

    /// `POST /api/charge/test?action=on|off` (local-only).
    pub async fn test_switch(&self, action: &str) -> Result<(), String> {
        if action != "on" && action != "off" {
            return Err("unknown action".to_string());
        }
        let (snap_live, _) = self.cfg.get_cached();
        let req_c = read_charge_config(&snap_live);
        let (req_url, _) = read_ha_config(&snap_live);

        let _gate = self.switch_gate.lock().await;
        let (cur_live, _) = self.cfg.get_cached();
        let cur_c = read_charge_config(&cur_live);
        let (cur_url, cur_tok) = read_ha_config(&cur_live);
        if cur_c.method != req_c.method
            || cur_c.entity != req_c.entity
            || cur_c.on_shortcut != req_c.on_shortcut
            || cur_c.off_shortcut != req_c.off_shortcut
            || (cur_c.method != "shortcuts" && cur_url != req_url)
        {
            return Err("the power settings changed; test the new supply again".to_string());
        }

        let target = make_ha_target(&cur_c, cur_url, cur_tok);
        let owner = {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.off_ha.clone()
        };
        if action == "off"
            && let Some(ref own) = owner
            && (cur_c.method == "shortcuts" || target.as_ref().is_none_or(|t| !own.same_supply(t)))
        {
            let rec = own.recovery_target(target.as_ref());
            if let Some(err) = self.switch_ha_core("on", &rec).await {
                return Err(err);
            }
        }

        match self.switch_core(&cur_c, action, target.as_ref()).await {
            None => Ok(()),
            Some(err) => Err(err),
        }
    }

    async fn switch_ha_core(&self, action: &str, target: &HaTarget) -> Option<String> {
        let on = action == "on";
        let out = self
            .ha
            .switch_entity(
                &target.entity,
                on,
                Some(target.url.as_str()),
                target.token.as_deref(),
            )
            .await;
        self.apply_switch_result(action, Some(target), out.submitted, out.error.clone());
        out.error
    }

    async fn switch_core(
        &self,
        c: &ChargeConfig,
        action: &str,
        target: Option<&HaTarget>,
    ) -> Option<String> {
        if c.method == "shortcuts" {
            let sid = if action == "on" {
                c.on_shortcut.as_deref()
            } else {
                c.off_shortcut.as_deref()
            };
            let Some(id) = sid.filter(|s| !s.is_empty()) else {
                let err = format!("no shortcut set for power {action}");
                self.apply_switch_result(action, None, false, Some(err.clone()));
                return Some(err);
            };
            let exec = Arc::clone(&self.run_shortcut);
            let id_s = id.to_string();
            let (submitted, err) = tokio::task::spawn_blocking(move || exec(&id_s))
                .await
                .unwrap_or((false, Some("shortcut failed".to_string())));
            self.apply_switch_result(action, None, submitted, err.clone());
            return err;
        }

        let on = action == "on";
        let entity = c.entity.as_deref().unwrap_or("");
        let (url_opt, tok_opt) = match target {
            Some(t) => (Some(t.url.as_str()), t.token.as_deref()),
            None => (None, None),
        };
        let out = self.ha.switch_entity(entity, on, url_opt, tok_opt).await;
        self.apply_switch_result(action, target, out.submitted, out.error.clone());
        out.error
    }

    fn apply_switch_result(
        &self,
        action: &str,
        target: Option<&HaTarget>,
        submitted: bool,
        error: Option<String>,
    ) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if action == "off" && submitted {
            if let Some(t) = target {
                g.off_ha = Some(t.clone());
            }
        } else if action == "on"
            && error.is_none()
            && let (Some(own), Some(t)) = (g.off_ha.as_ref(), target)
            && own.same_supply(t)
        {
            g.off_ha = None;
        }
        if error.is_none() || (action == "off" && submitted) {
            g.last_action = Some(action.to_string());
        }
        g.last_at = now_epoch_ms();
        g.error = error;
    }

    pub async fn check_once(&self) {
        let _gate = self.switch_gate.lock().await;
        let (live, _) = self.cfg.get_cached();
        let c = read_charge_config(&live);
        let (ha_url, ha_tok) = read_ha_config(&live);
        let target = make_ha_target(&c, ha_url, ha_tok);

        let (owner, last, last_at, report) = {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (
                g.off_ha.clone(),
                g.last_action.clone(),
                g.last_at,
                g.report.clone(),
            )
        };

        // 1) Restore previously switched-off HA supply if config changed, disabled, or token removed
        if let Some(ref own) = owner {
            let same = target.as_ref().is_some_and(|t| own.same_supply(t));
            let token_removed =
                own.token.is_some() && target.as_ref().is_none_or(|t| t.token.is_none());
            if !c.enabled || c.method == "shortcuts" || !same || token_removed {
                let rec = own.recovery_target(target.as_ref());
                let err = self.switch_ha_core("on", &rec).await;
                if err.is_none() && (c.method == "shortcuts" || !same) {
                    let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    g.last_action = None;
                    g.last_at = 0;
                }
                return;
            }
        }

        // 2) Disabled -> restore power if currently off
        if !c.enabled {
            if last.as_deref() == Some("off") {
                let _ = self.switch_core(&c, "on", target.as_ref()).await;
            }
            return;
        }

        // 3) Evaluate battery threshold / fail-safe decision
        let effective_last = if owner
            .as_ref()
            .zip(target.as_ref())
            .is_some_and(|(o, t)| o.same_supply(t))
        {
            Some("off")
        } else {
            last.as_deref()
        };
        if let Some(action) = decide(&c, report.as_ref(), now_epoch_ms(), effective_last, last_at) {
            let _ = self.switch_core(&c, action, target.as_ref()).await;
        }
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let mut cfg_wake = crate::ConfigWake::new(Arc::clone(&me.cfg));
            let mut started = false;
            loop {
                if *shutdown.borrow() {
                    break;
                }
                cfg_wake.mark();
                let active = {
                    let (live, _) = me.cfg.get_cached();
                    let c = read_charge_config(&live);
                    if c.enabled {
                        true
                    } else {
                        let g = me.state.lock().unwrap_or_else(|e| e.into_inner());
                        g.off_ha.is_some() || g.last_action.as_deref() == Some("off")
                    }
                };
                if !active {
                    if !cfg_wake.wait(&mut shutdown).await {
                        break;
                    }
                    continue;
                }
                if !started {
                    started = true;
                    if !cfg_wake
                        .sleep_or_changed(STARTUP_DELAY, &mut shutdown)
                        .await
                    {
                        break;
                    }
                }
                me.check_once().await;
                if !cfg_wake.sleep_or_changed(CHECK_EVERY, &mut shutdown).await {
                    break;
                }
            }
        });
    }
}

fn make_ha_target(
    c: &ChargeConfig,
    ha_url: Option<String>,
    ha_tok: Option<String>,
) -> Option<HaTarget> {
    if c.method == "shortcuts" {
        return None;
    }
    Some(HaTarget {
        entity: c.entity.clone().unwrap_or_default(),
        url: ha_url.unwrap_or_default(),
        token: ha_tok,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charge_guard_decide_enforces_hysteresis_retry_and_silent_failsafe() {
        let c = ChargeConfig {
            enabled: true,
            min: 40,
            max: 80,
            method: "ha".to_string(),
            entity: Some("switch.phone".to_string()),
            on_shortcut: None,
            off_shortcut: None,
        };
        let now = 2_000_000i64;
        let full_plugged = PhoneBatteryReport {
            level: 82,
            plugged: true,
            temp: Some(30.0),
            at: now - 5_000,
            source: Some("usb".to_string()),
            usb: None,
        };
        assert_eq!(decide(&c, Some(&full_plugged), now, None, 0), Some("off"));
        assert_eq!(
            decide(&c, Some(&full_plugged), now, Some("off"), now - 10_000),
            None
        );
        // Retry after > 10 minutes if still plugged
        assert_eq!(
            decide(
                &c,
                Some(&full_plugged),
                now,
                Some("off"),
                now - RETRY_MS - 1
            ),
            Some("off")
        );

        let low_unplugged = PhoneBatteryReport {
            level: 39,
            plugged: false,
            temp: None,
            at: now - 5_000,
            source: None,
            usb: None,
        };
        assert_eq!(
            decide(&c, Some(&low_unplugged), now, Some("off"), now - 10_000),
            Some("on")
        );

        // Lost phone (>10 min silent) turns power back ON if it was OFF
        let stale = PhoneBatteryReport {
            level: 85,
            plugged: true,
            temp: None,
            at: now - SILENT_MS - 1,
            source: None,
            usb: None,
        };
        assert_eq!(
            decide(&c, Some(&stale), now, Some("off"), now - 10_000),
            Some("on")
        );
        assert_eq!(
            decide(&c, Some(&stale), now, Some("on"), now - 10_000),
            None
        );
        assert_eq!(decide(&c, None, now, Some("off"), now - 10_000), Some("on"));
    }
}
