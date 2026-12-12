# PhoneBox macOS Rust Agent

## Current verification

Start with the [P2 multi-panel measurements](../docs/p2-20261212/README.md) for stream backpressure,
mobile delivery, protocol tests and the current review workflow. Run the macOS checks in
[CONTRIBUTING.md](../CONTRIBUTING.md#rust-review-responsibilities) from a separate checkout.

Use the [P1 verification guide](../docs/p1-20261212/README.md) and
[measured comparison](../docs/p1-20261212/report.html) for the preceding P1 scope.
The [P0 release guide](../docs/p0-20261212/README.md) describes the separate Rust download channel.
Both local builds use version 0.11.0. Identify them by their binary SHA-256 values in
[raw.json](../docs/p1-20261212/raw.json).

The macOS build job checks all 12 Cargo manifests and runs the packaged Agent against
[required synthetic cases](contracts/macos.json). The first usable CPU sample must arrive
within 1.2 seconds at P95 over 30 subscriptions. Historical recordings in ignored directories
are optional local comparisons. They are outside the scope of this gate.

## Historical delivery summary (Wave 6)

## Scope of the recorded results

The measurements and packaged artifacts below are from the Wave 6 build. The current source includes
later changes to configuration persistence, phone access, event replay, push storage and battery reporting.
Rebuild before deploying these changes.

## Delivery Status
- **Date**: 2026-12-12
- **Phase**: **All 6 Waves (`M0` + `W1`–`W6`) Complete** — `PhoneBox.Agent` has been migrated for macOS (`aarch64-apple-darwin`) to a standalone pure Rust server binary + native `PhoneBox.app` menu bar bundle + verified `.dmg` disk image, with **zero `.NET` runtime dependency** and **0 edits to `agent/`**.
- The original Wave 6 run recorded 245 of 251 matching responses. The [saved replay report](app-cases/replay-report.md) records 247 of 251 and zero fallbacks. Those results cover the recorded cases only.
- **Automated Verification**:
  - **64/64 unit tests** passing across all 11 Rust crates (`pb-assets`, `pb-gate`, `pb-config`, `pb-push`, `pb-tls`, `pb-pair`, `pb-bridge`, `pb-sys`, `pb-ai`, `pb-mac`, `app`).
  - `cargo clippy --all-targets -- -D warnings`: **0 warnings**.
  - Upstream `tools/smoke-agent.py`: **100% PASS** (version, telemetry, widgets, foreign Origin 403, USB TLS 401/403, settings secret redaction & preservation, MQTT redaction, shortcut icon upload lifecycle, clean `SIGTERM` shutdown).
  - Upstream `tools/check-macos-dmg.sh`: **`PASS: PhoneBox-0.11.0-arm64.dmg`** (`codesign --verify --deep --strict`, matching designated requirements, icon/Info.plist checks, and `smoke-agent.py` executed from the mounted read-only `.dmg`).

## Deliverables
- Standalone stripped CLI / LaunchAgent binary: [rust/dist/publish/PhoneBoxAgent](dist/publish/PhoneBoxAgent) (`10.14 MB`, ad-hoc signed with `net.oxog.phonebox.agent`)
- Native macOS Menu Bar app bundle: `rust/dist/PhoneBox.app` (`10 MB`, `LSUIElement = true`, event-driven `NSStatusItem` + `NSMenuDelegate` + `MacLoginItem`)
- Verified macOS disk image: [rust/dist/PhoneBox-0.11.0-arm64.dmg](dist/PhoneBox-0.11.0-arm64.dmg) (`6.3 MB`)
- Packaging script: [rust/package-macos.sh](package-macos.sh)
- Cutover & rollback script (read-only by default): [rust/cutover.sh](cutover.sh)
- Final benchmark comparison: [rust/BASELINE.md](BASELINE.md) ([baseline-rust.json](baseline-rust.json) vs [baseline-dotnet.json](baseline-dotnet.json))

## Key Measured Gains vs `.NET 10` (Apple M5 Pro)
- **Binary size**: `116.28 MB` → **`10.14 MB`** (**-91.3%**, DMG **`6.3 MB`**)
- **Cold start (median)**: `1,159.1 ms` → **`25.5 ms`** (**45.5× faster**, **-97.8%**)
- **Idle CPU**: `2.61%` → **`0.01%`** (**-99.6%**)
- **Idle RSS / Physical MEM**: `141.31 MB / 105.03 MB` → **`14.53 MB / 5.39 MB`** (**-89.7% / -94.9%**)
- **Idle Wakeups/s**: `10.3/s` → **`0.0/s`** (**-100%**)
- **Idle Power Score**: `2.61` → **`0.01`** (**-99.6%**)
- **Active CPU / Power**: `10.41% / 10.43` → **`0.64% / 0.64`** (**-93.9%**, **16.3× lower**)
- **Active RSS / Physical MEM**: `168.86 MB / 129.57 MB` → **`22.37 MB / 9.50 MB`** (**-86.8% / -92.7%**)
- **Menu Bar (`PhoneBox.app`) Idle**: `0.02%` CPU, `0.00/s` wakeups, `0.02` Power, `16 MB` physical MEM

## Pointers
- Migration tracker: [MAP.md](MAP.md)
- Generated crate map: [PORT_MAP.md](PORT_MAP.md)
- Architecture Decision Records: [DECISIONS.md](DECISIONS.md)
- Domain glossary: [GLOSSARY.md](GLOSSARY.md)
- Last replay report: [app-cases/replay-report.md](app-cases/replay-report.md)
