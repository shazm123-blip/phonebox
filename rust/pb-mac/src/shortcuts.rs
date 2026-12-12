//! Shortcut execution, macros (`MacroFlow`), toggle/cycle state tracking, and `{value}` validation.
//!
//! Direct port of `Shortcuts.cs`, `MacroFlow.cs`, and `ShortcutValues.cs` for macOS.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::audio::AudioControl;
use crate::input::{ACCESSIBILITY_HINT, send_keys, type_text};
use crate::util::{is_executable, is_process_running, monotonic_ms, which};

pub const VALUE_PLACEHOLDER: &str = "{value}";
pub const RATE_PER_SECOND: usize = 4;

#[derive(Debug, Clone)]
pub struct ShortcutDef {
    pub id: String,
    pub label: String,
    pub cmd: String,
    pub args: Option<String>,
    pub cwd: Option<String>,
    pub toggle: bool,
    pub off_cmd: Option<String>,
    pub off_args: Option<String>,
    pub state_key: Option<String>,
    pub long_press: Option<String>,
    pub steps: Vec<String>,
    pub cycle: Vec<String>,
    pub value_range: Option<(f64, f64, f64)>,
}

impl ShortcutDef {
    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let id = obj.get("id")?.as_str()?.to_string();
        Self::from_object(id, obj)
    }

    /// Parses an ad-hoc shortcut from `POST /api/shortcuts/test` where `id` may be omitted.
    pub fn from_test_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("test")
            .to_string();
        Self::from_object(id, obj)
    }

    fn from_object(id: String, obj: &Map<String, Value>) -> Option<Self> {
        let label = obj
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .to_string();
        let cmd = obj
            .get("cmd")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let args = obj.get("args").and_then(Value::as_str).map(str::to_string);
        let cwd = obj.get("cwd").and_then(Value::as_str).map(str::to_string);
        let toggle = obj.get("toggle").and_then(Value::as_bool).unwrap_or(false);
        let off_cmd = obj
            .get("offCmd")
            .and_then(Value::as_str)
            .map(str::to_string);
        let off_args = obj
            .get("offArgs")
            .and_then(Value::as_str)
            .map(str::to_string);
        let state_key = obj
            .get("stateKey")
            .and_then(Value::as_str)
            .map(str::to_string);
        let long_press = obj
            .get("longPress")
            .and_then(Value::as_str)
            .map(str::to_string);
        let steps = obj
            .get("steps")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let cycle = obj
            .get("cycle")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let value_range = obj.get("value").and_then(Value::as_object).map(|vo| {
            let min = vo.get("min").and_then(Value::as_f64).unwrap_or(0.0);
            let max = vo.get("max").and_then(Value::as_f64).unwrap_or(100.0);
            let step = vo.get("step").and_then(Value::as_f64).unwrap_or(1.0);
            let (lo, hi) = if max < min { (max, min) } else { (min, max) };
            (
                lo,
                hi,
                if step > 0.0 && step.is_finite() {
                    step
                } else {
                    1.0
                },
            )
        });
        Some(Self {
            id,
            label,
            cmd,
            args,
            cwd,
            toggle,
            off_cmd,
            off_args,
            state_key,
            long_press,
            steps,
            cycle,
            value_range,
        })
    }

    pub fn can_take_value(&self) -> bool {
        !self.toggle
            && !self.cmd.trim().is_empty()
            && !self
                .cmd
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("builtin:")
    }
}

pub fn load_shortcuts(cfg: &Map<String, Value>) -> Vec<ShortcutDef> {
    cfg.get("shortcuts")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(ShortcutDef::from_json).collect())
        .unwrap_or_default()
}

pub fn expand_home(s: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    if home.is_empty() {
        return s.to_string();
    }
    if s == "~" {
        return home;
    }
    if let Some(rest) = s.strip_prefix("~/") {
        return format!("{home}/{rest}");
    }
    s.replace(" ~/", &format!(" {home}/"))
}

pub fn is_address(cmd: &str) -> bool {
    let bytes = cmd.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() {
        return false;
    }
    if cmd.to_ascii_lowercase().starts_with("file:") {
        return false;
    }
    if let Some(colon) = cmd.find(':') {
        return colon >= 2
            && bytes[1..colon]
                .iter()
                .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'));
    }
    false
}

/// Checks whether a shortcut's command points to a runnable binary on macOS (`ShortcutValues.Program`).
pub fn resolve_program(cmd: &str, cwd: Option<&str>) -> Option<String> {
    let c = expand_home(cmd);
    if c.trim().is_empty() || is_address(&c) {
        return None;
    }
    let has_dir = c.contains('/');
    let candidate = if has_dir && !Path::new(&c).is_absolute() {
        if let Some(dir) = cwd.filter(|d| !d.is_empty()) {
            Path::new(&expand_home(dir)).join(&c)
        } else {
            Path::new(&c).to_path_buf()
        }
    } else if has_dir {
        Path::new(&c).to_path_buf()
    } else {
        return which(&c);
    };
    if candidate.is_file() && is_executable(&candidate) {
        Some(
            std::fs::canonicalize(&candidate)
                .unwrap_or(candidate)
                .to_string_lossy()
                .into_owned(),
        )
    } else {
        None
    }
}

fn format_clean_f64(n: f64) -> String {
    if n == 0.0 {
        return "0".to_string();
    }
    let s = format!("{n:.6}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" || trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Validates a `?value=` parameter against a shortcut's configured range (`ShortcutValues.Check`).
pub fn check_value(sc: &ShortcutDef, raw: &str) -> Result<String, String> {
    let Some((min, max, step)) = sc.value_range else {
        return Err("This shortcut takes no value. Only a key that starts a program or opens an address, with a value range in its settings, takes one.".to_string());
    };
    if !sc.can_take_value() {
        return Err("This shortcut takes no value. Only a key that starts a program or opens an address, with a value range in its settings, takes one.".to_string());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 28 {
        return Err("The value must be a plain number, such as 37 or -2.5.".to_string());
    }
    let mut chars = trimmed.chars().peekable();
    if chars.peek() == Some(&'-') {
        chars.next();
    }
    let mut digits = 0usize;
    let mut dots = 0usize;
    for ch in chars {
        if ch.is_ascii_digit() {
            digits += 1;
        } else if ch == '.' && dots == 0 {
            dots += 1;
        } else {
            return Err("The value must be a plain number, such as 37 or -2.5.".to_string());
        }
    }
    if digits == 0 {
        return Err("The value must be a plain number, such as 37 or -2.5.".to_string());
    }
    let n: f64 = trimmed
        .parse()
        .map_err(|_| "The value must be a plain number, such as 37 or -2.5.".to_string())?;
    if !n.is_finite() || n < min || n > max {
        return Err(format!(
            "The value must be from {} to {}.",
            format_clean_f64(min),
            format_clean_f64(max)
        ));
    }
    let steps = (n - min) / step;
    if (steps - steps.round()).abs() > 1e-6 {
        return Err(format!(
            "The value must be {} plus a multiple of {}.",
            format_clean_f64(min),
            format_clean_f64(step)
        ));
    }
    Ok(format_clean_f64(n))
}

/// Evaluates whether a pushed JSON value counts as "on" (`Shortcuts.PushIsOn`).
pub fn push_is_on(push: &pb_push::PushStore, key_expr: &str) -> bool {
    let (key, want) = match key_expr.split_once('=') {
        Some((k, w)) => (k.trim(), Some(w.trim())),
        None => (key_expr.trim(), None),
    };
    let Some(item) = push.get(key) else {
        return false;
    };
    let mut d = &item.data;
    if let Some(inner) = d.as_object().and_then(|o| o.get("value")) {
        d = inner;
    }
    if let Some(w) = want {
        return match d {
            Value::String(s) => s.trim().eq_ignore_ascii_case(w),
            Value::Number(n) => w
                .parse::<f64>()
                .ok()
                .zip(n.as_f64())
                .is_some_and(|(a, b)| (a - b).abs() < 1e-9),
            Value::Bool(b) => {
                (*b && w.eq_ignore_ascii_case("true")) || (!*b && w.eq_ignore_ascii_case("false"))
            }
            _ => false,
        };
    }
    data_is_on(d)
}

pub fn data_is_on(d: &Value) -> bool {
    let v = d.as_object().and_then(|o| o.get("value")).unwrap_or(d);
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => {
            !s.is_empty()
                && !matches!(
                    s.to_ascii_lowercase().as_str(),
                    "0" | "false" | "off" | "no"
                )
        }
        _ => false,
    }
}

#[derive(Debug, Clone)]
struct CycleState {
    list: String,
    cursor: i32,
    retry: Option<usize>,
    shown: Option<usize>,
}

type ClipboardIo = Arc<dyn Fn(ClipboardOp) -> Result<String, String> + Send + Sync>;

/// Manages shortcut toggle states, cycle cursors, rate-limiting, and execution.
pub struct ShortcutRunner {
    remembered: Mutex<HashMap<String, bool>>,
    cycles: Mutex<HashMap<String, CycleState>>,
    rate_gate: Mutex<HashMap<String, VecDeque<i64>>>,
    clipboard_io: Mutex<Option<ClipboardIo>>,
}

#[derive(Debug, Clone)]
pub enum ClipboardOp {
    Get,
    Set(String),
}

impl ShortcutRunner {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            remembered: Mutex::new(HashMap::new()),
            cycles: Mutex::new(HashMap::new()),
            rate_gate: Mutex::new(HashMap::new()),
            clipboard_io: Mutex::new(None),
        })
    }

    pub fn set_clipboard_io(&self, io: ClipboardIo) {
        if let Ok(mut slot) = self.clipboard_io.lock() {
            *slot = Some(io);
        }
    }

    fn clip_get(&self) -> String {
        if let Ok(slot) = self.clipboard_io.lock()
            && let Some(cb) = slot.as_ref()
            && let Ok(s) = cb(ClipboardOp::Get)
        {
            return s;
        }
        String::new()
    }

    fn clip_set(&self, text: String) {
        if let Ok(slot) = self.clipboard_io.lock()
            && let Some(cb) = slot.as_ref()
        {
            let _ = cb(ClipboardOp::Set(text));
        }
    }

    pub fn try_take_value_slot(&self, id: &str) -> bool {
        let mut map = self.rate_gate.lock().unwrap_or_else(|e| e.into_inner());
        let now = monotonic_ms();
        if map.len() > 32 {
            map.retain(|_, q| q.back().is_some_and(|&t| now - t < 1000));
        }
        let q = map.entry(id.to_string()).or_default();
        while q.front().is_some_and(|&t| now - t >= 1000) {
            q.pop_front();
        }
        if q.len() >= RATE_PER_SECOND {
            return false;
        }
        q.push_back(now);
        true
    }

    pub fn state(
        &self,
        sc: &ShortcutDef,
        push: &pb_push::PushStore,
        audio: &Arc<AudioControl>,
    ) -> Option<bool> {
        if sc.cmd == "builtin:mute" && sc.state_key.is_none() {
            return audio.snapshot().map(|a| a.muted);
        }
        if sc.cmd == "builtin:phone-mic" && sc.state_key.is_none() {
            return Some(false);
        }
        if let Some(ref sk) = sc.state_key {
            return Some(push_is_on(push, sk));
        }
        let rem = self.remembered.lock().unwrap_or_else(|e| e.into_inner());
        Some(rem.get(&sc.id).copied().unwrap_or(false))
    }

    /// Returns on/off states of toggle shortcuts using an already-sampled audio snapshot so `/api/state`
    /// stays atomic between `audio` and `toggles`.
    pub fn states_with_audio(
        &self,
        cfg: &Map<String, Value>,
        push: &pb_push::PushStore,
        audio_snap: Option<crate::audio::AudioSnapshot>,
    ) -> Option<HashMap<String, bool>> {
        let arr = cfg.get("shortcuts").and_then(Value::as_array)?;
        if arr.is_empty() {
            return None;
        }
        let mut rem_guard = None;
        let mut map: Option<HashMap<String, bool>> = None;
        for entry in arr {
            let Some(obj) = entry.as_object() else {
                continue;
            };
            let Some(id) = obj.get("id").and_then(Value::as_str) else {
                continue;
            };
            let cmd = obj.get("cmd").and_then(Value::as_str).unwrap_or("");
            let toggle = obj.get("toggle").and_then(Value::as_bool).unwrap_or(false);
            if !(toggle || cmd == "builtin:mute" || cmd == "builtin:phone-mic") {
                continue;
            }
            let state_key = obj.get("stateKey").and_then(Value::as_str);
            let on = if cmd == "builtin:mute" && state_key.is_none() {
                audio_snap.map(|a| a.muted)
            } else if cmd == "builtin:phone-mic" && state_key.is_none() {
                Some(false)
            } else if let Some(sk) = state_key {
                Some(push_is_on(push, sk))
            } else {
                let rem = rem_guard.get_or_insert_with(|| {
                    self.remembered.lock().unwrap_or_else(|e| e.into_inner())
                });
                Some(rem.get(id).copied().unwrap_or(false))
            };
            if let Some(val) = on {
                map.get_or_insert_with(HashMap::new)
                    .insert(id.to_string(), val);
            }
        }
        map
    }

    /// Returns on/off states of toggle shortcuts, or `None` when empty (matching `api-state-get.body` `toggles: null`).
    pub fn states(
        &self,
        cfg: &Map<String, Value>,
        push: &pb_push::PushStore,
        audio: &Arc<AudioControl>,
    ) -> Option<HashMap<String, bool>> {
        self.states_with_audio(cfg, push, audio.snapshot())
    }

    /// Returns cycle states for `builtin:cycle` shortcuts, or `None` when none have run yet.
    pub fn cycle_states(&self, cfg: &Map<String, Value>) -> Option<HashMap<String, String>> {
        let cycles = self.cycles.lock().unwrap_or_else(|e| e.into_inner());
        if cycles.is_empty() {
            return None;
        }
        let arr = cfg.get("shortcuts").and_then(Value::as_array)?;
        let mut map: Option<HashMap<String, String>> = None;
        for entry in arr {
            let Some(obj) = entry.as_object() else {
                continue;
            };
            let Some(id) = obj.get("id").and_then(Value::as_str) else {
                continue;
            };
            if obj.get("cmd").and_then(Value::as_str) != Some("builtin:cycle") {
                continue;
            }
            let Some(st) = cycles.get(id) else {
                continue;
            };
            let Some(at) = st.shown else {
                continue;
            };
            let Some(cycle_arr) = obj.get("cycle").and_then(Value::as_array) else {
                continue;
            };
            // Verify cycle target sequence matches without allocating full `ShortcutDef`s.
            let mut matched = true;
            let mut rest = st.list.as_str();
            let mut target_at: Option<&str> = None;
            for (idx, item) in cycle_arr.iter().filter_map(Value::as_str).enumerate() {
                if idx > 0 {
                    let Some(after_nl) = rest.strip_prefix('\n') else {
                        matched = false;
                        break;
                    };
                    rest = after_nl;
                }
                let Some(after_item) = rest.strip_prefix(item) else {
                    matched = false;
                    break;
                };
                rest = after_item;
                if idx == at {
                    target_at = Some(item);
                }
            }
            if matched
                && rest.is_empty()
                && let Some(target_id) = target_at
            {
                map.get_or_insert_with(HashMap::new)
                    .insert(id.to_string(), target_id.to_string());
            }
        }
        map
    }

    pub fn run(
        &self,
        cfg: &Map<String, Value>,
        id: &str,
        push: &pb_push::PushStore,
        audio: &Arc<AudioControl>,
        hold: bool,
        value: Option<&str>,
    ) -> Result<(), String> {
        let list = load_shortcuts(cfg);
        let mut sc = list
            .iter()
            .find(|s| s.id == id)
            .cloned()
            .ok_or_else(|| format!("no such shortcut: {id}"))?;
        if hold {
            let lp = sc
                .long_press
                .as_deref()
                .ok_or_else(|| format!("shortcut {id} has no long press"))?;
            sc = list
                .iter()
                .find(|s| s.id == lp)
                .cloned()
                .ok_or_else(|| format!("shortcut {id} has no long press"))?;
            if value.is_some() {
                return Err("a long press takes no value".to_string());
            }
        }
        self.run_core(&list, &sc, push, audio, 0, value)
    }

    /// Runs an ad-hoc shortcut payload from Settings `POST /api/shortcuts/test`.
    pub fn execute_test(
        &self,
        cfg: &Map<String, Value>,
        sc: &ShortcutDef,
        push: &pb_push::PushStore,
        audio: &Arc<AudioControl>,
    ) -> Result<(), String> {
        let list = load_shortcuts(cfg);
        self.run_core(&list, sc, push, audio, 0, None)
    }

    fn run_core(
        &self,
        all: &[ShortcutDef],
        sc: &ShortcutDef,
        push: &pb_push::PushStore,
        audio: &Arc<AudioControl>,
        depth: usize,
        value: Option<&str>,
    ) -> Result<(), String> {
        if !sc.toggle {
            return self.execute(all, sc, push, audio, depth, value);
        }
        if value.is_some() {
            return Err("an on / off key takes no value".to_string());
        }
        let on = self.state(sc, push, audio).unwrap_or(false);
        let target = if on && (sc.off_cmd.is_some() || sc.off_args.is_some()) {
            let mut off = sc.clone();
            if let Some(ref oc) = sc.off_cmd {
                off.cmd = oc.clone();
                off.steps.clear();
            }
            off.args = sc.off_args.clone();
            off
        } else {
            sc.clone()
        };
        let res = self.execute(all, &target, push, audio, depth, None);
        if res.is_ok()
            && sc.state_key.is_none()
            && sc.cmd != "builtin:mute"
            && sc.cmd != "builtin:phone-mic"
        {
            self.remembered
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(sc.id.clone(), !on);
        }
        res
    }

    fn run_cycle(
        &self,
        all: &[ShortcutDef],
        sc: &ShortcutDef,
        push: &pb_push::PushStore,
        audio: &Arc<AudioControl>,
        depth: usize,
    ) -> Result<(), String> {
        if depth > 3 {
            return Err("keys call each other too deeply".to_string());
        }
        if sc.cycle.is_empty() {
            return Ok(());
        }
        let list = sc.cycle.join("\n");
        let slot = {
            let mut map = self.cycles.lock().unwrap_or_else(|e| e.into_inner());
            let entry = map.entry(sc.id.clone()).or_insert_with(|| CycleState {
                list: list.clone(),
                cursor: -1,
                retry: None,
                shown: None,
            });
            if entry.list != list {
                *entry = CycleState {
                    list: list.clone(),
                    cursor: -1,
                    retry: None,
                    shown: None,
                };
            }
            let s = entry
                .retry
                .unwrap_or(((entry.cursor + 1) as usize) % sc.cycle.len())
                % sc.cycle.len();
            entry.retry = None;
            entry.cursor = s as i32;
            s
        };
        let target_id = &sc.cycle[slot];
        let res = match all.iter().find(|s| &s.id == target_id) {
            Some(target) => self.run_core(all, target, push, audio, depth + 1, None),
            None => Err(format!("no such shortcut: {target_id}")),
        };
        let mut map = self.cycles.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = map.get_mut(&sc.id)
            && st.list == list
        {
            if res.is_ok() {
                st.shown = Some(slot);
            } else if st.retry.is_none() {
                st.retry = Some(slot);
            }
        }
        res
    }

    fn with_clipboard(&self, text: &str) -> String {
        if !text.contains("{clipboard}") {
            return text.to_string();
        }
        let mut clip = self.clip_get();
        if clip.chars().count() > 10_000 {
            clip = clip.chars().take(10_000).collect();
        }
        text.replace("{clipboard}", &clip)
    }

    fn evaluate_macro_cond(
        &self,
        cond: &str,
        all: &[ShortcutDef],
        push: &pb_push::PushStore,
        audio: &Arc<AudioControl>,
    ) -> Result<bool, String> {
        let mut text = cond.trim();
        let negate = if let Some(rest) = text.strip_prefix('!') {
            text = rest.trim();
            true
        } else {
            false
        };
        let (name, arg) = match text.split_once(':') {
            Some((n, a)) => (n.trim().to_ascii_lowercase(), a.trim()),
            None => (text.to_ascii_lowercase(), ""),
        };
        let holds = match name.as_str() {
            "running" => {
                if arg.is_empty() {
                    return Err("\"running:\" needs a program name".to_string());
                }
                is_process_running(arg)
            }
            "muted" => audio.snapshot().is_some_and(|a| a.muted),
            "on" => {
                let other = all
                    .iter()
                    .find(|s| s.id == arg)
                    .ok_or_else(|| format!("no such shortcut: {arg}"))?;
                self.state(other, push, audio) == Some(true)
            }
            "push" => push_is_on(push, arg),
            _ => return Err(format!("unknown condition \"{cond}\"")),
        };
        Ok(holds != negate)
    }

    fn execute(
        &self,
        all: &[ShortcutDef],
        sc: &ShortcutDef,
        push: &pb_push::PushStore,
        audio: &Arc<AudioControl>,
        depth: usize,
        value: Option<&str>,
    ) -> Result<(), String> {
        match sc.cmd.as_str() {
            "builtin:cycle" => self.run_cycle(all, sc, push, audio, depth),
            "builtin:keys" => send_keys(sc.args.as_deref().unwrap_or("")),
            "builtin:text" => type_text(&self.with_clipboard(sc.args.as_deref().unwrap_or(""))),
            "builtin:macro" => {
                if depth > 3 {
                    return Err("macros call each other too deeply".to_string());
                }
                let mut open: Vec<(bool, bool)> = Vec::new();
                let mut active = true;
                for step in &sc.steps {
                    let trimmed = step.trim();
                    let word = trimmed.trim_end_matches(':').trim().to_ascii_lowercase();
                    if word == "else" {
                        let Some(&(outer, held_if)) = open.last() else {
                            return Err("else without a matching if:".to_string());
                        };
                        active = outer && !held_if;
                        continue;
                    }
                    if word == "endif" {
                        let Some((outer, _)) = open.pop() else {
                            return Err("endif without a matching if:".to_string());
                        };
                        active = outer;
                        continue;
                    }
                    if trimmed.len() >= 3 && trimmed[..3].eq_ignore_ascii_case("if:") {
                        let cond = trimmed[3..].trim();
                        let holds = if active {
                            self.evaluate_macro_cond(cond, all, push, audio)?
                        } else {
                            false
                        };
                        open.push((active, holds));
                        active = holds;
                        continue;
                    }
                    if !active {
                        continue;
                    }
                    let (kind, val) = match trimmed.split_once(':') {
                        Some((k, v)) if !k.trim().is_empty() => {
                            (k.trim().to_ascii_lowercase(), v.trim())
                        }
                        _ => ("keys".to_string(), trimmed),
                    };
                    match kind.as_str() {
                        "keys" => send_keys(val)?,
                        "text" => type_text(&self.with_clipboard(val))?,
                        "clipboard" => self.clip_set(self.with_clipboard(val)),
                        "paste" => {
                            let resolved = self.with_clipboard(val);
                            let before = self.clip_get();
                            self.clip_set(resolved.clone());
                            std::thread::sleep(Duration::from_millis(40));
                            let r = send_keys("win+v");
                            if r.is_ok() {
                                std::thread::sleep(Duration::from_millis(400));
                            }
                            if self.clip_get() == resolved {
                                self.clip_set(before);
                            }
                            r?;
                        }
                        "wait" => {
                            let ms = val.parse::<u64>().unwrap_or(0).min(10_000);
                            std::thread::sleep(Duration::from_millis(ms));
                        }
                        "page" => {
                            if val.is_empty() {
                                return Err(
                                    "page: needs a page id, a number, next or prev".to_string()
                                );
                            }
                            let dir = val.to_ascii_lowercase();
                            if dir == "next" || dir == "prev" {
                                push.emit("goto", Some(json!({ "step": dir })));
                            } else {
                                push.emit(
                                    "goto",
                                    Some(json!({ "page": val, "countdown": 0, "now": true })),
                                );
                            }
                        }
                        "shortcut" => {
                            let other = all
                                .iter()
                                .find(|s| s.id == val)
                                .ok_or_else(|| format!("no such shortcut: {val}"))?;
                            self.run_core(all, other, push, audio, depth + 1, None)?;
                        }
                        _ => return Err(format!("unknown macro step \"{step}\"")),
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
                Ok(())
            }
            "builtin:wake" => {
                pb_pair::wol::wake(sc.args.as_deref())?;
                Ok(())
            }
            "builtin:lock" | "builtin:monitor-off" => {
                let ok = Command::new("/usr/bin/pmset")
                    .arg("displaysleepnow")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
                if ok {
                    Ok(())
                } else {
                    Err("pmset displaysleepnow failed".to_string())
                }
            }
            "builtin:mute" => {
                if audio.toggle_mute() {
                    Ok(())
                } else {
                    Err("could not toggle mute on the current output".to_string())
                }
            }
            "builtin:phone-mic" => Err("the phone mic is off in the agent's settings".to_string()),
            _ => start_program(sc, value),
        }
    }
}

pub fn split_args(args: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    let mut had_quote = false;
    let bytes: Vec<char> = args.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == '\\' {
            let mut n = 0;
            while i + n < bytes.len() && bytes[i + n] == '\\' {
                n += 1;
            }
            if i + n < bytes.len() && bytes[i + n] == '"' {
                for _ in 0..(n / 2) {
                    cur.push('\\');
                }
                i += n;
                if n % 2 == 1 {
                    cur.push('"');
                } else if quoted && i + 1 < bytes.len() && bytes[i + 1] == '"' {
                    cur.push('"');
                    i += 1;
                } else {
                    quoted = !quoted;
                }
                had_quote = true;
            } else {
                for _ in 0..n {
                    cur.push('\\');
                }
                i += n - 1;
            }
            any = true;
        } else if c == '"' {
            if quoted && i + 1 < bytes.len() && bytes[i + 1] == '"' {
                cur.push('"');
                i += 1;
            } else {
                quoted = !quoted;
            }
            had_quote = true;
            any = true;
        } else if !quoted && matches!(c, ' ' | '\t') {
            if any {
                let is_ph = cur == VALUE_PLACEHOLDER && !had_quote;
                out.push((std::mem::take(&mut cur), is_ph));
                any = false;
                had_quote = false;
            }
        } else {
            cur.push(c);
            any = true;
        }
        i += 1;
    }
    if any {
        let is_ph = cur == VALUE_PLACEHOLDER && !had_quote;
        out.push((cur, is_ph));
    }
    out
}

fn spawn_reaped(mut cmd: Command, err_prefix: &str) -> Result<(), String> {
    if let Ok(rt) = tokio::runtime::Handle::try_current() {
        let mut async_cmd = tokio::process::Command::from(cmd);
        let mut child = async_cmd
            .spawn()
            .map_err(|e| format!("{err_prefix}: {e}"))?;
        rt.spawn(async move {
            let _ = child.wait().await;
        });
        return Ok(());
    }
    let mut child = cmd.spawn().map_err(|e| format!("{err_prefix}: {e}"))?;
    let _ = std::thread::Builder::new()
        .name("pb-reap".to_string())
        .stack_size(64 * 1024)
        .spawn(move || {
            let _ = child.wait();
        });
    Ok(())
}

fn start_program(sc: &ShortcutDef, value: Option<&str>) -> Result<(), String> {
    let cwd = sc.cwd.as_deref().filter(|s| !s.is_empty()).map(expand_home);
    if let Some(prog) = resolve_program(&sc.cmd, sc.cwd.as_deref()) {
        let mut cmd = Command::new(&prog);
        let mut placed = false;
        for (text, is_ph) in split_args(sc.args.as_deref().unwrap_or("")) {
            if is_ph {
                placed = true;
                if let Some(v) = value {
                    cmd.arg(v);
                }
            } else {
                cmd.arg(expand_home(&text));
            }
        }
        if !placed && let Some(v) = value {
            cmd.arg(v);
        }
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        return spawn_reaped(cmd, "spawn failed");
    }
    let addr = expand_home(&sc.cmd.replace(VALUE_PLACEHOLDER, value.unwrap_or("")));
    let mut cmd = Command::new("/usr/bin/open");
    cmd.arg(&addr);
    if let Some(ref raw_args) = sc.args {
        let cleaned = raw_args.replace(VALUE_PLACEHOLDER, "");
        for (a, _) in split_args(&cleaned) {
            cmd.arg(expand_home(&a));
        }
    }
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    spawn_reaped(cmd, "open failed")
}

/// Exact port of `Program.HintOrGeneric` (`Program.cs:2278-2281`).
pub fn hint_or_generic(err: &str) -> &'static str {
    if err.contains(ACCESSIBILITY_HINT) {
        ACCESSIBILITY_HINT
    } else {
        "The shortcut failed. The agent log on the computer has the details."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_value_validates_range_and_step() {
        let sc = ShortcutDef {
            id: "bright".to_string(),
            label: "Bright".to_string(),
            cmd: "https://example.com/{value}".to_string(),
            args: None,
            cwd: None,
            toggle: false,
            off_cmd: None,
            off_args: None,
            state_key: None,
            long_press: None,
            steps: Vec::new(),
            cycle: Vec::new(),
            value_range: Some((0.0, 100.0, 5.0)),
        };
        assert_eq!(check_value(&sc, "25").unwrap(), "25");
        assert!(check_value(&sc, "27").is_err());
        assert!(check_value(&sc, "105").is_err());
        assert!(check_value(&sc, "1e2").is_err());
    }

    #[test]
    fn rate_gate_caps_four_per_second() {
        let runner = ShortcutRunner::new();
        for _ in 0..4 {
            assert!(runner.try_take_value_slot("s1"));
        }
        assert!(!runner.try_take_value_slot("s1"));
        assert!(runner.try_take_value_slot("s2"));
    }

    #[test]
    fn push_is_on_supports_truthy_and_equality() {
        let tmp = std::env::temp_dir().join(format!("pb-mac-sc-{}.json", std::process::id()));
        let push = pb_push::PushStore::new(tmp.clone());
        let _ = push.set("layout", json!("RU"), None);
        let _ = push.set("flag", json!({"value": "off"}), None);
        let _ = push.set("num", json!(3), None);
        assert!(push_is_on(&push, "layout=ru"));
        assert!(!push_is_on(&push, "layout=en"));
        assert!(!push_is_on(&push, "flag"));
        assert!(push_is_on(&push, "num"));
        let _ = std::fs::remove_file(tmp);
    }

    #[test]
    fn direct_json_shortcut_states_and_cycles_match_expected_shapes() {
        let tmp = std::env::temp_dir().join(format!("pb-mac-sc-st-{}.json", std::process::id()));
        let push = pb_push::PushStore::new(tmp.clone());
        let _ = push.set("k1", json!("on"), None);
        let runner = ShortcutRunner::new();

        // Empty shortcuts yields None
        let empty_cfg = Map::new();
        assert!(runner.states_with_audio(&empty_cfg, &push, None).is_none());
        assert!(runner.cycle_states(&empty_cfg).is_none());

        let mut cfg = Map::new();
        cfg.insert(
            "shortcuts".to_string(),
            json!([
                { "id": "m1", "cmd": "builtin:mute" },
                { "id": "t1", "cmd": "echo hi", "toggle": true, "stateKey": "k1" },
                { "id": "t2", "cmd": "echo hi", "toggle": true },
                { "id": "plain", "cmd": "echo plain" },
                { "id": "c1", "cmd": "builtin:cycle", "cycle": ["a", "b"] }
            ]),
        );
        let audio = crate::audio::AudioSnapshot {
            volume: 50,
            muted: true,
            can_control: true,
        };
        let st = runner
            .states_with_audio(&cfg, &push, Some(audio))
            .expect("toggle map");
        assert_eq!(st.get("m1"), Some(&true));
        assert_eq!(st.get("t1"), Some(&true));
        assert_eq!(st.get("t2"), Some(&false));
        assert!(!st.contains_key("plain"));

        // Cycle state matches exact stored target sequence
        {
            let mut cyc = runner.cycles.lock().unwrap();
            cyc.insert(
                "c1".to_string(),
                CycleState {
                    list: "a\nb".to_string(),
                    cursor: 1,
                    retry: None,
                    shown: Some(1),
                },
            );
        }
        let c = runner.cycle_states(&cfg).expect("cycle map");
        assert_eq!(c.get("c1").map(String::as_str), Some("b"));

        let _ = std::fs::remove_file(tmp);
    }
}
