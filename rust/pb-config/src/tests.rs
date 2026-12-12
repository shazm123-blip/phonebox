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
