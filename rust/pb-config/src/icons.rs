//! Custom uploaded shortcut icons (`ShortcutIconUploads.cs`: PNG, WebP, SVG up to 512 KiB).

use std::fs;
use std::path::{Path, PathBuf};

pub const MAX_ICON_BYTES: usize = 512 * 1024;

pub struct IconFile {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn dir_for(config_dir: &Path) -> PathBuf {
    config_dir.join("icons")
}

fn legacy_dir_for(config_dir: &Path) -> PathBuf {
    config_dir.join("shortcut-icons")
}

fn ext_and_mime(content_type: Option<&str>, bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    let ct = content_type
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if bytes.len() >= 4 && bytes[..4] == [0x89, 0x50, 0x4e, 0x47] {
        return Some(("png", "image/png"));
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(("webp", "image/webp"));
    }
    let trimmed = std::str::from_utf8(bytes).ok().map(str::trim_start);
    if ct == "image/svg+xml"
        || trimmed.is_some_and(|s| s.starts_with("<svg") || s.starts_with("<?xml"))
    {
        return Some(("svg", "image/svg+xml"));
    }
    None
}

fn find_icon_path(config_dir: &Path, id: &str) -> Option<(PathBuf, &'static str)> {
    if !valid_id(id) {
        return None;
    }
    for dir in [dir_for(config_dir), legacy_dir_for(config_dir)] {
        for (ext, mime) in [
            ("png", "image/png"),
            ("webp", "image/webp"),
            ("svg", "image/svg+xml"),
        ] {
            let p = dir.join(format!("{id}.{ext}"));
            if p.is_file() {
                return Some((p, mime));
            }
        }
    }
    None
}

pub fn has_upload(config_dir: &Path, id: &str) -> bool {
    find_icon_path(config_dir, id).is_some()
}

pub fn revision(config_dir: &Path, id: &str) -> Option<i64> {
    let (p, _) = find_icon_path(config_dir, id)?;
    let meta = fs::metadata(&p).ok()?;
    let mtime = meta.modified().ok()?;
    let ms = mtime
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    Some(ms)
}

pub fn read_upload(config_dir: &Path, id: &str) -> Option<IconFile> {
    let (p, mime) = find_icon_path(config_dir, id)?;
    let bytes = fs::read(&p).ok()?;
    Some(IconFile {
        bytes,
        content_type: mime,
    })
}

pub fn save_upload(
    config_dir: &Path,
    id: &str,
    content_type: Option<&str>,
    bytes: &[u8],
) -> Result<(), String> {
    if !valid_id(id) {
        return Err("invalid shortcut id".to_string());
    }
    if bytes.is_empty() {
        return Err("empty image".to_string());
    }
    if bytes.len() > MAX_ICON_BYTES {
        return Err("icon too large (max 512 KB)".to_string());
    }
    let Some((ext, _)) = ext_and_mime(content_type, bytes) else {
        return Err("unsupported image format (use PNG, WebP or SVG)".to_string());
    };
    let dir = dir_for(config_dir);
    fs::create_dir_all(&dir).map_err(|e| format!("could not create icon directory: {e}"))?;
    delete_upload(config_dir, id);
    let target = dir.join(format!("{id}.{ext}"));
    fs::write(&target, bytes).map_err(|e| format!("could not write icon: {e}"))
}

pub fn delete_upload(config_dir: &Path, id: &str) {
    if !valid_id(id) {
        return;
    }
    for dir in [dir_for(config_dir), legacy_dir_for(config_dir)] {
        for ext in ["png", "webp", "svg"] {
            let _ = fs::remove_file(dir.join(format!("{id}.{ext}")));
        }
    }
}
