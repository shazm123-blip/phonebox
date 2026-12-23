import Foundation

// MARK: - AI Usage Filter & Model Types

public enum DinggaoUsageOriginFilter: String, CaseIterable, Equatable, Sendable {
    case all
    case cindy
    case external

    public var label: String {
        switch self {
        case .all: return "全部"
        case .cindy: return "Cindy"
        case .external: return "外部"
        }
    }
}

public enum DinggaoUsageRange: String, CaseIterable, Equatable, Sendable {
    case today
    case week7 = "7d"
    case days30 = "30d"

    public var label: String {
        switch self {
        case .today: return "今日"
        case .week7: return "7天"
        case .days30: return "30天"
        }
    }

    public var windowTitle: String {
        switch self {
        case .today: return "今日累计"
        case .week7: return "近 7 天总计"
        case .days30: return "近 30 天总计"
        }
    }

    public var shortPeriodLabel: String {
        switch self {
        case .today: return "今日"
        case .week7: return "近 7 天"
        case .days30: return "近 30 天"
        }
    }

    public var dayCount: Int {
        switch self {
        case .today: return 1
        case .week7: return 7
        case .days30: return 30
        }
    }
}

public enum DinggaoUsageBreakdownMode: String, CaseIterable, Equatable, Sendable {
    case tools
    case models

    public var label: String {
        switch self {
        case .tools: return "按工具"
        case .models: return "按模型"
        }
    }
}

public enum DinggaoUsageFamily: String, CaseIterable, Equatable, Sendable, Hashable {
    case antigravity
    case codex
    case plugin
    case claude
    case pi

    public static func parse(_ raw: String) -> DinggaoUsageFamily {
        switch raw.lowercased() {
        case "antigravity", "agy": return .antigravity
        case "codex": return .codex
        case "plugin": return .plugin
        case "claude", "claude-code": return .claude
        default: return .pi
        }
    }

    public var legendTitle: String {
        switch self {
        case .antigravity: return "Antigravity"
        case .codex: return "Codex"
        case .plugin: return "插件引擎"
        case .claude: return "Claude"
        case .pi: return "Pi / 其他"
        }
    }

    public var symbolName: String {
        switch self {
        case .antigravity: return "sparkle"
        case .codex: return "circle.inset.filled"
        case .plugin: return "puzzlepiece.extension.fill"
        case .claude: return "asterisk"
        case .pi: return "waveform.path"
        }
    }

    public var seriesIndex: Int {
        switch self {
        case .antigravity: return 0
        case .codex: return 1
        case .plugin: return 2
        case .claude: return 3
        case .pi: return 4
        }
    }
}

/// Standard API price estimate, kept independent of recorded SDK charges.
public struct UsageEstimate: Equatable, Sendable {
    public private(set) var pricedTokens: Int64 = 0
    public private(set) var excludedTokens: Int64 = 0

    public func unpricedTokens(in tokens: Int64) -> Int64 {
        max(0, tokens - pricedTokens - excludedTokens)
    }
    public private(set) var input = 0.0, output = 0.0, cacheRead = 0.0, cacheWrite = 0.0
    public var total: Double { input + output + cacheRead + cacheWrite }

    init(_ value: PanelValue = .null) {
        excludedTokens = Int64(exactly: value["excludedTokens"].double ?? 0) ?? 0
        pricedTokens = Int64(exactly: value["pricedTokens"].double ?? 0) ?? 0
        input = value["input"].double ?? 0
        output = value["output"].double ?? 0
        cacheRead = value["cacheRead"].double ?? 0
        cacheWrite = value["cacheWrite"].double ?? 0
    }

    mutating func add(_ other: Self) {
        pricedTokens += other.pricedTokens
        excludedTokens += other.excludedTokens
        input += other.input
        output += other.output
        cacheRead += other.cacheRead
        cacheWrite += other.cacheWrite
    }

    public func label(tokens: Int64) -> String {
        guard tokens > 0 else { return "$0.00" }
        guard pricedTokens > 0 else { return excludedTokens >= tokens ? "不计价" : "未定价" }
        let dollars = DinggaoUsageFormat.usd(total)
        if unpricedTokens(in: tokens) > 0 { return "部分 " + dollars }
        return dollars.hasPrefix("<") ? dollars : "≈" + dollars
    }
}

/// Account cycles are independent of the dashboard's calendar and source filters.
public struct DinggaoQuotaCycle: Equatable, Sendable {
    public let provider: String
    public let seconds: Int
    public let remainingPercent: Double
    public let syncedAt: Date?
    public let syncLabel: String
    public let startLabel: String
    public let resetLabel: String
    public let usedTokens: Int64?
    public let estimate: UsageEstimate
    public let remainingTokens: Int64?
    public let remainingUsd: Double?
    public let passiveSample: Bool
    public let lowSample: Bool

    public func isSyncOverdue(at now: Date) -> Bool {
        guard !passiveSample, let syncedAt else { return false }
        return now.timeIntervalSince(syncedAt) > 180
    }

    // The shared Antigravity partner pool cannot be separated into individual models.
    public var isClaudePool: Bool {
        Self.isClaudePool(id: "", name: provider, label: "")
    }

    // The quota feed carries the shared pool in its original limit label,
    // whereas the usage feed names the pool directly.
    fileprivate static func isClaudePool(id: String, name: String, label: String) -> Bool {
        let key = id.lowercased()
        return key == "claude" || key.hasPrefix("claude@")
            || name.localizedCaseInsensitiveContains("claude")
            || label.localizedCaseInsensitiveContains("Claude/GPT")
    }

    public var usedLabel: String {
        guard let tokens = usedTokens else { return resetLabel.isEmpty ? "暂无重置时间" : "无本机记录" }
        return DinggaoUsageFormat.tokens(tokens) + " · " + estimate.label(tokens: tokens)
    }

    public var remainingPriceLabel: String {
        guard let tokens = remainingTokens else { return "—" }
        let partial = tokens > 0 && estimate.unpricedTokens(in: usedTokens ?? 0) > 0
        let dollars = remainingUsd.map { (partial ? "部分 " : "") + DinggaoUsageFormat.usd($0) }
        return dollars ?? (partial ? "未定价" : "不计价")
    }

    public var remainingLabel: String {
        guard let tokens = remainingTokens else { return "—" }
        return DinggaoUsageFormat.tokens(tokens) + " · " + remainingPriceLabel
    }
}

public struct DinggaoUsageTotals: Equatable, Sendable {
    public var input: Int64
    public var output: Int64
    public var cacheRead: Int64
    public var cacheWrite: Int64
    // Only explicit ledger counts and observed, token-bearing requests.
    public var turns: Int64
    public var requestCount: Int64 = 0
    public var priceDate = ""
    public var estimate = UsageEstimate()
    public var costUsd: Double

    public init(
        input: Int64 = 0,
        output: Int64 = 0,
        cacheRead: Int64 = 0,
        cacheWrite: Int64 = 0,
        turns: Int64 = 0,
        costUsd: Double = 0
    ) {
        self.input = input
        self.output = output
        self.cacheRead = cacheRead
        self.cacheWrite = cacheWrite
        self.turns = turns
        self.costUsd = costUsd
    }

    public var total: Int64 { input + output + cacheRead + cacheWrite }
    public var nonCached: Int64 { input + output + cacheWrite }

    public var cacheHitPct: Double? {
        let denom = input + cacheRead + cacheWrite
        guard denom > 0 else { return nil }
        return (Double(cacheRead) * 100.0 / Double(denom) * 10.0).rounded() / 10.0
    }

    public mutating func add(_ other: DinggaoUsageTotals) {
        if priceDate.isEmpty { priceDate = other.priceDate }
        estimate.add(other.estimate)
        input += other.input
        output += other.output
        cacheRead += other.cacheRead
        cacheWrite += other.cacheWrite
        turns += other.turns
        requestCount += other.requestCount
        if other.costUsd.isFinite && other.costUsd > 0 {
            costUsd += other.costUsd
        }
    }
}

public struct DinggaoUsageBarSlice: Equatable, Sendable {
    public let family: DinggaoUsageFamily
    public let tokens: Int64
}

public struct DinggaoUsageBarColumn: Identifiable, Equatable, Sendable {
    public let id: String
    public let axisLabel: String
    public let fullLabel: String
    public let total: Int64
    public let slices: [DinggaoUsageBarSlice]
    public let topSummary: String
}

/// Landscape dashboard geometry in points. Keep the bar chart stable while the
/// request list borrows two row heights from the calendar.
public struct UsageDashboardLayout {
    public let gap, kpiHeight, chartsHeight, heatmapHeight, telemetryHeight: CGFloat

    public init(height: CGFloat, expanded: Bool) {
        gap = height < 700 ? 5 : (height < 750 ? 7 : 8)
        kpiHeight = height < 700 ? 62 : (height < 750 ? 66 : 74)
        telemetryHeight = height < 700 ? 108 : (height < 750 ? 112 : 124)
        let available = height - 38 - kpiHeight - telemetryHeight - 4 * gap
        let table: CGFloat = 46 + 32 + 3 * 44 + 2
        let normal = min(360, max(246, available - table))
        // Reserve both sizes up front. Clamping after expansion would resize
        // the bar chart too on the 704 pt iPad viewport.
        let travel = min(2 * 44, normal - 202)
        let calendar = min(208, max(96 + travel, normal - 112 - gap))
        let extra = expanded ? travel : 0
        chartsHeight = normal - extra
        heatmapHeight = calendar - extra
    }
}

public struct DinggaoUsageHeatmapCell: Identifiable, Equatable, Sendable {
    public let id: String
    public let day: String
    public let month: Int
    public let weekday: Int  // 0 = Monday ... 6 = Sunday
    public let tokens: Int64
    public let level: Int    // 0...4
    public let isToday: Bool
}

public struct DinggaoUsageSubSplit: Identifiable, Equatable, Sendable {
    public let id: String
    public let title: String
    public let originTag: String
    public let isCindy: Bool
    public let totals: DinggaoUsageTotals
    public let sharePct: Double
}

public struct DinggaoUsageBreakdownRow: Identifiable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let family: DinggaoUsageFamily
    public let originTag: String
    public let isCindyOrigin: Bool
    public let totals: DinggaoUsageTotals
    public let todayTokens: Int64
    public let sharePct: Double
    public let secondaryCount: Int
    public let isLiveActive: Bool
    public let liveRatePerMin: Double
    public let peakDayLabel: String
    public let peakDayTokens: Int64
    public let subSplits: [DinggaoUsageSubSplit]

    public var sourceMix: String? {
        guard id.hasPrefix("model::"), subSplits.count > 1 else { return nil }
        let parts = subSplits.prefix(2).map { split in
            let name = split.title.replacingOccurrences(of: "Cindy · ", with: "")
                .replacingOccurrences(of: "Antigravity", with: "AG")
            return name + " " + DinggaoUsageFormat.percent(split.sharePct)
        }
        return parts.joined(separator: " · ") + (subSplits.count > 2 ? " 等" : "")
    }
}

public struct DinggaoUsageLiveAgent: Identifiable, Equatable, Sendable {
    public let id: String
    public let title: String
    public let tool: String
    public let family: DinggaoUsageFamily
    public let isCindy: Bool
    public let model: String
    public let status: DinggaoSessionStatus
    public let contextFill: Double?
    public let ratePerMin: Double?
    public let lastTool: String
    public let rawSession: PanelValue
}

public struct DinggaoUsageTightestQuota: Equatable, Sendable {
    fileprivate let isClaudePool: Bool
    public let providerName: String
    public let limitLabel: String
    public let percent: Double
    public let resetShort: String
    public let severity: DinggaoQuotaSeverity
}

public struct DinggaoUsageSourceInfo: Identifiable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let origin: String
    public let note: String
    public let isSynced: Bool
    public let sessionsCount: Int
    public let recordsCount: Int
    public let lastSyncedMs: Double?
}

public struct DinggaoUsageFamilyShare: Equatable, Sendable {
    public let family: DinggaoUsageFamily
    public let sharePct: Double
}

public struct DinggaoUsageSummary: Equatable, Sendable {
    public let requestList: UsageRequestList?
    public var requestsToday: [UsageRequest]? { requestList?.rows }
    public let hasData: Bool
    public fileprivate(set) var updatedAtMs: Double?
    public let todayStr: String

    // Live telemetry
    public let burnRatePerMin: Double
    public let peakRatePerMin60m: Double
    public let quotaCycles: [DinggaoQuotaCycle]
    public let piUltraMonthTokens: Int64?
    public let lastHourTokens: Int64
    public let lastHourCacheHitPct: Double?
    public let sparkline60m: [Double]
    public let liveAgents: [DinggaoUsageLiveAgent]
    public let waitingAgentsCount: Int
    public let recentIdleNote: String
    fileprivate let quotaCandidates: [DinggaoUsageTightestQuota]

    public var tightestQuota: DinggaoUsageTightestQuota? { tightestQuota(showClaude: true) }

    public func tightestQuota(showClaude: Bool) -> DinggaoUsageTightestQuota? {
        quotaCandidates.lazy.filter { showClaude || !$0.isClaudePool }.max { $0.percent < $1.percent }
    }

    // KPI totals
    public let todayTotal: Int64
    public let todayCindy: Int64
    public let todayExternal: Int64
    public let todayTotals: DinggaoUsageTotals
    public let periodTotals: DinggaoUsageTotals
    /// Subsets of the period total. Never add these to the total again.
    public let subagentTokens: Int64
    public let subagentRecoveredTokens: Int64
    public let periodCindy: Int64
    public let periodExternal: Int64
    public let periodDailyAverage: Int64
    public let activeStreakDays: Int
    public let longestStreakDays: Int
    public let distinctModelCount: Int
    public let syncedSourceCount: Int

    // Charts & lists
    /// A daily ledger can cover requests whose timestamps are no longer available.
    public var unallocatedToday: Int64 {
        guard isHourlyBars else { return 0 }
        return max(0, todayTotal - barColumns.reduce(0) { $0 + $1.total })
    }
    public let barColumns: [DinggaoUsageBarColumn]
    public let barCeiling: Int64
    public let barPeakTotal: Int64
    public let barAverage: Int64
    public let barActiveBuckets: Int
    public let isHourlyBars: Bool
    public let heatmapCells: [DinggaoUsageHeatmapCell]
    fileprivate let tools, models: [DinggaoUsageBreakdownRow]
    fileprivate var breakdown: DinggaoUsageBreakdownMode
    public var breakdownRows: [DinggaoUsageBreakdownRow] { breakdown == .tools ? tools : models }
    public var maxBreakdownSharePct: Double { max(1, breakdownRows.first?.sharePct ?? 100) }

    public func displaying(_ mode: DinggaoUsageBreakdownMode) -> Self {
        var result = self
        result.breakdown = mode
        return result
    }

    public let familyShares: [DinggaoUsageFamilyShare]
    public let sources: [DinggaoUsageSourceInfo]

    public var todayExternalPct: Double {
        let all = todayCindy + todayExternal
        guard all > 0 else { return 0 }
        return Double(todayExternal) * 100.0 / Double(all)
    }

    public var todayOriginSharePct: Double {
        let all = todayCindy + todayExternal
        guard all > 0 else { return 0 }
        return Double(todayTotal) * 100.0 / Double(all)
    }

    public var periodExternalPct: Double {
        let tot = periodCindy + periodExternal
        guard tot > 0 else { return 0 }
        return Double(periodExternal) * 100.0 / Double(tot)
    }

    public var periodOriginSharePct: Double {
        let tot = periodCindy + periodExternal
        guard tot > 0 else { return 0 }
        return Double(periodTotals.total) * 100.0 / Double(tot)
    }

    public var isLiveCacheLow: Bool {
        guard burnRatePerMin >= 500 || lastHourTokens >= 100_000,
            let pct = lastHourCacheHitPct
        else { return false }
        return pct < 70.0
    }
}

// MARK: - Formatting Helpers

public enum DinggaoUsageFormat {
    public static func tokens(_ raw: Int64) -> String {
        let v = max(0, raw)
        let d = Double(v)
        if d >= 1_000_000_000 {
            return String(format: "%.2fB", d / 1_000_000_000.0)
        }
        if d >= 100_000_000 {
            return String(format: "%.1fM", d / 1_000_000.0)
        }
        if d >= 1_000_000 {
            return String(format: "%.1fM", d / 1_000_000.0)
        }
        if d >= 10_000 {
            return String(format: "%.1fK", d / 1_000.0)
        }
        if d >= 1_000 {
            return String(format: "%.1fK", d / 1_000.0)
        }
        return "\(v)"
    }

    public static func usd(_ value: Double) -> String {
        if value > 0 && value < 0.01 { return "<$0.01" }
        return String(format: "$%.2f", value)
    }

    public static func splitHeroValue(_ raw: Int64) -> (number: String, unit: String) {
        let v = max(0, raw)
        let d = Double(v)
        if d >= 1_000_000_000 {
            return (String(format: "%.2f", d / 1_000_000_000.0), "B")
        }
        if d >= 1_000_000 {
            return (String(format: "%.1f", d / 1_000_000.0), "M")
        }
        if d >= 1_000 {
            return (String(format: "%.1f", d / 1_000.0), "K")
        }
        return ("\(v)", "")
    }

    public static func splitRatePerMin(_ rate: Double) -> (number: String, unit: String) {
        let safe = rate.isFinite ? max(0, rate) : 0
        if safe >= 1_000_000 {
            return (String(format: "%.2f", safe / 1_000_000.0), "M/分")
        }
        if safe >= 1_000 {
            let fmt = safe >= 100_000 ? "%.0f" : "%.1f"
            return (String(format: fmt, safe / 1_000.0), "K/分")
        }
        if safe >= 1 {
            return (String(format: "%.0f", safe), "/分")
        }
        return ("0", "/分")
    }

    public static func ratePerMin(_ rate: Double) -> String {
        let pair = splitRatePerMin(rate)
        return pair.number + pair.unit
    }

    public static func axisTokens(_ value: Int64) -> String {
        if value <= 0 { return "0" }
        let d = Double(value)
        if d >= 1_000_000_000 {
            let g = d / 1_000_000_000.0
            return abs(g - g.rounded()) < 0.05 ? String(format: "%.0fB", g) : String(format: "%.1fB", g)
        }
        if d >= 1_000_000 {
            let m = d / 1_000_000.0
            return abs(m - m.rounded()) < 0.05 ? String(format: "%.0fM", m) : String(format: "%.1fM", m)
        }
        if d >= 1_000 {
            return String(format: "%.0fK", (d / 1_000.0).rounded())
        }
        return "\(value)"
    }

    public static func percent(_ value: Double) -> String {
        let clamped = value.isFinite ? min(100, max(0, value)) : 0
        if clamped >= 99.95 { return "100%" }
        if clamped < 0.05 { return "0%" }
        return String(format: "%.1f%%", clamped)
    }

    public static func shortDayLabel(_ ymd: String) -> String {
        let parts = ymd.split(separator: "-")
        guard parts.count == 3 else { return ymd }
        return "\(parts[1])/\(parts[2])"
    }

    public static func chineseDayLabel(_ ymd: String) -> String {
        let parts = ymd.split(separator: "-")
        guard parts.count == 3, let m = Int(parts[1]), let d = Int(parts[2]) else { return ymd }
        return "\(m)月\(d)日"
    }

    public static func niceCeiling(_ maxVal: Int64) -> Int64 {
        guard maxVal > 0 else { return 1_000_000 }
        let d = Double(maxVal)
        let exp = pow(10.0, floor(log10(d)))
        let norm = d / exp
        let step: Double
        if norm <= 1.2 { step = 1.2 }
        else if norm <= 1.6 { step = 1.6 }
        else if norm <= 2.0 { step = 2.0 }
        else if norm <= 2.4 { step = 2.4 }
        else if norm <= 3.2 { step = 3.2 }
        else if norm <= 4.0 { step = 4.0 }
        else if norm <= 5.0 { step = 5.0 }
        else if norm <= 6.0 { step = 6.0 }
        else if norm <= 8.0 { step = 8.0 }
        else { step = 10.0 }
        return max(4, Int64((step * exp).rounded()))
    }
}

/// One instance per visible dashboard. Keep decoding and aggregation off the main actor.
public actor UsageSummaryWorker {
    private var cache = UsageRequestCache()

    public init() {}

    public func summary(usage: PanelValue, work: PanelValue, quotas: PanelValue,
                        origin: DinggaoUsageOriginFilter, range: DinggaoUsageRange,
                        heatmapWeeks: Int, now: Date = Date(),
                        replacing previous: DinggaoUsageSummary? = nil) -> DinggaoUsageSummary? {
        guard !Task.isCancelled else { return nil }
        let next = DinggaoUsageMath.compute(usage: usage, work: work, quotas: quotas, origin: origin,
            range: range, breakdown: .tools, heatmapWeeks: heatmapWeeks, now: now, cache: &cache)
        // The info sheet reads the latest timestamp when opened. Compare with the
        // last *published* value so a cancelled task cannot suppress a later update.
        if var previous {
            previous.updatedAtMs = next.updatedAtMs
            if previous == next { return nil }
        }
        return next
    }
}

// MARK: - Deterministic Aggregator

public enum DinggaoUsageMath {
    private static func originMatches(_ rawOrigin: String, filter: DinggaoUsageOriginFilter) -> Bool {
        switch filter {
        case .all: return true
        case .cindy: return rawOrigin == "cindy"
        case .external: return rawOrigin != "cindy"
        }
    }

    private static func int64Val(_ v: PanelValue) -> Int64 {
        guard let d = v.double, d.isFinite else { return 0 }
        return max(0, Int64(d.rounded()))
    }

    public static func compute(
        usage: PanelValue,
        work: PanelValue,
        quotas: PanelValue,
        origin: DinggaoUsageOriginFilter,
        range: DinggaoUsageRange,
        breakdown: DinggaoUsageBreakdownMode,
        heatmapWeeks: Int = 26,
        now: Date = Date()
    ) -> DinggaoUsageSummary {
        var cache = UsageRequestCache()
        return compute(usage: usage, work: work, quotas: quotas, origin: origin, range: range,
                       breakdown: breakdown, heatmapWeeks: heatmapWeeks, now: now, cache: &cache)
    }

    fileprivate static func compute(
        usage: PanelValue, work: PanelValue, quotas: PanelValue, origin: DinggaoUsageOriginFilter,
        range: DinggaoUsageRange, breakdown: DinggaoUsageBreakdownMode,
        heatmapWeeks: Int, now: Date, cache: inout UsageRequestCache
    ) -> DinggaoUsageSummary {
        let hasData = usage != .null && (!usage["daily"].list.isEmpty || !usage["heatmap"].list.isEmpty)
        let todayStr = usage["today"].string
        let updatedAtMs = usage["updatedAt"].double
        let originKey = origin.rawValue

        // 1. Live telemetry slice
        let live = usage["live"]
        let burnRate = live["burnRatePerMin"][originKey].double ?? 0
        let peakRate = live["peakRatePerMin60m"][originKey].double ?? 0
        let lastHourTokens = int64Val(live["lastHourTokens"][originKey])
        let lastHourCacheHit = live["lastHourCacheHitPct"][originKey].double
        let sparkRaw = live["sparkline60m"][originKey].list.map { $0.double ?? 0 }
        let sparkline = sparkRaw.count == 30
            ? sparkRaw
            : Array(repeating: 0.0, count: max(0, 30 - sparkRaw.count)) + sparkRaw.suffix(30)

        let activeToolIDs = Set(live["activeToolIds"].list.map(\.string))
        let activeModels = Set(live["activeModels"].list.map(\.string))

        // 2. Live active sessions from `work` + per-session live rates
        let sessionRates = live["sessionRates"]
        let requests = cache.list(usage: usage, work: work, origin: origin)
        let (liveAgents, waitingCount, idleNote) = buildLiveAgents(
            origins: cache.origins,
            work: work,
            sessionRates: sessionRates,
            originFilter: origin,
            now: now
        )

        // 3. Tightest quota pressure from `quotas`
        let candidates = quotaCandidates(quotas: quotas, now: now)

        // 4. Parse 30-day rows
        let allDays = usage["daily"].list
        let windowDays = Array(allDays.suffix(range.dayCount))
        var todayCindy: Int64 = 0
        var todayExt: Int64 = 0
        var todayTotals = DinggaoUsageTotals()
        if let todayDay = allDays.last {
            for e in todayDay["entries"].list {
                let rawOrigin = e["origin"].string
                let t = parseTotals(e, priceDate: usage["priceDate"].string)
                if rawOrigin == "cindy" {
                    todayCindy += t.total
                } else {
                    todayExt += t.total
                }
                if originMatches(rawOrigin, filter: origin) {
                    todayTotals.add(t)
                }
            }
        }
        let todayTotal: Int64 = {
            switch origin {
            case .all: return todayCindy + todayExt
            case .cindy: return todayCindy
            case .external: return todayExt
            }
        }()

        // Aggregate period totals, tool rows, model rows, and family totals
        var periodTotals = DinggaoUsageTotals()
        var subagentTokens: Int64 = 0
        var subagentRecoveredTokens: Int64 = 0
        var periodCindy: Int64 = 0
        var periodExt: Int64 = 0
        var distinctModels = Set<String>()

        struct ToolAccum {
            var name: String
            var family: DinggaoUsageFamily
            var isCindy: Bool
            var totals: DinggaoUsageTotals
            var todayTokens: Int64
            var byModel: [String: DinggaoUsageTotals]
            var byDay: [String: Int64]
        }

        struct ModelAccum {
            var family: DinggaoUsageFamily
            var hasCindy: Bool
            var hasExternal: Bool
            var totals: DinggaoUsageTotals
            var todayTokens: Int64
            var byTool: [String: (name: String, isCindy: Bool, totals: DinggaoUsageTotals)]
            var byDay: [String: Int64]
            var dominantFamilyTokens: Int64
        }

        var toolMap: [String: ToolAccum] = [:]
        var modelMap: [String: ModelAccum] = [:]
        var familyTotals: [DinggaoUsageFamily: Int64] = [:]
        var dailyColumns: [DinggaoUsageBarColumn] = []

        for dayObj in windowDays {
            let dayStr = dayObj["day"].string
            let isToday = (!todayStr.isEmpty && dayStr == todayStr)
            var dayByFamily: [DinggaoUsageFamily: Int64] = [:]

            for e in dayObj["entries"].list {
                let rawOrigin = e["origin"].string
                let totals = parseTotals(e, priceDate: usage["priceDate"].string)
                let tok = totals.total
                guard tok > 0 else { continue }

                if rawOrigin == "cindy" {
                    periodCindy += tok
                } else {
                    periodExt += tok
                }
                guard originMatches(rawOrigin, filter: origin) else { continue }

                if rawOrigin == "cindy" {
                    let children = min(tok, int64Val(e["subagentTokens"]))
                    subagentTokens += children
                    subagentRecoveredTokens += min(children, int64Val(e["subagentRecoveredTokens"]))
                }
                let toolID = e["toolId"].string
                let toolName = e["toolName"].string.isEmpty ? toolID : e["toolName"].string
                let family = DinggaoUsageFamily.parse(e["family"].string)
                let model = e["model"].string.isEmpty ? "Unknown" : e["model"].string
                let isCindy = rawOrigin == "cindy"

                periodTotals.add(totals)
                distinctModels.insert(model)
                familyTotals[family, default: 0] += tok
                dayByFamily[family, default: 0] += tok

                var ta = toolMap[toolID] ?? ToolAccum(
                    name: toolName,
                    family: family,
                    isCindy: isCindy,
                    totals: DinggaoUsageTotals(),
                    todayTokens: 0,
                    byModel: [:],
                    byDay: [:]
                )
                ta.totals.add(totals)
                if isToday { ta.todayTokens += tok }
                ta.byModel[model, default: DinggaoUsageTotals()].add(totals)
                ta.byDay[dayStr, default: 0] += tok
                toolMap[toolID] = ta

                var ma = modelMap[model] ?? ModelAccum(
                    family: family,
                    hasCindy: isCindy,
                    hasExternal: !isCindy,
                    totals: DinggaoUsageTotals(),
                    todayTokens: 0,
                    byTool: [:],
                    byDay: [:],
                    dominantFamilyTokens: 0
                )
                ma.totals.add(totals)
                if isCindy { ma.hasCindy = true } else { ma.hasExternal = true }
                if isToday { ma.todayTokens += tok }
                var sub = ma.byTool[toolID] ?? (toolName, isCindy, DinggaoUsageTotals())
                sub.totals.add(totals)
                ma.byTool[toolID] = sub
                if sub.totals.total > ma.dominantFamilyTokens {
                    ma.dominantFamilyTokens = sub.totals.total
                    ma.family = family
                }
                ma.byDay[dayStr, default: 0] += tok
                modelMap[model] = ma
            }

            let slices = DinggaoUsageFamily.allCases.compactMap { fam -> DinggaoUsageBarSlice? in
                guard let v = dayByFamily[fam], v > 0 else { return nil }
                return DinggaoUsageBarSlice(family: fam, tokens: v)
            }
            let dayTotal = slices.reduce(0) { $0 + $1.tokens }
            let topTwo = slices.sorted { $0.tokens > $1.tokens }.prefix(2)
                .map { "\($0.family.legendTitle) \(DinggaoUsageFormat.tokens($0.tokens))" }
                .joined(separator: " · ")
            dailyColumns.append(DinggaoUsageBarColumn(
                id: dayStr,
                axisLabel: isToday ? "今日" : DinggaoUsageFormat.shortDayLabel(dayStr),
                fullLabel: isToday ? "今日" : DinggaoUsageFormat.chineseDayLabel(dayStr),
                total: dayTotal,
                slices: slices,
                topSummary: topTwo
            ))
        }

        // 5. Hourly bars when `today` selected and hourlyToday has data
        let isHourly = range == .today
        let barColumns: [DinggaoUsageBarColumn]
        if isHourly {
            var cols: [DinggaoUsageBarColumn] = []
            for hObj in usage["hourlyToday"].list {
                let h = hObj["hour"].int()
                var byFam: [DinggaoUsageFamily: Int64] = [:]
                for e in hObj["entries"].list {
                    guard originMatches(e["origin"].string, filter: origin) else { continue }
                    let fam = DinggaoUsageFamily.parse(e["family"].string)
                    byFam[fam, default: 0] += int64Val(e["total"])
                }
                let slices = DinggaoUsageFamily.allCases.compactMap { fam -> DinggaoUsageBarSlice? in
                    guard let v = byFam[fam], v > 0 else { return nil }
                    return DinggaoUsageBarSlice(family: fam, tokens: v)
                }
                let tot = slices.reduce(0) { $0 + $1.tokens }
                let topTwo = slices.sorted { $0.tokens > $1.tokens }.prefix(2)
                    .map { "\($0.family.legendTitle) \(DinggaoUsageFormat.tokens($0.tokens))" }
                    .joined(separator: " · ")
                let hStr = String(format: "%02d:00", h)
                cols.append(DinggaoUsageBarColumn(
                    id: "h-\(h)",
                    axisLabel: String(format: "%02d", h),
                    fullLabel: "今日 \(hStr)",
                    total: tot,
                    slices: slices,
                    topSummary: topTwo
                ))
            }
            barColumns = cols.isEmpty ? dailyColumns : cols
        } else {
            barColumns = dailyColumns
        }

        let barPeak = barColumns.map(\.total).max() ?? 0
        let barCeiling = DinggaoUsageFormat.niceCeiling(barPeak)

        // 6. Breakdown rows (by tool or by model)
        let grandTotal = max(1, periodTotals.total)
        let liveToolIDsFromAgents = Set(liveAgents.map { agent -> String in
            switch (agent.family, agent.isCindy) {
            case (.antigravity, true): return "cindy-agy"
            case (.codex, true): return "cindy-codex"
            case (.codex, false): return "ext-codex"
            case (.claude, true): return "cindy-claude"
            case (.claude, false): return "ext-claude"
            default: return ""
            }
        })
        let liveModelNamesFromAgents = Set(liveAgents.map(\.model))

        // Both maps are already populated. Switching the picker or opening its sheet is now O(1).
        let tools = toolMap.map { toolID, ta in
            let share = Double(ta.totals.total) * 100.0 / Double(grandTotal)
            let peak = ta.byDay.max { $0.value < $1.value }
            let rate = live["toolRates"][toolID].double ?? 0
            let isActive = activeToolIDs.contains(toolID) || liveToolIDsFromAgents.contains(toolID) || rate > 0
            let splits = ta.byModel.map { modelName, mt in
                DinggaoUsageSubSplit(
                    id: "\(toolID)::\(modelName)",
                    title: modelName,
                    originTag: ta.isCindy ? "Cindy" : "外部",
                    isCindy: ta.isCindy,
                    totals: mt,
                    sharePct: Double(mt.total) * 100.0 / Double(max(1, ta.totals.total))
                )
            }.sorted { $0.totals.total > $1.totals.total }
            return DinggaoUsageBreakdownRow(
                id: toolID,
                name: ta.name,
                family: ta.family,
                originTag: ta.isCindy ? "Cindy" : "外部",
                isCindyOrigin: ta.isCindy,
                totals: ta.totals,
                todayTokens: ta.todayTokens,
                sharePct: share,
                secondaryCount: ta.byModel.count,
                isLiveActive: isActive,
                liveRatePerMin: rate,
                peakDayLabel: peak?.key ?? "",
                peakDayTokens: peak?.value ?? 0,
                subSplits: splits
            )
        }.sorted { $0.totals.total > $1.totals.total }
        let models = modelMap.map { modelName, ma in
            let share = Double(ma.totals.total) * 100.0 / Double(grandTotal)
            let peak = ma.byDay.max { $0.value < $1.value }
            let rate = live["modelRates"][modelName].double ?? 0
            let isActive = activeModels.contains(modelName) || liveModelNamesFromAgents.contains(modelName) || rate > 0
            let originTag: String = {
                if ma.hasCindy && ma.hasExternal { return "全源" }
                return ma.hasCindy ? "Cindy" : "外部"
            }()
            let splits = ma.byTool.map { tid, item in
                DinggaoUsageSubSplit(
                    id: "\(modelName)::\(tid)",
                    title: item.isCindy ? "Cindy · \(item.name)" : item.name,
                    originTag: item.isCindy ? "Cindy" : "外部",
                    isCindy: item.isCindy,
                    totals: item.totals,
                    sharePct: Double(item.totals.total) * 100.0 / Double(max(1, ma.totals.total))
                )
            }.sorted { $0.totals.total > $1.totals.total }
            return DinggaoUsageBreakdownRow(
                id: "model::\(modelName)",
                name: modelName,
                family: ma.family,
                originTag: originTag,
                isCindyOrigin: ma.hasCindy,
                totals: ma.totals,
                todayTokens: ma.todayTokens,
                sharePct: share,
                secondaryCount: ma.byTool.count,
                isLiveActive: isActive,
                liveRatePerMin: rate,
                peakDayLabel: peak?.key ?? "",
                peakDayTokens: peak?.value ?? 0,
                subSplits: splits
            )
        }.sorted { $0.totals.total > $1.totals.total }

        let familyShares: [DinggaoUsageFamilyShare] = DinggaoUsageFamily.allCases.compactMap { fam in
            guard let v = familyTotals[fam], v > 0 else { return nil }
            return DinggaoUsageFamilyShare(family: fam, sharePct: Double(v) * 100.0 / Double(grandTotal))
        }.sorted { $0.sharePct > $1.sharePct }

        // 7. Heatmap cells (26 or 31 weeks, aligned to Monday start)
        let heatmapCells = buildHeatmapCells(
            rawHeatmap: usage["heatmap"].list,
            originKey: originKey,
            todayStr: todayStr,
            weeks: max(12, min(31, heatmapWeeks))
        )

        // 8. Streaks
        let streakObj = usage["streak"]
        let (curStreak, longStreak): (Int, Int) = {
            switch origin {
            case .all: return (streakObj["currentAll"].int(), streakObj["longestAll"].int())
            case .cindy: return (streakObj["currentCindy"].int(), streakObj["longestCindy"].int())
            case .external: return (streakObj["currentExternal"].int(), streakObj["longestExternal"].int())
            }
        }()

        // 9. Sources transparency rows
        let sources: [DinggaoUsageSourceInfo] = usage["sources"].list.map { s in
            DinggaoUsageSourceInfo(
                id: s["id"].string,
                name: s["name"].string,
                origin: s["origin"].string,
                note: s["note"].string,
                isSynced: s["status"].string == "synced",
                sessionsCount: s["sessionsCount"].int(),
                recordsCount: s["recordsCount"].int(),
                lastSyncedMs: s["lastSyncedAt"].double
            )
        }
        let syncedSources = sources.filter(\.isSynced).count

        let periodAvg = Int64((Double(periodTotals.total) / Double(max(1, range.dayCount))).rounded())
        let activeBarCols = barColumns.filter { $0.total > 0 }
        let barActiveBuckets = activeBarCols.count
        let barAverage: Int64 = {
            if isHourly {
                guard barActiveBuckets > 0 else { return 0 }
                let barSum = activeBarCols.reduce(Int64(0)) { $0 + $1.total }
                return Int64((Double(barSum) / Double(barActiveBuckets)).rounded())
            }
            return periodAvg
        }()

        return DinggaoUsageSummary(
            requestList: requests,
            hasData: hasData,
            updatedAtMs: updatedAtMs,
            todayStr: todayStr,
            burnRatePerMin: burnRate,
            peakRatePerMin60m: peakRate,
            quotaCycles: quotaCycles(usage),
            piUltraMonthTokens: usage["piUltraMonth"]["tokens"].double.flatMap(Int64.init(exactly:)).flatMap { $0 > 0 ? $0 : nil },
            lastHourTokens: lastHourTokens,
            lastHourCacheHitPct: lastHourCacheHit,
            sparkline60m: sparkline,
            liveAgents: liveAgents,
            waitingAgentsCount: waitingCount,
            recentIdleNote: idleNote,
            quotaCandidates: candidates,
            todayTotal: todayTotal,
            todayCindy: todayCindy,
            todayExternal: todayExt,
            todayTotals: todayTotals,
            periodTotals: periodTotals,
            subagentTokens: subagentTokens,
            subagentRecoveredTokens: subagentRecoveredTokens,
            periodCindy: periodCindy,
            periodExternal: periodExt,
            periodDailyAverage: periodAvg,
            activeStreakDays: curStreak,
            longestStreakDays: longStreak,
            distinctModelCount: distinctModels.count,
            syncedSourceCount: syncedSources,
            barColumns: barColumns,
            barCeiling: barCeiling,
            barPeakTotal: barPeak,
            barAverage: barAverage,
            barActiveBuckets: barActiveBuckets,
            isHourlyBars: isHourly,
            heatmapCells: heatmapCells,
            tools: tools, models: models, breakdown: breakdown,
            familyShares: familyShares,
            sources: sources
        )
    }

    private static func parseTotals(_ e: PanelValue, priceDate: String) -> DinggaoUsageTotals {
        var totals = DinggaoUsageTotals(
            input: int64Val(e["input"]),
            output: int64Val(e["output"]),
            cacheRead: int64Val(e["cacheRead"]),
            cacheWrite: int64Val(e["cacheWrite"]),
            turns: 0,
            costUsd: e["costUsd"].double ?? 0
        )
        // Older agents used "turns" for both ledger turns and log records.
        if case let .object(fields) = e, fields["requestCount"] != nil {
            totals.turns = int64Val(e["turns"])
            totals.requestCount = int64Val(e["requestCount"])
        }
        totals.priceDate = priceDate
        totals.estimate = UsageEstimate(e["estimateUsd"])
        return totals
    }

    private static func buildLiveAgents(
        origins: [String: String],
        work: PanelValue,
        sessionRates: PanelValue,
        originFilter: DinggaoUsageOriginFilter,
        now: Date
    ) -> ([DinggaoUsageLiveAgent], Int, String) {
        let sessions = work["sessions"].list
        var active: [DinggaoUsageLiveAgent] = []
        var waitingCount = 0
        var latestIdle: (title: String, sinceMs: Double)?

        for s in sessions {
            let st = DinggaoSessionStatus(rawStatus: s["status"].string)
            let acct = s["accountKey"].string.lowercased()
            let source = origins[UsageRequest.sessionKey(s["id"].string)]
            let isCindy = source.map { $0 == "cindy" } ?? acct.hasPrefix("cindy-")
            if originFilter == .cindy && !isCindy { continue }
            if originFilter == .external && isCindy { continue }

            let title = s.first("project", "title", "name", "tool")
            let sid = s["id"].string
            if st.isActive {
                if st == .waiting { waitingCount += 1 }
                let tool = s["tool"].string
                let family = DinggaoUsageFamily.parse(tool)
                let ctx = DinggaoSessionFormat.contextFill(
                    lastInputTokens: s["lastInputTokens"].double,
                    contextWindow: s["contextWindow"].double
                )
                let rate = sessionRates[sid].double
                let modelRaw = s["model"].string
                active.append(DinggaoUsageLiveAgent(
                    id: sid.isEmpty ? title : sid,
                    title: title.isEmpty ? tool : title,
                    tool: tool,
                    family: family,
                    isCindy: isCindy,
                    model: cleanShortModel(modelRaw),
                    status: st,
                    contextFill: ctx,
                    ratePerMin: rate.flatMap { $0 > 0 ? $0 : nil },
                    lastTool: s["lastTool"].string,
                    rawSession: s
                ))
            } else if let sinceMs = s["since"].double, sinceMs > 0 {
                if latestIdle == nil || sinceMs > latestIdle!.sinceMs {
                    latestIdle = (title.isEmpty ? s["tool"].string : title, sinceMs)
                }
            }
        }

        // Priority: waiting > failed > busy/shell, then higher rate
        active.sort { a, b in
            func rank(_ s: DinggaoSessionStatus) -> Int {
                switch s {
                case .waiting: return 0
                case .failed: return 1
                case .busy, .shell: return 2
                default: return 3
                }
            }
            if rank(a.status) != rank(b.status) { return rank(a.status) < rank(b.status) }
            return (a.ratePerMin ?? 0) > (b.ratePerMin ?? 0)
        }

        let idleNote: String
        if let idle = latestIdle, let elapsed = DinggaoSessionFormat.elapsedLabel(sinceMs: idle.sinceMs, now: now) {
            idleNote = "当前无活跃推理 · 最近活跃：\(idle.title)（\(elapsed)）"
        } else {
            idleNote = "当前无活跃推理 · 监听本机 2s 实时会话流"
        }
        return (active, waitingCount, idleNote)
    }

    public static func normalizeModelLabel(_ raw: String) -> String {
        var s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if s.isEmpty { return "" }
        if let slash = s.lastIndex(of: "/") {
            s = String(s[s.index(after: slash)...])
        }
        var lower = s.lowercased()
        for suffix in ["-tiered-xhigh", "-tiered-high", "-tiered-medium", "-tiered-low", "-xhigh", "-high", "-medium", "-low", "-minimal"] {
            if lower.hasSuffix(suffix) {
                lower.removeLast(suffix.count)
                break
            }
        }
        if lower.hasPrefix("qwen4-35b-a3b") { return "Qwen4 35B A3B" }
        if lower == "gemini-pro-orchestrator-neon" { return "Gemini Pro Orchestrator" }

        let parts = lower.split(separator: "-").map(String.init).filter { !$0.isEmpty }
        guard !parts.isEmpty else { return s }
        var out: [String] = []
        var i = 0
        while i < parts.count {
            let p = parts[i]
            if i + 1 < parts.count,
               p.count <= 2, p.allSatisfy(\.isNumber),
               parts[i + 1].count <= 2, parts[i + 1].allSatisfy(\.isNumber)
            {
                out.append("\(p).\(parts[i + 1])")
                i += 2
                continue
            }
            switch p {
            case "gpt": out.append("GPT")
            case "glm": out.append("GLM")
            case "llm": out.append("LLM")
            case "deepseek": out.append("DeepSeek")
            case "codex": out.append("Codex")
            case "openai": out.append("OpenAI")
            case "ud": out.append("UD")
            default:
                if p.hasPrefix("gpt"), p.count > 3 {
                    out.append("GPT" + p.dropFirst(3))
                } else if let first = p.first {
                    out.append(first.uppercased() + p.dropFirst())
                }
            }
            i += 1
        }
        if out.count >= 2, out[0] == "GPT", out[1].first?.isNumber == true {
            out[0] = "GPT-\(out[1])"
            out.remove(at: 1)
        }
        return out.joined(separator: " ")
    }

    private static func cleanShortModel(_ raw: String) -> String {
        normalizeModelLabel(raw)
    }

    private static func quotaCycles(_ usage: PanelValue) -> [DinggaoQuotaCycle] {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.timeZone = TimeZone(secondsFromGMT: usage["timezoneOffsetSec"].int())
        format.dateFormat = "MM/dd HH:mm"
        let clock = DateFormatter()
        clock.locale = format.locale
        clock.timeZone = format.timeZone
        clock.dateFormat = "HH:mm:ss"
        let day = DateFormatter()
        day.locale = format.locale
        day.timeZone = format.timeZone
        day.dateFormat = "yyyy-MM-dd"
        let today = usage["today"].string
        return usage["quotaCycles"].list.compactMap { row in
            let seconds = row["windowSec"].int()
            let provider = row["provider"].string
            guard !provider.isEmpty, seconds == 18_000 || seconds == 604_800,
                  let pct = row["usedPct"].double, (0...100).contains(pct) else { return nil }
            let start = row["startsAt"].double.map { format.string(from: Date(timeIntervalSince1970: $0 / 1000)) }
            let reset = row["resetsAt"].double.map { format.string(from: Date(timeIntervalSince1970: $0 / 1000)) }
            let syncedAt = row["quotaUpdatedAt"].double.flatMap { ms -> Date? in
                guard ms.isFinite, ms > 0 else { return nil }
                return Date(timeIntervalSince1970: ms / 1000)
            }
            let sync = syncedAt.map { date in
                (day.string(from: date) == today ? clock : format).string(from: date)
            }
            return DinggaoQuotaCycle(
                provider: provider, seconds: seconds, remainingPercent: 100 - pct,
                syncedAt: syncedAt, syncLabel: sync ?? "—", startLabel: start ?? "", resetLabel: reset ?? "",
                usedTokens: row["usedTokens"].double.flatMap(Int64.init(exactly:)),
                estimate: UsageEstimate(row["estimateUsd"]),
                remainingTokens: row["remainingTokens"].double.flatMap(Int64.init(exactly:)),
                remainingUsd: row["remainingUsd"].double,
                passiveSample: row["passiveSample"].bool(),
                lowSample: row["lowSample"].bool()
            )
        }
    }

    private static func quotaCandidates(quotas: PanelValue, now: Date) -> [DinggaoUsageTightestQuota] {
        var candidates: [DinggaoUsageTightestQuota] = []
        for provider in quotas["providers"].list {
            let pName = provider["name"].string.isEmpty ? provider["id"].string : provider["name"].string
            for limit in provider["limits"].list {
                guard let pct = limit["percent"].double, pct.isFinite else { continue }
                let label = limit["label"].string
                let resetShort = formatShortReset(resetsAtMs: limit["resetsAt"].double, now: now)
                let sev = DinggaoQuotaSeverity.evaluate(percent: pct, serverSeverity: limit["severity"].string)
                candidates.append(DinggaoUsageTightestQuota(
                    isClaudePool: DinggaoQuotaCycle.isClaudePool(id: provider["id"].string, name: pName, label: label),
                    providerName: pName,
                    limitLabel: compactLimitLabel(label),
                    percent: min(100, max(0, pct)),
                    resetShort: resetShort,
                    severity: sev
                ))
            }
        }
        return candidates
    }

    private static func compactLimitLabel(_ raw: String) -> String {
        let lower = raw.lowercased()
        if lower.contains("5-hour") || lower.contains("5h") || lower.contains("session") { return "5h" }
        if lower.contains("week") { return "周" }
        if raw.count <= 8 { return raw }
        return String(raw.prefix(8))
    }

    private static func formatShortReset(resetsAtMs: Double?, now: Date) -> String {
        guard let ms = resetsAtMs, ms > 0 else { return "" }
        let diff = Int((ms / 1000.0 - now.timeIntervalSince1970).rounded())
        guard diff > 60 else { return diff > 0 ? "<1m" : "" }
        let days = diff / 86_400
        let hours = (diff % 86_400) / 3600
        let mins = (diff % 3600) / 60
        if days > 0 { return "\(days)d\(hours)h" }
        if hours > 0 { return "\(hours)h\(mins)m" }
        return "\(mins)m"
    }

    private static func buildHeatmapCells(
        rawHeatmap: [PanelValue],
        originKey: String,
        todayStr: String,
        weeks: Int
    ) -> [DinggaoUsageHeatmapCell] {
        let count = weeks * 7
        let slice = Array(rawHeatmap.suffix(count))
        let values = slice.map { int64Val($0[originKey]) }
        let positive = values.filter { $0 > 0 }.sorted()
        let p25 = positive.isEmpty ? 1 : positive[positive.count / 4]
        let p50 = positive.isEmpty ? 1 : positive[positive.count / 2]
        let p80 = positive.isEmpty ? 1 : positive[(positive.count * 4) / 5]

        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = .current

        return slice.enumerated().map { idx, item in
            let day = item["day"].string
            let tok = values[idx]
            let level: Int
            if tok <= 0 {
                level = 0
            } else if tok <= p25 {
                level = 1
            } else if tok <= p50 {
                level = 2
            } else if tok <= p80 {
                level = 3
            } else {
                level = 4
            }
            let (month, weekday) = parseMonthAndWeekday(day, calendar: cal)
            return DinggaoUsageHeatmapCell(
                id: day.isEmpty ? "hm-\(idx)" : day,
                day: day,
                month: month,
                weekday: weekday,
                tokens: tok,
                level: level,
                isToday: !todayStr.isEmpty && day == todayStr
            )
        }
    }

    private static func parseMonthAndWeekday(_ ymd: String, calendar: Calendar) -> (Int, Int) {
        let parts = ymd.split(separator: "-")
        guard parts.count == 3,
            let y = Int(parts[0]), let m = Int(parts[1]), let d = Int(parts[2])
        else { return (1, 0) }
        var comps = DateComponents()
        comps.year = y
        comps.month = m
        comps.day = d
        comps.hour = 12
        guard let date = calendar.date(from: comps) else { return (m, 0) }
        let sysWeekday = calendar.component(.weekday, from: date) // 1=Sun, 2=Mon..7=Sat
        let monZero = (sysWeekday + 5) % 7
        return (m, monZero)
    }
}

/// Monotonic timestamps in seconds, displayed as elapsed milliseconds.
public struct UsageResizeSample: Equatable, Sendable {
    public let expanded: Bool
    public let layout: Double
    public let total: Double

    public init?(expanded: Bool, start: Double, layoutEnd: Double, idle: Double) {
        guard start.isFinite, layoutEnd >= start, idle >= layoutEnd, idle.isFinite else { return nil }
        self.expanded = expanded
        layout = (layoutEnd - start) * 1000
        total = (idle - start) * 1000
    }
}
