use super::*;
use axum::response::{IntoResponse, Sse};
use tokio_stream::StreamExt;

fn event(s: &str) -> Event {
    Event::default().data(s)
}

#[test]
fn cache_isolates_platform_cursor_config_and_first_sample() {
    let cache = StateFrames::default();
    let key = Key {
        cursor: 1,
        config: 1,
        sample: 0,
        push: 1,
    };
    let hit = |android, k| cache.get(android, k, || (event("fresh"), false)).2;
    assert!(!hit(true, key));
    assert!(hit(true, key));
    assert!(!hit(false, key));
    assert!(hit(true, key));
    cache.notify_waiters();
    assert!(!hit(true, key));
    assert!(!hit(false, key));
    for change in [
        Key { cursor: 2, ..key },
        Key { config: 2, ..key },
        Key { sample: 2, ..key },
        Key { push: 2, ..key },
    ] {
        assert!(!hit(true, change));
        assert!(!hit(true, key));
    }
    cache.platforms[1].lock().unwrap().as_mut().unwrap().at -= SHARE_WINDOW;
    assert!(!hit(true, key));
}

#[tokio::test]
async fn slow_reader_keeps_latest_without_crossing_commands() {
    let (mut tx, rx) = channel();
    for _ in 0..1000 {
        tx.latest(Kind::State, event("old")).await.unwrap();
        tx.latest(Kind::Spectrum, event("obsolete")).await.unwrap();
    }
    tx.latest(Kind::State, event("before")).await.unwrap();
    tx.latest(Kind::Spectrum, event("bars")).await.unwrap();
    tx.command(Arc::new("cmd1".to_owned())).await.unwrap();
    tx.latest(Kind::State, event("after")).await.unwrap();
    tx.send(Ok(event("cmd2"))).await.unwrap();
    assert_eq!(tx.stats.peak, 5);
    assert_eq!(tx.stats.merged, 2000);
    drop(tx);
    let frames = tokio_stream::wrappers::ReceiverStream::new(rx).map(Slot::take);
    let body = Sse::new(frames).into_response().into_body();
    let bytes = axum::body::to_bytes(body, 4096).await.unwrap();
    let actual = std::str::from_utf8(&bytes)
        .unwrap()
        .lines()
        .filter_map(|s| s.strip_prefix("data: "))
        .collect::<Vec<_>>();
    assert_eq!(actual, ["before", "bars", "cmd1", "after", "cmd2"]);
}

#[tokio::test]
async fn full_queue_backpressures_without_discarding_commands() {
    let (mut tx, mut rx) = channel();
    let task = tokio::spawn(async move {
        for n in 0..256 {
            tx.send(Ok(event(&n.to_string()))).await.unwrap();
        }
        tx.stats.peak
    });
    tokio::task::yield_now().await;
    assert_eq!(rx.len(), CAPACITY);
    assert!(!task.is_finished());
    let mut items = Vec::new();
    while let Some(item) = rx.recv().await {
        items.push(item.take());
    }
    assert_eq!(task.await.unwrap(), CAPACITY);
    let body = Sse::new(tokio_stream::iter(items))
        .into_response()
        .into_body();
    let data = axum::body::to_bytes(body, 8192).await.unwrap();
    let expected = (0..256)
        .map(|i| format!("data: {i}\n\n"))
        .collect::<String>();
    assert_eq!(&data[..], expected.as_bytes());
}

#[tokio::test]
async fn get_json_and_latest_json_share_arc_and_overwrite_slow_readers() {
    let cache = StateFrames::default();
    let key = Key {
        cursor: 5,
        config: 10,
        sample: 20,
        push: 30,
    };
    let (a, w1, shared1) = cache.get_json(false, key, || ("{\"v\":1}".to_string(), false));
    let (b, w2, shared2) = cache.get_json(false, key, || ("{\"v\":2}".to_string(), true));
    assert!(!shared1 && shared2);
    assert!(!w1 && !w2);
    assert!(Arc::ptr_eq(&a, &b));

    let (c, _, shared3) = cache.get_json(true, key, || ("{\"v\":3}".to_string(), false));
    assert!(!shared3);
    assert!(!Arc::ptr_eq(&a, &c));

    // Overwriting latest_json frames must merge without allocating intermediate Event or crossing commands
    let (mut tx, rx) = channel();
    for i in 0..500 {
        tx.latest_json(Kind::State, "state", Arc::new(format!("{{\"i\":{i}}}")))
            .await
            .unwrap();
    }
    tx.latest_json(Kind::State, "state", Arc::new("{\"i\":999}".to_string()))
        .await
        .unwrap();
    tx.command(Arc::new("{\"cmd\":1}".to_string()))
        .await
        .unwrap();
    tx.latest_json(Kind::Work, "work", Arc::new("{\"w\":1}".to_string()))
        .await
        .unwrap();
    assert_eq!(tx.stats.merged, 500);
    drop(tx);
    let frames = tokio_stream::wrappers::ReceiverStream::new(rx).map(Slot::take);
    let body = Sse::new(frames).into_response().into_body();
    let bytes = axum::body::to_bytes(body, 4096).await.unwrap();
    let actual = std::str::from_utf8(&bytes)
        .unwrap()
        .lines()
        .filter_map(|s| s.strip_prefix("data: "))
        .collect::<Vec<_>>();
    assert_eq!(actual, ["{\"i\":999}", "{\"cmd\":1}", "{\"w\":1}"]);
}

#[tokio::test]
async fn work_frame_cache_shares_arc_and_invalidates_on_cfg_ver_change() {
    let dir = std::env::temp_dir().join(format!("pb-wf-{}", pb_config::new_token()));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.json");
    std::fs::write(&cfg_path, r#"{"workBuddy":{"sessions":false}}"#).unwrap();
    let cfg = Arc::new(pb_config::ConfigStore::new(cfg_path));
    let sessions = pb_ai::sessions::SessionMonitor::new(cfg.clone());
    let cache = StateFrames::default();

    let (_, v1) = cfg.get_cached();
    let f1 = cache.work_frame(v1, &sessions).await.unwrap();
    let f2 = cache.work_frame(v1, &sessions).await.unwrap();
    assert!(Arc::ptr_eq(&f1, &f2));
    assert!(f1.contains(r#""sessions":false"#));

    // Privacy switch change MUST invalidate cached work frame immediately even within TTL
    cfg.save_settings(r#"{"workBuddy":{"sessions":true}}"#, None, &[8765])
        .unwrap();
    let (_, v2) = cfg.get_cached();
    assert_ne!(v1, v2);
    let f3 = cache.work_frame(v2, &sessions).await.unwrap();
    assert!(!Arc::ptr_eq(&f1, &f3));
    assert!(f3.contains(r#""sessions":true"#));
    let _ = std::fs::remove_dir_all(dir);
}
