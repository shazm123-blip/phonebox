# C# → Rust Semantic Traps & Porting Risks (`PhoneBox.Agent`)

Research note auditing the high-risk semantic categories flagged by `rust-anything` against `agent/PhoneBox.Agent` (`.NET 10`, `InvariantGlobalization=true` on macOS per `PhoneBox.Agent.csproj:37`), scoped to the Phase-1 Apple Silicon macOS port (`rust/MAP.md`, `rust/DECISIONS.md`) with out-of-scope Windows/Linux/Phase-2 units explicitly noted.

---

## 0. Why `rust-anything` Hit Parse Errors (`SystemMonitor.cs`, `Shortcuts.cs`, `ClipboardHistory.cs`)

None of the three files use C# 14's contextual `field` keyword (a repo-wide scan confirms `field` only appears as a normal variable/parameter in `OpenCodeApprovals.cs:328` and `WorkBuddyElicitation.cs:117-178`), `u8` literals, or C# 13 `params ReadOnlySpan<T>`. All three fail tree-sitter C# parsing because of **preprocessor `#if`/`#else`/`#endif` blocks cutting across syntactic constructs**, combined with **C# 12 collection expression spreads**:

| File | Exact Lines | Construct That Breaks Non-Preprocessing Parsers |
|---|---|---|
| `ClipboardHistory.cs` | `119-124` | Mid-declaration `#if WINDOWS` splits a single field initializer (`internal Action? Paste =`) with **two** terminating `;` tokens (`() => { ... };` and `null;`); without preprocessing, `null;` parses as an invalid class member. |
| `SystemMonitor.cs` | `300-313` | `else` sits inside `#if !WINDOWS` (`307`), while its `{ ... }` body sits outside `#endif` (`309-313`). Also contains 28 `#if`/`#else`/`#endif` directives (`54-59`, `258-270`, `325-331`, `553-608` with `#pragma warning disable CS0162` at `565`, `961-1019`) plus C# 12 collection expressions (`49`, `79`, `636`). |
| `Shortcuts.cs` | `343-359`, `410-432`, `454-461` | `#if WINDOWS`/`#else`/`#endif` directly inside a `switch` body wrapping duplicate `case "builtin:monitor-off":` / `case "builtin:mute":` labels (`343-359`); C# 12 spread element over an unparenthesized conditional containing an empty collection expression (`.. string.IsNullOrWhiteSpace(terminalEnv) ? [] : new[] { terminalEnv.Trim() },` at `455`). |

**Porting takeaway**: Read all three directly from C# source rather than relying on AST extraction; in Phase 1, drop all `#if WINDOWS` and Linux-only branches (`ClipboardHistory.cs` is Windows-only at runtime per `ClipboardHistory.cs:34, 143` — only keep a compatible empty/disabled response if queried).

---

## 1. `string-offsets` (98 units): UTF-16 Wire Impact vs. Safe ASCII Parsing

C# `string` indexes by **UTF-16 code units** (`char`), where BMP non-ASCII characters (Greek, Cyrillic, CJK, `·`, `—`) have length `1` and non-BMP emojis have length `2` (surrogate pair). Rust `&str` indexes by **UTF-8 bytes** (panicking on non-char-boundary slices), where Greek is `2` bytes, CJK/em-dash is `3` bytes, and emoji is `4` bytes.

### 1.1 Crash Traps: Hardcoded Character Offsets Past Non-ASCII Separators

Two sites add a hardcoded UTF-16 length (`+ 3`) to skip a 3-`char` delimiter containing a multi-byte Unicode symbol. A literal port to `&s[pos + 3..]` **panics at runtime on valid input**:

- **`QuotaMonitor.cs:358-360` (Phase 1, Wave 4.2)**: Strips `"Limit reached · "` (`1091`, `1223`) via `x[(reached.Length + 3)..]`. `'·'` (`U+00B7`) is 2 bytes in UTF-8, so `" · ".len() == 4`, not `3`.
  - **Rust fix**: `x.strip_prefix("Limit reached · ")` (never integer offset math).
- **`UpdateService.cs:993-994` (Core)**: Splits changelog header on `" — "` (`U+2014`, 3 UTF-8 bytes → `" — ".len() == 5`, not `3`) via `line[(dash + 3)..]`.
  - **Rust fix**: `line.split_once(" — ")`.
- **`IconText.cs:19-21` (Phase 1, Wave 1.2)**: Slices `icon[..1]` on BMP icons `"\u2328\ufe0f"`, `"\u2699\ufe0f"`, `"\u2702\ufe0f"`, `"\u2733\ufe0f"` to drop the variation selector. Each base icon is 3 UTF-8 bytes; `&icon[..1]` panics.
  - **Rust fix**: `icon.chars().next()` or `icon.trim_end_matches('\u{fe0f}')`.

### 1.2 Behavioral / Wire-Output Divergences (Emoji, CJK, Greek, Turkish)

| File:Line | C# UTF-16 Behavior | Naive Rust Trap | Required Rust Implementation |
|---|---|---|---|
| **`OneTimeCode.cs:14, 58-105`** (Wave 2.1 / 5.4) | `MaxGap = 30` in `Near` counts UTF-16 `char`s between keyword & code; `Fold` (`86-96`) uses `char.ToLowerInvariant` (strictly 1:1 `char` mapping) + manual Greek accent table so indices stay aligned. | Byte distance `to - from` is 2× larger for Greek (`κωδικός`), silently rejecting valid Greek/CJK OTPs; `str::to_lowercase()` expands `'İ'` (`U+0130`) to 2 scalars (`i` + `U+0307`), breaking 1:1 offset alignment. | Count gap via `s[from..to].chars().count() <= 30` (or `encode_utf16().count()`) and `!s[from..to].contains(['\n', '\r'])`. Fold char-by-char mapping `'İ' => 'i'` before simple lowercasing. |
| **`Config.cs:2257-2259`** (Wave 1.2) | `Slug`: `s.ToLowerInvariant().Replace('İ', 'i')...` then `[^a-z0-9]+` → `-`. C# `ToLowerInvariant` keeps `'İ'` intact before `.Replace`, so `"İstanbul"` → `"istanbul"`. | Rust `"İstanbul".to_lowercase()` produces `"i\u{0307}stanbul"`; regex then replaces `\u{0307}` with `-`, producing **`"i-stanbul"`** — breaking page/shortcut/rule IDs! | Map `'İ' => 'i'` (and Turkish chars) **before** `.to_lowercase()`, or strip `'\u{0307}'` before slug regex. |
| **`Unix/MacKeyboard.cs:23, 42-67, 87`** (Wave 5.3) | `CGEventKeyboardSetUnicodeString` accepts at most **20 UTF-16 `UniChar`s** per event (`MaxUnitsPerEvent = 20`). Chunks by grapheme cluster (`StringInfo`), never splitting surrogate pairs or combining marks, with optional NFC normalization. | Chunking by 20 UTF-8 bytes or 20 `char`s overflows 20 UTF-16 units when emojis (2 UTF-16 units each) are present, causing macOS to silently drop trailing characters. | Chunk grapheme clusters (`unicode-segmentation`) by accumulated `g.encode_utf16().count() <= 20`, splitting overlong clusters on `char` boundaries by UTF-16 length; normalize with `unicode-normalization::UnicodeNormalization::nfc` (note: C# `InvariantGlobalization` skips NFC if `PlatformNotSupportedException`, but NFC is strictly better on macOS). |
| **User-text truncation & length caps** | Two families: **(a) Surrogate-guarded UTF-16 cuts** (`Shortcuts.cs:215-220` `MaxClipboardChars = 10_000`, `NotificationBridge.cs:223-231` `Cut` + NUL→space, `CommandRunner.cs:122-127`, `UpdateService.cs:1008-1013`, `PhotoFrame.cs:264`); **(b) Unguarded UTF-16 cuts/limits** (`SessionMonitor.cs:1040-1044` `MaxTitleChars = 200`, `SessionMonitor.Antigravity.cs:768-792`, `SessionMonitor.{MiniMaxCode,CommandCode,Grok,Vibe}.cs`, `ClaudeTranscript.cs:197`, `ClaudeHook.cs:83,85` `last[..3000]` / `cwd[^999..]`, `ApprovalStore.cs:159`, `WorkBuddyElicitation.cs:68`, `NoteEdit.cs:20` `500`, `ChecklistEdit.cs:49` `120`, `Config.cs:1928-1981, 2207`, `ProcessMonitor.cs:457` / `Unix/UnixProc.cs:194`, `ClipboardHistory.cs:57, 63-65`). | Slicing `&s[..max]` panics on CJK/emoji; `s.len() > max` rejects valid CJK notes/checklist items 3× earlier than the web/Android UI (`text.length` in JS/Kotlin is UTF-16!). Note `ClipboardBridge.cs:15, 42` explicitly measures **UTF-8 bytes** (`64 KiB`), not chars. | Provide shared helpers: `truncate_utf16(s, max_units)` (or `truncate_chars(s, max)` where exact surrogate parity isn't enforced) that always cuts on valid UTF-8 scalar boundaries; for `NoteEdit` (`500`) and `ChecklistEdit` (`120`), check `s.encode_utf16().count()` so agent validation matches JS/Kotlin `.length` exactly. |
| **Streaming JSONL mid-file seek decoding** | **`SessionMonitor.cs:738-752`** (WorkBuddy tail), **`1013-1019`** (Claude title tail), **`QuotaMonitor.cs:1236-1240, 1286-1290`** (Codex tail), **`SessionMonitor.Pi.cs:572, 595`**: seek to `file_len - N` bytes, then call `Encoding.UTF8.GetString(buf)` and discard line 0. C# silently replaces orphaned UTF-8 continuation bytes at offset 0 with `U+FFFD`. | `std::str::from_utf8(&buf)` **fails for the entire 1–8 MiB buffer** whenever the seek lands mid-codepoint (common in CJK/emoji transcripts), silently dropping session titles/quotas! | Scan `&[u8]` for the first `b'\n'` (`memchr::memchr`) and slice `&buf[first_nl + 1..]` **before** UTF-8 decoding (matching the byte-oriented pattern already used in `SessionMonitor.cs:1307, 1505` and `SessionMonitor.Antigravity.cs:650-670`), or decode with `String::from_utf8_lossy`. |
| **`SessionMonitor.Antigravity.cs:339-506`** | `ParsePbtxtAnnotation` manually reassembles UTF-16 surrogate pairs (`char.IsHighSurrogate` + `AppendUtf8Pair` at `430`) and `stackalloc byte[4]` for `\u`/`\U` escapes (`414-419`). | Porting the UTF-16 surrogate loop verbatim is unnecessary and error-prone. | Iterate `&[u8]` / `char`s directly in Rust; decode `\uXXXX` (combining UTF-16 surrogate escapes `\uD83D\uDE00` if present in pbtxt) and `\UXXXXXXXX` via `char::from_u32`. |

### 1.3 Safe ASCII-Only Protocol / ID / Path Parsing

These sites operate on ASCII wire tokens, hex IDs, or ASCII delimiters where UTF-8 byte offsets are safe — still prefer `.strip_prefix()`, `.split_once()`, or `&[u8]` over raw integer indexing:

- **`AdbReverse.cs:159, 410-425, 456-465, 722-750, 1482-1492, 1605-1607`**: ADB smart-socket framing (`0012host:track-devices`, 4-byte `OKAY`/`FAIL`, 4-hex-digit length, `serial\tstate`, `transport_id:` prefix). Use `String::from_utf8_lossy` on `FAIL` messages (`420`) and track frames (`464`) to match C#'s lossy `Encoding.UTF8.GetString`.
- **`WindowsZones.cs:20-216`** *(out of Phase 1 scope)*: Pure ASCII CLDR raw string literals split on `\n`, `\t`, `' '`.
- **`SessionMonitor.cs:116, 256, 373, 1107-1108, 1368, 1454-1460, 1642, 1669`**: ASCII prefixes (`"opencode:"`, `"claude:"`, `"workbuddy:"`, `"vscode-remote://"`). **Minor guard**: `SessionMonitor.cs:1107-1108` does `f.Name.Length > 8 ? f.Name[^14..^6] : f.Name` and `id[..4]` (relies on `catch {}` at `1119` for filenames of length 9–13 or short IDs); use safe `.get()` / `chars().take(4)` in Rust so a weird filename never panics.
- **`SessionMonitor.Pi.cs:510-527, 578-620`**: ASCII JSON key scans (`"role":"`, `"message":{`, `"stopReason":"`). `PiLineRole` (`512`) bounds scan length with `PiRoleScanBytes` — in Rust, clamp at `line.floor_char_boundary(PI_ROLE_SCAN_BYTES)` or scan `&[u8]`.
- **`QuotaMonitor.cs:121, 955`** (SHA-256 hex prefixes `[..8]`, `[..16]`), **`StateFrameCache.cs:53-63`** (`WithoutSendTime` scanning ASCII `"\"ts\":"` and ASCII digits — safe on UTF-8 bytes), **`Config.cs:2226-2254`** (`NormalizeLlamaSwapUrl`), **`Shortcuts.cs:150, 303-304, 465-466`** (`=`, `:`, `~/` splits).

---

## 2. `regex-syntax` (37 units) & `dynamic-regex` (4 units)

### 2.1 Feature Audit & `regex` vs. `fancy-regex` Verdict

- **Backreferences (`\1`–`\9`, `\k<name>`)**: **0 occurrences** across the entire codebase.
- **`RegexOptions.ECMAScript`**: **0 occurrences** across the entire codebase.
- **Scoped inline flags**: `(?-i:\bFAIL(ED)?\b)` with `IgnoreCase` (`AiActivity.cs:113`), `(?m)` (`SystemMonitor.cs:454, 465`, `UpdateService.cs:1117`), `RegexOptions.Singleline` (`ClaudeTranscript.cs:56`, `GubaFeed.cs:19`) — all **natively supported by Rust's `regex` crate**.
- **Lookarounds (`(?=`, `(?!`, `(?<=`, `(?<!`)**: Appear in **8 files total** (only **4 files in Phase 1**):

| File:Line | Scope | Lookaround Feature Used | `regex` vs `fancy-regex` Plan |
|---|---|---|---|
| **`OneTimeCode.cs:35, 41`** | Phase 1 (Wave 2.1/5.4) | **Unbounded variable-length negative lookbehind** (`(?<![€$£¥₹©]\s*\|...)`, multi-length `Months`, `(?:ending\|ends)(?: in\| with)?`, `(?:zip\|postal\|...) `) + negative lookahead + `MatchTimeoutMs = 500`. | **Neither `regex` nor `fancy-regex` compiles line 35** (`fancy-regex` rejects unbounded `\s*` in lookbehind; only .NET's right-to-left backtracking lookbehind supports it). Rewrite using linear `regex` for candidate/keyword spans + explicit Rust prefix/suffix checks (also guarantees $O(n)$ runtime, eliminating `MatchTimeoutMs`). |
| **`QuotaMonitor.Antigravity.cs:936`** | Phase 1 (Wave 4.2) | `(?!--)` negative lookahead + `(?=\s\|$)` positive lookahead on CLI `--flag value` parsing. | Replace with a ~20-line ASCII flag tokenizer (avoids `fancy-regex` and handles adjacent flags cleanly). |
| **`SystemMonitor.cs:454`** | Phase 1 fallback (Wave 3.2) | `Regex.Split(ioreg, "(?m)^(?=\\+-o )")` (fallback when IOKit `AppleGpu` fails). | Split lines where `line.starts_with("+-o ")` — no regex needed. |
| **`UpdateService.cs:1004`** | Core | `\]\((?![A-Za-z][A-Za-z0-9+.-]*:)(?!//)([^()\s]{1,2000})\)` (2 negative lookaheads). | Use `regex` matching `\]\(([^()\s]{1,2000})\)` and filter in a `replace_all` closure. |
| `ControlDeck.RadioDirectory.cs:340`, `BambuCamera.cs:478`, `GitHubStars.cs:98` | Phase 2 | Fixed lookarounds / `-(?=[A-Za-z0-9])`. | Easily replaced with `regex` + adjacent char check if ported later. |
| `BatteryMonitor.cs:150` | Windows-only | `(?=$)` / `(?=\\|$)` on Windows Bluetooth device IDs. | Out of scope. |

**Recommendation**: Use **only `regex` (zero `fancy-regex` dependency)** for Phase 1. Rewriting the 4 Phase-1 lookaround sites removes backtracking/ReDoS risk entirely and shrinks binary size.

### 2.2 Subtle .NET `Regex` vs. Rust `regex` Semantic Differences

1. **`$` vs `\z` trailing-newline trap**: In .NET without `Multiline`, `$` matches **both end-of-string AND immediately before a trailing `\n`** (`PetSprites.cs:26` explicitly warns: `// \z: "$" would let a final line break through`). In Rust `regex` without `(?m)`, `$` equals `\z` (never matches before `\n`). Affects `Config.cs:2264` (`HhMm`), `Config.cs:2267` (`CameraId`), `PushStore.cs:369`, `WifiAdb.cs:203`, `ClaudeTranscript.cs:54`, `ShortcutValues.cs:103`, `UpdateService.cs:640, 977`. Rust's stricter behavior is desirable for validation, but trim `\n` explicitly if an input source may leave one.
2. **Unicode `\d` / `\w` / `\s` / `\b`**: Both .NET default and Rust `regex` default (`(?u)`) match Unicode classes (e.g., `\d` matches Arabic-Indic digits `٠-٩`). Where C# pairs `\d` with `int.Parse` / `double.Parse` (`Config.cs:2264`, `QuotaMonitor.cs:1107`, `Unix/MacAudioProbe.cs:241`, `SystemMonitor.cs:753-778`), use `[0-9]` or `(?-u)` in Rust for faster ASCII DFAs and exact numeric parity.
3. **`RegexOptions.IgnoreCase` & `CultureInvariant`**: Because macOS builds set `InvariantGlobalization=true` (`PhoneBox.Agent.csproj:37`), C# uses invariant case folding; Rust `(?i)` uses Unicode simple case folding. All Phase-1 `IgnoreCase` patterns (`AiActivity.cs:113`, `Gpus.cs:438-439`, `WakeOnLan.cs:83`, `SystemMonitor.cs:753, 778`) run on ASCII/Latin tool output, so `(?i)` (or `(?i-u)` for ASCII identifiers) matches identically.
4. **Multiline CRLF (`\r\n`)**: Both .NET `Multiline` and Rust `(?m)` anchor `$` before `\n` (not `\r`). `UsbLink.cs:307` uses `\s*$` and `Unix/UnixSystem.cs:165` trims `.Trim()`, which behaves identically in Rust `(?m)`.

### 2.3 Dynamic Regexes (All Sites)

| File:Line | Pattern Construction | Rust Replacement |
|---|---|---|
| **`SystemMonitor.cs:525`** (Phase 1 fallback) | `"\"" + Regex.Escape(key) + "\"\\s*=\\s*(\\d+)"` for 6 fixed ioreg stat names (`531-536`). | Static `LazyLock` map or plain substring search (unused on Apple Silicon when IOKit `AppleGpu` succeeds). |
| **`Unix/UnixSystem.cs:54, 102, 113, 165`** (Phase 1 fallback / Linux) | `$@"{Regex.Escape(name)}:\s+(\d+)"` (`vm_stat`), `$@"^{key}:\s+(\d+)"` (`/proc/meminfo`), `$@"{key}\s*=\s*(\d+...)([KMGT])"` (`vm.swapusage`), `$@"^{key}\s*:\s*(.+)$"` (`/proc/cpuinfo`). | Fixed key sets; on macOS, direct Mach `host_statistics64` and `sysctlbyname("vm.swapusage")` (`UnixSystem.cs:43, 88`) bypass these completely. |
| **`BambuCamera.cs:478`** (Phase 2) | `$@"(?<![\w.:/@%-]){code}(?![\w.:/@%-])"` for `"404"`, `"405"`, `"501"`. | `text.match_indices(code)` + adjacent-char boundary check. |
| **`OneTimeCode.cs:35`** (Phase 1) | `const string Months` concatenated inside `[GeneratedRegex(...)]` (statically constant in C#, may trigger AST dynamic-regex heuristic). | Static `LazyLock<Regex>` after lookbehind rewrite. |

---

## 3. `unordered-iteration` (79 units): `IndexMap` vs. `BTreeMap` vs. `HashMap`

In .NET, `Dictionary<K,V>` preserves **insertion order** until entries are removed/reused, whereas Rust's `std::collections::HashMap` randomizes SipHash per instance on every allocation.

### 3.1 Must Preserve Deterministic Order (`IndexMap` or `BTreeMap` — NEVER `HashMap`)

1. **SSE Frame String-Equality Deduplication (Critical Performance & Battery Trap)**:
   - **`Program.cs:1392-1394`** (`/api/stream` `"work"` event): `WorkFeed.Build` (`SessionMonitor.cs:1586-1613`) constructs fresh `Dictionary<string, WorkChangeSummary>` (`changes`, `1630-1648`) and `Dictionary<string, WorkBuddyProgress>` (`progress`, `1657-1675`) every 2 seconds, serializes `work`, and suppresses sends via **`if (json != lastWork)`**.
   - **`Program.cs:802-831, 1378-1384`** + **`StateFrameCache.cs:41-42, 81-87`** (`/api/stream` `"state"` event): `State()` constructs fresh `Shortcuts.States` (`Shortcuts.cs:62-68`, `Dictionary<string, bool>`) and `Shortcuts.CycleStates` (`Shortcuts.cs:97-104`, `Dictionary<string, string>`) every second, serializes, strips `"ts"`, and suppresses duplicate frames via **`string.Equals(content, _lastContent)`**.
   - **Failure mode with `HashMap`**: Each tick allocates a new `HashMap` with a fresh random seed → JSON key order flips on every tick → string equality fails 100% of the time → SSE floods the phone every 1–2s and blows idle CPU/Energy Impact targets!
   - **Fix**: Use **`IndexMap`** (preserving session row / shortcut config order) or `BTreeMap` for `changes`, `progress`, `toggles`, and `cycles`.
2. **Rule Evaluation Precedence & Serialized Rule Keys (`RuleEngine.cs:71-93`)**:
   - `keys = rules.ToDictionary(r => JsonSerializer.Serialize(r), r => r)` (`72`) followed by `foreach (var (key, rule) in keys)` (`91`). Insertion order equals `config.Rules` order, determining which rule fires first and the order of `active` rule IDs. Also uses serialized JSON as the `_states` map key across ticks (`75, 93`).
   - **Fix**: Keep `rules` in a `Vec` (or `IndexMap`) and ensure deterministic serialization of `RuleConfig`.
3. **User-Facing Config & External Hook Patching**:
   - `WidgetConfig.Options` (`Config.cs:1069`), `StackWidgets.PublicOptions` (`StackWidgets.cs:33-41, 70, 84-88`), `DeckProfile.Defaults` / `DeckAudio.Defaults` (`ControlDeck.Models.cs:60, 69`), `GET /api/settings` `JsonObject` (`Program.cs:509-526`), `InstallerPort.cs:85-108`, `ClaudeHook.cs:627-703`, `CursorHook.cs:239-297`.
   - **Fix**: Enable **`serde_json`'s `preserve_order` feature** (`IndexMap` backing `serde_json::Map`) so roundtrips never reshuffle user-edited `config.json` or `~/.claude/settings.json`.
4. **Persisted Maps & Deterministic Digests**:
   - **`PetSprites.cs:51-101`**: Already sorts directory entries before SHA-1 hashing (`59, 99`) and uses `SortedDictionary` for `anims` (`74`) and `transitions` (`93`) → use **`BTreeMap`** (and a typed struct for the manifest returned at `100`).
   - **`PushStore.cs:132-137, 314`** (`data.json`, `/api/push`), **`UsbLink.cs:151-152, 211-214`** (`usb-phones.json`, `blocked-usb.json`), **`AdbReverse.cs:1053-1070`** (`standby-originals.json`): C# already sources these from `ConcurrentDictionary` / `Dictionary` (non-contract order per ADR-005), but serializing via **`BTreeMap`** avoids noisy diffs on disk.

### 3.2 Internal Lookup / Cache Maps (Safe for `HashMap`)

- `Config.cs:1821, 2028, 2110` (short-lived ID reservation/migration lookups), `AdbReverse.cs:28-106` (per-serial retry/SDK/transport caches), `SessionMonitor.cs:55-67, 500, 507, 985` & `SessionMonitor.Antigravity.cs:41-51` (file stat caches), `QuotaMonitor.cs:811` (`_extraClaude` — output view iterates `dirs`, not the map), `SystemMonitor.cs:452, 687, 838, 878` (`FindCpuDetails` sorts explicitly at `730`; `NetworkRates` sums commutatively at `904-912`), `IconText.cs:11`, `NotificationBridge.cs:37-40` (uses explicit `Queue` for eviction), `WindowsZones.cs:188-189` (lookup only; inner `List<string>` precedence must remain a `Vec`).

---

## 4. `System.Text.Json` Quirks vs. `serde_json`

### 4.1 Serializer Profile Split Across Endpoints & Persisted Files

PhoneBox uses **four distinct `System.Text.Json` profiles** — assuming a single `serde_json` setup breaks wire or rollback compatibility:

| Profile | Exact Sites | Casing | Nulls | Comments / Trailing Commas | Escaping & Numbers |
|---|---|---|---|---|---|
| **`ConfigStore.ReadOpts`** | `Config.cs:1426-1431`, `Program.cs:536`, `AdbAutoConnect.cs:76` | **Case-insensitive**, last-wins duplicates | Explicit `null` handled by custom converters | **Yes** (`Skip` + `AllowTrailingCommas`) | Strict JSON numbers (no string-to-num). |
| **`ConfigStore.WriteOpts`** | `Config.cs:1433-1439, 1656`, `Program.cs:509, 526`, `QuotaMonitor.cs:517, 972`, `AdbAutoConnect.cs:98` | `camelCase` (+ `[JsonPropertyName]` overrides) | **Omit nulls** (`WhenWritingNull`), **except** `CustomFontWeightsJsonConverter` (`Config.cs:2436-2437`) writes explicit `null` | N/A (pretty 2-space indent) | `UnsafeRelaxedJsonEscaping` (raw UTF-8), **except** `IconJsonConverter` (`IconText.cs:40-45`) forces `\uXXXX` escaping on `Page.Icon`/`Shortcut.Icon`. |
| **`JsonSerializerDefaults.Web`** | `Program.cs:97, 343, 670, 1318-1319, 1339`, `PushStore.cs:79`, `BridgeApi.cs:22` | `camelCase` (write), case-insensitive (read) | **Emits explicit `null`s** (does NOT omit nulls!) | No | Compact; default HTML-safe escaping (`\u003C`, etc.); **`AllowReadingFromString` enabled on read** (e.g. `"80"` → `80`). |
| **Default (no options)** | **`PushStore.cs:109, 314`** (`data.json`), **`AdbReverse.cs:606, 621`** (`usb-handoff.json`), `UsbLink.cs:151, 214` | **PascalCase** (`"Data"`, `"At"`, `"ExpiresAt"`; `"Until"`, `"Serials"`)! | Emits explicit `null`s | No | Compact. Writing camelCase to `data.json` makes `.NET` drop all persisted push items on rollback (`PushStore.cs:111`). |

### 4.2 Case-Insensitive Keys, Last-Wins Duplicates, Comments & Trailing Commas

- **Trailing commas & comments** (`//`, `/* */`): Accepted in `config.json` (`Config.cs:1429-1430`), `PUT /api/settings` (`Program.cs:2005, 2041`, `AgentEndpoint.cs:99`, `SettingsSecrets.cs:104`), `InstallerPort.cs:90-94`, `ClaudeHook.cs:645`, `CursorHook.cs:254`. `serde_json` rejects both → strip comments/trailing commas first (e.g. `json_comments` + trailing-comma cleaner or `jsonc-parser`).
- **Case-insensitive + last-wins duplicate keys**: Explicitly relied upon in `Config.cs:2415-2424`, `AgentEndpoint.cs:102-125`, `Program.cs:2007-2056`, `SettingsSecrets.cs:100-118`, `InstallerPort.cs:96-98`.
  - **Trap**: `#[derive(Deserialize)]` rejects duplicate fields with an error and is strictly case-sensitive; `serde_json::Value` only deduplicates exact-case duplicates (`"lan"` + `"LAN"` remain separate keys!).
  - **Rust fix**: For `config.json` and `PUT /api/settings`, run a lightweight raw-JSON normalizer (streaming `serde::de::Visitor` on object maps) that folds object keys ASCII-case-insensitively with **last-wins** semantics before deserializing into `AgentConfig`.
- **`[JsonPropertyName]` overrides that break `#[serde(rename_all = "camelCase")]`**:
  - `Config.cs:89`: `MiniMaxCode` → **`"minimaxCode"`** (not `"miniMaxCode"`)
  - `Config.cs:108`: `OpenCode` → **`"opencode"`** (not `"openCode"`)
  - `Config.cs:149`: `MiniMax` → **`"minimax"`** (not `"miniMax"`)
  - *(Verify `EInk` at `Config.cs:549`: both C# `CamelCase` and Rust `e_ink` → `"eInk"`.)*

### 4.3 Lenient Converters & Polymorphic Fields (`Config.cs:2276-2817`)

`Config.cs` defines **18 custom `JsonConverter`s** (plus 2 in `IconText.cs`) enforcing a critical **fail-safe load invariant**: a hand-edited wrong-typed field (e.g. `"showProgress": 0`, `"hermes": null`, `"blockedPhoneIds": [123, "ok"]`) must degrade to its safe default (off/empty/default number) rather than failing the whole `config.json` load (which would leave a previously enabled privacy switch active). Key cases to mirror via custom `serde` `deserialize_with` helpers:

- **`Hour12JsonConverter` (`Config.cs:2694-2718`)**: Polymorphic! Reads `true` / `false` / `"true"` / `"12h"` / `"auto"` / any other token → `"false"`, and writes **JSON boolean `true`/`false` OR JSON string `"auto"`** (use an untagged Rust enum `Hour12 { Bool(bool), Auto }`).
- **`OptInBoolJsonConverter` (`Config.cs:2739-2755`)**: Only literal JSON `true` yields `true`; `false`, `null`, numbers, strings, objects, arrays all skip and yield `false`.
- **`LenientSectionJsonConverter<T>` / `{Hermes,LlamaSwap,ComputerNotifications,Batteries}SectionJsonConverter` (`Config.cs:2330-2491`)**: Non-object value (including `null` or `false`) yields `T::default()`.
- **`OptInEnumJsonConverter<WorkBuddyProgressDetail>` (`Config.cs:902, 2777-2800`)**: Accepts case-insensitive string (`"off"|"compact"|"full"`) OR defined integer (`0|1|2`), rejects undefined numbers like `"3"`/`3` back to `Off`; always writes lowercase string.
- **`OptionalTrueJsonConverter` (`Config.cs:1073, 2803-2817`)**: Only `true` reads as `Some(true)`; anything else reads as `None`.
- **`LenientString` / `LenientStringList` / `AppList` / `IconSize` / numeric converters** (`LocalPort`, `TorchMin` accepting `1.0`/`1e0`, `FinishToastSec` snapping `[3,5,10,20,30]`, `PixelShiftDistance` `2|4|8`, `Crop*`, `VibeTimeoutSec`, `AlwaysCountdownSec`, `HermesTaskLimit`, `CustomFontWeights`, `WeatherUnit`, `WeatherModel`).

### 4.4 `JsonNode` Dynamic Patches & Dual-Pass `PUT /api/settings`

- **`GET /api/settings` (`Program.cs:506-527`)**: Serializes `AgentConfig` to a `JsonObject`, conditionally calls `SettingsSecrets.Redact` (`SettingsSecrets.cs:32-36`) for non-same-origin callers, then unconditionally runs 12 write-only `*Config.Redact` passes (`Mqtt`, `Slack`, `Ollama`, `Zai`, `MiniMax`, `Klipper`, `Bambu`, `OctoPrint`, `Trello`, `Gitea`, `Mail`, `Jellyfin`) removing secrets and injecting `*Set: bool` flags. In Rust, serialize to `serde_json::Value` (`preserve_order`) and apply the exact same mutations.
- **`PUT /api/settings` (`Program.cs:529-612`)**: Intentionally inspects the **raw JSON** alongside the deserialized `AgentConfig`:
  - `AgentEndpoint.SaveError` (`AgentEndpoint.cs:64-81`), `PortAfterRestart` (`88-97`), `LanPortCollidesWithLocal` (`Program.cs:2001-2030`), `LanKeysShared` (`2037-2061`), and `SettingsSecrets.HasValue` (`SettingsSecrets.cs:100-118`) read the raw JSON directly (case-insensitive, last-wins) to distinguish **omitted / `null` (keep stored secret)** vs. **`""` (clear secret)** vs. **invalid port (400 instead of silently normalizing to `8765`)**.
  - **Rust fix**: Keep the normalized raw `serde_json::Value` from the JSONC pre-pass to run these exact checks before `SettingsSecrets::keep` + `ConfigStore::keep_write_only` + `ConfigStore::save`.
- **External hook/CLI patching**: `InstallerPort.cs:85-108` (`--save-port`), `ClaudeHook.cs:627-703`, `CursorHook.cs:239-297` parse existing JSONC into `JsonNode`, patch one key while retaining unknown keys, and write atomically via `.tmp` + `rename`.

### 4.5 Other Wire-Compatibility Gotchas

- **64-bit IDs as JSON strings**: `ConfigStore.VersionText` (`Config.cs:1500-1504`), `cfgVersion` (`Program.cs:812`), `wallpaperRev` / `soundRevs` / `pictureRev` (`Config.cs:219-233`) MUST be serialized as **strings** (JS `Number` truncates integers $> 2^{53}$).
- **Computed getter properties**: `MediaSnapshot.AgeMs` (`Models.cs:25`) is a C# computed property evaluated at serialize time (`System.Text.Json` serializes public getters unless `[JsonIgnore]`). In Rust, compute `age_ms` explicitly when constructing the wire snapshot.
- **`JsonElement.DeepEquals` on numbers (`Shortcuts.cs:178, 185-193`)**: C# compares JSON numbers mathematically (`2` equals `2.0` and `2e0` without `f64` rounding). In `serde_json`, `json!(2) != json!(2.0)` (`u64` vs `f64`). Implement canonical decimal comparison for `PushEquals`.
- **`NaN`/`Infinity` & Rounding**: `System.Text.Json` throws on non-finite floats whereas `serde_json` silently emits `null` — guard with `.is_finite()`. C# `Math.Round` defaults to **banker's rounding (`MidpointRounding.ToEven`)**, whereas Rust `f64::round()` rounds half away from zero — use **`f64::round_ties_even()`** (stable since Rust 1.77) at `SpectrumAnalyzer.cs:108`, `PhoneMicStream.cs:220`, `SystemMonitor.cs:122-150`, `Unix/MacAudioProbe.cs:138, 216`, `Unix/AppleSmc.cs:65`, `Config.cs:2427-2766`.
- **Nesting depth**: `PushStore.MaxDepth = 32` (`PushStore.cs:49, 145`) is tighter than `serde_json`'s default 128 — keep an explicit depth validator.

---

## 5. Pointer / Unsafe / Binary Hotspots & Safe Rust Replacements

`PhoneBox.Agent` uses **zero `unsafe` C# blocks**, but concentrates low-level binary slicing, DSP, and manual `DllImport`/`Marshal` pointer management in audio/DSP and macOS framework shims:

| File | Exact Lines | C# Binary / Pointer Mechanism | Safe Rust Replacement (Apple Silicon macOS) |
|---|---|---|---|
| **`SpectrumAnalyzer.cs`** | `83-153` (DSP), `171-192` (`Downmix`), `194-750` (Win/Linux capture) | Hand-rolled radix-2 Cooley-Tukey FFT (`new double[2048]` × 2 per frame at 30 FPS); `BitConverter.ToSingle`/`ToInt32`/`ToInt16` unaligned LE reads on `ReadOnlySpan<byte>`. *(Note: current C# agent has no macOS capture backend — `LinuxAllowed()` at `554` keeps it inactive on macOS unless ScreenCaptureKit/CoreAudio process tap is added.)* | **`rustfft`** (or **`realfft`** for 2× faster real-to-complex 2048-pt FFT) with pre-planned `Arc<dyn Fft<f64>>` + reusable scratch buffers (zero per-frame heap alloc); `chunks_exact(frame_bytes)` + `f32::from_le_bytes` / `i16::from_le_bytes` / `i32::from_le_bytes` (or `bytemuck::try_cast_slice` when aligned); `f64::round_ties_even()`. |
| **`PhoneMicStream.cs`** | `56-84` (`ScrcpyAudio`), `96-226` (`PcmJitterBuffer`) | Big-endian scrcpy v5.0.1 wire header parsing (`BinaryPrimitives.ReadUInt32BigEndian`/`ReadInt64BigEndian`); locked circular `byte[]` jitter ring (`Align` 4-byte stereo s16le frames); in-place `ApplyGain` via `BinaryPrimitives.ReadInt16LittleEndian`/`WriteInt16LittleEndian` (`212-226`). *(Note: `PhoneMic.cs:47-54` playback output is Windows-only today.)* | `u32::from_be_bytes` / `u64::from_be_bytes` + `String::from_utf8_lossy` up to NUL (`ParseMeta`); fixed circular `Vec<u8>` (or lock-free `ringbuf` SPSC for CoreAudio render callbacks); `bytemuck::cast_slice_mut::<u8, i16>` (with `chunks_exact_mut(2)` fallback if unaligned) — 100% safe and auto-vectorizes to NEON. |
| **`Unix/MacAudioProbe.cs`** | `20-43` (CoreAudio/CF P/Invoke), `177-190` (`DeviceName`), `222-252` (`DisplayVolume`) | 9 raw `[DllImport]` declarations into `CoreAudio` + `CoreFoundation` (`AudioObjectGetPropertyData` overloaded across `uint`/`float`/`nint`), `[StructLayout(Sequential)] Address`, fixed 512-byte `CFStringGetCString` buffer with manual `CFRelease`, plus unsynchronized static mutable cache (`222-225`). | Typed **`objc2-core-audio`** / **`coreaudio-sys`** + RAII **`objc2-core-foundation`** `CFString` wrapper (`Drop` calls `CFRelease`, handles arbitrary device name lengths without 512-byte truncation); wrap DDC display cache in `Mutex` (eliminates data race). |
| **Companion macOS `Unix/*.cs` FFI hotspots** | `Unix/MacPrivacyProbe.cs:88-204`, `Unix/AppleGpu.cs:120-225`, `Unix/AppleSmc.cs:15-141`, `Unix/MacNetwork.cs:11-128`, `Unix/MacMenuBar.cs:24-135`, `Unix/MacPasteboard.cs:208-227`, `Unix/MacKeyboard.cs:27-32`, `Unix/MacMouse.cs:27-40`, `Unix/UnixSystem.cs:184-208` | Raw `Marshal.AllocHGlobal`/`FreeHGlobal`/`ReadInt32`/`ReadIntPtr`/`Copy`, hardcoded struct byte offsets (`AudioBufferList` `8 + i*16` in `MacPrivacyProbe.cs:200`, 80-byte `SMCKeyData_t` in `AppleSmc.cs:15-116`, `if_msghdr2` `off+96/104` in `MacNetwork.cs:99-100`), raw `objc_msgSend` pointers (`MacMenuBar.cs:31-37`), and `__ioctl` non-variadic syscall entry (`MacNetwork.cs:126` — required because Apple `aarch64` passes variadic args on the stack). | Encapsulate all FFI behind small safe modules: `#[repr(C)]` structs with compile-time `size_of` asserts + `bytemuck::Zeroable`/`Pod` (`SmcKeyData`, `XswUsage`, `AudioBufferList`); `Vec<u32>` / `Vec<u8>` instead of `AllocHGlobal`; RAII `OwnedCfType` / `OwnedIoObject` newtypes; **`objc2`** / **`objc2-app-kit`** / **`objc2-core-graphics`** (typed message sends prevent `aarch64` variadic `objc_msgSend` UB); `libc::ioctl` or direct `#[link]` `__ioctl` with explicit non-variadic signature. |
