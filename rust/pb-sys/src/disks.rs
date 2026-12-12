//! Native macOS mounted volume enumeration via `libc::getfsstat` (`MNT_NOWAIT`).
//! Matches `SystemMonitor.ReadDisks` / `ListedVolume` / `DiskLabel` (`SystemMonitor.cs:915-957`).

use std::collections::HashSet;
use std::mem::size_of;
use std::path::Path;

use serde::Serialize;

use crate::cpu_mem::c_str_from_c_char;

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
const MIN_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_DISKS: usize = 26;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskInfo {
    pub name: String,
    pub used_gb: f64,
    pub total_gb: f64,
}

/// Matches `SystemMonitor.ListedVolume` (`SystemMonitor.cs:935-940`).
pub fn listed_volume(mount: &str) -> bool {
    !mount.is_empty()
        && (mount == "/"
            || mount.starts_with("/home")
            || mount.starts_with("/mnt/")
            || mount.starts_with("/media/")
            || mount.starts_with("/run/media/")
            || mount == "/var/home"
            || mount.starts_with("/var/home/")
            || mount == "/var/mnt"
            || mount.starts_with("/var/mnt/")
            || mount.starts_with("/Volumes/")
            || mount.starts_with("/data"))
        && !mount.contains("/wsl")
        && !mount.contains("docker")
        && !mount.starts_with("/mnt/c")
}

/// Matches `SystemMonitor.DiskLabel` (`SystemMonitor.cs:956-957`).
pub fn disk_label(mount: &str) -> String {
    if mount == "/" {
        return "/".to_string();
    }
    let trimmed = mount.trim_end_matches('/');
    Path::new(trimmed)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| trimmed.to_string())
}

/// Reads fixed local macOS volumes (`> 2 GiB`, APFS deduplicated by `(total, free / 1 GiB)`).
pub fn read_disks() -> Vec<DiskInfo> {
    // SAFETY: passing NULL returns the count of mounted filesystems.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    if count <= 0 {
        return Vec::new();
    }
    let cap = (count as usize) + 8;
    let mut entries: Vec<libc::statfs> = vec![unsafe { std::mem::zeroed() }; cap];
    let buf_size = (cap * size_of::<libc::statfs>()) as libc::c_int;
    // SAFETY: `entries` holds `cap` zeroed `statfs` structs matching `buf_size`.
    let actual = unsafe { libc::getfsstat(entries.as_mut_ptr(), buf_size, libc::MNT_NOWAIT) };
    if actual <= 0 {
        return Vec::new();
    }

    let mut seen: HashSet<(u64, u64)> = HashSet::new();
    let mut disks = Vec::new();

    for fs in &entries[..(actual as usize).min(cap)] {
        // Fixed local filesystems only (matches .NET DriveType.Fixed on macOS: MNT_LOCAL set, ignore devfs/autofs/synthetic)
        if (fs.f_flags & (libc::MNT_LOCAL as u32)) == 0 {
            continue;
        }
        let mount = c_str_from_c_char(&fs.f_mntonname);
        if !listed_volume(&mount) {
            continue;
        }
        let bsize = u64::from(fs.f_bsize);
        let total = fs.f_blocks.saturating_mul(bsize);
        if total <= MIN_BYTES {
            continue;
        }
        // `.NET` `DriveInfo.TotalFreeSpace` uses `f_bfree * f_bsize` on Unix
        let free = fs.f_bfree.saturating_mul(bsize).min(total);
        // APFS volume groups share the same container capacity & free space -> deduplicate by (Total, Free >> 30)
        if !seen.insert((total, free >> 30)) {
            continue;
        }
        let used = total.saturating_sub(free);
        disks.push(DiskInfo {
            name: disk_label(&mount),
            used_gb: (used as f64 / GIB).round(),
            total_gb: (total as f64 / GIB).round(),
        });
        if disks.len() >= MAX_DISKS {
            break;
        }
    }

    disks
}
