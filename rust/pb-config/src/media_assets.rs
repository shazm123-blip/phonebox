//! Uploaded panel wallpaper, per-page pictures, custom fonts (TTF/OTF/WOFF2 with OpenType `fvar`
//! `wght` axis inspection), and custom notification sounds (`WallpaperStore.cs`, `PagePictures.cs`,
//! `FontStore.cs`, `SoundUploads.cs`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::SystemTime;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const MAX_WALLPAPER_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_FONT_BYTES: usize = MAX_WALLPAPER_BYTES;
pub const MAX_SOUND_BYTES: usize = 512 * 1024;
pub const SOUND_KINDS: &[&str] = &["finish", "approval", "notify"];
const MAX_PAGE_NAME_LEN: usize = 100;
const MAX_FVAR_BYTES: usize = 1024 * 1024;
const MAX_WOFF2_UNPACKED: u64 = 64 * 1024 * 1024;

/// Content revision matching `.NET` `BitConverter.ToInt64(SHA256.HashData(bytes))` on little-endian.
pub fn content_revision(bytes: &[u8]) -> i64 {
    let hash = Sha256::digest(bytes);
    i64::from_le_bytes([
        hash[0], hash[1], hash[2], hash[3], hash[4], hash[5], hash[6], hash[7],
    ])
}

#[derive(Debug, Clone)]
pub struct StoredBlob {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
}

// ------------------------------------------------------------------ WallpaperStore & PagePictures

const WALLPAPER_FORMATS: &[(&str, &str)] = &[
    (".jpg", "image/jpeg"),
    (".png", "image/png"),
    (".webp", "image/webp"),
];

#[derive(Clone)]
struct CachedRev {
    path: PathBuf,
    len: u64,
    mtime: Option<SystemTime>,
    rev: i64,
}

pub struct WallpaperStore {
    dir: PathBuf,
    name: String,
    noun: String,
    rev_cache: Mutex<Option<CachedRev>>,
}

impl WallpaperStore {
    pub fn new(dir: PathBuf, name: impl Into<String>, noun: impl Into<String>) -> Self {
        Self {
            dir,
            name: name.into(),
            noun: noun.into(),
            rev_cache: Mutex::new(None),
        }
    }

    fn path_for(&self, ext: &str) -> PathBuf {
        self.dir.join(format!("{}{ext}", self.name))
    }

    fn current(&self) -> Option<(PathBuf, &'static str)> {
        for &(ext, ct) in WALLPAPER_FORMATS {
            let p = self.path_for(ext);
            if p.is_file() {
                return Some((p, ct));
            }
        }
        None
    }

    pub fn exists(&self) -> bool {
        let _g = self.rev_cache.lock().unwrap_or_else(|e| e.into_inner());
        self.current().is_some()
    }

    pub fn revision(&self) -> Option<i64> {
        let mut g = self.rev_cache.lock().unwrap_or_else(|e| e.into_inner());
        let Some((path, _)) = self.current() else {
            *g = None;
            return None;
        };
        let meta = fs::metadata(&path).ok()?;
        let len = meta.len();
        let mtime = meta.modified().ok();
        if let Some(ref c) = *g
            && c.path == path
            && c.len == len
            && c.mtime == mtime
        {
            return Some(c.rev);
        }
        let bytes = fs::read(&path).ok()?;
        let rev = content_revision(&bytes);
        *g = Some(CachedRev {
            path,
            len,
            mtime,
            rev,
        });
        Some(rev)
    }

    pub fn read(&self) -> Option<StoredBlob> {
        let _g = self.rev_cache.lock().unwrap_or_else(|e| e.into_inner());
        let (path, content_type) = self.current()?;
        let bytes = fs::read(&path).ok()?;
        Some(StoredBlob {
            bytes,
            content_type,
        })
    }

    pub fn save(&self, bytes: Option<&[u8]>) -> Result<(), String> {
        let Some(bytes) = bytes else {
            return Err(format!(
                "The picture is larger than {} MB",
                MAX_WALLPAPER_BYTES / (1024 * 1024)
            ));
        };
        if bytes.is_empty() {
            return Err("The file is empty".to_string());
        }
        let Some(&(ext, _)) = WALLPAPER_FORMATS
            .iter()
            .find(|&&(ext, _)| looks_valid_image(ext, bytes))
        else {
            return Err("Only JPEG, PNG or WEBP pictures are supported".to_string());
        };
        fs::create_dir_all(&self.dir).map_err(|e| format!("could not create directory: {e}"))?;
        let target = self.path_for(ext);
        let tmp = self.dir.join(format!("{}{ext}.tmp", self.name));
        let mut g = self.rev_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = fs::write(&tmp, bytes).and_then(|_| fs::rename(&tmp, &target)) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("could not save {}: {e}", self.noun));
        }
        self.remove_others(Some(ext));
        *g = None;
        if WALLPAPER_FORMATS
            .iter()
            .any(|&(other, _)| other != ext && self.path_for(other).is_file())
        {
            let _ = fs::remove_file(&target);
            return Err(format!(
                "The previous {} is in use and could not be replaced. Try again in a moment.",
                self.noun
            ));
        }
        Ok(())
    }

    pub fn remove(&self) -> Result<(), String> {
        let mut g = self.rev_cache.lock().unwrap_or_else(|e| e.into_inner());
        self.remove_others(None);
        *g = None;
        if self.current().is_some() {
            Err(format!(
                "The {} is in use and could not be removed. Try again in a moment.",
                self.noun
            ))
        } else {
            Ok(())
        }
    }

    fn remove_others(&self, except: Option<&str>) {
        for &(ext, _) in WALLPAPER_FORMATS {
            if except == Some(ext) {
                continue;
            }
            let _ = fs::remove_file(self.path_for(ext));
        }
    }
}

pub fn looks_valid_image(ext: &str, b: &[u8]) -> bool {
    match ext {
        ".jpg" => b.len() >= 3 && b[0] == 0xFF && b[1] == 0xD8 && b[2] == 0xFF,
        ".png" => b.len() >= 8 && b[0..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A],
        ".webp" => b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP",
        _ => false,
    }
}

pub struct PagePictures {
    dir: PathBuf,
    gate: Mutex<PagePicturesState>,
}

#[derive(Default)]
struct PagePicturesState {
    stores: HashMap<String, WallpaperStore>,
    stale: HashSet<String>,
}

impl PagePictures {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            gate: Mutex::new(PagePicturesState::default()),
        }
    }

    pub fn valid_id(id: &str) -> bool {
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    }

    pub fn file_name(id: &str) -> String {
        if id.len() <= MAX_PAGE_NAME_LEN {
            id.to_string()
        } else {
            let digest = hex::encode(Sha256::digest(id.as_bytes()));
            format!("{}_{}", &id[..MAX_PAGE_NAME_LEN - 17], &digest[..16])
        }
    }

    pub fn own_name(name: &str) -> bool {
        if name.len() > MAX_PAGE_NAME_LEN {
            return false;
        }
        if Self::valid_id(name) {
            return true;
        }
        name.len() == MAX_PAGE_NAME_LEN
            && name.as_bytes()[MAX_PAGE_NAME_LEN - 17] == b'_'
            && Self::valid_id(&name[..MAX_PAGE_NAME_LEN - 17])
            && name[MAX_PAGE_NAME_LEN - 16..]
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }

    fn marker(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.stale"))
    }

    fn with_store<T>(&self, id: &str, f: impl FnOnce(&WallpaperStore) -> T) -> Option<T> {
        if !Self::valid_id(id) {
            return None;
        }
        let name = Self::file_name(id);
        let mut g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let marker = self.marker(&name);
        let is_stale = g.stale.contains(&name) || marker.is_file();
        let store = g
            .stores
            .entry(name.clone())
            .or_insert_with(|| WallpaperStore::new(self.dir.clone(), name.clone(), "page picture"));
        if is_stale {
            if store.remove().is_err() {
                return None;
            }
            let _ = fs::remove_file(&marker);
            g.stale.remove(&name);
            if marker.is_file() {
                return None;
            }
            let store = g.stores.get(&name)?;
            return Some(f(store));
        }
        Some(f(store))
    }

    pub fn revision(&self, id: &str) -> Option<i64> {
        self.with_store(id, |s| s.revision()).flatten()
    }

    pub fn exists(&self, id: &str) -> bool {
        self.with_store(id, |s| s.exists()).unwrap_or(false)
    }

    pub fn read(&self, id: &str) -> Option<StoredBlob> {
        self.with_store(id, |s| s.read()).flatten()
    }

    pub fn save(&self, id: &str, bytes: Option<&[u8]>) -> Result<(), String> {
        if !Self::valid_id(id) {
            return Err("Unknown page".to_string());
        }
        match self.with_store(id, |s| s.save(bytes)) {
            Some(res) => res,
            None => Err(
                "The previous page picture is in use and could not be replaced. Try again in a moment."
                    .to_string(),
            ),
        }
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        if !Self::valid_id(id) {
            return Ok(());
        }
        let name = Self::file_name(id);
        let mut g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let store = g
            .stores
            .entry(name.clone())
            .or_insert_with(|| WallpaperStore::new(self.dir.clone(), name.clone(), "page picture"));
        let res = store.remove();
        if res.is_err() {
            g.stale.insert(name.clone());
            let _ = fs::create_dir_all(&self.dir);
            let _ = fs::write(self.marker(&name), b"");
        }
        res
    }

    pub fn cleanup(&self, live_ids: &[String]) {
        if !self.dir.is_dir() {
            return;
        }
        let keep: HashSet<String> = live_ids
            .iter()
            .filter(|id| Self::valid_id(id))
            .map(|id| Self::file_name(id))
            .collect();
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        let mut dead = HashSet::new();
        for entry in entries.flatten() {
            let p = entry.path();
            let Some(fname) = p.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if fname.ends_with(".tmp") || fname.ends_with(".stale") {
                continue;
            }
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                && !keep.contains(stem)
                && Self::own_name(stem)
            {
                dead.insert(stem.to_string());
            }
        }
        let mut g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        for name in dead {
            let store = g.stores.entry(name.clone()).or_insert_with(|| {
                WallpaperStore::new(self.dir.clone(), name.clone(), "page picture")
            });
            if store.remove().is_ok() {
                g.stores.remove(&name);
                g.stale.remove(&name);
                let _ = fs::remove_file(self.marker(&name));
            } else {
                g.stale.insert(name.clone());
                let _ = fs::write(self.marker(&name), b"");
            }
        }
    }
}

// ------------------------------------------------------------------ FontStore

const FONT_FORMATS: &[(&str, &str)] = &[
    (".ttf", "font/ttf"),
    (".otf", "font/otf"),
    (".woff2", "font/woff2"),
];

const TAG_TRUETYPE: u32 = 0x0001_0000;
const TAG_TRUE: u32 = u32::from_be_bytes(*b"true");
const TAG_OTTO: u32 = u32::from_be_bytes(*b"OTTO");
const TAG_WOFF2: u32 = u32::from_be_bytes(*b"wOF2");
const TAG_FVAR: u32 = u32::from_be_bytes(*b"fvar");
const TAG_WGHT: u32 = u32::from_be_bytes(*b"wght");

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontWeightAxis {
    pub min: f32,
    pub default: f32,
    pub max: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontInfo {
    pub revision: i64,
    pub variable: bool,
    pub weight: Option<FontWeightAxis>,
}

impl FontInfo {
    pub fn to_public_json(&self) -> Value {
        let weight = self.weight.map(|w| {
            json!({
                "min": w.min,
                "default": w.default,
                "max": w.max,
            })
        });
        json!({
            "rev": self.revision.to_string(),
            "variable": self.variable,
            "weight": weight,
        })
    }
}

#[derive(Clone)]
struct CachedFontInfo {
    path: PathBuf,
    len: u64,
    mtime: Option<SystemTime>,
    info: FontInfo,
}

pub struct FontStore {
    dir: PathBuf,
    info_cache: Mutex<Option<CachedFontInfo>>,
}

impl FontStore {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            info_cache: Mutex::new(None),
        }
    }

    fn path_for(&self, ext: &str) -> PathBuf {
        self.dir.join(format!("custom-font{ext}"))
    }

    fn current(&self) -> Option<(PathBuf, &'static str)> {
        for &(ext, ct) in FONT_FORMATS {
            let p = self.path_for(ext);
            if p.is_file() {
                return Some((p, ct));
            }
        }
        None
    }

    pub fn info(&self) -> Option<FontInfo> {
        let mut g = self.info_cache.lock().unwrap_or_else(|e| e.into_inner());
        let Some((path, _)) = self.current() else {
            *g = None;
            return None;
        };
        let meta = fs::metadata(&path).ok()?;
        let len = meta.len();
        let mtime = meta.modified().ok();
        if let Some(ref c) = *g
            && c.path == path
            && c.len == len
            && c.mtime == mtime
        {
            return Some(c.info);
        }
        let bytes = fs::read(&path).ok()?;
        let info = FontInfo {
            revision: content_revision(&bytes),
            variable: font_is_variable(&bytes),
            weight: font_weight_axis(&bytes),
        };
        *g = Some(CachedFontInfo {
            path,
            len,
            mtime,
            info,
        });
        Some(info)
    }

    pub fn read(&self, expected_rev: Option<&str>) -> Option<StoredBlob> {
        let mut g = self.info_cache.lock().unwrap_or_else(|e| e.into_inner());
        let (path, content_type) = self.current()?;
        if let Some(rev) = expected_rev {
            let meta = fs::metadata(&path).ok()?;
            let len = meta.len();
            let mtime = meta.modified().ok();
            let cached_rev = g
                .as_ref()
                .filter(|c| c.path == path && c.len == len && c.mtime == mtime)
                .map(|c| c.info.revision);
            if let Some(actual_rev) = cached_rev {
                if rev != actual_rev.to_string() {
                    return None;
                }
                let bytes = fs::read(&path).ok()?;
                return Some(StoredBlob {
                    bytes,
                    content_type,
                });
            }
            let bytes = fs::read(&path).ok()?;
            let actual_rev = content_revision(&bytes);
            let info = FontInfo {
                revision: actual_rev,
                variable: font_is_variable(&bytes),
                weight: font_weight_axis(&bytes),
            };
            *g = Some(CachedFontInfo {
                path,
                len,
                mtime,
                info,
            });
            if rev != actual_rev.to_string() {
                return None;
            }
            return Some(StoredBlob {
                bytes,
                content_type,
            });
        }
        let bytes = fs::read(&path).ok()?;
        Some(StoredBlob {
            bytes,
            content_type,
        })
    }

    pub fn save(&self, bytes: Option<&[u8]>) -> Result<(), String> {
        let Some(bytes) = bytes else {
            return Err(format!(
                "The font is larger than {} MB",
                MAX_FONT_BYTES / (1024 * 1024)
            ));
        };
        if bytes.is_empty() {
            return Err("The file is empty".to_string());
        }
        let Some(ext) = detect_font_format(bytes) else {
            return Err("Only TTF, OTF or WOFF2 font files are supported".to_string());
        };
        fs::create_dir_all(&self.dir).map_err(|e| format!("could not create directory: {e}"))?;
        let target = self.path_for(ext);
        let tmp = self.dir.join(format!("custom-font{ext}.tmp"));
        let mut g = self.info_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = fs::write(&tmp, bytes).and_then(|_| fs::rename(&tmp, &target)) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("could not save font: {e}"));
        }
        self.remove_others(Some(ext));
        *g = None;
        if FONT_FORMATS
            .iter()
            .any(|&(other, _)| other != ext && self.path_for(other).is_file())
        {
            let _ = fs::remove_file(&target);
            return Err(
                "The previous font is in use and could not be replaced. Try again in a moment."
                    .to_string(),
            );
        }
        Ok(())
    }

    pub fn remove(&self) -> Result<(), String> {
        let mut g = self.info_cache.lock().unwrap_or_else(|e| e.into_inner());
        self.remove_others(None);
        *g = None;
        if self.current().is_some() {
            Err("The font is in use and could not be removed. Try again in a moment.".to_string())
        } else {
            Ok(())
        }
    }

    fn remove_others(&self, except: Option<&str>) {
        for &(ext, _) in FONT_FORMATS {
            if except == Some(ext) {
                continue;
            }
            let _ = fs::remove_file(self.path_for(ext));
        }
    }
}

fn be_u16(b: &[u8], at: usize) -> Option<u16> {
    let s = b.get(at..at + 2)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

fn be_u32(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn be_i32(b: &[u8], at: usize) -> Option<i32> {
    let s = b.get(at..at + 4)?;
    Some(i32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

pub fn detect_font_format(b: &[u8]) -> Option<&'static str> {
    if b.len() < 12 {
        return None;
    }
    let sig = be_u32(b, 0)?;
    if sig == TAG_TRUETYPE || sig == TAG_TRUE {
        return Some(".ttf");
    }
    if sig == TAG_OTTO {
        return Some(".otf");
    }
    if sig == TAG_WOFF2 {
        let flavor = be_u32(b, 4)?;
        if flavor == TAG_TRUETYPE || flavor == TAG_TRUE || flavor == TAG_OTTO {
            return Some(".woff2");
        }
    }
    None
}

pub fn font_is_variable(b: &[u8]) -> bool {
    match detect_font_format(b) {
        Some(".ttf" | ".otf") => sfnt_find_fvar_record(b).is_some(),
        Some(".woff2") => woff2_find_fvar(b).found,
        _ => false,
    }
}

pub fn font_weight_axis(b: &[u8]) -> Option<FontWeightAxis> {
    match detect_font_format(b) {
        Some(".ttf" | ".otf") => {
            let (off, len) = sfnt_fvar_slice(b)?;
            parse_fvar_wght(b.get(off..off + len)?)
        }
        Some(".woff2") => {
            let table = woff2_unpack_fvar(b)?;
            parse_fvar_wght(&table)
        }
        _ => None,
    }
}

fn sfnt_find_fvar_record(b: &[u8]) -> Option<usize> {
    let count = be_u16(b, 4)? as usize;
    for i in 0..count {
        let at = 12 + i * 16;
        if be_u32(b, at)? == TAG_FVAR {
            return Some(at);
        }
    }
    None
}

fn sfnt_fvar_slice(b: &[u8]) -> Option<(usize, usize)> {
    let at = sfnt_find_fvar_record(b)?;
    let offset = be_u32(b, at + 8)? as usize;
    let length = be_u32(b, at + 12)? as usize;
    if length <= MAX_FVAR_BYTES && offset.checked_add(length).is_some_and(|e| e <= b.len()) {
        Some((offset, length))
    } else {
        None
    }
}

fn parse_fvar_wght(fvar: &[u8]) -> Option<FontWeightAxis> {
    if fvar.len() < 16 {
        return None;
    }
    let first = be_u16(fvar, 4)? as usize;
    let count = be_u16(fvar, 8)? as usize;
    let size = be_u16(fvar, 10)? as usize;
    if size < 16 {
        return None;
    }
    for i in 0..count {
        let at = first.checked_add(i.checked_mul(size)?)?;
        if at.checked_add(16)? > fvar.len() {
            return None;
        }
        if be_u32(fvar, at)? != TAG_WGHT {
            continue;
        }
        let min = be_i32(fvar, at + 4)? as f32 / 65536.0;
        let normal = be_i32(fvar, at + 8)? as f32 / 65536.0;
        let max = be_i32(fvar, at + 12)? as f32 / 65536.0;
        if min >= max || normal < min || normal > max || min < 1.0 || max > 1000.0 {
            return None;
        }
        return Some(FontWeightAxis {
            min,
            default: normal,
            max,
        });
    }
    None
}

struct Woff2FvarLoc {
    found: bool,
    offset: Option<u64>,
    length: Option<usize>,
    data_start: Option<usize>,
}

fn woff2_find_fvar(b: &[u8]) -> Woff2FvarLoc {
    const HEADER: usize = 48;
    const FVAR_INDEX: u8 = 47;
    const GLYF: u8 = 10;
    const LOCA: u8 = 11;
    let mut loc = Woff2FvarLoc {
        found: false,
        offset: None,
        length: None,
        data_start: None,
    };
    if b.len() < HEADER {
        return loc;
    }
    let Some(count) = be_u16(b, 12) else {
        return loc;
    };
    let mut at = HEADER;
    let mut unpacked: u64 = 0;
    for _ in 0..count {
        if at >= b.len() {
            return loc;
        }
        let flags = b[at];
        at += 1;
        let index = flags & 0x3F;
        let mut is_fvar = index == FVAR_INDEX;
        if index == 63 {
            let Some(tag) = be_u32(b, at) else {
                return loc;
            };
            is_fvar = tag == TAG_FVAR;
            at += 4;
        }
        let first = is_fvar && !loc.found;
        loc.found |= is_fvar;
        let Some(mut size) = read_base128(b, &mut at) else {
            return loc;
        };
        let version = flags >> 6;
        let transformed = if index == GLYF || index == LOCA {
            version == 0
        } else {
            version != 0
        };
        if transformed {
            let Some(tsize) = read_base128(b, &mut at) else {
                return loc;
            };
            size = tsize;
        }
        if first {
            loc.offset = Some(unpacked);
            loc.length = usize::try_from(size).ok();
        }
        unpacked = unpacked.saturating_add(size);
    }
    loc.data_start = Some(at);
    loc
}

fn read_base128(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    for i in 0..5 {
        if *at >= b.len() {
            return None;
        }
        let next = b[*at];
        *at += 1;
        if i == 0 && next == 0x80 {
            return None;
        }
        if (val & 0xFE00_0000) != 0 {
            return None;
        }
        val = (val << 7) | ((next & 0x7F) as u64);
        if (next & 0x80) == 0 {
            return Some(val);
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn woff2_unpack_fvar(b: &[u8]) -> Option<Vec<u8>> {
    #[repr(C)]
    struct CompressionStream {
        dst_ptr: *mut u8,
        dst_size: usize,
        src_ptr: *const u8,
        src_size: usize,
        state: *mut std::ffi::c_void,
    }
    const COMPRESSION_STREAM_DECODE: i32 = 1;
    const COMPRESSION_STREAM_FINALIZE: i32 = 1;
    const COMPRESSION_STATUS_OK: i32 = 0;
    const COMPRESSION_STATUS_END: i32 = 1;
    const COMPRESSION_BROTLI: i32 = 0xB02;

    #[link(name = "compression")]
    unsafe extern "C" {
        fn compression_stream_init(
            stream: *mut CompressionStream,
            operation: i32,
            algorithm: i32,
        ) -> i32;
        fn compression_stream_process(stream: *mut CompressionStream, flags: i32) -> i32;
        fn compression_stream_destroy(stream: *mut CompressionStream) -> i32;
    }

    let loc = woff2_find_fvar(b);
    if !loc.found {
        return None;
    }
    let offset = loc.offset?;
    let length = loc.length?;
    let data = loc.data_start?;
    if length == 0
        || length > MAX_FVAR_BYTES
        || offset.saturating_add(length as u64) > MAX_WOFF2_UNPACKED
    {
        return None;
    }
    let packed = be_u32(b, 20)? as usize;
    if packed > b.len().saturating_sub(data) {
        return None;
    }
    let src = &b[data..data + packed];
    let mut table = vec![0u8; length];
    let mut chunk = vec![0u8; 64 * 1024];

    unsafe {
        let mut st = CompressionStream {
            dst_ptr: std::ptr::null_mut(),
            dst_size: 0,
            src_ptr: src.as_ptr(),
            src_size: src.len(),
            state: std::ptr::null_mut(),
        };
        if compression_stream_init(&mut st, COMPRESSION_STREAM_DECODE, COMPRESSION_BROTLI)
            != COMPRESSION_STATUS_OK
        {
            return None;
        }
        let mut position: u64 = 0;
        let mut filled: usize = 0;
        while filled < length {
            st.dst_ptr = chunk.as_mut_ptr();
            st.dst_size = chunk.len();
            let before_src = st.src_size;
            let status = compression_stream_process(&mut st, COMPRESSION_STREAM_FINALIZE);
            let written = chunk.len() - st.dst_size;
            let from = position.max(offset);
            let to = (position + written as u64).min(offset + length as u64);
            if to > from {
                let s_off = (from - position) as usize;
                let d_off = (from - offset) as usize;
                let n = (to - from) as usize;
                table[d_off..d_off + n].copy_from_slice(&chunk[s_off..s_off + n]);
                filled += n;
            }
            position += written as u64;
            if status == COMPRESSION_STATUS_END || status < 0 {
                break;
            }
            if st.src_size == before_src && written == 0 {
                break;
            }
        }
        let _ = compression_stream_destroy(&mut st);
        (filled == length).then_some(table)
    }
}

#[cfg(not(target_os = "macos"))]
fn woff2_unpack_fvar(_b: &[u8]) -> Option<Vec<u8>> {
    None
}

// ------------------------------------------------------------------ SoundUploads

const SOUND_EXTS: &[&str] = &[".mp3", ".wav", ".ogg"];

pub struct SoundUploads {
    dir: PathBuf,
    rev_cache: Mutex<HashMap<String, i64>>,
}

impl SoundUploads {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            rev_cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn is_valid_kind(kind: &str) -> bool {
        SOUND_KINDS.contains(&kind)
    }

    fn path_for(&self, kind: &str, ext: &str) -> PathBuf {
        self.dir.join(format!("{kind}{ext}"))
    }

    pub fn revision(&self, kind: &str) -> Option<i64> {
        if !Self::is_valid_kind(kind) {
            return None;
        }
        let mut g = self.rev_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&rev) = g.get(kind) {
            return Some(rev);
        }
        let found = self.read_unlocked(kind)?;
        let rev = content_revision(&found.bytes);
        g.insert(kind.to_string(), rev);
        Some(rev)
    }

    pub fn read(&self, kind: &str) -> Option<StoredBlob> {
        if !Self::is_valid_kind(kind) {
            return None;
        }
        let _g = self.rev_cache.lock().unwrap_or_else(|e| e.into_inner());
        self.read_unlocked(kind)
    }

    fn read_unlocked(&self, kind: &str) -> Option<StoredBlob> {
        for &ext in SOUND_EXTS {
            let p = self.path_for(kind, ext);
            if p.is_file()
                && let Ok(bytes) = fs::read(&p)
            {
                return Some(StoredBlob {
                    bytes,
                    content_type: canonical_sound_mime(ext),
                });
            }
        }
        None
    }

    pub fn save(
        &self,
        kind: &str,
        content_type: Option<&str>,
        bytes: Option<&[u8]>,
    ) -> Result<(), String> {
        if !Self::is_valid_kind(kind) {
            return Err("Unknown notification sound".to_string());
        }
        let Some(bytes) = bytes else {
            return Err(format!(
                "The sound is larger than {} KB",
                MAX_SOUND_BYTES / 1024
            ));
        };
        if bytes.is_empty() {
            return Err("The file is empty".to_string());
        }
        let mime = content_type
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let ext = if mime.is_empty() || mime == "application/octet-stream" {
            sniff_sound_ext(bytes)
                .ok_or_else(|| "Only MP3, WAV or OGG sounds are supported".to_string())?
        } else {
            ext_from_sound_mime(&mime)
                .ok_or_else(|| "Only MP3, WAV or OGG sounds are supported".to_string())?
        };
        if !looks_valid_sound(ext, bytes) {
            return Err(format!(
                "That does not look like a valid {} file",
                ext[1..].to_ascii_uppercase()
            ));
        }

        fs::create_dir_all(&self.dir).map_err(|e| format!("could not create sounds dir: {e}"))?;
        let target = self.path_for(kind, ext);
        let tmp = self.dir.join(format!("{kind}{ext}.tmp"));
        let mut g = self.rev_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = fs::write(&tmp, bytes).and_then(|_| fs::rename(&tmp, &target)) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("could not save sound: {e}"));
        }
        for &other in SOUND_EXTS {
            if other != ext {
                let _ = fs::remove_file(self.path_for(kind, other));
            }
        }
        if SOUND_EXTS
            .iter()
            .any(|&other| other != ext && self.path_for(kind, other).is_file())
        {
            let _ = fs::remove_file(&target);
            g.remove(kind);
            return Err(
                "The previous sound is in use and could not be replaced. Try again in a moment."
                    .to_string(),
            );
        }
        g.insert(kind.to_string(), content_revision(bytes));
        Ok(())
    }

    pub fn remove(&self, kind: &str) -> bool {
        if !Self::is_valid_kind(kind) {
            return false;
        }
        let mut g = self.rev_cache.lock().unwrap_or_else(|e| e.into_inner());
        let mut ok = true;
        for &ext in SOUND_EXTS {
            let p = self.path_for(kind, ext);
            if p.is_file() && fs::remove_file(&p).is_err() {
                ok = false;
            }
        }
        g.remove(kind);
        ok
    }
}

fn ext_from_sound_mime(mime: &str) -> Option<&'static str> {
    match mime {
        "audio/mpeg" | "audio/mp3" => Some(".mp3"),
        "audio/wav" | "audio/wave" | "audio/x-wav" => Some(".wav"),
        "audio/ogg" | "application/ogg" => Some(".ogg"),
        _ => None,
    }
}

fn canonical_sound_mime(ext: &str) -> &'static str {
    match ext {
        ".mp3" => "audio/mpeg",
        ".wav" => "audio/wav",
        ".ogg" => "audio/ogg",
        _ => "application/octet-stream",
    }
}

fn sniff_sound_ext(bytes: &[u8]) -> Option<&'static str> {
    if looks_valid_sound(".wav", bytes) {
        Some(".wav")
    } else if looks_valid_sound(".ogg", bytes) {
        Some(".ogg")
    } else if looks_valid_sound(".mp3", bytes) {
        Some(".mp3")
    } else {
        None
    }
}

pub fn looks_valid_sound(ext: &str, b: &[u8]) -> bool {
    match ext {
        ".wav" => b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE",
        ".ogg" => b.len() >= 4 && &b[0..4] == b"OggS",
        ".mp3" => {
            (b.len() >= 3 && &b[0..3] == b"ID3")
                || (b.len() >= 2 && b[0] == 0xFF && (b[1] & 0xE0) == 0xE0)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pb-media-assets-{tag}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn wallpaper_and_page_pictures_roundtrip_and_cleanup() {
        let dir = tmp_dir("wp");
        let wp = WallpaperStore::new(dir.clone(), "wallpaper", "wallpaper");
        assert_eq!(wp.revision(), None);
        assert!(wp.save(Some(b"not-an-image")).is_err());

        let png = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3];
        wp.save(Some(&png)).unwrap();
        let rev1 = wp.revision().unwrap();
        assert_eq!(rev1, content_revision(&png));
        assert_eq!(wp.read().unwrap().content_type, "image/png");

        let jpg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 1];
        wp.save(Some(&jpg)).unwrap();
        assert_ne!(wp.revision().unwrap(), rev1);
        assert_eq!(wp.read().unwrap().content_type, "image/jpeg");
        assert!(!dir.join("wallpaper.png").exists());
        wp.remove().unwrap();
        assert_eq!(wp.revision(), None);

        let pp = PagePictures::new(dir.join("page-pictures"));
        assert!(!PagePictures::valid_id("../bad"));
        assert!(PagePictures::valid_id("home-2"));
        pp.save("home-2", Some(&png)).unwrap();
        assert!(pp.exists("home-2"));
        pp.cleanup(&["other-page".to_string()]);
        assert!(!pp.exists("home-2"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn font_store_detects_variable_ttf_weight_axis_and_sound_uploads_roundtrip() {
        let dir = tmp_dir("font-sound");
        // Build a minimal valid TTF with an fvar table containing one `wght` axis (100..400..900)
        let mut ttf = Vec::new();
        ttf.extend_from_slice(&TAG_TRUETYPE.to_be_bytes());
        ttf.extend_from_slice(&1u16.to_be_bytes()); // numTables = 1
        ttf.extend_from_slice(&[0u8; 6]); // searchRange, entrySelector, rangeShift
        // Table record at offset 12 (16 bytes): tag, checksum, offset=28, length=36
        ttf.extend_from_slice(&TAG_FVAR.to_be_bytes());
        ttf.extend_from_slice(&0u32.to_be_bytes());
        ttf.extend_from_slice(&28u32.to_be_bytes());
        ttf.extend_from_slice(&36u32.to_be_bytes());
        // fvar table at offset 28: version(4), axesArrayOffset=16(2), reserved(2), axisCount=1(2), axisSize=20(2), instanceCount(2), instanceSize(2)
        ttf.extend_from_slice(&[0, 1, 0, 0]);
        ttf.extend_from_slice(&16u16.to_be_bytes());
        ttf.extend_from_slice(&2u16.to_be_bytes());
        ttf.extend_from_slice(&1u16.to_be_bytes());
        ttf.extend_from_slice(&20u16.to_be_bytes());
        ttf.extend_from_slice(&0u16.to_be_bytes());
        ttf.extend_from_slice(&0u16.to_be_bytes());
        // Axis record: tag=wght, min=100.0, def=400.0, max=900.0, flags(2), nameID(2)
        ttf.extend_from_slice(&TAG_WGHT.to_be_bytes());
        ttf.extend_from_slice(&(100i32 << 16).to_be_bytes());
        ttf.extend_from_slice(&(400i32 << 16).to_be_bytes());
        ttf.extend_from_slice(&(900i32 << 16).to_be_bytes());
        ttf.extend_from_slice(&[0u8; 4]);

        let fs_store = FontStore::new(dir.clone());
        fs_store.save(Some(&ttf)).unwrap();
        let info = fs_store.info().unwrap();
        assert!(info.variable);
        let w = info.weight.unwrap();
        assert_eq!((w.min, w.default, w.max), (100.0, 400.0, 900.0));
        assert!(fs_store.read(Some(&info.revision.to_string())).is_some());
        assert!(fs_store.read(Some("99999")).is_none());
        fs_store.remove().unwrap();
        assert!(fs_store.info().is_none());

        let sounds = SoundUploads::new(dir.join("sounds"));
        let wav = b"RIFF\x24\x00\x00\x00WAVEfmt ";
        sounds
            .save("finish", Some("application/octet-stream"), Some(wav))
            .unwrap();
        assert_eq!(sounds.revision("finish"), Some(content_revision(wav)));
        assert_eq!(sounds.read("finish").unwrap().content_type, "audio/wav");
        assert!(sounds.remove("finish"));
        assert_eq!(sounds.revision("finish"), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
