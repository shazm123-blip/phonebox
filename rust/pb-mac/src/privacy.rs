//! Native macOS CoreAudio + CoreMediaIO microphone and camera activity probe (`MacPrivacyProbe` + `PrivacyMonitor`).
//!
//! Demand-evaluated only when an enabled `onair` / `meeting-status` widget or `mic-in-use` / `camera-in-use` rule
//! exists in `config.json` — zero idle wakeups otherwise.

use std::collections::HashSet;
use std::ffi::CStr;
use std::ptr;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::{Map, Value};

use crate::util::{enabled_widgets, monotonic_ms, process_name_by_pid, widget_str, widget_type};

const GLOBAL: u32 = 0x676c6f62; // 'glob'
const INPUT: u32 = 0x696e7074; // 'inpt'
const OUTPUT: u32 = 0x6f757470; // 'outp'
const DEVICES: u32 = 0x64657623; // 'dev#'
const PROCESS_LIST: u32 = 0x70727323; // 'prs#'
const PROCESS_PID: u32 = 0x70706964; // 'ppid'
const PROCESS_BUNDLE_ID: u32 = 0x70626964; // 'pbid'
const PROCESS_RUNNING_INPUT: u32 = 0x70697269; // 'piri'
const RUNNING_SOMEWHERE: u32 = 0x676f6e65; // 'gone'
const STREAM_CONFIGURATION: u32 = 0x736c6179; // 'slay'
const NAME: u32 = 0x6c6e616d; // 'lnam'
const AUDIO_SYSTEM_OBJECT: u32 = 1;
const MEDIA_SYSTEM_OBJECT: u32 = 1;
const CF_STRING_ENCODING_UTF8: u32 = 0x08000100;

#[repr(C)]
#[derive(Clone, Copy)]
struct ObjectPropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

unsafe extern "C" {
    fn AudioObjectGetPropertyDataSize(
        in_object_id: u32,
        in_address: *const ObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const libc::c_void,
        out_data_size: *mut u32,
    ) -> i32;

    fn AudioObjectGetPropertyData(
        in_object_id: u32,
        in_address: *const ObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const libc::c_void,
        io_data_size: *mut u32,
        out_data: *mut libc::c_void,
    ) -> i32;

    fn CMIOObjectGetPropertyDataSize(
        object_id: u32,
        address: *const ObjectPropertyAddress,
        qualifier_data_size: u32,
        qualifier_data: *const libc::c_void,
        data_size: *mut u32,
    ) -> i32;

    fn CMIOObjectGetPropertyData(
        object_id: u32,
        address: *const ObjectPropertyAddress,
        qualifier_data_size: u32,
        qualifier_data: *const libc::c_void,
        data_size: u32,
        data_used: *mut u32,
        data: *mut libc::c_void,
    ) -> i32;

    fn CFStringGetCString(
        the_string: *const libc::c_void,
        buffer: *mut libc::c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> u8;

    fn CFRelease(cf: *const libc::c_void);
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacySnapshot {
    pub mic: Option<bool>,
    pub camera: Option<bool>,
    pub mic_apps: Vec<String>,
    pub camera_apps: Vec<String>,
}

fn cf_string(ptr_val: *const libc::c_void) -> Option<String> {
    if ptr_val.is_null() {
        return None;
    }
    let mut buf = [0u8; 512];
    // SAFETY: `ptr_val` is a retained CFStringRef returned by CoreAudio/CoreMediaIO.
    let ok = unsafe {
        let r = CFStringGetCString(
            ptr_val,
            buf.as_mut_ptr().cast(),
            buf.len() as isize,
            CF_STRING_ENCODING_UTF8,
        );
        CFRelease(ptr_val);
        r != 0
    };
    if !ok {
        return None;
    }
    CStr::from_bytes_until_nul(&buf)
        .ok()
        .and_then(|s| s.to_str().ok())
        .map(str::to_string)
}

fn audio_objects(owner: u32, selector: u32) -> Vec<u32> {
    let addr = ObjectPropertyAddress {
        selector,
        scope: GLOBAL,
        element: 0,
    };
    let mut size = 0u32;
    // SAFETY: CoreAudio writes byte size of the object array.
    if unsafe { AudioObjectGetPropertyDataSize(owner, &addr, 0, ptr::null(), &mut size) } != 0
        || (size as usize) < std::mem::size_of::<u32>()
    {
        return Vec::new();
    }
    let count = size as usize / std::mem::size_of::<u32>();
    let mut ids = vec![0u32; count];
    // SAFETY: `ids` has capacity for `size` bytes.
    if unsafe {
        AudioObjectGetPropertyData(
            owner,
            &addr,
            0,
            ptr::null(),
            &mut size,
            ids.as_mut_ptr().cast(),
        )
    } != 0
    {
        return Vec::new();
    }
    ids.truncate((size as usize / std::mem::size_of::<u32>()).min(count));
    ids
}

fn audio_u32(id: u32, selector: u32) -> Option<u32> {
    let addr = ObjectPropertyAddress {
        selector,
        scope: GLOBAL,
        element: 0,
    };
    let mut size = std::mem::size_of::<u32>() as u32;
    let mut val = 0u32;
    // SAFETY: `val` is a valid u32 buffer.
    let rc = unsafe {
        AudioObjectGetPropertyData(
            id,
            &addr,
            0,
            ptr::null(),
            &mut size,
            (&mut val as *mut u32).cast(),
        )
    };
    (rc == 0).then_some(val)
}

fn audio_text(id: u32, selector: u32) -> Option<String> {
    let addr = ObjectPropertyAddress {
        selector,
        scope: GLOBAL,
        element: 0,
    };
    let mut size = std::mem::size_of::<*const libc::c_void>() as u32;
    let mut cf: *const libc::c_void = ptr::null();
    // SAFETY: CoreAudio writes a CFStringRef into `cf`.
    if unsafe {
        AudioObjectGetPropertyData(
            id,
            &addr,
            0,
            ptr::null(),
            &mut size,
            (&mut cf as *mut *const libc::c_void).cast(),
        )
    } != 0
    {
        return None;
    }
    cf_string(cf)
}

fn audio_channels(device: u32, scope: u32) -> u32 {
    let addr = ObjectPropertyAddress {
        selector: STREAM_CONFIGURATION,
        scope,
        element: 0,
    };
    let mut size = 0u32;
    // SAFETY: Queries AudioBufferList size.
    if unsafe { AudioObjectGetPropertyDataSize(device, &addr, 0, ptr::null(), &mut size) } != 0
        || (size as usize) < 8
    {
        return 0;
    }
    let mut buf = vec![0u8; size as usize];
    // SAFETY: `buf` holds `size` bytes.
    if unsafe {
        AudioObjectGetPropertyData(
            device,
            &addr,
            0,
            ptr::null(),
            &mut size,
            buf.as_mut_ptr().cast(),
        )
    } != 0
    {
        return 0;
    }
    let actual = (size as usize).min(buf.len());
    if actual < 8 {
        return 0;
    }
    let raw_count = u32::from_ne_bytes(buf[0..4].try_into().unwrap_or([0; 4])) as usize;
    let max_fit = (actual - 8) / 16;
    let count = raw_count.min(max_fit);
    let mut channels = 0u32;
    for i in 0..count {
        let off = 8 + i * 16;
        channels = channels.saturating_add(u32::from_ne_bytes(
            buf[off..off + 4].try_into().unwrap_or([0; 4]),
        ));
    }
    channels
}

fn media_u32(id: u32, selector: u32) -> Option<u32> {
    let addr = ObjectPropertyAddress {
        selector,
        scope: GLOBAL,
        element: 0,
    };
    let mut val = 0u32;
    let mut used = 0u32;
    // SAFETY: `val` is a valid u32 output buffer.
    let rc = unsafe {
        CMIOObjectGetPropertyData(
            id,
            &addr,
            0,
            ptr::null(),
            std::mem::size_of::<u32>() as u32,
            &mut used,
            (&mut val as *mut u32).cast(),
        )
    };
    (rc == 0).then_some(val)
}

fn media_text(id: u32, selector: u32) -> Option<String> {
    let addr = ObjectPropertyAddress {
        selector,
        scope: GLOBAL,
        element: 0,
    };
    let mut cf: *const libc::c_void = ptr::null();
    let mut used = 0u32;
    // SAFETY: CoreMediaIO writes a retained CFStringRef into `cf`.
    if unsafe {
        CMIOObjectGetPropertyData(
            id,
            &addr,
            0,
            ptr::null(),
            std::mem::size_of::<*const libc::c_void>() as u32,
            &mut used,
            (&mut cf as *mut *const libc::c_void).cast(),
        )
    } != 0
    {
        return None;
    }
    cf_string(cf)
}

fn distinct_ci(items: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for s in items {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_ascii_lowercase()) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn app_name(pid: Option<i32>, bundle_id: Option<String>) -> String {
    if let Some(p) = pid
        && let Some(name) = process_name_by_pid(p)
    {
        return name;
    }
    if let Some(b) = bundle_id
        && !b.is_empty()
    {
        return b.rsplit('.').next().unwrap_or(&b).to_string();
    }
    "microphone".to_string()
}

fn capturing_processes() -> Option<Vec<String>> {
    let addr = ObjectPropertyAddress {
        selector: PROCESS_LIST,
        scope: GLOBAL,
        element: 0,
    };
    let mut size = 0u32;
    // SAFETY: Checks macOS 14.2+ CoreAudio process list availability.
    if unsafe {
        AudioObjectGetPropertyDataSize(AUDIO_SYSTEM_OBJECT, &addr, 0, ptr::null(), &mut size)
    } != 0
    {
        return None;
    }
    let self_pid = std::process::id() as i32;
    let mut apps = Vec::new();
    for id in audio_objects(AUDIO_SYSTEM_OBJECT, PROCESS_LIST) {
        if audio_u32(id, PROCESS_RUNNING_INPUT).unwrap_or(0) == 0 {
            continue;
        }
        let pid = audio_u32(id, PROCESS_PID).map(|v| v as i32);
        if pid == Some(self_pid) {
            continue;
        }
        apps.push(app_name(pid, audio_text(id, PROCESS_BUNDLE_ID)));
    }
    Some(distinct_ci(apps))
}

fn probe_microphone() -> Vec<String> {
    if let Some(apps) = capturing_processes() {
        return apps;
    }
    for id in audio_objects(AUDIO_SYSTEM_OBJECT, DEVICES) {
        if audio_u32(id, RUNNING_SOMEWHERE) == Some(1)
            && audio_channels(id, INPUT) > 0
            && audio_channels(id, OUTPUT) == 0
        {
            return vec!["microphone".to_string()];
        }
    }
    Vec::new()
}

fn probe_camera() -> Vec<String> {
    let addr = ObjectPropertyAddress {
        selector: DEVICES,
        scope: GLOBAL,
        element: 0,
    };
    let mut size = 0u32;
    // SAFETY: Queries CoreMediaIO device array size.
    if unsafe {
        CMIOObjectGetPropertyDataSize(MEDIA_SYSTEM_OBJECT, &addr, 0, ptr::null(), &mut size)
    } != 0
        || size == 0
    {
        return Vec::new();
    }
    let count = size as usize / std::mem::size_of::<u32>();
    let mut ids = vec![0u32; count];
    let mut used = 0u32;
    // SAFETY: `ids` has capacity for `size` bytes.
    if unsafe {
        CMIOObjectGetPropertyData(
            MEDIA_SYSTEM_OBJECT,
            &addr,
            0,
            ptr::null(),
            size,
            &mut used,
            ids.as_mut_ptr().cast(),
        )
    } != 0
    {
        return Vec::new();
    }
    let n = (used.min(size) as usize / std::mem::size_of::<u32>()).min(count);
    let mut cams = Vec::new();
    for &id in &ids[..n] {
        if media_u32(id, RUNNING_SOMEWHERE).unwrap_or(0) > 0 {
            cams.push(media_text(id, NAME).unwrap_or_else(|| "camera".to_string()));
        }
    }
    distinct_ci(cams)
}

/// Reads active microphone & camera apps directly via CoreAudio + CoreMediaIO.
pub fn probe_privacy() -> (Vec<String>, Vec<String>) {
    (probe_microphone(), probe_camera())
}

/// Whether the current configuration wants mic or camera privacy probes (`PrivacyMonitor.Wanted`).
pub fn wanted(cfg: &Map<String, Value>) -> (bool, bool) {
    let mut mic = false;
    let mut camera = false;
    for w in enabled_widgets(cfg) {
        let ty = widget_type(w);
        if ty != "onair" && ty != "meeting-status" {
            continue;
        }
        let source = widget_str(w, "source")
            .filter(|s| !s.is_empty())
            .unwrap_or("both");
        mic |= source == "both" || source == "mic";
        camera |= source == "both" || source == "camera";
    }
    if let Some(rules) = cfg.get("rules").and_then(Value::as_array) {
        for r in rules {
            let Some(robj) = r.as_object() else {
                continue;
            };
            if robj.get("enabled").and_then(Value::as_bool) != Some(true) {
                continue;
            }
            let when = robj.get("when").and_then(Value::as_str).unwrap_or("");
            mic |= when == "mic-in-use";
            camera |= when == "camera-in-use";
        }
    }
    (mic, camera)
}

struct PrivacyCache {
    snap: Option<PrivacySnapshot>,
    at: i64,
    want_mic: bool,
    want_cam: bool,
    refreshing: bool,
}

type ChangeCallback = Arc<dyn Fn() + Send + Sync>;

/// Non-blocking demand-cached privacy monitor (2 s TTL when wanted, zero work when unneeded).
///
/// Never blocks `/api/state` or Tokio worker threads on CoreAudio / CoreMediaIO IPC; only probes
/// the specific sensor(s) (`mic` and/or `camera`) currently requested by enabled widgets or rules.
pub struct PrivacyMonitor {
    config: Arc<pb_config::ConfigStore>,
    cache: Arc<Mutex<PrivacyCache>>,
    on_change: Arc<Mutex<Option<ChangeCallback>>>,
}

impl PrivacyMonitor {
    pub fn new(config: Arc<pb_config::ConfigStore>) -> Arc<Self> {
        Arc::new(Self {
            config,
            cache: Arc::new(Mutex::new(PrivacyCache {
                snap: None,
                at: 0,
                want_mic: false,
                want_cam: false,
                refreshing: false,
            })),
            on_change: Arc::new(Mutex::new(None)),
        })
    }

    pub fn set_on_change(&self, cb: ChangeCallback) {
        if let Ok(mut slot) = self.on_change.lock() {
            *slot = Some(cb);
        }
    }

    /// Returns the last cached privacy reading immediately (never blocks) and kicks off a
    /// single-flight background probe when stale.
    pub fn snapshot(&self) -> Option<PrivacySnapshot> {
        let (cfg, _) = self.config.get_cached();
        let (want_mic, want_cam) = wanted(&cfg);
        if !want_mic && !want_cam {
            let mut st = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            st.snap = None;
            st.at = 0;
            st.want_mic = false;
            st.want_cam = false;
            return None;
        }
        let now = monotonic_ms();
        let cached = {
            let mut st = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let same_scope = st.want_mic == want_mic && st.want_cam == want_cam;
            if st.refreshing || (same_scope && st.at != 0 && now - st.at < 2_000) {
                return st.snap.clone();
            }
            st.refreshing = true;
            st.snap.clone()
        };

        let cache = Arc::clone(&self.cache);
        let on_change = Arc::clone(&self.on_change);
        let probe_job = move || {
            let mic_apps = if want_mic {
                probe_microphone()
            } else {
                Vec::new()
            };
            let camera_apps = if want_cam { probe_camera() } else { Vec::new() };
            let snap = PrivacySnapshot {
                mic: Some(!mic_apps.is_empty()),
                camera: Some(!camera_apps.is_empty()),
                mic_apps,
                camera_apps,
            };
            let changed = {
                let mut st = cache.lock().unwrap_or_else(|e| e.into_inner());
                let prev = st.snap.as_ref();
                let diff = prev.is_none_or(|p| {
                    p.mic != snap.mic
                        || p.camera != snap.camera
                        || p.mic_apps != snap.mic_apps
                        || p.camera_apps != snap.camera_apps
                });
                st.snap = Some(snap);
                st.at = monotonic_ms();
                st.want_mic = want_mic;
                st.want_cam = want_cam;
                st.refreshing = false;
                diff
            };
            if changed
                && let Ok(slot) = on_change.lock()
                && let Some(cb) = slot.as_ref()
            {
                cb();
            }
        };

        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn_blocking(probe_job);
        } else {
            std::thread::spawn(probe_job);
        }
        cached
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn wanted_detects_widgets_and_rules() {
        let empty =
            serde_json::from_value::<Map<String, Value>>(json!({ "pages": [], "rules": [] }))
                .unwrap();
        assert_eq!(wanted(&empty), (false, false));

        let with_mic_widget = serde_json::from_value::<Map<String, Value>>(json!({
            "pages": [{
                "enabled": true,
                "widgets": [{ "type": "onair", "options": { "source": "mic" } }]
            }],
            "rules": []
        }))
        .unwrap();
        assert_eq!(wanted(&with_mic_widget), (true, false));

        let with_rule = serde_json::from_value::<Map<String, Value>>(json!({
            "pages": [],
            "rules": [{ "enabled": true, "when": "camera-in-use" }]
        }))
        .unwrap();
        assert_eq!(wanted(&with_rule), (false, true));
    }

    #[test]
    fn live_privacy_probe_runs_without_error() {
        let (mic, cam) = probe_privacy();
        let _ = (mic.len(), cam.len());
    }

    #[test]
    fn nonblocking_snapshot_skips_when_unwanted_and_populates_async_when_wanted() {
        let tmp = std::env::temp_dir().join(format!("pb-priv-cfg-{}.json", std::process::id()));
        std::fs::write(&tmp, r#"{"pages":[],"rules":[]}"#).unwrap();
        let cfg = Arc::new(pb_config::ConfigStore::new(tmp.clone()));
        let mon = PrivacyMonitor::new(cfg.clone());
        assert!(mon.snapshot().is_none());

        let updated = r#"{"pages":[{"id":"p1","enabled":true,"widgets":[{"id":"oa","type":"onair","options":{"source":"mic"}}]}],"rules":[]}"#;
        cfg.save_settings(updated, None, &[8765]).unwrap();
        let poked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let p_cb = Arc::clone(&poked);
        mon.set_on_change(Arc::new(move || {
            p_cb.store(true, std::sync::atomic::Ordering::SeqCst);
        }));
        // First call returns immediately (non-blocking) and launches background probe
        let _ = mon.snapshot();
        for _ in 0..100 {
            if poked.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(poked.load(std::sync::atomic::Ordering::SeqCst));
        let snap = mon.snapshot().expect("background probe populated cache");
        assert!(snap.mic.is_some());
        assert!(snap.camera.is_some());
        let _ = std::fs::remove_file(tmp);
    }
}
