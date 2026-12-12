//! Pre-compressed static embedded web assets and `PanelFiles` allowlist.
//!
//! Assets are gzip-compressed at build time into `.rodata` (~2.9 MB total) and
//! decompressed only on demand when a client does not accept gzip, avoiding the
//! ~9.6 MB permanent heap footprint of `rust-embed` decompression caches.

use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock};

use flate2::read::GzDecoder;

pub mod port {
    use super::*;

    include!(concat!(env!("OUT_DIR"), "/assets_table.rs"));

    /// Exact port of `PanelFiles.ContentType(string file)` (`agent/PhoneBox.Agent/PanelFiles.cs`).
    ///
    /// Matches:
    /// `^(?:[A-Za-z0-9_.-]+|widgets/[A-Za-z0-9_.-]+|fonts/[A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]+)*\.(?:ttf|woff2))\z`
    /// and rejects any path containing `..`.
    pub fn panel_content_type(file: &str) -> Option<&'static str> {
        if file.is_empty() || file.contains("..") {
            return None;
        }
        let allowed = if let Some(rest) = file.strip_prefix("widgets/") {
            !rest.is_empty() && rest.bytes().all(is_panel_name_byte)
        } else if let Some(rest) = file.strip_prefix("fonts/") {
            is_allowed_font_name(rest)
        } else {
            file.bytes().all(is_panel_name_byte)
        };
        if !allowed {
            return None;
        }
        let ext = file.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
        Some(match ext {
            "html" => "text/html; charset=utf-8",
            "js" => "text/javascript; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "ttf" => "font/ttf",
            "woff2" => "font/woff2",
            _ => "application/octet-stream",
        })
    }

    fn is_panel_name_byte(b: u8) -> bool {
        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')
    }

    fn is_font_seg_byte(b: u8) -> bool {
        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
    }

    fn is_allowed_font_name(rest: &str) -> bool {
        let Some((stem, ext)) = rest.rsplit_once('.') else {
            return false;
        };
        if !matches!(ext, "ttf" | "woff2") || stem.is_empty() {
            return false;
        }
        stem.split('.')
            .all(|seg| !seg.is_empty() && seg.bytes().all(is_font_seg_byte))
    }

    /// Binary search lookup in the sorted build-time asset table.
    pub fn lookup(name: &str) -> Option<&'static EmbeddedAsset> {
        ASSETS
            .binary_search_by_key(&name, |a| a.name)
            .ok()
            .map(|idx| &ASSETS[idx])
    }

    /// Looks up a `/panel/{*file}` resource applying `panel_content_type` first (zero allocations).
    pub fn lookup_panel(file: &str) -> Option<(&'static str, &'static [u8])> {
        let asset = lookup_panel_asset(file)?;
        Some((asset.content_type, asset.gzipped))
    }

    /// Looks up the full `EmbeddedAsset` for `/panel/{*file}` with zero heap allocations.
    pub fn lookup_panel_asset(file: &str) -> Option<&'static EmbeddedAsset> {
        let _mime = panel_content_type(file)?;
        ASSETS
            .binary_search_by(|a| {
                let target_prefix = "www/";
                match a.name.strip_prefix(target_prefix) {
                    Some(rest) => rest.cmp(file),
                    None => a.name.cmp(target_prefix),
                }
            })
            .ok()
            .map(|idx| &ASSETS[idx])
    }

    /// Decompresses an embedded gzipped asset into an owned `Vec<u8>`.
    pub fn inflate(gzipped: &[u8]) -> Result<Vec<u8>, std::io::Error> {
        inflate_with_capacity(gzipped, 0)
    }

    fn inflate_with_capacity(gzipped: &[u8], cap: usize) -> Result<Vec<u8>, std::io::Error> {
        let mut dec = GzDecoder::new(gzipped);
        let mut out = Vec::with_capacity(cap);
        dec.read_to_end(&mut out)?;
        Ok(out)
    }

    struct InflateCache {
        entries: HashMap<&'static str, Arc<[u8]>>,
        order: VecDeque<&'static str>,
        bytes: usize,
    }

    const MAX_INFLATE_CACHE_BYTES: usize = 512 * 1024;

    /// Returns a cached zero-copy `Arc<[u8]>` of the decompressed asset for non-gzip clients,
    /// bounded to 512 KiB total RSS (hot assets like `/api/catalog` avoid per-request `flate2`).
    pub fn inflate_cached(asset: &'static EmbeddedAsset) -> Result<Arc<[u8]>, std::io::Error> {
        static CACHE: OnceLock<Mutex<InflateCache>> = OnceLock::new();
        if asset.uncompressed_len > MAX_INFLATE_CACHE_BYTES {
            return inflate_with_capacity(asset.gzipped, asset.uncompressed_len).map(Arc::from);
        }
        let cache = CACHE.get_or_init(|| {
            Mutex::new(InflateCache {
                entries: HashMap::new(),
                order: VecDeque::new(),
                bytes: 0,
            })
        });
        if let Some(hit) = cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .get(asset.name)
            .cloned()
        {
            return Ok(hit);
        }
        let raw: Arc<[u8]> = Arc::from(inflate_with_capacity(
            asset.gzipped,
            asset.uncompressed_len,
        )?);
        let size = raw.len();
        if size <= MAX_INFLATE_CACHE_BYTES {
            let mut g = cache.lock().unwrap_or_else(|e| e.into_inner());
            if !g.entries.contains_key(asset.name) {
                while g.bytes + size > MAX_INFLATE_CACHE_BYTES {
                    let Some(evict) = g.order.pop_front() else {
                        break;
                    };
                    if let Some(old) = g.entries.remove(evict) {
                        g.bytes = g.bytes.saturating_sub(old.len());
                    }
                }
                g.entries.insert(asset.name, Arc::clone(&raw));
                g.order.push_back(asset.name);
                g.bytes += size;
            }
        }
        Ok(raw)
    }

    /// Total compressed bytes stored in `.rodata`.
    pub fn total_compressed_bytes() -> usize {
        ASSETS.iter().map(|a| a.gzipped.len()).sum()
    }
}

pub use port::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_allowlist_matches_csharp() {
        assert_eq!(
            panel_content_type("index.html"),
            Some("text/html; charset=utf-8")
        );
        assert_eq!(
            panel_content_type("main.js"),
            Some("text/javascript; charset=utf-8")
        );
        assert_eq!(
            panel_content_type("style.css"),
            Some("text/css; charset=utf-8")
        );
        assert_eq!(
            panel_content_type("widgets/clock.js"),
            Some("text/javascript; charset=utf-8")
        );
        assert_eq!(
            panel_content_type("fonts/JetBrainsMono-Regular.woff2"),
            Some("font/woff2")
        );
        assert_eq!(panel_content_type("fonts/foo.bar.ttf"), Some("font/ttf"));

        // Rejections matching PanelFiles.cs
        assert_eq!(panel_content_type(""), None);
        assert_eq!(panel_content_type("../secrets"), None);
        assert_eq!(panel_content_type("widgets/../main.js"), None);
        assert_eq!(panel_content_type("fonts/OFL-JetBrainsMono.txt"), None);
        assert_eq!(panel_content_type("fonts/.ttf"), None);
        assert_eq!(panel_content_type("fonts/a..b.ttf"), None);
        assert_eq!(panel_content_type("sub/dir/a.js"), None);
        assert_eq!(panel_content_type("héllo wörld"), None);
        assert_eq!(panel_content_type("日本語"), None);
    }

    #[test]
    fn core_assets_embedded_and_compact() {
        let settings = lookup("settings.html").expect("settings.html embedded");
        assert_eq!(settings.content_type, "text/html; charset=utf-8");
        let raw = inflate(settings.gzipped).expect("inflate settings.html");
        assert!(raw.starts_with(b"<!doctype html>"));

        let catalog = lookup("__catalog__.json").expect("catalog embedded");
        let cat_raw = inflate(catalog.gzipped).expect("inflate catalog");
        let cat_str = String::from_utf8(cat_raw).expect("valid utf8 catalog");
        assert!(cat_str.starts_with("{\"cols\":12,\"rows\":6,\"maxRows\":18,\"widgets\":"));

        assert!(lookup_panel("index.html").is_some());
        assert!(lookup_panel("main.js").is_some());
        assert!(lookup_panel("does-not-exist.xyz").is_none());
        assert!(lookup("www/fonts/OFL-JetBrainsMono.txt").is_none());

        // Compressed asset footprint should stay well under 4 MB
        assert!(total_compressed_bytes() < 4 * 1024 * 1024);
    }

    #[test]
    fn panel_asset_lookup_and_inflate_cache_match_exact_bytes() {
        let a = lookup_panel_asset("index.html").expect("index.html asset");
        let b = lookup_panel("index.html").expect("index.html tuple");
        assert_eq!(a.content_type, b.0);
        assert_eq!(a.gzipped.len(), b.1.len());

        let direct = inflate(a.gzipped).expect("direct inflate");
        let cached1 = inflate_cached(a).expect("cached inflate 1");
        let cached2 = inflate_cached(a).expect("cached inflate 2");
        assert_eq!(&*cached1, direct.as_slice());
        assert_eq!(cached1.len(), a.uncompressed_len);
        assert!(std::sync::Arc::ptr_eq(&cached1, &cached2));

        assert!(lookup_panel_asset("main.js").is_some());
        assert!(lookup_panel_asset("style.css").is_some());
        assert!(lookup_panel_asset("../etc/passwd").is_none());
    }
}
