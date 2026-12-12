//! Native ADB smart-socket (`127.0.0.1:5037`) tracker and macOS `usbmuxd` iOS USB bridge.

pub mod adb;
pub mod ios_usb;
pub mod wifi_adb;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adb_framing_and_device_parsing() {
        assert_eq!(
            adb::encode_request("host:track-devices"),
            b"0012host:track-devices"
        );
        let (devs, unauth) = adb::parse_devices_payload(
            "SERIAL1\tdevice\n192.168.1.5:5555\tunauthorized\nBAD\toffline\n",
        );
        assert_eq!(devs, vec!["SERIAL1"]);
        assert_eq!(unauth, vec!["192.168.1.5:5555"]);
    }

    #[test]
    fn usbmuxd_port_swap_plist_and_hmac() {
        // htons(8765): 8765 = 0x223D -> swapped = 0x3D22 = 15650
        assert_eq!(ios_usb::SWAPPED_PHONE_PORT, 15650);
        assert!(ios_usb::connect_plist(7).contains("<integer>15650</integer>"));

        let xml = r#"<plist version="1.0"><dict><key>DeviceList</key><array>
            <dict><key>DeviceID</key><integer>3</integer><key>Properties</key><dict><key>ConnectionType</key><string>Network</string></dict></dict>
            <dict><key>DeviceID</key><integer>2</integer><key>Properties</key><dict></dict></dict>
            <dict><key>DeviceID</key><integer>1</integer><key>Properties</key><dict><key>ConnectionType</key><string>USB</string></dict></dict>
        </array></dict></plist>"#;
        // USB devices first (1), then untyped fallback (2), Network (3) skipped
        assert_eq!(ios_usb::parse_usb_devices(xml), vec![1, 2]);

        let ok_reply = r#"<plist><dict><key>MessageType</key><string>Result</string><key>Number</key><integer>0</integer></dict></plist>"#;
        assert!(ios_usb::connect_succeeded(8, ok_reply.as_bytes()));
        assert!(ios_usb::connect_succeeded(1, &0u32.to_le_bytes()));
        assert!(!ios_usb::connect_succeeded(1, &3u32.to_le_bytes()));

        let nonce = "a".repeat(64);
        let parsed = ios_usb::parse_challenge(&format!("PhoneBox-USB 1 {}", nonce.to_uppercase()))
            .expect("valid challenge");
        assert_eq!(parsed, nonce);
        let mac = ios_usb::compute_auth("secret-token", &parsed);
        assert_eq!(mac.len(), 64);
        assert!(
            mac.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
    }

    #[tokio::test]
    async fn unbuffered_line_reader_preserves_following_tls_bytes() {
        let mut input: &[u8] = b"GO\n\x16\x03\x01TLS";
        let line = ios_usb::read_line_unbuffered(&mut input, 16).await;
        assert_eq!(line.as_deref(), Some("GO"));
        assert_eq!(input, b"\x16\x03\x01TLS");
    }
}
