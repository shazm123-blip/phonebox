//! Pre-compressed static embedded web assets and `PanelFiles` allowlist.
//!
//! Assets are gzip-compressed at build time into `.rodata` (~2.9 MB total) and
//! decompressed only on demand when a client does not accept gzip, avoiding the
//! ~9.6 MB permanent heap footprint of `rust-embed` decompression caches.

use std::io::Read;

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

    /// Looks up a `/panel/{*file}` resource applying `panel_content_type` first.
    pub fn lookup_panel(file: &str) -> Option<(&'static str, &'static [u8])> {
        let mime = panel_content_type(file)?;
        let key = format!("www/{file}");
        let asset = lookup(&key)?;
        Some((mime, asset.gzipped))
    }

    /// Decompresses an embedded gzipped asset into an owned `Vec<u8>`.
    pub fn inflate(gzipped: &[u8]) -> Result<Vec<u8>, std::io::Error> {
        let mut dec = GzDecoder::new(gzipped);
        let mut out = Vec::new();
        dec.read_to_end(&mut out)?;
        Ok(out)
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
}
