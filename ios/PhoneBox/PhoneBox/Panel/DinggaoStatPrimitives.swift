import PhoneBoxKit
import QuartzCore
import SwiftUI
import UIKit

// MARK: - Dinggao #231 Interactive Sparkline Scrub Card + #168 Live Pulse Beacon

/// Complete `#231` + `#168` optical telemetry card for Page 1 `stat` widgets (CPU / GPU / RAM / NET).
/// - Strict Dinggao sole-accent discipline (Ice-Blue `#38BDF8` Dark / Cobalt `#2563EB` Light)
/// - Crimson (`stage.danger`) paired with explicit SF Symbol ONLY when `>= 90%` load or `>= 90°C` temp
/// - Fritsch-Carlson monotone cubic spline with dual-zone optical time-knife scrubbing
/// - Only the lower sparkline band calls `.reservesPanelDrag()` so horizontal page swipes keep working on the top half
struct DinggaoStatCardView: View {
    @Environment(\.panelReadingWidth) private var readingWidth
    let title: String
    let primaryKey: String
    let secondaryKey: String?
    let liveValue: String
    let liveUnit: String
    let livePillText: String
    let liveCornerTag: String
    let primaryHistory: [Double]
    let secondaryHistory: [Double]
    let tempHistory: [Double]
    let ceiling: Double
    let historyCapacity: Int
    let ramTotalGb: Double?
    let bits: Bool
    let alert: DinggaoStatAlert
    let suppressShadow: Bool

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @GestureState private var gridProbe: PanelProbe?
    @State private var scrollingProbe: PanelProbe?
    private var dragScrub: PanelProbe? { readingWidth == nil ? gridProbe : scrollingProbe }
    @State private var a11yScrubOffset: Int = 0

    private var activeIndex: Int? {
        if let dragScrub, primaryHistory.indices.contains(dragScrub.index) {
            return dragScrub.index
        }
        if a11yScrubOffset > 0, primaryHistory.count > a11yScrubOffset {
            return primaryHistory.count - 1 - a11yScrubOffset
        }
        return nil
    }

    private var isScrubbing: Bool { activeIndex != nil }

    private var displayedReadout: (value: String, unit: String, pill: String, tag: String) {
        guard let idx = activeIndex, primaryHistory.indices.contains(idx) else {
            return (liveValue, liveUnit, livePillText, liveCornerTag)
        }
        let secAgo = max(0, (primaryHistory.count - 1) - idx)
        let tag = secAgo == 0 ? "实时" : "-\(secAgo)s"
        let sample = primaryHistory[idx].isFinite ? primaryHistory[idx] : 0

        switch primaryKey {
        case "ram", "swap", "vram":
            if let total = ramTotalGb, total > 0 {
                let pct = min(100, max(0, sample * 100.0 / total))
                return (
                    String(format: "%.0f", pct),
                    "%",
                    "\(Self.compactNumber(sample)) / \(Self.compactNumber(total)) GB",
                    tag
                )
            }
            return (String(format: "%.1f", sample), "GB", "", tag)
        case "down", "net":
            let formatted = Self.splitRate(sample, bits: bits)
            let pill: String
            if let upVal = DinggaoSparklineMath.rightAlignedSample(in: secondaryHistory, secondsAgo: secAgo) {
                let upParts = Self.splitRate(upVal, bits: bits)
                pill = "↑ \(upParts.0)\(upParts.1)"
            } else {
                pill = ""
            }
            return (formatted.0, formatted.1, pill, tag)
        case "up":
            let formatted = Self.splitRate(sample, bits: bits)
            return (formatted.0, formatted.1, "", tag)
        case "ping":
            return (String(format: "%.0f", sample), "ms", "", tag)
        case "cputemp", "gputemp", "hotspot":
            return (String(format: "%.0f", floor(sample + 0.5)), "°C", "", tag)
        case "cpupower", "gpupower":
            return (String(format: "%.0f", sample), "W", "", tag)
        case "gpuclock":
            return (String(format: "%.0f", sample), "MHz", "", tag)
        default:
            let pill: String
            if ["cpu", "gpu"].contains(primaryKey),
                let tempVal = DinggaoSparklineMath.rightAlignedSample(in: tempHistory, secondsAgo: secAgo)
            {
                pill = String(format: "%.0f°C", floor(tempVal + 0.5))
            } else {
                pill = ""
            }
            return (String(format: "%.0f", sample), "%", pill, tag)
        }
    }

    private var activeAlert: DinggaoStatAlert {
        guard let idx = activeIndex, primaryHistory.indices.contains(idx) else { return alert }
        let secAgo = max(0, (primaryHistory.count - 1) - idx)
        let sample = primaryHistory[idx]
        switch primaryKey {
        case "cpu", "gpu":
            let tempAtIdx = DinggaoSparklineMath.rightAlignedSample(in: tempHistory, secondsAgo: secAgo)
            return DinggaoStatAlert.evaluate(utilizationPercent: sample, temperatureCelsius: tempAtIdx)
        case "ram", "swap", "vram":
            if let total = ramTotalGb, total > 0 {
                return DinggaoStatAlert.evaluate(utilizationPercent: sample * 100 / total, temperatureCelsius: nil)
            }
            return .normal
        case "cputemp", "gputemp", "hotspot":
            return DinggaoStatAlert.evaluate(utilizationPercent: nil, temperatureCelsius: sample)
        default:
            return .normal
        }
    }

    var body: some View {
        Group {
            if readingWidth != nil {
                let reading = displayedReadout
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        if let symbol = activeAlert.symbolName { Image(systemName: symbol) }
                        Text(title)
                    }
                    .font(.headline)
                    .foregroundColor(activeAlert.isAlert ? stage.danger : stage.inkSecondary)
                    HStack(alignment: .firstTextBaseline) {
                        Text(reading.value).font(.system(.title, design: .rounded).weight(.semibold))
                        Text(reading.unit).font(.callout).foregroundColor(stage.inkSecondary)
                    }
                    if !reading.pill.isEmpty {
                        Text(reading.pill).font(.callout)
                            .foregroundColor(activeAlert.isAlert ? stage.danger : stage.inkSecondary)
                    }
                    if !reading.tag.isEmpty && reading.tag != "实时" {
                        Text(reading.tag).font(.caption).foregroundColor(stage.inkTertiary)
                    }
                    sparkline.frame(height: 64)
                }
                .monospacedDigit()
                .padding(16)
            } else {
                gridCard
            }
        }
        .onChange(of: dragScrub?.index) { next in
            if next != nil { DinggaoStatHaptics.stepSelection() }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(title)
        .accessibilityValue(accessibilitySummary)
        .modifier(PanelHistoryAccessibility(sampleCount: primaryHistory.count, offset: $a11yScrubOffset))
    }

    private var gridCard: some View {
        GeometryReader { geo in
            let w = geo.size.width
            let h = geo.size.height
            let hPad: CGFloat = w >= 200 ? 16 : 12
            let topPad: CGFloat = h >= 130 ? 16 : 12
            let bottomPad: CGFloat = h >= 130 ? 12 : 8
            let heroSize = min(32, max(20, h * 0.165))
            let unitSize = min(14, max(12, heroSize * 0.44))
            let readout = displayedReadout
            let isAlertState = activeAlert.isAlert

            VStack(alignment: .leading, spacing: 0) {
                // Row 1: Quiet architectural header (Right side shows calm secondary reading or alert crimson badge)
                HStack(spacing: 6) {
                    HStack(spacing: 4) {
                        if let sym = activeAlert.symbolName {
                            Image(systemName: sym)
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundColor(stage.danger)
                        }
                        Text(title)
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundColor(isAlertState ? stage.danger : stage.inkSecondary)
                            .lineLimit(1)
                    }

                    Spacer(minLength: 4)

                    if isScrubbing, !readout.tag.isEmpty {
                        Text(readout.tag)
                            .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                            .monospacedDigit()
                            .foregroundColor(stage.accentPillForeground)
                            .lineLimit(1)
                            .fixedSize(horizontal: true, vertical: false)
                    } else if isAlertState && !readout.pill.isEmpty {
                        Text(readout.pill)
                            .font(.system(size: 11, weight: .semibold, design: .monospaced))
                            .monospacedDigit()
                            .foregroundColor(stage.danger)
                            .lineLimit(1)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 2)
                            .background(
                                Capsule(style: .continuous)
                                    .fill(stage.danger.opacity(stage.isDark ? 0.14 : 0.095))
                            )
                            .overlay(
                                Capsule(style: .continuous)
                                    .strokeBorder(stage.danger.opacity(stage.isDark ? 0.34 : 0.24), lineWidth: 0.75)
                            )
                            .fixedSize(horizontal: true, vertical: false)
                    } else {
                        let metaText: String = {
                            if !readout.pill.isEmpty && !readout.tag.isEmpty && readout.tag != "实时" {
                                return "\(readout.pill) · \(readout.tag)"
                            }
                            if !readout.pill.isEmpty { return readout.pill }
                            return readout.tag == "实时" ? "" : readout.tag
                        }()
                        if !metaText.isEmpty {
                            Text(metaText)
                                .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                                .monospacedDigit()
                                .foregroundColor(stage.inkTertiary)
                                .lineLimit(1)
                                .minimumScaleFactor(0.8)
                        }
                    }
                }
                .padding(.bottom, 6)

                // Row 2: Clean Hero tabular numeral
                HStack(alignment: .firstTextBaseline, spacing: 4) {
                    Text(readout.value)
                        .font(.system(size: heroSize, weight: .semibold, design: .rounded))
                        .monospacedDigit()
                        .foregroundColor(stage.inkPrimary)
                        .lineLimit(1)
                        .minimumScaleFactor(0.62)

                    if !readout.unit.isEmpty {
                        Text(readout.unit)
                            .font(.system(size: unitSize, weight: .medium))
                            .foregroundColor(stage.inkSecondary)
                            .lineLimit(1)
                            .minimumScaleFactor(0.75)
                    }

                    Spacer(minLength: 4)

                    if isScrubbing && !readout.pill.isEmpty {
                        Text(readout.pill)
                            .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                            .monospacedDigit()
                            .foregroundColor(isAlertState ? stage.danger : stage.inkSecondary)
                            .lineLimit(1)
                    }
                }
                .padding(.bottom, 8)

                sparkline
                    .frame(minHeight: min(44, max(20, h * 0.28)), maxHeight: .infinity)
            }
            .padding(.horizontal, hPad)
            .padding(.top, topPad)
            .padding(.bottom, bottomPad)
            .overlay(
                RoundedRectangle(cornerRadius: 20, style: .continuous)
                    .strokeBorder(
                        isAlertState ? stage.danger.opacity(stage.isDark ? 0.34 : 0.28) : Color.clear,
                        lineWidth: 1.0
                    )
                    .allowsHitTesting(false)
            )
        }
    }

    private var sparkline: some View {
        let isAlertState = activeAlert.isAlert
        return GeometryReader { chartGeo in
            let chartW = max(1, chartGeo.size.width)
            let leftPad: CGFloat = 4
            let rightPad: CGFloat = 7
            let plotW = max(1, chartW - leftPad - rightPad)

            DinggaoSparklineCanvasRepresentable(
                primaryValues: primaryHistory,
                secondaryValues: secondaryHistory,
                ceiling: ceiling,
                historyCapacity: historyCapacity,
                scrubX: activeIndex != nil ? dragScrub?.rawX : nil,
                scrubIndex: activeIndex,
                isAlert: isAlertState,
                stage: stage,
                reduceMotion: reduceMotion
            )
            .contentShape(Rectangle())
            .panelProbe(
                grid: $gridProbe, scrolling: $scrollingProbe, scrollable: readingWidth != nil,
                left: leftPad, width: plotW, count: primaryHistory.count, capacity: historyCapacity
            )
            .reservesPanelDrag()
        }
    }

    private var accessibilitySummary: String {
        let r = displayedReadout
        let network = primaryKey == "down" && secondaryKey == "up"
        var parts = [(network ? "下载 " : "") + "\(r.value)\(r.unit)"]
        if !r.pill.isEmpty {
            parts.append(network ? r.pill.replacingOccurrences(of: "↑", with: "上传") : r.pill)
        }
        if let index = activeIndex, index < primaryHistory.count - 1 {
            parts.append("\(primaryHistory.count - 1 - index) 秒前")
        } else if !r.tag.isEmpty {
            parts.append(network && r.tag != "实时" ? "延迟 " + r.tag : r.tag)
        }
        switch activeAlert {
        case .normal: break
        case .highLoad: parts.append("高负载告警")
        case .highTemp: parts.append("高温告警")
        case .critical: parts.append("高负载与高温告警")
        }
        return parts.joined(separator: "，")
    }

    private static func compactNumber(_ value: Double) -> String {
        String(format: "%.1f", value).replacingOccurrences(of: ".0", with: "", options: .anchored.union(.backwards))
    }

    private static func splitRate(_ bytesPerSecond: Double, bits: Bool) -> (String, String) {
        let rate = bits ? bytesPerSecond * 8 : bytesPerSecond
        let unit = bits ? "bps" : "B/s"
        if rate >= 1e9 { return (String(format: "%.1f", rate / 1e9), "G" + unit) }
        if rate >= 1e6 { return (String(format: rate >= 1e8 ? "%.0f" : "%.1f", rate / 1e6), "M" + unit) }
        if rate >= 1000 { return (String(format: "%.0f", floor(rate / 1000 + 0.5)), "K" + unit) }
        return (String(format: "%.0f", floor(rate + 0.5)), unit)
    }
}

private enum DinggaoStatHaptics {
    private static let feedback = UISelectionFeedbackGenerator()
    static func stepSelection() {
        feedback.selectionChanged()
    }
}

// MARK: - 60fps CoreGraphics Sparkline + Hardware-Composited #168 Live Pulse Beacon

private struct DinggaoSparklineCanvasRepresentable: UIViewRepresentable {
    let primaryValues: [Double]
    let secondaryValues: [Double]
    let ceiling: Double
    let historyCapacity: Int
    let scrubX: CGFloat?
    let scrubIndex: Int?
    let isAlert: Bool
    let stage: DinggaoStage
    let reduceMotion: Bool

    func makeUIView(context: Context) -> DinggaoSparklineCanvasView {
        DinggaoSparklineCanvasView()
    }

    func updateUIView(_ uiView: DinggaoSparklineCanvasView, context: Context) {
        uiView.apply(
            primaryValues: primaryValues,
            secondaryValues: secondaryValues,
            ceiling: ceiling,
            historyCapacity: historyCapacity,
            scrubX: scrubX,
            scrubIndex: scrubIndex,
            isAlert: isAlert,
            stage: stage,
            reduceMotion: reduceMotion
        )
    }

    static func dismantleUIView(_ uiView: DinggaoSparklineCanvasView, coordinator: ()) {
        uiView.stopDisplayLink()
    }
}

/// Hybrid CoreGraphics (`CADisplayLink` only while scrubbing/rebounding) + CoreAnimation (`CAShapeLayer`
/// for 60fps hardware-composited `#168` live beacon at ~0% idle CPU on iPad mini 4).
final class DinggaoSparklineCanvasView: UIView {
    private var primaryValues: [Double] = []
    private var secondaryValues: [Double] = []
    private var ceiling: Double = 100
    private var historyCapacity: Int = 90
    private var targetScrubX: CGFloat?
    private var scrubIndex: Int?
    private var isAlert: Bool = false
    private var stage = DinggaoStage.resolve(themeName: "default", systemScheme: .dark)
    private var reduceMotion: Bool = false

    // Animated scrub time-knife state (60fps exponential damping)
    private var animatedCursorX: CGFloat = 0
    private var knifeMix: CGFloat = 0
    private var hasCursorPosition = false

    // Cached Fritsch-Carlson spline geometry (rebuilt ONLY on data or bounds change)
    private var cachedBounds: CGRect = .zero
    private var primarySegments: [DinggaoCubicSegment] = []
    private var primaryStrokePath: CGPath?
    private var primaryAreaPath: CGPath?
    private var secondaryStrokePath: CGPath?
    private var liveEndPoint: CGPoint?
    private var lastCacheKey: Int = 0

    // Hardware-composited #168 live pulsing endpoint beacon (0% idle CPU on iPad mini 4)
    private let pulseRingLayer = CAShapeLayer()
    private let liveCoreLayer = CAShapeLayer()
    private var pulseAnimating = false

    private var displayLink: CADisplayLink?
    private var lastTimestamp: CFTimeInterval = 0

    private let leftPad: CGFloat = 4
    private let rightPad: CGFloat = 7
    private let topPad: CGFloat = 8
    private let bottomPad: CGFloat = 9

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
        let ringRect = CGRect(x: -5, y: -5, width: 10, height: 10)
        pulseRingLayer.path = UIBezierPath(ovalIn: ringRect).cgPath
        pulseRingLayer.bounds = ringRect
        pulseRingLayer.fillColor = UIColor.clear.cgColor
        pulseRingLayer.lineWidth = 1.35
        pulseRingLayer.opacity = 0
        layer.addSublayer(pulseRingLayer)

        let coreRect = CGRect(x: -3.2, y: -3.2, width: 6.4, height: 6.4)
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
            updatePulseLayers()
            updateDisplayLinkState()
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if bounds != cachedBounds {
            rebuildSplineCache()
            updatePulseLayers()
            setNeedsDisplay()
        }
    }

    func apply(
        primaryValues: [Double],
        secondaryValues: [Double],
        ceiling: Double,
        historyCapacity: Int,
        scrubX: CGFloat?,
        scrubIndex: Int?,
        isAlert: Bool,
        stage: DinggaoStage,
        reduceMotion: Bool
    ) {
        let dataChanged = primaryValues != self.primaryValues
            || secondaryValues != self.secondaryValues
            || ceiling != self.ceiling
            || historyCapacity != self.historyCapacity
        let styleChanged = isAlert != self.isAlert || stage != self.stage || reduceMotion != self.reduceMotion
        let scrubChanged = scrubX != self.targetScrubX || scrubIndex != self.scrubIndex

        self.primaryValues = primaryValues
        self.secondaryValues = secondaryValues
        self.ceiling = ceiling
        self.historyCapacity = historyCapacity
        self.targetScrubX = scrubX
        self.scrubIndex = scrubIndex
        self.isAlert = isAlert
        self.stage = stage
        self.reduceMotion = reduceMotion

        if dataChanged || bounds != cachedBounds {
            rebuildSplineCache()
        }

        if let desiredX = resolvedTargetCursorX() {
            if !hasCursorPosition || reduceMotion {
                animatedCursorX = desiredX
                hasCursorPosition = true
            }
            if reduceMotion {
                knifeMix = 1.0
            }
        } else if reduceMotion {
            knifeMix = 0.0
        }

        if dataChanged || styleChanged || scrubChanged {
            updatePulseLayers()
            updateDisplayLinkState()
            setNeedsDisplay()
        }
    }

    private func resolvedTargetCursorX() -> CGFloat? {
        guard bounds.width > leftPad + rightPad else { return nil }
        if let rawX = targetScrubX {
            let minX = primarySegments.first.map { CGFloat($0.p0.x) } ?? leftPad
            let maxX = primarySegments.last.map { CGFloat($0.p1.x) } ?? (bounds.width - rightPad)
            return min(maxX, max(minX, rawX))
        }
        if let idx = scrubIndex, primaryValues.indices.contains(idx) {
            let plotW = max(1, bounds.width - leftPad - rightPad)
            let slots = max(primaryValues.count, historyCapacity)
            let step = plotW / CGFloat(max(1, slots - 1))
            let startX = leftPad + plotW - CGFloat(primaryValues.count - 1) * step
            return startX + CGFloat(idx) * step
        }
        return nil
    }

    private var needsAnimationFrames: Bool {
        guard !reduceMotion else { return false }
        let targetMix: CGFloat = (targetScrubX != nil || scrubIndex != nil) ? 1.0 : 0.0
        if abs(knifeMix - targetMix) > 0.004 { return true }
        if let desiredX = resolvedTargetCursorX(), abs(animatedCursorX - desiredX) > 0.25 { return true }
        return false
    }

    private func updateDisplayLinkState() {
        guard window != nil, needsAnimationFrames else {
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
        let dt: CGFloat
        if lastTimestamp == 0 {
            dt = 1.0 / 60.0
        } else {
            dt = CGFloat(min(1.0 / 30.0, max(1.0 / 120.0, now - lastTimestamp)))
        }
        lastTimestamp = now

        let active = (targetScrubX != nil || scrubIndex != nil)
        let targetMix: CGFloat = active ? 1.0 : 0.0
        knifeMix += (targetMix - knifeMix) * (1.0 - exp(-dt * (active ? 22.0 : 16.0)))
        if abs(knifeMix - targetMix) < 0.004 { knifeMix = targetMix }

        if let desiredX = resolvedTargetCursorX() {
            animatedCursorX += (desiredX - animatedCursorX) * (1.0 - exp(-dt * 30.0))
            if abs(animatedCursorX - desiredX) < 0.25 { animatedCursorX = desiredX }
        } else if let endPt = liveEndPoint {
            // Glide crosshair back toward live endpoint while fading out
            animatedCursorX += (endPt.x - animatedCursorX) * (1.0 - exp(-dt * 14.0))
        }

        updatePulseLayers()
        setNeedsDisplay()

        if !needsAnimationFrames {
            stopDisplayLink()
        }
    }

    // MARK: - Cached Monotone Cubic Spline Builder

    private func plotRect() -> CGRect {
        let w = max(1, bounds.width - leftPad - rightPad)
        let h = max(1, bounds.height - topPad - bottomPad)
        return CGRect(x: leftPad, y: topPad, width: w, height: h)
    }

    private func rebuildSplineCache() {
        cachedBounds = bounds
        primarySegments = []
        primaryStrokePath = nil
        primaryAreaPath = nil
        secondaryStrokePath = nil
        liveEndPoint = nil

        guard bounds.width > leftPad + rightPad + 4, bounds.height > topPad + bottomPad + 4 else { return }
        let rect = plotRect()
        let effectiveCeiling = max(
            1.0,
            ceiling,
            primaryValues.max() ?? 0,
            secondaryValues.max() ?? 0
        )

        func mapPoints(_ values: [Double]) -> [DinggaoPoint] {
            guard !values.isEmpty else { return [] }
            let slots = max(values.count, historyCapacity)
            let step = Double(rect.width) / Double(max(1, slots - 1))
            let startX = Double(rect.maxX) - Double(values.count - 1) * step
            var pts: [DinggaoPoint] = []
            pts.reserveCapacity(values.count)
            for (i, v) in values.enumerated() {
                let norm = min(1.0, max(0.0, v / effectiveCeiling))
                let x = startX + Double(i) * step
                let y = Double(rect.maxY) - norm * Double(rect.height)
                pts.append(DinggaoPoint(x: x, y: y))
            }
            return pts
        }

        let pPts = mapPoints(primaryValues)
        if let last = pPts.last {
            liveEndPoint = CGPoint(x: last.x, y: last.y)
        }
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
                area.addLine(to: CGPoint(x: pPts.last!.x, y: Double(rect.maxY)))
                area.addLine(to: CGPoint(x: pPts.first!.x, y: Double(rect.maxY)))
                area.closeSubpath()
                primaryAreaPath = area
            }
        }

        let sPts = mapPoints(secondaryValues)
        if sPts.count >= 2 {
            let segs = DinggaoSparklineMath.monotoneCubicSegments(points: sPts)
            let stroke = CGMutablePath()
            stroke.move(to: CGPoint(x: segs[0].p0.x, y: segs[0].p0.y))
            for seg in segs {
                stroke.addCurve(
                    to: CGPoint(x: seg.p1.x, y: seg.p1.y),
                    control1: CGPoint(x: seg.c1.x, y: seg.c1.y),
                    control2: CGPoint(x: seg.c2.x, y: seg.c2.y)
                )
            }
            secondaryStrokePath = stroke
        }
    }

    // MARK: - #168 Live Endpoint Beacon (CoreAnimation GPU-Composited)

    private func updatePulseLayers() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)

        let accent = isAlert ? stage.uiDanger : stage.uiFocalAccent
        let collar = stage.isDark ? stage.uiSurface : UIColor.white
        let liveVisibility = Float(max(0, 1.0 - knifeMix * 1.4))

        if let end = liveEndPoint, window != nil {
            liveCoreLayer.position = end
            liveCoreLayer.fillColor = accent.cgColor
            liveCoreLayer.strokeColor = collar.cgColor
            liveCoreLayer.opacity = liveVisibility

            pulseRingLayer.position = end
            pulseRingLayer.strokeColor = accent.withAlphaComponent(stage.isDark ? 0.85 : 0.72).cgColor
            // Reserve #168 pulse animation strictly for alert states (>= 90% load or >= 90°C)
            if isAlert && !reduceMotion && liveVisibility > 0.15 {
                pulseRingLayer.opacity = liveVisibility
                if !pulseAnimating {
                    startPulseAnimation()
                }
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
        scale.toValue = 2.45

        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = stage.isDark ? 0.65 : 0.52
        fade.toValue = 0.0

        let group = CAAnimationGroup()
        group.animations = [scale, fade]
        group.duration = 2.15
        group.repeatCount = .infinity
        group.timingFunction = CAMediaTimingFunction(name: .easeOut)
        group.isRemovedOnCompletion = false
        pulseRingLayer.add(group, forKey: "dinggaoLivePulse")
    }

    private func stopPulseAnimation() {
        guard pulseAnimating else { return }
        pulseAnimating = false
        pulseRingLayer.removeAnimation(forKey: "dinggaoLivePulse")
    }

    // MARK: - CoreGraphics Optical Render

    override func draw(_ rect: CGRect) {
        guard let cg = UIGraphicsGetCurrentContext() else { return }
        let plot = plotRect()
        let scale = window?.screen.scale ?? UIScreen.main.scale
        let pixel = 1.0 / max(1.0, scale)

        // 1. Subtle architectural 3-line horizontal reference guides (#231)
        let guideColor = stage.isDark
            ? UIColor.white.withAlphaComponent(stage.increasedContrast ? 0.14 : 0.065)
            : UIColor(panelHex: "0F172A").withAlphaComponent(stage.increasedContrast ? 0.14 : 0.06)
        cg.setStrokeColor(guideColor.cgColor)
        cg.setLineWidth(pixel)
        for frac in [CGFloat(0.0), 0.5, 1.0] {
            let y = ((plot.minY + plot.height * frac) * scale).rounded() / scale + pixel * 0.5
            cg.move(to: CGPoint(x: plot.minX, y: y))
            cg.addLine(to: CGPoint(x: plot.maxX, y: y))
        }
        cg.strokePath()

        // 2. Secondary dashed series (e.g. NET Upload ↑) — distinct by dash + weight, never color alone
        if let secPath = secondaryStrokePath {
            cg.saveGState()
            let secColor = stage.isDark
                ? UIColor(panelHex: "94A3B8").withAlphaComponent(stage.increasedContrast ? 0.78 : 0.54)
                : UIColor(panelHex: "64748B").withAlphaComponent(stage.increasedContrast ? 0.78 : 0.56)
            cg.addPath(secPath)
            cg.setStrokeColor(secColor.cgColor)
            cg.setLineWidth(1.25)
            cg.setLineCap(.round)
            cg.setLineJoin(.round)
            cg.setLineDash(phase: 0, lengths: [3.2, 3.0])
            cg.strokePath()
            cg.restoreGState()
        }

        // 3. Primary Fritsch-Carlson Monotone Cubic Spline + Dual-Zone Optical Time-Knife (#231)
        guard let strokePath = primaryStrokePath, let areaPath = primaryAreaPath else { return }
        let accent = isAlert ? stage.uiDanger : stage.uiFocalAccent
        let washAccent = isAlert
            ? stage.uiDanger
            : (stage.isDark ? stage.uiFocalAccent : UIColor(panelHex: "38BDF8"))
        let space = CGColorSpaceCreateDeviceRGB()

        func drawFilledSpline(clippedTo clipRect: CGRect, vibrant: Bool) {
            cg.saveGState()
            cg.clip(to: clipRect)

            if vibrant {
                let topAlpha: CGFloat = stage.isDark ? 0.24 : 0.17
                let midAlpha: CGFloat = stage.isDark ? 0.08 : 0.05
                if let grad = CGGradient(
                    colorsSpace: space,
                    colors: [
                        washAccent.withAlphaComponent(topAlpha).cgColor,
                        washAccent.withAlphaComponent(midAlpha).cgColor,
                        washAccent.withAlphaComponent(0.0).cgColor,
                    ] as CFArray,
                    locations: [0.0, 0.55, 1.0]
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
            }

            let strokeColor: UIColor
            if vibrant {
                strokeColor = accent
            } else {
                // Cool subdued architectural graphite-lavender for untraveled right segment (#231)
                let muted = stage.isDark
                    ? UIColor(panelHex: "64748B").withAlphaComponent(stage.increasedContrast ? 0.56 : 0.40)
                    : UIColor(panelHex: "94A3B8").withAlphaComponent(stage.increasedContrast ? 0.58 : 0.44)
                strokeColor = blendColor(accent, muted, t: knifeMix)
            }

            cg.addPath(strokePath)
            cg.setStrokeColor(strokeColor.cgColor)
            cg.setLineWidth(vibrant ? 2.05 : 1.75)
            cg.setLineCap(.round)
            cg.setLineJoin(.round)
            cg.strokePath()
            cg.restoreGState()
        }

        if knifeMix > 0.005 {
            let splitX = animatedCursorX
            let leftRect = CGRect(x: 0, y: 0, width: max(0, splitX), height: bounds.height)
            let rightRect = CGRect(x: splitX, y: 0, width: max(0, bounds.width - splitX), height: bounds.height)
            drawFilledSpline(clippedTo: leftRect, vibrant: true)
            drawFilledSpline(clippedTo: rightRect, vibrant: false)

            // 4. Vertical dashed magnetic crosshair + baseline anchor dot (#231)
            cg.saveGState()
            let lineX = (splitX * scale).rounded() / scale + pixel * 0.5
            let crosshairColor = (stage.isDark ? UIColor.white : UIColor(panelHex: "64748B"))
                .withAlphaComponent((stage.isDark ? 0.28 : 0.42) * knifeMix)
            cg.setStrokeColor(crosshairColor.cgColor)
            cg.setLineWidth(1.0)
            cg.setLineDash(phase: 0, lengths: [3.0, 3.0])
            cg.move(to: CGPoint(x: lineX, y: plot.minY))
            cg.addLine(to: CGPoint(x: lineX, y: plot.maxY))
            cg.strokePath()
            cg.restoreGState()

            // Crisp baseline anchor dot at (splitX, plot.maxY)
            let baseDotR: CGFloat = 2.2 * knifeMix
            let baseDotColor = (isAlert ? stage.uiDanger : UIColor(panelHex: "38BDF8"))
                .withAlphaComponent(knifeMix)
            cg.setFillColor(baseDotColor.cgColor)
            cg.fillEllipse(in: CGRect(
                x: splitX - baseDotR, y: plot.maxY - baseDotR,
                width: baseDotR * 2, height: baseDotR * 2
            ))

            // 5. Concentric optical intersection orb riding exact spline Y (#231)
            if let evalY = DinggaoSparklineMath.evaluateY(atX: Double(splitX), in: primarySegments) {
                let orbPt = CGPoint(x: splitX, y: CGFloat(evalY))

                // Soft radial sapphire glow halo
                if let halo = CGGradient(
                    colorsSpace: space,
                    colors: [
                        accent.withAlphaComponent(0.32 * knifeMix).cgColor,
                        accent.withAlphaComponent(0.0).cgColor,
                    ] as CFArray,
                    locations: [0.0, 1.0]
                ) {
                    cg.drawRadialGradient(
                        halo,
                        startCenter: orbPt, startRadius: 1,
                        endCenter: orbPt, endRadius: 12.5 * knifeMix,
                        options: []
                    )
                }

                // Crisp collar ring
                let collarR: CGFloat = 4.6
                let collarColor = (stage.isDark ? stage.uiSurface : UIColor.white).withAlphaComponent(knifeMix)
                cg.setFillColor(collarColor.cgColor)
                cg.fillEllipse(in: CGRect(
                    x: orbPt.x - collarR, y: orbPt.y - collarR,
                    width: collarR * 2, height: collarR * 2
                ))

                // Solid glowing core
                let coreR: CGFloat = 2.85
                cg.setFillColor(accent.withAlphaComponent(knifeMix).cgColor)
                cg.fillEllipse(in: CGRect(
                    x: orbPt.x - coreR, y: orbPt.y - coreR,
                    width: coreR * 2, height: coreR * 2
                ))
            }
        } else {
            drawFilledSpline(clippedTo: bounds, vibrant: true)
        }
    }

    private func blendColor(_ a: UIColor, _ b: UIColor, t: CGFloat) -> UIColor {
        let k = min(1, max(0, t))
        var r1: CGFloat = 0, g1: CGFloat = 0, b1: CGFloat = 0, a1: CGFloat = 0
        var r2: CGFloat = 0, g2: CGFloat = 0, b2: CGFloat = 0, a2: CGFloat = 0
        a.getRed(&r1, green: &g1, blue: &b1, alpha: &a1)
        b.getRed(&r2, green: &g2, blue: &b2, alpha: &a2)
        return UIColor(
            red: r1 + (r2 - r1) * k,
            green: g1 + (g2 - g1) * k,
            blue: b1 + (b2 - b1) * k,
            alpha: a1 + (a2 - a1) * k
        )
    }
}
