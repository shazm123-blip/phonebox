use super::*;
use tokio::net::TcpListener;

#[test]
fn matches_mqtt_topics_extracts_feed_values_and_clamps_sliders() {
    assert!(mqtt_topic_matches("home/office/temp", "home/+/temp"));
    assert!(mqtt_topic_matches("home/office/desk/temp", "home/#"));
    assert!(!mqtt_topic_matches("$SYS/broker/load", "#"));
    assert!(!mqtt_topic_matches("$SYS/broker/load", "+/broker/load"));
    assert!(mqtt_topic_matches("$SYS/broker/load", "$SYS/+/load"));

    let sub_field = MqttSubscription {
        topic: "sensors/#".into(),
        key: "temp".into(),
        field: Some("readings.0.c".into()),
        unit: Some("°C".into()),
    };
    let v = extract_feed_value(&sub_field, br#"{"readings":[{"c":23.5}]}"#).unwrap();
    assert_eq!(v, json!({"value": 23.5, "unit": "°C"}));

    let sub_raw = MqttSubscription {
        topic: "flag".into(),
        key: "flag".into(),
        field: None,
        unit: Some("u".into()),
    };
    // Booleans are NOT wrapped with unit
    assert_eq!(extract_feed_value(&sub_raw, b"true"), Some(json!(true)));
    assert_eq!(extract_feed_value(&sub_raw, b"   "), None);

    let r = ShortcutRange {
        min: 0.0,
        max: 100.0,
        step: 5.0,
    };
    assert_eq!(clamp_slider_value(&r, "37").as_deref(), Some("35"));
    assert_eq!(clamp_slider_value(&r, "999").as_deref(), Some("100"));
    assert_eq!(clamp_slider_value(&r, "1e5"), None);
}

#[tokio::test]
async fn live_mock_mqtt_broker_handles_connect_subscribe_ingest_and_qos1_action() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let received_pub = Arc::new(Mutex::new(None::<(String, String)>));
    let rec_clone = Arc::clone(&received_pub);

    let broker = tokio::spawn(async move {
        let (sock, _) = listener.accept().await.unwrap();
        let mut tr = Transport::Raw(Box::new(sock));
        // 1) Expect CONNECT
        let conn = read_mqtt_packet(&mut tr).await.unwrap();
        assert_eq!(conn.header >> 4, 1);
        // Send CONNACK (accepted)
        tr.write_all_flush(&[0x20, 0x02, 0x00, 0x00]).await.unwrap();
        // 2) Expect SUBSCRIBE
        let sub = read_mqtt_packet(&mut tr).await.unwrap();
        assert_eq!(sub.header >> 4, 8);
        let pid = u16::from_be_bytes([sub.body[0], sub.body[1]]);
        tr.write_all_flush(&[0x90, 0x03, (pid >> 8) as u8, pid as u8, 0x00])
            .await
            .unwrap();
        // 3) Push an incoming PUBLISH QoS 0 to the client
        let push_pkt = build_publish_packet("lab/temp", br#"{"c":24.2}"#, 0, false, None);
        tr.write_all_flush(&push_pkt).await.unwrap();
        // 4) Expect outgoing QoS 1 PUBLISH from client action
        let pub_pkt = read_mqtt_packet(&mut tr).await.unwrap();
        assert_eq!(pub_pkt.header >> 4, 3);
        let (t, payload, qos, pub_pid) = parse_publish_packet(&pub_pkt).unwrap();
        assert_eq!(qos, 1);
        *rec_clone.lock().unwrap() = Some((t, String::from_utf8(payload).unwrap()));
        tr.write_all_flush(&build_ack_packet(0x40, pub_pid.unwrap()))
            .await
            .unwrap();
        // Keep socket open briefly until test finishes
        tokio::time::sleep(Duration::from_millis(200)).await;
    });

    let dir = std::env::temp_dir().join(format!("pb-mqtt-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.json");
    let data_path = dir.join("data.json");
    fs::write(
        &cfg_path,
        json!({
            "mqtt": {
                "enabled": true,
                "host": "127.0.0.1",
                "port": port,
                "subscriptions": [{"topic": "lab/temp", "key": "lab.temp", "field": "c", "unit": "°C"}],
                "actions": [{"id": "fan", "name": "Fan", "kind": "slider", "topic": "lab/fan/set", "payload": "{\"pct\":{value}}", "range": {"min": 0, "max": 100, "step": 10}, "qos": 1}]
            },
            "pages": [{
                "id": "p1",
                "enabled": true,
                "widgets": [{"id": "w1", "type": "mqtt", "options": {"control": true, "actions": "fan"}}]
            }]
        })
        .to_string(),
    )
    .unwrap();

    let store = Arc::new(ConfigStore::new(cfg_path));
    let push = PushStore::new(data_path);
    let svc = Arc::new(MqttService::new(store, push.clone()));
    let (tx, rx) = watch::channel(false);
    svc.spawn(rx);

    // Wait for connection & feed ingestion
    for _ in 0..40 {
        if svc.status().state == "connected" && push.get("lab.temp").is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(svc.status().state, "connected");
    let item = push.get("lab.temp").expect("ingested mqtt temp");
    assert_eq!(item.data, json!({"value": 24.2, "unit": "°C"}));

    // Fire QoS 1 slider action
    svc.run_action("fan", None, Some("p1/w1"), Some("64"))
        .await
        .expect("mqtt slider action");
    assert_eq!(
        *received_pub.lock().unwrap(),
        Some(("lab/fan/set".to_string(), "{\"pct\":60}".to_string()))
    );

    let _ = tx.send(true);
    let _ = broker.await;
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn partial_publish_preserves_bytes_and_next_packet() {
    let payload = vec![42; 256];
    let packet = build_publish_packet("desk/level", &payload, 1, false, Some(17));
    for split in 0..packet.len() {
        let mut bytes = packet[..split].to_vec();
        assert!(try_parse_mqtt_packet(&mut bytes).unwrap().is_none());
        assert_eq!(bytes, packet[..split]);
        bytes.extend_from_slice(&packet[split..]);
        bytes.extend_from_slice(&[0xd0, 0]);
        let raw = try_parse_mqtt_packet(&mut bytes).unwrap().unwrap();
        let (topic, data, qos, id) = parse_publish_packet(&raw).unwrap();
        assert_eq!(
            (topic.as_str(), data.as_slice(), qos, id),
            ("desk/level", payload.as_slice(), 1, Some(17))
        );
        assert_eq!(bytes, [0xd0, 0]);
    }
}
