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
