# macOS Native Telemetry, OS Bindings & Stage-2 Porting Guide

Primary-source engineering reference for the macOS-only (`aarch64-apple-darwin`) Rust port of `PhoneBox.Agent` (ADR-002, ADR-004, ADR-007). All citations refer to `agent/PhoneBox.Agent/` unless noted.

---

## 1. Current macOS Native APIs, P/Invoke Signatures & Wire Protocols

### 1.1 CPU, Memory, Swap, Uptime & Disks (`Unix/UnixSystem.cs`, `SystemMonitor.cs`)

| Subsystem | Library / Framework | Exact Symbol / Signature & Constants | Citation |
|---|---|---|---|
| Host port | `/usr/lib/libSystem.dylib` | `mach_host_self() -> uint` (cached once in `MacHost`) | `Unix/UnixSystem.cs:194,196` |
| CPU ticks | `libSystem.dylib` | `host_statistics(host, 3 /* HOST_CPU_LOAD_INFO */, int[4], ref count=4)` → `[user, system, idle, nice]`; `idle = ticks[2]`, `total = sum(0..4)` | `Unix/UnixSystem.cs:15-18,197` |
| Page size | `libSystem.dylib` | `host_page_size(host, out nuint)` (16,384 on Apple Silicon; fallback 4096) | `Unix/UnixSystem.cs:45-46,198` |
| RAM usage | `libSystem.dylib` | `host_statistics64(host, 4 /* HOST_VM_INFO64 */, int[104], ref count)`; indices: `[1]=active`, `[3]=wire`, `[22]=purgeable`, `[32]=compressor`, `[35]=internal`; formula `(max(0, internal - purgeable) + wire + compressor) * pageSize` (5 s cache) | `Unix/UnixSystem.cs:38-50,122-128,199` |
| RAM total | `libSystem.dylib` | `sysctlbyname("hw.memsize", out ulong, ref size, NULL, 0)` (cached permanently) | `Unix/UnixSystem.cs:130-137,200-201` |
| Swap usage | `libSystem.dylib` | `sysctlbyname("vm.swapusage", out XswUsage, ref size, NULL, 0)`; `XswUsage { u64 Total, Avail, Used; u32 PageSize; i32 Encrypted }` (32 bytes, 5 s cache) | `Unix/UnixSystem.cs:76-96,184-192,202-203` |
| Uptime | `libSystem.dylib` | `clock_gettime(6 /* CLOCK_MONOTONIC */, out Timespec { i64 sec, nsec })` — advances during sleep (unlike `CLOCK_UPTIME_RAW` / `TickCount64`), matching `uptime(1)` | `Unix/UnixSystem.cs:144-150,204-207` |
| Disks | .NET `DriveInfo` (`getfsstat`/`statfs`) | Fixed volumes > 2 GiB matching `/` or `/Volumes/*`, deduplicated by `(Total, Free / 1 GiB)` for APFS volume groups, polled every 15 s | `SystemMonitor.cs:114,915-957` |

### 1.2 Apple GPU (`IOAccelerator`) & Apple Silicon SMC (`Unix/AppleGpu.cs`, `Unix/AppleSmc.cs`, `SystemMonitor.cs`)

* **GPU via IOKit + CoreFoundation (`Unix/AppleGpu.cs:19-74,168-225`)**:
  * `IOKit.framework`: `IOServiceMatching("IOAccelerator")`, `IOServiceGetMatchingServices(0, matching, out iter)` (**consumes `matching` even on error**, `:32-33`), `IOIteratorNext`, `IOObjectRelease`, `IOObjectGetClass(entry, byte[128])`, `IORegistryEntryGetRegistryEntryID(entry, out u64)`, `IORegistryEntryCreateCFProperty(entry, cfKey, NULL, 0)`.
  * `CoreFoundation.framework`: `CFStringCreateWithCString` (`0x08000100` UTF-8), `CFGetTypeID`, `CF{String,Data,Dictionary,Number}GetTypeID`, `CFDictionaryGetValue` (**borrowed — do not release**, `:158`), `CFNumberIsFloatType`, `CFNumberGetValue` (`kCFNumberSInt64Type=4`, `kCFNumberFloat64Type=13`), `CFStringGetLength`/`MaximumSizeForEncoding`/`GetCString`, `CFDataGetLength`/`GetBytePtr`, `CFRelease`.
  * Entry keys (`:168-188`): `"IOClass"`, `"model"` (**either `CFString` or NUL-terminated `CFData`**, `:126-142`), `"PerformanceStatistics"` dict containing `"Device Utilization %"` (required), `"Alloc system memory"` (Apple Silicon unified memory bytes), `"inUseVidMemoryBytes"` (Intel/AMD discrete VRAM), `"Temperature(C)"`, `"Total Power(W)"`, `"Fan Speed(%)"`, `"Core Clock(MHz)"`, `"Memory Clock(MHz)"`, `"Fan Speed(RPM)"`.
  * Apple Silicon unified GPUs lack `inUseVidMemoryBytes` and `Temperature(C)`; GPU temp is merged from `AppleSmc` (`SystemMonitor.cs:48,324-332`). Polled every 2 s (`SystemMonitor.cs:336`).
* **CPU/GPU Die Temperature via `AppleSMC` (`Unix/AppleSmc.cs:13-142`, `SystemMonitor.cs:345-380`)**:
  * Guard: macOS + `Arm64` only, rootless on macOS 14+ (`:7-11,29`).
  * `IOKit.framework` + `libSystem.dylib`: `IOServiceMatching("AppleSMC")`, `IOServiceGetMatchingService(0, matching)`, `mach_task_self()`, `IOServiceOpen(service, task, 0, out conn)`, `IOConnectCallStructMethod(conn, 2 /* kSMCHandleYPCEvent */, byte[80], 80, byte[80], ref 80)`, `IOServiceClose`, `IOObjectRelease` (`:133-141`).
  * 80-byte `SMCKeyData_t` offsets (`:15-19,78-118`): `0..4` = FourCC `key` (`u32` LE), `28..32` = `keyInfo.dataSize` (`u32` LE, `1..=32`), `32..36` = `keyInfo.dataType` (`u32` LE; `"flt "` = `0x666C7420`), `40` = `result` (`0` = ok), `42` = `data8` command (`5` read key, `8` read key by index, `9` read key info), `44..48` = `data32` index (`u32` LE), `48..80` = `bytes[32]`.
  * Key discovery (`:76-93`): read `#KEY` (`bytes[0..4]` **big-endian `u32`**, capped at `MaxKeys=4096`), enumerate indices, keep readable `"flt "` (`bytes[0..4]` **little-endian `f32`**, `:98`) keys matching CPU (`Tp*`, `Te*`, `Ts*` **excluding `Ts*P`**) and GPU (`Tg*`) (`:54-59`). Average only finite readings in `(10.0, 150.0]` °C rounded to 0.1°C (`:61-66`).
  * Demand-adaptive polling (`SystemMonitor.cs:356-365`): 2 s when `TempWanted(cfg)`, else 30 s (still waking every 2 s to recheck config).

### 1.3 Network Counters & Interface Discovery (`Unix/MacNetwork.cs`, `SystemMonitor.cs:809-913`, `Lan.cs`)

* **64-bit Rx/Tx Counters (`Unix/MacNetwork.cs:12-128`)**:
  * **Does NOT use `getifaddrs` for counters** (Darwin `getifaddrs` `AF_LINK` `struct if_data` uses 32-bit `ifi_ibytes`/`ifi_obytes` that wrap at 4 GiB).
  * Calls `libSystem.dylib` `sysctl([4 /* CTL_NET */, 17 /* PF_ROUTE */, 0, 0, 6 /* NET_RT_IFLIST2 */, 0], 6, buf, ref len, NULL, 0)` with a reusable 32 KiB buffer (grows 1.25× on `ENOMEM=12`, max 4 MiB) (`:11-45,122-123`).
  * Parses `struct if_msghdr2` (`RTM_IFINFO2 = 18` at `off+3`, `msglen >= 160` at `off+0..2`, `ifm_addrs` at `off+4..8` with `RTA_IFP=0x10`, `ifm_flags` at `off+8..12` with `IFF_UP=0x1`, `ifi_type` at `off+32` [`0x6/0x7`=Ethernet, `0x47`=Wi-Fi, `0x18`=Loopback], **64-bit `ifi_ibytes` at `off+96..104`**, **64-bit `ifi_obytes` at `off+104..112`**) (`:61-104`).
  * Walks `sockaddr` list at `off+160` (rounding each `sa_len` up to 4-byte boundary: `sa_len == 0 ? 4 : (sa_len + 3) & ~3`) to `AF_LINK (18)` `sockaddr_dl` name (`sa+8`, len `sa[5]`) (`:74-86`).
  * Link status via cached `socket(AF_INET=2, SOCK_DGRAM=2, 0)` + **`__ioctl(fd, 0xc02c6938 /* SIOCGIFMEDIA */, byte[44])`** (`:15-16,26,108-127`): checks `IFM_AVALID (0x1) | IFM_ACTIVE (0x2)` at offset `24..28`, falling back to `IFF_RUNNING (0x40)` on `EINVAL (22)` / `ENOTSUP (45)` / `EOPNOTSUPP (102)`.
  * Auto-filter (`SystemMonitor.cs:809-823`): excludes `docker*`, `veth*`, `br-*`, `virbr*`, `utun*`, `awdl*`, `llw*`, virtual/Bluetooth unless named in `config.Ping.Adapters`.
* **`getifaddrs(3)` usage**: Invoked indirectly via .NET `NetworkInterface.GetAllNetworkInterfaces()` in `SystemMonitor.cs:829,885` (`Adapters()` and fallback) and `Lan.cs` (private LAN/Tailscale IPv4 discovery). Rust should use `libc::getifaddrs` (or `if-addrs`) for IP/adapter listing while preserving `NET_RT_IFLIST2` + `SIOCGIFMEDIA` for byte counters.

### 1.4 CoreAudio & CoreMediaIO (`Unix/MacAudioProbe.cs`, `Unix/AudioControl.cs`, `Unix/MacPrivacyProbe.cs`)

* **`CoreAudio.framework` (`Unix/MacAudioProbe.cs:10-43,77-220`)**:
  * `AudioObjectPropertyAddress { u32 Selector, Scope, Element }` (`:20-26`); system object ID = `1`.
  * Functions: `AudioObjectGetPropertyData`, `AudioObjectSetPropertyData`, `AudioObjectIsPropertySettable`, `AudioObjectHasProperty` (`:28-41`), plus `AudioObjectGetPropertyDataSize` (`Unix/MacPrivacyProbe.cs:43-44`).
  * FourCC constants (`MacAudioProbe.cs:12-18`): scopes `'glob'` (`0x676c6f62`), `'outp'` (`0x6f757470`), `'inpt'` (`0x696e7074`); selectors `'dOut'` (default output device), `'lnam'` (CFString device name), `'vmvc'` (VirtualMainVolume — primary, matches System Settings), `'volm'` (scalar volume: element `0`, else channels `1` & `2` with balance-preserving `ScaleChannels`, `:120-135`), `'mute'` (`u32`).
* **Mic/Camera Privacy Probe (`Unix/MacPrivacyProbe.cs:15-205`)** — reads orange/green menu-bar dot state **without requesting Mic/Camera TCC permission**:
  * Mic (macOS 14.2+): `AudioObjectGetPropertyData` on `'prs#'` (`kAudioHardwarePropertyProcessObjectList`), then per-object `'piri'` (`IsRunningInput`), `'ppid'`, `'pbid'` (`BundleID`). Pre-14.2 fallback: `'dev#'` + `'gone'` (`RunningSomewhere`) + `'slay'` (`AudioBufferList`, 8-byte aligned buffer descriptors at offset `8 + i * 16`, `:188-204`).
  * Camera: `CoreMediaIO.framework` `CMIOObjectGetPropertyDataSize` / `CMIOObjectGetPropertyData` on system object `1` for `'dev#'`, `'gone'`, `'lnam'` (`:45-46,83-101`).

### 1.5 MediaRemote / Now Playing (`Unix/MacMediaStream.cs`, `Unix/MacMedia.m`, `Unix/MediaMonitor.cs`, `PhoneBox.Agent.csproj:101-105`)

* **Architecture**: `Unix/MacMedia.m` is compiled with `/usr/bin/clang -dynamiclib -O2 -fobjc-arc -fobjc-exceptions -fblocks -framework Foundation` (`PhoneBox.Agent.csproj:101-105`) into `libPhoneBoxMedia.dylib` (**links Foundation only — never AppKit, zero WindowServer Mach ports**, `MacMedia.m:76,313-314`).
* **macOS 15.4+ Host Process**: `MacMediaStream` launches **one persistent `/usr/bin/perl`** child (`-MDynaLoader -e ...`) that `dlopen`s `libPhoneBoxMedia.dylib` and calls `phonebox_media_run()` (`MacMediaStream.cs:15-27,306-343`). Apple-signed `/usr/bin/perl` retains `MediaRemote` access that third-party binaries are denied on macOS 15.4+. `phonebox_media_path()` uses `dladdr` to report the self-extracted dylib path (`MacMedia.m:49-52`, `MacMediaStream.cs:20-21,299-303`).
* **`MediaRemote.framework` symbols** loaded via `dlopen("/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote", RTLD_NOW | RTLD_LOCAL)` + `dlsym` (`MacMedia.m:9-16,328-338`):
  * `MRMediaRemoteRegisterForNowPlayingNotifications`, `MRMediaRemoteUnregisterForNowPlayingNotifications`
  * `MRMediaRemoteGetNowPlayingInfo`, `MRMediaRemoteGetNowPlayingApplicationIsPlaying`, `MRMediaRemoteGetNowPlayingClient`, `MRMediaRemoteGetNowPlayingApplicationPID`
  * `MRMediaRemoteSendCommand` (`1`=pause, `2`=playpause, `4`=next, `5`=prev, `:244-248`), `MRMediaRemoteSetElapsedTime(double)` (`:242`)
  * `libproc.h` `proc_pidpath(pid, buf, PROC_PIDPATHINFO_MAXSIZE)` resolves `.app/Contents/Info.plist` `CFBundleIdentifier` without AppKit (`MacMedia.m:4,77-89`).
* **Protocol**: NDJSON over stdin/stdout driven by GCD (`dispatch_source_create` on `STDIN_FILENO`/`SIGTERM`/`SIGINT`, `dispatch_group`, `dispatch_main()`, 50 ms notification coalescing, 150 ms post-command refresh, 5 MiB artwork cap) (`MacMedia.m:19,207-271,358-376`). Subscribes to 5 `kMRMediaRemoteNowPlaying*DidChangeNotification` names (`:340-346`).

### 1.6 NSPasteboard (`Unix/MacPasteboard.cs`, `Unix/MacPasteboard.m`, `ClipboardBridge.cs`, `PhoneBox.Agent.csproj:95-99`)

* **Libraries**: `/usr/lib/libobjc.A.dylib`, `AppKit.framework`, plus `libPhoneBoxPasteboard.dylib` compiled from `Unix/MacPasteboard.m` with `-fobjc-exceptions -framework Foundation` (`PhoneBox.Agent.csproj:98`).
* **Exception boundary**: `phonebox_pasteboard_invoke` (`Unix/MacPasteboard.m:10-48`) wraps every `objc_msgSend` in `@try { ... } @catch (NSException *)` so `NSPasteboardCommunicationException` never unwinds across FFI (`MacPasteboard.m:42-46`). Every call pushes/pops `objc_autoreleasePoolPush`/`Pop` (`MacPasteboard.cs:34-35,92-95`).
* **Selectors** (`MacPasteboard.cs:80-227`): `NSPasteboard` (`generalPasteboard`, `pasteboardWithName:`, `changeCount`, `types`, `stringForType:` `"public.utf8-plain-text"`, `clearContents`, `setString:forType:`, macOS 15.4+ `accessBehavior` [`3` = `AlwaysDeny`, guarded by `respondsToSelector:`, `:151-169`], `releaseGlobally`); `NSString` (`initWithBytes:length:encoding:` `NSUTF8StringEncoding=4` to preserve embedded NULs, `length`, `lengthOfBytesUsingEncoding:`, `UTF8String`).
* **Privacy & race defense**: Checks 7 password-manager withheld UTIs (`org.nspasteboard.{Concealed,Transient,AutoGenerated}Type`, `com.agilebits.onepassword`, `de.petermaurer.TransientPasteboardType`, `com.typeit4me.clipping`, `Pasteboard generator type`, `:20-30`) **before and after** reading `stringForType:`, plus a 400 ms settle tick (`ClipboardBridge.cs:16,72-120`) because `changeCount` increments on `clearContents`, not on subsequent `setString:forType:`.

### 1.7 Menu Bar, Notifications, Session Lock & Quartz Input

* **Menu Bar (`Unix/MacMenuBar.cs:23-240`, `Unix/Tray.cs:38-60`)**:
  * Uses `libobjc.A.dylib` (`objc_getClass`, `sel_registerName`, `objc_allocateClassPair`, `objc_registerClassPair`, `class_addMethod`, 7 `objc_msgSend` overloads, `objc_autoreleasePoolPush/Pop`), `libSystem.B.dylib` (`pthread_main_np`), `ApplicationServices` (`CGSessionCopyCurrentDictionary`), `AppKit.framework`.
  * Runs only when `pthread_main_np() != 0` and `CGSessionCopyCurrentDictionary() != NULL` (`:64-71`).
  * Sets `NSApplicationActivationPolicyAccessory (1)`, registers `PhoneBoxMenuTarget` (`menuClicked:`, `closeMenu:` calling `[menu cancelTracking]` across `kCFRunLoopDefaultMode`/`NSEventTrackingRunLoopMode`/`NSModalPanelRunLoopMode`) and `PhoneBoxAppDelegate` (`applicationShouldTerminate:` with 10 s host drain returning `0` on restart else `1`; `applicationShouldHandleReopen:hasVisibleWindows:` opening Settings), creates `NSStatusBar.systemStatusBar.statusItemWithLength:(-1.0)` + `retain`, SF Symbol `"iphone"` template `NSImage` (`:92-212`).
  * Pumps `nextEventMatchingMask:ULONG_MAX untilDate:(+0.5s)` every **500 ms** on the main thread (`:180-191`).
  * Login item (`MacLoginItem`, `:299-327`): writes `~/Library/LaunchAgents/net.oxog.phonebox.app.plist` running `/usr/bin/open -b net.oxog.phonebox.agent`.
* **Notifications (`Unix/MacAppNotifier.cs`, `Unix/notifier.swift`, `Unix/NotifierBundle.cs`, `Unix/OsaScriptNotifier.cs`)**:
  * `notifier.swift:17-92`: `UserNotifications` (`UNUserNotificationCenter.current()`, `requestAuthorization(options: [.alert, .sound])`, `getNotificationSettings`, `UNMutableNotificationContent`, `UNNotificationAttachment` with `public.png` temp file, `UNNotificationRequest` with `"phonebox-" + id`). Currently built on-device via `swiftc` + `sips` + `iconutil` + `codesign` into `<configDir>/notifier/PhoneBox.app` (`MacAppNotifier.cs:157-188`), authorized via `/usr/bin/open -W -n -a PhoneBox.app --args --authorize --result <file>` (`:104-110`), with `OsaScriptNotifier` fallback (`OsaScriptNotifier.cs:11-59`).
* **Session Lock (`SessionLockMonitor.cs:42-85`)**:
  * `CoreGraphics.framework` `CGSessionCopyCurrentDictionary()` + `CoreFoundation` boolean lookup for `"kCGSSessionOnConsoleKey"` (`false` ⇒ locked) and `"CGSSessionScreenIsLocked"` (`true` ⇒ locked), polled every 1 s (`:29,51-53`).
* **Keyboard, Mouse & Gestures (`Unix/MacKeyboard.cs`, `Unix/MacMouse.cs`, `Unix/MacGestures.cs`)**:
  * `ApplicationServices` `AXIsProcessTrusted()` (`MacKeyboard.cs:32,83`, `MacMouse.cs:40,187`) + private `CoreDockSendNotification(CFStringRef, nint)` for `"com.apple.expose.front.awake"` and `"com.apple.showdesktop.awake"` (`MacGestures.cs:179-180,195-220`).
  * `CoreGraphics`: `CGEventCreateKeyboardEvent`, `CGEventKeyboardSetUnicodeString` (≤ 20 UTF-16 units/event, NFC, grapheme-safe), `CGEventSetFlags(ev, 0)`, `CGEventCreate`, `CGEventGetLocation`, `CGEventCreateMouseEvent`, **non-variadic `CGEventCreateScrollWheelEvent2`** (`MacMouse.cs:33-34`), `CGEventSetIntegerValueField` (fields `1`=clickState, `4`=deltaX, `5`=deltaY), `CGEventPost(0 /* kCGHIDEventTap */, ev)`, `CGGetActiveDisplayList`, `CGDisplayBounds`.
* **Misc `libc` P/Invokes**: `realpath`/`free` (`UpdateService.cs:81-82`), `getppid` (`Lan.cs:69-70`), `geteuid`/`access` (`Unix/Sh.cs:59-60`, `ShortcutValues.cs:268-269`).

### 1.8 `usbmuxd` (`/var/run/usbmuxd`) & ADB Server (`127.0.0.1:5037`)

* **`usbmuxd` (`IosUsbBridge.cs:58-394`)**:
  * Connects directly over Unix domain socket `/var/run/usbmuxd` (no `iproxy`).
  * Framing (`:236-260`): 16-byte LE header `[len: u32 (16..=4 MiB), version: u32 = 1 (XML plist), type: u32 = 8 (plist) | 1 (binary result), tag: u32]` + XML plist payload.
  * `ListDevices` (`tag=1`, `:262-271`) → prefers `Properties.ConnectionType == "USB"`, rejects explicit `"Network"`, accepts missing `ConnectionType` (`:286-311`).
  * `Connect` (`tag=2`, `:273-283`) with `DeviceID` and **`PortNumber = htons(8765) = 15650` (`0x3D22`)** (`:69,73`). Result is plist `MessageType=Result, Number=0` or binary LE `u32 == 0` (`:314-330`).
  * Post-connect tunnel (`:125-177,334-366`): reads 1 byte at a time (never over-reading TLS ClientHello) `"PhoneBox-USB 1 <64-hex-nonce>\n"`, writes `"AUTH <hex(HMAC-SHA256(lan.token, nonce))>\n"`, waits for `"GO\n"`, then bidirectionally splices to `127.0.0.1:<lanPort>`.
* **ADB Smart-Socket (`AdbReverse.cs:159,397-486,706-755`)**:
  * Connects TCP `127.0.0.1:5037` (respecting `ANDROID_ADB_SERVER_PORT`, `ANDROID_ADB_SERVER_ADDRESS` loopback, disabled if `ADB_SERVER_SOCKET` or non-local host is set, `:706-720`).
  * Currently uses the raw socket **only** for `"0012host:track-devices"` (`4`-char ASCII hex length prefix + UTF-8 payload; reply `"OKAY"` / `"FAIL"` + 4-hex-len error, then streamed `[4-hex-len][serial\tstate\n...]`, `:159,406-465`). All other ADB actions still spawn `adb` (`:1615-1636`).

---

## 2. Subprocess & Idle-Wakeup Audit → Stage-2 Rust Replacements

### 2.1 External Subprocesses Spawned on macOS

| Tool / Command | Where Spawned (`file:line`) | Cadence / Impact | Stage-2 Rust Replacement |
|---|---|---|---|
| `ps` (×3) + `vm_stat` | `Unix/UnixProc.cs:36,42,109,162`; `QuotaMonitor.Antigravity.cs:890` | Up to 4 spawns / 2 s while Processes active | **`libproc` + `sysctl` + Mach**: `proc_listallpids`, `proc_pidinfo(PROC_PIDTASKALLINFO)` (uid, ppid, rss, user/sys ns), `proc_pidpath`, `sysctl([CTL_KERN, KERN_PROCARGS2, pid])`, and `host_statistics64` wired pages |
| `adb` (reverse, shell, devices -l, connect, disconnect, mdns, kill-server) | `AdbReverse.cs:581-582,677,875-876,905,916,941,1008-1014,1040,1096,1135-1136,1166,1245,1262,1300,1310,1344,1379-1384,1406,1432-1438,1467,1529,1603`; `WifiAdb.cs:102-104,139,141`; `AdbAutoConnect.cs:250` | Connect/reconnect, 60 s recheck, lock sync | **Native async ADB client on `127.0.0.1:5037`**: `host:track-devices-l` (includes `transport_id:` in push stream!), `host:transport:<serial>` + `reverse:list-forward` / `reverse:forward:tcp:8765;tcp:<port>` / `reverse:killforward:tcp:8765` / `shell:<cmd>`, `host:connect:<addr>`, `host:disconnect:<addr>`, `host:mdns:services`, `host:kill`. Keep `adb` binary **only** for `start-server` (on `ECONNREFUSED`), `pair` (SPAKE2/TLS), and `install` |
| `lsof -nP -iTCP:<port> -sTCP:LISTEN -t` | `AdbReverse.cs:821-831` | On hung-ADB watchdog | `libproc` `proc_listallpids` + `proc_pidinfo(PROC_PIDLISTFDS)` + `proc_pidfdinfo(PROC_PIDFDSOCKETINFO)` |
| `osascript` (Frontmost app) | `RuleEngine.cs:527` | Every 1.5 s when front-app rule active (**leaks WindowServer ports!**) | `NSWorkspace::sharedWorkspace().frontmostApplication()` + `NSWorkspaceDidActivateApplicationNotification` (push, 0 spawns) |
| `osascript` (Key combos & playpause) | `KeySender.cs:432,459` | Every shortcut key press | In-process `CGEventCreateKeyboardEvent` + `CGEventSetFlags` + `CGEventPost` (and `MacMediaStream` for `playpause`) |
| `osascript` (Audio fallback) | `Unix/AudioControl.cs:156,210,225` | 10 s–5 min backoff on HDMI/uncontrollable outputs | Pure CoreAudio + `AudioObjectAddPropertyListenerBlock`; drop `osascript` polling |
| `osascript` (Media tabs/position/fallback) | `Unix/MediaMonitor.cs:699,741,798,1052,1088` | Every 5–10 s for Safari/Chrome YT & Spotify/Music position | Keep `MacMedia.m` primary; replace Spotify/Music position & tab queries with in-process `AESendMessage` / ScriptingBridge (or gate behind opt-in) to avoid WindowServer leaks |
| `osascript` (Fallback notification) | `Unix/OsaScriptNotifier.cs:25`; `Unix/Tray.cs:29` | Per notification outside `.app` | Native `UNUserNotificationCenter` inside `PhoneBox.app` (keep `osascript` only as headless CLI fallback) |
| `xcode-select`, `sips` (×7), `iconutil`, `xcrun swiftc -O`, `codesign`, `open -W -n -a`, `PhoneBoxNotifier` | `Unix/MacAppNotifier.cs:83,104,109,175-182,198` | First notification + 1 spawn per notification | **Eliminate runtime Swift compilation completely**: call `UNUserNotificationCenter` in-process inside `PhoneBox.app` (via `objc2-user-notifications`) |
| `ioreg` (HID idle, GPU fallback, HID battery) & `system_profiler` | `ClaudeHook.cs:743`; `SystemMonitor.cs:311,318,389`; `BatteryMonitor.cs:291,304` | Every hook check / 2 s fallback / battery poll | `CGEventSourceSecondsSinceLastEventType(0, u32::MAX)` for idle; direct IOKit `IOServiceMatching` for `IOPCIDevice` & `AppleDeviceManagementHIDEventService` |
| `sysctl` / `vm_stat` | `Unix/UnixSystem.cs:52,79,136,162` | Startup (`brand_string`) + fallbacks | Direct `libc::sysctlbyname("machdep.cpu.brand_string", ...)` and Mach `host_statistics64` |
| `defaults read` (×4) | `Unix/MacGestures.cs:85,150-160` | Every 2 s during gesture use | Direct `CoreFoundation` `CFPreferencesCopyAppValue` for Trackpad/Dock/SymbolicHotKeys domains |
| `pbpaste` / `pbcopy` | `Clipboard.cs:97,108` | On clipboard shortcut/action | Reuse in-process `MacPasteboard` (`NSPasteboard`) |
| `plutil`, `sips`, `qlmanage` | `Unix/UnixProc.cs:556,563`; `AppCatalog.cs:219,224,230`; `Unix/MediaMonitor.cs:724` | App icon / Safari TIFF art conversion | `plist` crate (`Info.plist`), `icns` + `image` (or `ImageIO.framework` for TIFF/ICNS→PNG), and `NSWorkspace::iconForFile:` for `.car` asset-catalog icons |
| `m1ddc`, `nowplaying-cli` | `Unix/MacAudioProbe.cs:236,248-249`; `Unix/MediaMonitor.cs:415,1031` | Optional external fallbacks | Keep `m1ddc` strictly optional (gated by device-change listener); remove `nowplaying-cli` once `MacMedia.m` dylib is bundled |
| `security find-generic-password` | `QuotaMonitor.cs:130`; `VibeQuota.cs:118` | Quota refresh | **Keep `security` CLI or opt-in** (see Keychain ACL trap in §3.2) |
| `/usr/bin/open`, `pmset displaysleepnow` | `Unix/MacMenuBar.cs:244`; `AppCatalog.cs:161`; `Unix/MacGestures.cs:187`; `Shortcuts.cs:29` | Rare user-triggered actions | Optional `NSWorkspace::openURL:` in GUI mode; keeping `/usr/bin/open` & `pmset` has 0 idle cost |
| **`/usr/bin/perl` + `libPhoneBoxMedia.dylib`** | `Unix/MacMediaStream.cs:15,22-27,326-343` | **1 persistent child (~0 idle wakeups)** | **MUST KEEP on macOS 15.4+**: Apple gates `MediaRemote` to Apple-signed host binaries (`MacMediaStream.cs:306-308`). `dispatch_main()` + push notifications costs ~0% CPU when idle |

### 2.2 Idle Wakeup Eliminations (Key to ADR-004 Energy Impact < 1.0)

Even with zero subprocesses, the C# agent burns **~15 idle wakeups/s** from uncoalesced timers that Stage-2 Rust must convert to event-driven primitives:

1. **`ProcessMonitor.cs:89`** (4.0 wakeups/s idle: `Task.Delay(250)` spin-checking `_lastRequest`) → block indefinitely on `tokio::sync::Notify` triggered by `Snapshot()`/`Touch()`.
2. **`IosUsbBridge.cs:71,97-115`** (3.0 wakeups/s idle: 12 workers each calling `ListDevices` on `/var/run/usbmuxd` every 4 s because `/var/run/usbmuxd` always exists on macOS) → **1 persistent `usbmuxd` `Listen` plist connection** (0 wakeups/s until a USB `Attached` event arrives, then spawn the 12-pipe pool only while attached).
3. **`ClipboardBridge.cs:16,81-90,148-155`** (2.5 wakeups/s even when `Bridge.Clipboard == false`) → stop timer completely when disabled; subscribe to `ConfigStore` watch channel to arm/disarm the 400 ms `changeCount` poll.
4. **`Unix/MacMenuBar.cs:180-191`** (2.0 wakeups/s: 500 ms `nextEventMatchingMask` loop + 1 s menu refresh while closed) → block in `NSApplication::run()` (0 wakeups/s) and update dynamic menu titles lazily in `NSMenuDelegate::menuWillOpen:`.
5. **`SessionLockMonitor.cs:29`** (1.0 wakeup/s: 1 s `CGSessionCopyCurrentDictionary` poll) → `NSDistributedNotificationCenter` (`com.apple.screenIsLocked` / `com.apple.screenIsUnlocked`) + `NSWorkspaceSessionDidResignActiveNotification` / `DidBecomeActiveNotification` (0 wakeups/s).
6. **`Unix/AudioControl.cs:12,58-88`** (1.0 wakeup/s while streaming) → `AudioObjectAddPropertyListenerBlock` on `'dOut'` + active device `'vmvc'`/`'volm'`/`'mute'` (0 wakeups/s).
7. **`SystemMonitor.cs:105,336,363`** (2.0 wakeups/s across 3 separate loops) → coalesce CPU/RAM/Net/GPU/SMC onto one demand-aligned timer (pause or back off when zero SSE clients and zero metric rules are active).

---

## 3. Recommended Rust Crates & Exact macOS Traps

### 3.1 Crate Matrix (`aarch64-apple-darwin`)

| Domain | Recommended Crate(s) | Why / Avoid What |
|---|---|---|
| Mach, sysctl, `NET_RT_IFLIST2`, `SIOCGIFMEDIA`, `getifaddrs`, `getfsstat` | `libc` + `mach2` (~200 LOC direct FFI) | **Avoid relying on `sysinfo`** for CPU/RAM/Net/Procs: `sysinfo` disagrees with PhoneBox's Activity-Monitor RAM formula (`(internal - purgeable) + wire + compressor`), omits `SIOCGIFMEDIA` link validation (false-positive inactive interfaces on macOS), and skips PID 0 (`kernel_task` wired memory). |
| Processes & open-port PID lookup | `libproc` (or direct `libc` + `extern "C"` for `proc_listallpids` / `proc_pidinfo` / `proc_pidpath` / `proc_pidfdinfo`) | Direct `PROC_PIDTASKALLINFO` returns PID, PPID, UID, RSS, and CPU times in one syscall per PID; eliminates 3× `ps` + `lsof`. |
| IOKit (`IOAccelerator`, `AppleSMC`, HID batteries) | `objc2-io-kit` + `objc2-core-foundation` (or thin `#[link(name = "IOKit", kind = "framework")]` + `objc2-core-foundation`) | Avoid legacy `smc` crates (many hardcode Intel `sp78` keys and fail on Apple Silicon `"flt "` keys). Consistent `CFRetained` ownership prevents leaks/double-frees. |
| CoreAudio & CoreMediaIO | `coreaudio-sys` (or `objc2-core-audio`) + `block2` | **Avoid `coreaudio-rs`** for HAL control: it focuses on AudioUnit audio streams rather than HAL properties (`'vmvc'`, `'prs#'`, `CMIOObjectGetPropertyData`). `block2` enables `AudioObjectAddPropertyListenerBlock`. |
| AppKit Menu Bar, Pasteboard, Notifications, Workspace | `objc2`, `objc2-foundation`, `objc2-app-kit`, `objc2-user-notifications`, `objc2-core-graphics` | **Prefer `objc2-app-kit` over `tray-icon`/`muda`**: PhoneBox is macOS-only (ADR-002) and requires native SF Symbol `"iphone"` template icons (`MacMenuBar.cs:164`), custom `NSApplicationDelegate` (`applicationShouldTerminate:` / `HandleReopen:`), `NSMenuDelegate::menuWillOpen:`, and `cancelTracking`. `objc2` also gives compile-time `MainThreadMarker` safety and `objc2::exception::catch` (feature `"catch-all"`), replacing `libPhoneBoxPasteboard.dylib` cleanly! |
| Obj-C shims (`cc` crate vs dynamic `.dylib`) | `cc` crate (optional static shim if preferred over `objc2::exception::catch` for `MacPasteboard.m`); **custom `build.rs` `clang -dynamiclib` for `MacMedia.m`** | **Do NOT statically link `MacMedia.m` via `cc`**: it MUST remain a separate signed Mach-O `.dylib` (`libPhoneBoxMedia.dylib`) so `/usr/bin/perl` can `dlopen` it on macOS 15.4+. |
| Plists, Icons, Image conversion, Crypto | `plist`, `icns`, `image` (or `objc2-image-io`), `hmac`, `sha2`, `hex`, `tokio` | Replaces `plutil`, `sips` (ICNS + Safari TIFF→PNG), and `XmlReader` for `usbmuxd` XML plists. |

### 3.2 Exact macOS Traps to Guard Against

1. **Main-Thread AppKit Runloop vs Tokio Runtime**:
   * AppKit (`NSApplication`, `NSStatusItem`, `NSMenu`) **must** initialize and run on OS thread 0 (`pthread_main_np() != 0`, `MacMenuBar.cs:66`). Never use `#[tokio::main]` directly when the menu bar is active: instead, check `MacMenuBar::wanted()` and `CGSessionCopyCurrentDictionary() != NULL` first (calling AppKit in a headless SSH or non-Aqua `launchd` session triggers `SIGABRT`, `MacMenuBar.cs:11-12,67`). Spawn a background OS thread to build `tokio::runtime::Builder::new_multi_thread()` and run Axum/services, while OS thread 0 blocks in `NSApplication::run()`.
   * Shutdown / restart must dispatch `[menu cancelTracking]` (across `kCFRunLoopDefaultMode`, `NSEventTrackingRunLoopMode`, `NSModalPanelRunLoopMode`, `MacMenuBar.cs:206-209`) and `[NSApp stop:nil]` + dummy NSEvent (or `terminate:`) onto the main dispatch queue (`dispatch_async_f`) so open menus don't deadlock shutdown.
2. **Objective-C Exceptions Across Rust FFI (`NSPasteboard`)**:
   * `NSPasteboard` throws `NSPasteboardCommunicationException` if `pboard` restarts or times out (`Unix/MacPasteboard.m:43`). Letting an Obj-C exception unwind through Rust `extern "C"` frames is UB/abort. Wrap all `NSPasteboard` calls in `objc2::exception::catch` (or a `cc`-compiled `@try/@catch` static shim) AND run inside `objc2::rc::autoreleasepool` on every worker thread (`MacPasteboard.cs:6-7`).
3. **Packed Structs & ABI Layout Traps (Verified Against macOS SDK)**:
   * **`struct ifmediareq` (`<net/if.h>:376-389`) is `#pragma pack(4)`** (`sizeof == 44`, `SIOCGIFMEDIA == 0xc02c6938`)! A naive `#[repr(C)]` Rust struct pads `ifm_ulist: *mut c_int` to offset 40 (`sizeof == 48`, `0xc0306938`), breaking `ioctl`. Use `#[repr(C, packed(4))]` or a `[u8; 44]` buffer + `assert_eq!(size_of::<IfMediaReq>(), 44)`.
   * **`struct if_data64` (`<net/if_var.h>:146-221`) inside `if_msghdr2` is also `#pragma pack(4)`**: 64-bit `ifi_ibytes`/`ifi_obytes` at offsets `96`/`104` are only 4-byte aligned. Parse from `&[u8]` with `u64::from_le_bytes` (never cast unaligned `&u64`), and round routing `sockaddr` lengths to **4 bytes** (`(sa_len + 3) & !3`, `4` when `0`), not 8 bytes (`MacNetwork.cs:80`).
   * **Apple `arm64` Variadic ABI**: On `aarch64-apple-darwin`, variadic C arguments pass on the stack while fixed arguments pass in registers. Always call `libc::ioctl` via its true variadic declaration (or non-variadic `__ioctl`, `MacNetwork.cs:125-127`), and use non-variadic `CGEventCreateScrollWheelEvent2` instead of `CGEventCreateScrollWheelEvent` (`MacMouse.cs:33-34`).
   * **`vm_statistics64` Size Growth & 16 KiB Pages**: Modern macOS SDKs (rev3–rev5 MTE/tag-storage fields in `<mach/vm_statistics.h>:142-220`) grew `HOST_VM_INFO64_COUNT` well past 38 `u32`s. Allocate `[u32; 104]` (matching `UnixSystem.cs:41`) or pass `HOST_VM_INFO64_COUNT` matching your buffer and check `out_count > 35` (not `==`). Always query `host_page_size` (16,384 bytes on Apple Silicon).
   * **`AppleSMC` 80-byte Mixed Endianness (`Unix/AppleSmc.cs:15-19,68-118`)**: `SMCKeyData_t` uses standard C alignment (`#[repr(C)]`, **not** `packed`, assert `size_of == 80` and field offsets `0, 28, 32, 40, 42, 44, 48`). The FourCC `key` is `u32::from_be_bytes(*b"#KEY")` stored as LE `u32` at `0..4`; `#KEY`'s count in `bytes[0..4]` is **big-endian `u32`**; `"flt "` temperatures in `bytes[0..4]` are **little-endian `f32`**. Filter out `Ts*P` and values outside `(10.0, 150.0]` °C.
   * **CoreAudio `AudioBufferList`**: `mBuffers` starts at offset 8 (4 bytes padding after `u32 mNumberBuffers` on 64-bit) with 16-byte stride (`MacPrivacyProbe.cs:196-200`).
   * **IOKit / CoreFoundation Ownership**: `IOServiceGetMatchingServices` / `IOServiceGetMatchingService` **consume** the `IOServiceMatching` dictionary even on failure; `CFDictionaryGetValue` returns a **borrowed** pointer (do not release); `IORegistryEntryCreateCFProperty` and `CGSessionCopyCurrentDictionary` return **owned** objects (must `CFRelease`).
4. **macOS Permissions / TCC, Signing & Bundle Traps**:
   * **Accessibility (`AXIsProcessTrusted`)**: Required for `CGEventPost`; events are dropped silently without it (`MacKeyboard.cs:82-83`, `MacMouse.cs:185-187`). TCC tracks the binary's **Code Signing Designated Requirement** (`tools/make-macos-dmg.sh:7-9`): ad-hoc signing (`codesign -s -`) changes CDHash on every rebuild and silently breaks Accessibility. Keep one binary identity (`net.oxog.phonebox.agent`) signed with a stable cert (`tools/make-macos-signing-cert.sh`).
   * **MediaRemote (`libPhoneBoxMedia.dylib`) Signing & Bundling**: Apple Silicon rejects unsigned `dlopen` images (`SIGKILL`). `libPhoneBoxMedia.dylib` must be signed (ad-hoc or Developer ID) and placed in `Contents/Frameworks/` (updating `tools/make-macos-dmg.sh:29-32`, which currently errors on loose `*.dylib`) or extracted to a `0700` dir and signed. Never link AppKit into `libPhoneBoxMedia.dylib`.
   * **WindowServer Mach Port Leak (`#695`)**: Spawning `osascript` (or any AppKit-linked short-lived helper) periodically exhausts WindowServer's Mach port table and logs the user out (`AudioControl.cs:13-16`, `MediaMonitor.cs:329-330`). Never poll via `osascript`.
   * **`UNUserNotificationCenter` Bundle & LaunchServices Trap**: Calling `UNUserNotificationCenter::currentNotificationCenter()` outside a signed `.app` bundle throws `NSInternalInconsistencyException`; calling `requestAuthorization` from a `fork/exec`'d process (not launched via LaunchServices `open -a`) auto-denies without showing the prompt (`MacAppNotifier.cs:105-109`, `notifier.swift:6-8`). Each image attachment must be a unique temp PNG because macOS moves it (`notifier.swift:48-51`).
   * **Pasteboard Privacy (macOS 15.4+)**: `changeCount`, `types`, and `accessBehavior` never trigger the "Paste from Other Apps" banner; `stringForType:` does (`MacPasteboard.cs:115-117,151-169`). Keep the 400 ms settle + before/after withheld-UTI check + `accessBehavior == 3` detection.
   * **Keychain ACL Trap**: Calling `SecItemCopyMatching` directly instead of `/usr/bin/security` (`QuotaMonitor.cs:130`, `VibeQuota.cs:118`) changes the requesting binary from Apple's `security` tool to `PhoneBoxAgent`, triggering macOS Keychain password dialogs for third-party items (Claude/Vibe credentials). Keep `/usr/bin/security` unless user-approved or migrated cleanly.
   * **`usbmuxd` Byte-Order & Unbuffered Handshake**: `PortNumber` in the `Connect` plist MUST be `u16::to_be(8765)` (`15650` / `0x3D22`, `IosUsbBridge.cs:73`), and reading `"PhoneBox-USB 1 <nonce>\n"` + `"GO\n"` MUST NOT use a `BufReader` that could swallow the first bytes of the iOS app's TLS ClientHello (`IosUsbBridge.cs:351-366`).
