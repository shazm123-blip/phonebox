//! PhoneBox TLS certificates, LAN/USB auth rules, and macOS network address discovery.

pub mod cert;
pub mod lan;
pub mod usb;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_signed_cert_pfx_roundtrip_and_rustls_config() {
        let generated = cert::generate_self_signed("test-mac").expect("generate cert");
        assert_eq!(generated.fingerprint.len(), 64);
        assert!(
            generated
                .fingerprint
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );

        let pfx = cert::export_pfx_bytes(&generated).expect("export pfx");
        let reloaded = cert::load_pfx_bytes(&pfx).expect("reload pfx");
        assert_eq!(reloaded.fingerprint, generated.fingerprint);
        assert_eq!(reloaded.cert_der, generated.cert_der);

        let srv_cfg = reloaded.server_config().expect("build rustls ServerConfig");
        assert_eq!(srv_cfg.alpn_protocols, vec![b"http/1.1".to_vec()]);
    }

    #[test]
    fn lan_address_merge_preserves_tailscale_slot() {
        let lan_ips: Vec<String> = (1..=9).map(|i| format!("192.168.1.{i}")).collect();
        let ts = vec!["100.80.1.2".to_string()];
        let merged = lan::merge_addresses(&lan_ips, &ts, &["10.0.0.5".to_string()]);
        assert_eq!(merged.len(), lan::MAX_HOSTS);
        assert_eq!(merged[0], "10.0.0.5");
        assert_eq!(merged[7], "100.80.1.2");
    }

    #[test]
    fn lan_auth_enforces_shared_key_guard_and_tiers() {
        let cfg = lan::LanAuthConfig {
            enabled: true,
            token: "phone-key".to_string(),
            webhook_token: "hook-key".to_string(),
        };
        assert_eq!(
            lan::authorize_request(
                &cfg,
                "GET",
                "/api/state",
                "",
                Some("Bearer phone-key"),
                None
            ),
            lan::LanAccess::Phone
        );
        assert_eq!(
            lan::authorize_request(&cfg, "POST", "/api/notify", "", None, Some("hook-key")),
            lan::LanAccess::Webhook
        );
        assert_eq!(
            lan::authorize_request(&cfg, "POST", "/api/pair/claim", "", None, None),
            lan::LanAccess::PairingClaim
        );
        assert_eq!(
            lan::authorize_request(
                &cfg,
                "GET",
                "/api/settings",
                "",
                Some("Bearer phone-key"),
                None
            ),
            lan::LanAccess::Denied
        );
        // Shared key demotes token to webhook-only
        let shared = lan::LanAuthConfig {
            enabled: true,
            token: "same".to_string(),
            webhook_token: "same".to_string(),
        };
        assert_eq!(
            lan::authorize_request(&shared, "GET", "/api/state", "", Some("Bearer same"), None),
            lan::LanAccess::Denied
        );
        assert_eq!(
            lan::authorize_request(
                &shared,
                "POST",
                "/api/notify",
                "",
                Some("Bearer same"),
                None
            ),
            lan::LanAccess::Webhook
        );

        // Copilot webhook bridge & history exclusion + Pet sprites LAN ACL
        assert_eq!(
            lan::authorize_request(
                &cfg,
                "POST",
                "/api/hooks/copilot/permission",
                "",
                Some("Bearer hook-key"),
                None
            ),
            lan::LanAccess::Webhook
        );
        assert_eq!(
            lan::authorize_request(
                &cfg,
                "GET",
                "/api/hooks/copilot/permission/11111111-1111-1111-1111-111111111111",
                "",
                None,
                Some("hook-key")
            ),
            lan::LanAccess::Webhook
        );
        assert_eq!(
            lan::authorize_request(
                &cfg,
                "GET",
                "/api/hooks/copilot/permission/history",
                "",
                Some("Bearer hook-key"),
                None
            ),
            lan::LanAccess::Denied
        );
        assert_eq!(
            lan::authorize_request(
                &cfg,
                "GET",
                "/api/hooks/copilot/permission/history",
                "",
                Some("Bearer phone-key"),
                None
            ),
            lan::LanAccess::Denied
        );
        assert_eq!(
            lan::authorize_request(&cfg, "GET", "/api/pets", "", Some("Bearer phone-key"), None),
            lan::LanAccess::Denied
        );
        assert_eq!(
            lan::authorize_request(
                &cfg,
                "GET",
                "/api/pets/cat",
                "",
                Some("Bearer phone-key"),
                None
            ),
            lan::LanAccess::Phone
        );
        assert_eq!(
            lan::authorize_request(
                &cfg,
                "GET",
                "/api/pets/cat/idle_0.png",
                "",
                Some("Bearer phone-key"),
                None
            ),
            lan::LanAccess::Phone
        );
        assert_eq!(
            lan::authorize_request(
                &cfg,
                "GET",
                "/api/pets/cat/idle_0.png",
                "",
                Some("Bearer hook-key"),
                None
            ),
            lan::LanAccess::Denied
        );
        for local_only in [
            "/api/hooks/claude/stop",
            "/api/hooks/claude/activity",
            "/api/hooks/workbuddy/elicitation",
            "/api/pet/hook",
            "/api/adb/wifi/pair",
            "/api/adb/wifi/connect",
            "/api/phone/open",
            "/api/phone-mic",
            "/api/phone-mic/mute",
            "/api/phone-mic/setup",
        ] {
            assert_eq!(
                lan::authorize_request(
                    &cfg,
                    "POST",
                    local_only,
                    "",
                    Some("Bearer phone-key"),
                    None
                ),
                lan::LanAccess::Denied,
                "must block over LAN: {local_only}"
            );
        }
    }

    #[test]
    fn usb_auth_distinguishes_401_vs_403_and_parsers() {
        let link = usb::UsbLink::new(18765, "a".repeat(64));
        link.set_key("SERIAL1", "my-usb-secret-key-1234567890123456");

        // Unknown key -> 401 Unauthorized + sets TakeUnknownKey
        assert_eq!(
            link.authorize("GET", "/api/state", "", Some("Bearer wrong")),
            usb::UsbAccess::Unauthorized
        );
        assert!(link.take_unknown_key());
        assert!(!link.take_unknown_key());

        // Non-empty Origin -> 403 Forbidden
        assert_eq!(
            link.authorize(
                "GET",
                "/api/state",
                "https://evil.example",
                Some("Bearer my-usb-secret-key-1234567890123456")
            ),
            usb::UsbAccess::Forbidden
        );

        // Allowed USB-only paths (/api/pair, /api/proxy)
        assert_eq!(
            link.authorize(
                "GET",
                "/api/pair",
                "",
                Some("Bearer my-usb-secret-key-1234567890123456")
            ),
            usb::UsbAccess::Allowed
        );
        assert_eq!(
            link.authorize(
                "GET",
                "/api/settings",
                "",
                Some("Bearer my-usb-secret-key-1234567890123456")
            ),
            usb::UsbAccess::Forbidden
        );

        assert_eq!(
            usb::parse_key("Row: 0 key=AbCdEfGhIjKlMnOpQrStUvWxYz0123456789\n"),
            Some("AbCdEfGhIjKlMnOpQrStUvWxYz0123456789".to_string())
        );
        assert_eq!(
            usb::parse_version_name("    versionName=0.11.0\n"),
            Some("0.11.0".to_string())
        );
    }
}
