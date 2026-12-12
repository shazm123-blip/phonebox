//! Wi-Fi QR pairing (`PairingCodes`) and Wake-on-LAN (`WakeOnLan`).

pub mod pairing;
pub mod wol;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_code_lifecycle_and_link_format() {
        let codes = pairing::PairingCodes::new();
        let (code, exp, attempt) = codes.start(1_000).expect("start pairing");
        assert_eq!(code.len(), 22);
        assert_eq!(exp, 1_000 + pairing::LIFETIME_MS);
        assert_eq!(attempt, 1);

        // Wrong code fails, valid code works once only
        assert!(!codes.claim(Some("wrong"), 2_000));
        assert!(codes.claim(Some(&code), 2_000));
        assert_eq!(codes.claims(), 1);
        assert!(!codes.claim(Some(&code), 2_500));

        // Link uses `#` fragment and `%20` (never `+`)
        let fp = "abcdef1234567890".repeat(4);
        let url = pairing::link("My Mac", &fp, 8766, &["192.168.0.7".into()], &code);
        assert!(url.starts_with("https://ersinkoc.github.io/phonebox/pair/#v=1&pc=My%20Mac&fp="));
        assert!(!url.contains('+'));
        assert_eq!(pairing::check_code(&fp), "ABCD EF12");

        // QR SVG starts with `<svg`, has xmlns & viewBox, no `<?xml` prolog
        let svg = pairing::qr_svg(&url).expect("qr svg");
        assert!(svg.starts_with("<svg "));
        assert!(svg.contains(r#"xmlns="http://www.w3.org/2000/svg""#));
        assert!(svg.contains("viewBox="));
        assert!(!svg.contains("<?xml"));
    }

    #[test]
    fn wol_mac_parsing_and_packet_format() {
        let mac = wol::try_parse_mac(Some("aa:bb:cc:dd:ee:ff")).expect("parse colon mac");
        assert_eq!(wol::format_mac(mac), "AA:BB:CC:DD:EE:FF");
        assert_eq!(wol::try_parse_mac(Some("00:00:00:00:00:00")), None);
        assert_eq!(wol::try_parse_mac(Some("FF-FF-FF-FF-FF-FF")), None);

        let pkt = wol::build_packet(mac);
        assert_eq!(pkt.len(), 102);
        assert_eq!(&pkt[..6], &[0xFF; 6]);
        assert_eq!(&pkt[6..12], &mac);
        assert_eq!(&pkt[96..102], &mac);

        assert!(wol::is_vpn_or_container_adapter("utun4"));
        assert!(wol::is_vpn_or_container_adapter("Tailscale"));
        assert!(!wol::is_vpn_or_container_adapter("en0"));
    }
}
