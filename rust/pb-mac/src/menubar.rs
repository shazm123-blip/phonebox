//! Native macOS Menu Bar (`NSStatusItem`, `NSMenuDelegate`, `NSApplicationDelegate`) and LaunchAgent login item.
//! Mirrors `Unix/MacMenuBar.cs` while replacing its 2 Hz poll loop with event-driven `[NSApp run]` + `menuWillOpen:`
//! for zero idle CPU and zero idle wakeups.

use std::ffi::{CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

pub const TAG_VERSION: i32 = 0;
pub const TAG_PHONE: i32 = 1;
pub const TAG_SETTINGS: i32 = 2;
pub const TAG_RESTART: i32 = 3;
pub const TAG_LOG: i32 = 4;
pub const TAG_CONFIG_DIR: i32 = 5;
pub const TAG_LOGIN: i32 = 6;
pub const TAG_QUIT: i32 = 7;

#[repr(C)]
struct PbMenuBarConfig {
    version_title: *const c_char,
    initial_phone_title: *const c_char,
    in_bundle: i32,
    ctx: *mut c_void,
    on_click: extern "C" fn(*mut c_void, i32),
    on_refresh: extern "C" fn(*mut c_void),
    on_terminate: extern "C" fn(*mut c_void) -> i32,
    on_reopen: extern "C" fn(*mut c_void),
}

unsafe extern "C" {
    fn pb_menubar_can_run() -> i32;
    fn pb_menubar_run(cfg: *const PbMenuBarConfig);
    fn pb_menubar_stop();
    fn pb_menubar_update_item(tag: i32, title_utf8: *const c_char, checked: i32, enabled: i32);
}

/// True when the current executable lives inside a macOS `.app` bundle (`*.app/Contents/MacOS/...`).
pub fn running_in_bundle() -> bool {
    std::env::current_exe()
        .ok()
        .is_some_and(|p| path_is_in_bundle(&p))
}

pub fn path_is_in_bundle(exe: &Path) -> bool {
    let s = exe.to_string_lossy();
    s.contains(".app/Contents/MacOS/")
}

/// Mirrors `MacMenuBar.Wanted`: enabled inside `PhoneBox.app` or with `--menu-bar`,
/// disabled by `--no-menu-bar` or non-empty `PHONEBOX_NO_MENU_BAR`.
pub fn wanted(args: &[String], in_bundle: bool, env_no_menu_bar: Option<&str>) -> bool {
    let has_no_flag = args.iter().any(|a| a == "--no-menu-bar");
    let has_env_off = env_no_menu_bar.is_some_and(|v| !v.is_empty());
    let has_flag = args.iter().any(|a| a == "--menu-bar");
    !has_no_flag && !has_env_off && (in_bundle || has_flag)
}

/// True when on the macOS main thread inside an active WindowServer GUI session.
pub fn can_run() -> bool {
    // SAFETY: pure C probe checking `pthread_main_np()` and `CGSessionCopyCurrentDictionary()`.
    unsafe { pb_menubar_can_run() != 0 }
}

/// Mirrors `MacMenuBar.PhoneTitle`.
pub fn phone_title(via: Option<&str>) -> String {
    match via {
        None => "Waiting for a phone…".to_string(),
        Some("USB") => "Phone connected".to_string(),
        Some(other) => format!("Phone connected ({other})"),
    }
}

/// Opens a URL, file, or folder via `/usr/bin/open` without blocking or leaking zombie children.
pub fn open_url(target: &str) {
    if let Ok(mut child) = Command::new("/usr/bin/open")
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        let _ = std::thread::Builder::new()
            .name("pb-open-reap".to_string())
            .stack_size(64 * 1024)
            .spawn(move || {
                let _ = child.wait();
            });
    }
}

/// Thread-safe wakeup to exit the running AppKit menu bar loop immediately.
pub fn stop() {
    // SAFETY: dispatches `stopMenuBar:` asynchronously on the main thread if running.
    unsafe { pb_menubar_stop() };
}

pub struct MenuBarCallbacks {
    pub version: String,
    pub in_bundle: bool,
    pub settings_url: String,
    pub log_path: String,
    pub config_dir: String,
    pub listener_status: Arc<dyn Fn() -> String + Send + Sync>,
    pub phone_via: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    pub on_restart: Arc<dyn Fn() + Send + Sync>,
    pub on_quit: Arc<dyn Fn() + Send + Sync>,
    /// Stops the server and waits up to 10s; returns `true` if restart is underway (`NSTerminateCancel`).
    pub on_system_terminate: Arc<dyn Fn() -> bool + Send + Sync>,
}

struct CallbackBox {
    cb: MenuBarCallbacks,
}

fn update_item(tag: i32, title: Option<&str>, checked: Option<bool>, enabled: Option<bool>) {
    let c_title = title.and_then(|t| CString::new(t).ok());
    let title_ptr = c_title.as_ref().map_or(std::ptr::null(), |c| c.as_ptr());
    let chk = checked.map_or(-1, |b| if b { 1 } else { 0 });
    let en = enabled.map_or(-1, |b| if b { 1 } else { 0 });
    // SAFETY: called on the main thread from AppKit's `menuWillOpen:` or initial setup.
    unsafe { pb_menubar_update_item(tag, title_ptr, chk, en) };
}

extern "C" fn trampoline_refresh(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is a valid `&CallbackBox` for the duration of `pb_menubar_run`.
    let state = unsafe { &*(ctx as *const CallbackBox) };
    let via = (state.cb.phone_via)();
    let status = format!(
        "{} · {}",
        phone_title(via.as_deref()),
        (state.cb.listener_status)()
    );
    update_item(TAG_PHONE, Some(&status), None, None);

    let other = login_item::other_login_item();
    let enabled_login = login_item::enabled();
    let login_title = if other {
        "Start at Login (set up by setup.sh)"
    } else {
        "Start at Login"
    };
    update_item(
        TAG_LOGIN,
        Some(login_title),
        Some(enabled_login || other),
        Some(state.cb.in_bundle && !other),
    );
}

extern "C" fn trampoline_click(ctx: *mut c_void, tag: i32) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` remains alive until `pb_menubar_run` returns.
    let state = unsafe { &*(ctx as *const CallbackBox) };
    match tag {
        TAG_SETTINGS => open_url(&state.cb.settings_url),
        TAG_RESTART => (state.cb.on_restart)(),
        TAG_LOG => open_url(&state.cb.log_path),
        TAG_CONFIG_DIR => open_url(&state.cb.config_dir),
        TAG_LOGIN => {
            if state.cb.in_bundle && !login_item::other_login_item() {
                let _ = login_item::set(!login_item::enabled());
            }
        }
        TAG_QUIT => (state.cb.on_quit)(),
        _ => {}
    }
}

extern "C" fn trampoline_terminate(ctx: *mut c_void) -> i32 {
    if ctx.is_null() {
        return 1;
    }
    // SAFETY: `ctx` remains alive until `pb_menubar_run` returns.
    let state = unsafe { &*(ctx as *const CallbackBox) };
    let restarting = (state.cb.on_system_terminate)();
    if restarting { 0 } else { 1 }
}

extern "C" fn trampoline_reopen(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` remains alive until `pb_menubar_run` returns.
    let state = unsafe { &*(ctx as *const CallbackBox) };
    open_url(&state.cb.settings_url);
}

/// Runs the native macOS menu bar event loop on the calling (main) thread until `stop()` or system terminate.
pub fn run(callbacks: MenuBarCallbacks) {
    let ver_title = CString::new(format!("PhoneBox {}", callbacks.version))
        .unwrap_or_else(|_| CString::new("PhoneBox").unwrap());
    let init_phone = CString::new("Waiting for a phone…").unwrap();
    let in_bundle = if callbacks.in_bundle { 1 } else { 0 };
    let boxed = Box::new(CallbackBox { cb: callbacks });
    let ctx_ptr = (&*boxed as *const CallbackBox) as *mut c_void;

    let cfg = PbMenuBarConfig {
        version_title: ver_title.as_ptr(),
        initial_phone_title: init_phone.as_ptr(),
        in_bundle,
        ctx: ctx_ptr,
        on_click: trampoline_click,
        on_refresh: trampoline_refresh,
        on_terminate: trampoline_terminate,
        on_reopen: trampoline_reopen,
    };

    // SAFETY: `cfg` and `boxed` stay alive and unmoved for the entire blocking call to `pb_menubar_run`.
    unsafe { pb_menubar_run(&cfg) };
    drop(boxed);
}

/// Mirrors `MacLoginItem` in `Unix/MacMenuBar.cs:299-327`.
pub mod login_item {
    use super::*;

    pub const LABEL: &str = "net.oxog.phonebox.app";
    pub const BUNDLE_ID: &str = "net.oxog.phonebox.agent";

    fn launch_agents_dir() -> PathBuf {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        home.join("Library").join("LaunchAgents")
    }

    pub fn plist_path() -> PathBuf {
        launch_agents_dir().join(format!("{LABEL}.plist"))
    }

    pub fn setup_script_plist_path() -> PathBuf {
        launch_agents_dir().join("net.oxog.phonebox.agent.plist")
    }

    pub fn enabled() -> bool {
        plist_path().is_file()
    }

    pub fn other_login_item() -> bool {
        setup_script_plist_path().is_file()
    }

    pub fn set(on: bool) -> std::io::Result<()> {
        let path = plist_path();
        if !on {
            if path.exists() {
                std::fs::remove_file(path)?;
            }
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, plist_text())
    }

    pub fn plist_text() -> String {
        format!(
            concat!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
                "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" ",
                "\"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
                "<plist version=\"1.0\"><dict>\n",
                "  <key>Label</key><string>{LABEL}</string>\n",
                "  <key>ProgramArguments</key><array><string>/usr/bin/open</string>",
                "<string>-b</string><string>{BUNDLE_ID}</string></array>\n",
                "  <key>RunAtLoad</key><true/>\n",
                "</dict></plist>\n"
            ),
            LABEL = LABEL,
            BUNDLE_ID = BUNDLE_ID
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wanted_matches_csharp_rules() {
        let none: Vec<String> = vec![];
        assert!(!wanted(&none, false, None));
        assert!(wanted(&none, true, None));
        assert!(wanted(&["--menu-bar".to_string()], false, None));
        assert!(!wanted(&["--no-menu-bar".to_string()], true, None));
        assert!(!wanted(&none, true, Some("1")));
        assert!(wanted(&none, true, Some("")));
    }

    #[test]
    fn phone_title_matches_csharp() {
        assert_eq!(phone_title(None), "Waiting for a phone…");
        assert_eq!(phone_title(Some("USB")), "Phone connected");
        assert_eq!(phone_title(Some("Wi-Fi")), "Phone connected (Wi-Fi)");
    }

    #[test]
    fn bundle_path_detection() {
        assert!(path_is_in_bundle(Path::new(
            "/Applications/PhoneBox.app/Contents/MacOS/PhoneBoxAgent"
        )));
        assert!(!path_is_in_bundle(Path::new(
            "/usr/local/bin/PhoneBoxAgent"
        )));
    }

    #[test]
    fn login_item_plist_contains_bundle_id() {
        let xml = login_item::plist_text();
        assert!(xml.contains("<string>net.oxog.phonebox.app</string>"));
        assert!(xml.contains("<string>/usr/bin/open</string>"));
        assert!(xml.contains("<string>net.oxog.phonebox.agent</string>"));
    }
}
