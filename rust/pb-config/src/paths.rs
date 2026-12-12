//! macOS `AppPaths` port (`agent/PhoneBox.Agent/AppPaths.cs`).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const APP_NAME: &str = "PhoneBox";
pub const VERSION: &str = env!("PHONEBOX_RELEASE_VERSION");
pub const UPDATE_REPO: &str = "shazm123-blip/phonebox";
/// 100-nanosecond ticks between 0001-01-01T00:00:00Z and 1970-01-01T00:00:00Z.
const DOTNET_EPOCH_TICKS: i64 = 621_355_968_000_000_000;

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

pub fn config_dir() -> PathBuf {
    home_dir()
        .join("Library")
        .join("Application Support")
        .join(APP_NAME)
}

pub fn local_dir() -> PathBuf {
    config_dir()
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn log_path() -> PathBuf {
    local_dir().join("agent.log")
}

pub fn install_dir() -> PathBuf {
    local_dir().join("app")
}

pub fn os_name() -> &'static str {
    "macos"
}

pub fn rid() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "osx-arm64"
    } else {
        "osx-x64"
    }
}

/// Converts a `SystemTime` to `.NET DateTime.UtcNow.Ticks`.
pub fn system_time_to_dotnet_ticks(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => {
            DOTNET_EPOCH_TICKS
                + (d.as_secs() as i64) * 10_000_000
                + (d.subsec_nanos() as i64) / 100
        }
        Err(_) => DOTNET_EPOCH_TICKS,
    }
}

/// Returns `File.GetLastWriteTimeUtc(path).Ticks`, or `0` if missing/unreadable.
pub fn file_mtime_dotnet_ticks(path: &Path) -> i64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .map(system_time_to_dotnet_ticks)
        .unwrap_or(0)
}

/// Creates a `0600` file exclusively (unlinking any existing file first, matching `AppPaths.CreatePrivate`).
pub fn write_all_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let _ = fs::remove_file(path);
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(bytes)?;
    Ok(())
}

/// Tightens an existing file to `0600` (no-op if missing).
pub fn restrict_to_owner(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        let mode = meta.permissions().mode() & 0o777;
        if mode != 0o600 {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
    }
}
