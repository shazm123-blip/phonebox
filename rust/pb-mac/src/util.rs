//! Shared config inspection, monotonic clock, and process lookup helpers for `pb-mac`.

use std::ffi::CStr;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

/// Monotonic milliseconds since process start (matching `.NET` `Environment.TickCount64`).
pub fn monotonic_ms() -> i64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as i64
}

/// Current Unix epoch milliseconds.
pub fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Iterates all widgets (including enabled Smart Stack children) on enabled pages of `cfg`.
pub fn enabled_widgets(cfg: &Map<String, Value>) -> Vec<&Map<String, Value>> {
    let mut out = Vec::new();
    let Some(pages) = cfg.get("pages").and_then(Value::as_array) else {
        return out;
    };
    for page in pages {
        let Some(pobj) = page.as_object() else {
            continue;
        };
        if pobj.get("enabled").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let Some(widgets) = pobj.get("widgets").and_then(Value::as_array) else {
            continue;
        };
        for w in widgets {
            let Some(wobj) = w.as_object() else {
                continue;
            };
            out.push(wobj);
            // Smart Stack children stored under options.items (StackWidgets.Children)
            if let Some(items) = wobj
                .get("options")
                .and_then(Value::as_object)
                .and_then(|o| o.get("items"))
                .and_then(Value::as_array)
            {
                for ch in items {
                    if let Some(cobj) = ch.as_object()
                        && cobj.get("enabled").and_then(Value::as_bool) != Some(false)
                    {
                        out.push(cobj);
                    }
                }
            }
        }
    }
    out
}

/// Reads string option `key` from a widget object (`widget.options[key]`).
pub fn widget_str<'a>(w: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    w.get("options")
        .and_then(Value::as_object)
        .and_then(|o| o.get(key))
        .and_then(Value::as_str)
}

/// Reads boolean option `key` from a widget object (`widget.options[key]`).
pub fn widget_bool(w: &Map<String, Value>, key: &str) -> Option<bool> {
    let v = w
        .get("options")
        .and_then(Value::as_object)
        .and_then(|o| o.get(key))?;
    match v {
        Value::Bool(b) => Some(*b),
        Value::String(s) if s.eq_ignore_ascii_case("true") => Some(true),
        Value::String(s) if s.eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    }
}

/// Reads widget type string.
pub fn widget_type(w: &Map<String, Value>) -> &str {
    w.get("type").and_then(Value::as_str).unwrap_or("")
}

unsafe extern "C" {
    fn proc_pidpath(pid: libc::c_int, buffer: *mut libc::c_void, buffersize: u32) -> libc::c_int;
    fn proc_name(pid: libc::c_int, buffer: *mut libc::c_void, buffersize: u32) -> libc::c_int;
}

/// Returns the process executable basename (matching `.NET` `Process.ProcessName`) without spawning.
pub fn process_name_by_pid(pid: i32) -> Option<String> {
    if pid <= 0 {
        return None;
    }
    let mut path_buf = [0u8; 4096];
    // SAFETY: `proc_pidpath` writes up to `path_buf.len()` bytes of NUL-terminated path.
    let len = unsafe {
        proc_pidpath(
            pid,
            path_buf.as_mut_ptr().cast(),
            path_buf.len() as u32,
        )
    };
    if len > 0
        && let Ok(path_str) = std::str::from_utf8(&path_buf[..len as usize])
        && let Some(stem) = Path::new(path_str).file_name().and_then(|s| s.to_str())
        && !stem.is_empty()
    {
        return Some(stem.to_string());
    }
    let mut name_buf = [0u8; 256];
    // SAFETY: `proc_name` writes a NUL-terminated name up to `name_buf.len()` bytes.
    let nlen = unsafe {
        proc_name(
            pid,
            name_buf.as_mut_ptr().cast(),
            name_buf.len() as u32,
        )
    };
    if nlen > 0
        && let Ok(cstr) = CStr::from_bytes_until_nul(&name_buf)
        && let Ok(s) = cstr.to_str()
        && !s.is_empty()
    {
        return Some(s.to_string());
    }
    None
}

/// Checks whether any process matching `name` (case-insensitive) is currently running using `sysctl(KERN_PROC_ALL)` + `proc_pidpath`.
pub fn is_process_running(name: &str) -> bool {
    let target = name.strip_suffix(".exe").unwrap_or(name).trim();
    if target.is_empty() {
        return false;
    }
    let mut pids = vec![0i32; 2048];
    // SAFETY: `proc_listallpids` writes at most buffer bytes of pid_t.
    let count = unsafe {
        unsafe extern "C" {
            fn proc_listallpids(buffer: *mut libc::c_void, buffersize: libc::c_int) -> libc::c_int;
        }
        proc_listallpids(
            pids.as_mut_ptr().cast(),
            (pids.len() * std::mem::size_of::<i32>()) as libc::c_int,
        )
    };
    if count <= 0 {
        return false;
    }
    let n = (count as usize).min(pids.len());
    for &pid in &pids[..n] {
        if pid <= 0 {
            continue;
        }
        if let Some(pname) = process_name_by_pid(pid)
            && pname.eq_ignore_ascii_case(target)
        {
            return true;
        }
    }
    false
}

/// Lists distinct lowercase process names currently running (for `RuleEngine` `process-running` checks).
pub fn running_process_names() -> Vec<String> {
    let mut pids = vec![0i32; 2048];
    let count = unsafe {
        unsafe extern "C" {
            fn proc_listallpids(buffer: *mut libc::c_void, buffersize: libc::c_int) -> libc::c_int;
        }
        proc_listallpids(
            pids.as_mut_ptr().cast(),
            (pids.len() * std::mem::size_of::<i32>()) as libc::c_int,
        )
    };
    let mut out = Vec::new();
    if count <= 0 {
        return out;
    }
    let n = (count as usize).min(pids.len());
    for &pid in &pids[..n] {
        if pid <= 0 {
            continue;
        }
        if let Some(pname) = process_name_by_pid(pid) {
            out.push(pname);
        }
    }
    out
}

/// Finds an executable in `PATH` or common macOS tool locations.
pub fn which(tool: &str) -> Option<String> {
    if tool.contains('/') {
        let p = Path::new(tool);
        if p.is_file() && is_executable(p) {
            return Some(tool.to_string());
        }
        return None;
    }
    let path_var = std::env::var("PATH").unwrap_or_default();
    let extra = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];
    for dir in path_var.split(':').chain(extra) {
        if dir.is_empty() {
            continue;
        }
        let cand = Path::new(dir).join(tool);
        if cand.is_file() && is_executable(&cand) {
            return Some(cand.to_string_lossy().into_owned());
        }
    }
    None
}

pub fn is_executable(path: &Path) -> bool {
    let Ok(cpath) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    // SAFETY: `access` inspects execute permission on NUL-terminated path.
    unsafe { libc::access(cpath.as_ptr(), libc::X_OK) == 0 }
}
