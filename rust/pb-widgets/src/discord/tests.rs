use super::*;

#[test]
fn encodes_ipc_frames_and_validates_discord_ids_and_favorites() {
    let frame = encode_ipc_frame(0, r#"{"v":1}"#);
    assert_eq!(&frame[0..4], &0i32.to_le_bytes());
    assert_eq!(&frame[4..8], &7i32.to_le_bytes());
    assert_eq!(&frame[8..], br#"{"v":1}"#);

    assert!(is_discord_id("123456789012345678"));
    assert!(!is_discord_id("abc"));
    assert!(is_discord_hash("a_1234abcd"));
    assert!(!is_discord_hash("../bad"));
    assert_eq!(
        extract_guild_icon_hash(Some(
            "https://cdn.discordapp.com/icons/12345/a_deadbeef99.webp?size=128"
        ))
        .as_deref(),
        Some("a_deadbeef99")
    );
    assert_eq!(sanitize_sound_name("  Air\nHorn  "), "Air Horn");
}

#[tokio::test]
async fn split_ipc_frame_counts_utf8_bytes_and_keeps_next_header() {
    let (mut tx, mut rx) = UnixStream::pair().unwrap();
    let frame = encode_ipc_frame(1, r#"{"name":"音频"}"#);
    tx.write_all(&frame[..5]).await.unwrap();
    let writer = tokio::spawn(async move {
        tx.write_all(&frame[5..]).await.unwrap();
        tx.write_all(&encode_ipc_frame(2, "{}")).await.unwrap();
    });
    assert_eq!(
        read_ipc_frame(&mut rx).await.unwrap(),
        (1, json!({"name":"音频"}))
    );
    assert_eq!(read_ipc_frame(&mut rx).await.unwrap(), (2, json!({})));
    writer.await.unwrap();
}
