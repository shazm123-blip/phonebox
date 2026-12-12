//! Native macOS `.app` bundle icon extraction via `plist` + `ImageIO.framework` (`CGImageSource` -> PNG).
//! Eliminates `/usr/bin/plutil` and `/usr/bin/sips` subprocesses; keeps `/usr/bin/qlmanage` only as a
//! rare on-demand fallback for asset-catalog-only apps with no `.icns`.

use std::ffi::{c_char, c_void};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CF_NUMBER_SINT32_TYPE: isize = 3;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataCreate(alloc: *const c_void, bytes: *const u8, length: isize) -> *const c_void;
    fn CFDataCreateMutable(alloc: *const c_void, capacity: isize) -> *mut c_void;
    fn CFDataGetLength(the_data: *const c_void) -> isize;
    fn CFDataGetBytePtr(the_data: *const c_void) -> *const u8;
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const c_char,
        encoding: u32,
    ) -> *const c_void;
    fn CFNumberCreate(
        alloc: *const c_void,
        the_type: isize,
        value_ptr: *const c_void,
    ) -> *const c_void;
    fn CFDictionaryCreate(
        alloc: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *const c_void;
    fn CFRelease(cf: *const c_void);
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithData(data: *const c_void, options: *const c_void) -> *const c_void;
    fn CGImageSourceCreateThumbnailAtIndex(
        isrc: *const c_void,
        index: usize,
        options: *const c_void,
    ) -> *const c_void;
    fn CGImageDestinationCreateWithData(
        data: *mut c_void,
        uti: *const c_void,
        count: usize,
        options: *const c_void,
    ) -> *const c_void;
    fn CGImageDestinationAddImage(
        idst: *const c_void,
        image: *const c_void,
        properties: *const c_void,
    );
    fn CGImageDestinationFinalize(idst: *const c_void) -> u8;
    static kCGImageSourceCreateThumbnailFromImageAlways: *const c_void;
    static kCGImageSourceCreateThumbnailWithTransform: *const c_void;
    static kCGImageSourceThumbnailMaxPixelSize: *const c_void;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGImageRelease(image: *const c_void);
}

/// Converts any macOS-supported image/icon bytes (`.icns`, `.png`, `.tiff`) to a resized PNG in-process.
pub fn rasterize_to_png(input_bytes: &[u8], max_px: i32) -> Option<Vec<u8>> {
    if input_bytes.is_empty() {
        return None;
    }
    // SAFETY: every owned CoreFoundation / ImageIO / CoreGraphics handle is explicitly released.
    unsafe {
        let cf_data = CFDataCreate(
            ptr::null(),
            input_bytes.as_ptr(),
            input_bytes.len() as isize,
        );
        if cf_data.is_null() {
            return None;
        }
        let src = CGImageSourceCreateWithData(cf_data, ptr::null());
        CFRelease(cf_data);
        if src.is_null() {
            return None;
        }

        let px_num = CFNumberCreate(
            ptr::null(),
            K_CF_NUMBER_SINT32_TYPE,
            (&max_px as *const i32).cast(),
        );
        let keys = [
            kCGImageSourceCreateThumbnailFromImageAlways,
            kCGImageSourceCreateThumbnailWithTransform,
            kCGImageSourceThumbnailMaxPixelSize,
        ];
        let vals = [kCFBooleanTrue, kCFBooleanTrue, px_num];
        let opts = CFDictionaryCreate(
            ptr::null(),
            keys.as_ptr(),
            vals.as_ptr(),
            keys.len() as isize,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        );
        let cg_img = CGImageSourceCreateThumbnailAtIndex(src, 0, opts);
        CFRelease(opts);
        CFRelease(px_num);
        CFRelease(src);
        if cg_img.is_null() {
            return None;
        }

        let out_data = CFDataCreateMutable(ptr::null(), 0);
        let png_uti = CFStringCreateWithCString(
            ptr::null(),
            c"public.png".as_ptr(),
            K_CF_STRING_ENCODING_UTF8,
        );
        let dst = CGImageDestinationCreateWithData(out_data, png_uti, 1, ptr::null());
        CFRelease(png_uti);
        let mut result = None;
        if !dst.is_null() {
            CGImageDestinationAddImage(dst, cg_img, ptr::null());
            if CGImageDestinationFinalize(dst) != 0 {
                let len = CFDataGetLength(out_data);
                let ptr = CFDataGetBytePtr(out_data);
                if len > 0 && !ptr.is_null() {
                    result = Some(std::slice::from_raw_parts(ptr, len as usize).to_vec());
                }
            }
            CFRelease(dst);
        }
        CFRelease(out_data.cast());
        CGImageRelease(cg_img);
        result
    }
}

/// Reads `CFBundleIconFile` from `<bundle>/Contents/Info.plist` natively via `plist` crate.
pub fn info_plist_icon_name(bundle_path: &Path) -> Option<String> {
    let plist_path = bundle_path.join("Contents").join("Info.plist");
    let val = plist::Value::from_file(plist_path).ok()?;
    let dict = val.as_dictionary()?;
    dict.get("CFBundleIconFile")
        .and_then(|v| v.as_string())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Finds the bundle's `.icns` file matching `UnixProc.BundleIcns` (`Unix/UnixProc.cs:526-536`).
pub fn find_bundle_icns(bundle_path: &Path, fallback_shortest: bool) -> Option<PathBuf> {
    let res = bundle_path.join("Contents").join("Resources");
    if !res.is_dir() {
        return None;
    }
    if let Some(icon_name) = info_plist_icon_name(bundle_path)
        && let Some(fname) = Path::new(&icon_name).file_name().and_then(|s| s.to_str())
    {
        let mut file = fname.to_string();
        if !file.to_ascii_lowercase().ends_with(".icns") {
            file.push_str(".icns");
        }
        if file.len() > ".icns".len() {
            let candidate = res.join(&file);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if !fallback_shortest {
        return None;
    }
    let mut all: Vec<PathBuf> = fs::read_dir(&res)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("icns"))
        })
        .collect();
    all.sort_by(|a, b| {
        let sa = a.to_string_lossy();
        let sb = b.to_string_lossy();
        sa.len().cmp(&sb.len()).then_with(|| sa.cmp(&sb))
    });
    all.into_iter().next()
}

/// Extracts a PNG icon from a macOS `.app` bundle (in-process `.icns` -> PNG, optional `qlmanage` fallback).
pub fn bundle_icon_png(bundle_path: &Path, size_px: i32, allow_qlmanage: bool) -> Option<Vec<u8>> {
    if let Some(icns) = find_bundle_icns(bundle_path, !allow_qlmanage)
        && let Ok(raw) = fs::read(&icns)
        && let Some(png) = rasterize_to_png(&raw, size_px)
    {
        return Some(png);
    }
    if !allow_qlmanage {
        return None;
    }
    // Rare fallback for apps whose icon exists only inside Assets.car
    let mut nonce = [0u8; 8];
    // SAFETY: fills 8 random bytes.
    unsafe { libc::arc4random_buf(nonce.as_mut_ptr().cast(), nonce.len()) };
    let ql_dir =
        std::env::temp_dir().join(format!("phonebox-ql-{:016x}", u64::from_ne_bytes(nonce)));
    let _ = fs::create_dir_all(&ql_dir);
    let _ = Command::new("/usr/bin/qlmanage")
        .args(["-t", "-s", &size_px.to_string(), "-o"])
        .arg(&ql_dir)
        .arg(bundle_path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    let png = fs::read_dir(&ql_dir)
        .ok()
        .and_then(|entries| {
            entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")))
        })
        .and_then(|p| fs::read(p).ok());
    let _ = fs::remove_dir_all(&ql_dir);
    png
}
