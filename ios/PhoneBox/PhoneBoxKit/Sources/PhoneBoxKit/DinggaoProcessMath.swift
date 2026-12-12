import Foundation

/// Pure formatting & top-N proportion utilities for Page 5 (`procs` / `processes`).
public enum DinggaoProcessFormat {
    /// Formats memory usage in MB into human-readable MB or GB (`5743` -> `"5.6 GB"`, `851` -> `"851 MB"`).
    public static func memory(mb: Double) -> String {
        let clamped = mb.isFinite ? max(0, mb) : 0
        if clamped >= 1024.0 {
            let gb = clamped / 1024.0
            return gb >= 100.0 ? String(format: "%.0f GB", gb) : String(format: "%.1f GB", gb)
        }
        return String(format: "%.0f MB", clamped.rounded())
    }

    /// Formats CPU load percentage cleanly (`"4.1%"`, `"128%"`).
    public static func cpu(_ percent: Double) -> String {
        let clamped = percent.isFinite ? max(0, percent) : 0
        return clamped >= 100.0 ? String(format: "%.0f%%", clamped.rounded()) : String(format: "%.1f%%", clamped)
    }

    public static func isHighCPU(_ percent: Double) -> Bool {
        percent.isFinite && percent >= 80.0
    }
}

/// Computes normalized top-N + "其他" segments for `Storage Breakdown Bar` on Page 5.
public enum DinggaoProcessBreakdown {
    public struct Segment: Equatable, Sendable {
        public let name: String
        public let value: Double
        public let fraction: Double
        public let isOther: Bool

        public init(name: String, value: Double, fraction: Double, isOther: Bool) {
            self.name = name
            self.value = value
            self.fraction = fraction
            self.isOther = isOther
        }
    }

    public static func compute(
        entries: [(name: String, value: Double)],
        maxTop: Int = 4
    ) -> [Segment] {
        let positive = entries
            .filter { $0.value.isFinite && $0.value > 0 }
        let total = positive.reduce(0.0) { $0 + $1.value }
        guard total.isFinite, total > 0, maxTop > 0 else { return [] }

        let sorted = positive.sorted { $0.value > $1.value }
        let top = Array(sorted.prefix(maxTop))
        let topSum = top.reduce(0.0) { $0 + $1.value }
        let rest = max(0, total - topSum)

        var result = top.map {
            Segment(name: $0.name, value: $0.value, fraction: $0.value / total, isOther: false)
        }
        if rest > total * 0.015 {
            result.append(Segment(name: "其他", value: rest, fraction: rest / total, isOther: true))
        } else if !result.isEmpty, topSum > 0 {
            // Re-normalize top segments cleanly when remainder is negligible
            result = result.map {
                Segment(name: $0.name, value: $0.value, fraction: $0.value / topSum, isOther: false)
            }
        }
        return result
    }
}
