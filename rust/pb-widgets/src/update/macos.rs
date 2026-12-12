//! macOS bundle verification, staging and rollback.
use super::*;

pub(super) fn update_macos_bundle_sync(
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

pub(super) fn swap_bundle(bundle: &Path, staging: &Path, backup: &Path) -> Result<(), String> {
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
