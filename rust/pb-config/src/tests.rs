use super::*;

#[test]
fn strip_jsonc_handles_comments_and_trailing_commas() {
    let src = r#"{
        // comment
        "a": "http://example.com//keep", /* block */
        "b": [1, 2,],
    }"#;
    let cleaned = jsonc::strip_jsonc(src);
    let v: Value = serde_json::from_str(&cleaned).expect("valid json");
    assert_eq!(v["a"], "http://example.com//keep");
    assert_eq!(v["b"][1], 2);
}

#[test]
fn endpoint_blocks_port_6000() {
    let err = endpoint::save_error(r#"{"port": 6000}"#, &[8765]).expect("should reject 6000");
    assert_eq!(
        err,
        "The local port must be between 1024 and 65535, and not one browsers refuse to open (such as 6000)"
    );
    assert!(endpoint::save_error(r#"{"port": 8765}"#, &[8765]).is_none());
}

#[test]
fn fixture_settings_matches_recorded_shape() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../record-fixture/config.json");
    let tmp_dir = if !fixture.exists() {
        let d = std::env::temp_dir().join(format!("pb-cfg-fixture-{}", new_token()));
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join("config.json"),
            r#"{"deviceSerial":"fixture-none","lan":{"token":"secret-tok"}}"#,
        )
        .unwrap();
        Some(d)
    } else {
        None
    };
    let cfg_path = tmp_dir
        .as_ref()
        .map(|d| d.join("config.json"))
        .unwrap_or(fixture);
    let store = ConfigStore::new(cfg_path);
    let (json_str, ver) = store.get_settings_json(false);
    assert!(ver > 600_000_000_000_000_000);
    let parsed: Value = serde_json::from_str(&json_str).expect("valid settings json");
    assert_eq!(parsed["deviceSerial"], "fixture-none");
    assert!(parsed["lan"].get("token").is_none());
    assert_eq!(parsed["mqtt"]["passwordSet"], false);
    assert_eq!(parsed["pages"][0]["id"], "home");
    assert_eq!(parsed["pages"][0]["widgets"][2]["id"], "stat");
    assert_eq!(parsed["pages"][0]["widgets"][3]["id"], "stat-2");

    // The Rust distribution has a different default release repository.
    let recorded_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../app-cases/http/api-settings-get.body");
    if tmp_dir.is_none() && recorded_path.exists() {
        let recorded = fs::read_to_string(recorded_path).expect("read recorded settings body");
        assert_eq!(parsed["updates"]["repo"], paths::UPDATE_REPO);
        assert_eq!(
            json_str,
            recorded.replace(
                r#""ersinkoc/phonebox""#,
                &format!(r#""{}""#, paths::UPDATE_REPO)
            )
        );
    }
    if let Some(d) = tmp_dir {
        let _ = fs::remove_dir_all(d);
    }
}

#[test]
fn invalid_json_error_matches_dotnet_system_text_json() {
    let src = "{not valid json";
    let err = serde_json::from_str::<Value>(src).unwrap_err();
    let msg = format!(
        "Invalid JSON: {}",
        jsonc::format_dotnet_json_error(src, &err)
    );
    let body = json!({ "error": msg }).to_string();
    assert_eq!(
        body,
        r#"{"error":"Invalid JSON: 'n' is an invalid start of a property name. Expected a '\"'. Path: $ | LineNumber: 0 | BytePositionInLine: 1."}"#
    );
    let recorded_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../app-cases/http/api-settings-put-invalid-json.body");
    if recorded_path.exists() {
        let recorded = fs::read_to_string(recorded_path).expect("read recorded invalid json body");
        assert_eq!(body, recorded);
    }

    // Multi-line invalid value start
    let src2 = "{\n  \"a\": @\n}";
    let err2 = serde_json::from_str::<Value>(src2).unwrap_err();
    assert_eq!(
        jsonc::format_dotnet_json_error(src2, &err2),
        "'@' is an invalid start of a value. Path: $ | LineNumber: 1 | BytePositionInLine: 7."
    );
}

#[test]
fn rwlock_cache_change_hooks_and_post_save_cache_population() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let tmp = std::env::temp_dir().join(format!(
        "pb-cfg-p3a-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&tmp).expect("mkdir");
    let path = tmp.join("config.json");
    fs::write(&path, r#"{"port":8787}"#).expect("seed");

    let store = Arc::new(ConfigStore::new(path.clone()));
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_c = Arc::clone(&hits);
    let hook: Arc<ChangeHook> = Arc::new(move || {
        hits_c.fetch_add(1, Ordering::SeqCst);
    });
    store.add_change_hook(Arc::downgrade(&hook));

    let (cfg0, ver0) = store.get_cached();
    assert_eq!(cfg0.get("port").and_then(Value::as_u64), Some(8787));
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Concurrent RwLock cache hits return the same Arc pointer
    let (cfg0_b, ver0_b) = store.get_cached();
    assert_eq!(ver0, ver0_b);
    assert!(Arc::ptr_eq(&cfg0, &cfg0_b));

    // save_settings populates cache in place and notifies hooks
    let seq_before = store.change_seq();
    let new_ver = store
        .save_settings(r#"{"port":8790}"#, Some(ver0), &[8787])
        .expect("save_settings succeeds");
    assert!(store.change_seq() > seq_before);
    assert!(hits.load(Ordering::SeqCst) >= 1);

    let (cfg1, ver1) = store.get_cached();
    assert_eq!(ver1, new_ver);
    assert_eq!(cfg1.get("port").and_then(Value::as_u64), Some(8790));

    // touch bumps version and notifies hooks
    let hits_before_touch = hits.load(Ordering::SeqCst);
    let _ = store.touch();
    assert!(hits.load(Ordering::SeqCst) > hits_before_touch);

    // Dropped weak hook is pruned cleanly
    drop(hook);
    let hits_after_drop = hits.load(Ordering::SeqCst);
    store.notify_changed();
    assert_eq!(hits.load(Ordering::SeqCst), hits_after_drop);

    let _ = fs::remove_dir_all(&tmp);
}
