import Foundation

/// 2D point value used by platform-independent spline calculations in `PhoneBoxKit`.
public struct DinggaoPoint: Equatable, Sendable {
    public var x: Double
    public var y: Double

    public init(x: Double, y: Double) {
        self.x = x
        self.y = y
    }
}

/// Cubic Bézier segment between consecutive monotonic spline knots.
public struct DinggaoCubicSegment: Equatable, Sendable {
    public let p0: DinggaoPoint
    public let c1: DinggaoPoint
    public let c2: DinggaoPoint
    public let p1: DinggaoPoint

    public init(p0: DinggaoPoint, c1: DinggaoPoint, c2: DinggaoPoint, p1: DinggaoPoint) {
        self.p0 = p0
        self.c1 = c1
        self.c2 = c2
        self.p1 = p1
    }

    /// Evaluates the cubic Bézier point at parameter `t` in `[0, 1]`.
    public func point(at t: Double) -> DinggaoPoint {
        let u = 1.0 - t
        let tt = t * t
        let uu = u * u
        let uuu = uu * u
        let ttt = tt * t
        let x = uuu * p0.x + 3.0 * uu * t * c1.x + 3.0 * u * tt * c2.x + ttt * p1.x
        let y = uuu * p0.y + 3.0 * uu * t * c1.y + 3.0 * u * tt * c2.y + ttt * p1.y
        return DinggaoPoint(x: x, y: y)
    }
}

/// Fritsch-Carlson monotone cubic Hermite spline builder & optical scrub sampler.
/// Guarantees zero overshoot at telemetry spikes and flat plateaus (`#231` / `#168`).
public enum DinggaoSparklineMath {
    /// Computes Fritsch-Carlson monotone cubic Bézier segments for X-sorted points.
    public static func monotoneCubicSegments(points: [DinggaoPoint]) -> [DinggaoCubicSegment] {
        let pts = points.filter { $0.x.isFinite && $0.y.isFinite }
        let n = pts.count
        guard n >= 2 else { return [] }

        if n == 2 {
            let p0 = pts[0]
            let p1 = pts[1]
            let actualDx = max(0.0, p1.x - p0.x)
            let dx = actualDx / 3.0
            let dy = (p1.y - p0.y) / 3.0
            return [
                DinggaoCubicSegment(
                    p0: p0,
                    c1: DinggaoPoint(x: p0.x + dx, y: p0.y + dy),
                    c2: DinggaoPoint(x: p1.x - dx, y: p1.y - dy),
                    p1: p1
                )
            ]
        }

        var dx = [Double](repeating: 0, count: n - 1)
        var secants = [Double](repeating: 0, count: n - 1)
        for i in 0..<(n - 1) {
            let h = pts[i + 1].x - pts[i].x
            if h > 0 {
                dx[i] = h
                let s = (pts[i + 1].y - pts[i].y) / h
                secants[i] = s.isFinite ? s : 0
            } else {
                dx[i] = 0
                secants[i] = 0
            }
        }

        // Initial weighted harmonic/average tangents
        var tangents = [Double](repeating: 0, count: n)
        tangents[0] = secants[0]
        tangents[n - 1] = secants[n - 2]
        for i in 1..<(n - 1) {
            if dx[i - 1] <= 0 || dx[i] <= 0 || secants[i - 1] * secants[i] <= 0 {
                tangents[i] = 0
            } else {
                let w1 = 2.0 * dx[i] + dx[i - 1]
                let w2 = dx[i] + 2.0 * dx[i - 1]
                let m = (w1 + w2) / (w1 / secants[i - 1] + w2 / secants[i])
                tangents[i] = m.isFinite ? m : 0
            }
        }

        // Fritsch-Carlson monotonicity limiter (prevents any cubic overshoot)
        for i in 0..<(n - 1) {
            let s = secants[i]
            if dx[i] <= 0 || abs(s) < 1e-9 {
                tangents[i] = 0
                tangents[i + 1] = 0
            } else {
                let alpha = tangents[i] / s
                let beta = tangents[i + 1] / s
                let magSq = alpha * alpha + beta * beta
                if magSq > 9.0 {
                    let tau = 3.0 / sqrt(magSq)
                    tangents[i] = tau * alpha * s
                    tangents[i + 1] = tau * beta * s
                }
            }
        }

        var segments: [DinggaoCubicSegment] = []
        segments.reserveCapacity(n - 1)
        for i in 0..<(n - 1) {
            let p0 = pts[i]
            let p1 = pts[i + 1]
            let h = dx[i]
            if h <= 0 {
                segments.append(DinggaoCubicSegment(p0: p0, c1: p0, c2: p1, p1: p1))
            } else {
                let third = h / 3.0
                let c1 = DinggaoPoint(x: p0.x + third, y: p0.y + tangents[i] * third)
                let c2 = DinggaoPoint(x: p1.x - third, y: p1.y - tangents[i + 1] * third)
                segments.append(DinggaoCubicSegment(p0: p0, c1: c1, c2: c2, p1: p1))
            }
        }
        return segments
    }

    /// Evaluates the exact Y value on the spline for a horizontal coordinate `x`.
    /// Because control X points sit at uniform 1/3 intervals (`p0.x + h/3`, `p1.x - h/3`),
    /// `x(t)` is strictly linear in `t`, giving an exact closed-form `t = (x - p0.x) / (p1.x - p0.x)`.
    public static func evaluateY(atX x: Double, in segments: [DinggaoCubicSegment]) -> Double? {
        guard x.isFinite, let first = segments.first, let last = segments.last else { return nil }
        if x <= first.p0.x { return first.p0.y }
        if x >= last.p1.x { return last.p1.y }

        var lo = 0
        var hi = segments.count - 1
        while lo <= hi {
            let mid = (lo + hi) >> 1
            let seg = segments[mid]
            if x < seg.p0.x {
                hi = mid - 1
            } else if x > seg.p1.x {
                lo = mid + 1
            } else {
                let span = seg.p1.x - seg.p0.x
                guard span > 0 else { return seg.p0.y }
                let t = min(1.0, max(0.0, (x - seg.p0.x) / span))
                return seg.point(at: t).y
            }
        }
        return last.p1.y
    }

    /// Maps a horizontal touch coordinate in `[0, width]` onto the right-aligned sample series.
    /// Returns the nearest sample index and how many seconds ago it was recorded (assuming 1Hz telemetry).
    public static func scrubSample(
        touchX: Double,
        width: Double,
        sampleCount: Int,
        historyCapacity: Int
    ) -> (index: Int, secondsAgo: Int, snappedX: Double)? {
        guard sampleCount >= 1, width.isFinite, width > 0, touchX.isFinite else { return nil }
        if sampleCount == 1 {
            return (0, 0, width)
        }
        let slots = max(sampleCount, historyCapacity)
        let step = width / Double(max(1, slots - 1))
        let startX = width - Double(sampleCount - 1) * step
        let clampedX = min(width, max(startX, touchX))
        let scaled = ((clampedX - startX) / max(1e-6, step)).rounded()
        guard scaled.isFinite else { return nil }
        let bounded = min(Double(sampleCount - 1), max(0.0, scaled))
        let index = Int(bounded)
        let snappedX = startX + Double(index) * step
        let secondsAgo = max(0, (sampleCount - 1) - index)
        return (index, secondsAgo, snappedX)
    }

    /// Reads a companion history array aligned by the right-most (newest) sample.
    /// Returns `nil` when `secondsAgo` is negative or falls before the companion series began.
    public static func rightAlignedSample(in values: [Double], secondsAgo: Int) -> Double? {
        guard secondsAgo >= 0 else { return nil }
        let idx = (values.count - 1) - secondsAgo
        guard values.indices.contains(idx) else { return nil }
        let v = values[idx]
        return v.isFinite ? v : nil
    }
}

/// Semantic overload / thermal alert classification for `stat` telemetry cards.
/// Always pairs crimson color with an explicit SF Symbol so alerts never rely on color alone.
public enum DinggaoStatAlert: Equatable, Sendable {
    case normal
    case highLoad
    case highTemp
    case critical

    public var isAlert: Bool { self != .normal }

    /// SF Symbol accompanying alert state (nil when normal).
    public var symbolName: String? {
        switch self {
        case .normal: return nil
        case .highLoad: return "exclamationmark.triangle.fill"
        case .highTemp, .critical: return "flame.fill"
        }
    }

    public static func evaluate(utilizationPercent: Double?, temperatureCelsius: Double?) -> DinggaoStatAlert {
        let hot = (temperatureCelsius ?? 0) >= 90.0
        let overloaded = (utilizationPercent ?? 0) >= 90.0
        switch (overloaded, hot) {
        case (true, true): return .critical
        case (false, true): return .highTemp
        case (true, false): return .highLoad
        case (false, false): return .normal
        }
    }
}

/// Pure summary & Y-axis scaling utilities for Page 4 `#304 Optical Spline Telemetry Scanner` charts.
public enum DinggaoChartStats {
    public struct Summary: Equatable, Sendable {
        public let min: Double
        public let avg: Double
        public let peak: Double

        public init(min: Double, avg: Double, peak: Double) {
            self.min = min
            self.avg = avg
            self.peak = peak
        }
    }

    public static func summarize(_ values: [Double]) -> Summary? {
        let finite = values.filter(\.isFinite)
        guard !finite.isEmpty else { return nil }
        var lo = finite[0]
        var hi = finite[0]
        var sum = 0.0
        for v in finite {
            if v < lo { lo = v }
            if v > hi { hi = v }
            sum += v
        }
        return Summary(min: lo, avg: sum / Double(finite.count), peak: hi)
    }

    /// Formats concise Y-axis top/mid/bottom guide labels (`"100%"`, `"50%"`, `"0%"` or rate units).
    public static func axisLabels(
        ceiling: Double,
        isPercentage: Bool,
        isNetworkRate: Bool,
        bits: Bool = false
    ) -> (top: String, mid: String, bottom: String) {
        let topVal = max(1.0, ceiling.isFinite ? ceiling : 1.0)
        let midVal = topVal * 0.5
        if isPercentage {
            return (String(format: "%.0f%%", topVal.rounded()), String(format: "%.0f%%", midVal.rounded()), "0%")
        }
        if isNetworkRate {
            return (compactRate(topVal, bits: bits), compactRate(midVal, bits: bits), "0")
        }
        let midText = topVal < 2.0 ? String(format: "%.1f", midVal) : String(format: "%.0f", midVal.rounded())
        return (String(format: "%.0f", topVal.rounded()), midText, "0")
    }

    /// Computes horizontal origin X for a floating probe pill so it never clips outside `[minX, maxX]`.
    public static func clampedPillCenterX(
        cursorX: Double,
        pillWidth: Double,
        minX: Double,
        maxX: Double,
        gap: Double = 12.0
    ) -> Double {
        guard cursorX.isFinite, pillWidth.isFinite, minX.isFinite, maxX.isFinite, gap.isFinite else {
            return (minX.isFinite && maxX.isFinite) ? (minX + maxX) * 0.5 : 0
        }
        let half = max(0.0, pillWidth) * 0.5
        let lo = minX + half
        let hi = maxX - half
        guard hi >= lo else { return (minX + maxX) * 0.5 }
        let preferRight = cursorX + gap + half
        let preferLeft = cursorX - gap - half
        let raw: Double
        if preferRight + half <= maxX {
            raw = preferRight
        } else if preferLeft - half >= minX {
            raw = preferLeft
        } else {
            raw = cursorX
        }
        return min(hi, max(lo, raw))
    }

    public static func compactRate(_ bytesPerSecond: Double, bits: Bool) -> String {
        let clamped = bytesPerSecond.isFinite ? max(0.0, bytesPerSecond) : 0.0
        let rate = bits ? clamped * 8.0 : clamped
        let unit = bits ? "b" : "B"
        if rate >= 1e9 { return String(format: "%.1fG%@", rate / 1e9, unit) }
        if rate >= 1e6 { return String(format: rate >= 1e8 ? "%.0fM%@" : "%.1fM%@", rate / 1e6, unit) }
        if rate >= 1000 { return String(format: "%.0fK%@", (rate / 1000.0).rounded(), unit) }
        return String(format: "%.0f%@", rate.rounded(), unit)
    }
}
