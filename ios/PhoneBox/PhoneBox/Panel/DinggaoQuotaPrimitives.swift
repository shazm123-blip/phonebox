import PhoneBoxKit
import QuartzCore
import SwiftUI
import UIKit

// MARK: - Quota Semantic Palette Bridge (Strict Dinggao Sole Accent + Calibrated WCAG AA Alerts)

extension DinggaoQuotaSeverity {
    func tintColor(in stage: DinggaoStage) -> Color {
        switch self {
        case .normal: return stage.focalAccent
        case .warning:
            if stage.isDark {
                return Color(panelHex: stage.increasedContrast ? "FDE68A" : "FBBF24")
            }
            return Color(panelHex: stage.increasedContrast ? "78350F" : "92400E")
        case .critical: return stage.danger
        }
    }

    func uiTintColor(in stage: DinggaoStage) -> UIColor {
        switch self {
        case .normal: return stage.uiFocalAccent
        case .warning:
            if stage.isDark {
                return UIColor(panelHex: stage.increasedContrast ? "FDE68A" : "FBBF24")
            }
            return UIColor(panelHex: stage.increasedContrast ? "78350F" : "92400E")
        case .critical: return stage.uiDanger
        }
    }

    func arcGradientColors(in stage: DinggaoStage) -> (start: UIColor, mid: UIColor, tip: UIColor) {
        switch self {
        case .normal:
            if stage.isDark {
                return (UIColor(panelHex: "2563EB"), UIColor(panelHex: "38BDF8"), UIColor(panelHex: "E0F2FE"))
            }
            return (UIColor(panelHex: "1D4ED8"), UIColor(panelHex: "2563EB"), UIColor(panelHex: "38BDF8"))
        case .warning:
            if stage.isDark {
                return (UIColor(panelHex: "D97706"), UIColor(panelHex: "F59E0B"), UIColor(panelHex: "FEF3C7"))
            }
            return (UIColor(panelHex: "92400E"), UIColor(panelHex: "B45309"), UIColor(panelHex: "F59E0B"))
        case .critical:
            if stage.isDark {
                return (UIColor(panelHex: "B91C1C"), UIColor(panelHex: "EF4444"), UIColor(panelHex: "FEE2E2"))
            }
            return (UIColor(panelHex: "991B1B"), UIColor(panelHex: "DC2626"), UIColor(panelHex: "F87171"))
        }
    }
}

// MARK: - Provider Vector Brand Emblem (Strict Monochrome SF Symbols — Zero Color Emoji)

enum DinggaoProviderEmblem {
    static func systemSymbol(for rawID: String) -> String {
        let base = String(rawID.prefix { $0 != "@" }).lowercased()
        switch base {
        case "codex": return "circle.inset.filled"
        case "antigravity": return "sparkle"
        case "claude": return "asterisk"
        case "commandcode": return "command"
        case "cursor": return "rhombus.fill"
        case "grok": return "staroflife.fill"
        case "ollama": return "circle.circle"
        case "zai": return "diamond"
        case "minimax": return "diamond.fill"
        case "cline": return "hexagon"
        case "vibe": return "waveform.path"
        default: return "circle.fill"
        }
    }
}

// MARK: - Mode 1 (1–3 Limits): #84 Readiness Score Arc × #04 Precision Damped Dial

/// 270° open-notch precision optical radial gauge (`#84` + `#04`) with 48 radial graduation ticks,
/// multi-stop cobalt→ice-blue luminous arc, incandescent tip bead, outer time-elapsed pace needle,
/// and centered tabular readout + bottom-notch status capsule.
struct DinggaoQuotaArcDial: View {
    let label: String
    let percent: Double?
    let elapsedFraction: Double?
    let severity: DinggaoQuotaSeverity
    let statusText: String
    let resetLine: String
    let secondaryHint: String?
    let showDetails: Bool

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let clampedPct = min(100, max(0, percent ?? 0))
        let pillTint = severity.tintColor(in: stage)
        let isAlert = severity != .normal

        GeometryReader { outer in
            let canShowDetails = showDetails && outer.size.height >= 108
            let footerReserve: CGFloat = canShowDetails ? 38 : 0
            let availDialH = max(24, outer.size.height - footerReserve)
            let d = max(24, min(outer.size.width, availDialH))
            let heroSize = min(44, max(16, d * 0.235))
            let unitSize = min(18, max(11, heroSize * 0.42))
            let titleSize = min(13, max(11, d * 0.068))

            VStack(spacing: 0) {
                Spacer(minLength: 0)

                ZStack {
                    DinggaoQuotaArcRepresentable(
                        targetFraction: clampedPct / 100.0,
                        elapsedFraction: elapsedFraction,
                        severity: severity,
                        stage: stage,
                        reduceMotion: reduceMotion
                    )
                    .frame(width: d, height: d)

                    // Centered label + bold tabular readout (sentence case, >= 11pt, zero negative tracking on small digits)
                    VStack(spacing: 2) {
                        HStack(spacing: 3) {
                            if d < 115, let sym = severity.symbolName {
                                Image(systemName: sym)
                                    .font(.system(size: max(11, titleSize), weight: .semibold))
                                    .foregroundColor(pillTint)
                            }
                            Text(label)
                                .font(.system(size: titleSize, weight: .semibold))
                                .foregroundColor(d < 115 && isAlert ? pillTint : stage.inkSecondary)
                                .lineLimit(1)
                                .minimumScaleFactor(0.8)
                        }

                        HStack(alignment: .firstTextBaseline, spacing: 2) {
                            Text(percent == nil ? "—" : Self.formatPercent(clampedPct))
                                .font(.system(size: heroSize, weight: .semibold, design: .rounded))
                                .monospacedDigit()
                                .foregroundColor(stage.inkPrimary)
                            if percent != nil {
                                Text("%")
                                    .font(.system(size: unitSize, weight: .medium))
                                    .foregroundColor(stage.inkSecondary)
                            }
                        }
                        .lineLimit(1)
                        .minimumScaleFactor(0.68)
                    }
                    .offset(y: -d * 0.03)

                    // Bottom-notch status readout: quiet label when normal, alert badge only when warning/critical
                    if d >= 115 && !statusText.isEmpty {
                        Group {
                            if isAlert {
                                HStack(spacing: 4) {
                                    if let sym = severity.symbolName {
                                        Image(systemName: sym)
                                            .font(.system(size: 11, weight: .semibold))
                                            .foregroundColor(pillTint)
                                    }
                                    Text(statusText)
                                        .font(.system(size: 11, weight: .semibold))
                                        .foregroundColor(pillTint)
                                        .lineLimit(1)
                                        .minimumScaleFactor(0.8)
                                }
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(
                                    Capsule(style: .continuous)
                                        .fill(pillTint.opacity(stage.isDark ? 0.16 : 0.10))
                                )
                                .overlay(
                                    Capsule(style: .continuous)
                                        .strokeBorder(pillTint.opacity(stage.isDark ? 0.40 : 0.28), lineWidth: 0.8)
                                )
                            } else {
                                Text(statusText)
                                    .font(.system(size: 11, weight: .medium))
                                    .foregroundColor(stage.inkTertiary)
                                    .lineLimit(1)
                                    .minimumScaleFactor(0.8)
                            }
                        }
                        .frame(maxWidth: d * 0.84)
                        .offset(y: d * 0.355)
                    }
                }
                .frame(width: d, height: d)

                if canShowDetails {
                    VStack(spacing: 2) {
                        if !resetLine.isEmpty {
                            Text(resetLine)
                                .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                                .monospacedDigit()
                                .foregroundColor(stage.inkSecondary)
                                .lineLimit(1)
                                .minimumScaleFactor(0.75)
                        }
                        if let hint = secondaryHint, !hint.isEmpty {
                            Text(hint)
                                .font(.system(size: 11, weight: .medium))
                                .monospacedDigit()
                                .foregroundColor(stage.inkTertiary)
                                .lineLimit(1)
                                .minimumScaleFactor(0.75)
                        }
                    }
                    .frame(height: 32, alignment: .top)
                    .padding(.top, 6)
                }

                Spacer(minLength: 0)
            }
            .frame(width: outer.size.width, height: outer.size.height)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(label)
        .accessibilityValue(accessibilitySummary(clampedPct))
    }

    private func accessibilitySummary(_ pct: Double) -> String {
        var parts: [String] = [percent == nil ? "无数据" : "已用 \(Self.formatPercent(pct))%"]
        if !statusText.isEmpty { parts.append(statusText) }
        if !resetLine.isEmpty { parts.append("重置 \(resetLine)") }
        return parts.joined(separator: "，")
    }

    private static func formatPercent(_ pct: Double) -> String {
        pct < 10 && abs(pct - pct.rounded()) >= 0.05
            ? String(format: "%.1f", pct)
            : String(format: "%.0f", pct)
    }
}

private struct DinggaoQuotaArcRepresentable: UIViewRepresentable {
    let targetFraction: Double
    let elapsedFraction: Double?
    let severity: DinggaoQuotaSeverity
    let stage: DinggaoStage
    let reduceMotion: Bool

    func makeUIView(context: Context) -> DinggaoQuotaArcCanvasView {
        DinggaoQuotaArcCanvasView()
    }

    func updateUIView(_ uiView: DinggaoQuotaArcCanvasView, context: Context) {
        uiView.apply(
            targetFraction: CGFloat(min(1, max(0, targetFraction))),
            elapsedFraction: elapsedFraction.map { CGFloat(min(1, max(0, $0))) },
            severity: severity,
            stage: stage,
            reduceMotion: reduceMotion
        )
    }

    static func dismantleUIView(_ uiView: DinggaoQuotaArcCanvasView, coordinator: ()) {
        uiView.stopDisplayLink()
    }
}

/// 60fps `CADisplayLink` damped 270° radial arc gauge (`#84` × `#04`).
/// Auto-pauses immediately once sweep settles for 0% idle CPU on iPad mini 4.
final class DinggaoQuotaArcCanvasView: UIView {
    private var currentFraction: CGFloat = 0
    private var targetFraction: CGFloat = 0
    private var elapsedFraction: CGFloat?
    private var severity: DinggaoQuotaSeverity = .normal
    private var stage = DinggaoStage.resolve(themeName: "default", systemScheme: .dark)
    private var reduceMotion = false
    private var hasInitialized = false

    private var displayLink: CADisplayLink?
    private var lastTimestamp: CFTimeInterval = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
        contentMode = .redraw
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    deinit {
        displayLink?.invalidate()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            stopDisplayLink()
        } else {
            updateDisplayLinkState()
        }
    }

    func apply(
        targetFraction: CGFloat,
        elapsedFraction: CGFloat?,
        severity: DinggaoQuotaSeverity,
        stage: DinggaoStage,
        reduceMotion: Bool
    ) {
        let elapsedEqual: Bool = {
            switch (self.elapsedFraction, elapsedFraction) {
            case (nil, nil): return true
            case let (a?, b?): return abs(a - b) < 0.0005
            default: return false
            }
        }()
        if hasInitialized
            && abs(self.targetFraction - targetFraction) < 0.0005
            && elapsedEqual
            && self.severity == severity
            && self.stage == stage
            && self.reduceMotion == reduceMotion
        {
            return
        }

        self.targetFraction = targetFraction
        self.elapsedFraction = elapsedFraction
        self.severity = severity
        self.stage = stage
        self.reduceMotion = reduceMotion

        if !hasInitialized || reduceMotion {
            hasInitialized = true
            // Sweep gently from 0 on first mount unless Reduce Motion is on
            currentFraction = reduceMotion ? targetFraction : max(0, targetFraction - 0.14)
        }

        updateDisplayLinkState()
        setNeedsDisplay()
    }

    private var needsFrames: Bool {
        !reduceMotion && abs(currentFraction - targetFraction) > 0.0012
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
        let dt: CGFloat
        if lastTimestamp == 0 {
            dt = 1.0 / 60.0
        } else {
            dt = CGFloat(min(1.0 / 30.0, max(1.0 / 120.0, now - lastTimestamp)))
        }
        lastTimestamp = now

        currentFraction += (targetFraction - currentFraction) * (1.0 - exp(-dt * 11.5))
        if abs(currentFraction - targetFraction) <= 0.0012 {
            currentFraction = targetFraction
        }
        setNeedsDisplay()
        if !needsFrames {
            stopDisplayLink()
        }
    }

    override func draw(_ rect: CGRect) {
        guard let cg = UIGraphicsGetCurrentContext() else { return }
        let d = min(bounds.width, bounds.height)
        guard d > 24 else { return }

        let center = CGPoint(x: bounds.midX, y: bounds.midY)
        let startAngle: CGFloat = .pi * 0.75   // 135° (bottom-left)
        let totalSweep: CGFloat = .pi * 1.50   // 270° clockwise to 45° (bottom-right)
        let endAngle = startAngle + totalSweep

        let arcWidth = max(5.5, min(14.0, d * 0.068))
        let tickOuterR = d * 0.485
        let tickInnerMinorR = tickOuterR - max(3.5, d * 0.030)
        let tickInnerMajorR = tickOuterR - max(6.0, d * 0.048)
        let arcRadius = tickInnerMajorR - arcWidth * 0.85

        let accent = severity.uiTintColor(in: stage)

        // 1. 48-tick Precision Radial Graduation Ring batched into <= 4 CGPaths (#04 / #84)
        let tickCount = 48
        let inactiveTick = stage.isDark
            ? UIColor.white.withAlphaComponent(stage.increasedContrast ? 0.24 : 0.13)
            : UIColor(panelHex: "0F172A").withAlphaComponent(stage.increasedContrast ? 0.22 : 0.11)
        let activeTick = accent.withAlphaComponent(stage.isDark ? 0.68 : 0.50)

        let inactiveMinor = CGMutablePath()
        let inactiveMajor = CGMutablePath()
        let activeMinor = CGMutablePath()
        let activeMajor = CGMutablePath()
        for i in 0...tickCount {
            let t = CGFloat(i) / CGFloat(tickCount)
            let ang = startAngle + totalSweep * t
            let major = i % 8 == 0
            let r0 = major ? tickInnerMajorR : tickInnerMinorR
            let r1 = tickOuterR
            let isLit = currentFraction > 0.005 && t <= currentFraction
            let p0 = CGPoint(x: center.x + cos(ang) * r0, y: center.y + sin(ang) * r0)
            let p1 = CGPoint(x: center.x + cos(ang) * r1, y: center.y + sin(ang) * r1)
            let targetPath = isLit ? (major ? activeMajor : activeMinor) : (major ? inactiveMajor : inactiveMinor)
            targetPath.move(to: p0)
            targetPath.addLine(to: p1)
        }
        cg.setLineCap(.round)
        for (path, color, width) in [
            (inactiveMinor, inactiveTick, CGFloat(0.9)),
            (inactiveMajor, inactiveTick, CGFloat(1.45)),
            (activeMinor, activeTick, CGFloat(0.9)),
            (activeMajor, activeTick, CGFloat(1.45)),
        ] where !path.isEmpty {
            cg.setStrokeColor(color.cgColor)
            cg.setLineWidth(width)
            cg.addPath(path)
            cg.strokePath()
        }

        // 2. Recessed Obsidian / Porcelain Groove Track
        let trackColor = stage.isDark
            ? UIColor.white.withAlphaComponent(stage.increasedContrast ? 0.15 : 0.08)
            : UIColor(panelHex: "0F172A").withAlphaComponent(stage.increasedContrast ? 0.14 : 0.075)
        cg.setStrokeColor(trackColor.cgColor)
        cg.setLineWidth(arcWidth)
        cg.setLineCap(.round)
        cg.addArc(center: center, radius: arcRadius, startAngle: startAngle, endAngle: endAngle, clockwise: false)
        cg.strokePath()

        // 3. Clean Precision Active Sweep Arc (zero radial under-bloom or foggy tip halo)
        let frac = min(1.0, max(0.0, currentFraction))
        if frac > 0.003 {
            let sweepEnd = startAngle + totalSweep * frac
            cg.setStrokeColor(accent.cgColor)
            cg.setLineWidth(arcWidth)
            cg.setLineCap(.round)
            cg.addArc(center: center, radius: arcRadius, startAngle: startAngle, endAngle: sweepEnd, clockwise: false)
            cg.strokePath()
        }

        // 4. Precision Time-Elapsed Pace Cursor Pin (`elapsed`)
        if let elapsed = elapsedFraction {
            let eAng = startAngle + totalSweep * min(1, max(0, elapsed))
            let innerPinR = arcRadius - arcWidth * 0.78
            let outerPinR = arcRadius + arcWidth * 0.92
            let p0 = CGPoint(x: center.x + cos(eAng) * innerPinR, y: center.y + sin(eAng) * innerPinR)
            let p1 = CGPoint(x: center.x + cos(eAng) * outerPinR, y: center.y + sin(eAng) * outerPinR)

            // Contrast halo behind pin so it remains razor-legible even over bright filled arc
            let haloCol = (stage.isDark ? stage.uiSurface : UIColor.white).withAlphaComponent(0.85)
            cg.setStrokeColor(haloCol.cgColor)
            cg.setLineWidth(4.0)
            cg.setLineCap(.round)
            cg.move(to: p0)
            cg.addLine(to: p1)
            cg.strokePath()

            cg.setStrokeColor(stage.uiInkPrimary.cgColor)
            cg.setLineWidth(1.9)
            cg.move(to: p0)
            cg.addLine(to: p1)
            cg.strokePath()

            // Crisp outer diamond/dot anchor
            let dotR: CGFloat = 2.2
            let dotPt = CGPoint(
                x: center.x + cos(eAng) * (outerPinR + 2.5),
                y: center.y + sin(eAng) * (outerPinR + 2.5)
            )
            cg.setFillColor(stage.uiInkPrimary.cgColor)
            cg.fillEllipse(in: CGRect(x: dotPt.x - dotR, y: dotPt.y - dotR, width: dotR * 2, height: dotR * 2))
        }
    }
}

// MARK: - Mode 2 (≥ 4 Limits): Monthly Budget Cap Meter + SLA Response Timer Row

/// Horizontal precision 21-tick quota cap meter row for 4+ model limits (e.g. Antigravity).
/// Displays actual consumption bar + vertical time-elapsed pace marker needle + reset countdown.
struct DinggaoQuotaCapMeterRow: View {
    let label: String
    let percent: Double?
    let elapsedFraction: Double?
    let severity: DinggaoQuotaSeverity
    let statusText: String
    let resetLine: String

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @Environment(\.panelReadingWidth) private var readingWidth

    var body: some View {
        let clampedPct = min(100, max(0, percent ?? 0))
        let tint = severity.tintColor(in: stage)
        let isAlert = severity != .normal
        let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)

        VStack(alignment: .leading, spacing: 8) {
            // Top row: Limit name + alert-only badge + bold tabular percentage
            PanelRow(spacing: 8) {
                Text(label)
                    .panelFont(size: 13, weight: .semibold)
                    .foregroundColor(stage.inkPrimary)
                    .lineLimit(readingWidth == nil ? 1 : nil)

                if readingWidth == nil { Spacer(minLength: 4) }

                if isAlert && !statusText.isEmpty {
                    HStack(spacing: 4) {
                        if let sym = severity.symbolName {
                            Image(systemName: sym)
                                .panelFont(size: 11, weight: .semibold)
                                .foregroundColor(tint)
                        }
                        Text(statusText)
                            .panelFont(size: 11, weight: .semibold)
                            .foregroundColor(tint)
                            .lineLimit(readingWidth == nil ? 1 : nil)
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 2)
                    .background(
                        Capsule(style: .continuous)
                            .fill(tint.opacity(stage.isDark ? 0.16 : 0.10))
                    )
                    .overlay(
                        Capsule(style: .continuous)
                            .strokeBorder(tint.opacity(0.35), lineWidth: 0.75)
                    )
                }

                Text(percent == nil ? "—" : Self.formatPercent(clampedPct) + "%")
                    .panelFont(size: 14, weight: .semibold, design: .monospaced)
                    .monospacedDigit()
                    .foregroundColor(isAlert ? tint : stage.inkPrimary)
                    .frame(minWidth: 44, alignment: .trailing)
            }

            // Middle: 21-Tick Precision Cap Meter Bar + Vertical Time-Elapsed Pace Needle
            DinggaoQuotaCapBarRepresentable(
                targetFraction: clampedPct / 100.0,
                elapsedFraction: elapsedFraction,
                severity: severity,
                stage: stage,
                reduceMotion: reduceMotion
            )
            .frame(height: 16)

            // Bottom meta row: Reset schedule + remaining capacity
            PanelRow(spacing: 8) {
                let resetDisplay: String = {
                    if !isAlert && !statusText.isEmpty && !resetLine.isEmpty {
                        return "\(statusText) · \(resetLine)"
                    }
                    if !resetLine.isEmpty { return resetLine }
                    if !isAlert && !statusText.isEmpty { return statusText }
                    if let p = percent, p.isFinite, p > 0.1 { return "无固定重置时间" }
                    return "窗口未开始计时"
                }()
                Text(resetDisplay)
                    .panelFont(size: 11, weight: .medium, design: .monospaced)
                    .monospacedDigit()
                    .foregroundColor(stage.inkSecondary)
                    .lineLimit(readingWidth == nil ? 1 : nil)

                if readingWidth == nil { Spacer(minLength: 4) }

                if percent != nil {
                    Text(String(format: "剩余 %.0f%%", max(0, 100 - clampedPct)))
                        .panelFont(size: 11, weight: .medium, design: .monospaced)
                        .monospacedDigit()
                        .foregroundColor(stage.inkTertiary)
                        .lineLimit(readingWidth == nil ? 1 : nil)
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .background(shape.fill(stage.insetSurface))
        .overlay(shape.strokeBorder(isAlert ? tint.opacity(0.32) : stage.hairline, lineWidth: 0.8))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(label)
        .accessibilityValue(
            [
                percent == nil ? "无数据" : "已用 \(Self.formatPercent(clampedPct))%",
                statusText,
                resetLine.isEmpty ? "" : "重置 \(resetLine)",
            ]
            .filter { !$0.isEmpty }
            .joined(separator: "，")
        )
    }

    private static func formatPercent(_ pct: Double) -> String {
        pct < 10 && abs(pct - pct.rounded()) >= 0.05
            ? String(format: "%.1f", pct)
            : String(format: "%.0f", pct)
    }
}

struct DinggaoPrecisionCapBar: UIViewRepresentable {
    let targetFraction: Double
    let elapsedFraction: Double?
    let severity: DinggaoQuotaSeverity
    let stage: DinggaoStage
    let reduceMotion: Bool

    func makeUIView(context: Context) -> DinggaoQuotaCapBarView {
        DinggaoQuotaCapBarView()
    }

    func updateUIView(_ uiView: DinggaoQuotaCapBarView, context: Context) {
        uiView.apply(
            targetFraction: CGFloat(min(1, max(0, targetFraction))),
            elapsedFraction: elapsedFraction.map { CGFloat(min(1, max(0, $0))) },
            severity: severity,
            stage: stage,
            reduceMotion: reduceMotion
        )
    }

    static func dismantleUIView(_ uiView: DinggaoQuotaCapBarView, coordinator: ()) {
        uiView.stopDisplayLink()
    }
}

private typealias DinggaoQuotaCapBarRepresentable = DinggaoPrecisionCapBar

/// 60fps damped 21-tick horizontal precision cap bar (`Monthly Budget Cap Meter`).
final class DinggaoQuotaCapBarView: UIView {
    private var currentFraction: CGFloat = 0
    private var targetFraction: CGFloat = 0
    private var elapsedFraction: CGFloat?
    private var severity: DinggaoQuotaSeverity = .normal
    private var stage = DinggaoStage.resolve(themeName: "default", systemScheme: .dark)
    private var reduceMotion = false
    private var hasInitialized = false

    private var displayLink: CADisplayLink?
    private var lastTimestamp: CFTimeInterval = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
        contentMode = .redraw
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    deinit {
        displayLink?.invalidate()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            stopDisplayLink()
        } else {
            updateDisplayLinkState()
        }
    }

    func apply(
        targetFraction: CGFloat,
        elapsedFraction: CGFloat?,
        severity: DinggaoQuotaSeverity,
        stage: DinggaoStage,
        reduceMotion: Bool
    ) {
        let elapsedEqual: Bool = {
            switch (self.elapsedFraction, elapsedFraction) {
            case (nil, nil): return true
            case let (a?, b?): return abs(a - b) < 0.0005
            default: return false
            }
        }()
        if hasInitialized
            && abs(self.targetFraction - targetFraction) < 0.0005
            && elapsedEqual
            && self.severity == severity
            && self.stage == stage
            && self.reduceMotion == reduceMotion
        {
            return
        }

        self.targetFraction = targetFraction
        self.elapsedFraction = elapsedFraction
        self.severity = severity
        self.stage = stage
        self.reduceMotion = reduceMotion

        if !hasInitialized || reduceMotion {
            hasInitialized = true
            currentFraction = reduceMotion ? targetFraction : max(0, targetFraction - 0.10)
        }

        updateDisplayLinkState()
        setNeedsDisplay()
    }

    private var needsFrames: Bool {
        !reduceMotion && abs(currentFraction - targetFraction) > 0.0012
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
        let dt: CGFloat
        if lastTimestamp == 0 {
            dt = 1.0 / 60.0
        } else {
            dt = CGFloat(min(1.0 / 30.0, max(1.0 / 120.0, now - lastTimestamp)))
        }
        lastTimestamp = now

        currentFraction += (targetFraction - currentFraction) * (1.0 - exp(-dt * 12.0))
        if abs(currentFraction - targetFraction) <= 0.0012 {
            currentFraction = targetFraction
        }
        setNeedsDisplay()
        if !needsFrames {
            stopDisplayLink()
        }
    }

    override func draw(_ rect: CGRect) {
        guard let cg = UIGraphicsGetCurrentContext(), bounds.width > 16 else { return }
        let barH: CGFloat = 10.0
        let barY = (bounds.height - barH) * 0.5 + 1.0
        let trackRect = CGRect(x: 0, y: barY, width: bounds.width, height: barH)
        let r = barH * 0.5
        let trackPath = UIBezierPath(roundedRect: trackRect, cornerRadius: r).cgPath

        let colors = severity.arcGradientColors(in: stage)
        let space = CGColorSpaceCreateDeviceRGB()

        // 1. Recessed track fill + active gradient fill + 21 precision ticks clipped inside track
        cg.saveGState()
        cg.addPath(trackPath)
        cg.clip()

        let baseFill = stage.isDark
            ? UIColor.white.withAlphaComponent(0.065)
            : UIColor(panelHex: "0F172A").withAlphaComponent(0.065)
        cg.setFillColor(baseFill.cgColor)
        cg.fill(trackRect)

        let fillW = bounds.width * min(1.0, max(0.0, currentFraction))
        if fillW > 0.5 {
            let activeRect = CGRect(x: 0, y: barY, width: max(r, fillW), height: barH)
            if let grad = CGGradient(
                colorsSpace: space,
                colors: [colors.start.cgColor, colors.mid.cgColor, colors.tip.withAlphaComponent(0.92).cgColor] as CFArray,
                locations: [0.0, 0.72, 1.0]
            ) {
                cg.saveGState()
                cg.clip(to: activeRect)
                cg.drawLinearGradient(
                    grad,
                    start: CGPoint(x: 0, y: barY + r),
                    end: CGPoint(x: max(r, fillW), y: barY + r),
                    options: []
                )
                cg.restoreGState()
            }
        }

        // 21 interior precision ticks (every 5th major)
        let pad = r * 0.9
        let span = max(1, bounds.width - pad * 2)
        for i in 0..<21 {
            let x = pad + span * CGFloat(i) / 20.0
            let major = i % 5 == 0
            let th: CGFloat = major ? barH * 0.62 : barH * 0.34
            let tw: CGFloat = major ? 1.1 : 0.8
            let covered = x <= fillW
            let tickColor: UIColor = covered
                ? UIColor.white.withAlphaComponent(major ? 0.82 : 0.38)
                : (stage.isDark ? UIColor.white : UIColor(panelHex: "0F172A")).withAlphaComponent(major ? 0.28 : 0.14)
            let tRect = CGRect(x: x - tw / 2, y: barY + (barH - th) / 2, width: tw, height: th)
            cg.setFillColor(tickColor.cgColor)
            cg.fill(tRect)
        }
        cg.restoreGState()

        // Track hairline stroke
        cg.addPath(trackPath)
        let border = stage.isDark
            ? UIColor.white.withAlphaComponent(stage.increasedContrast ? 0.22 : 0.10)
            : UIColor(panelHex: "0F172A").withAlphaComponent(stage.increasedContrast ? 0.20 : 0.08)
        cg.setStrokeColor(border.cgColor)
        cg.setLineWidth(0.75)
        cg.strokePath()

        // 2. Vertical Time-Elapsed Pace Needle (`Monthly Budget Cap Meter` vertical cap line)
        if let elapsed = elapsedFraction {
            let ex = min(bounds.width - 2, max(2, bounds.width * min(1, max(0, elapsed))))
            let topY = max(0.5, barY - 2.5)
            let botY = min(bounds.height - 0.5, barY + barH + 2.0)

            let halo = (stage.isDark ? stage.uiInsetSurface : UIColor.white).withAlphaComponent(0.9)
            cg.setStrokeColor(halo.cgColor)
            cg.setLineWidth(3.4)
            cg.setLineCap(.round)
            cg.move(to: CGPoint(x: ex, y: topY))
            cg.addLine(to: CGPoint(x: ex, y: botY))
            cg.strokePath()

            cg.setStrokeColor(stage.uiInkPrimary.cgColor)
            cg.setLineWidth(1.6)
            cg.move(to: CGPoint(x: ex, y: topY))
            cg.addLine(to: CGPoint(x: ex, y: botY))
            cg.strokePath()
        }
    }
}

// MARK: - Codex Local Session Footer (Context Window Meter Bar)

struct DinggaoCodexSessionFooter: View {
    let codex: Value
    @Environment(\.dinggaoStage) private var stage

    @Environment(\.panelReadingWidth) private var readingWidth

    var body: some View {
        let model = codex["model"].string
        let effort = codex["effort"].string
        let total = codex["totalTokens"].double
        let lastInput = codex["lastInput"].double
        let contextWin = codex["contextWindow"].double ?? 0
        let hasBreakdown = codex["totalInput"].double != nil || codex["totalOutput"].double != nil

        if !model.isEmpty || total != nil || hasBreakdown || (lastInput != nil && contextWin > 0) {
            VStack(alignment: .leading, spacing: 6) {
                Rectangle()
                    .fill(stage.hairline)
                    .frame(height: 0.75)

                PanelRow(spacing: 8) {
                    if !model.isEmpty {
                        HStack(spacing: 5) {
                            Text(model)
                                .panelFont(size: 11.5, weight: .semibold, design: .monospaced)
                                .foregroundColor(stage.inkPrimary)
                            if !effort.isEmpty {
                                Text(effort)
                                    .panelFont(size: 11, weight: .medium, design: .monospaced)
                                    .foregroundColor(stage.inkTertiary)
                            }
                        }
                        .lineLimit(readingWidth == nil ? 1 : nil)
                    }

                    if readingWidth == nil { Spacer(minLength: 4) }

                    if let total {
                        Text("会话 \(DinggaoQuotaFormat.tokens(total))")
                            .panelFont(size: 11.5, weight: .semibold, design: .monospaced)
                            .monospacedDigit()
                            .foregroundColor(stage.inkSecondary)
                            .lineLimit(readingWidth == nil ? 1 : nil)
                    }
                }

                // Mini Context Window Meter Bar
                if let lastInput, contextWin > 0 {
                    let frac = min(1.0, max(0.0, lastInput / contextWin))
                    let pct = Int((frac * 100).rounded())
                    PanelRow(spacing: 8) {
                        Text("上下文")
                            .panelFont(size: 11, weight: .medium)
                            .foregroundColor(stage.inkSecondary)
                            .lineLimit(readingWidth == nil ? 1 : nil)
                            .fixedSize(horizontal: readingWidth == nil, vertical: false)

                        GeometryReader { geo in
                            let w = max(1, geo.size.width)
                            let fillW: CGFloat = frac > 0.001 ? min(w, max(4, w * CGFloat(frac))) : 0
                            ZStack(alignment: .leading) {
                                Capsule(style: .continuous)
                                    .fill(stage.insetSurface)
                                    .overlay(Capsule(style: .continuous).strokeBorder(stage.hairline, lineWidth: 0.6))
                                if fillW > 0 {
                                    Capsule(style: .continuous)
                                        .fill(
                                            LinearGradient(
                                                colors: [stage.focalDeep, stage.focalAccent],
                                                startPoint: .leading,
                                                endPoint: .trailing
                                            )
                                        )
                                        .frame(width: fillW)
                                }
                            }
                        }
                        .frame(height: 6)

                        Text("\(DinggaoQuotaFormat.tokens(lastInput))/\(DinggaoQuotaFormat.tokens(contextWin)) · \(pct)%")
                            .panelFont(size: 11, weight: .medium, design: .monospaced)
                            .monospacedDigit()
                            .foregroundColor(stage.inkSecondary)
                            .lineLimit(readingWidth == nil ? 1 : nil)
                            .fixedSize(horizontal: readingWidth == nil, vertical: false)
                    }
                }

                if hasBreakdown {
                    Text(
                        "输入 \(DinggaoQuotaFormat.tokens(codex["totalInput"].double)) · 缓存 \(DinggaoQuotaFormat.tokens(codex["totalCached"].double)) · 输出 \(DinggaoQuotaFormat.tokens(codex["totalOutput"].double)) · 推理 \(DinggaoQuotaFormat.tokens(codex["totalReasoning"].double))"
                    )
                    .panelFont(size: 11, weight: .regular, design: .monospaced)
                    .monospacedDigit()
                    .foregroundColor(stage.inkTertiary)
                    .lineLimit(readingWidth == nil ? 1 : nil)
                }
            }
            .padding(.top, 8)
        }
    }
}

// MARK: - Multi-Provider Switcher Bar (when providers.count > pageSize)

struct DinggaoQuotaProviderBar: View {
    let providers: [Value]
    let visibleIndices: Set<Int>
    let rotating: Bool
    let paused: Bool
    let onSelect: (Int) -> Void
    let onTogglePause: () -> Void

    @Environment(\.dinggaoStage) private var stage

    @ViewBuilder
    private var providerPills: some View {
        HStack(spacing: 4) {
            ForEach(providers.indices, id: \.self) { i in
                let p = providers[i]
                let active = visibleIndices.contains(i)
                let sym = DinggaoProviderEmblem.systemSymbol(for: p["id"].string)
                let name = p["name"].string.or(p["id"].string)

                Button {
                    onSelect(i)
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: sym)
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundColor(active ? stage.focalAccent : stage.inkTertiary)
                        Text(name)
                            .font(.system(size: 11.5, weight: active ? .semibold : .medium))
                            .foregroundColor(active ? stage.inkPrimary : stage.inkSecondary)
                            .lineLimit(1)
                            .fixedSize(horizontal: true, vertical: false)
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(
                        Capsule(style: .continuous)
                            .fill(active ? stage.focalAccent.opacity(stage.isDark ? 0.16 : 0.11) : Color.clear)
                    )
                    .overlay(
                        Capsule(style: .continuous)
                            .strokeBorder(
                                active ? stage.focalAccent.opacity(stage.isDark ? 0.36 : 0.28) : Color.clear,
                                lineWidth: 0.8
                            )
                    )
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                }
                .accessibilityLabel(name)
                .accessibilityAddTraits(active ? .isSelected : [])
            }
        }
        .padding(.horizontal, 6)
    }

    var body: some View {
        HStack(spacing: 4) {
            ScrollView(.horizontal, showsIndicators: false) {
                providerPills
            }
            .reservesPanelDrag()

            if rotating {
                Rectangle()
                    .fill(stage.hairline)
                    .frame(width: 1, height: 14)
                    .accessibilityHidden(true)

                Button(action: onTogglePause) {
                    Image(systemName: paused ? "play.fill" : "pause.fill")
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundColor(paused ? stage.focalAccent : stage.inkSecondary)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(paused ? "继续额度轮播" : "暂停额度轮播")
            }
        }
        .buttonStyle(.plain)
        .padding(.horizontal, 4)
        .frame(height: 44)
        .background {
            let cap = Capsule(style: .continuous)
            cap.fill(stage.surface.opacity(stage.reduceTransparency ? 1.0 : (stage.isDark ? 0.90 : 0.94)))
                .overlay(cap.strokeBorder(stage.hairline, lineWidth: 0.8))
                .shadow(
                    color: stage.noShadows
                        ? .clear
                        : (stage.isDark ? .black.opacity(0.4) : Color(panelHex: "0F172A").opacity(0.06)),
                    radius: 10, x: 0, y: 3
                )
                .frame(height: 32)
                .allowsHitTesting(false)
        }
    }
}

// MARK: - Antigravity service windows and independent local session counters

struct AntigravityWindowRow: View {
    let label: String
    let percent: Double?
    let severity: DinggaoQuotaSeverity
    let elapsed: Double?
    let status: String
    let reset: String
    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.panelReadingWidth) private var readingWidth

    var body: some View {
        let pct = min(100, max(0, percent ?? 0))
        let tint = severity == .normal ? stage.inkPrimary : severity.tintColor(in: stage)
        VStack(alignment: .leading, spacing: 4) {
            PanelRow(spacing: 8) {
                Text(label).panelFont(size: 13, weight: .medium).foregroundColor(stage.inkPrimary)
                if readingWidth == nil { Spacer(minLength: 0) }
                if let symbol = severity.symbolName { Image(systemName: symbol).foregroundColor(tint) }
                if percent != nil {
                    Text("已用 \(percentage(pct)) · 剩余 \(percentage(100 - pct))")
                        .panelFont(size: 12, weight: .semibold).monospacedDigit().foregroundColor(tint)
                } else {
                    Text("暂无数据").foregroundColor(stage.inkSecondary)
                }
            }
            if percent != nil {
                DinggaoPrecisionCapBar(targetFraction: pct / 100, elapsedFraction: elapsed, severity: severity,
                    stage: stage, reduceMotion: reduceMotion)
                    .frame(height: 12)
                    .accessibilityHidden(true)
            }
            Text(joined(status, reset))
                .panelFont(size: 11.5, weight: .medium)
                .monospacedDigit()
                .foregroundColor(stage.inkSecondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)
    }

    private func percentage(_ value: Double) -> String {
        String(format: value.rounded() == value ? "%.0f%%" : "%.1f%%", value)
    }
}

struct AntigravitySessionSummary: View {
    @ObservedObject var work: PanelFeed
    @Environment(\.dinggaoStage) private var stage
    @Environment(\.panelReadingWidth) private var readingWidth

    var body: some View {
        let groups = SessionAccountGroup.groups(work.value["sessions"].list.filter {
            $0["tool"].string.lowercased() == "antigravity"
        })
        VStack(alignment: .leading, spacing: 8) {
            Text("近期会话 · 本机统计")
                .panelFont(size: 13, weight: .semibold)
                .foregroundColor(stage.inkPrimary)
                .accessibilityAddTraits(.isHeader)
            if groups.isEmpty {
                Text(work.value == .null ? "等待会话数据" : "暂无近期会话或未开启会话共享")
                    .panelFont(size: 12, weight: .regular)
            }
            ForEach(groups) { group in
                VStack(alignment: .leading, spacing: 5) {
                    PanelRow(spacing: 6) {
                        Text(group.account.isEmpty ? "账号未标识" : group.account)
                            .foregroundColor(stage.inkPrimary)
                        if readingWidth == nil { Spacer(minLength: 0) }
                        Text("\(group.activeCount) 活跃 · \(group.sessions.count) 会话")
                    }
                    .panelFont(size: 12, weight: .semibold)
                    if !group.modelNames.isEmpty {
                        Text(group.modelNames.joined(separator: " · "))
                            .panelFont(size: 12, weight: .medium, design: .monospaced)
                    }
                    if let total = group.tokenSum("totalTokens") {
                        Text("会话累计 \(DinggaoQuotaFormat.tokens(total)) Token")
                            .panelFont(size: 12, weight: .semibold)
                            .foregroundColor(stage.inkPrimary)
                        Text("输入 \(tokens(group, "inputTokens")) · 缓存 \(tokens(group, "cachedInputTokens")) · 输出 \(tokens(group, "outputTokens"))")
                            .panelFont(size: 11.5, weight: .medium, design: .monospaced)
                    } else {
                        Text("会话 Token 统计不完整")
                            .panelFont(size: 12, weight: .regular)
                    }
                }
                .monospacedDigit()
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityElement(children: .combine)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .foregroundColor(stage.inkSecondary)
    }

    private func tokens(_ group: SessionAccountGroup, _ field: String) -> String {
        DinggaoQuotaFormat.tokens(group.tokenSum(field))
    }
}
