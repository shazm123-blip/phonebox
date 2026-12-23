import Foundation

// MARK: - Thermal HUD Enums

public enum ThermalWindow: String, CaseIterable, Equatable, Sendable {
    case m10 = "10m"
    case m30 = "30m"
    case h1 = "1h"

    public var label: String { rawValue }

    public var windowSeconds: Int64 {
        switch self {
        case .m10: return 600
        case .m30: return 1800
        case .h1: return 3600
        }
    }
}

public enum ThermalFanModeSegment: String, CaseIterable, Equatable, Sendable {
    case auto
    case quiet
    case balanced
    case strongCooling
    case manual

    public var title: String {
        switch self {
        case .auto: return "Auto"
        case .quiet: return "Quiet"
        case .balanced: return "Balanced"
        case .strongCooling: return "Strong Cooling"
        case .manual: return "Manual"
        }
    }

    public var compactTitle: String {
        switch self {
        case .auto: return "Auto"
        case .quiet: return "Quiet"
        case .balanced: return "Balanced"
        case .strongCooling: return "Strong"
        case .manual: return "Manual"
        }
    }
}

public enum ThermalStatusLevel: String, Equatable, Sendable {
    case cool
    case normal
    case warm
    case hot

    public static func parse(_ raw: String) -> ThermalStatusLevel {
        switch raw.lowercased() {
        case "cool": return .cool
        case "warm": return .warm
        case "hot": return .hot
        default: return .normal
        }
    }

    public var title: String {
        switch self {
        case .cool: return "Cool"
        case .normal: return "Normal"
        case .warm: return "Warm"
        case .hot: return "Hot"
        }
    }
}

public enum ThermalMemoryCellState: Equatable, Sendable {
    case active
    case compressed
    case cached
    case free
}

// MARK: - Snapshot Models

public struct ThermalHostInfo: Equatable, Sendable {
    public let model: String
    public let chip: String
    public let readOnly: Bool

    public init(model: String, chip: String, readOnly: Bool) {
        self.model = model
        self.chip = chip
        self.readOnly = readOnly
    }
}

public struct ThermalFanInfo: Equatable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let rpm: Double
    public let minRpm: Double
    public let maxRpm: Double
    public let targetRpm: Double
    public let mode: String
    public let pct: Double

    public init(
        id: String,
        name: String,
        rpm: Double,
        minRpm: Double,
        maxRpm: Double,
        targetRpm: Double,
        mode: String,
        pct: Double
    ) {
        self.id = id
        self.name = name
        self.rpm = rpm
        self.minRpm = minRpm
        self.maxRpm = maxRpm
        self.targetRpm = targetRpm
        self.mode = mode
        self.pct = pct
    }

    public var actualFraction: Double {
        guard maxRpm > 0 else { return 0 }
        if rpm <= 0 { return 0 }
        let span = max(1, maxRpm - minRpm)
        if rpm <= minRpm {
            return min(1, max(0.06, (rpm / maxRpm)))
        }
        return min(1, max(0, (rpm - minRpm) / span))
    }

    public var targetFraction: Double {
        guard maxRpm > 0 else { return 0 }
        if targetRpm <= 0 { return actualFraction }
        let span = max(1, maxRpm - minRpm)
        if targetRpm <= minRpm {
            return min(1, max(0.06, (targetRpm / maxRpm)))
        }
        return min(1, max(0, (targetRpm - minRpm) / span))
    }
}

public struct ThermalTempsInfo: Equatable, Sendable {
    public let cpu: Double?
    public let gpu: Double?
    public let ssd: Double?
    public let battery: Double?
    public let peak: Double?
    public let status: ThermalStatusLevel
    public let dominantSensor: String
    public let dominantTemp: Double?

    public init(
        cpu: Double?,
        gpu: Double?,
        ssd: Double?,
        battery: Double?,
        peak: Double?,
        status: ThermalStatusLevel,
        dominantSensor: String,
        dominantTemp: Double?
    ) {
        self.cpu = cpu
        self.gpu = gpu
        self.ssd = ssd
        self.battery = battery
        self.peak = peak
        self.status = status
        self.dominantSensor = dominantSensor
        self.dominantTemp = dominantTemp
    }
}

public struct ThermalCoreInfo: Equatable, Sendable, Identifiable {
    public var id: Int { index }
    public let index: Int
    public let isPerformance: Bool
    public let load: Double

    public init(index: Int, isPerformance: Bool, load: Double) {
        self.index = index
        self.isPerformance = isPerformance
        self.load = load
    }
}

public struct ThermalCpuInfo: Equatable, Sendable {
    public let pct: Double
    public let freqGhz: Double?
    public let maxFreqGhz: Double?
    public let pCoreCount: Int
    public let eCoreCount: Int
    public let cores: [ThermalCoreInfo]

    public init(
        pct: Double,
        freqGhz: Double?,
        maxFreqGhz: Double?,
        pCoreCount: Int,
        eCoreCount: Int,
        cores: [ThermalCoreInfo]
    ) {
        self.pct = pct
        self.freqGhz = freqGhz
        self.maxFreqGhz = maxFreqGhz
        self.pCoreCount = pCoreCount
        self.eCoreCount = eCoreCount
        self.cores = cores
    }
}

public struct ThermalMemoryInfo: Equatable, Sendable {
    public let usedGb: Double
    public let totalGb: Double
    public let activeGb: Double
    public let wiredGb: Double
    public let compressedGb: Double
    public let cachedGb: Double
    public let freeGb: Double
    public let pressurePct: Double

    public init(
        usedGb: Double,
        totalGb: Double,
        activeGb: Double,
        wiredGb: Double,
        compressedGb: Double,
        cachedGb: Double,
        freeGb: Double,
        pressurePct: Double
    ) {
        self.usedGb = usedGb
        self.totalGb = totalGb
        self.activeGb = activeGb
        self.wiredGb = wiredGb
        self.compressedGb = compressedGb
        self.cachedGb = cachedGb
        self.freeGb = freeGb
        self.pressurePct = pressurePct
    }

    /// Generates a fixed-count cell matrix (default 2 rows × 16 cols = 32 cells) filled column-first.
    public func matrixCells(count: Int = 32) -> [ThermalMemoryCellState] {
        guard count > 0, totalGb > 0 else {
            return Array(repeating: .free, count: max(0, count))
        }
        let primaryGb = max(0, activeGb + wiredGb)
        let primaryRatio = min(1, primaryGb / totalGb)
        let compRatio = min(max(0, 1 - primaryRatio), max(0, compressedGb) / totalGb)
        let cacheRatio = min(max(0, 1 - primaryRatio - compRatio), max(0, cachedGb) / totalGb)

        var activeCells = Int((primaryRatio * Double(count)).rounded())
        if primaryGb > 0.2 && activeCells == 0 { activeCells = 1 }
        var compCells = Int((compRatio * Double(count)).rounded())
        if compressedGb > 0.5 && compCells == 0 && activeCells < count { compCells = 1 }
        var cacheCells = Int((cacheRatio * Double(count)).rounded())
        if activeCells + compCells > count {
            compCells = max(0, count - activeCells)
        }
        if activeCells + compCells + cacheCells > count {
            cacheCells = max(0, count - activeCells - compCells)
        }
        let freeCells = max(0, count - activeCells - compCells - cacheCells)
        return Array(repeating: .active, count: activeCells)
            + Array(repeating: .compressed, count: compCells)
            + Array(repeating: .cached, count: cacheCells)
            + Array(repeating: .free, count: freeCells)
    }
}

public struct ThermalNetworkInfo: Equatable, Sendable {
    public let downBps: Double
    public let upBps: Double
    public let historyDown: [Double]
    public let historyUp: [Double]

    public init(downBps: Double, upBps: Double, historyDown: [Double], historyUp: [Double]) {
        self.downBps = downBps
        self.upBps = upBps
        self.historyDown = historyDown
        self.historyUp = historyUp
    }
}

public struct ThermalGpuInfo: Equatable, Sendable {
    public let name: String
    public let pct: Double
    public let temp: Double?
    public let history: [Double]

    public init(name: String, pct: Double, temp: Double?, history: [Double]) {
        self.name = name
        self.pct = pct
        self.temp = temp
        self.history = history
    }
}

public struct ThermalStorageInfo: Equatable, Sendable {
    public let name: String
    public let usedGb: Double
    public let totalGb: Double
    public let readBps: Double
    public let writeBps: Double
    public let historyRead: [Double]
    public let historyWrite: [Double]

    public init(
        name: String,
        usedGb: Double,
        totalGb: Double,
        readBps: Double,
        writeBps: Double,
        historyRead: [Double],
        historyWrite: [Double]
    ) {
        self.name = name
        self.usedGb = usedGb
        self.totalGb = totalGb
        self.readBps = readBps
        self.writeBps = writeBps
        self.historyRead = historyRead
        self.historyWrite = historyWrite
    }
}

public struct ThermalPowerInfo: Equatable, Sendable {
    public let hasBattery: Bool
    public let batteryPct: Double?
    public let externalConnected: Bool
    public let isCharging: Bool
    public let fullyCharged: Bool
    public let adapterWatts: Double
    public let systemWatts: Double
    public let batteryWatts: Double
    public let adapterRatedWatts: Double?

    public init(
        hasBattery: Bool,
        batteryPct: Double?,
        externalConnected: Bool,
        isCharging: Bool,
        fullyCharged: Bool,
        adapterWatts: Double,
        systemWatts: Double,
        batteryWatts: Double,
        adapterRatedWatts: Double?
    ) {
        self.hasBattery = hasBattery
        self.batteryPct = batteryPct
        self.externalConnected = externalConnected
        self.isCharging = isCharging
        self.fullyCharged = fullyCharged
        self.adapterWatts = adapterWatts
        self.systemWatts = systemWatts
        self.batteryWatts = batteryWatts
        self.adapterRatedWatts = adapterRatedWatts
    }
}

public struct ThermalAppItem: Equatable, Sendable, Identifiable {
    public var id: String { name }
    public let name: String
    public let title: String
    public let cpu: Double
    public let memMb: Double
    public let count: Int

    public init(name: String, title: String, cpu: Double, memMb: Double, count: Int) {
        self.name = name
        self.title = title
        self.cpu = cpu
        self.memMb = memMb
        self.count = count
    }

    public var displayName: String {
        title.isEmpty ? name : title
    }
}

public struct ThermalTopAppsInfo: Equatable, Sendable {
    public let appCount: Int
    public let totalCpuPct: Double
    public let apps: [ThermalAppItem]

    public init(appCount: Int, totalCpuPct: Double, apps: [ThermalAppItem]) {
        self.appCount = appCount
        self.totalCpuPct = totalCpuPct
        self.apps = apps
    }
}

public struct ThermalSeriesPoint: Equatable, Sendable {
    public let timestamp: Int64
    public let cpu: Double?
    public let gpu: Double?
    public let ssd: Double?
    public let battery: Double?
    public let fanRpm: Double
    public let fanPct: Double

    public init(
        timestamp: Int64,
        cpu: Double?,
        gpu: Double?,
        ssd: Double?,
        battery: Double?,
        fanRpm: Double,
        fanPct: Double
    ) {
        self.timestamp = timestamp
        self.cpu = cpu
        self.gpu = gpu
        self.ssd = ssd
        self.battery = battery
        self.fanRpm = fanRpm
        self.fanPct = fanPct
    }
}

public struct ThermalUptimeParts: Equatable, Sendable {
    public let days: Int
    public let hours: Int
    public let minutes: Int
    public let seconds: Int

    public init(days: Int, hours: Int, minutes: Int, seconds: Int) {
        self.days = days
        self.hours = hours
        self.minutes = minutes
        self.seconds = seconds
    }
}

public struct ThermalTempBounds: Equatable, Sendable {
    public let minC: Double
    public let maxC: Double
    public let ticks: [Double]

    public init(minC: Double, maxC: Double, ticks: [Double]) {
        self.minC = minC
        self.maxC = maxC
        self.ticks = ticks
    }
}

public struct ThermalSnapshot: Equatable, Sendable {
    public let updatedAt: Int64
    public let host: ThermalHostInfo
    public let fanMode: String
    public let fans: [ThermalFanInfo]
    public let temps: ThermalTempsInfo
    public let cpu: ThermalCpuInfo
    public let memory: ThermalMemoryInfo
    public let network: ThermalNetworkInfo
    public let gpu: ThermalGpuInfo
    public let storage: ThermalStorageInfo
    public let power: ThermalPowerInfo
    public let topApps: ThermalTopAppsInfo
    public let uptimeSec: Int64
    public let series10m: [ThermalSeriesPoint]
    public let series30m: [ThermalSeriesPoint]
    public let series1h: [ThermalSeriesPoint]

    public var activeModeSegment: ThermalFanModeSegment {
        fanMode.lowercased() == "manual" ? .manual : .auto
    }

    public func series(for window: ThermalWindow) -> [ThermalSeriesPoint] {
        switch window {
        case .m10: return series10m
        case .m30: return series30m
        case .h1: return series1h
        }
    }

    public func peakTemp(for window: ThermalWindow) -> Double? {
        let pts = series(for: window)
        var best: Double?
        for p in pts {
            for v in [p.cpu, p.gpu, p.ssd, p.battery].compactMap({ $0 }) {
                best = best.map { max($0, v) } ?? v
            }
        }
        for v in [temps.cpu, temps.gpu, temps.ssd, temps.battery, temps.peak, temps.dominantTemp].compactMap({ $0 }) {
            best = best.map { max($0, v) } ?? v
        }
        return best
    }
}

// MARK: - Parser & Math Helpers

public enum ThermalTelemetryMath {
    public static func parse(_ raw: PanelValue) -> ThermalSnapshot? {
        guard case .object = raw else { return nil }
        let updatedAt = Int64(raw["updatedAt"].double ?? 0)
        let hostVal = raw["host"]
        let host = ThermalHostInfo(
            model: hostVal["model"].string.isEmpty ? "Mac" : hostVal["model"].string,
            chip: hostVal["chip"].string.isEmpty ? "Apple Silicon" : hostVal["chip"].string,
            readOnly: hostVal["readOnly"].bool(true)
        )

        let fans: [ThermalFanInfo] = raw["fans"].list.enumerated().map { idx, f in
            ThermalFanInfo(
                id: f["id"].string.isEmpty ? "fan\(idx)" : f["id"].string,
                name: f["name"].string.isEmpty ? "Fan \(idx + 1)" : f["name"].string,
                rpm: max(0, f["rpm"].double ?? 0),
                minRpm: max(0, f["minRpm"].double ?? 0),
                maxRpm: max(0, f["maxRpm"].double ?? 0),
                targetRpm: max(0, f["targetRpm"].double ?? 0),
                mode: f["mode"].string.isEmpty ? "auto" : f["mode"].string,
                pct: min(100, max(0, f["pct"].double ?? 0))
            )
        }

        let tVal = raw["temps"]
        let temps = ThermalTempsInfo(
            cpu: tVal["cpu"].double,
            gpu: tVal["gpu"].double,
            ssd: tVal["ssd"].double,
            battery: tVal["battery"].double,
            peak: tVal["peak"].double,
            status: ThermalStatusLevel.parse(tVal["status"].string),
            dominantSensor: tVal["dominantSensor"].string.isEmpty ? "cpu" : tVal["dominantSensor"].string,
            dominantTemp: tVal["dominantTemp"].double
        )

        let cVal = raw["cpu"]
        let cores: [ThermalCoreInfo] = cVal["cores"].list.enumerated().map { idx, c in
            ThermalCoreInfo(
                index: c["index"].int(idx),
                isPerformance: c["kind"].string.lowercased() != "e",
                load: min(100, max(0, c["load"].double ?? 0))
            )
        }
        let cpu = ThermalCpuInfo(
            pct: min(100, max(0, cVal["pct"].double ?? 0)),
            freqGhz: cVal["freqGhz"].double,
            maxFreqGhz: cVal["maxFreqGhz"].double,
            pCoreCount: cVal["pCoreCount"].int(),
            eCoreCount: cVal["eCoreCount"].int(),
            cores: cores
        )

        let mVal = raw["memory"]
        let memory = ThermalMemoryInfo(
            usedGb: max(0, mVal["usedGb"].double ?? 0),
            totalGb: max(0, mVal["totalGb"].double ?? 0),
            activeGb: max(0, mVal["activeGb"].double ?? 0),
            wiredGb: max(0, mVal["wiredGb"].double ?? 0),
            compressedGb: max(0, mVal["compressedGb"].double ?? 0),
            cachedGb: max(0, mVal["cachedGb"].double ?? 0),
            freeGb: max(0, mVal["freeGb"].double ?? 0),
            pressurePct: min(100, max(0, mVal["pressurePct"].double ?? 0))
        )

        let nVal = raw["network"]
        let network = ThermalNetworkInfo(
            downBps: max(0, nVal["downBps"].double ?? 0),
            upBps: max(0, nVal["upBps"].double ?? 0),
            historyDown: nVal["historyDown"].list.compactMap(\.double),
            historyUp: nVal["historyUp"].list.compactMap(\.double)
        )

        let gVal = raw["gpu"]
        let gpu = ThermalGpuInfo(
            name: gVal["name"].string.isEmpty ? "GPU" : gVal["name"].string,
            pct: min(100, max(0, gVal["pct"].double ?? 0)),
            temp: gVal["temp"].double,
            history: gVal["history"].list.compactMap(\.double)
        )

        let sVal = raw["storage"]
        let storage = ThermalStorageInfo(
            name: sVal["name"].string.isEmpty ? "Storage" : sVal["name"].string,
            usedGb: max(0, sVal["usedGb"].double ?? 0),
            totalGb: max(0, sVal["totalGb"].double ?? 0),
            readBps: max(0, sVal["readBps"].double ?? 0),
            writeBps: max(0, sVal["writeBps"].double ?? 0),
            historyRead: sVal["historyRead"].list.compactMap(\.double),
            historyWrite: sVal["historyWrite"].list.compactMap(\.double)
        )

        let pVal = raw["power"]
        let power = ThermalPowerInfo(
            hasBattery: pVal["hasBattery"].bool(false),
            batteryPct: pVal["batteryPct"].double,
            externalConnected: pVal["externalConnected"].bool(true),
            isCharging: pVal["isCharging"].bool(false),
            fullyCharged: pVal["fullyCharged"].bool(false),
            adapterWatts: max(0, pVal["adapterWatts"].double ?? 0),
            systemWatts: max(0, pVal["systemWatts"].double ?? 0),
            batteryWatts: pVal["batteryWatts"].double ?? 0,
            adapterRatedWatts: pVal["adapterRatedWatts"].double
        )

        let aVal = raw["topApps"]
        let apps: [ThermalAppItem] = aVal["apps"].list.map { item in
            ThermalAppItem(
                name: item["name"].string,
                title: item["title"].string,
                cpu: max(0, item["cpu"].double ?? 0),
                memMb: max(0, item["memMb"].double ?? 0),
                count: max(1, item["count"].int(1))
            )
        }
        let topApps = ThermalTopAppsInfo(
            appCount: max(apps.count, aVal["appCount"].int()),
            totalCpuPct: max(0, aVal["totalCpuPct"].double ?? cpu.pct),
            apps: apps
        )

        func parsePoints(_ arr: PanelValue) -> [ThermalSeriesPoint] {
            arr.list.map { p in
                ThermalSeriesPoint(
                    timestamp: Int64(p["t"].double ?? 0),
                    cpu: p["cpu"].double,
                    gpu: p["gpu"].double,
                    ssd: p["ssd"].double,
                    battery: p["battery"].double,
                    fanRpm: max(0, p["fanRpm"].double ?? 0),
                    fanPct: min(100, max(0, p["fanPct"].double ?? 0))
                )
            }
        }

        let serVal = raw["series"]
        return ThermalSnapshot(
            updatedAt: updatedAt,
            host: host,
            fanMode: raw["fanMode"].string.isEmpty ? "auto" : raw["fanMode"].string,
            fans: fans,
            temps: temps,
            cpu: cpu,
            memory: memory,
            network: network,
            gpu: gpu,
            storage: storage,
            power: power,
            topApps: topApps,
            uptimeSec: Int64(max(0, raw["uptimeSec"].double ?? 0)),
            series10m: parsePoints(serVal["10m"]),
            series30m: parsePoints(serVal["30m"]),
            series1h: parsePoints(serVal["1h"])
        )
    }

    // MARK: - Chart Bounds & Normalization

    /// Computes clean 10°-stepped Y-axis bounds (e.g. 20°, 30°, 40°, 50°) matching the Fanito chart.
    public static func temperatureBounds(for points: [ThermalSeriesPoint]) -> ThermalTempBounds {
        var lo = Double.greatestFiniteMagnitude
        var hi = -Double.greatestFiniteMagnitude
        for p in points {
            for v in [p.cpu, p.gpu, p.ssd, p.battery].compactMap({ $0 }) {
                lo = min(lo, v)
                hi = max(hi, v)
            }
        }
        if lo > hi {
            return ThermalTempBounds(minC: 20, maxC: 60, ticks: [20, 30, 40, 50])
        }
        let minC = max(10, floor((lo - 4) / 10.0) * 10.0)
        var maxC = ceil((hi + 4) / 10.0) * 10.0
        if maxC - minC < 30 {
            maxC = minC + 30
        }
        let step: Double = (maxC - minC) > 40 ? 20.0 : 10.0
        if step == 20.0 {
            let alignedMax = ceil(maxC / 20.0) * 20.0
            maxC = alignedMax
        }
        var ticks: [Double] = []
        var cur = minC
        while cur <= maxC + 0.01 {
            ticks.append(cur)
            cur += step
        }
        return ThermalTempBounds(minC: minC, maxC: maxC, ticks: ticks)
    }

    /// Log-normalized 0...1 dot intensity array padded to `count` slots (newest on right).
    public static func normalizedLogSeries(_ values: [Double], count: Int, floorBps: Double = 2048) -> [Double] {
        guard count > 0 else { return [] }
        let tail = values.count > count ? Array(values.suffix(count)) : values
        let pad = Array(repeating: 0.0, count: max(0, count - tail.count))
        let combined = pad + tail
        let peak = max(floorBps, combined.max() ?? floorBps)
        let logPeak = log10(peak + 1.0)
        guard logPeak > 0 else { return Array(repeating: 0.0, count: count) }
        return combined.map { v in
            guard v > 1 else { return 0.0 }
            return min(1.0, max(0.08, log10(v + 1.0) / logPeak))
        }
    }

    /// Paired bidirectional Disk Read/Write normalized bars (0...1), newest on right.
    public static func normalizedDiskWaves(
        reads: [Double],
        writes: [Double],
        count: Int
    ) -> [(read: Double, write: Double)] {
        guard count > 0 else { return [] }
        let rTail = reads.count > count ? Array(reads.suffix(count)) : Array(repeating: 0.0, count: count - reads.count) + reads
        let wTail = writes.count > count ? Array(writes.suffix(count)) : Array(repeating: 0.0, count: count - writes.count) + writes
        let peak = max(262_144.0, max(rTail.max() ?? 0, wTail.max() ?? 0))
        return zip(rTail, wTail).map { r, w in
            let rn = r > 128 ? min(1.0, max(0.10, pow(r / peak, 0.45))) : 0.0
            let wn = w > 128 ? min(1.0, max(0.10, pow(w / peak, 0.45))) : 0.0
            return (rn, wn)
        }
    }

    /// Normalized widths (sum <= 1.0) for Top CPU Apps segmented bar.
    public static func appShareFractions(apps: [ThermalAppItem], totalCpuPct: Double, maxCount: Int = 5) -> [Double] {
        let top = Array(apps.prefix(maxCount))
        let denom = max(100.0, max(totalCpuPct, top.reduce(0) { $0 + $1.cpu }))
        return top.map { app in
            min(1.0, max(0.0, app.cpu / denom))
        }
    }

    // MARK: - Formatting

    public static func formatRpm(_ rpm: Double) -> String {
        "\(Int(rpm.rounded()))"
    }

    public static func formatTempShort(_ c: Double?) -> String {
        guard let c, c.isFinite else { return "—" }
        return "\(Int(c.rounded()))°"
    }

    public static func formatTempC(_ c: Double?) -> String {
        guard let c, c.isFinite else { return "—" }
        return "\(Int(c.rounded()))°C"
    }

    public static func formatGhz(_ ghz: Double?) -> String? {
        guard let ghz, ghz.isFinite, ghz > 0 else { return nil }
        return String(format: "%.2f GHz", ghz)
    }

    public static func formatCompactMemory(usedGb: Double, totalGb: Double) -> String {
        let totalStr = abs(totalGb.rounded() - totalGb) < 0.05
            ? String(format: "%.0f GB", totalGb)
            : String(format: "%.1f GB", totalGb)
        return String(format: "%.1f GB / %@", usedGb, totalStr)
    }

    public static func formatStoragePair(usedGb: Double, totalGb: Double) -> String {
        func fmt(_ gb: Double, preferInt: Bool) -> String {
            if gb >= 1000.0 {
                let tb = gb / 1000.0
                if preferInt && abs(tb.rounded() - tb) < 0.06 {
                    return String(format: "%.0f TB", tb)
                }
                return String(format: "%.2f TB", tb)
            }
            if preferInt && abs(gb.rounded() - gb) < 0.06 {
                return String(format: "%.0f GB", gb)
            }
            return String(format: "%.0f GB", gb)
        }
        return "\(fmt(usedGb, preferInt: false)) / \(fmt(totalGb, preferInt: true))"
    }

    public static func formatCompactBytesRate(_ bps: Double, ultraCompact: Bool = false) -> String {
        let v = max(0, bps)
        if v >= 1_000_000_000 {
            let gb = v / 1_000_000_000
            return ultraCompact ? String(format: "%.1fG", gb) : String(format: "%.1f GB", gb)
        }
        if v >= 1_000_000 {
            let mb = v / 1_000_000
            if ultraCompact {
                return mb >= 10 ? String(format: "%.0fM", mb) : String(format: "%.1fM", mb)
            }
            return mb >= 10 ? String(format: "%.0f MB", mb) : String(format: "%.1f MB", mb)
        }
        if v >= 1_000 {
            let kb = v / 1_000
            return ultraCompact ? String(format: "%.0fK", kb) : String(format: "%.0f KB", kb)
        }
        return ultraCompact ? String(format: "%.0fB", v) : String(format: "%.0f B", v)
    }

    public static func formatWatts(_ watts: Double) -> String {
        let rounded = Int(watts.rounded())
        return "\(rounded) W"
    }

    public static func uptimeParts(_ seconds: Int64) -> ThermalUptimeParts {
        let s = max(0, seconds)
        let days = Int(s / 86_400)
        let hours = Int((s % 86_400) / 3_600)
        let minutes = Int((s % 3_600) / 60)
        let secs = Int(s % 60)
        return ThermalUptimeParts(days: days, hours: hours, minutes: minutes, seconds: secs)
    }

    public static func formatClockHHMM(_ unixTimestamp: Int64, timeZone: TimeZone = .current) -> String {
        guard unixTimestamp > 0 else { return "—" }
        let date = Date(timeIntervalSince1970: TimeInterval(unixTimestamp))
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = timeZone
        let comps = cal.dateComponents([.hour, .minute], from: date)
        let h = comps.hour ?? 0
        let m = comps.minute ?? 0
        return String(format: "%d:%02d", h, m)
    }

    public static func ruleCaption(for snapshot: ThermalSnapshot) -> String {
        let tempText = formatTempC(snapshot.temps.dominantTemp ?? snapshot.temps.cpu ?? snapshot.temps.gpu)
        if snapshot.fans.isEmpty {
            return "被动散热 · CPU / GPU 最高温度 \(tempText)"
        }
        if snapshot.fanMode.lowercased() == "manual" {
            return "SMC 手动转速生效中（只读监控）· 当前最高 \(tempText)"
        }
        return "macOS SMC 自动控温（只读监控）· CPU/GPU 较高值 \(tempText)"
    }
}
