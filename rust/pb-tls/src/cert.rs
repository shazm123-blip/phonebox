//! Self-signed ECDSA P-256 certificate generation, `.NET 10` `lan-cert.pfx` PKCS#12 interop,
//! SHA-256 DER pinning, and `rustls` TLS 1.2 + 1.3 `ServerConfig` construction.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use p12_keystore::{
    Certificate as P12Cert, KeyStore, KeyStoreEntry, Pkcs12Archive, PrivateKey, PrivateKeyChain,
};
use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair,
    KeyUsagePurpose, PKCS_ECDSA_P256_SHA256,
};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};

pub const CERT_FILENAME: &str = "lan-cert.pfx";

#[derive(Clone)]
pub struct AgentTlsCert {
    pub cert_der: Vec<u8>,
    pub key_pkcs8_der: Vec<u8>,
    /// 64-character lowercase hex SHA-256 of leaf X.509 DER (`Lan.Fingerprint`).
    pub fingerprint: String,
}

impl AgentTlsCert {
    pub fn from_der(cert_der: Vec<u8>, key_pkcs8_der: Vec<u8>) -> Self {
        let fingerprint = sha256_hex_lower(&cert_der);
        Self {
            cert_der,
            key_pkcs8_der,
            fingerprint,
        }
    }

    /// Builds a `rustls::ServerConfig` supporting TLS 1.2 + TLS 1.3 (Android 6+ compatible)
    /// with `http/1.1` ALPN (compatible with Android raw-SSLSocket `/api/trackpad` WebSockets).
    pub fn server_config(&self) -> Result<Arc<ServerConfig>, String> {
        #[expect(
            deprecated,
            reason = "ring keeps builds CMake-free on macOS and supports all TLS 1.2/1.3 P-256 suites required by PhoneBox Android/iOS"
        )]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cert_chain = vec![CertificateDer::from(self.cert_der.clone())];
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_pkcs8_der.clone()));
        let mut cfg = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("tls protocol versions: {e}"))?
            .with_no_client_auth()
            .with_single_cert(cert_chain, key)
            .map_err(|e| format!("tls single cert: {e}"))?;
        cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Arc::new(cfg))
    }
}

/// Exact port of `Lan.Fingerprint` (`Lan.cs:39`): lowercase 64-char hex `SHA256(leaf_DER)`.
pub fn sha256_hex_lower(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Generates a new ECDSA P-256 self-signed cert matching `Lan.cs:27-32`.
pub fn generate_self_signed(machine_name: &str) -> Result<AgentTlsCert, String> {
    let key_pair = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
        .map_err(|e| format!("generate P-256 keypair: {e}"))?;
    let mut params = CertificateParams::default();
    let mut dn = DistinguishedName::new();
    dn.push(
        DnType::CommonName,
        format!("PhoneBox agent ({machine_name})"),
    );
    params.distinguished_name = dn;
    params.is_ca = IsCa::ExplicitNoCa;
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let now = OffsetDateTime::now_utc();
    params.not_before = now - Duration::days(1);
    params.not_after = now + Duration::days(365 * 20 + 5);

    let cert = params
        .self_signed(&key_pair)
        .map_err(|e| format!("self-sign cert: {e}"))?;
    Ok(AgentTlsCert::from_der(
        cert.der().to_vec(),
        key_pair.serialize_der(),
    ))
}

/// Parses a PKCS#12 `.pfx` (including `.NET 10` `X509Certificate2.Export(Pfx)` with null/empty password).
///
/// Tries pure-Rust `p12-keystore` first (zero subprocesses). If `.NET`'s legacy 0-byte null-password
/// PBES1 MAC causes `p12-keystore` to fail, falls back once to `/usr/bin/openssl pkcs12` over stdin/stdout
/// (no key material ever touches disk) so existing paired Android/iOS phones retain certificate pin trust.
pub fn load_pfx_bytes(bytes: &[u8]) -> Result<AgentTlsCert, String> {
    if let Ok(archive) = Pkcs12Archive::from_pkcs12(bytes, "")
        && let Some(key) = archive.keys.first()
        && let Some(leaf) = archive
            .certs
            .iter()
            .find(|c| {
                matches!(
                    (&c.local_key_id, &key.local_key_id),
                    (Some(ck), Some(kk)) if ck.as_slice() == kk.as_ref()
                )
            })
            .or_else(|| archive.certs.first())
    {
        return Ok(AgentTlsCert::from_der(
            leaf.cert.as_der().to_vec(),
            key.key.as_der().to_vec(),
        ));
    }
    load_legacy_dotnet_pfx_via_openssl(bytes)
}

fn load_legacy_dotnet_pfx_via_openssl(bytes: &[u8]) -> Result<AgentTlsCert, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new("/usr/bin/openssl")
        .args(["pkcs12", "-nodes", "-passin", "pass:"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn /usr/bin/openssl: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(bytes);
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("wait /usr/bin/openssl: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("openssl pkcs12 failed: {}", stderr.trim()));
    }
    let pem_text = String::from_utf8_lossy(&output.stdout);
    let cert_der = extract_pem_der(&pem_text, "CERTIFICATE")
        .ok_or_else(|| "openssl pkcs12 output missing CERTIFICATE".to_string())?;
    let key_der = extract_pem_der(&pem_text, "PRIVATE KEY")
        .or_else(|| extract_pem_der(&pem_text, "EC PRIVATE KEY"))
        .ok_or_else(|| "openssl pkcs12 output missing PRIVATE KEY".to_string())?;
    Ok(AgentTlsCert::from_der(cert_der, key_der))
}

fn extract_pem_der(pem: &str, label: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let start = pem.find(&begin)? + begin.len();
    let rest = &pem[start..];
    let stop = rest.find(&end)?;
    let b64: String = rest[..stop]
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    base64::engine::general_purpose::STANDARD.decode(b64).ok()
}

/// Exports `AgentTlsCert` to a PKCS#12 `.pfx` readable by both Rust and `.NET 10`.
pub fn export_pfx_bytes(cert: &AgentTlsCert) -> Result<Vec<u8>, String> {
    let p12_cert =
        P12Cert::from_der(&cert.cert_der).map_err(|e| format!("wrap cert der for p12: {e}"))?;
    let p12_key = PrivateKey::from_der(&cert.key_pkcs8_der)
        .map_err(|e| format!("wrap key der for p12: {e}"))?;
    let chain = PrivateKeyChain::new("phonebox", p12_key, vec![p12_cert]);
    let mut ks = KeyStore::new();
    ks.add_entry("phonebox", KeyStoreEntry::PrivateKeyChain(chain));
    ks.writer("")
        .write()
        .map_err(|e| format!("write pkcs12: {e}"))
}

/// Loads `<config_dir>/lan-cert.pfx` (preserving existing `.NET` paired pin), or generates & writes it at `0600`.
pub fn load_or_create_cert(config_dir: &Path, machine_name: &str) -> Result<AgentTlsCert, String> {
    let cert_path = config_dir.join(CERT_FILENAME);
    if cert_path.is_file() {
        pb_config::paths::restrict_to_owner(&cert_path);
        if let Ok(bytes) = fs::read(&cert_path)
            && let Ok(loaded) = load_pfx_bytes(&bytes)
        {
            return Ok(loaded);
        }
    }
    let fresh = generate_self_signed(machine_name)?;
    let pfx = export_pfx_bytes(&fresh)?;
    pb_config::paths::write_all_private(&cert_path, &pfx)
        .map_err(|e| format!("write {}: {e}", cert_path.display()))?;
    Ok(fresh)
}
