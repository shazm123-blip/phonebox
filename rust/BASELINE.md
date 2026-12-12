# PhoneBox macOS Performance Baseline & Final Rust Comparison

Measured on the exact same machine, isolated config, and identical workload via [bench_baseline.py](bench_baseline.py).

## Hardware & Environment
- **Host**: Apple M5 Pro (18 cores, 48 GB RAM), macOS 27.2.1 (`osx-arm64`)
- **Commit**: `926c12b0`
- **Reference .NET Build**: `.NET 10.0.405` (`dotnet publish -c Release -f net10.0 -r osx-arm64 --self-contained true -p:PublishSingleFile=true`)
- **Pure Rust Build**: `rustc 1.100.0`, `cargo 1.102.0`, `rust-anything 3.3.0`, Release (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, stripped via `/usr/bin/strip`)

## Apples-to-Apples Results (`.NET 10` vs Standalone Pure Rust)

| Metric | `.NET 10` Reference (`baseline-dotnet.json`) | Stage-2 Target (ADR-004) | **Pure Rust Final (`baseline-rust.json`)** | Delta vs `.NET 10` | Target Met |
|---|---:|---:|---:|---:|:---:|
| **Single-file binary size** | **116.28 MB** | `< 22 MB` | **`10.14 MB`** *(DMG: **`6.3 MB`**)* | **-91.3%** *(11.5× smaller)* | ✅ |
| **Cold start (median of 5 runs)** | **1,159.1 ms** *(1,140.9–2,081.0 ms)* | `< 50 ms` | **`25.5 ms`** *(19.2–27.1 ms)* | **-97.8%** *(45.5× faster)* | ✅ |
| **Idle CPU (`top`, avg / p50 / max)** | **2.61% / 1.65% / 9.00%** | `< 0.6%` | **`0.01% / 0.00% / 0.10%`** | **-99.6%** *(~260× lower)* | ✅ |
| **Idle RSS (`ps`, avg / max)** | **141.31 MB / 150.36 MB** | `< 25 MB` | **`14.53 MB / 14.53 MB`** | **-89.7%** *(9.7× smaller)* | ✅ |
| **Idle Physical MEM (`top`, avg / max)** | **105.03 MB / 114.00 MB** | `< 20 MB` | **`5.39 MB / 5.39 MB`** | **-94.9%** *(19.5× smaller)* | ✅ |
| **Idle Wakeups/s (`top`, avg / max)** | **10.3 / 12.0** | `< 2.0` | **`0.00 / 0`** | **-100.0%** | ✅ |
| **Idle macOS Power Score (`top`, avg / p50 / max)** | **2.61 / 1.65 / 9.00** | `< 1.0` | **`0.01 / 0.00 / 0.10`** | **-99.6%** | ✅ |
| **Active CPU (`top`, avg / p50 / max)** | **10.41% / 10.95% / 23.70%** | `< 2.5%` | **`0.64% / 0.45% / 2.70%`** | **-93.9%** *(16.3× lower)* | ✅ |
| **Active RSS (`ps`, avg / max)** | **168.86 MB / 175.94 MB** | `< 40 MB` | **`22.37 MB / 22.89 MB`** | **-86.8%** *(7.5× smaller)* | ✅ |
| **Active Physical MEM (`top`, avg / max)** | **129.57 MB / 136.00 MB** | `< 35 MB` | **`9.50 MB / 10.00 MB`** | **-92.7%** *(13.6× smaller)* | ✅ |
| **Active Wakeups/s (`top`, avg / max)** | **20.03 / 26.0** | `< 6.0` | **`0.30 / 1`** *(p50 `0.0`)* | **-98.5%** *(67× lower)* | ✅ |
| **Active macOS Power Score (`top`, avg / p50)** | **10.43 / 10.95** | `< 2.5` | **`0.64 / 0.45`** | **-93.9%** *(16.3× lower)* | ✅ |
| **Post-load RSS (`ps`, 5s after burst)** | **172.92 MB** | `< 40 MB` | **`22.89 MB`** | **-86.8%** *(7.6× smaller)* | ✅ |
| **Active poll latency (`p50`)** | **1.32 ms** *(118 req)* | — | **`1.15 ms`** *(118 req)* | **-12.9%** | ✅ |
| **Burst 100 req latency (`p50` / `p95`)** | **0.37 ms / 0.68 ms** | `< 0.5 ms` | **`0.34 ms / 0.75 ms`** | **-8.1% p50** | ✅ |

## `PhoneBox.app` Menu Bar Mode Telemetry (10s Steady-State Idle)
When launched from `rust/dist/PhoneBox.app/Contents/MacOS/PhoneBoxAgent` with the native AppKit `NSStatusItem` active (`MacMenuBar.m` using event-driven `NSMenuDelegate::menuWillOpen:` + `[NSApp run]` instead of `.NET`'s 2 Hz poll loop):
- **Physical Footprint (`top` MEM)**: **`16 MB`** *(vs `.NET 10` headless `105.03 MB`, `-84.8%`)*; RSS `77.83 MB` (includes macOS shared AppKit/WindowServer mappings)
- **Idle CPU**: **`0.02%`**
- **Idle Wakeups/s**: **`0.00 / s`**
- **Idle Power Score**: **`0.02`**
- **Clean `SIGTERM` shutdown**: `exit_code = 0`

## Raw Data
- `.NET 10` reference: [baseline-dotnet.json](baseline-dotnet.json)
- Pure Rust final: [baseline-rust.json](baseline-rust.json)
