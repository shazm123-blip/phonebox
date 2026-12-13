import PhoneBoxKit
import QuartzCore
import SwiftUI
import UIKit

/// A single sample is a readout, not an adjustable control. Leaving the chart
/// returns it to live data so a previous inspection cannot mask a new alert.
struct PanelHistoryAccessibility: ViewModifier {
    let sampleCount: Int
    @Binding var offset: Int
    @AccessibilityFocusState private var focused: Bool

    func body(content: Content) -> some View {
        if sampleCount > 1 {
            content
                .accessibilityHint("向下轻扫查看更早的读数，向上轻扫返回较新的读数")
                .accessibilityAdjustableAction { direction in
                    switch direction {
                    case .increment: offset = max(0, offset - 5)
                    case .decrement: offset = min(sampleCount - 1, offset + 5)
                    @unknown default: break
                    }
                }
                .accessibilityFocused($focused)
                .onChange(of: focused) { if !$0 { offset = 0 } }
                .onChange(of: sampleCount) { offset = min(offset, max(0, $0 - 1)) }
                .onDisappear { offset = 0 }
        } else {
            content.accessibilityAddTraits(.isStaticText)
        }
    }
}

struct PanelProbe: Equatable {
    let index: Int
    let rawX: CGFloat
}

// A scrolling page already tracks horizontal drags for navigation. Use that gesture
// to sample a plot instead of installing a second recognizer on the scroll view.
private struct PageScrubKey: EnvironmentKey {
    static let defaultValue: DragGesture.Value? = nil
}

extension EnvironmentValues {
    var pageScrub: DragGesture.Value? {
        get { self[PageScrubKey.self] }
        set { self[PageScrubKey.self] = newValue }
    }
}

extension View {
    @ViewBuilder
    func panelProbe(
        grid: GestureState<PanelProbe?>, scrolling: Binding<PanelProbe?>, scrollable: Bool,
        left: CGFloat, width: CGFloat, count: Int, capacity: Int
    ) -> some View {
        let sample: (CGFloat) -> PanelProbe? = { x in
            guard count >= 2, let hit = DinggaoSparklineMath.scrubSample(
                touchX: Double(x - left), width: Double(width), sampleCount: count, historyCapacity: capacity
            ) else { return nil }
            return PanelProbe(index: hit.index, rawX: left + min(width, max(0, CGFloat(hit.snappedX))))
        }
        if scrollable {
            allowsHitTesting(false).background(ProbeReader(selection: scrolling, sample: sample))
        } else {
            gesture(DragGesture(minimumDistance: 0).updating(grid) { value, state, _ in
                state = sample(value.location.x)
            })
        }
    }
}

private struct ProbeReader: View {
    @Environment(\.pageScrub) private var drag
    @Binding var selection: PanelProbe?
    let sample: (CGFloat) -> PanelProbe?

    var body: some View {
        GeometryReader { geo in
            Color.clear.onChange(of: drag) { value in
                let frame = geo.frame(in: .global)
                if let value, frame.contains(value.startLocation) {
                    selection = sample(value.location.x - frame.minX)
                } else if selection != nil {
                    selection = nil
                }
            }
        }
    }
}

// MARK: - Dinggao #304 Optical Spline Telemetry Scanner (Page 4 Large `chart` Cards)

struct DinggaoChartExtraSeries: Equatable {
    let key: String
    let label: String
    let liveText: String
    let history: [Double]
}

/// Large-format (`6×3`) Dinggao `#304 Optical Spline Telemetry Scanner` for System Monitoring charts
/// (CPU, GPU, Network ↓↑, or custom multi-metric charts up to 4 series).
/// - Pre-rendered cached static dot-matrix backdrop (independent of dynamic Y-axis labels)
/// - Fritsch-Carlson monotone cubic spline with Dark Mode 3-pass white-core optical beam
/// - Touch-driven 60fps gliding vertical optical scanner beam + auto-flipping glass telemetry pill
/// - Hardware-composited `#168` live pulse endpoint beacon (0% idle CPU on iPad mini 4)
/// - Only the plot area reserves panel drag; the header stays swipeable for effortless page turns
struct DinggaoOpticalScannerChartCard: View {
    @Environment(\.panelReadingWidth) private var readingWidth
    @ScaledMetric(relativeTo: .caption2) private var axisSize: CGFloat = 11
    let title: String
    let hardwareInfo: String
    let primaryKey: String
    let primaryLabel: String
    let liveValue: String
    let liveUnit: String
    let livePillText: String
    let primaryHistory: [Double]
    let extraSeries: [DinggaoChartExtraSeries]
    let tempHistory: [Double]
    let ceiling: Double
    let historyCapacity: Int
    let ramTotalGb: Double?
    let isPercentage: Bool
    let isNetworkRate: Bool
    let bits: Bool
    let alert: DinggaoStatAlert

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @GestureState private var gridProbe: PanelProbe?
    @State private var scrollingProbe: PanelProbe?
    private var dragProbe: PanelProbe? { readingWidth == nil ? gridProbe : scrollingProbe }
    @State private var a11yScrubOffset = 0

    private var activeIndex: Int? {
        if let dragProbe, primaryHistory.indices.contains(dragProbe.index) {
            return dragProbe.index
        }
        if a11yScrubOffset > 0, primaryHistory.count > a11yScrubOffset {
            return primaryHistory.count - 1 - a11yScrubOffset
        }
        return nil
    }

    private var activeAlert: DinggaoStatAlert {
        guard let idx = activeIndex, primaryHistory.indices.contains(idx) else { return alert }
        let secAgo = max(0, (primaryHistory.count - 1) - idx)
        let sample = primaryHistory[idx]
        if ["cpu", "gpu"].contains(primaryKey) {
            let temp = DinggaoSparklineMath.rightAlignedSample(in: tempHistory, secondsAgo: secAgo)
            return DinggaoStatAlert.evaluate(utilizationPercent: sample, temperatureCelsius: temp)
        }
        if ["ram", "swap", "vram"].contains(primaryKey), let total = ramTotalGb, total > 0 {
            return DinggaoStatAlert.evaluate(utilizationPercent: sample * 100.0 / total, temperatureCelsius: nil)
        }
        if ["cputemp", "gputemp", "hotspot"].contains(primaryKey) {
            return DinggaoStatAlert.evaluate(utilizationPercent: nil, temperatureCelsius: sample)
        }
        return .normal
    }

    private var headerSymbol: String {
        if let alertSym = activeAlert.symbolName { return alertSym }
        switch primaryKey {
        case "cpu", "cputemp", "cpupower": return "cpu"
        case "gpu", "gputemp", "gpupower", "gpuclock", "vram": return "memorychip"
        case "down", "up", "net", "ping": return "arrow.up.arrow.down"
        default: return "waveform.path.ecg"
        }
    }

    private var effectiveCeiling: Double {
        let extraMax = extraSeries.compactMap { $0.history.filter(\.isFinite).max() }.max() ?? 0
        let primaryMax = primaryHistory.filter(\.isFinite).max() ?? 0
        let safeCeil = ceiling.isFinite ? ceiling : 1.0
        return max(1.0, safeCeil, primaryMax, extraMax)
    }

    private func unitSuffix(for key: String) -> String {
        switch key {
        case "cpu", "gpu": return "%"
        case "ram", "swap", "vram": return "GB"
        case "cputemp", "gputemp", "hotspot": return "°C"
        case "cpupower", "gpupower": return "W"
        case "ping": return "ms"
        case "gpuclock": return "MHz"
        default: return ""
        }
    }

    private func formatSample(_ value: Double, key: String, includeRateSuffix: Bool = true) -> String {
        let safe = value.isFinite ? value : 0
        switch key {
        case "cpu", "gpu":
            return String(format: "%.0f%%", safe.rounded())
        case "ram", "swap", "vram":
            if key == primaryKey, let total = ramTotalGb, total > 0 {
                let pct = min(100, max(0, safe * 100.0 / total))
                return String(format: "%.0f%% (%.1f GB)", pct.rounded(), safe)
            }
            return String(format: "%.1f GB", safe)
        case "down", "up", "net":
            let base = DinggaoChartStats.compactRate(safe, bits: bits)
            return includeRateSuffix ? "\(base)/s" : base
        case "cputemp", "gputemp", "hotspot":
            return String(format: "%.0f°C", floor(safe + 0.5))
        case "cpupower", "gpupower":
            return String(format: "%.0f W", safe.rounded())
        case "ping":
            return String(format: "%.0f ms", safe.rounded())
        case "gpuclock":
            return String(format: "%.0f MHz", safe.rounded())
        default:
            return String(format: "%.1f", safe)
        }
    }

    private var statsSummary: String? {
        guard let s = DinggaoChartStats.summarize(primaryHistory) else { return nil }
        if isPercentage {
            return String(format: "峰值 %.0f%% · 均值 %.0f%%", s.peak.rounded(), s.avg.rounded())
        }
        if isNetworkRate {
            return "峰值 \(DinggaoChartStats.compactRate(s.peak, bits: bits))/s"
        }
        let unit = unitSuffix(for: primaryKey)
        if ["ram", "swap", "vram"].contains(primaryKey) {
            return String(format: "峰值 %.1fGB · 均值 %.1fGB", s.peak, s.avg)
        }
        if !unit.isEmpty {
            return String(format: "峰值 %.0f%@ · 均值 %.0f%@", s.peak.rounded(), unit, s.avg.rounded(), unit)
        }
        return String(format: "峰值 %.0f · 均值 %.0f", s.peak, s.avg)
    }

    private var axisLabels: (top: String, mid: String, bottom: String) {
        let base = DinggaoChartStats.axisLabels(
            ceiling: effectiveCeiling,
            isPercentage: isPercentage,
            isNetworkRate: isNetworkRate,
            bits: bits
        )
        if isPercentage || isNetworkRate {
            return base
        }
        let suffix: String
        switch primaryKey {
        case "ram", "swap", "vram": suffix = "G"
        case "cputemp", "gputemp", "hotspot": suffix = "°"
        case "cpupower", "gpupower": suffix = "W"
        case "ping": suffix = "ms"
        case "gpuclock": suffix = "M"
        default: suffix = ""
        }
        guard !suffix.isEmpty else { return base }
        return ("\(base.top)\(suffix)", "\(base.mid)\(suffix)", "0")
    }

    private func probePillText(at idx: Int, secondsAgo: Int) -> String {
        guard primaryHistory.indices.contains(idx) else { return "" }
        let val = primaryHistory[idx]
        let timePart = secondsAgo == 0 ? "实时" : "-\(secondsAgo)s"

        if isNetworkRate {
            let dir = primaryKey == "up" ? "↑ " : "↓ "
            var parts = ["\(dir)\(formatSample(val, key: primaryKey))"]
            for extra in extraSeries {
                if let ev = DinggaoSparklineMath.rightAlignedSample(in: extra.history, secondsAgo: secondsAgo) {
                    let prefix = extra.key == "up" ? "↑ " : (extra.key == "down" ? "↓ " : "\(extra.label) ")
                    parts.append("\(prefix)\(formatSample(ev, key: extra.key))")
                }
            }
            parts.append(timePart)
            return parts.joined(separator: " · ")
        }

        var parts: [String] = []
        if !extraSeries.isEmpty {
            parts.append("\(primaryLabel) \(formatSample(val, key: primaryKey))")
            for extra in extraSeries {
                if let ev = DinggaoSparklineMath.rightAlignedSample(in: extra.history, secondsAgo: secondsAgo) {
                    parts.append("\(extra.label) \(formatSample(ev, key: extra.key))")
                }
            }
        } else {
            parts.append(formatSample(val, key: primaryKey))
            if isPercentage,
                let tempVal = DinggaoSparklineMath.rightAlignedSample(in: tempHistory, secondsAgo: secondsAgo)
            {
                parts.append(String(format: "%.0f°C", floor(tempVal + 0.5)))
            }
        }
        parts.append(timePart)
        return parts.joined(separator: " · ")
    }

    private static let extraDashPatterns: [[CGFloat]] = [
        [3.5, 2.5],
        [1.5, 2.5],
        [5.5, 2.0, 1.5, 2.0],
    ]

    var body: some View {
        let isAlert = activeAlert.isAlert
        let tint = isAlert ? stage.danger : stage.focalAccent
        let yLabels = axisLabels
        let pointSize: CGFloat = readingWidth == nil ? 11 : axisSize
        let axisFont = UIFont.monospacedDigitSystemFont(ofSize: pointSize, weight: .medium)
        let rightPad = max(42, [yLabels.top, yLabels.mid, yLabels.bottom].map {
            ceil(($0 as NSString).size(withAttributes: [.font: axisFont]).width) + 8
        }.max() ?? 0)

        VStack(alignment: .leading, spacing: 0) {
            if readingWidth != nil {
                readingHeader
                    .padding(.bottom, 12)
            } else {
                gridHeader
            }

            // Row 3: #304 Optical Spline Telemetry Scanner Plot Area (Reserves panel drag ONLY here)
            GeometryReader { geo in
                let w = max(1, geo.size.width)
                let h = max(1, geo.size.height)
                let leftPad: CGFloat = 4
                let plotW = max(1, w - leftPad - rightPad)

                ZStack(alignment: .topLeading) {
                    DinggaoOpticalScannerRepresentable(
                        primaryValues: primaryHistory,
                        extraSeriesValues: extraSeries.map(\.history),
                        ceiling: ceiling,
                        historyCapacity: historyCapacity,
                        probeX: activeIndex != nil ? dragProbe?.rawX : nil,
                        probeIndex: activeIndex,
                        isAlert: isAlert,
                        axisFont: axisFont,
                        rightPad: rightPad,
                        yTopLabel: yLabels.top,
                        yMidLabel: yLabels.mid,
                        yBottomLabel: yLabels.bottom,
                        stage: stage,
                        reduceMotion: reduceMotion
                    )

                    // Floating auto-flipping frosted-glass telemetry probe pill (#304 signature)
                    if readingWidth == nil, let p = dragProbe, primaryHistory.indices.contains(p.index) {
                        let secAgo = max(0, (primaryHistory.count - 1) - p.index)
                        let pillText = probePillText(at: p.index, secondsAgo: secAgo)
                        let estW = min(240, max(96, CGFloat(pillText.count) * 7.2 + 26))
                        let centerX = CGFloat(
                            DinggaoChartStats.clampedPillCenterX(
                                cursorX: Double(p.rawX),
                                pillWidth: Double(estW),
                                minX: Double(leftPad + 4),
                                maxX: Double(w - rightPad - 4)
                            )
                        )
                        let norm = min(1, max(0, (primaryHistory[p.index].isFinite ? primaryHistory[p.index] : 0) / effectiveCeiling))
                        let plotTop: CGFloat = 10
                        let plotH = max(1, h - 20)
                        let rawY = plotTop + plotH * (1 - CGFloat(norm))
                        let pillY = min(h - 22, max(20, rawY - 20))

                        HStack(spacing: 6) {
                            Circle()
                                .fill(tint)
                                .frame(width: 6, height: 6)
                            Text(pillText)
                                .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                                .monospacedDigit()
                                .foregroundColor(stage.inkPrimary)
                                .lineLimit(1)
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .dinggaoChrome(cornerRadius: 8, elevated: true)
                        .shadow(
                            color: stage.isDark ? .black.opacity(0.5) : Color(panelHex: "0F172A").opacity(0.10),
                            radius: 10, x: 0, y: 3
                        )
                        .position(x: centerX, y: pillY)
                        .allowsHitTesting(false)
                    }
                }
                .contentShape(Rectangle())
                .panelProbe(
                    grid: $gridProbe, scrolling: $scrollingProbe, scrollable: readingWidth != nil,
                    left: leftPad, width: plotW, count: primaryHistory.count, capacity: historyCapacity
                )
                .reservesPanelDrag()
            }
            .frame(minHeight: readingWidth == nil ? 36 : max(120, axisFont.lineHeight * 4), maxHeight: .infinity)
            if readingWidth != nil, let index = activeIndex {
                Text(probePillText(at: index, secondsAgo: primaryHistory.count - 1 - index))
                    .font(.caption).monospacedDigit().foregroundColor(stage.inkSecondary)
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 12)
        .padding(.bottom, 12)
        .onChange(of: dragProbe?.index) { next in
            if next != nil { DinggaoChartHaptics.stepSelection() }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(title)
        .accessibilityValue(accessibilitySummary)
        .modifier(PanelHistoryAccessibility(sampleCount: primaryHistory.count, offset: $a11yScrubOffset))
    }

    private var legend: some View {
        HStack(spacing: 12) {
            HStack(spacing: 5) {
                RoundedRectangle(cornerRadius: 1)
                    .fill(stage.focalAccent)
                    .frame(width: 10, height: 2.5)
                Text(primaryLabel)
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundColor(stage.focalAccent)
                HStack(alignment: .firstTextBaseline, spacing: 2) {
                    Text(liveValue)
                        .font(.system(size: 24, weight: .semibold, design: .rounded))
                        .monospacedDigit()
                        .foregroundColor(stage.inkPrimary)
                    if !liveUnit.isEmpty {
                        Text(liveUnit)
                            .font(.system(size: 12, weight: .medium))
                            .foregroundColor(stage.inkSecondary)
                    }
                }
            }

            ForEach(Array(extraSeries.enumerated()), id: \.offset) { offset, series in
                if !series.liveText.isEmpty {
                    HStack(spacing: 5) {
                        DashedLegendLine(
                            color: offset == 0 ? stage.inkSecondary : stage.inkTertiary,
                            dash: Self.extraDashPatterns[offset % Self.extraDashPatterns.count]
                        )
                        .frame(width: 12, height: 2.5)
                        Text("\(series.label) \(series.liveText)")
                            .font(.system(size: 13.5, weight: .semibold, design: .monospaced))
                            .monospacedDigit()
                            .foregroundColor(offset == 0 ? stage.inkSecondary : stage.inkTertiary)
                    }
                }
            }
        }
    }

    private var gridHeader: some View {
        let isAlert = activeAlert.isAlert
        let liveIsAlert = alert.isAlert
        return VStack(alignment: .leading, spacing: 0) {
            // Row 1: Architectural Header (Swipeable — does NOT reserve panel drag)
            HStack(spacing: 8) {
                HStack(spacing: 6) {
                    Image(systemName: headerSymbol)
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundColor(isAlert ? stage.danger : stage.focalAccent)
                    Text(title)
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundColor(isAlert ? stage.danger : stage.inkSecondary)
                }

                Spacer(minLength: 8)

                if !extraSeries.isEmpty, let statsSummary {
                    Text(statsSummary)
                        .font(.system(size: 11, weight: .medium, design: .monospaced))
                        .foregroundColor(stage.inkTertiary)
                        .lineLimit(1)
                }
                if !hardwareInfo.isEmpty {
                    Text(hardwareInfo)
                        .font(.system(size: 11, weight: .medium, design: .monospaced))
                        .monospacedDigit()
                        .foregroundColor(stage.inkTertiary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .layoutPriority(-1)
                }
            }
            .padding(.bottom, 5)

            // Row 2: Hero Metric + Legend / Peak Stats / Secondary Pill
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                if !extraSeries.isEmpty {
                    // Keep each value and unit together. Only extra series may need scrolling.
                    ScrollView(.horizontal, showsIndicators: false) {
                        legend.fixedSize(horizontal: true, vertical: false)
                    }
                    .fixedSize(horizontal: false, vertical: true)
                    .reservesPanelDrag()
                } else {
                    HStack(alignment: .firstTextBaseline, spacing: 4) {
                        Text(liveValue)
                            .font(.system(size: 28, weight: .semibold, design: .rounded))
                            .monospacedDigit()
                            .foregroundColor(stage.inkPrimary)
                        if !liveUnit.isEmpty {
                            Text(liveUnit)
                                .font(.system(size: 13.5, weight: .medium))
                                .foregroundColor(stage.inkSecondary)
                        }
                    }

                    if let statsSummary {
                        Text(statsSummary)
                            .font(.system(size: 11, weight: .medium, design: .monospaced))
                            .monospacedDigit()
                            .foregroundColor(stage.inkTertiary)
                            .lineLimit(1)
                            .layoutPriority(-1)
                            .padding(.leading, 4)
                    }

                    Spacer(minLength: 4)

                    if !livePillText.isEmpty {
                        if liveIsAlert {
                            HStack(spacing: 4) {
                                if alert == .highTemp || alert == .critical {
                                    Image(systemName: "flame.fill")
                                        .font(.system(size: 11, weight: .semibold))
                                        .foregroundColor(stage.danger)
                                }
                                Text(livePillText)
                                    .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                                    .monospacedDigit()
                                    .foregroundColor(stage.danger)
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(
                                Capsule(style: .continuous)
                                    .fill(stage.danger.opacity(stage.isDark ? 0.14 : 0.10))
                            )
                            .overlay(
                                Capsule(style: .continuous)
                                    .strokeBorder(stage.danger.opacity(stage.isDark ? 0.34 : 0.24), lineWidth: 0.75)
                            )
                            .lineLimit(1)
                        } else {
                            Text(livePillText)
                                .font(.system(size: 12, weight: .medium, design: .monospaced))
                                .monospacedDigit()
                                .foregroundColor(stage.inkSecondary)
                                .lineLimit(1)
                        }
                    }
                }
            }
            .padding(.bottom, 8)
        }
    }

    private var readingHeader: some View {
        VStack(alignment: .leading, spacing: 6) {
            Label(title, systemImage: headerSymbol)
                .font(.headline)
                .foregroundColor(activeAlert.isAlert ? stage.danger : stage.inkSecondary)
            if !hardwareInfo.isEmpty {
                Text(hardwareInfo).font(.caption).foregroundColor(stage.inkTertiary)
            }
            HStack(spacing: 6) {
                if !extraSeries.isEmpty {
                    Text(primaryLabel).font(.headline).foregroundColor(stage.focalAccent)
                }
                Text(liveValue).font(.system(.title, design: .rounded).weight(.semibold))
                Text(liveUnit).font(.callout).foregroundColor(stage.inkSecondary)
            }
            ForEach(Array(extraSeries.enumerated()), id: \.offset) { offset, series in
                if !series.liveText.isEmpty {
                    HStack(spacing: 6) {
                        DashedLegendLine(color: stage.inkSecondary, dash: Self.extraDashPatterns[offset % Self.extraDashPatterns.count])
                            .frame(width: 12, height: 3)
                        Text("\(series.label) \(series.liveText)").font(.body)
                    }
                }
            }
            if !livePillText.isEmpty {
                Text(livePillText).font(.callout).foregroundColor(alert.isAlert ? stage.danger : stage.inkSecondary)
            }
            if let statsSummary {
                Text(statsSummary).font(.caption).foregroundColor(stage.inkTertiary)
            }
        }
        .monospacedDigit()
        .fixedSize(horizontal: false, vertical: true)
    }

    private func alertSpeech(_ state: DinggaoStatAlert) -> String? {
        switch state {
        case .normal: return nil
        case .highLoad: return "高负载告警"
        case .highTemp: return "高温告警"
        case .critical: return "高负载与高温告警"
        }
    }

    private var accessibilitySummary: String {
        let prefix = primaryKey == "down" && extraSeries.contains(where: { $0.key == "up" }) ? "下载 " : ""
        if let idx = activeIndex, primaryHistory.indices.contains(idx) {
            let secAgo = max(0, (primaryHistory.count - 1) - idx)
            let timeSpeech = secAgo == 0 ? "实时" : "\(secAgo) 秒前"
            var parts = [prefix + formatSample(primaryHistory[idx], key: primaryKey)]
            for extra in extraSeries {
                if let ev = DinggaoSparklineMath.rightAlignedSample(in: extra.history, secondsAgo: secAgo) {
                    let spokenName = extra.key == "up" ? "上传" : (extra.key == "down" ? "下载" : extra.label)
                    parts.append("\(spokenName) \(formatSample(ev, key: extra.key))")
                }
            }
            if isPercentage,
                let tempVal = DinggaoSparklineMath.rightAlignedSample(in: tempHistory, secondsAgo: secAgo)
            {
                parts.append(String(format: "%.0f°C", floor(tempVal + 0.5)))
            }
            parts.append(timeSpeech)
            if let speech = alertSpeech(activeAlert) { parts.append(speech) }
            return parts.joined(separator: "，")
        }

        var parts = [prefix + "\(liveValue)\(liveUnit)"]
        for extra in extraSeries where !extra.liveText.isEmpty {
            let spokenName = extra.key == "up" ? "上传" : (extra.key == "down" ? "下载" : extra.label)
            parts.append("\(spokenName) \(extra.liveText)")
        }
        if !livePillText.isEmpty { parts.append(livePillText) }
        if let statsSummary { parts.append(statsSummary) }
        if !hardwareInfo.isEmpty { parts.append(hardwareInfo) }
        if let speech = alertSpeech(alert) { parts.append(speech) }
        return parts.joined(separator: "，")
    }
}

private struct DashedLegendLine: View {
    let color: Color
    var dash: [CGFloat] = [3.5, 2.5]
    var body: some View {
        Canvas { ctx, size in
            var p = Path()
            p.move(to: CGPoint(x: 0, y: size.height * 0.5))
            p.addLine(to: CGPoint(x: size.width, y: size.height * 0.5))
            ctx.stroke(p, with: .color(color), style: StrokeStyle(lineWidth: 2, lineCap: .round, dash: dash))
        }
    }
}

private enum DinggaoChartHaptics {
    private static let feedback = UISelectionFeedbackGenerator()
    static func stepSelection() { feedback.selectionChanged() }
}

// MARK: - 60fps #304 Optical Spline Telemetry Scanner Canvas (Cached Dot-Matrix + Scanner Beam)

private struct DinggaoOpticalScannerRepresentable: UIViewRepresentable {
    let primaryValues: [Double]
    let extraSeriesValues: [[Double]]
    let ceiling: Double
    let historyCapacity: Int
    let probeX: CGFloat?
    let probeIndex: Int?
    let isAlert: Bool
    let axisFont: UIFont
    let rightPad: CGFloat
    let yTopLabel: String
    let yMidLabel: String
    let yBottomLabel: String
    let stage: DinggaoStage
    let reduceMotion: Bool

    func makeUIView(context: Context) -> DinggaoOpticalScannerCanvasView {
        DinggaoOpticalScannerCanvasView()
    }

    func updateUIView(_ uiView: DinggaoOpticalScannerCanvasView, context: Context) {
        uiView.apply(
            primaryValues: primaryValues,
            extraSeriesValues: extraSeriesValues,
            ceiling: ceiling,
            historyCapacity: historyCapacity,
            probeX: probeX,
            probeIndex: probeIndex,
            isAlert: isAlert,
            axisFont: axisFont,
            rightPad: rightPad,
            yTopLabel: yTopLabel,
            yMidLabel: yMidLabel,
            yBottomLabel: yBottomLabel,
            stage: stage,
            reduceMotion: reduceMotion
        )
    }

    static func dismantleUIView(_ uiView: DinggaoOpticalScannerCanvasView, coordinator: ()) {
        uiView.stopDisplayLink()
    }
}

final class DinggaoOpticalScannerCanvasView: UIView {
    private var primaryValues: [Double] = []
    private var extraSeriesValues: [[Double]] = []
    private var ceiling: Double = 100
    private var historyCapacity: Int = 90
    private var targetProbeX: CGFloat?
    private var probeIndex: Int?
    private var isAlert = false
    private var yTopLabel = "100%"
    private var yMidLabel = "50%"
    private var yBottomLabel = "0%"
    private var stage = DinggaoStage.resolve(themeName: "default", systemScheme: .dark)
    private var reduceMotion = false

    // Smooth 60fps damped scanner beam state
    private var beamX: CGFloat = 0
    private var beamMix: CGFloat = 0
    private var hasBeamPos = false

    // Cached static architectural dot-matrix + guide lines image (independent of dynamic Y-axis labels)
    private var backdropUIImage: UIImage?
    private var backdropKey: String = ""

    // Cached Fritsch-Carlson spline geometry
    private var cachedBounds: CGRect = .zero
    private var primarySegments: [DinggaoCubicSegment] = []
    private var extraSeriesSegments: [[DinggaoCubicSegment]] = []
    private var primaryStrokePath: CGPath?
    private var primaryAreaPath: CGPath?
    private var extraStrokePaths: [CGPath] = []
    private var liveEndPoint: CGPoint?

    // Hardware-composited #168 live pulsing endpoint beacon (0% idle CPU)
    private let pulseRingLayer = CAShapeLayer()
    private let liveCoreLayer = CAShapeLayer()
    private var pulseAnimating = false

    private var displayLink: CADisplayLink?
    private var lastTimestamp: CFTimeInterval = 0

    private let leftPad: CGFloat = 4
    private var axisFont = UIFont.monospacedDigitSystemFont(ofSize: 11, weight: .medium)
    private var rightPad: CGFloat = 42
    private let topPad: CGFloat = 10
    private let bottomPad: CGFloat = 10

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
        contentMode = .redraw
        setupLiveBeaconLayers()
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    deinit {
        displayLink?.invalidate()
    }

    private func setupLiveBeaconLayers() {
        let ringRect = CGRect(x: -5.5, y: -5.5, width: 11, height: 11)
        pulseRingLayer.path = UIBezierPath(ovalIn: ringRect).cgPath
        pulseRingLayer.bounds = ringRect
        pulseRingLayer.fillColor = UIColor.clear.cgColor
        pulseRingLayer.lineWidth = 1.4
        pulseRingLayer.opacity = 0
        layer.addSublayer(pulseRingLayer)

        let coreRect = CGRect(x: -3.4, y: -3.4, width: 6.8, height: 6.8)
        liveCoreLayer.path = UIBezierPath(ovalIn: coreRect).cgPath
        liveCoreLayer.bounds = coreRect
        liveCoreLayer.lineWidth = 1.5
        liveCoreLayer.opacity = 0
        layer.addSublayer(liveCoreLayer)
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            stopDisplayLink()
            stopPulseAnimation()
        } else {
            rebuildBackdropIfNeeded()
            updatePulseLayers()
            updateDisplayLinkState()
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if bounds != cachedBounds {
            rebuildBackdropIfNeeded()
            rebuildSplineCache()
            updatePulseLayers()
            setNeedsDisplay()
        }
    }

    func apply(
        primaryValues: [Double],
        extraSeriesValues: [[Double]],
        ceiling: Double,
        historyCapacity: Int,
        probeX: CGFloat?,
        probeIndex: Int?,
        isAlert: Bool,
        axisFont: UIFont,
        rightPad: CGFloat,
        yTopLabel: String,
        yMidLabel: String,
        yBottomLabel: String,
        stage: DinggaoStage,
        reduceMotion: Bool
    ) {
        let dataChanged = primaryValues != self.primaryValues
            || extraSeriesValues != self.extraSeriesValues
            || ceiling != self.ceiling
            || historyCapacity != self.historyCapacity
        let gutterChanged = rightPad != self.rightPad || axisFont != self.axisFont
        self.axisFont = axisFont
        self.rightPad = rightPad
        let labelsChanged = gutterChanged || yTopLabel != self.yTopLabel || yMidLabel != self.yMidLabel || yBottomLabel != self.yBottomLabel
        let backdropStyleChanged = stage.isDark != self.stage.isDark || stage.increasedContrast != self.stage.increasedContrast
        let styleChanged = isAlert != self.isAlert || stage != self.stage || reduceMotion != self.reduceMotion
        let probeChanged = probeX != self.targetProbeX || probeIndex != self.probeIndex

        self.primaryValues = primaryValues
        self.extraSeriesValues = extraSeriesValues
        self.ceiling = ceiling
        self.historyCapacity = historyCapacity
        self.targetProbeX = probeX
        self.probeIndex = probeIndex
        self.isAlert = isAlert
        self.yTopLabel = yTopLabel
        self.yMidLabel = yMidLabel
        self.yBottomLabel = yBottomLabel
        self.stage = stage
        self.reduceMotion = reduceMotion

        if gutterChanged || backdropStyleChanged || bounds != cachedBounds || backdropUIImage == nil {
            rebuildBackdropIfNeeded()
        }
        if gutterChanged || dataChanged || bounds != cachedBounds {
            rebuildSplineCache()
        }

        if let desired = resolvedTargetBeamX() {
            if !hasBeamPos || reduceMotion {
                beamX = desired
                hasBeamPos = true
            }
            if reduceMotion { beamMix = 1.0 }
        } else if reduceMotion {
            beamMix = 0.0
        }

        if dataChanged || styleChanged || labelsChanged || probeChanged {
            updatePulseLayers()
            updateDisplayLinkState()
            setNeedsDisplay()
        }
    }

    private func plotRect() -> CGRect {
        let w = max(1, bounds.width - leftPad - rightPad)
        let h = max(1, bounds.height - topPad - bottomPad)
        return CGRect(x: leftPad, y: topPad, width: w, height: h)
    }

    private func resolvedTargetBeamX() -> CGFloat? {
        guard bounds.width > leftPad + rightPad else { return nil }
        if let rawX = targetProbeX {
            let minX = primarySegments.first.map { CGFloat($0.p0.x) } ?? leftPad
            let maxX = primarySegments.last.map { CGFloat($0.p1.x) } ?? (bounds.width - rightPad)
            return min(maxX, max(minX, rawX))
        }
        if let idx = probeIndex, primaryValues.indices.contains(idx) {
            let plot = plotRect()
            let slots = max(primaryValues.count, historyCapacity)
            let step = plot.width / CGFloat(max(1, slots - 1))
            let startX = plot.maxX - CGFloat(primaryValues.count - 1) * step
            return startX + CGFloat(idx) * step
        }
        return nil
    }

    private var needsFrames: Bool {
        guard !reduceMotion else { return false }
        let targetMix: CGFloat = (targetProbeX != nil || probeIndex != nil) ? 1.0 : 0.0
        if abs(beamMix - targetMix) > 0.004 { return true }
        if let desired = resolvedTargetBeamX(), abs(beamX - desired) > 0.25 { return true }
        return false
    }

    private func updateDisplayLinkState() {
        guard window != nil, needsFrames else {
            stopDisplayLink()
            return
        }
        if displayLink == nil {
            lastTimestamp = 0
            let proxy = DinggaoWeakDisplayLinkProxy(target: self, selector: #selector(stepFrame(_:)))
            let link = CADisplayLink(target: proxy, selector: #selector(DinggaoWeakDisplayLinkProxy.tick(_:)))
            if #available(iOS 15.0, *) {
                link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 60, preferred: 60)
            } else {
                link.preferredFramesPerSecond = 60
            }
            link.add(to: .main, forMode: .common)
            displayLink = link
        }
    }

    func stopDisplayLink() {
        displayLink?.invalidate()
        displayLink = nil
        lastTimestamp = 0
    }

    @objc private func stepFrame(_ link: CADisplayLink) {
        let now = link.timestamp
        let dt: CGFloat = lastTimestamp == 0 ? (1.0 / 60.0) : CGFloat(min(1.0 / 30.0, max(1.0 / 120.0, now - lastTimestamp)))
        lastTimestamp = now

        let active = (targetProbeX != nil || probeIndex != nil)
        let targetMix: CGFloat = active ? 1.0 : 0.0
        beamMix += (targetMix - beamMix) * (1.0 - exp(-dt * (active ? 22.0 : 15.0)))
        if abs(beamMix - targetMix) < 0.004 { beamMix = targetMix }

        if let desired = resolvedTargetBeamX() {
            beamX += (desired - beamX) * (1.0 - exp(-dt * 28.0))
            if abs(beamX - desired) < 0.25 { beamX = desired }
        } else if let endPt = liveEndPoint {
            beamX += (endPt.x - beamX) * (1.0 - exp(-dt * 14.0))
        }

        updatePulseLayers()
        setNeedsDisplay()
        if !needsFrames { stopDisplayLink() }
    }

    // MARK: - Cached Static Dot-Matrix Backdrop Image (Decoupled from Dynamic Y-Axis Labels)

    private func rebuildBackdropIfNeeded() {
        guard bounds.width > 30, bounds.height > 30 else {
            backdropUIImage = nil
            return
        }
        let scale = window?.screen.scale ?? UIScreen.main.scale
        let key = "\(Int(bounds.width))x\(Int(bounds.height))@\(scale)-\(stage.isDark)-\(stage.increasedContrast)-\(rightPad)"
        guard key != backdropKey || backdropUIImage == nil else { return }
        backdropKey = key

        let fmt = UIGraphicsImageRendererFormat()
        fmt.scale = scale
        fmt.opaque = false
        let renderer = UIGraphicsImageRenderer(size: bounds.size, format: fmt)
        backdropUIImage = renderer.image { ctx in
            let cg = ctx.cgContext
            let plot = plotRect()
            let pixel = 1.0 / max(1.0, scale)

            // 1. Whisper-faint architectural dot-matrix backdrop (#304)
            let dotColor = stage.isDark
                ? UIColor.white.withAlphaComponent(stage.increasedContrast ? 0.11 : 0.055)
                : UIColor(panelHex: "0F172A").withAlphaComponent(stage.increasedContrast ? 0.10 : 0.055)
            cg.setFillColor(dotColor.cgColor)
            let stepX: CGFloat = 14
            let stepY: CGFloat = 14
            var y = plot.minY + 4
            while y <= plot.maxY - 2 {
                var x = plot.minX + 4
                while x <= plot.maxX - 2 {
                    cg.fillEllipse(in: CGRect(x: x - 0.75, y: y - 0.75, width: 1.5, height: 1.5))
                    x += stepX
                }
                y += stepY
            }

            // 2. Three calibrated horizontal hairline reference guides
            let guideColor = stage.isDark
                ? UIColor.white.withAlphaComponent(stage.increasedContrast ? 0.16 : 0.08)
                : UIColor(panelHex: "0F172A").withAlphaComponent(stage.increasedContrast ? 0.15 : 0.075)
            cg.setStrokeColor(guideColor.cgColor)
            cg.setLineWidth(pixel)
            for frac in [CGFloat(0.0), 0.5, 1.0] {
                let gy = ((plot.minY + plot.height * frac) * scale).rounded() / scale + pixel * 0.5
                cg.move(to: CGPoint(x: plot.minX, y: gy))
                cg.addLine(to: CGPoint(x: plot.maxX, y: gy))
            }
            cg.strokePath()
        }
    }

    // MARK: - Cached Monotone Cubic Spline Builder

    private func rebuildSplineCache() {
        cachedBounds = bounds
        primarySegments = []
        extraSeriesSegments = []
        primaryStrokePath = nil
        primaryAreaPath = nil
        extraStrokePaths = []
        liveEndPoint = nil

        guard bounds.width > leftPad + rightPad + 8, bounds.height > topPad + bottomPad + 8 else { return }
        let plot = plotRect()
        let extraMax = extraSeriesValues.compactMap { $0.filter(\.isFinite).max() }.max() ?? 0
        let primaryMax = primaryValues.filter(\.isFinite).max() ?? 0
        let safeCeil = ceiling.isFinite ? ceiling : 1.0
        let effectiveCeiling = max(1.0, safeCeil, primaryMax, extraMax)

        func mapPoints(_ values: [Double]) -> [DinggaoPoint] {
            guard !values.isEmpty else { return [] }
            let slots = max(values.count, historyCapacity)
            let step = Double(plot.width) / Double(max(1, slots - 1))
            let startX = Double(plot.maxX) - Double(values.count - 1) * step
            return values.enumerated().map { i, v in
                let safe = v.isFinite ? v : 0
                let norm = min(1.0, max(0.0, safe / effectiveCeiling))
                return DinggaoPoint(x: startX + Double(i) * step, y: Double(plot.maxY) - norm * Double(plot.height))
            }
        }

        let pPts = mapPoints(primaryValues)
        if let last = pPts.last { liveEndPoint = CGPoint(x: last.x, y: last.y) }
        if pPts.count >= 2 {
            let segs = DinggaoSparklineMath.monotoneCubicSegments(points: pPts)
            primarySegments = segs
            let stroke = CGMutablePath()
            stroke.move(to: CGPoint(x: segs[0].p0.x, y: segs[0].p0.y))
            for seg in segs {
                stroke.addCurve(
                    to: CGPoint(x: seg.p1.x, y: seg.p1.y),
                    control1: CGPoint(x: seg.c1.x, y: seg.c1.y),
                    control2: CGPoint(x: seg.c2.x, y: seg.c2.y)
                )
            }
            primaryStrokePath = stroke
            if let area = stroke.mutableCopy() {
                area.addLine(to: CGPoint(x: pPts.last!.x, y: Double(plot.maxY)))
                area.addLine(to: CGPoint(x: pPts.first!.x, y: Double(plot.maxY)))
                area.closeSubpath()
                primaryAreaPath = area
            }
        }

        for values in extraSeriesValues {
            let sPts = mapPoints(values)
            if sPts.count >= 2 {
                let segs = DinggaoSparklineMath.monotoneCubicSegments(points: sPts)
                extraSeriesSegments.append(segs)
                let stroke = CGMutablePath()
                stroke.move(to: CGPoint(x: segs[0].p0.x, y: segs[0].p0.y))
                for seg in segs {
                    stroke.addCurve(
                        to: CGPoint(x: seg.p1.x, y: seg.p1.y),
                        control1: CGPoint(x: seg.c1.x, y: seg.c1.y),
                        control2: CGPoint(x: seg.c2.x, y: seg.c2.y)
                    )
                }
                extraStrokePaths.append(stroke)
            } else {
                extraSeriesSegments.append([])
                extraStrokePaths.append(CGMutablePath())
            }
        }
    }

    // MARK: - #168 Live Endpoint Beacon (CoreAnimation GPU-Composited)

    private func updatePulseLayers() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)

        let accent = isAlert ? stage.uiDanger : stage.uiFocalAccent
        let collar = stage.isDark ? stage.uiSurface : UIColor.white
        let liveVis = Float(max(0, 1.0 - beamMix * 1.4))

        if let end = liveEndPoint, window != nil {
            liveCoreLayer.position = end
            liveCoreLayer.fillColor = accent.cgColor
            liveCoreLayer.strokeColor = collar.cgColor
            liveCoreLayer.opacity = liveVis

            pulseRingLayer.position = end
            pulseRingLayer.strokeColor = accent.withAlphaComponent(stage.isDark ? 0.85 : 0.72).cgColor
            // Reserve #168 pulsing beacon strictly for alert states
            if isAlert && !reduceMotion && liveVis > 0.15 {
                pulseRingLayer.opacity = liveVis
                if !pulseAnimating { startPulseAnimation() }
            } else {
                pulseRingLayer.opacity = 0
                stopPulseAnimation()
            }
        } else {
            liveCoreLayer.opacity = 0
            pulseRingLayer.opacity = 0
            stopPulseAnimation()
        }
        CATransaction.commit()
    }

    private func startPulseAnimation() {
        pulseAnimating = true
        let scale = CABasicAnimation(keyPath: "transform.scale")
        scale.fromValue = 0.75
        scale.toValue = 2.5

        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = stage.isDark ? 0.65 : 0.50
        fade.toValue = 0.0

        let group = CAAnimationGroup()
        group.animations = [scale, fade]
        group.duration = 2.15
        group.repeatCount = .infinity
        group.timingFunction = CAMediaTimingFunction(name: .easeOut)
        group.isRemovedOnCompletion = false
        pulseRingLayer.add(group, forKey: "dinggaoScannerPulse")
    }

    private func stopPulseAnimation() {
        guard pulseAnimating else { return }
        pulseAnimating = false
        pulseRingLayer.removeAnimation(forKey: "dinggaoScannerPulse")
    }

    // MARK: - CoreGraphics Optical Render

    override func draw(_ rect: CGRect) {
        guard let cg = UIGraphicsGetCurrentContext() else { return }
        let plot = plotRect()
        let space = CGColorSpaceCreateDeviceRGB()

        // 1. Blit cached static dot-matrix + guides (UIImage cached directly; zero per-scale bitmap rebuild)
        backdropUIImage?.draw(in: bounds)

        // 1b. Crisp right-gutter dynamic Y-axis labels (>= 11pt, opaque WCAG AA inkTertiary >= 5.5:1)
        let labelAttrs: [NSAttributedString.Key: Any] = [
            .font: axisFont,
            .foregroundColor: stage.uiInkTertiary,
        ]
        let entries: [(CGFloat, String)] = [
            (0.0, yTopLabel),
            (0.5, yMidLabel),
            (1.0, yBottomLabel),
        ]
        for (frac, text) in entries {
            let ns = text as NSString
            let sz = ns.size(withAttributes: labelAttrs)
            let lx = bounds.width - sz.width - 2
            let ly = min(bounds.height - sz.height, max(0, plot.minY + plot.height * frac - sz.height * 0.5))
            ns.draw(at: CGPoint(x: lx, y: ly), withAttributes: labelAttrs)
        }

        // 2. Additional series (up to 3 extra dashed/dotted series)
        let dashPatterns: [[CGFloat]] = [
            [4.0, 3.2],
            [1.8, 3.0],
            [6.0, 2.5, 1.5, 2.5],
        ]
        for (idx, secPath) in extraStrokePaths.enumerated() where !secPath.isEmpty {
            cg.saveGState()
            let baseAlpha: CGFloat = idx == 0
                ? (stage.increasedContrast ? 0.80 : 0.60)
                : (stage.increasedContrast ? 0.66 : 0.46)
            let secColor = stage.isDark
                ? UIColor(panelHex: "94A3B8").withAlphaComponent(baseAlpha)
                : UIColor(panelHex: "64748B").withAlphaComponent(baseAlpha)
            cg.addPath(secPath)
            cg.setStrokeColor(secColor.cgColor)
            cg.setLineWidth(idx == 0 ? 1.45 : 1.25)
            cg.setLineCap(.round)
            cg.setLineJoin(.round)
            cg.setLineDash(phase: 0, lengths: dashPatterns[idx % dashPatterns.count])
            cg.strokePath()
            cg.restoreGState()
        }

        // 3. Primary Luminous Optical Spline (#304 3-pass beam in Dark / Cobalt sky-wash in Light)
        guard let strokePath = primaryStrokePath, let areaPath = primaryAreaPath else { return }
        let accent = isAlert ? stage.uiDanger : stage.uiFocalAccent
        let washAccent = isAlert ? stage.uiDanger : (stage.isDark ? stage.uiFocalAccent : UIColor(panelHex: "38BDF8"))

        // Cool-blue depth area wash
        if let grad = CGGradient(
            colorsSpace: space,
            colors: [
                washAccent.withAlphaComponent(stage.isDark ? 0.24 : 0.16).cgColor,
                washAccent.withAlphaComponent(stage.isDark ? 0.06 : 0.04).cgColor,
                washAccent.withAlphaComponent(0.0).cgColor,
            ] as CFArray,
            locations: [0.0, 0.58, 1.0]
        ) {
            cg.saveGState()
            cg.addPath(areaPath)
            cg.clip()
            cg.drawLinearGradient(
                grad,
                start: CGPoint(x: 0, y: plot.minY),
                end: CGPoint(x: 0, y: plot.maxY),
                options: []
            )
            cg.restoreGState()
        }

        cg.setLineCap(.round)
        cg.setLineJoin(.round)
        // Clean single-pass precision spline (zero neon outer bloom)
        cg.addPath(strokePath)
        cg.setStrokeColor(accent.cgColor)
        cg.setLineWidth(2.2)
        cg.strokePath()

        // 4. Gliding Optical Scanner Beam (#304 vertical light ribbon + glowing intersection orb)
        if beamMix > 0.005 {
            let bx = beamX
            let beamHalfW: CGFloat = 18.0
            let beamRect = CGRect(x: bx - beamHalfW, y: plot.minY, width: beamHalfW * 2, height: plot.height)

            if let beamGrad = CGGradient(
                colorsSpace: space,
                colors: [
                    accent.withAlphaComponent(0.0).cgColor,
                    accent.withAlphaComponent((stage.isDark ? 0.20 : 0.11) * beamMix).cgColor,
                    accent.withAlphaComponent(0.0).cgColor,
                ] as CFArray,
                locations: [0.0, 0.5, 1.0]
            ) {
                cg.saveGState()
                cg.clip(to: plot)
                cg.drawLinearGradient(
                    beamGrad,
                    start: CGPoint(x: beamRect.minX, y: plot.midY),
                    end: CGPoint(x: beamRect.maxX, y: plot.midY),
                    options: []
                )
                cg.restoreGState()
            }

            // Crisp vertical laser centerline
            cg.setStrokeColor(accent.withAlphaComponent((stage.isDark ? 0.65 : 0.52) * beamMix).cgColor)
            cg.setLineWidth(1.0)
            cg.move(to: CGPoint(x: bx, y: plot.minY))
            cg.addLine(to: CGPoint(x: bx, y: plot.maxY))
            cg.strokePath()

            // Extra series intersection beads (only when bx lies within each series' horizontal span)
            for segs in extraSeriesSegments {
                guard let firstSeg = segs.first, let lastSeg = segs.last,
                    Double(bx) >= firstSeg.p0.x && Double(bx) <= lastSeg.p1.x,
                    let secY = DinggaoSparklineMath.evaluateY(atX: Double(bx), in: segs)
                else { continue }
                let sPt = CGPoint(x: bx, y: CGFloat(secY))
                let sr: CGFloat = 3.2 * beamMix
                cg.setFillColor(stage.uiInkSecondary.withAlphaComponent(beamMix).cgColor)
                cg.fillEllipse(in: CGRect(x: sPt.x - sr, y: sPt.y - sr, width: sr * 2, height: sr * 2))
            }

            // Primary glowing optical orb at exact spline intersection
            if let evalY = DinggaoSparklineMath.evaluateY(atX: Double(bx), in: primarySegments) {
                let orbPt = CGPoint(x: bx, y: CGFloat(evalY))
                if let halo = CGGradient(
                    colorsSpace: space,
                    colors: [
                        accent.withAlphaComponent((stage.isDark ? 0.48 : 0.30) * beamMix).cgColor,
                        accent.withAlphaComponent(0.0).cgColor,
                    ] as CFArray,
                    locations: [0.0, 1.0]
                ) {
                    cg.drawRadialGradient(
                        halo,
                        startCenter: orbPt, startRadius: 1,
                        endCenter: orbPt, endRadius: 16.0 * beamMix,
                        options: []
                    )
                }
                let outerR: CGFloat = 4.8 * beamMix
                cg.setFillColor((stage.isDark ? stage.uiSurface : UIColor.white).withAlphaComponent(beamMix).cgColor)
                cg.fillEllipse(in: CGRect(x: orbPt.x - outerR, y: orbPt.y - outerR, width: outerR * 2, height: outerR * 2))

                let coreR: CGFloat = 3.0 * beamMix
                cg.setFillColor((stage.isDark ? UIColor.white : accent).withAlphaComponent(beamMix).cgColor)
                cg.fillEllipse(in: CGRect(x: orbPt.x - coreR, y: orbPt.y - coreR, width: coreR * 2, height: coreR * 2))
            }
        }
    }
}
