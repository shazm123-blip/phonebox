//! Native macOS `AppCatalog` (`agent/PhoneBox.Agent/AppCatalog.cs`).
//! Scans `/Applications`, `/System/Applications`, and `~/Applications` (top level + 1 level deep),
//! computes exact 16-hex SHA-256 IDs, extracts icons on-demand (zero background warm storm), and opens apps safely by ID.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::icons;

const RESCAN_INTERVAL: Duration = Duration::from_secs(5 * 60);
const FAILURE_RETRY: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Serialize)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing)]
    pub path: PathBuf,
}

/// First 16 lowercase hex characters of `SHA256(path_utf8)` (`AppCatalog.IdOf`).
pub fn id_of(path: &str) -> String {
    let digest = Sha256::digest(path.as_bytes());
    let mut out = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Case-insensitive UTF-16/Unicode ordinal comparison matching `.NET StringComparer.OrdinalIgnoreCase`
/// (compares Unicode scalar values folded via ASCII/Unicode uppercase so ASCII & CJK order identically).
fn ordinal_ignore_case_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ia = a.chars();
    let mut ib = b.chars();
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(ca), Some(cb)) => {
                // `.NET` OrdinalIgnoreCase folds each char with simple invariant uppercase
                let ua = ca.to_uppercase().next().unwrap_or(ca);
                let ub = cb.to_uppercase().next().unwrap_or(cb);
                if ua != ub {
                    return ua.cmp(&ub);
                }
            }
        }
    }
}

fn scan_bundles(root: &Path) -> Vec<PathBuf> {
    if !root.is_dir() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if fname.starts_with('.') {
            continue;
        }
        if fname.to_ascii_lowercase().ends_with(".app") {
            out.push(path);
            continue;
        }
        // One level deep (e.g. /System/Applications/Utilities)
        if let Ok(inner) = fs::read_dir(&path) {
            for sub in inner.flatten() {
                let sp = sub.path();
                let Ok(smeta) = fs::metadata(&sp) else {
                    continue;
                };
                if !smeta.is_dir() {
                    continue;
                }
                if let Some(sname) = sp.file_name().and_then(|s| s.to_str())
                    && !sname.starts_with('.')
                    && sname.to_ascii_lowercase().ends_with(".app")
                {
                    out.push(sp);
                }
            }
        }
    }
    out
}

const MAX_CACHED_APP_ICONS: usize = 128;

struct CatalogCache {
    apps: Vec<AppEntry>,
    by_id: HashMap<String, AppEntry>,
    scanned_at: Option<Instant>,
    icons: HashMap<String, (Option<Vec<u8>>, Instant)>,
}

pub struct AppCatalog {
    config: Arc<pb_config::ConfigStore>,
    roots: Vec<PathBuf>,
    cache: Mutex<CatalogCache>,
}

impl AppCatalog {
    pub fn new(config: Arc<pb_config::ConfigStore>) -> Arc<Self> {
        let home = pb_config::paths::home_dir();
        Self::with_roots(
            config,
            vec![
                PathBuf::from("/Applications"),
                PathBuf::from("/System/Applications"),
                home.join("Applications"),
            ],
        )
    }

    pub fn with_roots(config: Arc<pb_config::ConfigStore>, roots: Vec<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            config,
            roots,
            cache: Mutex::new(CatalogCache {
                apps: Vec::new(),
                by_id: HashMap::new(),
                scanned_at: None,
                icons: HashMap::new(),
            }),
        })
    }

    pub fn open_allowed(&self) -> bool {
        let (live, _) = self.config.get_cached();
        live.get("pages")
            .and_then(Value::as_array)
            .map(|pages| {
                pages.iter().any(|p| {
                    p.get("enabled").and_then(Value::as_bool) != Some(false)
                        && p.get("widgets")
                            .and_then(Value::as_array)
                            .is_some_and(|ws| {
                                ws.iter()
                                    .any(|w| w.get("type").and_then(Value::as_str) == Some("apps"))
                            })
                })
            })
            .unwrap_or(false)
    }

    pub fn rescan(&self) -> Vec<AppEntry> {
        let mut by_id: HashMap<String, AppEntry> = HashMap::new();
        for root in &self.roots {
            for bundle in scan_bundles(root) {
                let path_str = bundle.to_string_lossy().into_owned();
                let id = id_of(&path_str);
                let name = bundle
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if name.is_empty() {
                    continue;
                }
                by_id.entry(id.clone()).or_insert(AppEntry {
                    id,
                    name,
                    path: bundle,
                });
            }
        }
        let mut list: Vec<AppEntry> = by_id.values().cloned().collect();
        list.sort_by(|a, b| ordinal_ignore_case_cmp(&a.name, &b.name));
        let mut g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        g.apps = list.clone();
        g.by_id = by_id;
        g.scanned_at = Some(Instant::now());
        list
    }

    fn ensure_scanned(&self) {
        let needs_scan = {
            let g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            g.scanned_at.is_none_or(|t| t.elapsed() > RESCAN_INTERVAL)
        };
        if needs_scan {
            let _ = self.rescan();
        }
    }

    pub fn list(&self) -> Vec<AppEntry> {
        {
            let g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if g.scanned_at.is_some_and(|t| t.elapsed() <= RESCAN_INTERVAL) {
                return g.apps.clone();
            }
        }
        self.rescan()
    }

    pub fn find(&self, id: &str) -> Option<AppEntry> {
        if id.is_empty() {
            return None;
        }
        self.ensure_scanned();
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .by_id
            .get(id)
            .cloned()
    }

    /// Opens an app bundle by its scanned ID via `/usr/bin/open` (no shell, never accepts raw paths).
    pub fn open(&self, id: &str) -> Result<(), String> {
        if !self.open_allowed() {
            return Err("Add an All apps widget to a page to open apps from the phone".to_string());
        }
        let Some(app) = self.find(id) else {
            return Err("Unknown app".to_string());
        };
        if !app.path.is_dir() {
            return Err(format!("{} is no longer installed", app.name));
        }
        let ok = Command::new("/usr/bin/open")
            .arg(&app.path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            Ok(())
        } else {
            Err(format!("Could not open {}", app.name))
        }
    }

    /// On-demand 96px PNG icon with memory + disk cache (`$TMPDIR/phonebox-app-icons/<id>.png`).
    pub fn icon(&self, id: &str) -> Option<Vec<u8>> {
        let app = self.find(id)?;
        {
            let g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((png, at)) = g.icons.get(id)
                && (png.is_some() || at.elapsed() < FAILURE_RETRY)
            {
                return png.clone();
            }
        }
        let cache_dir = std::env::temp_dir().join("phonebox-app-icons");
        let cached_file = cache_dir.join(format!("{id}.png"));
        let png = if let Ok(bytes) = fs::read(&cached_file)
            && !bytes.is_empty()
        {
            Some(bytes)
        } else {
            let generated = icons::bundle_icon_png(&app.path, 96, true);
            if let Some(ref bytes) = generated
                && fs::create_dir_all(&cache_dir).is_ok()
            {
                let mut nonce = 0u64;
                // SAFETY: `arc4random_buf` fills an owned stack `u64` on macOS.
                unsafe {
                    libc::arc4random_buf(
                        (&mut nonce as *mut u64).cast(),
                        std::mem::size_of::<u64>(),
                    );
                }
                let tmp = cache_dir.join(format!("{id}.{nonce:016x}.tmp.png"));
                if fs::write(&tmp, bytes).is_ok() {
                    let _ = fs::rename(&tmp, &cached_file);
                }
            }
            generated
        };
        let mut g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if g.icons.len() >= MAX_CACHED_APP_ICONS
            && !g.icons.contains_key(id)
            && let Some(oldest) = g
                .icons
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(k, _)| k.clone())
        {
            g.icons.remove(&oldest);
        }
        g.icons
            .insert(id.to_string(), (png.clone(), Instant::now()));
        png
    }
}
