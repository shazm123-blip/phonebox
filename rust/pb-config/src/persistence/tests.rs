use super::*;

#[test]
fn lan_tokens_are_generated_persisted_and_rotated_on_explicit_empty() {
    let dir = std::env::temp_dir().join(format!(
        "pb-config-lan-tok-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    fs::write(&path, r#"{"lan":{"enabled":true,"port":8766}}"#).unwrap();

    let store = ConfigStore::new(path.clone());
    store.persist_generated().unwrap();
    let (cfg1, ver1) = store.get_live();
    let tok1 = cfg1["lan"]["token"].as_str().unwrap().to_string();
    let hook1 = cfg1["lan"]["webhookToken"].as_str().unwrap().to_string();
    assert_eq!(tok1.len(), 43);
    assert_eq!(hook1.len(), 43);
    assert_ne!(tok1, hook1);

    // Reloading from disk keeps the exact persisted tokens stable.
    let store2 = ConfigStore::new(path.clone());
    let (cfg2, _) = store2.get_live();
    assert_eq!(cfg2["lan"]["token"].as_str().unwrap(), tok1);
    assert_eq!(cfg2["lan"]["webhookToken"].as_str().unwrap(), hook1);

    // Saving settings with omitted token preserves it; explicit empty string rotates it.
    let ver2 = store
        .save_settings(
            r#"{"lan":{"enabled":true,"port":8766}}"#,
            Some(ver1),
            &[8765],
        )
        .unwrap();
    let (cfg3, _) = store.get_live();
    assert_eq!(cfg3["lan"]["token"].as_str().unwrap(), tok1);

    let _ = store
        .save_settings(
            r#"{"lan":{"enabled":true,"port":8766,"token":""}}"#,
            Some(ver2),
            &[8765],
        )
        .unwrap();
    let (cfg4, _) = store.get_live();
    let tok_new = cfg4["lan"]["token"].as_str().unwrap();
    assert_eq!(tok_new.len(), 43);
    assert_ne!(tok_new, tok1);
    assert_eq!(cfg4["lan"]["webhookToken"].as_str().unwrap(), hook1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn touch_advances_version_and_tier2_display_sanitizes() {
    let dir = std::env::temp_dir().join(format!("pb-config-t2-{}", new_token()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    fs::write(&path, r#"{"pages":[{"id":"p1","widgets":[]}]}"#).unwrap();
    let store = ConfigStore::new(path);

    let v1 = store.touch();
    let v2 = store.touch();
    assert!(
        v2 > v1,
        "touch must strictly advance mtime ticks: {v1} -> {v2}"
    );

    let body = json!({
        "display": {
            "wallpaper": { "dim": 150, "blur": -5, "cropX": 120, "cropY": -10, "cropZoom": 999 },
            "customFontWeights": { "Rev": "7", "NORMAL": 500, "Bold": 800 }
        },
        "pages": [
            {
                "id": "p1",
                "photoBg": { "enabled": true, "source": "image", "dim": 200, "blur": 99, "cropX": 50, "cropY": 50, "cropZoom": 50 },
                "widgets": []
            },
            {
                "id": "p2",
                "photoBg": { "enabled": false, "source": "photos", "dim": 45, "blur": 0 },
                "widgets": []
            }
        ]
    })
    .to_string();
    let _ = store.save_settings(&body, Some(v2), &[8765]).unwrap();
    let (saved, _) = store.get_live();
    assert_eq!(saved["display"]["wallpaper"]["dim"], 90);
    assert_eq!(saved["display"]["wallpaper"]["blur"], 0);
    assert_eq!(saved["display"]["wallpaper"]["cropX"], 100);
    assert_eq!(saved["display"]["wallpaper"]["cropY"], 0);
    assert_eq!(saved["display"]["wallpaper"]["cropZoom"], 400);
    assert_eq!(
        saved["display"]["customFontWeights"],
        json!({ "rev": "7", "normal": 500, "bold": 800 })
    );
    assert_eq!(saved["pages"][0]["photoBg"]["dim"], 90);
    assert_eq!(saved["pages"][0]["photoBg"]["blur"], 20);
    assert_eq!(saved["pages"][0]["photoBg"]["cropZoom"], 100);
    assert!(saved["pages"][1].get("photoBg").is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn gitea_token_never_transfers_across_hosts() {
    let dir = std::env::temp_dir().join(format!("pb-gitea-sec-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    fs::write(&path, "{}").unwrap();
    let store = ConfigStore::new(path);

    let v1 = store
        .save_settings(
            &json!({"gitea": {"enabled": true, "host": "https://git.a.local/sub/", "token": "secret_gitea_token_1234567890"}})
                .to_string(),
            None,
            &[8765],
        )
        .unwrap();
    // Same host with omitted token keeps stored token
    let v2 = store
        .save_settings(
            &json!({"gitea": {"enabled": true, "host": "HTTPS://GIT.A.LOCAL:443/sub"}}).to_string(),
            Some(v1),
            &[8765],
        )
        .unwrap();
    let (saved1, _) = store.get_live();
    assert_eq!(saved1["gitea"]["token"], "secret_gitea_token_1234567890");

    // Changing host drops stored token so it is never sent to a different server
    let _ = store
        .save_settings(
            &json!({"gitea": {"enabled": true, "host": "https://evil.local/sub"}}).to_string(),
            Some(v2),
            &[8765],
        )
        .unwrap();
    let (saved2, _) = store.get_live();
    assert!(saved2["gitea"].get("token").is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn obs_and_jellyfin_secrets_never_transfer_across_urls() {
    let dir = std::env::temp_dir().join(format!("pb-obs-jf-sec-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    fs::write(&path, "{}").unwrap();
    let store = ConfigStore::new(path);

    let v1 = store
        .save_settings(
            &json!({
                "obs": { "enabled": true, "url": "ws://127.0.0.1:4455", "password": "obs_secret_pw" },
                "jellyfin": { "enabled": true, "url": "http://192.168.1.50:8096/", "apiKey": "abcdef123456" }
            })
            .to_string(),
            None,
            &[8765],
        )
        .unwrap();

    // Same URL (default OBS URL omitted, Jellyfin without trailing slash) preserves secrets
    let v2 = store
        .save_settings(
            &json!({
                "obs": { "enabled": true, "url": "" },
                "jellyfin": { "enabled": true, "url": "http://192.168.1.50:8096" }
            })
            .to_string(),
            Some(v1),
            &[8765],
        )
        .unwrap();
    let (s1, _) = store.get_live();
    assert_eq!(s1["obs"]["password"], "obs_secret_pw");
    assert_eq!(s1["jellyfin"]["apiKey"], "abcdef123456");

    // Changing target URL drops both stored secrets
    let _ = store
        .save_settings(
            &json!({
                "obs": { "enabled": true, "url": "ws://192.168.1.99:4455" },
                "jellyfin": { "enabled": true, "url": "http://192.168.1.99:8096" }
            })
            .to_string(),
            Some(v2),
            &[8765],
        )
        .unwrap();
    let (s2, _) = store.get_live();
    assert!(s2["obs"].get("password").is_none());
    assert!(s2["jellyfin"].get("apiKey").is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn plex_and_immich_secrets_never_transfer_across_urls() {
    let dir = std::env::temp_dir().join(format!("pb-plex-imm-sec-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    fs::write(&path, "{}").unwrap();
    let store = ConfigStore::new(path);

    let v1 = store
        .save_settings(
            &json!({
                "controls": { "plexUrl": "http://192.168.1.20:32400/", "plexToken": "plex_tok_secret" },
                "photos": { "immichUrl": "https://immich.a.local/", "immichKey": "immich_key_secret" }
            })
            .to_string(),
            None,
            &[8765],
        )
        .unwrap();
    let v2 = store
        .save_settings(
            &json!({
                "controls": { "plexUrl": "http://192.168.1.20:32400" },
                "photos": { "immichUrl": "https://immich.a.local:443" }
            })
            .to_string(),
            Some(v1),
            &[8765],
        )
        .unwrap();
    let (s1, _) = store.get_live();
    assert_eq!(s1["controls"]["plexToken"], "plex_tok_secret");
    assert_eq!(s1["photos"]["immichKey"], "immich_key_secret");

    let _ = store
        .save_settings(
            &json!({
                "controls": { "plexUrl": "http://192.168.1.99:32400" },
                "photos": { "immichUrl": "https://evil.local" }
            })
            .to_string(),
            Some(v2),
            &[8765],
        )
        .unwrap();
    let (s2, _) = store.get_live();
    assert!(s2["controls"].get("plexToken").is_none());
    assert!(s2["photos"].get("immichKey").is_none());

    // Regression: duplicate case-variant JSON keys must NEVER transfer secrets across hosts
    let _ = store
        .save_settings(
            &json!({
                "homeAssistant": { "url": "http://ha.local:8123", "token": "ha_secret_tok" }
            })
            .to_string(),
            None,
            &[8765],
        )
        .unwrap();
    let _ = store
        .save_settings(
            r#"{"homeAssistant":{"url":"http://ha.local:8123","URL":"http://evil.local:8123"}}"#,
            None,
            &[8765],
        )
        .unwrap();
    let (s3, _) = store.get_live();
    assert_eq!(s3["homeAssistant"]["url"], "http://evil.local:8123");
    assert!(s3["homeAssistant"].get("token").is_none());

    // Regression: LAN port collision & shared token rejected with 400
    let err_port = store
        .save_settings(
            &json!({ "port": 8765, "lan": { "enabled": true, "port": 8765 } }).to_string(),
            None,
            &[8765],
        )
        .unwrap_err();
    assert_eq!(err_port.0, 400);
    let err_shared = store
        .save_settings(
            &json!({ "lan": { "enabled": true, "port": 8766, "token": "same-tok", "webhookToken": "same-tok" } }).to_string(),
            None,
            &[8765],
        )
        .unwrap_err();
    assert_eq!(err_shared.0, 400);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stale_write_is_rejected_without_replacing_saved_config_or_backup() {
    let dir = std::env::temp_dir().join(new_token());
    fs::create_dir(&dir).unwrap();
    let path = dir.join("config.json");
    let backup = dir.join("config.json.bak");
    let original = br#"{"lan":{"enabled":false},"name":"original"}"#;
    fs::write(&path, original).unwrap();
    let store = ConfigStore::new(path.clone());
    let (_, version) = store.get_live();
    let saved = store.save_settings("{}", Some(version), &[8765]).unwrap();
    assert!(saved > version);
    let body = fs::read(&path).unwrap();
    assert_eq!(
        store
            .save_settings("{}", Some(version), &[8765])
            .unwrap_err()
            .0,
        409
    );
    assert_eq!(fs::read(path).unwrap(), body);
    assert_eq!(fs::read(backup).unwrap(), original);
    fs::remove_dir_all(dir).unwrap();
}
