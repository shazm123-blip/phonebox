//! Native macOS console session lock detector (`agent/PhoneBox.Agent/SessionLockMonitor.cs`).

use std::ffi::{c_char, c_void};
use std::ptr;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGSessionCopyCurrentDictionary() -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const c_char,
        encoding: u32,
    ) -> *const c_void;
    fn CFDictionaryGetValue(the_dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFGetTypeID(cf: *const c_void) -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFBooleanGetValue(boolean: *const c_void) -> u8;
    fn CFRelease(cf: *const c_void);
}

fn get_bool(dict: *const c_void, name: &std::ffi::CStr) -> Option<bool> {
    // SAFETY: creates a temporary CFString key and releases it before returning.
    let key =
        unsafe { CFStringCreateWithCString(ptr::null(), name.as_ptr(), K_CF_STRING_ENCODING_UTF8) };
    if key.is_null() {
        return None;
    }
    let val = unsafe { CFDictionaryGetValue(dict, key) };
    let res = if !val.is_null() && unsafe { CFGetTypeID(val) == CFBooleanGetTypeID() } {
        Some(unsafe { CFBooleanGetValue(val) != 0 })
    } else {
        None
    };
    unsafe { CFRelease(key) };
    res
}

/// Returns `Some(true)` when locked, `Some(false)` when unlocked, or `None` outside a GUI session.
pub fn is_session_locked() -> Option<bool> {
    // SAFETY: returns owned CFDictionaryRef or NULL; released below.
    let dict = unsafe { CGSessionCopyCurrentDictionary() };
    if dict.is_null() {
        return None;
    }
    let on_console = get_bool(dict, c"kCGSSessionOnConsoleKey");
    let screen_locked = get_bool(dict, c"CGSSessionScreenIsLocked");
    unsafe { CFRelease(dict) };
    Some(on_console == Some(false) || screen_locked == Some(true))
}
