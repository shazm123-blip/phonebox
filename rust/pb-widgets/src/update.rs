//! GitHub Releases update checker, changelog reader, SHA256SUMS-verified downloader,
//! Wi-Fi Android APK prefetcher (`/api/app/apk`), ADB phone app updater/installer,
//! and atomic macOS `.app` bundle self-updater (`UpdateService.cs`).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use pb_bridge::adb::AdbTracker;
use pb_config::ConfigStore;
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{Mutex as AsyncMutex, watch};

use crate::klipper::{field_ci, now_epoch_ms};
use crate::net::{CurlOptions, PHONEBOX_UA, curl_fetch};

use pb_config::paths::UPDATE_REPO as DEFAULT_REPO;
const CHECK_EVERY_MS: i64 = 6 * 3600 * 1000;
const ERROR_RETRY_MS: i64 = 15 * 60 * 1000;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);
const API_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_CHANGELOG_BYTES: usize = 4 * 1024 * 1024;
const MAX_CHANGELOG_SECTIONS: usize = 30;
const MAX_SECTION_NOTES: usize = 64 * 1024;
const MAX_APK_BYTES: usize = 128 * 1024 * 1024;
const MAX_DMG_BYTES: usize = 256 * 1024 * 1024;
const APK_PACKAGE: &str = "net.oxog.phonebox.deskpanel";
const APK_ACTIVITY: &str = "net.oxog.phonebox.deskpanel/.MainActivity";

#[derive(Debug, Clone)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub api_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub repo: String,
    pub version: String,
    pub release_url: Option<String>,
    pub apk: Option<ReleaseAsset>,
    pub agent_zip: Option<ReleaseAsset>,
    pub agent_dmg: Option<ReleaseAsset>,
    pub sums: Option<ReleaseAsset>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub agent_version: String,
    pub app_version: Option<String>,
    pub latest: Option<String>,
    pub release_url: Option<String>,
    pub agent_update: bool,
    pub app_update: bool,
    pub last_check: Option<i64>,
    pub state: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelogRelease {
    pub version: String,
    pub date: String,
    pub url: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelogResponse {
    pub from: String,
    pub latest: String,
    pub releases: Vec<ChangelogRelease>,
    pub more: bool,
    pub releases_url: String,
}

pub enum PhoneApkResult {
    Ready { path: PathBuf, filename: String },
    Preparing,
    Failed,
    None,
}

struct CachedApk {
    version: String,
    path: PathBuf,
    sha256: String,
}

struct UpdateInner {
    app_version: Option<String>,
    latest: Option<ReleaseInfo>,
    last_check: Option<i64>,
    state: String,
    error: Option<String>,
    changelog_cache: HashMap<String, ChangelogResponse>,
    apk_cache: Option<CachedApk>,
    apk_fail_version: Option<String>,
    apk_fail_count: u32,
    apk_retry_at: i64,
    bundle_failed_version: Option<String>,
    phone_retry: HashMap<String, (usize, i64)>, // serial -> (attempt_idx, retry_at_ms)
}

pub struct UpdateService {
    cfg: Arc<ConfigStore>,
    adb: Arc<AdbTracker>,
    updates_dir: PathBuf,
    on_restart: Option<Arc<dyn Fn() + Send + Sync>>,
    inner: Mutex<UpdateInner>,
    gate: AsyncMutex<()>,
    prefetching: AtomicBool,
}

/// Exact port of `RequestGate.IsIosApp` (`RequestGate.cs:187`).
pub fn is_ios_app(platform: Option<&str>, model: Option<&str>) -> bool {
    if platform.is_some_and(|p| p.trim().eq_ignore_ascii_case("ios")) {
        return true;
    }
    if let Some(m) = model.map(str::trim) {
        let lc = m.to_ascii_lowercase();
        if lc.starts_with("ios ")
            || lc.starts_with("iphone")
            || lc.starts_with("ipad")
            || lc.starts_with("ipod")
        {
            return true;
        }
    }
    false
}

/// Parses numeric dotted version (`major.minor[.build[.rev]]`) matching .NET `Version.TryParse`.
pub fn parse_version(raw: &str) -> Option<Vec<u64>> {
    let base = raw
        .trim()
        .trim_start_matches(['v', 'V'])
        .split('-')
        .next()?;
    let parts: Vec<&str> = base.split('.').collect();
    if !(2..=4).contains(&parts.len()) {
        return None;
    }
    let mut nums = Vec::with_capacity(4);
    for p in parts {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        nums.push(p.parse::<u64>().ok()?);
    }
    while nums.len() < 4 {
        nums.push(0);
    }
    Some(nums)
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(c), Some(cur)) => c > cur,
        _ => false,
    }
}

fn current_rid() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "osx-arm64"
    } else {
        "osx-x64"
    }
}

fn macos_bundle_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let canon = fs::canonicalize(&exe).unwrap_or(exe);
    let macos_dir = canon.parent()?;
    if macos_dir.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let app_dir = contents_dir.parent()?;
    if app_dir.extension()?.to_str()? == "app" {
        Some(app_dir.to_path_buf())
    } else {
        None
    }
}

pub fn can_update_agent() -> bool {
    pb_mac::menubar::running_in_bundle()
}

fn is_valid_repo(repo: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").unwrap())
        .is_match(repo)
}

fn gh_auth_token_sync() -> Option<String> {
    let out = Command::new("gh")
        .args(["auth", "token"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let tok = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!tok.is_empty()).then_some(tok)
}

fn github_get_sync(
    url: &str,
    accept: &str,
    max_bytes: usize,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    let is_gh_api = url.starts_with("https://api.github.com/");
    for attempt in 0..2 {
        let tok = if attempt == 1 && is_gh_api {
            gh_auth_token_sync()
        } else {
            None
        };
        if attempt == 1 && tok.is_none() {
            break;
        }
        let auth_val = tok.as_deref().map(|t| format!("Bearer {t}"));
        let mut hdrs = vec![("Accept", accept)];
        if let Some(ref av) = auth_val {
            hdrs.push(("Authorization", av.as_str()));
        }
        let mut opts = CurlOptions::get(url);
        opts.headers = &hdrs;
        opts.user_agent = PHONEBOX_UA;
        opts.timeout = timeout;
        opts.connect_timeout = API_TIMEOUT;
        opts.max_body_bytes = max_bytes;
        opts.allow_redirects = Some(5);
        opts.compressed = true;
        match curl_fetch(&opts) {
            Ok(resp) if (200..300).contains(&resp.status) => return Ok(resp.body),
            Ok(resp) if attempt == 0 && is_gh_api => {
                let _ = resp.status;
                continue;
            }
            Ok(resp) => return Err(format!("GitHub HTTP {}", resp.status)),
            Err(_) if attempt == 0 && is_gh_api => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("GitHub request failed".to_string())
}

pub fn parse_sha256sums(text: &str, filename: &str) -> Option<String> {
    let mut matched = None;
    for line in text.lines() {
        let t = line.trim();
        if t.len() < 66 {
            continue;
        }
        let Some(hash) = t.get(..64) else { continue };
        if !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let rest = &t[64..];
        if !rest.starts_with(' ') && !rest.starts_with('\t') {
            continue;
        }
        let fname = rest.trim_start().trim_start_matches('*');
        if fname == filename {
            if matched.is_some() {
                return None;
            }
            matched = Some(hash.to_ascii_lowercase());
        }
    }
    matched
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    Ok(hex::encode(Sha256::digest(&bytes)))
}

fn select_assets(doc: &Value, repo: &str) -> Option<ReleaseInfo> {
    if !is_valid_repo(repo) || ["draft", "prerelease"].iter().any(|k| doc[*k] == true) {
        return None;
    }
    let tag = doc["tag_name"].as_str()?;
    let version = tag.strip_prefix('v')?;
    if version.split('.').count() != 3 || !version.bytes().all(|b| b.is_ascii_digit() || b == b'.')
    {
        return None;
    }
    parse_version(version)?;
    let rid = current_rid();
    let assets = doc["assets"].as_array()?;
    // Both implementations can be published in the same release. Never choose
    // by suffix or by asset order, and require the URLs to belong to this tag.
    let unique = |name: String| -> Option<ReleaseAsset> {
        let mut matches = assets.iter().filter(|asset| asset["name"] == name);
        let asset = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        let download_url = asset["browser_download_url"].as_str()?;
        let owner = download_url
            .strip_prefix("https://github.com/")?
            .strip_suffix(&format!("/releases/download/{tag}/{name}"))?;
        if !owner.eq_ignore_ascii_case(repo) {
            return None;
        }
        let api_url = asset["url"]
            .as_str()
            .filter(|url| {
                let prefix = format!("https://api.github.com/repos/{repo}/releases/assets/");
                url.strip_prefix(&prefix)
                    .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            })
            .map(str::to_owned);
        Some(ReleaseAsset {
            name,
            download_url: download_url.to_owned(),
            api_url,
        })
    };
    let sums = unique(format!("SHA256SUMS-{version}.txt"))?;
    Some(ReleaseInfo {
        repo: repo.to_owned(),
        version: version.to_owned(),
        release_url: Some(format!("https://github.com/{repo}/releases/tag/{tag}")),
        apk: unique(format!("PhoneBox-{version}.apk")),
        agent_zip: unique(format!("PhoneBoxAgentRust-{version}-{rid}.zip")),
        agent_dmg: unique(format!("PhoneBoxRust-{version}-{rid}.dmg")),
        sums: Some(sums),
    })
}

pub fn parse_changelog_md(raw: &str, repo: &str, from: &str, latest: &str) -> ChangelogResponse {
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    static HEAD_RE: OnceLock<Regex> = OnceLock::new();
    let head_re = HEAD_RE.get_or_init(|| {
        Regex::new(r"^##\s+v?(\d+\.\d+(?:\.\d+){0,2})\s*(?:—|--|-)\s*(.+?)\s*$").unwrap()
    });
    static LINK_RE: OnceLock<Regex> = OnceLock::new();
    let link_re = LINK_RE.get_or_init(|| Regex::new(r"\]\(([^)#\s]+)\)").unwrap());

    let mut sections: Vec<(String, String, String)> = Vec::new();
    let mut cur: Option<(String, String, Vec<&str>)> = None;

    for line in text.lines() {
        if line.starts_with("## ") {
            if let Some((v, d, lines)) = cur.take() {
                sections.push((v, d, lines.join("\n").trim().to_string()));
            }
            if let Some(cap) = head_re.captures(line) {
                cur = Some((cap[1].to_string(), cap[2].trim().to_string(), Vec::new()));
            }
        } else if let Some((_, _, ref mut lines)) = cur {
            lines.push(line);
        }
    }
    if let Some((v, d, lines)) = cur.take() {
        sections.push((v, d, lines.join("\n").trim().to_string()));
    }

    sections.sort_by_cached_key(|s| std::cmp::Reverse(parse_version(&s.0)));

    let mut picked: Vec<(String, String, String)> = sections
        .iter()
        .filter(|(v, _, _)| is_newer(v, from) && !is_newer(v, latest))
        .cloned()
        .collect();
    if picked.is_empty() {
        picked = sections
            .into_iter()
            .filter(|(v, _, _)| parse_version(v) == parse_version(latest))
            .collect();
    }
    let more = picked.len() > MAX_CHANGELOG_SECTIONS;
    picked.truncate(MAX_CHANGELOG_SECTIONS);

    let repo_ok = is_valid_repo(repo);
    let releases = picked
        .into_iter()
        .map(|(v, date, mut notes)| {
            if repo_ok {
                let prefix = format!("https://github.com/{repo}/blob/v{latest}/");
                notes = link_re
                    .replace_all(&notes, |caps: &regex::Captures<'_>| {
                        let target = &caps[1];
                        if target.starts_with("http://")
                            || target.starts_with("https://")
                            || target.starts_with("mailto:")
                        {
                            caps[0].to_string()
                        } else {
                            let clean = target.trim_start_matches("./").trim_start_matches('/');
                            format!("]({prefix}{clean})")
                        }
                    })
                    .into_owned();
            }
            if notes.len() > MAX_SECTION_NOTES {
                let mut cut = MAX_SECTION_NOTES;
                while cut > 0 && !notes.is_char_boundary(cut) {
                    cut -= 1;
                }
                notes.truncate(cut);
                notes.push('…');
            }
            ChangelogRelease {
                url: format!("https://github.com/{repo}/releases/tag/v{v}"),
                version: v,
                date,
                notes,
            }
        })
        .collect();

    ChangelogResponse {
        from: from.to_string(),
        latest: latest.to_string(),
        releases,
        more,
        releases_url: format!("https://github.com/{repo}/releases"),
    }
}

impl UpdateService {
    pub fn new(
        cfg: Arc<ConfigStore>,
        adb: Arc<AdbTracker>,
        on_restart: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        let updates_dir = cfg.config_dir().join("updates");
        Self {
            cfg,
            adb,
            updates_dir,
            on_restart,
            inner: Mutex::new(UpdateInner {
                app_version: None,
                latest: None,
                last_check: None,
                state: "idle".to_string(),
                error: None,
                changelog_cache: HashMap::new(),
                apk_cache: None,
                apk_fail_version: None,
                apk_fail_count: 0,
                apk_retry_at: 0,
                bundle_failed_version: None,
                phone_retry: HashMap::new(),
            }),
            gate: AsyncMutex::new(()),
            prefetching: AtomicBool::new(false),
        }
    }

    pub fn record_android_app_version(&self, ver: &str) {
        let t = ver.trim();
        if (1..=31).contains(&t.len()) {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.app_version = Some(t.to_string());
        }
    }

    fn read_update_cfg(&self) -> (bool, String) {
        let (live, _) = self.cfg.get_cached();
        let u = field_ci(&live, "updates").and_then(Value::as_object);
        let auto = u
            .and_then(|o| field_ci(o, "auto"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let repo = u
            .and_then(|o| field_ci(o, "repo"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|r| is_valid_repo(r))
            .unwrap_or(DEFAULT_REPO)
            .to_string();
        (auto, repo)
    }

    pub fn status(&self, include_android: bool) -> UpdateStatus {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let agent_ver = pb_config::paths::VERSION.to_string();
        let in_bundle = pb_mac::menubar::running_in_bundle();
        let agent_update = g.latest.as_ref().is_some_and(|rel| {
            in_bundle && is_newer(&rel.version, &agent_ver) && rel.agent_dmg.is_some()
        });
        let app_update = include_android
            && g.latest.as_ref().is_some_and(|rel| {
                rel.apk.is_some()
                    && (g
                        .app_version
                        .as_deref()
                        .is_some_and(|av| is_newer(&rel.version, av))
                        || !g.phone_retry.is_empty())
            });
        UpdateStatus {
            agent_version: agent_ver,
            app_version: if include_android {
                g.app_version.clone()
            } else {
                None
            },
            latest: g.latest.as_ref().map(|r| r.version.clone()),
            release_url: g.latest.as_ref().and_then(|r| r.release_url.clone()),
            agent_update,
            app_update,
            last_check: g.last_check,
            state: g.state.clone(),
            error: g.error.clone(),
        }
    }

    /// `GET /api/update`.
    pub fn update_endpoint_json(&self, include_android: bool) -> Value {
        let (auto, _) = self.read_update_cfg();
        let st = self.status(include_android);
        json!({
            "status": st,
            "auto": auto,
            "installed": can_update_agent(),
        })
    }

    /// Live `"update"` field for `/api/state` and `/api/stream`.
    pub fn state_summary(&self, include_android: bool) -> Value {
        let st = self.status(include_android);
        if !st.app_update && !st.agent_update {
            return Value::Null;
        }
        let wifi_apk = include_android && {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.latest
                .as_ref()
                .is_some_and(|r| r.apk.is_some() && r.sums.is_some())
        };
        json!({
            "latest": st.latest,
            "app": st.app_update,
            "agent": st.agent_update,
            "wifiApk": wifi_apk,
        })
    }

    /// `POST /api/update/check`.
    pub async fn check_now(&self) -> UpdateStatus {
        let _guard = self.gate.lock().await;
        self.check_locked().await;
        self.status(true)
    }

    async fn check_locked(&self) {
        let (_, repo) = self.read_update_cfg();
        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.state = "checking".to_string();
        }
        let url = format!("https://api.github.com/repos/{repo}/releases/latest");
        let res = tokio::task::spawn_blocking(move || {
            let body = github_get_sync(
                &url,
                "application/vnd.github+json",
                2 * 1024 * 1024,
                API_TIMEOUT,
            )?;
            let doc: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
            select_assets(&doc, &repo).ok_or_else(|| "Unreadable release metadata".to_string())
        })
        .await;

        let now = now_epoch_ms();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.last_check = Some(now);
        g.state = "idle".to_string();
        match res {
            Ok(Ok(rel)) => {
                g.latest = Some(rel);
                g.error = None;
            }
            Ok(Err(e)) => {
                g.latest = None;
                g.error = Some(format!("Update check failed: {e}"));
            }
            Err(_) => {
                g.latest = None;
                g.error = Some("Update check failed".to_string());
            }
        }
    }

    /// `GET /api/update/changelog`.
    pub async fn changelog(&self, include_android: bool) -> Result<ChangelogResponse, String> {
        let (_, repo) = self.read_update_cfg();
        let (latest_ver, from_ver) = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let lat = g
                .latest
                .as_ref()
                .map(|r| r.version.clone())
                .unwrap_or_else(|| pb_config::paths::VERSION.to_string());
            let agent = pb_config::paths::VERSION;
            let from = if include_android
                && let Some(ref av) = g.app_version
                && is_newer(agent, av)
            {
                av.clone()
            } else {
                agent.to_string()
            };
            (lat, from)
        };
        let cache_key = format!("{repo}|{from_ver}|{latest_ver}");
        {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(hit) = g.changelog_cache.get(&cache_key) {
                return Ok(hit.clone());
            }
        }
        let url =
            format!("https://api.github.com/repos/{repo}/contents/CHANGELOG.md?ref=v{latest_ver}");
        let repo_c = repo.clone();
        let from_c = from_ver.clone();
        let lat_c = latest_ver.clone();
        let parsed = tokio::task::spawn_blocking(move || {
            let bytes = github_get_sync(
                &url,
                "application/vnd.github.raw",
                MAX_CHANGELOG_BYTES,
                API_TIMEOUT,
            )?;
            let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
            Ok::<_, String>(parse_changelog_md(&text, &repo_c, &from_c, &lat_c))
        })
        .await
        .map_err(|err| err.to_string())??;

        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.changelog_cache.insert(cache_key, parsed.clone());
        Ok(parsed)
    }

    /// `GET /api/app/apk` (non-blocking state machine).
    pub fn phone_apk_for(self: &Arc<Self>, app_version: Option<&str>) -> PhoneApkResult {
        let Some(av) = app_version
            .map(str::trim)
            .filter(|s| (1..=31).contains(&s.len()))
        else {
            return PhoneApkResult::None;
        };
        let now = now_epoch_ms();
        let should_prefetch = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(ref rel) = g.latest else {
                return PhoneApkResult::None;
            };
            if rel.apk.is_none() || rel.sums.is_none() || !is_newer(&rel.version, av) {
                return PhoneApkResult::None;
            }
            if let Some(ref cached) = g.apk_cache
                && cached.version == rel.version
                && cached.path.is_file()
                && sha256_file(&cached.path).ok().as_deref() == Some(cached.sha256.as_str())
            {
                return PhoneApkResult::Ready {
                    path: cached.path.clone(),
                    filename: format!("PhoneBox-{}.apk", rel.version),
                };
            }
            if g.apk_fail_version.as_deref() == Some(rel.version.as_str()) && now < g.apk_retry_at {
                return PhoneApkResult::Failed;
            }
            true
        };
        if should_prefetch {
            self.spawn_prefetch_apk();
        }
        PhoneApkResult::Preparing
    }

    fn spawn_prefetch_apk(self: &Arc<Self>) {
        if self.prefetching.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let _res = me.prefetch_apk_inner().await;
            me.prefetching.store(false, Ordering::SeqCst);
        });
    }

    async fn prefetch_apk_inner(&self) {
        let Ok(_guard) = self.gate.try_lock() else {
            return;
        };
        let rel = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.latest.clone()
        };
        let Some(rel) = rel else { return };
        let Some(ref apk) = rel.apk else { return };
        let dir = self.updates_dir.clone();
        let rel_c = rel.clone();
        let apk_c = apk.clone();
        let out = tokio::task::spawn_blocking(move || {
            verified_download_sync(&dir, &rel_c, &apk_c, MAX_APK_BYTES, true)
        })
        .await;
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match out {
            Ok(Ok((path, sha))) => {
                g.apk_cache = Some(CachedApk {
                    version: rel.version,
                    path,
                    sha256: sha,
                });
                g.apk_fail_version = None;
                g.apk_fail_count = 0;
            }
            _ => {
                let cnt = if g.apk_fail_version.as_deref() == Some(rel.version.as_str()) {
                    g.apk_fail_count.saturating_add(1)
                } else {
                    1
                };
                let mins = (2i64 << cnt.saturating_sub(1).min(5)).min(60);
                g.apk_fail_version = Some(rel.version);
                g.apk_fail_count = cnt;
                g.apk_retry_at = now_epoch_ms() + mins * 60_000;
            }
        }
    }

    /// `POST /api/update/apply` (spawned asynchronously, HTTP returns `202 Accepted`).
    pub fn trigger_apply(self: &Arc<Self>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            me.apply_async(false).await;
        });
    }

    async fn apply_async(&self, automatic: bool) {
        let _guard = self.gate.lock().await;
        let (rel, failed_ver) = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            (g.latest.clone(), g.bundle_failed_version.clone())
        };
        let Some(rel) = rel else {
            return;
        };

        if !rel.repo.eq_ignore_ascii_case(&self.read_update_cfg().1) {
            return;
        }

        // 1) Update connected ADB Android phones ONLY when status().app_update is true (`UpdateService.cs:166`)
        let need_phone_update = self.status(true).app_update;
        if need_phone_update
            && let Some(ref apk) = rel.apk
            && let Some(adb_bin) = self.adb.resolve_adb()
        {
            let serials: Vec<String> = self
                .adb
                .snapshot()
                .devices
                .into_iter()
                .filter(|d| self.uses_device(d))
                .collect();
            if !serials.is_empty() {
                {
                    let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    g.state = "updating phone app".to_string();
                }
                let dir = self.updates_dir.clone();
                let rel_c = rel.clone();
                let apk_c = apk.clone();
                if let Ok(Ok((apk_path, _))) = tokio::task::spawn_blocking(move || {
                    verified_download_sync(&dir, &rel_c, &apk_c, MAX_APK_BYTES, false)
                })
                .await
                {
                    for serial in serials {
                        let adb_c = adb_bin.clone();
                        let s_c = serial.clone();
                        let p_c = apk_path.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            adb_install_apk(&adb_c, &s_c, &p_c, true)
                        })
                        .await;
                    }
                }
            }
        }

        // 2) Self-update macOS .app bundle
        let agent_ver = pb_config::paths::VERSION;
        if is_newer(&rel.version, agent_ver)
            && pb_mac::menubar::running_in_bundle()
            && let Some(ref dmg) = rel.agent_dmg
            && !(automatic && failed_ver.as_deref() == Some(rel.version.as_str()))
            && let Some(bundle) = macos_bundle_path()
        {
            {
                let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                g.state = "updating agent".to_string();
                g.error = None;
            }
            let dir = self.updates_dir.clone();
            let rel_c = rel.clone();
            let dmg_c = dmg.clone();
            let res = tokio::task::spawn_blocking(move || {
                update_macos_bundle_sync(&bundle, &dir, &rel_c, &dmg_c)
            })
            .await;

            match res {
                Ok(Ok(())) => {
                    {
                        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                        g.state = "restarting".to_string();
                        g.error = None;
                    }
                    if let Some(ref cb) = self.on_restart {
                        cb();
                    }
                    return;
                }
                Ok(Err(e)) => {
                    let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    g.state = "idle".to_string();
                    g.error = Some(e);
                    g.bundle_failed_version = Some(rel.version);
                    return;
                }
                Err(_) => {}
            }
        }

        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.state = "idle".to_string();
    }

    fn uses_device(&self, serial: &str) -> bool {
        let (live, _) = self.cfg.get_cached();
        let pinned = live
            .get("deviceSerial")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        if let Some(pin) = pinned
            && pin != serial
        {
            return false;
        }
        let ignored = live
            .get("ignoredDeviceSerials")
            .and_then(Value::as_array)
            .is_some_and(|a| a.iter().any(|x| x.as_str() == Some(serial)));
        !ignored
    }

    /// `POST /api/phone/install` (local-only).
    pub async fn install_phone_app(&self) -> Result<(), String> {
        let _guard = self.gate.lock().await;
        let Some(adb_bin) = self.adb.resolve_adb() else {
            return Err("ADB is not available on this computer".to_string());
        };
        let snap = self.adb.snapshot();
        let targets: Vec<String> = {
            let missing: Vec<String> = snap
                .app_missing
                .into_iter()
                .filter(|d| self.uses_device(d))
                .collect();
            if !missing.is_empty() {
                missing
            } else {
                snap.devices
                    .into_iter()
                    .filter(|d| self.uses_device(d))
                    .collect()
            }
        };
        if targets.is_empty() {
            return Err("Connect an Android phone over USB first".to_string());
        }
        let mut rel = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.latest.clone()
        };
        if rel.is_none() {
            self.check_locked().await;
            rel = self
                .inner
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .latest
                .clone();
        }
        let Some(rel) = rel else {
            return Err("Could not check GitHub for the latest PhoneBox APK".to_string());
        };
        let Some(ref apk) = rel.apk else {
            return Err("The latest release does not include an Android APK".to_string());
        };
        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.state = "installing the phone app".to_string();
        }
        let dir = self.updates_dir.clone();
        let rel_c = rel.clone();
        let apk_c = apk.clone();
        let dl = tokio::task::spawn_blocking(move || {
            verified_download_sync(&dir, &rel_c, &apk_c, MAX_APK_BYTES, false)
        })
        .await
        .map_err(|_| "Install failed".to_string())?;
        let res = match dl {
            Ok((apk_path, _)) => {
                let mut last_err = None;
                for serial in targets {
                    let adb_c = adb_bin.clone();
                    let p_c = apk_path.clone();
                    match tokio::task::spawn_blocking(move || {
                        adb_install_apk(&adb_c, &serial, &p_c, false)
                    })
                    .await
                    {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => last_err = Some(e),
                        Err(_) => last_err = Some("Install failed".to_string()),
                    }
                }
                match last_err {
                    Some(e) => Err(e),
                    None => Ok(()),
                }
            }
            Err(e) => Err(e),
        };
        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.state = "idle".to_string();
        }
        res
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            cleanup_old_updates(&me.updates_dir);
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(20)) => {}
                _ = shutdown.changed() => { return; }
            }
            loop {
                if *shutdown.borrow() {
                    break;
                }
                let need_check = {
                    let g = me.inner.lock().unwrap_or_else(|e| e.into_inner());
                    let now = now_epoch_ms();
                    let interval = if g
                        .error
                        .as_deref()
                        .is_some_and(|e| e.starts_with("Update check failed"))
                    {
                        ERROR_RETRY_MS
                    } else {
                        CHECK_EVERY_MS
                    };
                    g.last_check.is_none_or(|t| now - t >= interval)
                };
                if need_check {
                    let _ = me.check_now().await;
                    let (auto, _) = me.read_update_cfg();
                    if auto {
                        me.apply_async(true).await;
                    }
                    if me.status(true).app_update {
                        me.spawn_prefetch_apk();
                    }
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(60)) => {}
                    _ = shutdown.changed() => { break; }
                }
            }
        });
    }
}

fn cleanup_old_updates(updates_dir: &Path) {
    let seven_days = Duration::from_secs(7 * 86400);
    if let Ok(rd) = fs::read_dir(updates_dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if let Ok(meta) = ent.metadata()
                && meta
                    .modified()
                    .ok()
                    .and_then(|m| SystemTime::now().duration_since(m).ok())
                    .is_some_and(|age| age > seven_days)
            {
                let _ = fs::remove_file(p);
            }
        }
    }
    if let Some(bundle) = macos_bundle_path()
        && let Some(parent) = bundle.parent()
    {
        let _ = fs::remove_dir_all(parent.join(".PhoneBox-update.app"));
        let _ = fs::remove_dir_all(parent.join(".PhoneBox-old.app"));
    }
}

fn download_asset_bytes_sync(asset: &ReleaseAsset, max_bytes: usize) -> Result<Vec<u8>, String> {
    if let Ok(b) = github_get_sync(
        &asset.download_url,
        "application/octet-stream",
        max_bytes,
        DOWNLOAD_TIMEOUT,
    ) {
        return Ok(b);
    }
    if let Some(ref api) = asset.api_url {
        return github_get_sync(api, "application/octet-stream", max_bytes, DOWNLOAD_TIMEOUT);
    }
    Err(format!("Failed to download {}", asset.name))
}

fn verified_download_sync(
    updates_dir: &Path,
    rel: &ReleaseInfo,
    asset: &ReleaseAsset,
    max_bytes: usize,
    require_sums: bool,
) -> Result<(PathBuf, String), String> {
    fs::create_dir_all(updates_dir).map_err(|e| e.to_string())?;
    let expected_sha = if let Some(ref sums) = rel.sums {
        let sums_bytes = download_asset_bytes_sync(sums, 256 * 1024)?;
        let text = String::from_utf8_lossy(&sums_bytes);
        let Some(h) = parse_sha256sums(&text, &asset.name) else {
            return Err(format!(
                "Checksum for {} not found in SHA256SUMS",
                asset.name
            ));
        };
        Some(h)
    } else if require_sums {
        return Err("Release is missing SHA256SUMS verification file".to_string());
    } else {
        None
    };

    let dest = updates_dir.join(&asset.name);
    if dest.is_file()
        && let Ok(existing_sha) = sha256_file(&dest)
        && expected_sha.as_deref().is_none_or(|e| e == existing_sha)
    {
        return Ok((dest, existing_sha));
    }

    for _ in 0..2 {
        let bytes = download_asset_bytes_sync(asset, max_bytes)?;
        let actual_sha = hex::encode(Sha256::digest(&bytes));
        if let Some(ref exp) = expected_sha
            && &actual_sha != exp
        {
            continue;
        }
        let part = updates_dir.join(format!("{}.part", asset.name));
        fs::write(&part, &bytes).map_err(|e| e.to_string())?;
        fs::rename(&part, &dest).map_err(|e| e.to_string())?;
        return Ok((dest, actual_sha));
    }
    Err(format!("Checksum verification failed for {}", asset.name))
}

fn adb_install_apk(
    adb_bin: &str,
    serial: &str,
    apk_path: &Path,
    replace_only: bool,
) -> Result<(), String> {
    let uid = Command::new(adb_bin)
        .args(["-s", serial, "shell", "am", "get-current-user"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);
    if replace_only {
        let chk = Command::new(adb_bin)
            .args(["-s", serial, "shell", "dumpsys", "package", APK_PACKAGE])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains("versionName="))
            .unwrap_or(false);
        if !chk {
            return Ok(());
        }
    }
    let apk_s = apk_path.to_string_lossy().to_string();
    let uid_s = uid.to_string();
    for no_stream in [false, true] {
        let mut args = vec!["-s", serial, "install"];
        if replace_only {
            args.push("-r");
        }
        if no_stream {
            args.push("--no-streaming");
        }
        args.extend(["--user", &uid_s, &apk_s]);
        let out = Command::new(adb_bin)
            .args(&args)
            .output()
            .map_err(|e| e.to_string())?;
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        if combined.contains("Success") {
            let _ = Command::new(adb_bin)
                .args(["-s", serial, "shell", "am", "start", "-n", APK_ACTIVITY])
                .output();
            return Ok(());
        }
        if combined.contains("INSTALL_FAILED_") || combined.contains("INSTALL_PARSE_FAILED_") {
            return Err(format!("Phone refused the APK: {}", combined.trim()));
        }
    }
    Err("Could not install APK over ADB".to_string())
}

fn update_macos_bundle_sync(
    bundle: &Path,
    updates_dir: &Path,
    rel: &ReleaseInfo,
    dmg: &ReleaseAsset,
) -> Result<(), String> {
    let parent = bundle
        .parent()
        .ok_or("Cannot determine Applications folder")?;
    let staging = parent.join(".PhoneBox-update.app");
    let backup = parent.join(".PhoneBox-old.app");

    // Verify parent directory is writable before downloading
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir(&staging).map_err(|_| "Cannot write to the folder containing PhoneBox.app")?;
    let _ = fs::remove_dir_all(&staging);

    let (dmg_path, _) = verified_download_sync(updates_dir, rel, dmg, MAX_DMG_BYTES, true)?;
    let mount_dir = std::env::temp_dir().join(format!("phonebox-upd-{}", std::process::id()));
    let _ = fs::remove_dir_all(&mount_dir);
    fs::create_dir_all(&mount_dir).map_err(|e| e.to_string())?;

    let mut mounted = false;
    for _ in 0..3 {
        let out = Command::new("/usr/bin/hdiutil")
            .args([
                "attach",
                dmg_path.to_str().unwrap_or(""),
                "-nobrowse",
                "-readonly",
                "-noverify",
                "-mountpoint",
                mount_dir.to_str().unwrap_or(""),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            mounted = true;
            break;
        }
        let err = String::from_utf8_lossy(&out.stderr);
        if err.to_ascii_lowercase().contains("temporarily unavailable") {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        }
        let _ = fs::remove_dir_all(&mount_dir);
        return Err("Could not mount update DMG".to_string());
    }
    if !mounted {
        let _ = fs::remove_dir_all(&mount_dir);
        return Err("Could not mount update DMG".to_string());
    }

    let copy_res = Command::new("/usr/bin/ditto")
        .args([
            mount_dir.join("PhoneBox.app").to_str().unwrap_or(""),
            staging.to_str().unwrap_or(""),
        ])
        .status();
    let _ = Command::new("/usr/bin/hdiutil")
        .args(["detach", mount_dir.to_str().unwrap_or(""), "-force"])
        .output();
    let _ = fs::remove_dir_all(&mount_dir);

    if !copy_res.is_ok_and(|s| s.success()) {
        let _ = fs::remove_dir_all(&staging);
        return Err("Could not extract PhoneBox.app from DMG".to_string());
    }

    // Deep strict codesign verification + signing identity pin
    let verify_ok = Command::new("/usr/bin/codesign")
        .args([
            "--verify",
            "--deep",
            "--strict",
            staging.to_str().unwrap_or(""),
        ])
        .status()
        .is_ok_and(|s| s.success());
    if !verify_ok {
        let _ = fs::remove_dir_all(&staging);
        return Err("Update bundle failed code signature verification".to_string());
    }
    if let Ok(req_out) = Command::new("/usr/bin/codesign")
        .args(["-d", "-r-", bundle.to_str().unwrap_or("")])
        .output()
    {
        let txt = format!(
            "{}\n{}",
            String::from_utf8_lossy(&req_out.stdout),
            String::from_utf8_lossy(&req_out.stderr)
        );
        if let Some(req) = txt
            .lines()
            .find_map(|l| l.split_once("designated =>").map(|(_, r)| r.trim()))
        {
            static CDHASH_RE: OnceLock<Regex> = OnceLock::new();
            let is_adhoc = CDHASH_RE
                .get_or_init(|| Regex::new(r#"^cdhash H"[0-9a-fA-F]+"$"#).unwrap())
                .is_match(req);
            if !is_adhoc {
                let pin_ok = Command::new("/usr/bin/codesign")
                    .args([
                        "--verify",
                        &format!("-R={req}"),
                        staging.to_str().unwrap_or(""),
                    ])
                    .status()
                    .is_ok_and(|s| s.success());
                if !pin_ok {
                    let _ = fs::remove_dir_all(&staging);
                    return Err("Update signing identity does not match installed app".to_string());
                }
            }
        }
    }

    swap_bundle(bundle, &staging, &backup)
}

fn swap_bundle(bundle: &Path, staging: &Path, backup: &Path) -> Result<(), String> {
    let _ = fs::remove_dir_all(backup);
    fs::rename(bundle, backup).map_err(|e| {
        let _ = fs::remove_dir_all(staging);
        format!("Could not replace PhoneBox.app: {e}")
    })?;
    if let Err(e) = fs::rename(staging, bundle) {
        let restored = fs::rename(backup, bundle);
        let _ = fs::remove_dir_all(staging);
        if let Err(restore_error) = restored {
            return Err(format!(
                "Update failed ({e}) and rollback failed ({restore_error}). Backup at {}",
                backup.display()
            ));
        }
        return Err(format!("Could not finalize PhoneBox.app update: {e}"));
    }
    let _ = fs::remove_dir_all(backup);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_bundle_swap_restores_the_installed_version() {
        let root =
            std::env::temp_dir().join(format!("pb-swap-{}-{}", std::process::id(), now_epoch_ms()));
        fs::create_dir(&root).unwrap();
        let bundle = root.join("PhoneBox.app");
        let backup = root.join("backup");
        let staging = root.join("staging");
        fs::create_dir(&bundle).unwrap();
        fs::write(bundle.join("agent"), "old").unwrap();
        // A missing staging directory fails the second rename after the first succeeded.
        assert!(
            swap_bundle(&bundle, &staging, &backup)
                .unwrap_err()
                .contains("finalize")
        );
        assert_eq!(fs::read_to_string(bundle.join("agent")).unwrap(), "old");
        assert!(!backup.exists());
        fs::create_dir(&staging).unwrap();
        fs::write(staging.join("agent"), "new").unwrap();
        swap_bundle(&bundle, &staging, &backup).unwrap();
        assert_eq!(fs::read_to_string(bundle.join("agent")).unwrap(), "new");
        assert!(!backup.exists());
        fs::remove_dir_all(root).unwrap();
    }

    fn release(names: &[&str]) -> Value {
        let assets: Vec<_> = names.iter().map(|name| json!({
            "name": name,
            "browser_download_url": format!("https://github.com/{DEFAULT_REPO}/releases/download/v1.2.3/{name}")
        })).collect();
        json!({"tag_name":"v1.2.3", "assets":assets})
    }

    #[test]
    fn only_the_rust_build_for_this_tag_and_platform_is_eligible() {
        let dmg = format!("PhoneBoxRust-1.2.3-{}.dmg", current_rid());
        let zip = format!("PhoneBoxAgentRust-1.2.3-{}.zip", current_rid());
        let sums = "SHA256SUMS-1.2.3.txt";
        let legacy = format!("PhoneBox-1.2.3-{}.dmg", current_rid());
        let other = if current_rid() == "osx-arm64" {
            "osx-x64"
        } else {
            "osx-arm64"
        };
        let other = format!("PhoneBoxRust-1.2.3-{other}.dmg");
        let wrong = format!("PhoneBoxRust-1.2.4-{}.dmg", current_rid());
        let mixed = release(&[
            &legacy,
            &other,
            &wrong,
            &dmg,
            &zip,
            sums,
            "PhoneBox-1.2.3.apk",
        ]);
        let rel = select_assets(&mixed, DEFAULT_REPO).unwrap();
        assert_eq!(rel.agent_dmg.unwrap().name, dmg);
        assert_eq!(rel.agent_zip.unwrap().name, zip);
        assert!(rel.apk.is_some());
        for names in [
            &[legacy.as_str(), other.as_str(), wrong.as_str(), sums][..],
            &[&dmg, &dmg, sums][..],
        ] {
            assert!(
                select_assets(&release(names), DEFAULT_REPO)
                    .unwrap()
                    .agent_dmg
                    .is_none()
            );
        }
        assert!(select_assets(&mixed, "another/owner").is_none());
        for names in [
            &[dmg.as_str()][..],
            &[&dmg, sums, sums][..],
            &[&dmg, "SHA256SUMS-1.2.2.txt"][..],
        ] {
            assert!(select_assets(&release(names), DEFAULT_REPO).is_none());
        }
        let mut mismatched = release(&[&dmg, sums]);
        mismatched["assets"][0]["browser_download_url"] =
            json!("https://github.com/other/repo/releases/download/v1.2.3/foo");
        assert!(
            select_assets(&mismatched, DEFAULT_REPO)
                .unwrap()
                .agent_dmg
                .is_none()
        );
        for flag in ["draft", "prerelease"] {
            let mut preview = mixed.clone();
            preview[flag] = json!(true);
            assert!(select_assets(&preview, DEFAULT_REPO).is_none());
        }
        assert!(!is_newer("1.2.3", "1.2.4"));
    }

    #[test]
    fn checksum_requires_one_exact_filename() {
        let sha = "a".repeat(64);
        let line = format!("{sha}  PhoneBoxRust.dmg\n");
        assert_eq!(parse_sha256sums(&line, "PhoneBoxRust.dmg"), Some(sha));
        assert_eq!(parse_sha256sums(&line.repeat(2), "PhoneBoxRust.dmg"), None);
        assert_eq!(parse_sha256sums(&line, "PhoneBox.dmg"), None);
        assert_eq!(parse_sha256sums(&"字".repeat(24), "PhoneBoxRust.dmg"), None);
    }

    #[test]
    fn parses_versions_sha256sums_ios_headers_and_changelog() {
        assert!(is_newer("0.12.0", "0.11.0"));
        assert!(is_newer("0.11.1", "0.11.0-beta.1"));
        assert!(!is_newer("0.11.0", "0.11.0"));
        assert!(is_ios_app(Some("ios"), None));
        assert!(is_ios_app(None, Some("iPhone 14 Pro")));
        assert!(!is_ios_app(Some("android"), Some("Pixel 9")));

        let sum = "a".repeat(64);
        let sums_txt = format!("{sum}  PhoneBox-0.12.0.apk\n");
        assert_eq!(
            parse_sha256sums(&sums_txt, "PhoneBox-0.12.0.apk").as_deref(),
            Some(sum.as_str())
        );

        let md = "# Changelog\n\n## Unreleased\n- wip\n\n## 0.12.0 — 2026-05-01\nSee [guide](docs/GUIDE.md)\n\n## 0.11.0 — 2026-04-01\nInitial\n";
        let cl = parse_changelog_md(md, "ersinkoc/phonebox", "0.11.0", "0.12.0");
        assert_eq!(cl.releases.len(), 1);
        assert_eq!(cl.releases[0].version, "0.12.0");
        assert!(
            cl.releases[0]
                .notes
                .contains("https://github.com/ersinkoc/phonebox/blob/v0.12.0/docs/GUIDE.md")
        );
    }
}
