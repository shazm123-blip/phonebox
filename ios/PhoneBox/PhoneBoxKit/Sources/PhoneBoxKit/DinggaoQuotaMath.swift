import Foundation

/// Semantic quota consumption severity evaluated from utilization percentage and server flag.
/// Always pairs status tint with an explicit SF Symbol for warning/critical states (`color.md`).
public enum DinggaoQuotaSeverity: Equatable, Sendable {
    case normal
    case warning
    case critical

    /// SF Symbol accompanying warning/critical states (nil when normal).
    public var symbolName: String? {
        switch self {
        case .normal: return nil
        case .warning: return "exclamationmark.circle.fill"
        case .critical: return "exclamationmark.triangle.fill"
        }
    }

    public static func evaluate(percent: Double?, serverSeverity: String? = nil) -> DinggaoQuotaSeverity {
        let normalized = serverSeverity?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() ?? ""
        let pct = (percent?.isFinite == true ? percent : nil) ?? 0
        if pct >= 95.0 || normalized == "critical" {
            return .critical
        }
        if pct >= 80.0 || normalized == "warning" {
            return .warning
        }
        return .normal
    }
}

/// Consumption pace classification comparing actual usage against elapsed window fraction.
public enum DinggaoQuotaPace: Equatable, Sendable {
    case exhausted
    case burningFast(secondsUntilFull: Double)
    case fast
    case onTrack
    case comfortable
    case idle
    case unknown

    public static func evaluate(
        percent: Double?,
        windowSeconds: Double?,
        remainingSeconds: Double?
    ) -> (elapsedFraction: Double?, pace: DinggaoQuotaPace) {
        guard let pct = percent, pct.isFinite else { return (nil, .idle) }
        if pct >= 100.0 {
            let elapsed = elapsedFraction(windowSeconds: windowSeconds, remainingSeconds: remainingSeconds)
            return (elapsed, .exhausted)
        }
        guard let elapsed = elapsedFraction(windowSeconds: windowSeconds, remainingSeconds: remainingSeconds),
            let win = windowSeconds, let left = remainingSeconds, win.isFinite, left.isFinite, win > 0
        else {
            return (nil, pct <= 0.1 ? .idle : .unknown)
        }
        if elapsed < 0.04 || pct < 1.0 {
            return (elapsed, .comfortable)
        }
        let delta = pct - elapsed * 100.0
        if delta < -10.0 {
            return (elapsed, .comfortable)
        }
        if delta <= 10.0 {
            return (elapsed, .onTrack)
        }
        let untilFull = (100.0 - pct) * win * elapsed / max(1.0, pct)
        if delta > 20.0 && left > 0 && untilFull.isFinite && untilFull < left {
            return (elapsed, .burningFast(secondsUntilFull: untilFull))
        }
        return (elapsed, .fast)
    }

    private static func elapsedFraction(windowSeconds: Double?, remainingSeconds: Double?) -> Double? {
        guard let win = windowSeconds, let left = remainingSeconds, win.isFinite, left.isFinite, win > 0 else { return nil }
        return min(1.0, max(0.0, 1.0 - left / win))
    }
}

/// Pure formatting helpers for localized Chinese quota durations, relative age, and labels.
public enum DinggaoQuotaFormat {
    /// Formats a positive duration in seconds into compact Chinese (`"2 天 4 小时"`, `"3 小时 15 分钟"`, `"12 分钟"`).
    public static func duration(_ seconds: Double) -> String {
        guard seconds.isFinite else { return "0 分钟" }
        let mins = max(0, Int(exactly: (seconds / 60.0).rounded()) ?? 0)
        if mins >= 1440 {
            let days = mins / 1440
            let hours = (mins / 60) % 24
            return hours > 0 ? "\(days) 天 \(hours) 小时" : "\(days) 天"
        }
        if mins >= 60 {
            let hours = mins / 60
            let rem = mins % 60
            return rem > 0 ? "\(hours) 小时 \(rem) 分钟" : "\(hours) 小时"
        }
        return "\(mins) 分钟"
    }

    /// Formats a relative staleness age in natural Chinese (replacing legacy English `"ago"`).
    public static func relativeAge(_ seconds: Double) -> String {
        guard seconds.isFinite else { return "刚刚更新" }
        let s = max(0, seconds)
        if s < 60 { return "刚刚更新" }
        return duration(s) + "前"
    }

    /// Localizes common quota window labels (`"5-hour"` -> `"5小时"`, `"Weekly"` -> `"每周"`).
    public static func localizeLimitLabel(_ raw: String) -> String {
        raw
            .replacingOccurrences(of: "5-hour", with: "5小时")
            .replacingOccurrences(of: "Weekly", with: "每周")
    }

    /// Formats token counts cleanly (`99.2M`, `259.1k`, `840`).
    public static func tokens(_ count: Double?) -> String {
        guard let raw = count, raw.isFinite else { return "—" }
        let n = max(0, raw)
        if n >= 1e6 { return String(format: "%.1fM", n / 1e6) }
        if n >= 1e3 { return String(format: "%.1fk", n / 1e3) }
        return String(format: "%.0f", n)
    }

    /// Decides whether a provider should render large precision radial dials (1–3 limits)
    /// or horizontal Monthly Budget Cap meters (4+ limits) under adaptive Scheme C.
    public static func prefersHorizontalMeters(limitCount: Int, isSingleWidget: Bool) -> Bool {
        !isSingleWidget && limitCount >= 4
    }
}

/// The service reports quota windows by model family, independently of the local
/// session feed. Keep unrecognized and legacy model labels intact.
public struct AntigravityQuotaFamily: Identifiable {
    public var id: String { name }
    public let name: String
    public let limits: [PanelValue]

    public static func groups(_ limits: [PanelValue]) -> [Self] {
        var names: [String] = []
        var buckets: [String: [PanelValue]] = [:]
        for limit in limits {
            let label = limit["label"].string
            var family = ""
            var value = limit
            if let start = label.range(of: " ("), label.hasSuffix(")"),
                ["5-hour", "Weekly"].contains(String(label[..<start.lowerBound])),
                case .object(var fields) = limit
            {
                family = String(label[start.upperBound...].dropLast())
                if !family.isEmpty {
                    fields["label"] = .text(String(label[..<start.lowerBound]))
                    value = .object(fields)
                }
            }
            if buckets[family] == nil { names.append(family) }
            buckets[family, default: []].append(value)
        }
        return names.map { Self(name: $0, limits: buckets[$0] ?? []) }
    }
}

public extension SessionAccountGroup {
    /// Partial rollouts can lack counters. A missing counter must never look like zero usage.
    func tokenSum(_ field: String) -> Double? {
        let values = sessions.compactMap { $0[field].double }.filter { $0.isFinite && $0 >= 0 }
        guard values.count == sessions.count, !values.isEmpty else { return nil }
        return values.reduce(0, +)
    }

    var modelNames: [String] {
        var seen = Set<String>()
        return sessions.map { $0["model"].string }.filter { !$0.isEmpty && seen.insert($0).inserted }
    }
}
