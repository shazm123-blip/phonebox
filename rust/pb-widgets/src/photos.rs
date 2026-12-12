//! Photo frame (local folder + Immich album) with macOS `sips` downscaling, disk cache,
//! strict path/symlink safety, and per-run HMAC-SHA256 photo IDs (`PhotoFrame.cs`, `ImmichPhotos.cs`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use pb_config::ConfigStore;
use pb_config::widget_edits::find_panel_widget_options;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::net::{CurlOptions, FetchError, PHONEBOX_UA, curl_fetch};

type HmacSha256 = Hmac<Sha256>;

const SCAN_EVERY: Duration = Duration::from_secs(5 * 60);
const MAX_DEPTH: usize = 6;
const MAX_ENTRIES: usize = 50_000;
const MAX_FILES: usize = 5_000;
const MAX_SOURCE_BYTES: u64 = 60 * 1024 * 1024;
const DIRECT_MAX_BYTES: u64 = 400_000;
const PHONE_SAFE_MAX_BYTES: u64 = 6 * 1024 * 1024;
const PHONE_SAFE_MAX_SIDE: u32 = 8_192;
const PHONE_SAFE_MAX_PIXELS: u64 = 16_777_216;
const SCALE_MAX_PIXELS: u64 = 100_000_000;
const SCALE_UNKNOWN_MAX_BYTES: u64 = 30 * 1024 * 1024;
const MAX_FAILED_CACHE: usize = 1_000;

const IMMICH_TIMEOUT: Duration = Duration::from_secs(30);
const IMMICH_MAX_JSON: usize = 16 * 1024 * 1024;
const IMMICH_MAX_IMAGE: usize = 12 * 1024 * 1024;
const IMMICH_PAGE_SIZE: usize = 1000;
const IMMICH_MAX_PAGES: usize = 10;

const NOT_SHOWN_ERR: &str = "Add a Photo frame widget to a page to show photos";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotosListResponse {
    pub ids: Vec<String>,
    pub error: Option<String>,
    pub scanning: bool,
}

#[derive(Debug, Clone)]
pub struct PhotoPayload {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImmichAlbumsRequest {
    pub url: Option<String>,
    pub key: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImmichAlbum {
    pub id: String,
    pub name: String,
    pub count: i64,
}

#[derive(Debug, Clone)]
enum PhotoEntry {
    Folder {
        id: String,
        path: PathBuf,
        root: PathBuf,
        caption: String,
        mtime_ticks: i64,
        len: u64,
    },
    Immich {
        id: String,
        asset_id: String,
        caption: String,
    },
}

impl PhotoEntry {
    fn id(&self) -> &str {
        match self {
            PhotoEntry::Folder { id, .. } | PhotoEntry::Immich { id, .. } => id,
        }
    }

    fn caption(&self) -> &str {
        match self {
            PhotoEntry::Folder { caption, .. } | PhotoEntry::Immich { caption, .. } => caption,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SourceSpec {
    Unconfigured,
    Folder {
        folder: String,
        subfolders: bool,
    },
    Immich {
        url: String,
        key: String,
        album: String,
    },
}

impl SourceSpec {
    fn cache_key(&self) -> String {
        match self {
            SourceSpec::Unconfigured => String::new(),
            SourceSpec::Folder { folder, subfolders } => format!("folder:{folder}:{subfolders}"),
            SourceSpec::Immich { url, album, .. } => format!("immich:{url}:{album}"),
        }
    }
}

struct FrameState {
    key: String,
    generation: u64,
    scanned_at: Option<Instant>,
    scanning: bool,
    error: Option<String>,
    entries: Vec<PhotoEntry>,
    by_id: HashMap<String, usize>,
    failed_scales: HashSet<String>,
}

pub struct PhotoFrame {
    cfg: Arc<ConfigStore>,
    cache_dir: PathBuf,
    hmac_key: [u8; 32],
    state: Arc<Mutex<FrameState>>,
    scale_lock: Arc<tokio::sync::Mutex<()>>,
}

impl PhotoFrame {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        let mut hmac_key = [0u8; 32];
        if let Ok(mut f) = fs::File::open("/dev/urandom") {
            let _ = f.read_exact(&mut hmac_key);
        } else {
            let h = Sha256::digest(pb_config::new_token().as_bytes());
            hmac_key.copy_from_slice(&h);
        }
        let cache_dir = cfg.config_dir().join("photos-cache");
        Self {
            cfg,
            cache_dir,
            hmac_key,
            state: Arc::new(Mutex::new(FrameState {
                key: String::new(),
                generation: 0,
                scanned_at: None,
                scanning: false,
                error: None,
                entries: Vec::new(),
                by_id: HashMap::new(),
                failed_scales: HashSet::new(),
            })),
            scale_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub fn settings_saved(&self) {
        let (live, _) = self.cfg.get_cached();
        let spec = read_source_spec(&live);
        let shown = is_photos_shown(&live);
        let new_key = spec.cache_key();
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(spec, SourceSpec::Unconfigured) {
            g.generation += 1;
            g.key.clear();
            g.scanned_at = None;
            g.scanning = false;
            g.error = None;
            g.entries.clear();
            g.by_id.clear();
            g.failed_scales.clear();
            drop(g);
            if self.cache_dir.exists() {
                let _ = fs::remove_dir_all(&self.cache_dir);
            }
            return;
        }
        if !shown || new_key != g.key {
            g.generation += 1;
            g.key = new_key;
            g.scanned_at = None;
            g.scanning = false;
            g.error = None;
            g.entries.clear();
            g.by_id.clear();
            g.failed_scales.clear();
        }
    }

    /// `GET /api/photos` (`PhotoFrame.cs`).
    pub fn list(self: &Arc<Self>) -> PhotosListResponse {
        let (live, _) = self.cfg.get_cached();
        let spec = read_source_spec(&live);
        if matches!(spec, SourceSpec::Unconfigured) {
            if self.cache_dir.exists() {
                let _ = fs::remove_dir_all(&self.cache_dir);
            }
            return PhotosListResponse {
                ids: Vec::new(),
                error: None,
                scanning: false,
            };
        }
        if !is_photos_shown(&live) {
            return PhotosListResponse {
                ids: Vec::new(),
                error: Some(NOT_SHOWN_ERR.to_string()),
                scanning: false,
            };
        }

        let key = spec.cache_key();
        let mut trigger_scan: Option<(u64, SourceSpec, String)> = None;
        let resp = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.key != key {
                g.generation += 1;
                g.key = key.clone();
                g.scanned_at = None;
                g.scanning = false;
                g.error = None;
                g.entries.clear();
                g.by_id.clear();
                g.failed_scales.clear();
            }
            let stale = g.scanned_at.is_none_or(|t| t.elapsed() >= SCAN_EVERY);
            if stale && !g.scanning {
                g.scanning = true;
                trigger_scan = Some((g.generation, spec.clone(), key.clone()));
            }
            let first_scanning = g.scanning && g.scanned_at.is_none() && g.entries.is_empty();
            PhotosListResponse {
                ids: g.entries.iter().map(|e| e.id().to_string()).collect(),
                error: if first_scanning {
                    None
                } else {
                    g.error.clone()
                },
                scanning: first_scanning,
            }
        };

        if let Some((generation, spec, k)) = trigger_scan {
            let me = Arc::clone(self);
            tokio::spawn(async move {
                let outcome = tokio::task::spawn_blocking(move || {
                    me.run_scan_blocking(&spec, generation, &k);
                })
                .await;
                let _ = outcome;
            });
        }
        resp
    }

    /// `GET /api/photos/{id}` (`PhotoFrame.cs`).
    pub async fn fetch(self: &Arc<Self>, id: &str) -> Result<PhotoPayload, String> {
        let (live, _) = self.cfg.get_cached();
        if !is_photos_shown(&live) {
            return Err(NOT_SHOWN_ERR.to_string());
        }
        let spec = read_source_spec(&live);
        let entry = {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.by_id.get(id).and_then(|&idx| g.entries.get(idx)).cloned()
        };
        let Some(entry) = entry else {
            return Err("Unknown photo".to_string());
        };

        match entry {
            PhotoEntry::Folder {
                path,
                root,
                mtime_ticks,
                len,
                ..
            } => {
                // Fast lock-free path for direct small images and disk-cache hits; only serialize `sips` misses.
                let me_fast = Arc::clone(self);
                let root_fast = root.clone();
                let path_fast = path.clone();
                let fast = tokio::task::spawn_blocking(move || {
                    me_fast.try_serve_folder_photo_cached(&root_fast, &path_fast, mtime_ticks, len)
                })
                .await
                .unwrap_or_else(|_| Err("That photo can't be shown".to_string()))?;
                if let Some(payload) = fast {
                    return Ok(payload);
                }
                let _guard = self.scale_lock.lock().await;
                let me = Arc::clone(self);
                tokio::task::spawn_blocking(move || {
                    me.serve_folder_photo(&root, &path, mtime_ticks, len)
                })
                .await
                .unwrap_or_else(|_| Err("That photo can't be shown".to_string()))
            }
            PhotoEntry::Immich { asset_id, .. } => {
                let SourceSpec::Immich { url, key, .. } = spec else {
                    return Err("Unknown photo".to_string());
                };
                tokio::task::spawn_blocking(move || fetch_immich_thumbnail(&url, &key, &asset_id))
                    .await
                    .unwrap_or_else(|_| Err("That photo is no longer available".to_string()))
            }
        }
    }

    /// `GET /api/photos/{id}/name?widget=...` (`Program.cs:857`).
    pub fn photo_name(
        &self,
        id: &str,
        device_id: Option<&str>,
        widget: Option<&str>,
    ) -> Option<String> {
        let (live, _) = self.cfg.get_cached();
        let opts = find_panel_widget_options(&live, device_id, widget, "photos")?;
        if opts.get("filename").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let cap = g
            .by_id
            .get(id)
            .and_then(|&idx| g.entries.get(idx))?
            .caption();
        if cap.is_empty() {
            None
        } else {
            Some(cap.to_string())
        }
    }

    /// `POST /api/immich/albums` (local-only).
    pub async fn immich_albums(&self, req: ImmichAlbumsRequest) -> Value {
        let (live, _) = self.cfg.get_cached();
        let saved_url = live
            .get("photos")
            .and_then(|p| p.get("immichUrl"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let saved_key = live
            .get("photos")
            .and_then(|p| p.get("immichKey"))
            .and_then(Value::as_str)
            .unwrap_or("");

        let raw_url = req.url.as_deref().unwrap_or("").trim().to_string();
        let mut raw_key = req.key.as_deref().unwrap_or("").trim().to_string();
        if raw_key.is_empty()
            && parse_immich_server(&raw_url).is_some()
            && parse_immich_server(&raw_url) == parse_immich_server(saved_url)
        {
            raw_key = saved_key.to_string();
        }
        let Some(server) = parse_immich_server(&raw_url) else {
            return json!({ "error": "Enter the Immich server's http or https address" });
        };
        if !is_valid_immich_key(&raw_key) {
            return json!({ "error": "Enter an Immich API key" });
        }
        let res = tokio::task::spawn_blocking(move || fetch_immich_albums(&server, &raw_key))
            .await
            .unwrap_or_else(|_| Err("Could not reach the Immich server".to_string()));
        match res {
            Ok(albums) => json!({ "albums": albums }),
            Err(err) => json!({ "error": err }),
        }
    }

    fn sign_id(&self, data: &str) -> String {
        let mut mac = HmacSha256::new_from_slice(&self.hmac_key).expect("hmac key");
        mac.update(data.as_bytes());
        hex::encode(mac.finalize().into_bytes())[..16].to_string()
    }

    fn run_scan_blocking(&self, spec: &SourceSpec, generation: u64, key: &str) {
        let result: Result<Vec<PhotoEntry>, (String, bool)> = match spec {
            SourceSpec::Unconfigured => Ok(Vec::new()),
            SourceSpec::Folder { folder, subfolders } => self
                .scan_folder(folder, *subfolders)
                .map_err(|e| (e, false)),
            SourceSpec::Immich {
                url,
                key: api_key,
                album,
            } => self.scan_immich(url, api_key, album),
        };

        let mut keep_cache_files: Option<HashSet<String>> = None;
        {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.generation != generation || g.key != key {
                return;
            }
            g.scanning = false;
            g.scanned_at = Some(Instant::now());
            match result {
                Ok(entries) => {
                    if matches!(spec, SourceSpec::Folder { .. }) {
                        let keep: HashSet<String> = entries
                            .iter()
                            .filter_map(|e| match e {
                                PhotoEntry::Folder {
                                    path,
                                    mtime_ticks,
                                    len,
                                    ..
                                } => Some(cache_filename(path, *mtime_ticks, *len)),
                                _ => None,
                            })
                            .collect();
                        keep_cache_files = Some(keep);
                    }
                    g.by_id = entries
                        .iter()
                        .enumerate()
                        .map(|(i, e)| (e.id().to_string(), i))
                        .collect();
                    g.entries = entries;
                    g.error = None;
                }
                Err((msg, transient)) => {
                    g.error = Some(msg);
                    if !transient || g.entries.is_empty() {
                        g.entries.clear();
                        g.by_id.clear();
                    }
                }
            }
        }

        if let Some(keep) = keep_cache_files {
            prune_orphan_cache(&self.cache_dir, &keep);
        }
    }

    fn scan_folder(&self, raw_folder: &str, subfolders: bool) -> Result<Vec<PhotoEntry>, String> {
        let root = validate_photo_root(raw_folder)?;
        let root_str = root.to_string_lossy().trim_end_matches('/').to_string();
        let mut entries = Vec::new();
        let mut seen_entries = 0usize;
        let mut stack: Vec<(PathBuf, usize)> = vec![(root.clone(), 0)];

        while let Some((dir, depth)) = stack.pop() {
            let Ok(rd) = fs::read_dir(&dir) else {
                continue;
            };
            let mut children: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            children.sort();
            for p in children {
                seen_entries += 1;
                if seen_entries > MAX_ENTRIES || entries.len() >= MAX_FILES {
                    break;
                }
                let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if name.starts_with('.') {
                    continue;
                }
                let Ok(meta) = fs::symlink_metadata(&p) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    continue;
                }
                if meta.is_dir() {
                    if subfolders && depth < MAX_DEPTH {
                        stack.push((p, depth + 1));
                    }
                    continue;
                }
                if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_SOURCE_BYTES {
                    continue;
                }
                let ext = p
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif") {
                    continue;
                }
                let rel = p
                    .strip_prefix(&root)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                let id = self.sign_id(&format!("{root_str}\n{rel}"));
                let caption = clean_caption(p.file_stem().and_then(|s| s.to_str()).unwrap_or(""));
                let mtime_ticks = mtime_to_ticks(meta.modified().ok());
                entries.push(PhotoEntry::Folder {
                    id,
                    path: p,
                    root: root.clone(),
                    caption,
                    mtime_ticks,
                    len: meta.len(),
                });
            }
            if seen_entries > MAX_ENTRIES || entries.len() >= MAX_FILES {
                break;
            }
        }
        Ok(entries)
    }

    fn scan_immich(
        &self,
        raw_url: &str,
        api_key: &str,
        album: &str,
    ) -> Result<Vec<PhotoEntry>, (String, bool)> {
        let Some(server) = parse_immich_server(raw_url) else {
            return Err((
                "Enter the Immich server's http or https address".to_string(),
                false,
            ));
        };
        if !is_valid_immich_key(api_key) {
            return Err(("Enter an Immich API key".to_string(), false));
        }
        let album = album.trim();
        if !is_uuid(album) {
            return Err(("Choose an Immich album".to_string(), false));
        }

        let search_url = format!("{server}/api/search/metadata");
        let mut entries = Vec::new();
        for page in 1..=IMMICH_MAX_PAGES {
            let body = json!({
                "albumIds": [album],
                "type": "IMAGE",
                "size": IMMICH_PAGE_SIZE,
                "page": page,
            })
            .to_string();
            let hdrs = [
                ("x-api-key", api_key),
                ("Content-Type", "application/json"),
                ("Accept", "application/json"),
            ];
            let mut opts = CurlOptions::get(&search_url);
            opts.method = "POST";
            opts.headers = &hdrs;
            opts.body = Some(body.as_bytes());
            opts.user_agent = PHONEBOX_UA;
            opts.timeout = IMMICH_TIMEOUT;
            opts.connect_timeout = Duration::from_secs(10);
            opts.max_body_bytes = IMMICH_MAX_JSON;
            opts.allow_redirects = None;

            let resp = match curl_fetch(&opts) {
                Ok(r) => r,
                Err(FetchError::Timeout) => {
                    return Err(("Immich took too long to answer".to_string(), true));
                }
                Err(_) => {
                    return Err(("Could not reach the Immich server".to_string(), true));
                }
            };
            if !(200..300).contains(&resp.status) {
                return Err(classify_immich_error(resp.status, &resp.body));
            }
            let Ok(val) = serde_json::from_slice::<Value>(&resp.body) else {
                return Err(("Immich returned an unreadable answer".to_string(), false));
            };
            let Some(items) = val
                .get("assets")
                .and_then(|a| a.get("items"))
                .and_then(Value::as_array)
            else {
                break;
            };
            let count = items.len();
            for item in items {
                if entries.len() >= MAX_FILES {
                    break;
                }
                let Some(obj) = item.as_object() else {
                    continue;
                };
                if obj.get("isTrashed").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                if obj.get("type").and_then(Value::as_str) != Some("IMAGE") {
                    continue;
                }
                let Some(aid) = obj.get("id").and_then(Value::as_str).filter(|s| is_uuid(s)) else {
                    continue;
                };
                let orig = obj
                    .get("originalFileName")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let stem = Path::new(orig)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(orig);
                let id = self.sign_id(&format!("immich:{album}\n{aid}"));
                entries.push(PhotoEntry::Immich {
                    id,
                    asset_id: aid.to_string(),
                    caption: clean_caption(stem),
                });
            }
            if count < IMMICH_PAGE_SIZE || entries.len() >= MAX_FILES {
                break;
            }
        }
        Ok(entries)
    }

    /// Serves a folder photo without taking `scale_lock` if it is a direct phone-safe image or a disk-cache hit.
    /// Returns `Ok(None)` when `sips` downscaling is needed under `scale_lock`.
    fn try_serve_folder_photo_cached(
        &self,
        root: &Path,
        path: &Path,
        expected_mtime: i64,
        expected_len: u64,
    ) -> Result<Option<PhotoPayload>, String> {
        verify_no_symlink_ancestors(root, path)?;
        let meta = fs::symlink_metadata(path)
            .map_err(|_| "That photo is no longer available".to_string())?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err("That photo is no longer available".to_string());
        }
        let len = meta.len();
        if len == 0 || len > MAX_SOURCE_BYTES {
            return Err("That photo is too large to show".to_string());
        }
        let actual_mtime = mtime_to_ticks(meta.modified().ok());
        let cache_name = cache_filename(
            path,
            if actual_mtime != 0 {
                actual_mtime
            } else {
                expected_mtime
            },
            if len != 0 { len } else { expected_len },
        );
        let cache_path = self.cache_dir.join(&cache_name);
        if let Ok(cached) = fs::read(&cache_path)
            && !cached.is_empty()
        {
            return Ok(Some(PhotoPayload {
                bytes: cached,
                content_type: "image/jpeg",
            }));
        }
        if len <= DIRECT_MAX_BYTES {
            let bytes =
                fs::read(path).map_err(|_| "That photo is no longer available".to_string())?;
            let Some((mime, dims)) = sniff_image_and_dims(&bytes) else {
                return Err("That photo can't be shown".to_string());
            };
            let phone_safe = dims.is_some_and(|(w, h)| {
                w >= 1
                    && h >= 1
                    && w <= PHONE_SAFE_MAX_SIDE
                    && h <= PHONE_SAFE_MAX_SIDE
                    && (w as u64) * (h as u64) <= PHONE_SAFE_MAX_PIXELS
                    && len <= PHONE_SAFE_MAX_BYTES
            });
            if phone_safe {
                return Ok(Some(PhotoPayload {
                    bytes,
                    content_type: mime,
                }));
            }
        }
        Ok(None)
    }

    fn serve_folder_photo(
        &self,
        root: &Path,
        path: &Path,
        expected_mtime: i64,
        expected_len: u64,
    ) -> Result<PhotoPayload, String> {
        verify_no_symlink_ancestors(root, path)?;
        let meta = fs::symlink_metadata(path)
            .map_err(|_| "That photo is no longer available".to_string())?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err("That photo is no longer available".to_string());
        }
        let len = meta.len();
        if len == 0 || len > MAX_SOURCE_BYTES {
            return Err("That photo is too large to show".to_string());
        }

        let mut head = vec![0u8; (len as usize).min(256 * 1024)];
        {
            let mut f = fs::File::open(path)
                .map_err(|_| "That photo is no longer available".to_string())?;
            f.read_exact(&mut head)
                .map_err(|_| "That photo is no longer available".to_string())?;
        }
        let Some((mime, dims)) = sniff_image_and_dims(&head) else {
            return Err("That photo can't be shown".to_string());
        };
        let phone_safe = dims.is_some_and(|(w, h)| {
            w >= 1
                && h >= 1
                && w <= PHONE_SAFE_MAX_SIDE
                && h <= PHONE_SAFE_MAX_SIDE
                && (w as u64) * (h as u64) <= PHONE_SAFE_MAX_PIXELS
                && len <= PHONE_SAFE_MAX_BYTES
        });
        let is_gif_or_webp = matches!(mime, "image/gif" | "image/webp");
        if (is_gif_or_webp || len <= DIRECT_MAX_BYTES) && phone_safe {
            let bytes =
                fs::read(path).map_err(|_| "That photo is no longer available".to_string())?;
            return Ok(PhotoPayload {
                bytes,
                content_type: mime,
            });
        }
        if is_gif_or_webp {
            return Err("That photo is too large to show".to_string());
        }

        // Check scaling pixel / size limits for JPEG / PNG
        let can_scale = match dims {
            Some((w, h)) => (w as u64) * (h as u64) <= SCALE_MAX_PIXELS,
            None => len <= SCALE_UNKNOWN_MAX_BYTES,
        };
        if !can_scale {
            return Err("That photo is too large to show".to_string());
        }

        let actual_mtime = mtime_to_ticks(meta.modified().ok());
        let cache_name = cache_filename(
            path,
            if actual_mtime != 0 {
                actual_mtime
            } else {
                expected_mtime
            },
            if len != 0 { len } else { expected_len },
        );
        let cache_path = self.cache_dir.join(&cache_name);
        if let Ok(cached) = fs::read(&cache_path)
            && !cached.is_empty()
        {
            return Ok(PhotoPayload {
                bytes: cached,
                content_type: "image/jpeg",
            });
        }

        {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.failed_scales.contains(&cache_name) {
                return Err("That photo can't be shown".to_string());
            }
        }

        if let Ok(scaled) = scale_via_macos_sips(path) {
            ensure_private_dir(&self.cache_dir);
            let tmp = self.cache_dir.join(format!("{cache_name}.tmp"));
            if pb_config::paths::write_all_private(&tmp, &scaled).is_ok() {
                let _ = fs::rename(&tmp, &cache_path);
            }
            return Ok(PhotoPayload {
                bytes: scaled,
                content_type: "image/jpeg",
            });
        }

        if phone_safe {
            let bytes =
                fs::read(path).map_err(|_| "That photo is no longer available".to_string())?;
            return Ok(PhotoPayload {
                bytes,
                content_type: mime,
            });
        }

        {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.failed_scales.len() >= MAX_FAILED_CACHE {
                g.failed_scales.clear();
            }
            g.failed_scales.insert(cache_name);
        }
        Err("That photo can't be shown".to_string())
    }
}

fn read_source_spec(cfg: &serde_json::Map<String, Value>) -> SourceSpec {
    let Some(p) = cfg.get("photos").and_then(Value::as_object) else {
        return SourceSpec::Unconfigured;
    };
    let source = p.get("source").and_then(Value::as_str).unwrap_or("folder");
    if source.eq_ignore_ascii_case("immich") {
        let url = p
            .get("immichUrl")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let key = p
            .get("immichKey")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let album = p
            .get("immichAlbum")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if url.is_empty() && key.is_empty() && album.is_empty() {
            SourceSpec::Unconfigured
        } else {
            SourceSpec::Immich { url, key, album }
        }
    } else {
        let folder = p
            .get("folder")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if folder.is_empty() {
            SourceSpec::Unconfigured
        } else {
            let subfolders = p.get("subfolders").and_then(Value::as_bool).unwrap_or(true);
            SourceSpec::Folder { folder, subfolders }
        }
    }
}

fn is_photos_shown(cfg: &serde_json::Map<String, Value>) -> bool {
    if pb_ai::http_client::enabled_widgets(cfg)
        .into_iter()
        .any(|w| w.wtype == "photos")
    {
        return true;
    }
    cfg.get("pages")
        .and_then(Value::as_array)
        .is_some_and(|pages| {
            pages.iter().any(|p| {
                p.get("enabled").and_then(Value::as_bool) != Some(false)
                    && p.get("photoBg")
                        .and_then(Value::as_object)
                        .is_some_and(|bg| {
                            bg.get("enabled").and_then(Value::as_bool) == Some(true)
                                && bg.get("source").and_then(Value::as_str) != Some("image")
                        })
            })
        })
}

/// Exact port of `PhotoFrame.RefuseRoot` on macOS.
pub fn validate_photo_root(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 1024
        || trimmed.starts_with("//")
        || trimmed.starts_with("\\\\")
    {
        return Err("Choose a valid local folder for photos".to_string());
    }
    let p = PathBuf::from(trimmed);
    if !p.is_absolute() {
        return Err("Choose a full path to a folder".to_string());
    }
    let canon =
        fs::canonicalize(&p).map_err(|_| "That photo folder could not be found".to_string())?;
    if !canon.is_dir() {
        return Err("That photo folder could not be found".to_string());
    }
    let home = fs::canonicalize(pb_config::paths::home_dir())
        .unwrap_or_else(|_| pb_config::paths::home_dir());
    let home_parent = home.parent().map(Path::to_path_buf);
    let cfg_dir = fs::canonicalize(pb_config::paths::config_dir())
        .unwrap_or_else(|_| pb_config::paths::config_dir());

    if canon == Path::new("/")
        || canon == home
        || home_parent.as_deref() == Some(canon.as_path())
        || canon.starts_with(&cfg_dir)
    {
        return Err(
            "Choose a subfolder for photos rather than a home or system folder".to_string(),
        );
    }
    for blocked in [
        "/etc",
        "/proc",
        "/sys",
        "/dev",
        "/System",
        "/Library",
        "/usr",
        "/private/etc",
    ] {
        let bp = Path::new(blocked);
        if canon == bp || canon.starts_with(bp) {
            return Err("Choose a subfolder for photos rather than a system folder".to_string());
        }
    }
    Ok(canon)
}

fn verify_no_symlink_ancestors(root: &Path, path: &Path) -> Result<(), String> {
    let rel = path
        .strip_prefix(root)
        .map_err(|_| "That photo is no longer available".to_string())?;
    let mut cur = root.to_path_buf();
    for comp in rel.components() {
        let Component::Normal(seg) = comp else {
            return Err("That photo is no longer available".to_string());
        };
        cur.push(seg);
        let meta = fs::symlink_metadata(&cur)
            .map_err(|_| "That photo is no longer available".to_string())?;
        if meta.file_type().is_symlink() {
            return Err("That photo is no longer available".to_string());
        }
    }
    Ok(())
}

fn mtime_to_ticks(t: Option<SystemTime>) -> i64 {
    t.and_then(|st| st.duration_since(UNIX_EPOCH).ok())
        .map(|d| (d.as_nanos() / 100) as i64)
        .unwrap_or(0)
}

fn cache_filename(path: &Path, mtime_ticks: i64, len: u64) -> String {
    let hash = hex::encode(Sha256::digest(path.to_string_lossy().as_bytes()));
    format!("{}-{:x}-{:x}.jpg", &hash[..20], mtime_ticks, len)
}

fn ensure_private_dir(dir: &Path) {
    let _ = fs::create_dir_all(dir);
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
}

fn prune_orphan_cache(dir: &Path, keep: &HashSet<String>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().into_owned();
        if !keep.contains(&name) {
            let _ = fs::remove_file(ent.path());
        }
    }
}

fn scale_via_macos_sips(path: &Path) -> Result<Vec<u8>, ()> {
    let out_path =
        std::env::temp_dir().join(format!("phonebox-photo-{}.jpg", pb_config::new_token()));
    let src_s = path.to_string_lossy().into_owned();
    let out_s = out_path.to_string_lossy().into_owned();
    let res = pb_ai::http_client::run_command_bounded(
        Path::new("/usr/bin/sips"),
        &[
            "-Z",
            "1600",
            "-s",
            "format",
            "jpeg",
            "-s",
            "formatOptions",
            "85",
            &src_s,
            "--out",
            &out_s,
        ],
        Duration::from_secs(20),
        4096,
        4096,
    );
    let bytes = match res {
        Ok(o) if o.exit_code == 0 => fs::read(&out_path).ok().filter(|b| !b.is_empty()),
        _ => None,
    };
    let _ = fs::remove_file(&out_path);
    bytes.ok_or(())
}

fn clean_caption(stem: &str) -> String {
    stem.chars()
        .filter(|&c| {
            !c.is_control()
                && !matches!(
                    c,
                    '\u{202A}'..='\u{202E}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{200E}'
                        | '\u{200F}'
                        | '\u{061C}'
                        | '\u{FEFF}'
                )
        })
        .collect::<String>()
        .trim()
        .chars()
        .take(120)
        .collect()
}

// ------------------------------------------------------------------ Image magic & dims

pub fn sniff_image_and_dims(bytes: &[u8]) -> Option<(&'static str, Option<(u32, u32)>)> {
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some(("image/png", Some((w, h))));
    }
    if bytes.len() >= 10 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        let w = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
        let h = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
        return Some(("image/gif", Some((w, h))));
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(("image/webp", parse_webp_dims(bytes)));
    }
    if bytes.len() >= 3 && bytes[0] == 0xff && bytes[1] == 0xd8 && bytes[2] == 0xff {
        return Some(("image/jpeg", parse_jpeg_dims(bytes)));
    }
    None
}

fn parse_jpeg_dims(b: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2usize;
    while i + 4 <= b.len() {
        while i < b.len() && b[i] != 0xff {
            i += 1;
        }
        while i < b.len() && b[i] == 0xff {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let marker = b[i];
        i += 1;
        if marker == 0xd9 || marker == 0xda {
            break;
        }
        if matches!(marker, 0x01 | 0xd0..=0xd8) {
            continue;
        }
        if i + 2 > b.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([b[i], b[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > b.len() {
            break;
        }
        let is_sof = matches!(
            marker,
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf
        );
        if is_sof && seg_len >= 7 {
            let h = u16::from_be_bytes([b[i + 3], b[i + 4]]) as u32;
            let w = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
            return Some((w, h));
        }
        i += seg_len;
    }
    None
}

fn parse_webp_dims(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 30 {
        return None;
    }
    match &b[12..16] {
        b"VP8X" => {
            let w = 1 + (b[24] as u32 | ((b[25] as u32) << 8) | ((b[26] as u32) << 16));
            let h = 1 + (b[27] as u32 | ((b[28] as u32) << 8) | ((b[29] as u32) << 16));
            Some((w, h))
        }
        b"VP8L" if b.len() >= 25 && b[20] == 0x2f => {
            let bits = u32::from_le_bytes([b[21], b[22], b[23], b[24]]);
            let w = (bits & 0x3fff) + 1;
            let h = ((bits >> 14) & 0x3fff) + 1;
            Some((w, h))
        }
        b"VP8 " if b.len() >= 30 => {
            let w = (u16::from_le_bytes([b[26], b[27]]) & 0x3fff) as u32;
            let h = (u16::from_le_bytes([b[28], b[29]]) & 0x3fff) as u32;
            Some((w, h))
        }
        _ => None,
    }
}

// ------------------------------------------------------------------ Immich helpers

pub fn parse_immich_server(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 2048 {
        return None;
    }
    let u = Url::parse(s).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    if u.host_str().is_none()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
    {
        return None;
    }
    Some(u.as_str().trim_end_matches('/').to_string())
}

fn is_valid_immich_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= 256 && k.chars().all(|c| !c.is_control() && c <= '~')
}

fn is_uuid(s: &str) -> bool {
    if s.len() != 36 {
        return false;
    }
    for (i, b) in s.bytes().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if b != b'-' {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn classify_immich_error(status: u16, body: &[u8]) -> (String, bool) {
    match status {
        401 => ("Immich rejected the API key".to_string(), false),
        403 => {
            let slice = &body[..body.len().min(4096)];
            let txt = String::from_utf8_lossy(slice);
            if let Some(pos) = txt.find("Missing required permission:") {
                let perm: String = txt[pos + "Missing required permission:".len()..]
                    .trim()
                    .split(['"', ',', '}', '\n', '\r'])
                    .next()
                    .unwrap_or("")
                    .trim()
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '_' | '-'))
                    .take(40)
                    .collect();
                if !perm.is_empty() {
                    return (format!("Immich key needs the {perm} permission"), false);
                }
            }
            ("Immich rejected the API key".to_string(), false)
        }
        400 | 404 => ("Immich couldn't read that album".to_string(), false),
        500..=599 => (format!("The Immich server answered {status}"), true),
        _ => (format!("The Immich server answered {status}"), false),
    }
}

fn fetch_immich_albums(server: &str, api_key: &str) -> Result<Vec<ImmichAlbum>, String> {
    let url = format!("{server}/api/albums");
    let hdrs = [("x-api-key", api_key), ("Accept", "application/json")];
    let mut opts = CurlOptions::get(&url);
    opts.headers = &hdrs;
    opts.user_agent = PHONEBOX_UA;
    opts.timeout = IMMICH_TIMEOUT;
    opts.connect_timeout = Duration::from_secs(10);
    opts.max_body_bytes = IMMICH_MAX_JSON;
    opts.allow_redirects = None;

    let resp = curl_fetch(&opts).map_err(|e| match e {
        FetchError::Timeout => "Immich took too long to answer".to_string(),
        _ => "Could not reach the Immich server".to_string(),
    })?;
    if !(200..300).contains(&resp.status) {
        return Err(classify_immich_error(resp.status, &resp.body).0);
    }
    let val: Value = serde_json::from_slice(&resp.body)
        .map_err(|_| "Immich returned an unreadable answer".to_string())?;
    let arr = val
        .as_array()
        .ok_or_else(|| "Immich returned an unreadable answer".to_string())?;
    let mut albums = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(id) = obj.get("id").and_then(Value::as_str).filter(|s| is_uuid(s)) else {
            continue;
        };
        let name = obj
            .get("albumName")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let count = obj.get("assetCount").and_then(Value::as_i64).unwrap_or(0);
        albums.push(ImmichAlbum {
            id: id.to_string(),
            name: if name.is_empty() {
                id.to_string()
            } else {
                name
            },
            count,
        });
        if albums.len() >= 500 {
            break;
        }
    }
    albums.sort_by_key(|a| a.name.to_lowercase());
    Ok(albums)
}

fn fetch_immich_thumbnail(
    raw_url: &str,
    api_key: &str,
    asset_id: &str,
) -> Result<PhotoPayload, String> {
    let server = parse_immich_server(raw_url)
        .ok_or_else(|| "That photo is no longer available".to_string())?;
    if !is_valid_immich_key(api_key) {
        return Err("Immich rejected the API key".to_string());
    }
    let url = format!("{server}/api/assets/{asset_id}/thumbnail?size=preview");
    let hdrs = [("x-api-key", api_key)];
    let mut opts = CurlOptions::get(&url);
    opts.headers = &hdrs;
    opts.user_agent = PHONEBOX_UA;
    opts.timeout = IMMICH_TIMEOUT;
    opts.connect_timeout = Duration::from_secs(10);
    opts.max_body_bytes = IMMICH_MAX_IMAGE;
    opts.allow_redirects = None;
    opts.compressed = false;

    let resp = curl_fetch(&opts).map_err(|_| "That photo is no longer available".to_string())?;
    if !(200..300).contains(&resp.status) {
        return Err(classify_immich_error(resp.status, &resp.body).0);
    }
    let Some((mime, Some((w, h)))) = sniff_image_and_dims(&resp.body) else {
        return Err("That photo can't be shown".to_string());
    };
    if w == 0
        || h == 0
        || w > PHONE_SAFE_MAX_SIDE
        || h > PHONE_SAFE_MAX_SIDE
        || (w as u64) * (h as u64) > PHONE_SAFE_MAX_PIXELS
    {
        return Err("That photo is too large to show".to_string());
    }
    Ok(PhotoPayload {
        bytes: resp.body,
        content_type: mime,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_system_roots_and_sniffs_png_dims() {
        assert!(validate_photo_root("/").is_err());
        assert!(validate_photo_root("/etc").is_err());
        assert!(validate_photo_root("/System").is_err());
        assert!(validate_photo_root("relative/path").is_err());

        let mut png = vec![0u8; 24];
        png[0..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        png[12..16].copy_from_slice(b"IHDR");
        png[16..20].copy_from_slice(&1280u32.to_be_bytes());
        png[20..24].copy_from_slice(&720u32.to_be_bytes());
        assert_eq!(
            sniff_image_and_dims(&png),
            Some(("image/png", Some((1280, 720))))
        );

        assert_eq!(
            parse_immich_server("https://immich.local:2283/"),
            Some("https://immich.local:2283".to_string())
        );
        assert!(parse_immich_server("https://immich.local/?x=1").is_none());
        assert!(is_uuid("550e8400-e29b-41d4-a716-446655440000"));
        assert!(!is_uuid("not-a-uuid"));
    }
}
