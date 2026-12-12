# PhoneBox macOS Rust Port — Architecture Decision Records

This document is the source of truth for the macOS-only Rust port of `PhoneBox.Agent` (`agent/PhoneBox.Agent`). Decisions are numbered in order and never renumbered; changes supersede earlier ADRs.

## ADR-001: Whole-App Server Shape via Axum Front Door
Status: accepted (2026-12-12)
Context: `rust-anything analyze --whole-app` identifies `agent/PhoneBox.Agent` (67,604 LOC, 219 units, `Microsoft.NET.Sdk.Web`) as a `server` exposing 202 HTTP/HTTPS routes across 3 listener classes (local HTTP `:8765`, loopback USB TLS, optional Wi-Fi/Tailscale HTTPS `:8766`). `rust-anything` does not yet support unit-level `dotnet-ffi` bridges for C#.
Decision: Port `PhoneBox.Agent` using the `rust-anything` whole-app workflow: record the original `.NET 10` agent (`app record`), place a Rust `axum` front-door in `rust/app` that proxies unported routes to the original (`app front-door`), wire ported subsystems route-by-route (`app wire`), and remove the `.NET` fallback at the end (`app lift`).
Consequences: The app stays runnable and verifiable against recorded HTTP cases at every step. Original C# code in `agent/` remains read-only as reference.

## ADR-002: macOS-Only Scope — Core + macOS Native Layer First
Status: accepted (2026-12-12)
Context: The repository contains Windows-only (14 files, 3,012 LOC: WinForms, NAudio, WinRT, WSL, Razer/Corsair HID) and Linux-only (7 files, 1,970 LOC: PulseAudio, KWin, KDE, D-Bus) code, plus 44 optional third-party integration files (15,980 LOC: Bambu/Klipper/OctoPrint, MQTTnet, MailKit, Discord, Slack, Steam, Jellyfin, Home Assistant, PhotoFrame, CameraFeeds, LlamaSwap, etc.).
Decision: Exclude Windows-only and Linux-only units completely. Phase 1 targets the cross-platform core + macOS-specific layer (HTTP/SSE gateway, settings & embedded web panel/editor, USB/Wi-Fi TLS pairing, macOS system/GPU/SMC/network/process telemetry, AI coding sessions/quotas/hooks/approvals, Control Deck audio/media/shortcuts/macros, macOS pasteboard/notifications/menu bar). Optional third-party integrations are out of Phase 1 scope (unconfigured routes return compatible empty/disabled responses or proxy during transition) and may be added incrementally later.
Consequences: Cuts out ~21k LOC and eliminates `NAudio`, `Windows.*`, `MQTTnet`, and `MailKit` from Phase 1 critical path.

## ADR-003: Keep Web Panel, Settings UI, and Mobile Apps Unchanged
Status: accepted (2026-12-12)
Context: The panel UI (`android/app/src/main/assets/www/`, ~105k LOC ES modules), desktop settings UI (`settings.html`, `cast.html`, `widgets.json`, `templates.json`, 9.41 MB raw), Android Kotlin shell (`android/`, 6.5k LOC), and experimental iOS SwiftUI app (`ios/`) are platform UI/client layers.
Decision: Keep all JS/HTML frontend assets and Android/iOS client code untouched. The Rust binary embeds compressed web assets (gzip/brotli) and serves `/`, `/panel/*`, `/cast`, `/favicon.ico`, and `/api/catalog` compatibly.
Consequences: Existing Android and iOS PhoneBox apps connect to the Rust agent with zero client changes.

## ADR-004: Stage-2 Native Optimization During Porting
Status: accepted (2026-12-12)
Context: The original `.NET 10` agent has 137 external process-spawn sites and 345 timer/delay sites, keeping idle CPU around ~2.8% of one core on macOS even after recent C# optimizations (#1555, #1620). Simply translating `Process.Start` to `std::process::Command` would leave wakeup and battery overhead high.
Decision: While keeping external HTTP/JSON/config contracts equivalent, implement each ported module using idiomatic native macOS/Rust primitives: coalesced timers, event-driven listeners, direct protocol sockets (ADB server `127.0.0.1:5037`, `usbmuxd`), direct Mach/IOKit/CoreAudio/CoreGraphics APIs, streaming bounded-buffer JSONL parsing, and incremental SSE diffing.
Performance targets (measured on Apple M5 Pro against local `.NET 10` baseline):
- Idle RSS < 25 MB (vs ~90–160 MB .NET)
- Idle CPU < 0.6% of one core (vs ~2.8% .NET)
- macOS Energy Impact < 1.0 (minimal Idle Wakeups/s)
- Cold start < 50 ms, single-platform package < 22 MB
Consequences: Delivers full CPU, memory, and battery benefits without a separate rewrite pass, while `app replay` guarantees API compatibility.

## ADR-005: Compatibility and Equivalence Bar
Status: accepted (2026-12-12)
Context: Existing PhoneBox users have persisted config files, TLS certificates, paired phone credentials, and hook configs. Live telemetry responses include timestamps, ephemeral CPU/memory readings, and map ordering.
Decision:
- Strictly preserve: `config.json`, `usb-phones.json`, `blocked-usb.json`, pinned self-signed TLS certificate & SHA-256 fingerprint format, pairing keys, CLI flags (`--config`, `--port`, `--restart`, `--print-install-dir`, `--write-ignored-usb`, `--write-port`, `--save-port`), HTTP status codes, route paths, and camelCase JSON schema.
- Normalize during replay: timestamps, UUIDs/nonces, live hardware metrics, non-contract JSON key order, internal log formatting, and floating-point values within relative tolerance `1e-6`.
Consequences: Drop-in compatibility with existing configs and paired phones while preventing flaky test noise on live system counters.

## ADR-006: Baseline Acquisition via Local .NET 10 SDK
Status: accepted (2026-12-12)
Context: Host machine (Apple M5 Pro, macOS 27.2.1) lacked `dotnet`. Recording ground-truth behavior (`app record`) and measuring apples-to-apples performance on the exact commit (`926c12b0`) requires building the original `.NET 10` agent locally.
Decision: Install Homebrew `dotnet@10` (keg-only formula, `/opt/homebrew/opt/dotnet@10/bin/dotnet`) to build and run the reference `net10.0` agent, run C# unit tests as needed, record `rust/app-cases/`, and capture the local `.NET 10` performance baseline in `rust/BASELINE.md`.
Consequences: Ground-truth behavioral and performance measurements come from the exact same hardware and source commit.

## ADR-007: Target Architecture, Packaging, and Cutover Strategy
Status: accepted (2026-12-12)
Context: Primary target is Apple Silicon macOS (`aarch64-apple-darwin`). PhoneBox on macOS also ships a menu bar status item (`MacMenuBar.cs`) and `.app`/`.dmg` bundle (`scripts/build.sh`).
Decision:
- Target `aarch64-apple-darwin` first (minimum Rust version: current stable `1.100+`).
- Deliver a standalone Rust daemon binary (`rust/app`) through `app lift` first, then attach the native macOS menu bar status item and `PhoneBox.app` / `.dmg` packaging in the final wave.
- Checkpoint cadence: stop and report after Baseline + Front-Door, and after each Wave (passing `app replay` rate, fallback rate, and measured RSS/CPU/wakeups delta).
- Cutover: run Rust agent side-by-side with isolated `--config` and `--port` until verified; keep `agent/` in place as reference.
Consequences: Zero disruption to default user config during development; clear go/no-go gates at every milestone.
