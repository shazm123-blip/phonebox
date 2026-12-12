import CoreGraphics
import PhoneBoxKit
import SwiftUI
import UIKit

// MARK: - Weak CADisplayLink Proxy (Zero Retain Cycle)

private final class DisplayLinkProxy: NSObject {
    weak var target: AnyObject?
    let selector: Selector
    init(target: AnyObject, selector: Selector) {
        self.target = target
        self.selector = selector
    }
    @objc func tick(_ link: CADisplayLink) {
        _ = target?.perform(selector, with: link)
    }
}

// MARK: - 1A. Dinggao #340 Top Morphing Status Pill

struct DinggaoStatusQuota: Equatable, Identifiable {
    let id: String
    let name: String
    let percent: Double
    var isCritical: Bool { percent >= 95 }
}

enum DinggaoConnectionPhase: Equatable {
    case online
    case syncing
    case offline
}

/// Faithful native iOS 15+ realization of Dinggao #340 (Top Morphing Status Pill).
/// Uses restrained obsidian/porcelain glass chrome, single focal orbital indicator during sync,
/// bottom 1.5pt progress hairline, and accessible icon + text cues for offline/critical alerts.
struct DinggaoStatusPill: View {
    let phase: DinggaoConnectionPhase
    let hostLabel: String
    let batteryLevel: Int?
    let batteryPlugged: Bool
    let quotas: [DinggaoStatusQuota]
    let waitingCount: Int
    let suppressShadow: Bool

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var hasCritical: Bool {
        phase == .offline || quotas.contains(where: \.isCritical)
    }

    var body: some View {
        HStack(spacing: 6) {
            StatusOrbitalBeacon(phase: phase, isCritical: hasCritical)
                .frame(width: 15, height: 15)

            Text(hostLabel)
                .font(.system(size: 12.5, weight: .semibold))
                .foregroundColor(phase == .offline ? stage.danger : stage.inkPrimary)
                .fixedSize(horizontal: true, vertical: false)

            if let level = batteryLevel {
                pillDivider
                HStack(spacing: 3) {
                    Image(systemName: batterySymbol(level: level, plugged: batteryPlugged))
                        .font(.system(size: 11, weight: .medium))
                    Text("\(level)%")
                        .font(.system(size: 12, weight: .medium, design: .monospaced))
                        .monospacedDigit()
                }
                .foregroundColor(stage.inkSecondary)
                .fixedSize(horizontal: true, vertical: false)
            }

            ForEach(quotas) { item in
                pillDivider
                HStack(spacing: 3) {
                    if item.isCritical {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundColor(stage.danger)
                    }
                    Text(item.name)
                        .font(.system(size: 12, weight: .regular))
                    Text(String(format: "%.0f%%", item.percent))
                        .font(.system(size: 12, weight: .semibold, design: .monospaced))
                        .monospacedDigit()
                }
                .foregroundColor(item.isCritical ? stage.danger : stage.inkSecondary)
                .fixedSize(horizontal: true, vertical: false)
            }

            if waitingCount > 0 {
                pillDivider
                HStack(spacing: 3) {
                    Image(systemName: "clock.badge.exclamationmark")
                        .font(.system(size: 11, weight: .semibold))
                    Text("\(waitingCount) 等待中")
                        .font(.system(size: 12, weight: .semibold))
                        .monospacedDigit()
                }
                .foregroundColor(stage.focalAccent)
                .fixedSize(horizontal: true, vertical: false)
            }
        }
        .lineLimit(1)
        .minimumScaleFactor(0.75)
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .frame(minHeight: 30)
        .background(pillBackground)
        .overlay(pillRimAndSyncTrack)
        .shadow(
            color: (!stage.isDark && !suppressShadow) ? Color(panelHex: "0F172A").opacity(0.055) : .clear,
            radius: 10, x: 0, y: 4
        )
        .shadow(
            color: (!stage.isDark && !suppressShadow) ? Color(panelHex: "2563EB").opacity(0.06) : .clear,
            radius: 6, x: 0, y: 2
        )
        .animation(
            reduceMotion ? nil : .spring(response: 0.34, dampingFraction: 0.80),
            value: "\(phase)-\(hostLabel)-\(quotas.count)-\(waitingCount)"
        )
        .accessibilityElement(children: .combine)
        .accessibilityLabel(accessibilitySummary)
    }

    private var pillDivider: some View {
        Rectangle()
            .fill(stage.hairline)
            .frame(width: 1, height: 10)
            .accessibilityHidden(true)
    }

    private var pillBackground: some View {
        Capsule(style: .continuous)
            .fill(stage.surface.opacity(stage.reduceTransparency ? 1.0 : (stage.isDark ? 0.94 : 1.0)))
    }

    private var pillRimAndSyncTrack: some View {
        ZStack {
            Capsule(style: .continuous)
                .strokeBorder(
                    LinearGradient(
                        colors: stage.isDark
                            ? [
                                phase == .syncing ? stage.focalGlow.opacity(0.45) : stage.specularTop,
                                stage.hairline,
                                phase == .syncing ? stage.focalAccent.opacity(0.32) : .white.opacity(0.04),
                            ]
                            : [
                                Color(panelHex: "0F172A").opacity(stage.increasedContrast ? 0.24 : 0.09),
                                Color(panelHex: "0F172A").opacity(stage.increasedContrast ? 0.18 : 0.06),
                            ],
                        startPoint: .top,
                        endPoint: .bottom
                    ),
                    lineWidth: stage.increasedContrast ? 1.2 : 0.85
                )

            if phase == .syncing {
                SyncRimSweepView(accent: stage.focalAccent, glow: stage.focalGlow, reduceMotion: reduceMotion)
                    .clipShape(Capsule(style: .continuous))
                    .allowsHitTesting(false)
            }
        }
    }

    private func batterySymbol(level: Int, plugged: Bool) -> String {
        if plugged { return "battery.100.bolt" }
        switch level {
        case 88...100: return "battery.100"
        case 63..<88: return "battery.75"
        case 38..<63: return "battery.50"
        case 13..<38: return "battery.25"
        default: return "battery.0"
        }
    }

    private var accessibilitySummary: String {
        var parts = [hostLabel]
        if let level = batteryLevel {
            parts.append("电量 \(level)%" + (batteryPlugged ? " 充电中" : ""))
        }
        for q in quotas {
            parts.append("\(q.name) \(Int(q.percent.rounded()))%")
        }
        if waitingCount > 0 {
            parts.append("\(waitingCount) 个会话等待中")
        }
        return parts.joined(separator: "，")
    }
}

/// Compact 15x15 optical status ring matching Dinggao #340:
/// - Online: subtle neutral ring + focal core dot
/// - Syncing: smooth sweeping 270° ice-blue orbital arc
/// - Offline: crimson ring + slash mark (never color alone)
private struct StatusOrbitalBeacon: View {
    let phase: DinggaoConnectionPhase
    let isCritical: Bool

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        switch phase {
        case .offline:
            Image(systemName: "wifi.slash")
                .font(.system(size: 10.5, weight: .semibold))
                .foregroundColor(stage.danger)
        case .syncing:
            if reduceMotion {
                Circle()
                    .trim(from: 0.12, to: 0.85)
                    .stroke(stage.focalAccent, style: StrokeStyle(lineWidth: 1.6, lineCap: .round))
                    .padding(1.5)
            } else {
                TimelineView(.animation(minimumInterval: 1.0 / 60.0)) { context in
                    let angle = context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1.35) / 1.35
                    Canvas { ctx, size in
                        let c = CGPoint(x: size.width / 2, y: size.height / 2)
                        let r = min(size.width, size.height) / 2 - 1.5
                        var track = Path()
                        track.addArc(center: c, radius: r, startAngle: .zero, endAngle: .degrees(360), clockwise: false)
                        ctx.stroke(track, with: .color(stage.hairline), lineWidth: 1.4)

                        let startDeg = angle * 360.0 - 90.0
                        var arc = Path()
                        arc.addArc(
                            center: c, radius: r,
                            startAngle: .degrees(startDeg),
                            endAngle: .degrees(startDeg + 235),
                            clockwise: false)
                        ctx.stroke(
                            arc,
                            with: .color(stage.focalAccent),
                            style: StrokeStyle(lineWidth: 1.7, lineCap: .round))
                    }
                }
            }
        case .online:
            ZStack {
                Circle()
                    .strokeBorder(stage.hairline, lineWidth: 1)
                Circle()
                    .fill(isCritical ? stage.danger : stage.focalAccent)
                    .frame(width: 6, height: 6)
            }
        }
    }
}

/// Bottom 1.5pt sweeping sapphire track visible strictly during `.syncing`.
private struct SyncRimSweepView: View {
    let accent: Color
    let glow: Color
    let reduceMotion: Bool

    var body: some View {
        if reduceMotion {
            VStack {
                Spacer(minLength: 0)
                Rectangle()
                    .fill(accent.opacity(0.75))
                    .frame(height: 1.5)
            }
        } else {
            TimelineView(.animation(minimumInterval: 1.0 / 60.0)) { context in
                let t = context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1.8) / 1.8
                Canvas { ctx, size in
                    let bandWidth = size.width * 0.42
                    let x = (size.width + bandWidth) * CGFloat(t) - bandWidth
                    let rect = CGRect(x: x, y: size.height - 1.8, width: bandWidth, height: 1.8)
                    ctx.fill(
                        Path(rect),
                        with: .linearGradient(
                            Gradient(colors: [.clear, accent, glow, .clear]),
                            startPoint: CGPoint(x: rect.minX, y: rect.midY),
                            endPoint: CGPoint(x: rect.maxX, y: rect.midY)))
                }
            }
        }
    }
}

// MARK: - 1B. Dinggao #234 Precision Drum Clock (60fps CADisplayLink + CoreGraphics)

/// Native iOS 15+ 60fps implementation of Dinggao #234 (Precision Drum Countdown Pill),
/// adapted as a live desktop timepiece with cached machined chassis layers, independent
/// underdamped spring odometer drums per digit, softly pulsing sapphire colons, and an
/// embedded bottom-rim 60-second sapphire optical progress hairline with leading glass bead.
struct DinggaoDrumClockView: UIViewRepresentable {
    let hour: Int
    let minute: Int
    let second: Int
    let timestamp: TimeInterval
    let showSeconds: Bool
    let hour12: Bool
    let meridiem: String
    let stage: DinggaoStage
    let reduceMotion: Bool
    let suppressShadow: Bool

    func makeUIView(context: Context) -> DrumClockCanvasUIView {
        let view = DrumClockCanvasUIView()
        view.backgroundColor = .clear
        view.isOpaque = false
        view.contentMode = .redraw
        return view
    }

    func updateUIView(_ uiView: DrumClockCanvasUIView, context: Context) {
        uiView.apply(
            hour: hour,
            minute: minute,
            second: second,
            timestamp: timestamp,
            showSeconds: showSeconds,
            hour12: hour12,
            meridiem: meridiem,
            stage: stage,
            reduceMotion: reduceMotion,
            suppressShadow: suppressShadow
        )
    }
}

final class DrumClockCanvasUIView: UIView {
    private struct DigitReel {
        var target: Int = 0
        var previous: Int = 0
        /// Spring displacement in drum-step units: starts at +1.0 when advancing and settles to 0.0.
        var offset: CGFloat = 0
        var velocity: CGFloat = 0
        var direction: CGFloat = 1

        mutating func setTarget(_ next: Int, animated: Bool) {
            guard next != target else { return }
            let old = target
            previous = old
            target = next
            if animated {
                direction = 1
                // Carry residual offset smoothly if a rapid jump occurs
                offset = min(1.35, 1.0 + offset * 0.25)
                velocity = 0
            } else {
                offset = 0
                velocity = 0
            }
        }

        mutating func step(dt: CGFloat) -> Bool {
            guard abs(offset) > 0.0008 || abs(velocity) > 0.002 else {
                offset = 0
                velocity = 0
                return false
            }
            // Slightly underdamped Swiss-mechanical spring (zeta ~ 0.62, ~340ms settle)
            let stiffness: CGFloat = 310.0
            let damping: CGFloat = 22.0
            let accel = -stiffness * offset - damping * velocity
            velocity += accel * dt
            offset += velocity * dt
            if abs(offset) < 0.0008 && abs(velocity) < 0.002 {
                offset = 0
                velocity = 0
                return false
            }
            return true
        }
    }

    private struct CacheKey: Equatable {
        let widthPx: Int
        let heightPx: Int
        let scale: CGFloat
        let stage: DinggaoStage
        let showSeconds: Bool
        let boldText: Bool
    }

    private var reels: [DigitReel] = Array(repeating: DigitReel(), count: 6)
    private var hasInitialDigits = false
    private var showSeconds = true
    private var hour12 = false
    private var meridiem = ""
    private var currentSecond = 0
    private var currentMinute = 0
    private var lastTickWallTime: CFTimeInterval = CACurrentMediaTime()
    private var lastFrameTime: CFTimeInterval = 0
    private var stage = DinggaoStage.resolve(themeName: "default", systemScheme: .dark)
    private var reduceMotion = false
    private var suppressShadow = false

    private var displayLink: CADisplayLink?
    private var cacheKey: CacheKey?
    private var chassisImage: UIImage?
    private var vignetteImage: UIImage?
    private var cachedCavityRects: [CGRect] = []
    private var cachedColonCenters: [CGPoint] = []
    private var cachedChassisRect: CGRect = .zero
    private var cachedOuterRadius: CGFloat = 24
    private var cachedInnerRadius: CGFloat = 14
    private var cachedDigitFont: UIFont = .monospacedDigitSystemFont(ofSize: 48, weight: .semibold)
    private var cachedMeridiemFont: UIFont = .monospacedSystemFont(ofSize: 11, weight: .semibold)

    deinit {
        stopDisplayLink()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            stopDisplayLink()
        } else {
            syncDisplayLinkState()
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        rebuildStaticCacheIfNeeded()
        setNeedsDisplay()
    }

    func apply(
        hour: Int,
        minute: Int,
        second: Int,
        timestamp: TimeInterval,
        showSeconds: Bool,
        hour12: Bool,
        meridiem: String,
        stage: DinggaoStage,
        reduceMotion: Bool,
        suppressShadow: Bool
    ) {
        let displayHour = hour12 ? ((hour + 11) % 12 + 1) : hour
        let nextDigits = [
            (displayHour / 10) % 10,
            displayHour % 10,
            (minute / 10) % 10,
            minute % 10,
            (second / 10) % 10,
            second % 10,
        ]
        let animate = hasInitialDigits && !reduceMotion
        var anyChanged = !hasInitialDigits
        for i in 0..<6 {
            if reels[i].target != nextDigits[i] {
                reels[i].setTarget(nextDigits[i], animated: animate)
                anyChanged = true
            }
        }
        hasInitialDigits = true

        let visualChanged =
            self.showSeconds != showSeconds
            || self.hour12 != hour12
            || self.meridiem != meridiem
            || self.stage != stage
            || self.reduceMotion != reduceMotion
            || self.suppressShadow != suppressShadow

        let secondChanged = self.currentSecond != second || self.currentMinute != minute
        self.showSeconds = showSeconds
        self.hour12 = hour12
        self.meridiem = meridiem
        self.currentSecond = second
        self.currentMinute = minute
        self.stage = stage
        self.reduceMotion = reduceMotion
        self.suppressShadow = suppressShadow

        if secondChanged {
            lastTickWallTime = CACurrentMediaTime()
        }

        if visualChanged {
            rebuildStaticCacheIfNeeded()
        }

        if anyChanged || visualChanged || secondChanged {
            setNeedsDisplay()
        }
        syncDisplayLinkState()
    }

    private func syncDisplayLinkState() {
        guard window != nil else {
            stopDisplayLink()
            return
        }
        if reduceMotion {
            stopDisplayLink()
            return
        }
        // Keep a single ultra-light 60fps CADisplayLink active while visible so drum springs,
        // colon breath, and the bottom 60-second sapphire progress hairline glide seamlessly.
        if displayLink == nil {
            let proxy = DisplayLinkProxy(target: self, selector: #selector(handleFrame(_:)))
            let link = CADisplayLink(target: proxy, selector: #selector(DisplayLinkProxy.tick(_:)))
            if #available(iOS 15.0, *) {
                link.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: 60, preferred: 60)
            } else {
                link.preferredFramesPerSecond = 60
            }
            link.add(to: .main, forMode: .common)
            displayLink = link
            lastFrameTime = 0
        }
    }

    private func stopDisplayLink() {
        displayLink?.invalidate()
        displayLink = nil
        lastFrameTime = 0
    }

    @objc private func handleFrame(_ link: CADisplayLink) {
        let now = link.timestamp
        let dt: CGFloat
        if lastFrameTime == 0 {
            dt = 1.0 / 60.0
        } else {
            dt = CGFloat(min(1.0 / 30.0, max(1.0 / 120.0, now - lastFrameTime)))
        }
        lastFrameTime = now

        for i in 0..<6 {
            _ = reels[i].step(dt: dt)
        }
        setNeedsDisplay()
    }

    // MARK: - Static Geometry & Offscreen Bezel / Vignette Caching

    private func rebuildStaticCacheIfNeeded() {
        guard bounds.width > 8, bounds.height > 8 else { return }
        let scale = window?.screen.scale ?? UIScreen.main.scale
        let bold = UIAccessibility.isBoldTextEnabled
        let key = CacheKey(
            widthPx: Int((bounds.width * scale).rounded()),
            heightPx: Int((bounds.height * scale).rounded()),
            scale: scale,
            stage: stage,
            showSeconds: showSeconds,
            boldText: bold
        )
        guard key != cacheKey else { return }
        cacheKey = key

        let shadowInsetX: CGFloat = stage.isDark ? 2 : 6
        let shadowInsetTop: CGFloat = stage.isDark ? 2 : 4
        let shadowInsetBottom: CGFloat = stage.isDark ? 6 : 12
        let chassisRect = CGRect(
            x: shadowInsetX,
            y: shadowInsetTop,
            width: max(20, bounds.width - shadowInsetX * 2),
            height: max(20, bounds.height - shadowInsetTop - shadowInsetBottom)
        )
        cachedChassisRect = chassisRect

        let outerRadius = min(28, max(14, chassisRect.height * 0.24))
        let pad = max(7, min(14, chassisRect.height * 0.105))
        let bottomReserve: CGFloat = max(8, min(12, chassisRect.height * 0.085))
        let innerRadius = max(8, outerRadius - pad)
        cachedOuterRadius = outerRadius
        cachedInnerRadius = innerRadius

        let groupCount = showSeconds ? 3 : 2
        let colonGap = max(14, min(28, chassisRect.width * (showSeconds ? 0.048 : 0.068)))
        let innerWidth = max(20, chassisRect.width - pad * 2)
        let cavityWidth = max(20, (innerWidth - colonGap * CGFloat(groupCount - 1)) / CGFloat(groupCount))
        let cavityHeight = max(20, chassisRect.height - pad - bottomReserve - pad * 0.65)
        let cavityTop = chassisRect.minY + pad

        var cavities: [CGRect] = []
        var colons: [CGPoint] = []
        for g in 0..<groupCount {
            let x = chassisRect.minX + pad + CGFloat(g) * (cavityWidth + colonGap)
            cavities.append(CGRect(x: x, y: cavityTop, width: cavityWidth, height: cavityHeight))
            if g < groupCount - 1 {
                colons.append(CGPoint(x: x + cavityWidth + colonGap / 2, y: cavityTop + cavityHeight / 2))
            }
        }
        cachedCavityRects = cavities
        cachedColonCenters = colons

        let fontPt = max(18, min(cavityHeight * 0.58, cavityWidth * 0.42))
        let weight: UIFont.Weight = bold ? .bold : .semibold
        cachedDigitFont = UIFont.monospacedSystemFont(ofSize: fontPt, weight: weight)
        cachedMeridiemFont = UIFont.monospacedSystemFont(ofSize: max(11, min(13, fontPt * 0.22)), weight: .semibold)

        // Pre-render static machined chassis & recessed cavities once
        let fmt = UIGraphicsImageRendererFormat()
        fmt.scale = scale
        fmt.opaque = false

        let chassisRenderer = UIGraphicsImageRenderer(size: bounds.size, format: fmt)
        chassisImage = chassisRenderer.image { ctx in
            drawStaticChassis(in: ctx.cgContext, chassisRect: chassisRect, outerRadius: outerRadius, innerRadius: innerRadius, cavities: cavities)
        }

        // Pre-render reusable top/bottom cylindrical vignette for a single cavity
        if let sampleCavity = cavities.first {
            let vigRenderer = UIGraphicsImageRenderer(size: sampleCavity.size, format: fmt)
            vignetteImage = vigRenderer.image { ctx in
                drawCavityVignette(in: ctx.cgContext, size: sampleCavity.size, cornerRadius: innerRadius)
            }
        }
    }

    private func drawStaticChassis(
        in cg: CGContext,
        chassisRect: CGRect,
        outerRadius: CGFloat,
        innerRadius: CGFloat,
        cavities: [CGRect]
    ) {
        let space = CGColorSpaceCreateDeviceRGB()
        let outerPath = UIBezierPath(roundedRect: chassisRect, cornerRadius: outerRadius).cgPath

        // 1. Light-mode Dinggao dual-layer shadow (baked once, zero per-frame shadow cost)
        if !stage.isDark && !suppressShadow {
            cg.saveGState()
            cg.setShadow(
                offset: CGSize(width: 0, height: 6),
                blur: 14,
                color: UIColor(panelHex: "0F172A").withAlphaComponent(0.06).cgColor)
            cg.addPath(outerPath)
            cg.setFillColor(stage.uiSurface.cgColor)
            cg.fillPath()
            cg.restoreGState()

            cg.saveGState()
            cg.setShadow(
                offset: CGSize(width: 0, height: 2),
                blur: 8,
                color: UIColor(panelHex: "2563EB").withAlphaComponent(0.06).cgColor)
            cg.addPath(outerPath)
            cg.setFillColor(stage.uiSurface.cgColor)
            cg.fillPath()
            cg.restoreGState()
        }

        // 2. Machined chassis surface gradient
        cg.saveGState()
        cg.addPath(outerPath)
        cg.clip()
        let chassisColors: [CGColor]
        if stage.isDark {
            chassisColors = [
                stage.uiElevatedSurface.cgColor,
                stage.uiSurface.cgColor,
                stage.uiInsetSurface.cgColor,
            ]
        } else {
            chassisColors = [
                UIColor.white.cgColor,
                UIColor(panelHex: "FAFBFD").cgColor,
            ]
        }
        if let grad = CGGradient(colorsSpace: space, colors: chassisColors as CFArray, locations: stage.isDark ? [0, 0.45, 1] : [0, 1]) {
            cg.drawLinearGradient(
                grad,
                start: CGPoint(x: chassisRect.midX, y: chassisRect.minY),
                end: CGPoint(x: chassisRect.midX, y: chassisRect.maxY),
                options: [])
        }
        cg.restoreGState()

        // 3. Outer precision rim + top specular glass edge
        cg.saveGState()
        cg.addPath(outerPath)
        cg.setLineWidth(stage.increasedContrast ? 1.3 : 0.9)
        let borderColor = stage.isDark
            ? UIColor.white.withAlphaComponent(stage.increasedContrast ? 0.24 : 0.09)
            : UIColor(panelHex: "0F172A").withAlphaComponent(stage.increasedContrast ? 0.24 : 0.09)
        cg.setStrokeColor(borderColor.cgColor)
        cg.strokePath()
        cg.restoreGState()

        if stage.isDark {
            // Crisp 1pt top-edge specular ice-blue highlight (signature Dinggao #234 bevel)
            let topRimRect = chassisRect.insetBy(dx: 0.75, dy: 0.75)
            let topRimPath = UIBezierPath(roundedRect: topRimRect, cornerRadius: max(4, outerRadius - 0.75)).cgPath
            cg.saveGState()
            cg.clip(to: CGRect(x: chassisRect.minX, y: chassisRect.minY, width: chassisRect.width, height: outerRadius + 4))
            cg.addPath(topRimPath)
            cg.replacePathWithStrokedPath()
            cg.clip()
            let rimColors = [
                UIColor.clear.cgColor,
                stage.uiFocalGlow.withAlphaComponent(stage.increasedContrast ? 0.48 : 0.34).cgColor,
                UIColor.white.withAlphaComponent(0.28).cgColor,
                stage.uiFocalGlow.withAlphaComponent(stage.increasedContrast ? 0.48 : 0.34).cgColor,
                UIColor.clear.cgColor,
            ] as CFArray
            if let rimGrad = CGGradient(colorsSpace: space, colors: rimColors, locations: [0, 0.22, 0.5, 0.78, 1]) {
                cg.drawLinearGradient(
                    rimGrad,
                    start: CGPoint(x: chassisRect.minX, y: chassisRect.minY),
                    end: CGPoint(x: chassisRect.maxX, y: chassisRect.minY),
                    options: [])
            }
            cg.restoreGState()
        }

        // 4. Recessed drum cavities
        for rect in cavities {
            let cavPath = UIBezierPath(roundedRect: rect, cornerRadius: innerRadius).cgPath
            cg.saveGState()
            cg.addPath(cavPath)
            let cavFill = stage.isDark ? UIColor(panelHex: "040507") : stage.uiInsetSurface
            cg.setFillColor(cavFill.cgColor)
            cg.fillPath()

            // Subtle inner recessed border
            cg.addPath(cavPath)
            cg.setLineWidth(stage.increasedContrast ? 1.0 : 0.75)
            let cavStroke = stage.isDark
                ? UIColor.white.withAlphaComponent(stage.increasedContrast ? 0.16 : 0.06)
                : UIColor(panelHex: "0F172A").withAlphaComponent(stage.increasedContrast ? 0.18 : 0.07)
            cg.setStrokeColor(cavStroke.cgColor)
            cg.strokePath()
            cg.restoreGState()
        }
    }

    private func drawCavityVignette(in cg: CGContext, size: CGSize, cornerRadius: CGFloat) {
        let space = CGColorSpaceCreateDeviceRGB()
        let rect = CGRect(origin: .zero, size: size)
        let path = UIBezierPath(roundedRect: rect, cornerRadius: cornerRadius).cgPath
        let maskColor = stage.isDark ? UIColor(panelHex: "040507") : stage.uiInsetSurface

        cg.saveGState()
        cg.addPath(path)
        cg.clip()

        let topBand = size.height * 0.30
        if let topGrad = CGGradient(
            colorsSpace: space,
            colors: [
                maskColor.withAlphaComponent(0.96).cgColor,
                maskColor.withAlphaComponent(0.55).cgColor,
                maskColor.withAlphaComponent(0.0).cgColor,
            ] as CFArray,
            locations: [0, 0.45, 1]
        ) {
            cg.drawLinearGradient(
                topGrad,
                start: CGPoint(x: 0, y: 0),
                end: CGPoint(x: 0, y: topBand),
                options: [])
        }

        let botBand = size.height * 0.30
        if let botGrad = CGGradient(
            colorsSpace: space,
            colors: [
                maskColor.withAlphaComponent(0.0).cgColor,
                maskColor.withAlphaComponent(0.55).cgColor,
                maskColor.withAlphaComponent(0.96).cgColor,
            ] as CFArray,
            locations: [0, 0.55, 1]
        ) {
            cg.drawLinearGradient(
                botGrad,
                start: CGPoint(x: 0, y: size.height - botBand),
                end: CGPoint(x: 0, y: size.height),
                options: [])
        }
        cg.restoreGState()
    }

    // MARK: - 60fps Dynamic Composite Pass

    override func draw(_ rect: CGRect) {
        guard let cg = UIGraphicsGetCurrentContext() else { return }
        rebuildStaticCacheIfNeeded()
        guard let chassisImage else { return }

        // 1. Blit pre-rendered machined chassis
        chassisImage.draw(in: bounds)

        let elapsedInSecond = reduceMotion ? 0.0 : min(0.999, max(0.0, CACurrentMediaTime() - lastTickWallTime))

        // 2. Render each drum cavity's twin digit reels with cylindrical foreshortening
        let groupCount = showSeconds ? 3 : 2
        let textColor = stage.uiInkPrimary
        let digitStrings = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]

        for g in 0..<groupCount {
            guard g < cachedCavityRects.count else { continue }
            let cavity = cachedCavityRects[g]
            let clipPath = UIBezierPath(roundedRect: cavity, cornerRadius: cachedInnerRadius).cgPath

            cg.saveGState()
            cg.addPath(clipPath)
            cg.clip()

            let slotWidth = cavity.width * 0.43
            let slotGap = cavity.width * 0.02
            let leftCenterX = cavity.midX - slotWidth / 2 - slotGap / 2
            let rightCenterX = cavity.midX + slotWidth / 2 + slotGap / 2

            for slot in 0..<2 {
                let reelIndex = g * 2 + slot
                let reel = reels[reelIndex]
                let centerX = slot == 0 ? leftCenterX : rightCenterX

                // Hide leading zero cleanly in 12-hour mode (including neighbor peeks when settled)
                let settledEmptyTens = hour12 && reelIndex == 0 && reel.target == 0 && abs(reel.offset) < 0.01
                if settledEmptyTens { continue }

                // Keep resting cavities pure obsidian/ceramic silence (matching Dinggao #234);
                // reveal cylindrical top/bottom neighbors smoothly while the reel is in motion.
                let isRolling = abs(reel.offset) > 0.002
                let candidates: [(digit: Int, rel: CGFloat, isPrimary: Bool)]
                if isRolling {
                    let nextPeek = (reel.target + 1) % 10
                    let prevPeek = (reel.previous + 9) % 10
                    candidates = [
                        (prevPeek, -2.0 + reel.offset, false),
                        (reel.previous, -1.0 + reel.offset, false),
                        (reel.target, reel.offset, true),
                        (nextPeek, 1.0 + reel.offset, false),
                    ]
                } else {
                    candidates = [(reel.target, 0.0, true)]
                }

                let motionFade = min(1.0, abs(reel.offset) * 3.8)
                for item in candidates {
                    if hour12 && reelIndex == 0 && item.digit == 0 { continue }
                    let theta = item.rel * 1.04
                    guard abs(theta) < (.pi / 2 - 0.05) else { continue }
                    let cosT = cos(theta)
                    let sinT = sin(theta)
                    let scaleY = max(0.30, cosT)
                    let rawAlpha = pow(max(0, cosT), 1.35)
                    let alpha = item.isPrimary ? rawAlpha : rawAlpha * motionFade
                    guard alpha > 0.02 else { continue }

                    let yCenter = cavity.midY + sinT * (cavity.height * 0.44)
                    let str = digitStrings[item.digit] as NSString
                    let attrs: [NSAttributedString.Key: Any] = [
                        .font: cachedDigitFont,
                        .foregroundColor: textColor.withAlphaComponent(alpha),
                    ]
                    let sz = str.size(withAttributes: attrs)

                    cg.saveGState()
                    cg.translateBy(x: centerX, y: yCenter)
                    cg.scaleBy(x: 1.0, y: scaleY)
                    str.draw(at: CGPoint(x: -sz.width / 2, y: -sz.height / 2), withAttributes: attrs)
                    cg.restoreGState()
                }
            }

            // Blit pre-rendered top & bottom cylindrical depth vignette
            vignetteImage?.draw(in: cavity)
            cg.restoreGState()
        }

        // 3. Softly pulsing sapphire colons (Dinggao #234)
        let colonPulse: CGFloat = reduceMotion ? 0.86 : (0.64 + 0.34 * CGFloat(cos(elapsedInSecond * 2.0 * .pi)))
        drawColons(in: cg, pulse: colonPulse)

        // 4. Optional 12-hour meridiem micro-label (top-trailing corner of last cavity)
        if hour12 && !meridiem.isEmpty, let lastCavity = cachedCavityRects.last {
            let label = meridiem.uppercased() as NSString
            let attrs: [NSAttributedString.Key: Any] = [
                .font: cachedMeridiemFont,
                .foregroundColor: stage.uiInkSecondary.withAlphaComponent(0.9),
            ]
            let sz = label.size(withAttributes: attrs)
            label.draw(
                at: CGPoint(x: lastCavity.maxX - sz.width - 7, y: lastCavity.minY + 5),
                withAttributes: attrs)
        }

        // 5. Embedded bottom-edge sapphire 60-second optical progress hairline + glass bead tip
        let progress: CGFloat
        if showSeconds {
            let smoothSecond = CGFloat(currentSecond) + CGFloat(elapsedInSecond)
            progress = min(1.0, max(0.0, smoothSecond / 60.0))
        } else {
            progress = min(1.0, max(0.0, (CGFloat(currentMinute) + CGFloat(currentSecond) / 60.0) / 60.0))
        }
        drawBottomProgressHairline(in: cg, progress: progress)
    }

    private func drawColons(in cg: CGContext, pulse: CGFloat) {
        guard let cavityH = cachedCavityRects.first?.height else { return }
        let dotR = max(2.3, min(4.8, cavityH * 0.046))
        let spread = cavityH * 0.165
        let space = CGColorSpaceCreateDeviceRGB()

        for center in cachedColonCenters {
            for sign: CGFloat in [-1, 1] {
                let pt = CGPoint(x: center.x, y: center.y + sign * spread)

                // Subtle cold-blue optical halo in Dark mode
                if stage.isDark {
                    let haloR = dotR * 3.1
                    if let glow = CGGradient(
                        colorsSpace: space,
                        colors: [
                            stage.uiFocalAccent.withAlphaComponent(0.36 * pulse).cgColor,
                            stage.uiFocalAccent.withAlphaComponent(0).cgColor,
                        ] as CFArray,
                        locations: [0, 1]
                    ) {
                        cg.drawRadialGradient(
                            glow, startCenter: pt, startRadius: 0, endCenter: pt, endRadius: haloR, options: [])
                    }
                }

                // Sapphire dot body
                cg.setFillColor(stage.uiFocalAccent.withAlphaComponent(pulse).cgColor)
                cg.fillEllipse(in: CGRect(x: pt.x - dotR, y: pt.y - dotR, width: dotR * 2, height: dotR * 2))

                // Specular cool-white center glint
                let coreR = dotR * 0.44
                cg.setFillColor(stage.uiFocalGlow.withAlphaComponent(0.92 * pulse).cgColor)
                cg.fillEllipse(in: CGRect(x: pt.x - coreR, y: pt.y - coreR - dotR * 0.15, width: coreR * 2, height: coreR * 2))
            }
        }
    }

    private func drawBottomProgressHairline(in cg: CGContext, progress: CGFloat) {
        let insetX = max(16, cachedOuterRadius * 0.85)
        let trackWidth = max(12, cachedChassisRect.width - insetX * 2)
        let trackH: CGFloat = stage.increasedContrast ? 2.4 : 2.0
        let trackY = cachedChassisRect.maxY - trackH - 1.5
        let trackRect = CGRect(x: cachedChassisRect.minX + insetX, y: trackY, width: trackWidth, height: trackH)
        let space = CGColorSpaceCreateDeviceRGB()

        // Subtle recessed track
        let trackPath = UIBezierPath(roundedRect: trackRect, cornerRadius: trackH / 2).cgPath
        cg.saveGState()
        cg.addPath(trackPath)
        let trackColor = stage.isDark
            ? UIColor.white.withAlphaComponent(0.08)
            : UIColor(panelHex: "0F172A").withAlphaComponent(0.09)
        cg.setFillColor(trackColor.cgColor)
        cg.fillPath()
        cg.restoreGState()

        let fillW = max(trackH, trackWidth * progress)
        let fillRect = CGRect(x: trackRect.minX, y: trackRect.minY, width: fillW, height: trackH)
        let fillPath = UIBezierPath(roundedRect: fillRect, cornerRadius: trackH / 2).cgPath

        // Illuminated ice-blue -> cobalt gradient progress bar
        cg.saveGState()
        cg.addPath(fillPath)
        cg.clip()
        let barColors: [CGColor] = stage.isDark
            ? [
                stage.uiFocalDeep.withAlphaComponent(0.65).cgColor,
                stage.uiFocalAccent.cgColor,
                stage.uiFocalGlow.cgColor,
            ]
            : [
                stage.uiFocalAccent.withAlphaComponent(0.55).cgColor,
                stage.uiFocalAccent.cgColor,
                UIColor(panelHex: "38BDF8").cgColor,
            ]
        if let barGrad = CGGradient(colorsSpace: space, colors: barColors as CFArray, locations: [0, 0.72, 1]) {
            cg.drawLinearGradient(
                barGrad,
                start: CGPoint(x: fillRect.minX, y: fillRect.midY),
                end: CGPoint(x: fillRect.maxX, y: fillRect.midY),
                options: [])
        }
        cg.restoreGState()

        // Leading optical bead + soft caustic glow (sole focal tip!)
        let tipCenter = CGPoint(x: fillRect.maxX - trackH / 2, y: fillRect.midY)
        let haloR: CGFloat = stage.isDark ? 12.0 : 8.0
        if let tipGlow = CGGradient(
            colorsSpace: space,
            colors: [
                stage.uiFocalAccent.withAlphaComponent(stage.isDark ? 0.52 : 0.30).cgColor,
                stage.uiFocalAccent.withAlphaComponent(0).cgColor,
            ] as CFArray,
            locations: [0, 1]
        ) {
            cg.drawRadialGradient(
                tipGlow, startCenter: tipCenter, startRadius: 0, endCenter: tipCenter, endRadius: haloR, options: [])
        }
        let beadR: CGFloat = trackH * 0.95
        cg.setFillColor(stage.isDark ? stage.uiFocalGlow.cgColor : stage.uiFocalAccent.cgColor)
        cg.fillEllipse(in: CGRect(x: tipCenter.x - beadR, y: tipCenter.y - beadR, width: beadR * 2, height: beadR * 2))
    }
}

// MARK: - 1C. Dinggao Vernier Hairline & Micro #323 Solar Shadow Arc

/// 1px precision vernier hairline faded at both ends with every-5th-tick rhythmic emphasis.
struct DinggaoVernierDivider: View {
    @Environment(\.dinggaoStage) private var stage

    var body: some View {
        Canvas { ctx, size in
            let midY = size.height / 2
            let lineRect = CGRect(x: 0, y: midY - 0.4, width: size.width, height: 0.8)
            ctx.fill(
                Path(lineRect),
                with: .linearGradient(
                    Gradient(colors: [.clear, stage.hairline, stage.hairline, .clear]),
                    startPoint: CGPoint(x: 0, y: midY),
                    endPoint: CGPoint(x: size.width, y: midY)))

            let spacing: CGFloat = 10
            let count = Int(size.width / spacing)
            guard count > 4 else { return }
            for i in 1..<count {
                let x = CGFloat(i) * spacing
                let norm = x / size.width
                let edgeFade = min(1.0, min(norm, 1.0 - norm) / 0.18)
                let major = i % 5 == 0
                let tickH: CGFloat = major ? 5.0 : 2.5
                let alpha = (major ? 0.34 : 0.16) * edgeFade
                let color = stage.isDark ? Color.white.opacity(alpha) : Color(panelHex: "0F172A").opacity(alpha)
                ctx.fill(
                    Path(CGRect(x: x - 0.4, y: midY - tickH / 2, width: 0.8, height: tickH)),
                    with: .color(color))
            }
        }
        .frame(height: 8)
        .accessibilityHidden(true)
    }
}

/// Miniature Dinggao #323 Solar Shadow Arc displaying real sunrise-to-sunset progress,
/// subtle projected horizon shadow tick, and tabular sunrise/sunset timestamps.
struct DinggaoMicroSolarArc: View {
    let solar: PanelSolarArc
    @Environment(\.dinggaoStage) private var stage

    var body: some View {
        VStack(spacing: 3) {
            Canvas { ctx, size in
                let horizonY = size.height - 4
                let radius = min(size.width * 0.40, horizonY - 8)
                let center = CGPoint(x: size.width / 2, y: horizonY)
                guard radius > 10 else { return }

                // Horizon hairline (faded at both ends)
                ctx.fill(
                    Path(CGRect(x: 0, y: horizonY - 0.4, width: size.width, height: 0.8)),
                    with: .linearGradient(
                        Gradient(colors: [.clear, stage.hairline, stage.hairline, .clear]),
                        startPoint: CGPoint(x: 0, y: horizonY),
                        endPoint: CGPoint(x: size.width, y: horizonY)))

                // Semicircular dashed trajectory (180° -> 0° clockwise on screen coordinates = top arc)
                var fullArc = Path()
                fullArc.addArc(
                    center: center, radius: radius,
                    startAngle: .degrees(180), endAngle: .degrees(360),
                    clockwise: false)
                ctx.stroke(
                    fullArc,
                    with: .color(stage.inkSecondary.opacity(stage.isDark ? 0.30 : 0.28)),
                    style: StrokeStyle(lineWidth: 1.1, lineCap: .round, dash: [2.5, 3.0]))

                // Subtle zenith tick at solar noon
                var noonTick = Path()
                noonTick.move(to: CGPoint(x: center.x, y: center.y - radius - 2.5))
                noonTick.addLine(to: CGPoint(x: center.x, y: center.y - radius + 2.0))
                ctx.stroke(noonTick, with: .color(stage.hairline), lineWidth: 0.9)

                let angleDeg = 180.0 + 180.0 * solar.progress
                let angleRad = angleDeg * .pi / 180.0
                let sunPt = CGPoint(
                    x: center.x + radius * CGFloat(cos(angleRad)),
                    y: center.y + radius * CGFloat(sin(angleRad)))

                if solar.isDaylight {
                    // Elapsed daylight arc (restrained cool-blue-silver subordinate to primary clock rim)
                    var elapsedArc = Path()
                    elapsedArc.addArc(
                        center: center, radius: radius,
                        startAngle: .degrees(180), endAngle: .degrees(angleDeg),
                        clockwise: false)
                    ctx.stroke(
                        elapsedArc,
                        with: .linearGradient(
                            Gradient(colors: [
                                stage.inkSecondary.opacity(0.45),
                                stage.focalAccent.opacity(0.85),
                            ]),
                            startPoint: CGPoint(x: center.x - radius, y: horizonY),
                            endPoint: sunPt),
                        style: StrokeStyle(lineWidth: 1.6, lineCap: .round))

                    // Subtle projected shadow marker on horizon baseline (nod to #323 light geometry)
                    let shadowDx = (center.x - sunPt.x) * 0.42
                    var shadowBar = Path()
                    shadowBar.move(to: CGPoint(x: center.x, y: horizonY))
                    shadowBar.addLine(to: CGPoint(x: center.x + shadowDx, y: horizonY))
                    ctx.stroke(
                        shadowBar,
                        with: .color(stage.inkSecondary.opacity(0.42)),
                        style: StrokeStyle(lineWidth: 2.0, lineCap: .round))

                    // Hairline vertical projection drop from sun orb to horizon
                    var drop = Path()
                    drop.move(to: sunPt)
                    drop.addLine(to: CGPoint(x: sunPt.x, y: horizonY))
                    ctx.stroke(
                        drop,
                        with: .color(stage.focalAccent.opacity(0.18)),
                        style: StrokeStyle(lineWidth: 0.75, dash: [2, 2]))

                    // Cool-white solar orb + soft sapphire corona
                    let coronaR: CGFloat = 7.5
                    let coronaRect = CGRect(
                        x: sunPt.x - coronaR, y: sunPt.y - coronaR, width: coronaR * 2, height: coronaR * 2)
                    ctx.fill(
                        Path(ellipseIn: coronaRect),
                        with: .radialGradient(
                            Gradient(colors: [
                                stage.focalAccent.opacity(0.42),
                                stage.focalAccent.opacity(0),
                            ]),
                            center: sunPt, startRadius: 1, endRadius: coronaR))

                    let orbR: CGFloat = 3.0
                    let orbRect = CGRect(x: sunPt.x - orbR, y: sunPt.y - orbR, width: orbR * 2, height: orbR * 2)
                    ctx.fill(Path(ellipseIn: orbRect), with: .color(stage.isDark ? stage.focalGlow : stage.focalAccent))
                    ctx.stroke(Path(ellipseIn: orbRect), with: .color(stage.focalAccent), lineWidth: 1.0)
                } else {
                    // Calm night indicator resting quietly at horizon end
                    let nightPt = CGPoint(
                        x: center.x + (solar.progress < 0.5 ? -radius : radius),
                        y: horizonY)
                    let r: CGFloat = 2.6
                    ctx.fill(
                        Path(ellipseIn: CGRect(x: nightPt.x - r, y: nightPt.y - r, width: r * 2, height: r * 2)),
                        with: .color(stage.inkSecondary.opacity(0.75)))
                }
            }
            .frame(height: 44)

            HStack {
                Text(solar.sunriseLabel)
                Spacer(minLength: 4)
                Text(solar.sunsetLabel)
            }
            .font(.system(size: 11, weight: .medium, design: .monospaced))
            .monospacedDigit()
            .foregroundColor(stage.inkSecondary)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(
            solar.isDaylight
                ? "日照进度 \(Int((solar.progress * 100).rounded()))%，日出 \(solar.sunriseLabel)，日落 \(solar.sunsetLabel)"
                : "夜间时段，日出 \(solar.sunriseLabel)，日落 \(solar.sunsetLabel)"
        )
    }
}
