# PhoneBox for iOS (experimental)

PhoneBox renders the desktop agent's pages and cards in SwiftUI on iOS and iPadOS 15 or later.
The Xcode project builds from the iOS directory alone. The app has no embedded browser or web assets.

## Requirements

- macOS with Xcode 16 or newer (iOS 15+ simulator or device; this includes iPhone 8, whose latest iOS is 16)
- [XcodeGen](https://github.com/yonaskolb/XcodeGen) (`brew install xcodegen`)
- The desktop agent with **Wi-Fi & Tailscale** enabled, and the phone on the same Wi-Fi or Tailscale network
  for the first pairing (USB reuses that pairing)
- For USB: the desktop agent running, with usbmuxd (Apple Mobile Device Support on Windows, libimobiledevice
  on Linux; macOS has it built in)

On Linux (including Arch) you cannot build this locally; use the GitHub Actions workflow below, or a Mac.

## Build

```sh
brew install xcodegen
cd ios/PhoneBox
xcodegen generate
open PhoneBox.xcodeproj
```

Choose the **PhoneBox** scheme and an iPhone simulator, then Run. From the command line:

```sh
cd ios/PhoneBox
xcodegen generate
xcodebuild \
  -project PhoneBox.xcodeproj \
  -scheme PhoneBox \
  -configuration Debug \
  -sdk iphonesimulator \
  -destination 'generic/platform=iOS Simulator' \
  -derivedDataPath build \
  CODE_SIGNING_ALLOWED=NO \
  build
```

The app is at `build/Build/Products/Debug-iphonesimulator/PhoneBox.app`.

For a physical device, open the project in Xcode, select your team under **Signing & Capabilities**, pick the
device and Run. The generated `Info.plist` includes the camera, local network, microphone and speech recognition usage descriptions.

The Xcode project, the generated `Support/Info.plist` and the build directory are ignored by git; `project.yml`
is the checked-in definition.

### Tests without Xcode

`PhoneBoxKit` is a small Swift package for pairing, panel data and scheduling, so the tests need only a Swift
toolchain (the macOS workflow runs them):

```sh
swift test --package-path ios/PhoneBox/PhoneBoxKit
```

Tests cover pairing links, private addresses, certificate check codes, USB handshakes, event parsing and
replay, page layout, stacked cards and time calculations.

## GitHub Actions

[`.github/workflows/ios.yml`](../../.github/workflows/ios.yml) runs on `macos-15` for changes under `ios/`
or to the workflow itself, and manually via **workflow_dispatch**:

1. `swift test --package-path ios/PhoneBox/PhoneBoxKit`
2. `xcodegen generate`
3. `xcodebuild … -destination 'generic/platform=iOS Simulator'`
4. checks the app bundle for web assets and its binaries for direct WebKit dependencies
5. uploads `PhoneBox.app` as the `phonebox-ios-simulator` artifact

The simulator app is unsigned (`CODE_SIGNING_ALLOWED=NO`); it is a build check, not a distributable app.

## Pairing

1. On the computer, open PhoneBox settings (tray icon, or <http://127.0.0.1:8765>) and turn on
   **General → Wi-Fi & Tailscale → Let the phone connect without the USB cable**, then Save and restart the
   agent if asked.
2. Choose **Pair a phone over Wi-Fi**. The settings page shows a QR code, the computer's name and a short
   check code (the first 8 hex characters of the TLS certificate fingerprint, e.g. `A1B2 C3D4`).
3. In the iOS app, tap **Scan the pairing QR code** and scan it. On the Simulator (no camera) use
   **Paste a pairing link** instead.
4. Confirm the computer's name and that the app's check code matches the one on the computer, then tap
   **Pair**.

The app then verifies the computer's TLS certificate against the fingerprint from the QR code, sends the
one-time pairing code to `POST /api/pair/claim`, checks the fingerprint in the answer again, and stores the
computer's name, addresses, port, certificate fingerprint and token in the iOS Keychain. Codes work once and
expire after five minutes.

iOS asks for **Local Network** access the first time; allow it, or every request to a LAN address fails.
Tailscale addresses (100.64/10) and LAN addresses (10/8, 172.16/12, 192.168/16) are the only ones the app
accepts from a pairing link.

The panel's options button (top-right `⋯`) shows the paired computer, its fingerprint and check code, the
USB state, and offers **Forget this computer**, which deletes the Keychain item.

The pairing screens use compact-width spacing on iPhones and scroll vertically on shorter displays such as the
iPhone 8's 375 × 667 point screen.

## USB cable

iOS has no `adb reverse`: usbmuxd only lets the computer open connections *into* the phone. The direction is
therefore inverted — the app listens on loopback and the desktop agent dials in — and the panel's HTTPS
session runs over that pipe instead of Wi-Fi:

1. Pair over Wi-Fi or Tailscale once. USB reuses the pairing's certificate and token.
2. Keep the agent running with **Wi-Fi & Tailscale** enabled (for the certificate and token; the network
   itself is not used), connect the iPhone, unlock it and tap **Trust**.
3. Open the panel. The agent finds the phone through usbmuxd on its own and keeps a pool of authenticated
   pipes; there is no helper or `iproxy` to run. The options sheet shows **USB cable: Connected**.

The app accepts a pipe on `127.0.0.1:8765` only after the agent answers a fresh nonce with
`HMAC-SHA256(token, nonce)`, so the token itself never crosses the cable and another app on the phone cannot
join the pool. Each pipe carries one TLS session end to end to the agent's Wi-Fi HTTPS port, so the same
certificate pin and Bearer token apply; the agent only moves ciphertext. `127.0.0.1:8767` (the address
`AgentClient` uses) listens only while a pipe is authenticated, so with no cable the app goes straight to
Wi-Fi.

The app must stay in the foreground. There is no USB-only pairing. The agent needs usbmuxd — Apple Mobile
Device Support on Windows (installed with iTunes or Apple Devices), libimobiledevice on Linux, or the system
daemon on macOS — and retries quietly when no iPhone is attached. The agent reserves a connection attempt
for each attached USB device when the pool has room, and favors the last working phone for spare connections.

## Native panel

The paired computer supplies the page layout and widget settings. `PanelView` uses a SwiftUI page view
and positions cards in a grid sized to the available space. `PanelModel` keeps the page selection, rotation
and night schedule. Cards subscribe to the feeds they use. A metric update can redraw a chart while other
cards keep their contents. SwiftUI Canvas draws the charts.

`AgentClient` uses the authenticated USB relay or paired Wi-Fi/Tailscale addresses. The panel uses a
pinned event stream, polls if updates stop and requests missed events after reconnecting. External public
feeds use separate requests without the pairing token. The app reports its battery and viewport size to
the agent. iOS does not expose battery temperature or the physical charger type.

### Integration cards

Each service uses its own response fields and controls. OBS cards share in-flight state requests. Spotify
has queue controls, a paged library and favorites. Plex and Jellyfin use their own queue and playback
models. Discord, Steam, Slack, Trello, Gitea, GitHub Stars, mail and Hermes read their respective snapshots.
Home Assistant entities, MQTT actions and printer cameras use the settings of the current widget.
Commands go to the paired computer, which checks permissions and platform support.

Dictation and Home Assistant voice input request microphone and speech recognition access on the first tap. Review
the transcript and tap Send to submit it. With offline recognition enabled, an unsupported language or
device falls back to typing. Otherwise Apple may process speech. Reply playback follows the TTS setting.

### Live integration checks

See [the native integration audit](INTEGRATION_AUDIT.md) for the read-only check against a running local Agent. The app always requires a real pairing.

## Security notes

- The agent's certificate is self-signed, so identity is the SHA-256 pin from the pairing link. A connection is
  accepted only when the leaf certificate matches it; otherwise the handshake is cancelled and no pairing code
  or request body is sent. There is no fallback to the system trust store.
- No App Transport Security exception is declared. TLS is never disabled globally and no broad arbitrary-load
  exception exists.
- The answer's `fingerprint` is compared with the link's before the token is stored; a mismatch discards the
  token and shows an error.
- Pairing only happens after the user confirms the computer name and check code.
- The Keychain item uses `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly` (not migrated by backups) and is
  the only storage for the token. Nothing is logged.

## Current limitations

- **Several computers, one on screen.** Pair more from the panel's `⋯` → **Pair another computer**; the list there
  shows a computer when tapped (your pick) and swipes one away to forget it. When the computer on screen has answered
  nothing for 30 s, the app asks the others on their Wi-Fi/Tailscale addresses (backing off up to a minute while
  nobody answers) and shows the first that answers; while it shows another computer than your pick, it asks the pick
  every 15 s and goes back to it once it answers. A dual-boot PC paired once from each operating system therefore
  follows whichever one is running. A request is never resent to another computer.
- **USB needs a first pairing over Wi-Fi/Tailscale and the desktop agent.** There is no USB-only pairing. The
  agent must be running with its Wi-Fi listener enabled (for the certificate and token it lends to USB) and
  needs usbmuxd: Apple Mobile Device Support on Windows, libimobiledevice on Linux, built in on macOS. Without
  an iPhone it retries quietly. One iPhone at a time; the agent keeps 12 pipes.
- **The USB pool is fixed (12 pipes).** Each pipe carries one keep-alive TLS connection; a request waits up to
  3 s for a free pipe, then fails rather than being retried, so a command is never sent twice.
- Web dashboards with links open in the external browser. The app does not execute embedded HTML or scripts.
- Local counters and checklists start with fresh app storage. Data from the old web panel stays separate.
- Timers and alarm notifications run while the panel is in the foreground.
- The panel does not force landscape on iPhone; every orientation is allowed and the panel lays itself out.
- The app is a foreground panel. iOS suspends it in the background; polling resumes when it is frontmost.
- PhoneBox registers the `phonebox://` pairing URL scheme on iOS. The pairing website and apps that pass a
`phonebox://pair?...` link can open the app and show the check-code confirmation.
- There is no automatic update mechanism, App Store release or TestFlight build.

## Layout

```
ios/PhoneBox/
├── project.yml                 XcodeGen definition
├── PhoneBoxKit/                pairing, layout, scheduling and tests (Swift package)
└── PhoneBox/
    ├── PhoneBoxApp.swift       app entry point
    ├── RootView.swift          panel shell and computer options
    ├── UnpairedView.swift      unpaired screen, QR and paste flows
    ├── PairConfirmationView.swift
    ├── Pairing/                claim flow, Keychain-backed store, QR scanner
    ├── Networking/             pinned URLSession, agent client, device headers
    ├── USB/                    loopback USB relay (nonce-authenticated pipes)
    └── Panel/                  SwiftUI pages, cards, feeds and controls
```

The computer side lives in the agent: `agent/PhoneBox.Agent/IosUsbBridge.cs` speaks usbmuxd directly and
starts with the agent.
