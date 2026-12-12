use super::macos::swap_bundle;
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

#[test]
fn successful_bundle_swap_leaves_only_the_new_bundle() {
    let dir = std::env::temp_dir().join(pb_config::new_token());
    let old = dir.join("PhoneBox.app");
    let new = dir.join("stage");
    let backup = dir.join("backup");
    fs::create_dir_all(&old).unwrap();
    fs::create_dir(&new).unwrap();
    fs::write(old.join("version"), "old").unwrap();
    fs::write(new.join("version"), "new").unwrap();
    swap_bundle(&old, &new, &backup).unwrap();
    assert_eq!(fs::read_to_string(old.join("version")).unwrap(), "new");
    assert!(!new.exists() && !backup.exists());
    fs::remove_dir_all(&dir).unwrap();
}
