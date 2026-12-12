# PhoneBox Rust Port — Domain Glossary

Maps original C# (`PhoneBox.Agent`) domain terms, files, and wire concepts to consistent Rust names across all crates and modules in `rust/`. Add new terms as waves progress.

| Domain Term | Meaning | Original C# Location | Rust Name / Module |
|---|---|---|---|
| **Agent** | Desktop daemon serving panel API, settings UI, telemetry, and device links | `agent/PhoneBox.Agent/Program.cs` | `phonebox-app` (`rust/app`) |
| **Config / ConfigStore** | Persisted settings (`config.json`), defaults, atomic read/write, generated Wi-Fi token | `Config.cs`, `AppearanceConfig.cs`, `config.default.macos.json` | `config::ConfigStore`, `config::AgentConfig` |
| **AgentEndpoint** | Local HTTP port resolution (`--port` > saved port > `8765`), single-instance lock | `AgentEndpoint.cs`, `HookPorts.cs`, `InstallerPort.cs` | `endpoint::AgentEndpoint` |
| **AppPaths** | OS config directory, install dir, file permission restriction (`0600`), ignored USB list | `AppPaths.cs` | `paths::AppPaths` |
| **UsbLink** | Loopback HTTPS listener on ephemeral port reached by phone via `adb reverse` + USB key | `UsbLink.cs`, `AdbReverse.cs` | `transport::usb::UsbLink`, `adb::AdbBridge` |
| **Lan / Wi-Fi Link** | Optional `0.0.0.0:8766` HTTPS listener with pinned self-signed cert & paired token | `Lan.cs`, `PairingCodes.cs`, `OneTimeCode.cs` | `transport::lan::LanTls`, `pairing::PairingStore` |
| **IosUsbBridge** | Cable relay to experimental iOS companion via macOS `usbmuxd` | `IosUsbBridge.cs` | `transport::ios_usb::IosUsbBridge` |
| **Panel Assets** | Embedded static files served at `/panel/*`, `/`, `/cast`, `/api/catalog` (`www/`, `widgets.json`, `templates.json`) | `PhoneBox.Agent.csproj` (`EmbeddedResource`) | `assets::EmbeddedAssets` |
| **Live Stream (SSE)** | Server-Sent Events stream (`/api/stream`) pushing coalesced state frames, page changes, prompts, notifications | `Program.cs`, `StateSignal.cs` | `stream::EventHub` |
| **PushStore** | In-memory / webhook-driven key-value store (`/api/push/{key}`) and toast notifications (`/api/notify`) | `PushStore.cs` | `push::PushStore` |
| **SystemMonitor** | Host CPU, RAM, swap, disks, network, GPU, SMC temps; demand-sampled only when active | `SystemMonitor.cs`, `Unix/UnixSystem.cs`, `Unix/AppleGpu.cs`, `Unix/AppleSmc.cs`, `Unix/MacNetwork.cs` | `telemetry::SystemMonitor` |
| **ProcessMonitor / AppCatalog** | Top CPU/RAM processes (`/api/procs*`) and installed macOS `.app` catalog (`/api/apps*`) | `ProcessMonitor.cs`, `AppCatalog.cs` | `telemetry::ProcessMonitor`, `apps::MacAppCatalog` |
| **SessionMonitor** | Local AI coding agent session watcher (Claude Code, Codex, OpenCode, Cursor, Antigravity, Pi, WorkBuddy, etc.) | `SessionMonitor.cs`, `SessionMonitor.*.cs` | `ai::sessions::SessionMonitor` |
| **QuotaMonitor** | AI provider quota & burn-rate tracker (`/api/quotas`) | `QuotaMonitor.cs`, `QuotaMonitor.*.cs` | `ai::quotas::QuotaMonitor` |
| **ApprovalStore / Hooks** | Phone-side Allow/Deny prompts & hook lifecycle for AI coding agents (`/api/approvals*`, `/api/*/hook`) | `ApprovalStore.cs`, `ClaudeHook.cs`, `CodexHook.cs`, `WorkBuddyHook.cs`, etc. | `ai::approvals::ApprovalStore`, `ai::hooks` |
| **ControlDeck** | Touch deck commands, shortcuts, macros, volume, audio meters, Now Playing media | `ControlDeck.cs`, `Shortcuts.cs`, `MacroFlow.cs`, `Unix/AudioControl.cs`, `Unix/MediaMonitor.cs`, `Unix/MacAudioProbe.cs`, `Unix/MacMediaStream.cs` | `deck::ControlDeck`, `macos::audio`, `macos::media` |
| **Phone Bridge (macOS)** | Clipboard sync & macOS notification relay between Mac and paired phone | `ClipboardBridge.cs`, `NotificationBridge.cs`, `Unix/MacPasteboard.*`, `Unix/MacAppNotifier.cs` | `bridge::ClipboardBridge`, `bridge::NotificationBridge` |
| **MacMenuBar** | macOS NSStatusItem menu bar icon & quick actions | `Unix/MacMenuBar.cs` | `macos::menubar::StatusItem` |
| **Front Door** | Temporary Rust `axum` gateway in `rust/app` proxying unported routes to original `.NET 10` agent until `app lift` | `rust/app` | `rust/app` (`phonebox-front-door`) |
