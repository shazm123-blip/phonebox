//! macOS wireless peripheral battery monitor (`agent/PhoneBox.Agent/BatteryMonitor.cs` macOS path).
//!
//! Demand-cached (60 s TTL, non-blocking background refresh, zero idle wakeups):
//! - `ioreg -r -l -k BatteryPercent` for Magic Mouse / Keyboard / Trackpad & HID peripherals
//! - `system_profiler SPBluetoothDataType -json` (8 s timeout) for AirPods & Bluetooth headphones

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use pb_ai::http_client::run_command_bounded;
use serde::Serialize;
use serde_json::Value;

const MAC_REFRESH_TTL: Duration = Duration::from_secs(60);
const IOREG_TIMEOUT: Duration = Duration::from_secs(4);
const PROFILER_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_OUT_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceBattery {
    pub name: String,
    pub level: i32,
    pub kind: String,
    pub charging: Option<bool>,
}

/// Guesses device kind from its display name (`BatteryMonitor.KindOf`).
pub fn kind_of(name: &str) -> &'static str {
    let n = name.to_ascii_lowercase();
    if contains_any(
        &n,
        &[
            "buds",
            "airpods",
            "headphone",
            "headset",
            "earbud",
            "earphone",
            "jabra",
            "bose",
            "beats",
            "sennheiser",
            "soundcore",
            "arctis",
            "hyperx cloud",
            "blackshark",
            "barracuda",
            "kraken",
            "nari",
            "kaira",
            "opus",
        ],
    ) || has_word_prefix(&n, "wh-")
        || has_word_prefix(&n, "wf-")
        || has_word_digit_prefix(&n, "qc")
        || has_digit_after(&n, "xm")
    {
        return "headphones";
    }
    if contains_any(
        &n,
        &[
            "mouse",
            "mx master",
            "mx anywhere",
            "pebble",
            "trackball",
            "trackpad",
            "basilisk",
            "viper",
            "deathadder",
            "naga",
            "orochi",
            "cobra",
            "lancehead",
            "mamba",
        ],
    ) || has_model_3digits(&n, 'm')
        || has_g_series_mouse(&n)
    {
        return "mouse";
    }
    if contains_any(
        &n,
        &[
            "keyboard",
            "keys",
            "slim",
            "craft",
            "magic keyboard",
            "blackwidow",
            "huntsman",
            "deathstalker",
            "ornata",
            "tartarus",
        ],
    ) || has_model_3digits(&n, 'k')
    {
        return "keyboard";
    }
    if contains_any(
        &n,
        &[
            "controller",
            "gamepad",
            "xbox",
            "dualsense",
            "dualshock",
            "joy-con",
            "8bitdo",
        ],
    ) {
        return "controller";
    }
    if n.contains("pencil") || n.contains("stylus") || ends_with_word(&n, "pen") {
        return "pen";
    }
    "other"
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|k| haystack.contains(k))
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn has_word_prefix(s: &str, prefix: &str) -> bool {
    let bytes = s.as_bytes();
    for (idx, _) in s.match_indices(prefix) {
        if idx == 0 || !is_word_byte(bytes[idx - 1]) {
            return true;
        }
    }
    false
}

fn has_word_digit_prefix(s: &str, prefix: &str) -> bool {
    let bytes = s.as_bytes();
    for (idx, _) in s.match_indices(prefix) {
        let after = idx + prefix.len();
        if (idx == 0 || !is_word_byte(bytes[idx - 1]))
            && bytes.get(after).is_some_and(u8::is_ascii_digit)
        {
            return true;
        }
    }
    false
}

fn has_digit_after(s: &str, prefix: &str) -> bool {
    let bytes = s.as_bytes();
    for (idx, _) in s.match_indices(prefix) {
        if bytes
            .get(idx + prefix.len())
            .is_some_and(u8::is_ascii_digit)
        {
            return true;
        }
    }
    false
}

fn has_model_3digits(s: &str, letter: char) -> bool {
    let bytes = s.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] as char == letter
            && (i == 0 || !is_word_byte(bytes[i - 1]))
            && i + 4 <= bytes.len()
            && bytes[i + 1..i + 4].iter().all(u8::is_ascii_digit)
            && bytes.get(i + 4).is_none_or(|&b| !is_word_byte(b))
        {
            return true;
        }
    }
    false
}

fn has_g_series_mouse(s: &str) -> bool {
    let bytes = s.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b'g'
            && i + 5 <= bytes.len()
            && bytes[i + 1..i + 4].iter().all(u8::is_ascii_digit)
            && bytes[i + 4] == b' '
        {
            return true;
        }
    }
    false
}

fn ends_with_word(s: &str, word: &str) -> bool {
    let bytes = s.as_bytes();
    for (idx, _) in s.match_indices(word) {
        let after = idx + word.len();
        if bytes.get(after).is_none_or(|&b| !is_word_byte(b)) {
            return true;
        }
    }
    false
}

/// Parses `ioreg -r -l -k BatteryPercent` output (`BatteryMonitor.cs:291-300`).
pub fn parse_ioreg_batteries(text: &str) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut product: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(val) = extract_quoted_prop(line, "\"Product\" = \"") {
            product = Some(val.to_string());
        }
        if let Some(pct) = extract_int_prop(line, "\"BatteryPercent\" = ")
            && let Some(prod) = product.take()
        {
            out.push(DeviceBattery {
                kind: kind_of(&prod).to_string(),
                name: prod,
                level: pct.clamp(0, 100),
                charging: None,
            });
        }
    }
    out
}

fn extract_quoted_prop<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let idx = line.find(prefix)?;
    let rest = &line[idx + prefix.len()..];
    let end = rest.rfind('"')?;
    (end > 0).then_some(&rest[..end])
}

fn extract_int_prop(line: &str, prefix: &str) -> Option<i32> {
    let idx = line.find(prefix)?;
    let rest = &line[idx + prefix.len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    (!digits.is_empty())
        .then(|| digits.parse::<i32>().ok())
        .flatten()
}

/// Appends Bluetooth battery levels from `system_profiler SPBluetoothDataType -json` (`BatteryMonitor.cs:315-341`).
pub fn add_mac_bluetooth_batteries(root: &Value, list: &mut Vec<DeviceBattery>) {
    let Some(sections) = root.get("SPBluetoothDataType").and_then(Value::as_array) else {
        return;
    };
    for section in sections {
        let Some(connected) = section.get("device_connected").and_then(Value::as_array) else {
            continue;
        };
        for device in connected {
            let Some(dev_obj) = device.as_object() else {
                continue;
            };
            for (name, val) in dev_obj {
                let Some(props) = val.as_object() else {
                    continue;
                };
                let level_of = |k: &str| -> Option<i32> {
                    props
                        .get(k)
                        .and_then(Value::as_str)
                        .map(|s| s.trim().trim_end_matches('%'))
                        .and_then(|s| s.parse::<i32>().ok())
                };
                let levels: Vec<i32> = [
                    level_of("device_batteryLevelLeft"),
                    level_of("device_batteryLevelRight"),
                    level_of("device_batteryLevelMain"),
                ]
                .into_iter()
                .flatten()
                .collect();
                let Some(&min_level) = levels.iter().min() else {
                    continue;
                };
                if list.iter().any(|d| d.name == *name) {
                    continue;
                }
                let raw_kind = kind_of(name);
                let kind = if raw_kind == "other" {
                    "headphones"
                } else {
                    raw_kind
                };
                list.push(DeviceBattery {
                    name: name.clone(),
                    level: min_level.clamp(0, 100),
                    kind: kind.to_string(),
                    charging: None,
                });
            }
        }
    }
}

fn sort_devices(list: &mut [DeviceBattery]) {
    list.sort_by(|a, b| {
        let a_lap = u8::from(a.kind == "laptop");
        let b_lap = u8::from(b.kind == "laptop");
        a_lap.cmp(&b_lap).then_with(|| a.name.cmp(&b.name))
    });
}

fn read_macos_batteries() -> Vec<DeviceBattery> {
    let mut list = match run_command_bounded(
        Path::new("/usr/sbin/ioreg"),
        &["-r", "-l", "-k", "BatteryPercent"],
        IOREG_TIMEOUT,
        MAX_OUT_BYTES,
        64 * 1024,
    ) {
        Ok(out) if out.exit_code == 0 => parse_ioreg_batteries(&out.stdout),
        _ => Vec::new(),
    };

    if let Ok(out) = run_command_bounded(
        Path::new("/usr/sbin/system_profiler"),
        &["SPBluetoothDataType", "-json"],
        PROFILER_TIMEOUT,
        MAX_OUT_BYTES,
        64 * 1024,
    ) && out.exit_code == 0
        && let Ok(doc) = serde_json::from_str::<Value>(&out.stdout)
    {
        add_mac_bluetooth_batteries(&doc, &mut list);
    }

    sort_devices(&mut list);
    list
}

#[derive(Default)]
struct BatteryState {
    devices: Vec<DeviceBattery>,
    last_read: Option<Instant>,
    in_flight: bool,
}

/// Demand-cached macOS `BatteryMonitor` (`GET /api/batteries`).
pub struct BatteryMonitor {
    state: Mutex<BatteryState>,
}

impl BatteryMonitor {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(BatteryState::default()),
        })
    }

    pub fn snapshot(self: &Arc<Self>) -> Vec<DeviceBattery> {
        let (out, trigger) = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let stale = g.last_read.is_none_or(|t| t.elapsed() >= MAC_REFRESH_TTL);
            let should_run = stale && !g.in_flight;
            if should_run {
                g.in_flight = true;
            }
            (g.devices.clone(), should_run)
        };
        if trigger {
            let me = Arc::clone(self);
            thread::spawn(move || {
                let devices = read_macos_batteries();
                let mut g = me.state.lock().unwrap_or_else(|e| e.into_inner());
                g.devices = devices;
                g.last_read = Some(Instant::now());
                g.in_flight = false;
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_ioreg_and_bluetooth_batteries_and_classifies_kinds() {
        assert_eq!(kind_of("AirPods Pro"), "headphones");
        assert_eq!(kind_of("WH-1000XM5"), "headphones");
        assert_eq!(kind_of("Magic Trackpad"), "mouse");
        assert_eq!(kind_of("MX Master 3S"), "mouse");
        assert_eq!(kind_of("Magic Keyboard"), "keyboard");
        assert_eq!(kind_of("DualSense Controller"), "controller");
        assert_eq!(kind_of("Apple Pencil"), "pen");

        let ioreg = r#"
  | |   "Product" = "Magic Trackpad"
  | |   "BatteryPercent" = 78
  | |   "Product" = "Magic Keyboard"
  | |   "BatteryPercent" = 92
"#;
        let mut list = parse_ioreg_batteries(ioreg);
        assert_eq!(list.len(), 2);

        let bt = json!({
            "SPBluetoothDataType": [{
                "device_connected": [
                    {
                        "Sa's AirPods Pro": {
                            "device_batteryLevelLeft": "85%",
                            "device_batteryLevelRight": "70%"
                        }
                    },
                    {
                        "Magic Trackpad": {
                            "device_batteryLevelMain": "78%"
                        }
                    }
                ]
            }]
        });
        add_mac_bluetooth_batteries(&bt, &mut list);
        sort_devices(&mut list);
        assert_eq!(list.len(), 3); // Magic Trackpad deduplicated
        let airpods = list.iter().find(|d| d.name == "Sa's AirPods Pro").unwrap();
        assert_eq!(airpods.level, 70);
        assert_eq!(airpods.kind, "headphones");
    }
}
