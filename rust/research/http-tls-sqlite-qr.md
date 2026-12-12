# PhoneBox macOS Rust Port — HTTP, TLS, SQLite, QR, and Embedded Assets Research

Primary-source engineering note for porting `PhoneBox.Agent` (`agent/PhoneBox.Agent`) to macOS Rust (`rust/app`, `aarch64-apple-darwin`) with zero changes to existing Android (`android/`) and iOS (`ios/`) apps or web UI assets (ADR-001, ADR-003, ADR-004, ADR-005).

## Quick Corrections & Recommended Crate Stack

Three codebase details differ from casual assumptions and matter immediately:
1. **Pairing lives in `Pairing.cs` (`PairingCodes`)**, not `PairingCodes.cs`. `OneTimeCode.cs` is unrelated (extracts 4–8 digit SMS/notification OTPs for the macOS clipboard bridge, `OneTimeCode.cs:11-56`).
2. **The TLS keystore file is `lan-cert.pfx`** (not `cert.pfx`), stored under `~/Library/Application Support/PhoneBox/lan-cert.pfx` at mode `0600` (`Lan.cs:19-20, 34`; `AppPaths.cs:17-20, 89, 106-115`).
3. **`ComputerTime.cs` does NOT use SQLite**—it stores JSON in `computer-time.json` and is Windows-only (`ComputerTime.cs:60-62, 101, 338`). `Microsoft.Data.Sqlite` (`PhoneBox.Agent.csproj:51`) is used **exclusively read-only** to inspect external Hermes Agent SQLite databases (`SessionMonitor.Hermes.cs:1, 54-69`; `HermesOffice.cs:94, 117, 184`).

| Subsystem | Recommended Crates (docs.rs latest) | Key Features / Notes |
|---|---|---|
| HTTP / SSE / WS | `axum = "0.8"` (`0.8.9`, features `["ws", "tokio", "http1", "json"]`), `tokio = "1"`, `axum-server = "0.9"` (`0.9.2`, features `["tls-rustls-no-provider"]`) | Or direct `tokio-rustls = "0.26"` (`0.26.6`) + `hyper-util` if tighter HTTP/1 control is needed. |
| TLS / Certs / PKCS#12 | `rustls = "0.23"` (`ring` + `tls12`), `rcgen = "0.14"` (`0.14.12`), `sha2 = "0.10"`, `subtle = "2"`, `p12-keystore = "0.4"` (`0.4.2`) + `security-framework` fallback on macOS | `ring` + `tls12` preserves Android 6 (API 23) compatibility; `p12-keystore` / `SecPKCS12Import` preserves existing `.NET`-generated `lan-cert.pfx`. |
| SQLite (Hermes RO) | `rusqlite = "0.43"` (default system `/usr/lib/libsqlite3.dylib`; optional `bundled` feature) | macOS ships Apple SQLite (`3.54.0` on host macOS 27.2.1) in dyld shared cache: 0 B binary bloat, 0 dirty RSS. |
| QR Code (SVG) | `qrcode = "0.14"` (`0.14.1`, `default-features = false`) + 25-line `<svg>` emitter (or `qrcode::render::svg` with `<?xml` stripped) | Note: `qrcode 0.15.0` had docs.rs build issues; verify before bumping. Pin `EcLevel::M`, 4-module quiet zone, `xmlns`, `viewBox`, `crispEdges`. |
| Embedded Assets | **`build.rs` + `flate2` (level 9) static `.gz` table** (recommended over `rust-embed` `compression` and `include_dir`) | Shrinks ~9.7 MB raw assets to ~2.88 MB in binary with **0 MB permanent heap RSS** (avoids `include-flate`'s permanent heap inflation). |

---

## 1. HTTP, TLS, Certificate Pinning, Auth, SSE, and Multi-Listener Architecture

### 1.1 Exact Self-Signed Certificate Format & SHA-256 Pinning

**C# source of truth (`Lan.cs:17-39`):**
- **Key algorithm:** ECDSA NIST P-256 (`ECCurve.NamedCurves.nistP256`), signed with SHA-256 (`Lan.cs:27-28`).
- **Subject DN:** `CN=PhoneBox agent (<MachineName>)` (`Lan.cs:28`). No SANs are added; clients never verify hostnames (`AgentLink.kt:589, 623, 1033`; `PinnedSession.swift:7-10`).
- **X.509 v3 Extensions (`Lan.cs:29-31`):**
  - `BasicConstraints`: `CA=false`, `hasPathLengthConstraint=false`, `critical=false`.
  - `KeyUsage`: `DigitalSignature`, `critical=false`.
  - `ExtendedKeyUsage`: `1.3.6.1.5.5.7.3.1` (`id-kp-serverAuth`), `critical=false`.
- **Validity:** `UtcNow - 1 day` through `UtcNow + 20 years` (`Lan.cs:32`).
- **Fingerprint formula (`Lan.cs:39`):**
  ```csharp
  Convert.ToHexString(SHA256.HashData(cert.RawData)).ToLowerInvariant()
  ```
  - **Input bytes:** Full DER-encoded leaf X.509 certificate (`cert.der()`), **NOT SPKI** and **NOT PEM**.
  - **Verified in both mobile clients:**
    - Android (`AgentLink.kt:1021`): `MessageDigest.getInstance("SHA-256").digest(chain[0].encoded).joinToString("") { "%02x".format(it) }`
    - Android USB pin regex (`UsbKey.kt:24`): `Regex("^[0-9a-f]{64}$")` (strictly lowercase, no colons).
    - iOS (`PinnedSession.swift:58-61`): `SHA256.hash(data: SecCertificateCopyData(certificate) as Data).map { String(format: "%02x", $0) }.joined()`.
  - **Format:** 64 lowercase ASCII hex digits, no colons, no whitespace.
  - **Human check code (`Pairing.cs:95-96`; `PairLink.swift:28-32`; `AgentLink.kt:912`):** First 8 hex chars uppercased with a single space after char 4: `"AB12 CD34"`.

**Matching `rcgen 0.14` generation:**
```rust
use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose,
    IsCa, KeyPair, KeyUsagePurpose, PKCS_ECDSA_P256_SHA256,
};
use time::{Duration, OffsetDateTime};

let key_pair = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?;
let mut params = CertificateParams::default(); // empty SANs
let mut dn = DistinguishedName::new();
dn.push(DnType::CommonName, format!("PhoneBox agent ({machine_name})"));
params.distinguished_name = dn;
params.is_ca = IsCa::ExplicitNoCa; // emits BasicConstraints CA:FALSE (IsCa::NoCa omits it!)
params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
let now = OffsetDateTime::now_utc();
params.not_before = now - Duration::days(1);
params.not_after = now + Duration::days(365 * 20 + 5);
let cert = params.self_signed(&key_pair)?;
let cert_der: &[u8] = cert.der(); // hash THIS for SHA-256 fingerprint
```

**On-disk storage (`lan-cert.pfx`) & `.NET 10` upgrade compatibility:**
- C# saves `<configDir>/lan-cert.pfx` using `AppPaths.CreatePrivate` (unlinks existing file, creates exclusively with `0600`) and writes `cert.Export(X509ContentType.Pfx)` with a **`null` password** (`Lan.cs:20-36`; `AppPaths.cs:106-115`). On load, it calls `AppPaths.RestrictToOwner(certPath)` (`0600`) and loads via `X509CertificateLoader.LoadPkcs12FromFile(certPath, null, ...)`, recreating only if corrupt (`Lan.cs:23-25`).
- **CRITICAL TRAP — Existing `.NET`-generated `lan-cert.pfx`:** Both Android (`AgentLink.kt:52, 854`) and iOS (`PinnedSession.swift:47`) key every paired computer by its certificate SHA-256 fingerprint. If the Rust port switches to PEM-only storage or fails to parse an existing `.NET 10` `lan-cert.pfx` and regenerates a cert, **every previously paired phone silently loses trust until re-paired**.
- **`.NET` PKCS#12 encoding trap on macOS:** `.NET`'s `X509Certificate2.Export(X509ContentType.Pfx)` uses legacy `pbeWithSHA1And3-KeyTripleDES-CBC` (PBES1) or PBES2 with an empty/null BMPString password (`""` vs 0-byte).
  - `p12-keystore 0.4.2` supports both `PbeWithShaAnd3KeyTripleDesCbc` (legacy) and `PbeWithHmacSha256AndAes256` (modern) as well as ECDSA PKCS#8 keys, **but does not support completely unencrypted PKCS#12 stores**.
  - **Recommended loader/writer on macOS:**
    1. Read `lan-cert.pfx` (after enforcing `0600` per `Lan.cs:23`): try `p12_keystore::KeyStore::from_pkcs12(&bytes, "", ...)` first; if `.NET`'s null-password MAC/bag layout fails in `p12-keystore`, fall back to macOS native `Security.framework` (`security_framework::import_export::Pkcs12ImportOptions::new().passphrase("").import(&bytes)` / `SecPKCS12Import`) to extract the leaf `SecCertificate` DER + `SecKey` PKCS#8 DER.
    2. When creating a brand-new cert via `rcgen`, export to `lan-cert.pfx` via `p12-keystore` (`Pkcs12Writer`, empty password `""`, verifying round-trip load by `.NET 10`'s `X509CertificateLoader.LoadPkcs12FromFile(path, null)` so rollbacks keep the same pin!), written atomically (`tmp` -> `0600` -> `rename`).
    3. Avoid storing a separate unencrypted `.pem` private key if `lan-cert.pfx` works cleanly, preserving exact file layout in `~/Library/Application Support/PhoneBox/`.

### 1.2 Three-Listener Topology & `axum` / `axum-server` / `tokio-rustls`

**C# Kestrel setup (`Program.cs:60-92`):**

| Listener | Bind Address | Port | TLS? | Role & Notes |
|---|---|---|---|---|
| Local HTTP | `127.0.0.1` | `config.port` or `--port` (default `8765`, `AgentEndpoint.cs:12`) | No | Desktop settings UI (`/`), live preview (`/panel/*`), `/cast`, `/favicon.ico`, hooks, local API. Pre-checked via `Lan.PortProblem(Port, Loopback)` (`Program.cs:229-249`); under `launchd` (`XPC_SERVICE_NAME != "0"` & `ppid == 1`, `Lan.cs:52-63`), sleeps 5 s and retries while port is `in-use`/`reserved`. |
| Android USB TLS | `127.0.0.1` | Ephemeral (`!= Port`) | Yes (`usbCert`) | Endpoint of `adb reverse tcp:8765 tcp:<usb.Port>` (`UsbLink.cs:9-23`). Shares the same cert as LAN (`usbCert = lanCert ?? Lan.Certificate(configDir)`, `Program.cs:67`). |
| LAN / Tailscale / iOS-USB TLS | `0.0.0.0` (`IPAddress.Any`) | `lan.port` (default `8766`, `Config.cs:637`) | Yes (`lanCert`) | Started only if `lan.Enabled && lan.Port != Port && Lan.PortProblem(lan.Port) == null` (`Program.cs:63-65, 91`). Also receives iOS USB relayed TLS ciphertext via `127.0.0.1:<activeLanPort>` (`IosUsbBridge.cs:86, 128`). |

**Recommended Rust listener architecture:**
- **Eliminate TOCTOU on USB ephemeral port:** Bind `std::net::TcpListener::bind(("127.0.0.1", 0))` directly (looping only if `local_addr().port() == local_port`, `Program.cs:70`), set `set_nonblocking(true)`, and hand the already-bound socket directly to `axum_server::from_tcp_rustls(std_listener, rustls_config)` (or `tokio::net::TcpListener::from_std`).
- **Tag listener identity via Axum layer (never trust `Host`):** Clone the shared `Router` per listener and wrap each with `.layer(Extension(ListenerCtx { kind, port, is_https }))` (`LocalHttp`, `UsbTls`, `LanTls`). This mirrors Kestrel's `ctx.Connection.LocalPort` + `ctx.Request.IsHttps` (`RequestGate.cs:99, 109, 154`) and is impossible for a client to spoof.
- **TLS 1.2 + ECDSA P-256 compatibility (`rustls 0.23`):**
  - Build `rustls::ServerConfig` with `rustls::crypto::ring::default_provider()` (or `aws_lc_rs`), **with `tls12` enabled** (default). Android 6 (API 23) is explicitly supported by PhoneBox (`AgentLink.kt:645, 1026`) and only speaks TLS 1.2; `rustls`'s `TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256` and `TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384` match our P-256 leaf cert cleanly.
  - Wrap via `RustlsConfig::from_config(Arc::new(server_config))`.
- **ALPN & WebSocket (`/api/trackpad`) trap:**
  - Android's `TrackpadSocket` (`AgentLink.kt:1259-1295`) opens a raw `SSLSocket` with **no ALPN**, writes `GET /api/trackpad HTTP/1.1\r\nUpgrade: websocket\r\n...`, and parses an HTTP/1.1 `101` response.
  - Android's `HttpsURLConnection` and iOS's `URLSession` work cleanly over HTTP/1.1, whereas advertising ALPN `h2` introduces HTTP/2 Extended CONNECT (RFC 8441) requirements for WebSockets (`server.http_builder().http2().enable_connect_protocol()` + `.route("/api/trackpad", any(...))`) and HTTP/2 flow-control interactions with long-lived SSE streams.
  - **Recommendation:** Set `server_config.alpn_protocols = vec![b"http/1.1".to_vec()]` (or leave empty / HTTP/1.1-only on USB+LAN TLS listeners) and use `HttpConfig::new().http1_only(true)` unless HTTP/2 multiplexing is specifically needed. Note `/api/trackpad` accepts **both** WebSocket upgrade (`GET` + `Upgrade: websocket`) **and** `POST` with JSON body (`TrackpadHandler.cs:233-273`; `AgentLink.kt:487-515`), returning `405` for other methods and `403` when the trackpad widget does not have `control: true` on an enabled page (`TrackpadHandler.cs:16-17, 227-231`).
- **Request-line size limit (`Program.cs:86`):**
  - Kestrel raises `MaxRequestLineSize = 16 * 1024` because dictation sends up to 1000 percent-encoded UTF-8 characters in the query string.
  - `hyper` 1.x's `http1::Builder::max_buf_size` defaults to `~408 KiB` (`8192 + 4096 * 100`, minimum `8192`), which already accepts 16 KiB request lines. Do **not** shrink `max_buf_size` below `16 * 1024` (keep default or `>= 32 * 1024`).

### 1.3 Middleware Order, `RequestGate`, and Auth Semantics

Match the exact middleware ordering in `Program.cs:350-386`:
1. **`/agent/api/*` -> `/api/*` path rewrite (Local HTTP port only, BEFORE routing!):** `Program.cs:350-355`. The desktop layout preview iframe (`/panel/`) calls `/agent/api/...`. In Axum, implement this as an outer Tower `Service` / `MapRequestLayer` wrapping the `Router` (Axum `middleware::from_fn` runs *after* route matching unless wrapped with `ServiceExt` around the `Router`!).
2. **`RequestGate` (`RequestGate.cs:96-195`):**
   - **USB TLS port (`UsbTls`):**
     - `Origin` header MUST be absent/empty (`UsbLink.cs:270`), else `403`.
     - Compare `Authorization: Bearer <key>` in constant time (`subtle::ConstantTimeEq`) against **every** registered key in `_keys` without short-circuiting (`known |= Lan.Matches(...)`, `UsbLink.cs:271-273`).
     - **CRITICAL 401 vs 403 distinction (`RequestGate.cs:105`; `UsbLink.cs:274-279`; `AgentLink.kt:554-558`):** Unknown key MUST return **`401 Unauthorized`** (and set `_unknownKey = 1` so the ADB loop re-reads the key), because Android treats `401` as "agent hasn't read my USB key yet, fall back to Wi-Fi". Disallowed path or non-empty `Origin` MUST return **`403 Forbidden`**.
     - Allowed USB paths (`UsbLink.cs:283-284`): `Lan.AllowedOverLan(path)` **plus** `GET /api/pair` and `GET /api/proxy`.
   - **LAN TLS port (`LanTls`):**
     - Requires `lan.Enabled`, empty `Origin`, and `Lan.AllowedOverLan(path)` (`Lan.cs:194-254, 279-291`). Otherwise `403`.
     - **Shared-key guard (`Lan.cs:284-285`):** If `lan.Token == lan.WebhookToken`, reject `lan.Token` as a phone key (it only authorizes `LanAccess::Webhook`).
     - Three tiers:
       - `Phone`: `Bearer <lan.Token>` (constant-time). Proceeds to `X-PhoneBox-Device` validation & phone registry touch.
       - `Webhook`: `Lan.IsWebhook(path)` (`/api/push*`, `/api/notify*`, `/api/goto*`, `/api/refresh*`, Copilot bridge paths excluding `/history`, `Lan.cs:262-275`) + `Bearer <lan.WebhookToken>` OR `?token=<lan.WebhookToken>` (constant-time). Sets `Cache-Control: no-store`, **skips** `X-PhoneBox-Device` and phone registry (`RequestGate.cs:121-129`).
       - `PairingClaim`: `POST /api/pair/claim` only (`Lan.cs:259`). Enforces **1024-byte max request body** (including chunked bodies without `Content-Length`, `RequestGate.cs:125`; `Pairing.cs:72`; `Program.cs:2236`), sets `Cache-Control: no-store`, skips phone registry, and returns `403` for any bad Content-Type / charset / JSON / oversized / expired / wrong code without throwing (`Pairing.cs:69-77`; `PairingTests.cs:160-169`).
   - **Local HTTP port (`LocalHttp`):**
     - `Host` hostname MUST be `127.0.0.1` or `localhost` (DNS rebinding protection, `RequestGate.cs:133, 136`).
     - `Origin` must be empty, in `[http://127.0.0.1:<Port>, http://localhost:<Port>]`, or an allowlisted camera extension (`RequestGate.cs:135-136`).
     - Denies `IsBridgePath(path)` (`/api/bridge*` except `/api/bridge/notification/test`, `RequestGate.cs:46-47, 137`).
     - `BrowserGuard.IsForeign` (`BrowserGuard.cs:12-18`): rejects `Sec-Fetch-Site` in `{"cross-site", "same-site"}` unless `Sec-Fetch-Mode == "navigate" && method == GET && !path.starts_with("/api")` (or pending Spotify OAuth callback, `Program.cs:381-382`).
   - **Device ID & Registry (`RequestGate.cs:153-190`; `PhoneRegistry.cs:19-20`):**
     - On phone ports (`UsbTls` / `LanTls` `Phone` tier): `X-PhoneBox-Device` MUST be 1–32 ASCII alphanumerics (`^[A-Za-z0-9]{1,32}$`), except `LegacyPairRefresh` (`GET /api/pair` on USB with empty device ID for a USB key previously associated with unblocked device IDs, `RequestGate.cs:82-94`). Blocked device IDs -> `403` (and on USB, call `usb.ForgetAuthorization`).
     - **iOS version trap (`RequestGate.cs:25-40, 187-190`):** Never overwrite `UpdateService.AppVersion` from `X-PhoneBox-App` when `X-PhoneBox-Platform: ios` (case-insensitive) or `X-PhoneBox-Model` starts with `iOS `, `iPhone`, `iPad`, or `iPod`.
   - **Default security/cache headers (`RequestGate.cs:191-193`):**
     - `Cache-Control: no-store` on **every** response before calling the handler (handlers with immutable/cached assets explicitly overwrite it afterward).
     - `X-Frame-Options: SAMEORIGIN` when path starts with `/panel` segment, **`DENY` everywhere else**.

### 1.4 SSE & Streaming Endpoints

- **`GET /api/stream` (`Program.cs:1318-1425`; `StateFrameCache.cs:15-89`):**
  - Headers: `Content-Type: text/event-stream`, `X-Accel-Buffering: no`, `Cache-Control: no-store`.
  - Events: `event: state`, `event: work` (every 2nd tick, diffed by serialized JSON), `event: event` (panel push events filtered by `e.Reaches(device)`), `event: spectrum` (when `spectrum.Active`).
  - Whole-second aligned ticks: `next = (now_ms / 1000 + 1) * 1000` (`Program.cs:1396`), with 100 ms debounced pokes on `StateSignal.Changed` (`Program.cs:1373, 1410`).
  - Two `StateFrameCache` instances (100 ms TTL, invalidated on `push.Seq` or `StateSignal.Version`): Android (`includeAndroid: true`) vs iOS (`includeAndroid: false`).
  - **`StateFrameGate` keepalive trap (`StateFrameCache.cs:66-89`):** Duplicate state frames (compared after stripping top-level `"ts":<num>,`) are suppressed, **except a real `event: state` frame MUST still be emitted at least every 1500 ms** (`KeepaliveMs = 1500`). Reason: the panel web UI marks the stream dead after 3 s without `state` and starts polling `/api/state`, and Android's `AgentLink.STREAM_READ_TIMEOUT` (`AgentLink.kt:1054`) drops connections silent for 8 s. A comment ping (`: keepalive`) is **NOT** enough for `/api/stream`!
  - **Mid-stream revocation:** Re-evaluate `StillAuthorized()` on every loop iteration AND immediately inside the `StateSignal` poke callback (`Program.cs:1354, 1368`), cancelling the stream's `CancellationToken` on Disconnect/key-rotation/shutdown so stuck writes abort immediately and graceful shutdown doesn't hang for 30 s.
  - **USB stream close hook (`Program.cs:1423`):** When a `USB`-via stream ends while not shutting down, trigger `adbReverse.Recheck()`.
- **`GET /api/bridge/stream` (`BridgeApi.cs:37-49, 206-267`; `BridgeStream.cs:12-101`):**
  - Headers: `Content-Type: text/event-stream`, `X-Accel-Buffering: no`, `Cache-Control: no-store`.
  - Refuses local port (`403`), returns `501` if clipboard bridge unsupported, `403 {"error":"off"}` if disabled (`BridgeApi.cs:44-46`).
  - Immediately writes `: ping\n\n` and flushes on open so the phone detects liveness (`BridgeApi.cs:230, 236`), then pings every 15 s.
  - Frame format (`BridgeApi.cs:265-266`): `id: <decimal>\nevent: <name>\ndata: {"seq":<n>,"text":"..."}\n\n`.
  - **`Last-Event-ID` trap (`AgentStream.kt:189-193`; `BridgeStream.cs:62-70`):** Android strictly validates `id:` as 1–18 ASCII decimal digits (`0-9` only). Replay window is 2 minutes, max 20 events, excluding events with `origin == device`; if `last_event_id > current_seq` (agent restarted), treat as no ID and replay nothing.
- **`GET /api/controls/listen` (`ControlDeck.cs:796-844`):** `Content-Type: application/x-ndjson`, flushes each JSON line, cancels within 1 s if opt-in/widget/output changes.
- **Axum implementation note:** Use `Body::from_stream` with a `tokio::sync::mpsc::channel` (or `async_stream`) + `tokio_util::sync::CancellationToken` linked to both `life.stopping` and revocation, rather than `axum::response::Sse`'s default keepalive (which emits comment frames, insufficient for `/api/stream`'s `StateFrameGate` contract and unnecessary for `/api/bridge/stream`'s exact `: ping\n\n`).

---

## 2. SQLite (`rusqlite`) for Hermes Read-Only Stores

### 2.1 Exact Scope & Ownership (`SessionMonitor.Hermes.cs`, `HermesOffice.cs`)

PhoneBox owns **zero** SQLite databases. It only reads external SQLite files owned by Hermes Agent when the user explicitly enables `hermes.sessions` or `hermes.office` (`SessionMonitor.cs:49, 233`; `HermesOffice.cs:28-30`):
- **Hermes home resolution on macOS (`SessionMonitor.Hermes.cs:16-30`):** `$HERMES_HOME` (trimmed, canonicalized/full path) if non-whitespace, else `~/.hermes`.
- **Database files scanned:**
  - `$HERMES_HOME/state.db` (`SessionMonitor.Hermes.cs:36`; `HermesOffice.cs:72`)
  - `$HERMES_HOME/profiles/<profile>/state.db` (`SessionMonitor.Hermes.cs:38-47`; `HermesOffice.cs:55-68`)
  - `$HERMES_HOME/kanban/boards/<slug>/kanban.db` (`HermesOffice.cs:170-180`)

### 2.2 Bundled vs System `/usr/lib/libsqlite3.dylib` on macOS

| Option | Binary Size Impact | Dirty RSS | SQLite Version | Build Time / Complexity |
|---|---|---|---|---|
| **System `libsqlite3.dylib` (`rusqlite = "0.43"`, no `bundled`)** | **0 B** | **~0 B** (in macOS dyld shared cache) | Host macOS 27.2.1 ships **`3.54.0`** (macOS 14+ ships `>= 3.43`) | Fast, no C compiler needed |
| `bundled` (`rusqlite = { version = "0.43", features = ["bundled"] }`) | +1.2–1.5 MB | +0.5–1 MB private text/data | Pinned SQLite 3.49+/3.51+ | Compiles `sqlite3.c` via `cc` |

**Recommendation:** Use **system `libsqlite3.dylib`** (default `rusqlite` without `bundled`) for the macOS-only port. Every query PhoneBox executes uses basic SQL-92 (`SELECT`, `COALESCE`, `EXISTS`, `GROUP BY`, `CASE`, `ORDER BY`, `LIMIT`) with zero extensions (no FTS5, JSON1, R-Tree, or loadable extensions), and dynamic linking against Apple's shared-cache `libsqlite3.dylib` directly supports ADR-004 (`< 25 MB` RSS, `< 22 MB` package). Keep an optional Cargo feature `bundled-sqlite = ["rusqlite/bundled"]` if deterministic SQLite builds are ever desired for CI.

### 2.3 Exact Open Flags, Pragmas, & Schemas

**C# `OpenHermesStore` (`SessionMonitor.Hermes.cs:54-69`):**
```csharp
DataSource = db, Mode = SqliteOpenMode.ReadOnly,
Cache = SqliteCacheMode.Private, Pooling = false, DefaultTimeout = timeoutSeconds
// followed immediately by:
PRAGMA query_only = 1;
```

**Exact `rusqlite` translation (run inside `tokio::task::spawn_blocking`):**
```rust
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::time::Duration;

fn open_hermes_store(db: &Path, timeout_secs: u64) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_PRIVATE_CACHE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(db, flags)?;
    conn.busy_timeout(Duration::from_secs(timeout_secs))?;
    conn.pragma_update(None, "query_only", true)?;
    Ok(conn)
}
```
- `SessionMonitor.ReadHermesDatabase`: `timeout_secs = 5` (`SessionMonitor.Hermes.cs:54, 97`).
- `HermesOffice`: `timeout_secs = 3` (`HermesOffice.cs:94, 117, 184`), cached in memory for 10 s (`CacheFor = 10s`, `HermesOffice.cs:22, 37`).
- **No pooling:** Drop `Connection` immediately after reading so PhoneBox never holds a WAL read mark that blocks Hermes from checkpointing (`SessionMonitor.Hermes.cs:51-52, 61`).

**Exact queried tables/columns (verified against `SessionMonitor.Hermes.cs:100-116`, `HermesOffice.cs:96-220`, `HermesSessionTests.cs:197-204`, `HermesOfficeTests.cs:85-92, 123-126`):**
1. **`state.db` — `sessions` & `session_admissions`:**
   - `SessionMonitor.Hermes.cs:100-114`: reads `id, model, cwd, started_at, last_activity_at, message_count`, conditionally `title` (literal `NULL` when `!titles`), `input_tokens, output_tokens, cache_read_tokens, reasoning_tokens`, plus `EXISTS(SELECT 1 FROM session_admissions a WHERE a.target_session_id = s.id AND a.status IN ('queued', 'started'))`. Filters `hidden = 0 AND archived = 0 AND message_count > 0 AND parent_session_id IS NULL AND source NOT IN ('cron','kanban','subagent','webhook','push','tool','one-shot','oneshot') AND COALESCE(last_activity_at, started_at) >= ?cutoff`, ordered newest-first, `LIMIT 50`, window 24 h (`HermesWindow`), `recent` if `now - since < 3 min`.
   - `HermesOffice.cs:96, 120-127, 144-148`: reads `DISTINCT profile_name` (top-level `state.db` only), aggregates `COUNT(*)`, `COALESCE(SUM(input_tokens),0) + COALESCE(SUM(output_tokens),0)`, `COALESCE(SUM(COALESCE(actual_cost_usd, estimated_cost_usd, 0)),0)` (rounded to 4 decimals, `HermesOffice.cs:159`), `MAX(COALESCE(last_activity_at, started_at, ended_at))`, and latest non-null `model`. Status: `busy` if online & `<= 90s`, `idle` if `<= 24h`, else `offline`.
2. **`kanban.db` — `tasks` (`HermesOffice.cs:188, 200-209`):**
   - Status counts: `SELECT status, COUNT(*) FROM tasks GROUP BY status;` (skipping `NULL` status).
   - Tasks: `SELECT id, status, <titles ? title : NULL>, assignee, priority FROM tasks` ordered by status bucket (`blocked`=0, `todo`=1, `ready`=2, `doing`/`in_progress`/`running`=3, `review`=4, else=5), `priority DESC`, `COALESCE(completed_at, started_at, created_at) DESC`, `LIMIT clamp(taskLimit, 1..=200)` (default 24).

**SQLite Semantic Traps:**
- **Never use `immutable=1` URI mode:** Hermes actively writes to `state.db` / `kanban.db` in WAL mode; `immutable=1` bypasses WAL/SHM coordination and returns stale or corrupted reads.
- **WAL `-shm` on read-only directories:** In SQLite WAL mode, even `SQLITE_OPEN_READ_ONLY` maps/touches `-shm`. If a test fixture or directory is non-writable and `-shm` is absent, `SQLITE_CANTOPEN` occurs. Match C#'s per-DB `try/catch` (`SessionMonitor.Hermes.cs:90`; `HermesOffice.cs:100, 153, 223`) so one unreadable or schema-drifted DB never breaks other profiles/boards.
- **Dynamic typing (`REAL` vs `INTEGER`):** `started_at`, `last_activity_at`, `ended_at` are Unix **seconds** (not ms!), converted via `if s <= 0.0 { 0 } else { (s * 1000.0).round() as i64 }` (`SessionMonitor.Hermes.cs:150`). Use `f64` extraction in `rusqlite` (which coerces SQLite `INTEGER` -> `f64` automatically), and tolerate `NULL` on nullable columns (`Option<i64>`, `Option<f64>`, `Option<String>`).
- **Privacy invariant:** Never `SELECT title` when the corresponding `titles` switch is off (`SessionMonitor.Hermes.cs:102`; `HermesOffice.cs:201`).

---

## 3. QR Code Generation (`qrcode` vs `QRCoder 1.9.0`)

### 3.1 Exact C# Behavior (`Pairing.cs:83-104`, `Program.cs:406-431`, `settings.html:3545-3558`)

`QRCoder` (`1.9.0`, `PhoneBox.Agent.csproj:52`) is called in exactly one helper, `PairingCodes.Svg(string text)` (`Pairing.cs:99-104`), used twice in `POST /api/pair/start` (`Program.cs:427, 429`):
1. `qr`: Pairing link `https://ersinkoc.github.io/phonebox/pair/#v=1&pc=<pc>&fp=<fp>&port=<port>&h=<hosts>&c=<code>`
2. `appQr`: Android APK URL `https://github.com/ersinkoc/phonebox/releases/download/v<Version>/PhoneBox-<Version>.apk`

**Exact parameters (`Pairing.cs:101-103`):**
- **Error correction level:** `ECCLevel.M` (15% recovery).
- **Output format:** Raw standalone `<svg ...>...</svg>` XML string (NOT PNG, NOT a `data:` URI!).
- **Sizing / colors / quiet zone:** `pixelsPerModule = 8`, dark = `"#000000"`, light = `"#ffffff"`, `drawQuietZones = true` (4-module quiet zone around the matrix).
- **How `settings.html` consumes it (`settings.html:171, 3545-3558`):**
  ```js
  const svg = (markup) => 'data:image/svg+xml;base64,' + btoa(unescape(encodeURIComponent(markup)));
  // rendered inside <img src={svg(r.qr)}> with CSS:
  // .pair-qr img { width: min(260px, 100%); aspect-ratio: 1; background: #fff; border-radius: 12px; padding: 6px; }
  ```

### 3.2 Rust Implementation (`qrcode 0.14.1`) & Rendering Traps

```rust
use qrcode::{Color, EcLevel, QrCode};

pub fn qr_svg(text: &str) -> Result<String, qrcode::types::QrError> {
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M)?;
    let quiet = 4usize; // ISO/IEC 18004 standard quiet zone, matches QRCoder drawQuietZones: true
    let ppm = 8usize;   // pixelsPerModule = 8 (Pairing.cs:103)
    let w = code.width();
    let total = (w + quiet * 2) * ppm;
    let mut svg = String::with_capacity(4096);
    use std::fmt::Write;
    let _ = write!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" version="1.1" baseProfile="full" shape-rendering="crispEdges" viewBox="0 0 {total} {total}" width="{total}" height="{total}"><rect width="{total}" height="{total}" fill="#ffffff"/><path fill="#000000" d=""#,
    );
    for y in 0..w {
        let mut x = 0;
        while x < w {
            if code[(x, y)] == Color::Dark {
                let start = x;
                while x < w && code[(x, y)] == Color::Dark { x += 1; }
                let px = (start + quiet) * ppm;
                let py = (y + quiet) * ppm;
                let rw = (x - start) * ppm;
                let _ = write!(svg, "M{px} {py}h{rw}v{ppm}h-{rw}z");
            } else {
                x += 1;
            }
        }
    }
    svg.push_str(r#""/></svg>"#);
    Ok(svg)
}
```
Writing the `<svg>` directly from `QrCode::with_error_correction_level(..., EcLevel::M)` (with `qrcode = { version = "0.14.1", default-features = false }`) drops the `image` dependency, emits a compact single `<path>` with `shape-rendering="crispEdges"`, guarantees `xmlns` + `viewBox`, and avoids any `<?xml ...?>` prolog trap.

**QR & Pairing Link Traps:**
1. **Missing `xmlns="http://www.w3.org/2000/svg"` breaks `<img src="data:image/svg+xml;base64,...">`:** Browsers silently render a blank box without `xmlns` (`settings.html:3545`).
2. **Leading `<?xml ...?>` prolog breaks `PairingTests.cs:145`:** `Assert.StartsWith("<svg", svg.TrimStart())`. If using `qrcode::render::svg` instead of the custom path emitter above, strip any leading XML declaration and verify `viewBox` + `xmlns` are present.
3. **Missing `viewBox` breaks scaling in Safari/Chrome:** `.pair-qr img` constrains width to `min(260px, 100%)` while a pairing URL QR at `ppm=8` is ~392×392 px. Without `viewBox="0 0 {total} {total}"`, `<img>` clips instead of scaling down.
4. **Pairing URL fragment & percent-encoding (`Pairing.cs:83-89`; `AgentLink.kt:940-956`; `PairLink.swift:44-75, 127-137`):**
   - Parameters MUST live in the `#` fragment (`https://ersinkoc.github.io/phonebox/pair/#v=1&...`), **never** in `?` query string.
   - Percent-encode `pc` and each host with RFC 3986 encoding (**spaces as `%20`, NEVER `+`** — both Android `Uri.decode` and iOS `removingPercentEncoding` keep `+` literal!).
   - Keep `,` unencoded between hosts in `h=`; cap `hosts` at `MaxHosts = 8` (`MaxExtraHosts = 6` configured extras first, then detected LAN IPv4s, reserving slot 8 for a detected Tailscale `100.64.0.0/10` IPv4 if crowded out, `Lan.cs:110-168`).
   - One-time code `c`: 16 random bytes as **unpadded base64url** (22 chars; clients require `^[A-Za-z0-9_-]{16,64}$`, `Pairing.cs:32-33`; `AgentLink.kt:916`; `PairLink.swift:117-125`), 5-minute TTL (`300_000 ms`), single-use, invalidated after 10 wrong claims (`MaxFailures = 10`, `Pairing.cs:15-17, 47-62`).

---

## 4. Embedded Compressed Web Assets, MIME Types, and Caching Headers

### 4.1 Complete Embedded Asset Inventory (`PhoneBox.Agent.csproj:64-76`)

Measured on current workspace:
- **Panel (`android/app/src/main/assets/www/`):** 123 files, **9.0 MB raw -> 2.68 MB `tar.gz`**.
  - Included globs (`PhoneBox.Agent.csproj:74-76`): top-level `www/*.*`, `www/widgets/*.*`, `www/fonts/*.*` (no deeper nesting!).
  - Largest contributors: `locale-existing.js` (1.4 MB), `i18n.js` (1.4 MB), `locale-*.js` (~3.5 MB), `widgets/*.js` (828 KB), `fonts/*.ttf` (404 KB), `main.js` (272 KB), `style.css` (240 KB).
- **Agent resources (`agent/PhoneBox.Agent/`):** 7 files for macOS, **728 KB raw -> 202 KB `tar.gz`**:
  - `settings.html` (581 KB), `cast.html` (14 KB), `widgets.json` (84 KB), `templates.json` (13 KB), `phonebox.ico` (10 KB), `config.default.macos.json` (21 KB), `Unix/notifier.swift` (4.7 KB).
- **Total:** **~9.7 MB raw -> ~2.88 MB gzipped** (fits easily under ADR-004's `< 22 MB` package budget).

### 4.2 Exact Routes, MIME Types, and Caching / Security Headers

| Route | Source | Local Only? | Exact `Content-Type` | `Cache-Control` | Other Required Headers / Rules |
|---|---|---|---|---|---|
| `GET /` (`Program.cs:480-485`) | `settings.html` | Yes | `text/html; charset=utf-8` | `no-store` (`RequestGate.cs:191`) | `X-Frame-Options: DENY` (`RequestGate.cs:193`) |
| `GET /panel` (`Program.cs:489`) | — | Yes | — | `no-store` | **302 redirect** to `"/panel/" + query_string` (preserves `?preview=1` etc.) |
| `GET /panel/` & `GET /panel/{*file}` (`Program.cs:487-494`; `PanelFiles.cs:8-27`) | `www/<file>` (empty -> `index.html`) | Yes | `.html` -> `text/html; charset=utf-8`<br>`.js` -> `text/javascript; charset=utf-8`<br>`.css` -> `text/css; charset=utf-8`<br>`.ttf` -> `font/ttf`<br>`.woff2` -> `font/woff2`<br>other -> `application/octet-stream` | `no-store` (`RequestGate.cs:191`) | **`X-Frame-Options: SAMEORIGIN`** (`RequestGate.cs:193` — required for settings preview `<iframe>`!). Strict allowlist regex (`PanelFiles.cs:10-12`): `^(?:[A-Za-z0-9_.-]+|widgets/[A-Za-z0-9_.-]+|fonts/[A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]+)*\.(?:ttf|woff2))\z` + reject `".."`. `fonts/OFL-*.txt` MUST 404 (`PanelFilesTests.cs:19`). |
| `GET /cast` (`Program.cs:496-502`) | `cast.html` | Yes (explicit `404` if not local port) | `text/html; charset=utf-8` | `no-store` | `X-Frame-Options: DENY` |
| `GET /favicon.ico` (`Program.cs:503`) | `phonebox.ico` | Yes | `image/x-icon` | `no-store` | `X-Frame-Options: DENY` |
| `GET /api/catalog` (`Program.cs:745-746`; `Catalog.cs:18-30`) | `widgets.json` + `templates.json` | Yes | `application/json; charset=utf-8` | `no-store` | Emits `{"cols":12,"rows":6,"maxRows":18,"widgets":<WidgetsJson>,"templates":<TemplatesJson>}` |
| *Dynamic revisioned assets* (`/api/font`, `/api/wallpaper`, `/api/sound/{kind}`, `Program.cs:1624, 2093, 2129`) | On-disk user stores | Phone + Local | Stored file MIME | Exact rev match (`?v=<rev>`) -> `private, max-age=31536000, immutable`; else `no-store` | `X-Content-Type-Options: nosniff` |
| *Radio logo / shortcut icon* (`Program.cs:278-280, 1869-1870`) | Fetched / uploaded | Phone + Local | Stored MIME | Radio: fallback `no-store`, else `public, max-age=3600` | `X-Content-Type-Options: nosniff`; `Content-Security-Policy` (`default-src 'none'; style-src 'unsafe-inline'` [+ `; sandbox` for shortcut icons]). Android forwards `CSP` & `X-Content-Type-Options` (`AgentLink.kt:682-683`). |

### 4.3 `rust-embed` vs `include_dir` vs `build.rs` Pre-Compressed Table

- **`include_dir` (`0.7.4`):** Embeds raw uncompressed bytes (~9.7 MB added straight into `.rodata`). No compile-time compression.
- **`rust-embed` (`8.14.0`, `features = ["compression"]`):**
  - **Major RSS trap:** Under `compression`, `rust-embed` delegates to `include-flate`, which lazily decompresses each accessed file into a **permanent `'static` heap `Vec<u8>`** and never frees it. Opening Settings + Layout Preview inflates up to ~9.6 MB permanently on the heap, consuming ~40% of ADR-004's `< 25 MB` idle RSS target.
  - **Debug-mode trap:** In debug builds, `rust-embed` reads files from disk relative to `CARGO_MANIFEST_DIR` unless `debug-embed` is enabled, causing path divergence when running binaries outside the source tree.
  - **No zero-copy `Content-Encoding: gzip`:** Always inflates before returning `Cow<[u8]>`, forcing runtime re-compression if sending gzip over HTTP.
- **Recommended approach — `build.rs` pre-gzip + static lookup table:**
  - In `build.rs`, walk the exact allowlisted sets (`www/*`, `www/widgets/*`, `www/fonts/*.{ttf,woff2}`, plus the 7 agent resources), emit `cargo:rerun-if-changed=...`, compress each with `flate2` (`Compression::best()`, gzip), write `.gz` files into `OUT_DIR`, and generate a sorted `&[(&str, &[u8], &str)]` table (`include_bytes!`).
  - **Serving behavior:**
    - If `Accept-Encoding` contains `gzip`: return the static `&'static [u8]` slice directly with `Content-Encoding: gzip` and `Vary: Accept-Encoding` — **0 allocations, 0 CPU, 0 permanent RSS**.
    - Otherwise (e.g., `curl` / `app replay` without `Accept-Encoding: gzip`, or internal reads of `widgets.json`/`templates.json`/`config.default.macos.json`): decompress on the fly via `flate2::read::GzDecoder` into a transient buffer dropped immediately after use.
  - Result: **~2.88 MB** binary size, **0 MB** idle RSS overhead, deterministic release/debug behavior, and zero runtime compression CPU.

---

## 5. Master Compatibility Trap Checklist (Breaking Risks for Android & iOS)

1. **Regenerating `lan-cert.pfx` on upgrade breaks all paired phones** (`Lan.cs:20-36`; `AgentLink.kt:52, 1021`; `PinnedSession.swift:47`): Must parse existing `.NET 10` `lan-cert.pfx` (empty/null password, 3DES/PBES1 or PBES2) before falling back to creating a new cert.
2. **Hashing SPKI or PEM instead of full leaf DER** (`Lan.cs:39`; `AgentLink.kt:1021`; `PinnedSession.swift:59-60`): Fingerprint MUST be lowercase 64-char hex `SHA256(leaf_cert_der)`, no colons (`^[0-9a-f]{64}$`).
3. **Dropping TLS 1.2 breaks Android 6 (API 23)** (`AgentLink.kt:645, 1026`): Keep `rustls` `tls12` enabled with ECDSA P-256 cipher suites.
4. **Returning `403` instead of `401` on unknown USB key breaks Android USB->Wi-Fi fallback** (`RequestGate.cs:105`; `UsbLink.cs:274-278`; `AgentLink.kt:554-558`): Unknown USB key MUST return `401` and flag `TakeUnknownKey()`.
5. **Allowing `lan.Token == lan.WebhookToken` as a phone key** (`Lan.cs:284-285`; `PairingTests.cs:202-206`): Must demote shared key to webhook-only.
6. **Treating `/api/pair/claim` bad JSON/Content-Type as 400/415/500 instead of silent `403`** (`Pairing.cs:69-77`; `Program.cs:2236-2240`; `PairingTests.cs:160-169`; `PairingService.swift:69-71`; `AgentLink.kt:986`): Both mobile apps check `403` specifically for rejected claims; cap body at 1024 bytes (including chunked!).
7. **Forgetting `X-Frame-Options: SAMEORIGIN` on `/panel/*`** (`RequestGate.cs:193`): Setting `DENY` globally breaks the Settings layout editor's live preview iframe.
8. **Missing `/agent/api/*` -> `/api/*` pre-routing rewrite on local HTTP only** (`Program.cs:350-355`): Breaks all API calls from the `/panel/` live preview; MUST NOT apply on USB or LAN ports.
9. **Missing `302 /panel/` redirect or serving `fonts/OFL-*.txt`** (`Program.cs:489`; `PanelFiles.cs:10-12`; `PanelFilesTests.cs:19`): `/panel` without trailing slash breaks relative ES module imports; `fonts/` must allow only `.ttf`/`.woff2`.
10. **Using `text/event-stream` comment pings instead of real `event: state` every <= 1.5 s on `/api/stream`** (`StateFrameCache.cs:66-89`; `AgentLink.kt:1054`): Panel falls back to 1 Hz polling after 3 s without `state`, and Android disconnects after 8 s silence.
11. **Non-decimal SSE `id:` or missing initial `: ping\n\n` on `/api/bridge/stream`** (`BridgeApi.cs:230, 265-266`; `AgentStream.kt:189-193`): Android ignores any `id:` not matching `^[0-9]{1,18}$` and relies on the initial ping flush to confirm stream open.
12. **Storing iOS `X-PhoneBox-App` version into Android `UpdateService.AppVersion`** (`RequestGate.cs:25-40, 187-190`): Triggers bogus Android APK update prompts and reinstalls.
13. **Not cancelling SSE / WebSocket tasks on revocation or shutdown** (`Program.cs:1325, 1354`; `BridgeApi.cs:211-219`; `TrackpadHandler.cs:151-163`): Revoked phones keep receiving clipboard/state events and `axum-server` hangs 30 s on restart.
14. **Encoding spaces as `+` or omitting `xmlns`/`viewBox` in pairing QR SVGs** (`Pairing.cs:83-89`; `PairLink.swift:127`; `AgentLink.kt:947`; `settings.html:171, 3545`; `PairingTests.cs:145`): `+` corrupts computer names, missing `xmlns` blanks `<img src="data:image/svg+xml;base64,...">`, missing `viewBox` clips the QR, and a leading `<?xml` fails `StartsWith("<svg")`.
15. **Opening Hermes SQLite with `immutable=1`, write/create flags, or long-lived pooled connections** (`SessionMonitor.Hermes.cs:51-69`): Causes stale/corrupt WAL reads, creates empty DB files, or blocks Hermes WAL checkpoints.
16. **Using `rust-embed` `compression` (`include-flate`)** — permanently pins ~9.6 MB of inflated web assets on the heap, blowing ADR-004's `< 25 MB` idle RSS target.
