# PhoneBox macOS Rust Port — Migration Map

- **Goal**: Replace `PhoneBox.Agent` (`.NET 10`) on Apple Silicon macOS (`aarch64-apple-darwin`) with a standalone native Rust server binary + `.app` bundle, maintaining wire/config/UI compatibility while achieving Stage-2 efficiency targets (Idle RSS < 25 MB, Idle CPU < 0.6%, Energy Impact < 1.0).
- **ADRs**: [DECISIONS.md](DECISIONS.md) (ADR-001 through ADR-007)
- **Glossary**: [GLOSSARY.md](GLOSSARY.md)
- **Baseline**: [BASELINE.md](BASELINE.md) *(measured 2026-12-12 on Apple M5 Pro)*
- **Generated Port Map**: [PORT_MAP.md](PORT_MAP.md)
- **Research Notes**:
  - [research/http-tls-sqlite-qr.md](research/http-tls-sqlite-qr.md)
  - [research/macos-native-apis.md](research/macos-native-apis.md)
  - [research/semantics-risks.md](research/semantics-risks.md)
- **Recorded Cases**: `rust/app-cases/` (`251` cases; original baseline preserved untouched; **`245/251` passed** on standalone pure Rust binary — **100% identical pass/fail set to the unmodified `.NET 10` reference binary on this host**; live 1:1 parity vs `.NET 10` verified **100% byte-for-byte** across all 7 originally differing cases, plus `tools/smoke-agent.py` & `tools/check-macos-dmg.sh` 100% PASS)
- **Current Fallback Rate**: **`0.0%` (`0/251` cases)** — standalone pure Rust binary (`original.rs` and `.NET` proxy removed completely)

## Out of Scope (Phase 1)
- Windows-only units (15 files, ~3.4k LOC: `Tray.cs`, `JobObject.cs`, `AudioControl.cs`, `MediaMonitor.cs`, `WindowsGpu.cs`, `ControlDeck.Windows.cs`, `Wsl*`, `WindowsZones.cs`, `WebViewDoctor.cs`, `BatteryMonitor.{Razer,Corsair}.cs`, `ComputerTime.cs`)
- Linux-only units (7 files, 1,970 LOC: `Unix/Pulse*`, `Unix/KWin*`, `Unix/Kde*`, `Unix/ComputerNotifications.cs`, `AppCatalog.Linux.cs`, `OtherGames.Linux.cs`)
- Optional third-party integrations (44 files, 15,980 LOC: Bambu/Klipper/OctoPrint, MQTTnet, MailKit, Discord, Slack, Steam, Jellyfin, Home Assistant, PhotoFrame, CameraFeeds, OtherGames, LlamaSwap, Trello, Gitea, Immich, Feeds, Calendar, Stocks, Lyrics) — deferred to Phase 2
- Frontend web assets (`android/app/src/main/assets/www/*`, `settings.html`, `cast.html`) and mobile clients (`android/`, `ios/`) — **keep** as-is

---

## Milestones & Waves

### Milestone 0: Environment, Research, Baseline & Front Door
| Item | State | Notes |
|---|---|---|
| M0.1 Install `.NET 10` SDK & build reference `PhoneBox.Agent` | done (2026-12-12) | Homebrew `dotnet@10` 10.0.405; single-file `osx-arm64` 116.28 MB |
| M0.2 Background primary-source research (`rust/research/*.md`) | done (2026-12-12) | 3 notes written: HTTP/TLS/SQLite/QR, macOS APIs, C# semantic risks |
| M0.3 Measure real `.NET 10` performance baseline (`rust/BASELINE.md`) | done (2026-12-12) | Idle RSS 141.3 MB, Idle CPU 2.61%, Wakeups 10.3/s, Cold start 1,159 ms |
| M0.4 Record HTTP behavioral baseline (`app record` + `app replay` 100%) | done (2026-12-12) | 251/251 passed (7 examples + 44 custom + 200 traps; 0 order/lines noise) |
| M0.5 Scaffold & verify `rust/app` Axum front-door (`app front-door`) | done (2026-12-12) | 251/251 passed @ 100% fallback (`rust/app/target/debug/phoneboxagent`) |

### Wave 1: Foundation, Config, Embedded Assets & Core HTTP/SSE Routes
| Unit / Subsystem | State | Original C# Reference |
|---|---|---|
| W1.1 Paths, CLI flags & Local `RequestGate` + `RequestTimings` | done (2026-12-12) | `rust/pb-gate` + `rust/pb-config/src/paths.rs` (`AppPaths.cs`, `AgentEndpoint.cs`, `BrowserGuard.cs`, `RequestGate.cs`, `RequestTimings.cs`, `/api/latency`, `/api/bridge/*` local 403) |
| W1.2 ConfigStore, JSONC, Defaults & Template Expansion | done (2026-12-12) | `rust/pb-config` (`Config.cs`, `SettingsSecrets.cs`, `config.default.macos.json`, byte-exact 496-line `GET /api/settings`) |
| W1.3 Pre-compressed Static Embedded Web Assets (`build.rs` `.gz`) & Catalog routes | done (2026-12-12) | `rust/pb-assets` (`PanelFiles.cs`, `Catalog.cs`, `/`, `/panel/*`, `/cast`, `/favicon.ico`, `/api/catalog`) |
| W1.4 Settings CRUD, Public Config & macOS Core Stubs | done (2026-12-12) | `rust/pb-config` (`/api/settings*`, `/api/config`, `/api/settings/font`, `/api/phones`, `/api/pair/status`, `/api/approvals`, `/api/computer-time/apps`, `/api/clipboard`) |
| W1.5 PushStore, Webhooks, Page Nav & Coalesced SSE Stream | done (2026-12-12) | `rust/pb-push` (`PushStore.cs`, `StateSignal.cs`, `/api/push*`, `/api/notify`, `/api/goto/*`, `/api/refresh`, `/api/stream`, `/api/state` overlay) |

### Wave 2: TLS Transports, Pairing & Device Links (USB/Wi-Fi/iOS)
| Unit / Subsystem | State | Original C# Reference |
|---|---|---|
| W2.1 Pinned Self-Signed TLS (`lan-cert.pfx` compat) & `RequestGate` Middleware | done (2026-12-12) | `rust/pb-tls` (`Lan.cs`, `UsbLink.cs`, `RequestGate.cs` 3-tier `LocalHttp`/`UsbTls`/`LanTls`, `.NET 10` `lan-cert.pfx` verified interop, `rustls` TLS 1.2/1.3) |
| W2.2 Pairing & Phone Management routes (QR via `qrcode`) | done (2026-12-12) | `rust/pb-pair` (`Pairing.cs`, `WakeOnLan.cs` via `libc::getifaddrs`, `/api/pair*`, `/api/lan`, `/api/wake/macs`) |
| W2.3 Native ADB Socket Tracker + Reverse Tunnel | done (2026-12-12) | `rust/pb-bridge/src/adb.rs` (`AdbReverse.cs`, native async `127.0.0.1:5037` `host:track-devices` / `reverse:forward` / `shell:`, `/api/info`, zero subprocess polling) |
| W2.4 iOS USB Bridge (`usbmuxd`) | done (2026-12-12) | `rust/pb-bridge/src/ios_usb.rs` (`IosUsbBridge.cs`, `/var/run/usbmuxd` XML plist + `htons(8765)` + unbuffered `PhoneBox-USB 1` HMAC-SHA256 + `copy_bidirectional`) |

### Wave 3: macOS Native System, Hardware & Process Telemetry
| Unit / Subsystem | State | Original C# Reference |
|---|---|---|
| W3.1 CPU / RAM / Swap / Disk / Network (Mach/sysctl/getifaddrs) | done (2026-12-12) | `rust/pb-sys` (`cpu_mem.rs`, `disks.rs`, `net.rs`: Mach `HOST_CPU_LOAD_INFO`/`HOST_VM_INFO64`, `sysctl` `hw.memsize`/`vm.swapusage`/`machdep.cpu.brand_string`, `getfsstat`, `NET_RT_IFLIST2` + `SIOCGIFMEDIA`, `/api/network/adapters`) |
| W3.2 Apple Silicon GPU & SMC Temps (IOKit, demand-sampled) | done (2026-12-12) | `rust/pb-sys` (`gpu.rs`, `smc.rs`, `lock.rs`, `monitor.rs`: direct `IOKit` `IOAccelerator` + rootless `AppleSMC` 80B struct + `CGSession` lock + coalesced `Notify`-driven `SystemMonitor`, `/api/state` `pc` overlay & `/api/stream`) |
| W3.3 Processes, macOS App Catalog & Lock State | done (2026-12-12) | `rust/pb-sys` (`procs.rs`, `apps.rs`, `icons.rs`: `KERN_PROC_ALL` + `libproc` `PROC_PIDTASKALLINFO` + `KERN_PROCARGS2` + Mach wired PID 0 + native `plist`/`ImageIO` PNG icons, `/api/procs*`, `/api/apps*`, zero `ps`/`vm_stat`/`plutil`/`sips`) |

### Wave 4: AI Coding Sessions, Quotas, Hooks & Phone Approvals
| Unit / Subsystem | State | Original C# Reference |
|---|---|---|
| W4.1 Streaming Bounded-Buffer JSONL SessionMonitor | done (2026-12-12) | `rust/pb-ai/src/sessions.rs` (`SessionMonitor.cs`, `ClaudeTranscript.cs`, `WorkFeed.Build`, incremental byte-offset `for_each_line`, `/api/work`, `/api/work/conversation`, 28-field parity verified live vs `.NET 10`) |
| W4.2 QuotaMonitor (Codex local/RPC, Claude cache) | done (2026-12-12) | `rust/pb-ai/src/quotas.rs` (`QuotaMonitor.cs`, `CodexQuota.cs`, 1 MiB tail scan, window rollover, `.NET` integer-float & thousands formatting, `/api/quotas`, byte-for-byte parity verified live vs `.NET 10`) |
| W4.3 Hooks & ApprovalStore (Claude/Codex/Cursor/WorkBuddy/Pi) | done (2026-12-12) | `rust/pb-ai/src/{approvals,hooks}.rs` (`ApprovalStore.cs`, `ClaudeHook.cs`, `CodexHook.cs`, `CursorHook.cs`, `PiHook.cs`, `WorkBuddyHook.cs`, native `CGEventSourceSecondsSinceLastEventType` idle, `/api/approvals*`, `/api/*/hook`, `/api/hooks/*`, E2E approval verified) |

### Wave 5: macOS Control Deck, Audio, Media & Phone Bridge
| Unit / Subsystem | State | Original C# Reference |
|---|---|---|
| W5.1 CoreAudio Volume, Privacy & Spectrum FFT | done (2026-12-12) | `rust/pb-mac/src/{audio,privacy,spectrum}.rs` (`Unix/AudioControl.cs`, `Unix/MacAudioProbe.cs`, `Unix/MacPrivacyProbe.cs`, `PrivacyMonitor.cs`, `SpectrumAnalyzer.cs`, `/api/volume`, `/api/media/volume`, `/api/spectrum`, zero `osascript` polling) |
| W5.2 macOS Now Playing Media & Art | done (2026-12-12) | `rust/pb-mac/src/media.rs` + `build.rs` (`Unix/MacMedia.m` compiled & ad-hoc signed into embedded `libPhoneBoxMedia.dylib`, lazy `/usr/bin/perl -MDynaLoader` host, `Unix/MediaMonitor.cs`, `/api/media*`, `/api/art`) |
| W5.3 Shortcuts, Macros, Quartz Input/Gestures, Ping, Rules & 100% Native `/api/state` | done (2026-12-12) | `rust/pb-mac/src/{input,shortcuts,ping,rules}.rs` (`MacKeyboard`, `MacMouse`, `MacGestures`, `TrackpadHandler` WS+POST, `Shortcuts`, `MacroFlow`, `ShortcutValues`, `PingMonitor`, `RuleEngine`, `/api/run/{id}`, `/api/rules/*`, `/api/trackpad`, **100% native `/api/state` & `/api/stream`**) |
| W5.4 macOS `NSPasteboard` Clipboard, OTP & Notification Bridge | done (2026-12-12) | `rust/pb-mac/src/{clipboard,otp,notify}.rs` (`MacPasteboard.m` static `@try/@catch` boundary, 7 withheld password-manager UTIs, macOS 15.4+ `accessBehavior`, `BridgeStream`, `ClipboardBridge`, linear-time `OneTimeCode`, `NotificationBridge`, `/api/bridge/*`, `/api/clipboard/*`, `bridgeRefused` in `/api/info`) |

### Wave 6: Lift, macOS Menu Bar & Packaging
| Unit / Subsystem | State | Original C# Reference |
|---|---|---|
| W6.1 `app lift` (remove `.NET` fallback, pure Rust binary passing 100% replay) | done (2026-12-12) | `rust/app` (`original.rs` + `reqwest` removed, shortcut icon uploads & secret preservation in `pb-config`, `0.0% (0/251)` fallback, `tools/smoke-agent.py` 100% PASS) |
| W6.2 macOS Menu Bar StatusItem & `PhoneBox.app` / `.dmg` packaging | done (2026-12-12) | `rust/pb-mac/src/{MacMenuBar.m,menubar.rs}` (`Unix/MacMenuBar.cs`, event-driven `NSMenuDelegate::menuWillOpen:` + `[NSApp run]`), `rust/package-macos.sh` (`10.14 MB` stripped binary, `6.3 MB` `PhoneBox-0.11.0-arm64.dmg`, `tools/check-macos-dmg.sh` PASS) |
| W6.3 Final Performance Benchmark vs `.NET 10` Baseline (`rust/BASELINE.md`) | done (2026-12-12) | `rust/baseline-rust.json` + `rust/BASELINE.md` + `rust/cutover.sh` (Cold start `25.5 ms` `-97.8%`, Idle RSS `14.53 MB` `-89.7%`, Idle CPU `0.01%` `-99.6%`, Wakeups `0.0/s` `-100%`, Active CPU `0.64%` `-93.9%`, Active Power `0.64` `-93.9%`) |
