use super::*;

#[test]
fn encodes_osc_packets_and_validates_console_profiles() {
    let pkt = encode_osc_float("/master/vol", 0.5).unwrap();
    assert_eq!(&pkt[..12], b"/master/vol\0");
    assert_eq!(&pkt[12..16], b",f\0\0");
    assert_eq!(f32::from_be_bytes(pkt[16..20].try_into().unwrap()), 0.5);
    assert!(encode_osc_float("no-leading-slash", 1.0).is_err());

    let bad_cfg: Map<String, Value> = serde_json::from_value(json!({
        "console": {
            "profiles": [{ "label": "Photoshop", "apps": "" }]
        }
    }))
    .unwrap();
    assert!(
        validate_console_settings(&bad_cfg)
            .unwrap()
            .contains("has no app")
    );

    let good_cfg: Map<String, Value> = serde_json::from_value(json!({
        "console": {
            "profiles": [{
                "label": "Photoshop",
                "apps": "photoshop",
                "keys": [{ "label": "Undo", "keys": "ctrl+z" }],
                "dialLeft": "ctrl+minus"
            }]
        }
    }))
    .unwrap();
    assert_eq!(validate_console_settings(&good_cfg), None);

    let svg = monogram_svg("Jazz FM");
    assert_eq!(svg.content_type, "image/svg+xml");
    assert!(String::from_utf8_lossy(&svg.data).contains(">JF<"));
}
