//! Native macOS Quartz keyboard/mouse synthesis, Trackpad WebSocket payload execution, and multi-finger gestures.
//!
//! Direct port of `Unix/MacKeyboard.cs`, `Unix/MacMouse.cs`, `Unix/MacGestures.cs`, `KeySender.cs`,
//! and `TrackpadHandler.cs` — all in-process via CoreGraphics / ApplicationServices / CoreDock.

use std::collections::HashMap;
use std::ffi::CString;
use std::path::Path;
use std::process::{Command, Stdio};
use std::ptr;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::util::{enabled_widgets, monotonic_ms, widget_bool, widget_type};

pub const ACCESSIBILITY_HINT: &str = "macOS refused: allow PhoneBoxAgent in System Settings › Privacy & Security › Accessibility. \
     If it is already listed, remove it there with − and add it again";

const HID_TAP: u32 = 0;
const UNIT_PIXEL: u32 = 0;
const LEFT_DOWN: u32 = 1;
const LEFT_UP: u32 = 2;
const RIGHT_DOWN: u32 = 3;
const RIGHT_UP: u32 = 4;
const MOVED: u32 = 5;
const LEFT_DRAGGED: u32 = 6;
const BUTTON_LEFT: u32 = 0;
const BUTTON_RIGHT: u32 = 1;
const FIELD_CLICK_STATE: u32 = 1;
const FIELD_DELTA_X: u32 = 4;
const FIELD_DELTA_Y: u32 = 5;

const UNITS_PER_PIXEL: i32 = 3;
const DOUBLE_CLICK_MS: i64 = 500;
const DOUBLE_CLICK_PIXELS: f64 = 5.0;

pub const RETURN_KEY: u16 = 36;
pub const TAB_KEY: u16 = 48;
pub const MAX_UNITS_PER_EVENT: usize = 20;

const FLAG_SHIFT: u64 = 0x20000;
const FLAG_CTRL: u64 = 0x40000;
const FLAG_ALT: u64 = 0x80000;
const FLAG_CMD: u64 = 0x100000;
const CF_STRING_ENCODING_UTF8: u32 = 0x08000100;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct CGRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn CGEventCreate(source: *const libc::c_void) -> *mut libc::c_void;
    fn CGEventGetLocation(ev: *const libc::c_void) -> CGPoint;
    fn CGEventCreateMouseEvent(
        source: *const libc::c_void,
        mouse_type: u32,
        mouse_cursor_position: CGPoint,
        mouse_button: u32,
    ) -> *mut libc::c_void;
    fn CGEventCreateScrollWheelEvent2(
        source: *const libc::c_void,
        units: u32,
        wheel_count: u32,
        wheel1: i32,
        wheel2: i32,
        wheel3: i32,
    ) -> *mut libc::c_void;
    fn CGEventCreateKeyboardEvent(
        source: *const libc::c_void,
        virtual_key: u16,
        key_down: bool,
    ) -> *mut libc::c_void;
    fn CGEventKeyboardSetUnicodeString(
        ev: *mut libc::c_void,
        string_length: usize,
        unicode_string: *const u16,
    );
    fn CGEventSetFlags(ev: *mut libc::c_void, flags: u64);
    fn CGEventSetIntegerValueField(ev: *mut libc::c_void, field: u32, value: i64);
    fn CGEventPost(tap: u32, ev: *mut libc::c_void);
    fn CGGetActiveDisplayList(
        max_displays: u32,
        active_displays: *mut u32,
        display_count: *mut u32,
    ) -> i32;
    fn CGDisplayBounds(display: u32) -> CGRect;
    fn CFStringCreateWithCString(
        alloc: *const libc::c_void,
        c_str: *const libc::c_char,
        encoding: u32,
    ) -> *const libc::c_void;
    fn CFRelease(cf: *const libc::c_void);
    fn CoreDockSendNotification(notification: *const libc::c_void, unused: isize);
}

pub fn is_accessibility_trusted() -> bool {
    // SAFETY: Read-only TCC Accessibility check.
    unsafe { AXIsProcessTrusted() != 0 }
}

fn require_accessibility() -> Result<(), String> {
    if is_accessibility_trusted() {
        Ok(())
    } else {
        Err(ACCESSIBILITY_HINT.to_string())
    }
}

// --------------------------------------------------------------------------- Keyboard

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextPiece {
    pub text: Option<Vec<u16>>,
    pub key: u16,
}

/// Splits text into <=20 UTF-16 unit chunks without breaking surrogate pairs, with Return/Tab as dedicated keys.
pub fn split_text_pieces(text: &str) -> Vec<TextPiece> {
    let mut pieces = Vec::new();
    let mut run: Vec<u16> = Vec::new();
    let flush = |run: &mut Vec<u16>, pieces: &mut Vec<TextPiece>| {
        if !run.is_empty() {
            pieces.push(TextPiece {
                text: Some(std::mem::take(run)),
                key: 0,
            });
        }
    };

    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            flush(&mut run, &mut pieces);
            pieces.push(TextPiece {
                text: None,
                key: RETURN_KEY,
            });
            continue;
        }
        if ch == '\n' {
            flush(&mut run, &mut pieces);
            pieces.push(TextPiece {
                text: None,
                key: RETURN_KEY,
            });
            continue;
        }
        if ch == '\t' {
            flush(&mut run, &mut pieces);
            pieces.push(TextPiece {
                text: None,
                key: TAB_KEY,
            });
            continue;
        }
        let mut buf = [0u16; 2];
        let units = ch.encode_utf16(&mut buf);
        if run.len() + units.len() > MAX_UNITS_PER_EVENT {
            flush(&mut run, &mut pieces);
        }
        run.extend_from_slice(units);
    }
    flush(&mut run, &mut pieces);
    pieces
}

fn post_key_unicode(key: u16, down: bool, units: Option<&[u16]>, flags: u64) -> Result<(), String> {
    // SAFETY: CoreGraphics allocates a keyboard CGEvent released via CFRelease below.
    let ev = unsafe { CGEventCreateKeyboardEvent(ptr::null(), key, down) };
    if ev.is_null() {
        return Err("macOS could not create the keyboard event".to_string());
    }
    unsafe {
        CGEventSetFlags(ev, flags);
        if let Some(u) = units {
            CGEventKeyboardSetUnicodeString(ev, u.len(), u.as_ptr());
        }
        CGEventPost(HID_TAP, ev);
        CFRelease(ev.cast());
    }
    Ok(())
}

/// Types arbitrary Unicode text via Quartz `CGEventKeyboardSetUnicodeString` (`MacKeyboard.TypeText`).
pub fn type_text(text: &str) -> Result<(), String> {
    require_accessibility()?;
    for piece in split_text_pieces(text) {
        let slice = piece.text.as_deref();
        post_key_unicode(piece.key, true, slice, 0)?;
        post_key_unicode(piece.key, false, slice, 0)?;
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

/// Presses a macOS virtual key code with Quartz modifier flags.
pub fn send_mac_keycode(code: u16, flags: u64) -> Result<(), String> {
    require_accessibility()?;
    post_key_unicode(code, true, None, flags)?;
    post_key_unicode(code, false, None, flags)?;
    Ok(())
}

fn normalize_key(raw: &str) -> String {
    let low = raw.trim().to_ascii_lowercase();
    for prefix in ["numpad_", "numpad", "num_", "num", "kp_", "kp"] {
        if let Some(rest) = low.strip_prefix(prefix) {
            let mapped = match rest {
                r if r.len() == 1 && r.as_bytes()[0].is_ascii_digit() => Some(r),
                "enter" | "return" => Some("enter"),
                "add" | "plus" => Some("add"),
                "subtract" | "sub" | "minus" => Some("subtract"),
                "multiply" | "mul" | "times" | "*" => Some("multiply"),
                "divide" | "div" | "slash" | "/" => Some("divide"),
                "decimal" | "dec" | "period" | "dot" | "." | "comma" | "separator" => {
                    Some("decimal")
                }
                _ => None,
            };
            if let Some(name) = mapped {
                return format!("numpad{name}");
            }
        }
    }
    match low.as_str() {
        "control" | "ctl" => "ctrl".to_string(),
        "cmd" | "command" | "super" | "meta" | "windows" | "⌘" => "win".to_string(),
        "option" | "opt" | "⌥" => "alt".to_string(),
        "return" => "enter".to_string(),
        "escape" => "esc".to_string(),
        "del" => "delete".to_string(),
        "bksp" => "backspace".to_string(),
        "pgup" => "pageup".to_string(),
        "pgdn" | "pagedn" => "pagedown".to_string(),
        "prtsc" | "print" => "printscreen".to_string(),
        "play" | "pause" | "play/pause" => "playpause".to_string(),
        "next" => "nexttrack".to_string(),
        "prev" | "previous" => "prevtrack".to_string(),
        "volup" => "volumeup".to_string(),
        "voldown" => "volumedown".to_string(),
        "[" | "openbracket" => "bracketleft".to_string(),
        "]" | "closebracket" => "bracketright".to_string(),
        _ => low,
    }
}

fn is_modifier(k: &str) -> bool {
    matches!(k, "ctrl" | "shift" | "alt" | "win")
}

/// Maps normalized key names to macOS ANSI virtual key codes (HIToolbox/Events.h).
pub fn mac_key_code(k: &str) -> Option<i32> {
    match k {
        "a" => Some(0),
        "s" => Some(1),
        "d" => Some(2),
        "f" => Some(3),
        "h" => Some(4),
        "g" => Some(5),
        "z" => Some(6),
        "x" => Some(7),
        "c" => Some(8),
        "v" => Some(9),
        "b" => Some(11),
        "q" => Some(12),
        "w" => Some(13),
        "e" => Some(14),
        "r" => Some(15),
        "y" => Some(16),
        "t" => Some(17),
        "1" => Some(18),
        "2" => Some(19),
        "3" => Some(20),
        "4" => Some(21),
        "6" => Some(22),
        "5" => Some(23),
        "equals" => Some(24),
        "9" => Some(25),
        "7" => Some(26),
        "minus" => Some(27),
        "8" => Some(28),
        "0" => Some(29),
        "bracketright" => Some(30),
        "o" => Some(31),
        "u" => Some(32),
        "bracketleft" => Some(33),
        "i" => Some(34),
        "p" => Some(35),
        "enter" => Some(36),
        "l" => Some(37),
        "j" => Some(38),
        "k" => Some(40),
        "semicolon" => Some(41),
        "comma" => Some(43),
        "slash" => Some(44),
        "n" => Some(45),
        "m" => Some(46),
        "period" => Some(47),
        "tab" => Some(48),
        "space" => Some(49),
        "backspace" => Some(51),
        "esc" => Some(53),
        "numpaddecimal" => Some(65),
        "numpadmultiply" => Some(67),
        "numpadadd" => Some(69),
        "numpaddivide" => Some(75),
        "numpadenter" => Some(76),
        "numpadsubtract" => Some(78),
        "numpad0" => Some(82),
        "numpad1" => Some(83),
        "numpad2" => Some(84),
        "numpad3" => Some(85),
        "numpad4" => Some(86),
        "numpad5" => Some(87),
        "numpad6" => Some(88),
        "numpad7" => Some(89),
        "numpad8" => Some(91),
        "numpad9" => Some(92),
        "printscreen" => Some(105),
        "insert" => Some(114),
        "home" => Some(115),
        "pageup" => Some(116),
        "delete" => Some(117),
        "end" => Some(119),
        "pagedown" => Some(121),
        "left" => Some(123),
        "right" => Some(124),
        "down" => Some(125),
        "up" => Some(126),
        "playpause" | "nexttrack" | "prevtrack" | "mute" | "volumeup" | "volumedown" => Some(-1),
        f if f.starts_with('f') && f.len() >= 2 => match f[1..].parse::<u32>().ok()? {
            1 => Some(122),
            2 => Some(120),
            3 => Some(99),
            4 => Some(118),
            5 => Some(96),
            6 => Some(97),
            7 => Some(98),
            8 => Some(100),
            9 => Some(101),
            10 => Some(109),
            11 => Some(103),
            12 => Some(111),
            13 => Some(105),
            14 => Some(107),
            15 => Some(113),
            16 => Some(106),
            17 => Some(64),
            18 => Some(79),
            19 => Some(80),
            20 => Some(90),
            _ => None,
        },
        _ => None,
    }
}

/// Parses `"Ctrl+Shift+M, Win+D"` into normalized combos (`KeySender.Parse`).
pub fn parse_key_spec(spec: &str) -> Result<Vec<Vec<String>>, String> {
    let mut combos = Vec::new();
    for part in spec.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let keys: Vec<String> = p
            .split('+')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(normalize_key)
            .collect();
        if keys.is_empty() {
            continue;
        }
        let non_mods = keys.iter().filter(|k| !is_modifier(k)).count();
        if non_mods > 1 {
            return Err(format!(
                "\"{p}\" has more than one key besides Ctrl / Shift / Alt / Win"
            ));
        }
        for k in &keys {
            if !is_modifier(k) && mac_key_code(k).is_none() {
                return Err(format!("unknown key \"{k}\""));
            }
        }
        combos.push(keys);
    }
    if combos.is_empty() {
        return Err("no keys given".to_string());
    }
    Ok(combos)
}

/// Sends one or more key combos natively via Quartz `CGEventCreateKeyboardEvent` (`KeySender.SendKeys`).
pub fn send_keys(spec: &str) -> Result<(), String> {
    let combos = parse_key_spec(spec)?;
    let count = combos.len();
    for (idx, combo) in combos.into_iter().enumerate() {
        let mut flags = 0u64;
        let mut main_key: Option<String> = None;
        for k in combo {
            match k.as_str() {
                "ctrl" => flags |= FLAG_CTRL,
                "shift" => flags |= FLAG_SHIFT,
                "alt" => flags |= FLAG_ALT,
                "win" => flags |= FLAG_CMD,
                _ => main_key = Some(k),
            }
        }
        let Some(k) = main_key else {
            return Err("only modifier keys given".to_string());
        };
        let code = mac_key_code(&k).ok_or_else(|| format!("unknown key \"{k}\""))?;
        if code < 0 {
            return Err(format!("{k} cannot be sent on macOS"));
        }
        send_mac_keycode(code as u16, flags)?;
        if count > 1 && idx + 1 < count {
            std::thread::sleep(Duration::from_millis(60));
        }
    }
    Ok(())
}

// --------------------------------------------------------------------------- Mouse

struct MouseState {
    left_down: bool,
    clicks: i32,
    last_click_at: i64,
    last_click_x: f64,
    last_click_y: f64,
    scroll_v: i32,
    scroll_h: i32,
}

fn mouse_state() -> &'static Mutex<MouseState> {
    static STATE: OnceLock<Mutex<MouseState>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(MouseState {
            left_down: false,
            clicks: 0,
            last_click_at: 0,
            last_click_x: 0.0,
            last_click_y: 0.0,
            scroll_v: 0,
            scroll_h: 0,
        })
    })
}

pub fn take_scroll_pixels(remainder: &mut i32, delta: i32) -> i32 {
    *remainder += delta;
    let pixels = *remainder / UNITS_PER_PIXEL;
    *remainder -= pixels * UNITS_PER_PIXEL;
    pixels
}

pub fn next_click_count(previous: i32, since_last_ms: i64, distance: f64) -> i32 {
    if (1..3).contains(&previous)
        && since_last_ms <= DOUBLE_CLICK_MS
        && distance <= DOUBLE_CLICK_PIXELS
    {
        previous + 1
    } else {
        1
    }
}

/// Clamps `(x, y)` to the closest point inside active macOS displays (`MacMouse.Clamp`).
pub fn clamp_to_displays(x: f64, y: f64, displays: &[(f64, f64, f64, f64)]) -> (f64, f64) {
    if displays.is_empty() {
        return (x, y);
    }
    let mut best = (x, y);
    let mut best_dist = f64::MAX;
    for &(dx, dy, dw, dh) in displays {
        let cx = x.clamp(dx, dx + (dw - 1.0).max(0.0));
        let cy = y.clamp(dy, dy + (dh - 1.0).max(0.0));
        let dist = (cx - x).powi(2) + (cy - y).powi(2);
        if dist < best_dist {
            best_dist = dist;
            best = (cx, cy);
        }
        if dist == 0.0 {
            break;
        }
    }
    best
}

fn active_displays() -> Vec<(f64, f64, f64, f64)> {
    let mut ids = [0u32; 16];
    let mut count = 0u32;
    // SAFETY: CoreGraphics writes up to 16 display IDs.
    if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) } != 0 {
        return Vec::new();
    }
    let n = (count as usize).min(ids.len());
    ids[..n]
        .iter()
        .map(|&id| {
            let r = unsafe { CGDisplayBounds(id) };
            (r.x, r.y, r.width, r.height)
        })
        .collect()
}

fn cursor_location() -> (f64, f64) {
    // SAFETY: Creates a null-source event to read current global cursor location.
    let ev = unsafe { CGEventCreate(ptr::null()) };
    if ev.is_null() {
        return (0.0, 0.0);
    }
    let p = unsafe {
        let loc = CGEventGetLocation(ev.cast());
        CFRelease(ev.cast());
        loc
    };
    (p.x, p.y)
}

fn post_event(
    ev: *mut libc::c_void,
    configure: impl FnOnce(*mut libc::c_void),
) -> Result<(), String> {
    if ev.is_null() {
        return Err("macOS could not create the mouse event".to_string());
    }
    configure(ev);
    unsafe {
        CGEventPost(HID_TAP, ev);
        CFRelease(ev.cast());
    }
    Ok(())
}

fn press_left_locked(st: &mut MouseState, down: bool) -> Result<(), String> {
    let (x, y) = cursor_location();
    if down {
        let now = monotonic_ms();
        let dist = ((x - st.last_click_x).powi(2) + (y - st.last_click_y).powi(2)).sqrt();
        st.clicks = next_click_count(st.clicks, now - st.last_click_at, dist);
        st.last_click_at = now;
        st.last_click_x = x;
        st.last_click_y = y;
    }
    st.left_down = down;
    let clicks = st.clicks as i64;
    let ty = if down { LEFT_DOWN } else { LEFT_UP };
    let ev = unsafe { CGEventCreateMouseEvent(ptr::null(), ty, CGPoint { x, y }, BUTTON_LEFT) };
    post_event(ev, |e| unsafe {
        CGEventSetIntegerValueField(e, FIELD_CLICK_STATE, clicks);
    })
}

pub fn mouse_move(dx: i32, dy: i32) -> Result<(), String> {
    let st = mouse_state().lock().unwrap_or_else(|e| e.into_inner());
    require_accessibility()?;
    let (x, y) = cursor_location();
    let (nx, ny) = clamp_to_displays(x + dx as f64, y + dy as f64, &active_displays());
    let ty = if st.left_down { LEFT_DRAGGED } else { MOVED };
    let ev =
        unsafe { CGEventCreateMouseEvent(ptr::null(), ty, CGPoint { x: nx, y: ny }, BUTTON_LEFT) };
    post_event(ev, |e| unsafe {
        CGEventSetIntegerValueField(e, FIELD_DELTA_X, (nx - x).round() as i64);
        CGEventSetIntegerValueField(e, FIELD_DELTA_Y, (ny - y).round() as i64);
    })
}

pub fn mouse_click() -> Result<(), String> {
    let mut st = mouse_state().lock().unwrap_or_else(|e| e.into_inner());
    require_accessibility()?;
    press_left_locked(&mut st, true)?;
    press_left_locked(&mut st, false)
}

pub fn mouse_down() -> Result<(), String> {
    let mut st = mouse_state().lock().unwrap_or_else(|e| e.into_inner());
    require_accessibility()?;
    if !st.left_down {
        press_left_locked(&mut st, true)?;
    }
    Ok(())
}

pub fn mouse_up() -> Result<(), String> {
    let mut st = mouse_state().lock().unwrap_or_else(|e| e.into_inner());
    require_accessibility()?;
    if st.left_down {
        press_left_locked(&mut st, false)?;
    }
    Ok(())
}

pub fn mouse_right_click() -> Result<(), String> {
    let _st = mouse_state().lock().unwrap_or_else(|e| e.into_inner());
    require_accessibility()?;
    let (x, y) = cursor_location();
    for ty in [RIGHT_DOWN, RIGHT_UP] {
        let ev =
            unsafe { CGEventCreateMouseEvent(ptr::null(), ty, CGPoint { x, y }, BUTTON_RIGHT) };
        post_event(ev, |e| unsafe {
            CGEventSetIntegerValueField(e, FIELD_CLICK_STATE, 1);
        })?;
    }
    Ok(())
}

pub fn mouse_scroll(delta: i32) -> Result<(), String> {
    let mut st = mouse_state().lock().unwrap_or_else(|e| e.into_inner());
    require_accessibility()?;
    let n = take_scroll_pixels(&mut st.scroll_v, delta);
    if n != 0 {
        let ev = unsafe { CGEventCreateScrollWheelEvent2(ptr::null(), UNIT_PIXEL, 2, n, 0, 0) };
        post_event(ev, |_| {})?;
    }
    Ok(())
}

pub fn mouse_hscroll(delta: i32) -> Result<(), String> {
    let mut st = mouse_state().lock().unwrap_or_else(|e| e.into_inner());
    require_accessibility()?;
    let n = take_scroll_pixels(&mut st.scroll_h, delta);
    if n != 0 {
        let ev = unsafe { CGEventCreateScrollWheelEvent2(ptr::null(), UNIT_PIXEL, 2, 0, -n, 0) };
        post_event(ev, |_| {})?;
    }
    Ok(())
}

// --------------------------------------------------------------------------- Multi-finger Gestures

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GestureAction {
    None,
    MissionControl,
    AppExpose,
    ShowDesktop,
    Apps,
    SpaceLeft,
    SpaceRight,
    Back,
    Forward,
}

pub fn is_gesture(name: &str) -> bool {
    matches!(
        name,
        "swipe3up"
            | "swipe3down"
            | "swipe3left"
            | "swipe3right"
            | "swipe4up"
            | "swipe4down"
            | "swipe4left"
            | "swipe4right"
            | "spread"
            | "pinch"
    )
}

/// Resolves a trackpad gesture name under macOS Trackpad & Dock settings (`MacGestures.Resolve`).
pub fn resolve_gesture(
    kind: &str,
    trackpad: impl Fn(&str) -> Option<i32>,
    dock: impl Fn(&str) -> Option<bool>,
) -> GestureAction {
    let on = |key: &str, when_missing: bool| {
        trackpad(key).unwrap_or(if when_missing { 2 } else { 0 }) == 2
    };
    let switch = |key: &str| dock(key).unwrap_or(true);

    match kind {
        "spread" | "pinch" => {
            if !on("TrackpadFourFingerPinchGesture", true)
                && !on("TrackpadFiveFingerPinchGesture", true)
            {
                return GestureAction::None;
            }
            if kind == "spread" {
                if switch("showDesktopGestureEnabled") {
                    GestureAction::ShowDesktop
                } else {
                    GestureAction::None
                }
            } else if switch("showLaunchpadGestureEnabled") {
                GestureAction::Apps
            } else {
                GestureAction::None
            }
        }
        "swipe3up" | "swipe4up" => {
            let three = kind == "swipe3up";
            let key = if three {
                "TrackpadThreeFingerVertSwipeGesture"
            } else {
                "TrackpadFourFingerVertSwipeGesture"
            };
            if on(key, !three) && switch("showMissionControlGestureEnabled") {
                GestureAction::MissionControl
            } else {
                GestureAction::None
            }
        }
        "swipe3down" | "swipe4down" => {
            let three = kind == "swipe3down";
            let key = if three {
                "TrackpadThreeFingerVertSwipeGesture"
            } else {
                "TrackpadFourFingerVertSwipeGesture"
            };
            if on(key, !three) && switch("showAppExposeGestureEnabled") {
                GestureAction::AppExpose
            } else {
                GestureAction::None
            }
        }
        "swipe3left" | "swipe3right" | "swipe4left" | "swipe4right" => {
            let three = kind.starts_with("swipe3");
            let left = kind.ends_with("left");
            let key = if three {
                "TrackpadThreeFingerHorizSwipeGesture"
            } else {
                "TrackpadFourFingerHorizSwipeGesture"
            };
            let horiz = trackpad(key).unwrap_or(if three { 0 } else { 2 });
            match horiz {
                2 => {
                    if left {
                        GestureAction::SpaceRight
                    } else {
                        GestureAction::SpaceLeft
                    }
                }
                1 if three => {
                    if left {
                        GestureAction::Forward
                    } else {
                        GestureAction::Back
                    }
                }
                _ => GestureAction::None,
            }
        }
        _ => GestureAction::None,
    }
}

fn send_dock_notification(name: &str) -> bool {
    let Ok(cstr) = CString::new(name) else {
        return false;
    };
    // SAFETY: Creates a CFString, dispatches CoreDock notification, then releases CFString.
    unsafe {
        let cf = CFStringCreateWithCString(ptr::null(), cstr.as_ptr(), CF_STRING_ENCODING_UTF8);
        if cf.is_null() {
            return false;
        }
        CoreDockSendNotification(cf, 0);
        CFRelease(cf);
    }
    true
}

fn read_defaults_map(domain: &str) -> HashMap<String, i32> {
    let mut map = HashMap::new();
    let Ok(out) = Command::new("/usr/bin/defaults")
        .args(["read", domain])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    else {
        return map;
    };
    if !out.status.success() {
        return map;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let trimmed = line.trim();
        let Some((lhs, rhs)) = trimmed.split_once('=') else {
            continue;
        };
        let key = lhs.trim().trim_matches('"');
        let val_str = rhs.trim().trim_end_matches(';').trim();
        if let Ok(v) = val_str.parse::<i32>() {
            map.insert(key.to_string(), v);
        }
    }
    map
}

struct GesturePrefs {
    read_at: i64,
    last_run_at: i64,
    trackpad: HashMap<String, i32>,
    dock: HashMap<String, i32>,
}

fn gesture_prefs() -> &'static Mutex<GesturePrefs> {
    static PREFS: OnceLock<Mutex<GesturePrefs>> = OnceLock::new();
    PREFS.get_or_init(|| {
        Mutex::new(GesturePrefs {
            read_at: 0,
            last_run_at: 0,
            trackpad: HashMap::new(),
            dock: HashMap::new(),
        })
    })
}

pub fn run_gesture(kind: &str) -> bool {
    if !is_gesture(kind) {
        return false;
    }
    let (trackpad, dock) = {
        let mut st = gesture_prefs().lock().unwrap_or_else(|e| e.into_inner());
        let now = monotonic_ms();
        if now - st.last_run_at < 350 {
            return false;
        }
        st.last_run_at = now;
        if st.read_at == 0 || now - st.read_at >= 2_000 {
            st.read_at = now;
            let mut merged = read_defaults_map("com.apple.AppleMultitouchTrackpad");
            for (k, v) in read_defaults_map("com.apple.driver.AppleBluetoothMultitouch.trackpad") {
                merged.entry(k).or_insert(v);
            }
            st.trackpad = merged;
            st.dock = read_defaults_map("com.apple.dock");
        }
        (st.trackpad.clone(), st.dock.clone())
    };

    let action = resolve_gesture(
        kind,
        |k| trackpad.get(k).copied(),
        |k| dock.get(k).map(|&v| v != 0),
    );
    match action {
        GestureAction::MissionControl => Command::new("/usr/bin/open")
            .args(["-a", "Mission Control"])
            .status()
            .is_ok_and(|s| s.success()),
        GestureAction::Apps => {
            let app = if Path::new("/System/Applications/Apps.app/Contents/Info.plist").is_file() {
                "Apps"
            } else {
                "Launchpad"
            };
            Command::new("/usr/bin/open")
                .args(["-a", app])
                .status()
                .is_ok_and(|s| s.success())
        }
        GestureAction::AppExpose => {
            send_dock_notification("com.apple.expose.front.awake") || send_keys("ctrl+down").is_ok()
        }
        GestureAction::ShowDesktop => {
            send_dock_notification("com.apple.showdesktop.awake") || send_keys("f11").is_ok()
        }
        GestureAction::SpaceLeft => send_mac_keycode(123, FLAG_CTRL).is_ok(),
        GestureAction::SpaceRight => send_mac_keycode(124, FLAG_CTRL).is_ok(),
        GestureAction::Back => send_keys("win+[").is_ok(),
        GestureAction::Forward => send_keys("win+]").is_ok(),
        GestureAction::None => false,
    }
}

// --------------------------------------------------------------------------- Trackpad Handler

#[derive(Debug, Clone, Deserialize)]
pub struct TrackpadPayload {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub action: Option<String>,
    pub dx: Option<f64>,
    pub dy: Option<f64>,
    pub delta: Option<f64>,
}

const MAX_MOVE_DELTA: i32 = 500;
const MAX_SCROLL_DELTA: i32 = 1000;

pub fn trackpad_allowed(cfg: &Map<String, Value>) -> bool {
    enabled_widgets(cfg)
        .into_iter()
        .any(|w| widget_type(w) == "trackpad" && widget_bool(w, "control") == Some(true))
}

fn clamp_opt(v: Option<f64>, max_abs: i32) -> i32 {
    match v {
        Some(n) if n.is_finite() => (n.round() as i32).clamp(-max_abs, max_abs),
        _ => 0,
    }
}

pub fn execute_trackpad(msg: &TrackpadPayload) -> Result<(), String> {
    let raw = msg.kind.as_deref().or(msg.action.as_deref()).unwrap_or("");
    let action = raw.to_ascii_lowercase();
    match action.as_str() {
        "move" => {
            let dx = clamp_opt(msg.dx, MAX_MOVE_DELTA);
            let dy = clamp_opt(msg.dy, MAX_MOVE_DELTA);
            if dx != 0 || dy != 0 {
                mouse_move(dx, dy)?;
            }
            Ok(())
        }
        "click" => mouse_click(),
        "mousedown" | "down" => mouse_down(),
        "mouseup" | "up" => mouse_up(),
        "rightclick" => mouse_right_click(),
        "scroll" => {
            let delta = clamp_opt(msg.delta.or(msg.dy), MAX_SCROLL_DELTA);
            let h_delta = clamp_opt(msg.dx, MAX_SCROLL_DELTA);
            if h_delta != 0 {
                mouse_hscroll(h_delta)?;
            }
            if delta != 0 {
                mouse_scroll(delta)?;
            }
            Ok(())
        }
        "hscroll" => {
            let h_delta = clamp_opt(msg.delta.or(msg.dx), MAX_SCROLL_DELTA);
            if h_delta != 0 {
                mouse_hscroll(h_delta)?;
            }
            Ok(())
        }
        other => {
            if is_gesture(other) {
                let g = other.to_string();
                std::thread::spawn(move || {
                    let _ = run_gesture(&g);
                });
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_text_pieces_respects_20_utf16_limit_and_newlines() {
        let pieces = split_text_pieces("hello\r\nworld\t!");
        assert_eq!(pieces.len(), 5);
        assert_eq!(pieces[1].key, RETURN_KEY);
        assert_eq!(pieces[3].key, TAB_KEY);

        // 15 emojis = 30 UTF-16 code units -> must split without breaking surrogate pairs (10 + 5)
        let emojis = "😀".repeat(15);
        let ep = split_text_pieces(&emojis);
        assert_eq!(ep.len(), 2);
        assert_eq!(ep[0].text.as_ref().unwrap().len(), 20);
        assert_eq!(ep[1].text.as_ref().unwrap().len(), 10);
    }

    #[test]
    fn parse_key_spec_normalizes_modifiers_and_numpad() {
        let combos = parse_key_spec("Cmd+Shift+M, kp_3, Option+[").unwrap();
        assert_eq!(combos[0], vec!["win", "shift", "m"]);
        assert_eq!(combos[1], vec!["numpad3"]);
        assert_eq!(combos[2], vec!["alt", "bracketleft"]);
        assert!(parse_key_spec("ctrl+a+b").is_err());
        assert!(parse_key_spec("unknownkey").is_err());
    }

    #[test]
    fn clamp_to_displays_keeps_pointer_on_screen() {
        let displays = vec![(0.0, 0.0, 1440.0, 900.0), (1440.0, 0.0, 1920.0, 1080.0)];
        assert_eq!(clamp_to_displays(-10.0, 50.0, &displays), (0.0, 50.0));
        assert_eq!(clamp_to_displays(5000.0, 500.0, &displays), (3359.0, 500.0));
        assert_eq!(
            clamp_to_displays(1000.0, 1000.0, &displays),
            (1000.0, 899.0)
        );
    }

    #[test]
    fn resolve_gesture_matches_macos_defaults() {
        assert_eq!(
            resolve_gesture("swipe4up", |_| None, |_| None),
            GestureAction::MissionControl
        );
        assert_eq!(
            resolve_gesture("swipe3up", |_| None, |_| None),
            GestureAction::None
        );
        assert_eq!(
            resolve_gesture("swipe4left", |_| None, |_| None),
            GestureAction::SpaceRight
        );
        assert_eq!(
            resolve_gesture("spread", |_| None, |_| None),
            GestureAction::ShowDesktop
        );
        assert_eq!(
            resolve_gesture("pinch", |_| None, |_| Some(false)),
            GestureAction::None
        );
    }

    #[test]
    fn mouse_click_and_scroll_math() {
        assert_eq!(next_click_count(1, 100, 1.0), 2);
        assert_eq!(next_click_count(2, 100, 1.0), 3);
        assert_eq!(next_click_count(3, 100, 1.0), 1);
        assert_eq!(next_click_count(1, 600, 1.0), 1);

        let mut rem = 0;
        assert_eq!(take_scroll_pixels(&mut rem, 2), 0);
        assert_eq!(take_scroll_pixels(&mut rem, 2), 1);
        assert_eq!(rem, 1);
    }
}
