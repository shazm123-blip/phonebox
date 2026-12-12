//! macOS Now Playing media monitor via Foundation-only `libPhoneBoxMedia.dylib` hosted in `/usr/bin/perl -MDynaLoader`.
//!
//! Direct port of `agent/PhoneBox.Agent/Unix/MacMediaStream.cs`, `Unix/MediaMonitor.cs` (macOS path),
//! and `Models.cs` (`MediaSnapshot`, `MediaTimeline`, `AlbumArt`).
//!
//! Zero background processes on cold boot: the persistent `perl` host is spawned lazily on the first
//! `snapshot_async()` or `control_async()` call and sits blocked in `dispatch_main()` (0% idle CPU).

use std::collections::HashMap;
use std::ffi::{c_char, c_void};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::ptr;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{Mutex as AsyncMutex, oneshot};

use crate::util::{monotonic_ms, now_epoch_ms};

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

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
    fn CFRelease(cf: *const c_void);
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithData(data: *const c_void, options: *const c_void) -> *const c_void;
    fn CGImageSourceCreateImageAtIndex(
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
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGImageRelease(image: *const c_void);
}

const MEDIA_DYLIB_BYTES: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/libPhoneBoxMedia.dylib"));

const MAX_ART_BYTES: usize = 5 * 1024 * 1024;
const MAX_ART_B64_CHARS: usize = 8_000_000;
const ART_MISSING_GRACE_MS: i64 = 3_000;
const STREAM_CACHE_MAX_AGE_MS: i64 = 10_000;
const STREAM_RESTART_BACKOFF_MS: i64 = 2_000;
const HELPER_IDLE_REAP_MS: i64 = 120_000;
const REQUEST_TIMEOUT: Duration = Duration::from_millis(2_500);

const PERL_BOOTSTRAP: &str = r#"
use strict;
use warnings;
use DynaLoader;
my $path = shift @ARGV;
my $lib = DynaLoader::dl_load_file($path, 0) or die "dl_load_file: " . DynaLoader::dl_error();
my $sym = DynaLoader::dl_find_symbol($lib, "phonebox_media_run") or die "dl_find_symbol: " . DynaLoader::dl_error();
my $fn = DynaLoader::dl_install_xsub("main::phonebox_media_run", $sym, $path);
$fn->();
"#;

#[derive(Debug, Clone)]
pub struct AlbumArt {
    pub bytes: Arc<[u8]>,
    pub mime: &'static str,
}

#[derive(Debug, Clone)]
pub struct MediaSnapshot {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub pos_ms: i64,
    pub dur_ms: i64,
    pub art_id: i32,
    pub can_seek: bool,
    pub playback_rate: f64,
    pub players: i32,
    pub player_index: i32,
    pub sampled_at: Option<Instant>,
}

impl MediaSnapshot {
    pub fn age_ms(&self) -> i64 {
        self.sampled_at
            .map(|t| t.elapsed().as_millis() as i64)
            .unwrap_or(0)
            .max(0)
    }
}

struct DotnetF64(f64);

impl Serialize for DotnetF64 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let v = self.0;
        if v.is_finite() && v.fract() == 0.0 && v >= (i64::MIN as f64) && v <= (i64::MAX as f64) {
            serializer.serialize_i64(v as i64)
        } else {
            serializer.serialize_f64(v)
        }
    }
}

impl Serialize for MediaSnapshot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut st = serializer.serialize_struct("MediaSnapshot", 13)?;
        st.serialize_field("app", &self.app)?;
        st.serialize_field("title", &self.title)?;
        st.serialize_field("artist", &self.artist)?;
        st.serialize_field("album", &self.album)?;
        st.serialize_field("playing", &self.playing)?;
        st.serialize_field("posMs", &self.pos_ms)?;
        st.serialize_field("durMs", &self.dur_ms)?;
        st.serialize_field("artId", &self.art_id)?;
        st.serialize_field("canSeek", &self.can_seek)?;
        st.serialize_field("playbackRate", &DotnetF64(self.playback_rate))?;
        st.serialize_field("players", &self.players)?;
        st.serialize_field("playerIndex", &self.player_index)?;
        st.serialize_field("ageMs", &self.age_ms())?;
        st.end()
    }
}

/// Exact port of `MediaTimeline.NormalizePlaybackRate`.
pub fn normalize_playback_rate(rate: Option<f64>) -> f64 {
    match rate {
        Some(r) if r.is_finite() && r > 0.0 => r,
        _ => 1.0,
    }
}

/// Exact port of `MediaTimeline.AdvancePositionMs`.
pub fn advance_position_ms(
    position_ms: i64,
    elapsed_ms: f64,
    playing: bool,
    playback_rate: Option<f64>,
    duration_ms: i64,
) -> i64 {
    let mut pos = position_ms as f64;
    if playing && elapsed_ms.is_finite() && elapsed_ms > 0.0 {
        pos += elapsed_ms * normalize_playback_rate(playback_rate);
    }
    if pos.is_nan() || pos <= 0.0 {
        return 0;
    }
    if duration_ms > 0 && pos >= duration_ms as f64 {
        return duration_ms;
    }
    if pos >= i64::MAX as f64 {
        i64::MAX
    } else {
        pos.round() as i64
    }
}

/// Maps macOS bundle identifiers to display app names (`MediaMonitor.cs:489-502`).
pub fn app_name_for_bundle(bundle: &str) -> String {
    match bundle {
        "com.apple.WebKit.GPU" | "com.apple.Safari" => "Safari".to_string(),
        "com.google.Chrome" => "Chrome".to_string(),
        "org.mozilla.firefox" => "Firefox".to_string(),
        "com.apple.Music" => "Music".to_string(),
        "com.spotify.client" => "Spotify".to_string(),
        "com.github.th-ch.youtube-music"
        | "com.google.Chrome.app.cinhimbnkkaeohfgghhklpknlkffjgod" => "YouTube Music".to_string(),
        b if b.starts_with("com.google.Chrome.app.") => "Chrome".to_string(),
        "" => "Mac".to_string(),
        b => b.rsplit('.').next().unwrap_or("Mac").to_string(),
    }
}

/// Extracts the embedded signed `libPhoneBoxMedia.dylib` to a private `0700` per-user directory once.
pub fn ensure_media_dylib_path() -> Result<PathBuf, String> {
    static PATH: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    PATH.get_or_init(|| {
        let mut hasher = Sha256::new();
        hasher.update(MEDIA_DYLIB_BYTES);
        let digest = hasher.finalize();
        let tag = format!(
            "{:02x}{:02x}{:02x}{:02x}",
            digest[0], digest[1], digest[2], digest[3]
        );
        // SAFETY: `geteuid` is always safe.
        let uid = unsafe { libc::geteuid() };
        let dir = std::env::temp_dir().join(format!("phonebox-media-{uid}"));
        fs::create_dir_all(&dir).map_err(|e| format!("mkdir media dir: {e}"))?;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        let path = dir.join(format!("libPhoneBoxMedia-{tag}.dylib"));
        let needs_write = match fs::metadata(&path) {
            Ok(m) => m.len() as usize != MEDIA_DYLIB_BYTES.len(),
            Err(_) => true,
        };
        if needs_write {
            let tmp = dir.join(format!(
                ".libPhoneBoxMedia-{tag}.{}.tmp",
                std::process::id()
            ));
            let mut f = fs::File::create(&tmp).map_err(|e| format!("create dylib tmp: {e}"))?;
            f.write_all(MEDIA_DYLIB_BYTES)
                .map_err(|e| format!("write dylib: {e}"))?;
            drop(f);
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755));
            fs::rename(&tmp, &path).map_err(|e| format!("rename dylib: {e}"))?;
        }
        Ok(path)
    })
    .clone()
}

#[derive(Debug, Clone)]
pub struct StreamRead {
    pub available: bool,
    pub json: Option<Value>,
}

#[derive(Debug, Clone)]
pub struct StreamControl {
    pub available: bool,
    pub ok: bool,
    pub dispatched: bool,
    pub json: Option<Value>,
}

struct PendingReply {
    available: bool,
    ok: bool,
    media: Option<Value>,
}

struct StreamShared {
    alive: bool,
    available: bool,
    reaped: bool,
    generation: u64,
    last_media: Option<Value>,
    last_updated_ms: i64,
    last_start_fail_ms: i64,
    pending: HashMap<i64, oneshot::Sender<PendingReply>>,
}

struct HelperProc {
    _child: Child,
    stdin: ChildStdin,
}

type UpdateCallback = Arc<dyn Fn(Option<Value>) + Send + Sync>;
type ChangeCallback = Arc<dyn Fn() + Send + Sync>;

/// Persistent `/usr/bin/perl -MDynaLoader` host for `libPhoneBoxMedia.dylib` (`MacMediaStream.cs`).
///
/// Lazily started on first media read/control and automatically reaped after 120s of zero panel/rule
/// activity (freeing 12–25 MiB helper RSS while idle).
pub struct MacMediaStream {
    shared: Arc<Mutex<StreamShared>>,
    proc: Arc<AsyncMutex<Option<HelperProc>>>,
    seq: AtomicI64,
    last_activity_ms: Arc<AtomicI64>,
    on_update: Arc<Mutex<Option<UpdateCallback>>>,
}

impl MacMediaStream {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            shared: Arc::new(Mutex::new(StreamShared {
                alive: false,
                available: false,
                reaped: false,
                generation: 0,
                last_media: None,
                last_updated_ms: 0,
                last_start_fail_ms: 0,
                pending: HashMap::new(),
            })),
            proc: Arc::new(AsyncMutex::new(None)),
            seq: AtomicI64::new(1),
            last_activity_ms: Arc::new(AtomicI64::new(monotonic_ms())),
            on_update: Arc::new(Mutex::new(None)),
        })
    }

    pub fn touch_activity(&self) {
        self.last_activity_ms
            .store(monotonic_ms(), Ordering::Relaxed);
    }

    pub fn set_on_update(&self, cb: Arc<dyn Fn(Option<Value>) + Send + Sync>) {
        if let Ok(mut slot) = self.on_update.lock() {
            *slot = Some(cb);
        }
    }

    async fn ensure_started(&self) -> bool {
        self.touch_activity();
        let mut guard = self.proc.lock().await;
        {
            let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if st.alive && guard.is_some() {
                return true;
            }
            if st.last_start_fail_ms != 0
                && monotonic_ms() - st.last_start_fail_ms < STREAM_RESTART_BACKOFF_MS
            {
                return false;
            }
        }
        *guard = None;

        let Ok(dylib_path) = ensure_media_dylib_path() else {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.last_start_fail_ms = monotonic_ms();
            return false;
        };
        if !std::path::Path::new("/usr/bin/perl").is_file() {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.last_start_fail_ms = monotonic_ms();
            return false;
        }

        let mut cmd = Command::new("/usr/bin/perl");
        cmd.arg("-e")
            .arg(PERL_BOOTSTRAP)
            .arg(&dylib_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);

        let Ok(mut child) = cmd.spawn() else {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.last_start_fail_ms = monotonic_ms();
            return false;
        };
        let Some(stdin) = child.stdin.take() else {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.last_start_fail_ms = monotonic_ms();
            return false;
        };
        let Some(stdout) = child.stdout.take() else {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.last_start_fail_ms = monotonic_ms();
            return false;
        };

        let generation = {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.generation = st.generation.wrapping_add(1);
            st.alive = true;
            st.available = true;
            st.reaped = false;
            st.last_updated_ms = 0;
            st.generation
        };

        let shared = Arc::clone(&self.shared);
        let on_update = Arc::clone(&self.on_update);
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if line.is_empty() {
                    continue;
                }
                let Ok(val) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                let seq = val.get("sequence").and_then(Value::as_i64).unwrap_or(0);
                let available = val
                    .get("available")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
                let media = val.get("media").cloned().filter(|v| !v.is_null());

                let waiter = {
                    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                    if st.generation != generation {
                        return;
                    }
                    st.available = available;
                    if available {
                        st.last_media = media.clone();
                        st.last_updated_ms = monotonic_ms();
                    }
                    if seq > 0 {
                        st.pending.remove(&seq)
                    } else {
                        None
                    }
                };
                if let Some(tx) = waiter {
                    let _ = tx.send(PendingReply {
                        available,
                        ok,
                        media: media.clone(),
                    });
                } else if seq == 0
                    && available
                    && let Ok(cb_slot) = on_update.lock()
                    && let Some(cb) = cb_slot.as_ref()
                {
                    cb(media);
                }
            }
            // Helper exited: wake all pending requests cleanly
            let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
            if st.generation != generation {
                return;
            }
            st.alive = false;
            st.available = false;
            if !st.reaped {
                st.last_start_fail_ms = monotonic_ms();
            }
            st.reaped = false;
            for (_, tx) in st.pending.drain() {
                let _ = tx.send(PendingReply {
                    available: false,
                    ok: false,
                    media: None,
                });
            }
        });

        // Reap idle `/usr/bin/perl` helper after 120s of zero observer activity (zero periodic ticks).
        let shared_reap = Arc::clone(&self.shared);
        let proc_reap = Arc::clone(&self.proc);
        let activity_reap = Arc::clone(&self.last_activity_ms);
        tokio::spawn(async move {
            loop {
                let last = activity_reap.load(Ordering::Relaxed);
                let idle_ms = monotonic_ms().saturating_sub(last);
                let rem_ms = HELPER_IDLE_REAP_MS.saturating_sub(idle_ms);
                if rem_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(rem_ms as u64)).await;
                }
                {
                    let st = shared_reap.lock().unwrap_or_else(|e| e.into_inner());
                    if !st.alive || st.generation != generation {
                        return;
                    }
                }
                let idle_now = monotonic_ms().saturating_sub(activity_reap.load(Ordering::Relaxed));
                if idle_now < HELPER_IDLE_REAP_MS {
                    continue;
                }
                let mut pg = proc_reap.lock().await;
                let should_drop = {
                    let mut st = shared_reap.lock().unwrap_or_else(|e| e.into_inner());
                    if st.alive
                        && st.generation == generation
                        && st.pending.is_empty()
                        && monotonic_ms().saturating_sub(activity_reap.load(Ordering::Relaxed))
                            >= HELPER_IDLE_REAP_MS
                    {
                        st.reaped = true;
                        st.alive = false;
                        st.available = false;
                        true
                    } else {
                        false
                    }
                };
                if should_drop {
                    *pg = None;
                    return;
                }
            }
        });

        *guard = Some(HelperProc {
            _child: child,
            stdin,
        });
        true
    }

    async fn request(&self, command: &str, value: Option<i64>) -> (bool, Option<PendingReply>) {
        if !self.ensure_started().await {
            return (false, None);
        }
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.pending.insert(seq, tx);
        }

        let payload = match value {
            Some(v) => json!({ "sequence": seq, "command": command, "value": v }),
            None => json!({ "sequence": seq, "command": command }),
        };
        let mut line = payload.to_string();
        line.push('\n');

        let write_ok = {
            let mut guard = self.proc.lock().await;
            if let Some(ref mut hp) = *guard {
                let ok = hp.stdin.write_all(line.as_bytes()).await.is_ok()
                    && hp.stdin.flush().await.is_ok();
                if !ok {
                    *guard = None;
                }
                ok
            } else {
                false
            }
        };

        if !write_ok {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.pending.remove(&seq);
            st.alive = false;
            return (false, None);
        }

        match tokio::time::timeout(REQUEST_TIMEOUT, rx).await {
            Ok(Ok(reply)) => (true, Some(reply)),
            _ => {
                let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                st.pending.remove(&seq);
                (true, None)
            }
        }
    }

    pub async fn read_async(&self) -> StreamRead {
        self.touch_activity();
        let now = monotonic_ms();
        {
            let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if st.alive
                && st.available
                && st.last_updated_ms != 0
                && now - st.last_updated_ms < STREAM_CACHE_MAX_AGE_MS
            {
                return StreamRead {
                    available: true,
                    json: st.last_media.clone(),
                };
            }
        }
        let (_, reply) = self.request("get", None).await;
        match reply {
            Some(r) => StreamRead {
                available: r.available,
                json: r.media,
            },
            None => StreamRead {
                available: false,
                json: None,
            },
        }
    }

    pub async fn control_async(&self, action: &str, ms: Option<i64>) -> StreamControl {
        self.touch_activity();
        let (dispatched, reply) = self.request(action, ms).await;
        match reply {
            Some(r) => StreamControl {
                available: r.available,
                ok: r.ok,
                dispatched,
                json: r.media,
            },
            None => StreamControl {
                available: false,
                ok: false,
                dispatched,
                json: None,
            },
        }
    }
}

/// Sniffs JPEG / PNG / WebP / GIF image MIME from raw header bytes (`MediaMonitor.SniffImageMime`).
pub fn sniff_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 3 && bytes[0] == 0xff && bytes[1] == 0xd8 && bytes[2] == 0xff {
        return Some("image/jpeg");
    }
    if bytes.len() >= 4 && bytes[..4] == [0x89, 0x50, 0x4e, 0x47] {
        return Some("image/png");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return Some("image/gif");
    }
    None
}

/// Converts any macOS ImageIO-supported format (e.g., Safari TIFF artwork) to PNG in-process.
fn convert_to_png_native(input_bytes: &[u8]) -> Option<Vec<u8>> {
    if input_bytes.is_empty() {
        return None;
    }
    // SAFETY: Every created CoreFoundation / ImageIO / CoreGraphics object is released before return.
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
        let cg_img = CGImageSourceCreateImageAtIndex(src, 0, ptr::null());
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

/// Decodes base64 artwork from MediaRemote, handling JPEG/PNG/WebP/GIF directly and converting
/// TIFF/HEIC to PNG in-process via macOS `ImageIO` (0 subprocesses, 0 temp files).
pub fn decode_mac_art(encoded: &str) -> Option<AlbumArt> {
    if encoded.is_empty() || encoded.len() > MAX_ART_B64_CHARS {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded.as_bytes())
        .ok()?;
    if bytes.is_empty() || bytes.len() > MAX_ART_BYTES {
        return None;
    }
    if let Some(mime) = sniff_image_mime(&bytes) {
        return Some(AlbumArt {
            bytes: Arc::from(bytes),
            mime,
        });
    }
    let png = convert_to_png_native(&bytes)?;
    if png.is_empty() || png.len() > MAX_ART_BYTES {
        return None;
    }
    Some(AlbumArt {
        bytes: Arc::from(png),
        mime: "image/png",
    })
}

fn json_str<'a>(data: &'a Value, legacy: &str, adapter: &str) -> &'a str {
    let prefix = "kMRMediaRemoteNowPlayingInfo";
    if !legacy.is_empty() {
        let key = format!("{prefix}{legacy}");
        if let Some(s) = data.get(&key).and_then(Value::as_str) {
            return s;
        }
    }
    if !adapter.is_empty()
        && let Some(s) = data.get(adapter).and_then(Value::as_str)
    {
        return s;
    }
    ""
}

fn json_f64(data: &Value, legacy: &str, adapter: &str) -> f64 {
    let prefix = "kMRMediaRemoteNowPlayingInfo";
    if !legacy.is_empty() {
        let key = format!("{prefix}{legacy}");
        if let Some(n) = data.get(&key).and_then(Value::as_f64)
            && n.is_finite()
        {
            return n;
        }
    }
    if !adapter.is_empty()
        && let Some(n) = data.get(adapter).and_then(Value::as_f64)
        && n.is_finite()
    {
        return n;
    }
    0.0
}

fn json_id(data: &Value, keys: &[&str]) -> String {
    for &k in keys {
        if let Some(v) = data.get(k) {
            if let Some(s) = v.as_str()
                && !s.trim().is_empty()
            {
                return s.to_string();
            }
            if let Some(n) = v.as_f64()
                && n.is_finite()
            {
                return if n.fract() == 0.0 {
                    format!("{}", n as i64)
                } else {
                    format!("{n}")
                };
            }
        }
    }
    String::new()
}

/// Parses `timestamp` (Unix seconds as float) within `[-5s, +12h]` of `now_ms`.
fn mac_published_at_ms(data: &Value, key: &str, now_ms: i64) -> Option<i64> {
    let v = data.get(key)?;
    let secs = v.as_f64()?;
    if !secs.is_finite() || !(1e9..1e11).contains(&secs) {
        return None;
    }
    let at_ms = (secs * 1000.0) as i64;
    let age_ms = now_ms - at_ms;
    if !(-5_000..=12 * 3600 * 1000).contains(&age_ms) {
        return None;
    }
    Some(at_ms)
}

struct MediaState {
    shown: Option<MediaSnapshot>,
    art: Option<Arc<AlbumArt>>,
    art_id: i32,
    art_key: String,
    art_hash: Option<[u8; 32]>,
    art_missing_since_ms: Option<i64>,
    pos_key: String,
    pos_ms: i64,
    last_raw_pos_ms: i64,
    pos_at_ms: i64,
    last_published_at_ms: Option<i64>,
    held_published_at_ms: Option<i64>,
    last_playing: bool,
    last_rate: f64,
}

impl Default for MediaState {
    fn default() -> Self {
        Self {
            shown: None,
            art: None,
            art_id: 0,
            art_key: String::new(),
            art_hash: None,
            art_missing_since_ms: None,
            pos_key: String::new(),
            pos_ms: 0,
            last_raw_pos_ms: 0,
            pos_at_ms: 0,
            last_published_at_ms: None,
            held_published_at_ms: None,
            last_playing: false,
            last_rate: 1.0,
        }
    }
}

/// Native macOS Now Playing monitor (`Unix/MediaMonitor.cs` macOS path).
pub struct MediaMonitor {
    stream: Arc<MacMediaStream>,
    state: Arc<Mutex<MediaState>>,
    on_change: Arc<Mutex<Option<ChangeCallback>>>,
}

impl MediaMonitor {
    pub fn new() -> Arc<Self> {
        let stream = MacMediaStream::new();
        let state = Arc::new(Mutex::new(MediaState::default()));
        let on_change: Arc<Mutex<Option<ChangeCallback>>> = Arc::new(Mutex::new(None));

        let st_cb = Arc::clone(&state);
        let ch_cb = Arc::clone(&on_change);
        stream.set_on_update(Arc::new(move |media_json| {
            let changed = apply_mac_media(&st_cb, media_json.as_ref());
            if changed
                && let Ok(slot) = ch_cb.lock()
                && let Some(cb) = slot.as_ref()
            {
                cb();
            }
        }));

        Arc::new(Self {
            stream,
            state,
            on_change,
        })
    }

    pub fn set_on_change(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut slot) = self.on_change.lock() {
            *slot = Some(cb);
        }
    }

    fn fire_change(&self) {
        if let Ok(slot) = self.on_change.lock()
            && let Some(cb) = slot.as_ref()
        {
            cb();
        }
    }

    /// Returns the last reading without starting or poking the helper (`/api/state` path).
    pub fn peek(&self) -> Option<MediaSnapshot> {
        self.stream.touch_activity();
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .shown
            .clone()
    }

    /// Returns cached album art bytes & MIME (`GET /api/art`, zero-copy `Arc`).
    pub fn art(&self) -> Option<Arc<AlbumArt>> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .art
            .clone()
    }

    /// Returns cached album art alongside its monotonic `art_id` for `ETag` / `304` revalidation.
    pub fn art_with_id(&self) -> Option<(i32, Arc<AlbumArt>)> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.art.as_ref().map(|a| (st.art_id, Arc::clone(a)))
    }

    /// Reads current macOS Now Playing state via `MacMediaStream` (`GET /api/media`).
    pub async fn snapshot_async(&self) -> Option<MediaSnapshot> {
        let res = self.stream.read_async().await;
        if res.available {
            let changed = apply_mac_media(&self.state, res.json.as_ref());
            if changed {
                self.fire_change();
            }
        }
        self.peek()
    }

    /// Sends a media transport control (`playpause`, `pause`, `next`, `prev`, `seek`).
    pub async fn control_async(
        &self,
        action: &str,
        ms: Option<i64>,
    ) -> (bool, Option<MediaSnapshot>) {
        if !matches!(action, "playpause" | "pause" | "next" | "prev" | "seek") {
            return (false, self.peek());
        }
        if action == "seek" && ms.is_none() {
            return (false, self.peek());
        }
        let res = self.stream.control_async(action, ms).await;
        if res.available {
            let _ = apply_mac_media(&self.state, res.json.as_ref());
        }
        self.fire_change();
        (res.ok, self.peek())
    }
}

fn sha256_str(s: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    h.finalize().into()
}

/// Applies raw MediaRemote JSON payload onto `MediaState` and returns whether visible playback state changed.
/// Decodes album artwork lock-free outside `MediaState` so `/api/state` & `/api/art` are never stalled.
fn apply_mac_media(state_mtx: &Mutex<MediaState>, data: Option<&Value>) -> bool {
    let Some(data) = data.filter(|v| v.is_object()) else {
        let mut st = state_mtx.lock().unwrap_or_else(|e| e.into_inner());
        let had = st.shown.is_some();
        st.shown = None;
        st.art = None;
        st.art_key.clear();
        st.art_hash = None;
        st.pos_key.clear();
        return had;
    };

    let title = json_str(data, "Title", "title");
    if title.trim().is_empty() {
        let mut st = state_mtx.lock().unwrap_or_else(|e| e.into_inner());
        let had = st.shown.is_some();
        st.shown = None;
        st.art = None;
        st.art_key.clear();
        st.art_hash = None;
        st.pos_key.clear();
        return had;
    }

    let mut bundle = json_str(data, "ClientBundleIdentifier", "bundleIdentifier");
    if bundle.is_empty() {
        bundle = json_str(data, "", "parentApplicationBundleIdentifier");
    }
    let app = app_name_for_bundle(bundle);
    let artist = json_str(data, "Artist", "artist").to_string();
    let album = json_str(data, "Album", "album").to_string();

    let duration_s = json_f64(data, "Duration", "duration").max(0.0);
    let dur_ms = (duration_s * 1000.0) as i64;
    let raw_rate = json_f64(data, "PlaybackRate", "playbackRate");
    let explicit_playing = data.get("playing").and_then(Value::as_bool);
    let playing = explicit_playing.unwrap_or(raw_rate > 0.0);
    let playback_rate = normalize_playback_rate(if playing { Some(raw_rate) } else { Some(0.0) });
    let raw_pos_ms = (json_f64(data, "ElapsedTime", "elapsedTime").max(0.0) * 1000.0) as i64;

    let unique_id = json_id(
        data,
        &[
            "kMRMediaRemoteNowPlayingInfoUniqueIdentifier",
            "uniqueIdentifier",
        ],
    );
    let content_id = json_id(
        data,
        &[
            "kMRMediaRemoteNowPlayingInfoContentItemIdentifier",
            "contentItemIdentifier",
        ],
    );
    let mut item_id = match (unique_id.as_str(), content_id.as_str()) {
        ("", "") => "0".to_string(),
        ("", c) => c.to_string(),
        (u, "") => u.to_string(),
        (u, c) => format!("{u}\n{c}"),
    };
    if bundle == "com.spotify.client" && unique_id.is_empty() {
        item_id = format!("{artist}\n{album}");
    }

    let source_key = format!("{bundle}\n{title}");
    let pos_key = format!("{source_key}\n{item_id}");
    let art_key = if item_id == "0" {
        format!("{pos_key}\n{artist}\n{album}")
    } else {
        pos_key.clone()
    };

    // Decode base64 + optional ImageIO PNG conversion OUTSIDE `MediaState` mutex lock.
    let encoded = json_str(data, "ArtworkData", "artworkData");
    let enc_hash = (!encoded.is_empty()).then(|| sha256_str(encoded));
    let decoded_art: Option<Option<AlbumArt>> = if let Some(hash) = enc_hash {
        let already_have = {
            let st = state_mtx.lock().unwrap_or_else(|e| e.into_inner());
            st.art_key == art_key && st.art_hash == Some(hash)
        };
        if already_have {
            None
        } else {
            Some(decode_mac_art(encoded))
        }
    } else {
        None
    };

    let mut st = state_mtx.lock().unwrap_or_else(|e| e.into_inner());
    let prev_summary = st.shown.as_ref().map(|s| {
        (
            s.app.clone(),
            s.title.clone(),
            s.artist.clone(),
            s.playing,
            s.art_id,
        )
    });

    let now_ms = now_epoch_ms();
    let sampled_at = Instant::now();
    let same_item = pos_key == st.pos_key && st.pos_at_ms != 0;
    let prev_raw_pos = st.last_raw_pos_ms;

    if pos_key != st.pos_key {
        st.pos_key = pos_key;
        st.pos_ms = raw_pos_ms;
        st.last_raw_pos_ms = raw_pos_ms;
    } else {
        let predicted = advance_position_ms(
            st.pos_ms,
            (now_ms - st.pos_at_ms) as f64,
            playing,
            Some(playback_rate),
            dur_ms,
        );
        st.pos_ms = if raw_pos_ms != st.last_raw_pos_ms {
            raw_pos_ms
        } else {
            predicted
        };
        st.last_raw_pos_ms = raw_pos_ms;
    }

    let published_at = mac_published_at_ms(data, "kMRMediaRemoteNowPlayingInfoTimestamp", now_ms)
        .or_else(|| mac_published_at_ms(data, "timestamp", now_ms));
    let held = published_at.is_some_and(|stale| {
        !playing
            && same_item
            && (Some(stale) == st.held_published_at_ms
                || (st.last_playing && Some(stale) == st.last_published_at_ms))
    });
    if held {
        if published_at != st.held_published_at_ms && raw_pos_ms == prev_raw_pos {
            st.pos_ms = advance_position_ms(
                st.pos_ms,
                (now_ms - st.pos_at_ms) as f64,
                true,
                Some(st.last_rate),
                dur_ms,
            );
        }
        st.last_raw_pos_ms = raw_pos_ms;
    } else if let Some(at2) = published_at {
        st.pos_ms = advance_position_ms(
            raw_pos_ms,
            (now_ms - at2) as f64,
            playing,
            Some(playback_rate),
            dur_ms,
        );
        st.last_raw_pos_ms = raw_pos_ms;
    }

    st.pos_at_ms = now_ms;
    st.last_published_at_ms = published_at;
    st.held_published_at_ms = if held { published_at } else { None };
    st.last_playing = playing;
    st.last_rate = playback_rate;
    if dur_ms > 0 && st.pos_ms > dur_ms {
        st.pos_ms = dur_ms;
    }

    if art_key != st.art_key {
        st.art_key = art_key;
        st.art_hash = None;
        st.art = None;
        st.art_missing_since_ms = None;
    }
    if enc_hash.is_some() {
        st.art_missing_since_ms = None;
    }
    if enc_hash.is_none() {
        let since = *st.art_missing_since_ms.get_or_insert(now_ms);
        if st.art.is_none() || now_ms - since >= ART_MISSING_GRACE_MS {
            st.art_hash = None;
            st.art = None;
        }
    } else if let Some(decoded) = decoded_art {
        match decoded {
            None => {
                st.art_hash = None;
                st.art = None;
            }
            Some(next_art) => {
                st.art_hash = enc_hash;
                let changed_bytes = match &st.art {
                    None => true,
                    Some(cur) => cur.mime != next_art.mime || cur.bytes != next_art.bytes,
                };
                if changed_bytes {
                    st.art = Some(Arc::new(next_art));
                    st.art_id += 1;
                }
            }
        }
    }

    let art_id = if st.art.is_some() { st.art_id } else { 0 };
    let snap = MediaSnapshot {
        app,
        title: title.to_string(),
        artist,
        album,
        playing,
        pos_ms: st.pos_ms,
        dur_ms,
        art_id,
        can_seek: duration_s > 0.0,
        playback_rate,
        players: 0,
        player_index: 0,
        sampled_at: Some(sampled_at),
    };
    let next_summary = Some((
        snap.app.clone(),
        snap.title.clone(),
        snap.artist.clone(),
        snap.playing,
        snap.art_id,
    ));
    st.shown = Some(snap);
    prev_summary != next_summary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_timeline_advances_and_clamps() {
        assert_eq!(normalize_playback_rate(None), 1.0);
        assert_eq!(normalize_playback_rate(Some(0.0)), 1.0);
        assert_eq!(normalize_playback_rate(Some(1.5)), 1.5);
        assert_eq!(
            advance_position_ms(10_000, 2_000.0, true, Some(1.5), 60_000),
            13_000
        );
        assert_eq!(
            advance_position_ms(10_000, 2_000.0, false, Some(1.5), 60_000),
            10_000
        );
        assert_eq!(
            advance_position_ms(59_000, 5_000.0, true, Some(1.0), 60_000),
            60_000
        );
    }

    #[test]
    fn bundle_name_and_snapshot_json_match_csharp() {
        assert_eq!(app_name_for_bundle("com.google.Chrome"), "Chrome");
        assert_eq!(
            app_name_for_bundle("com.google.Chrome.app.cinhimbnkkaeohfgghhklpknlkffjgod"),
            "YouTube Music"
        );
        assert_eq!(app_name_for_bundle("com.apple.WebKit.GPU"), "Safari");

        let state = Mutex::new(MediaState::default());
        let payload = json!({
            "title": "Test Track",
            "artist": "Artist A",
            "album": "Album B",
            "bundleIdentifier": "com.spotify.client",
            "duration": 200.0,
            "elapsedTime": 12.5,
            "playbackRate": 1.0,
            "playing": true,
        });
        assert!(apply_mac_media(&state, Some(&payload)));
        let snap = state.lock().unwrap().shown.clone().unwrap();
        let serialized = serde_json::to_string(&snap).unwrap();
        assert!(serialized.contains(r#""app":"Spotify""#));
        assert!(serialized.contains(r#""title":"Test Track""#));
        assert!(serialized.contains(r#""durMs":200000"#));
        assert!(serialized.contains(r#""playbackRate":1,"#));
        assert!(serialized.contains(r#""canSeek":true"#));
    }

    #[test]
    fn sniff_image_mime_detects_formats() {
        assert_eq!(
            sniff_image_mime(&[0xff, 0xd8, 0xff, 0xe0]),
            Some("image/jpeg")
        );
        assert_eq!(
            sniff_image_mime(&[0x89, 0x50, 0x4e, 0x47, 0x0d]),
            Some("image/png")
        );
        assert_eq!(sniff_image_mime(b"RIFF1234WEBP"), Some("image/webp"));
        assert_eq!(sniff_image_mime(b"GIF89a"), Some("image/gif"));
        assert_eq!(sniff_image_mime(b"II*\0"), None);
    }

    #[tokio::test]
    async fn live_perl_mediaremote_helper_starts_and_replies() {
        let path = ensure_media_dylib_path().expect("extract signed dylib");
        assert!(path.is_file());
        let mon = MediaMonitor::new();
        // Cold peek must be None before any snapshot_async
        assert!(mon.peek().is_none());
        // Live round-trip through /usr/bin/perl + libPhoneBoxMedia.dylib
        let _snap = mon.snapshot_async().await;
    }

    #[test]
    fn decode_mac_art_converts_tiff_via_native_imageio_and_dedups_by_hash() {
        // Minimal valid 1x1 uncompressed baseline RGB little-endian TIFF (143 bytes)
        let mut tiff = Vec::with_capacity(143);
        tiff.extend_from_slice(&[b'I', b'I', 42, 0, 8, 0, 0, 0]);
        tiff.extend_from_slice(&10u16.to_le_bytes()); // 10 IFD entries
        let mut entry = |tag: u16, ty: u16, count: u32, val: u32| {
            tiff.extend_from_slice(&tag.to_le_bytes());
            tiff.extend_from_slice(&ty.to_le_bytes());
            tiff.extend_from_slice(&count.to_le_bytes());
            tiff.extend_from_slice(&val.to_le_bytes());
        };
        entry(256, 3, 1, 1); // ImageWidth = 1
        entry(257, 3, 1, 1); // ImageLength = 1
        entry(258, 3, 3, 134); // BitsPerSample offset = 134
        entry(259, 3, 1, 1); // Compression = None
        entry(262, 3, 1, 2); // PhotometricInterpretation = RGB
        entry(273, 4, 1, 140); // StripOffsets = 140
        entry(277, 3, 1, 3); // SamplesPerPixel = 3
        entry(278, 3, 1, 1); // RowsPerStrip = 1
        entry(279, 4, 1, 3); // StripByteCounts = 3
        entry(284, 3, 1, 1); // PlanarConfiguration = Chunky
        tiff.extend_from_slice(&0u32.to_le_bytes()); // next IFD = 0
        assert_eq!(tiff.len(), 134);
        tiff.extend_from_slice(&[8, 0, 8, 0, 8, 0]); // BitsPerSample = [8, 8, 8]
        tiff.extend_from_slice(&[255, 128, 64]); // 1x1 RGB pixel

        let b64 = base64::engine::general_purpose::STANDARD.encode(&tiff);
        let art = decode_mac_art(&b64).expect("native ImageIO TIFF->PNG decode");
        assert_eq!(art.mime, "image/png");
        assert!(art.bytes.len() > 8);
        assert_eq!(&art.bytes[..4], &[0x89, 0x50, 0x4e, 0x47]);

        // Verify apply_mac_media deduplicates identical artwork via SHA-256 art_hash
        let state = Mutex::new(MediaState::default());
        let p1 = json!({
            "title": "Track 1",
            "artist": "Artist",
            "album": "Album",
            "bundleIdentifier": "com.apple.Safari",
            "playing": true,
            "artworkData": b64,
        });
        assert!(apply_mac_media(&state, Some(&p1)));
        let id1 = state.lock().unwrap().art_id;
        assert_eq!(id1, 1);
        assert!(!apply_mac_media(&state, Some(&p1)));
        assert_eq!(state.lock().unwrap().art_id, id1);
    }
}
