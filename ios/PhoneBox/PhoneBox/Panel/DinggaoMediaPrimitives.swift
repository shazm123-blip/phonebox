import CoreGraphics
import Metal
import MetalKit
import SwiftUI
import UIKit

// MARK: - Weak DisplayLink Helper

private final class MediaDisplayLinkProxy: NSObject {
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

// MARK: - 2A. Dinggao #164 Micro Acoustic Equalizer & Geometric Disc Placeholder

/// Three delicate optical resonance bars matching Dinggao #164 (Floating Mini Player Pill).
/// Animates smoothly only while `playing` is true; collapses to 3 calm resting dots when paused.
struct DinggaoMicroEqualizer: View {
    let playing: Bool
    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        if playing && !reduceMotion {
            TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { context in
                let t = context.date.timeIntervalSinceReferenceDate
                bars(heights: [
                    0.35 + 0.65 * abs(sin(t * 4.4)),
                    0.30 + 0.70 * abs(sin(t * 5.6 + 1.15)),
                    0.35 + 0.65 * abs(sin(t * 4.9 + 2.35)),
                ])
            }
        } else {
            bars(heights: playing ? [0.62, 1.0, 0.72] : [0.24, 0.24, 0.24])
        }
    }

    private func bars(heights: [Double]) -> some View {
        HStack(alignment: .center, spacing: 2.5) {
            ForEach(0..<3, id: \.self) { i in
                Capsule(style: .continuous)
                    .fill(playing ? stage.focalAccent : stage.inkSecondary.opacity(0.45))
                    .frame(width: 2.4, height: max(2.4, CGFloat(heights[i]) * 11.0))
            }
        }
        .frame(width: 14, height: 12)
        .accessibilityHidden(true)
    }
}

/// Minimal concentric optical disc shown when a media session has no cover artwork (Dinggao #164).
struct DinggaoMediaDiscPlaceholder: View {
    @Environment(\.dinggaoStage) private var stage

    var body: some View {
        Canvas { ctx, size in
            let rect = CGRect(origin: .zero, size: size)
            ctx.fill(Path(rect), with: .color(stage.insetSurface))

            let c = CGPoint(x: size.width / 2, y: size.height / 2)
            let maxR = min(size.width, size.height) * 0.42
            for factor in [1.0, 0.80, 0.60, 0.40] {
                let r = maxR * factor
                var ring = Path()
                ring.addEllipse(in: CGRect(x: c.x - r, y: c.y - r, width: r * 2, height: r * 2))
                ctx.stroke(ring, with: .color(stage.hairline), lineWidth: factor == 1.0 ? 1.1 : 0.75)
            }

            // Subtle sapphire rotational index arc
            var arc = Path()
            arc.addArc(
                center: c, radius: maxR * 0.80,
                startAngle: .degrees(-55), endAngle: .degrees(35),
                clockwise: false)
            ctx.stroke(
                arc, with: .color(stage.focalAccent.opacity(0.85)),
                style: StrokeStyle(lineWidth: 1.8, lineCap: .round))

            // Center spindle dot
            let dotR = max(3, maxR * 0.12)
            ctx.fill(
                Path(ellipseIn: CGRect(x: c.x - dotR, y: c.y - dotR, width: dotR * 2, height: dotR * 2)),
                with: .color(stage.focalAccent))
        }
    }
}

// MARK: - 2B. Dinggao #163 Play-Pause Vector Morph Button (60fps Vertex Morph)

/// Sculpted obsidian/porcelain circular transport button faithfully replicating Dinggao #163:
/// Two 4-vertex rounded polygons seamlessly morph between a Play triangle and twin vertical
/// Pause bars via a 60fps underdamped spring, surrounded by a swept sapphire ring & tap pulse wave.
struct DinggaoPlayPauseMorphButton: View {
    let playing: Bool
    let size: CGFloat
    let progress: Double
    let suppressShadow: Bool
    let action: () -> Void

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var pulseSeed = 0
    @State private var pressed = false

    var body: some View {
        Button {
            pulseSeed &+= 1
            action()
        } label: {
            PlayPauseMorphRepresentable(
                playing: playing,
                progress: progress,
                pulseSeed: pulseSeed,
                pressed: pressed,
                stage: stage,
                reduceMotion: reduceMotion,
                suppressShadow: suppressShadow
            )
            .frame(width: max(50, size), height: max(50, size))
            .contentShape(Circle())
        }
        .buttonStyle(TactilePressButtonStyle(isPressed: $pressed))
        .accessibilityLabel(playing ? "暂停" : "播放")
        .accessibilityValue(playing ? "正在播放" : "已暂停")
    }
}

private struct TactilePressButtonStyle: ButtonStyle {
    @Binding var isPressed: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? (reduceMotion ? 0.98 : 0.92) : 1.0)
            .animation(reduceMotion ? nil : .spring(response: 0.24, dampingFraction: 0.72), value: configuration.isPressed)
            .onChange(of: configuration.isPressed) { isPressed = $0 }
    }
}

private struct PlayPauseMorphRepresentable: UIViewRepresentable {
    let playing: Bool
    let progress: Double
    let pulseSeed: Int
    let pressed: Bool
    let stage: DinggaoStage
    let reduceMotion: Bool
    let suppressShadow: Bool

    func makeUIView(context: Context) -> PlayPauseMorphUIView {
        let v = PlayPauseMorphUIView()
        v.backgroundColor = .clear
        v.isOpaque = false
        v.isUserInteractionEnabled = false
        return v
    }

    func updateUIView(_ uiView: PlayPauseMorphUIView, context: Context) {
        uiView.apply(
            playing: playing,
            progress: progress,
            pulseSeed: pulseSeed,
            stage: stage,
            reduceMotion: reduceMotion,
            suppressShadow: suppressShadow
        )
    }
}

final class PlayPauseMorphUIView: UIView {
    /// 0.0 = Play triangle, 1.0 = Twin vertical Pause bars.
    private var morph: CGFloat = 0
    private var morphVelocity: CGFloat = 0
    private var targetMorph: CGFloat = 0
    private var pulseProgress: CGFloat = 1.0
    private var lastPulseSeed = 0
    private var hasInitialized = false
    private var progress: CGFloat = 0
    private var stage = DinggaoStage.resolve(themeName: "default", systemScheme: .dark)
    private var reduceMotion = false
    private var suppressShadow = false

    private var displayLink: CADisplayLink?
    private var lastFrameTime: CFTimeInterval = 0

    deinit {
        stopLink()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil { stopLink() } else { ensureLinkIfNeeded() }
    }

    func apply(
        playing: Bool,
        progress: Double,
        pulseSeed: Int,
        stage: DinggaoStage,
        reduceMotion: Bool,
        suppressShadow: Bool
    ) {
        let nextTarget: CGFloat = playing ? 1.0 : 0.0
        if !hasInitialized {
            hasInitialized = true
            morph = nextTarget
            targetMorph = nextTarget
            lastPulseSeed = pulseSeed
        } else {
            targetMorph = nextTarget
            if reduceMotion {
                morph = nextTarget
                morphVelocity = 0
            }
            if pulseSeed != lastPulseSeed {
                lastPulseSeed = pulseSeed
                pulseProgress = reduceMotion ? 1.0 : 0.0
            }
        }
        self.progress = CGFloat(min(1, max(0, progress)))
        self.stage = stage
        self.reduceMotion = reduceMotion
        self.suppressShadow = suppressShadow
        setNeedsDisplay()
        ensureLinkIfNeeded()
    }

    private var needsAnimation: Bool {
        guard !reduceMotion else { return false }
        return abs(morph - targetMorph) > 0.001 || abs(morphVelocity) > 0.003 || pulseProgress < 0.999
    }

    private func ensureLinkIfNeeded() {
        guard window != nil, needsAnimation else {
            stopLink()
            return
        }
        guard displayLink == nil else { return }
        let proxy = MediaDisplayLinkProxy(target: self, selector: #selector(step(_:)))
        let link = CADisplayLink(target: proxy, selector: #selector(MediaDisplayLinkProxy.tick(_:)))
        if #available(iOS 15.0, *) {
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: 60, preferred: 60)
        } else {
            link.preferredFramesPerSecond = 60
        }
        link.add(to: .main, forMode: .common)
        displayLink = link
        lastFrameTime = 0
    }

    private func stopLink() {
        displayLink?.invalidate()
        displayLink = nil
        lastFrameTime = 0
    }

    @objc private func step(_ link: CADisplayLink) {
        let now = link.timestamp
        let dt = lastFrameTime == 0 ? CGFloat(1.0 / 60.0) : CGFloat(min(1.0 / 30.0, max(1.0 / 120.0, now - lastFrameTime)))
        lastFrameTime = now

        // Underdamped spring for crisp Dinggao #163 vertex morph
        let stiffness: CGFloat = 290
        let damping: CGFloat = 21
        let force = -stiffness * (morph - targetMorph) - damping * morphVelocity
        morphVelocity += force * dt
        morph += morphVelocity * dt
        if abs(morph - targetMorph) < 0.001 && abs(morphVelocity) < 0.003 {
            morph = targetMorph
            morphVelocity = 0
        }

        if pulseProgress < 1.0 {
            pulseProgress = min(1.0, pulseProgress + dt * 2.15)
        }

        setNeedsDisplay()
        if !needsAnimation { stopLink() }
    }

    override func draw(_ rect: CGRect) {
        guard let cg = UIGraphicsGetCurrentContext() else { return }
        let space = CGColorSpaceCreateDeviceRGB()
        let side = min(bounds.width, bounds.height)
        let center = CGPoint(x: bounds.midX, y: bounds.midY)
        let outerRingR = side * 0.46
        let discR = side * 0.39

        // 1. Expanding click sapphire pulse wave (Dinggao #163)
        if pulseProgress < 0.999 {
            let easeOut = 1.0 - pow(1.0 - pulseProgress, 2.5)
            let waveR = discR + (outerRingR - discR + 4.5) * easeOut
            let waveAlpha = (1.0 - pulseProgress) * (stage.isDark ? 0.52 : 0.36)
            cg.saveGState()
            cg.setStrokeColor(stage.uiFocalAccent.withAlphaComponent(waveAlpha).cgColor)
            cg.setLineWidth(1.5 * (1.0 - pulseProgress * 0.5))
            cg.strokeEllipse(in: CGRect(x: center.x - waveR, y: center.y - waveR, width: waveR * 2, height: waveR * 2))
            cg.restoreGState()
        }

        // 2. Outer refined track ring + active swept sapphire progress halo
        cg.saveGState()
        let trackColor = stage.isDark
            ? UIColor.white.withAlphaComponent(0.08)
            : UIColor(panelHex: "0F172A").withAlphaComponent(0.08)
        cg.setStrokeColor(trackColor.cgColor)
        cg.setLineWidth(1.6)
        cg.strokeEllipse(in: CGRect(x: center.x - outerRingR, y: center.y - outerRingR, width: outerRingR * 2, height: outerRingR * 2))

        let arcSpan = max(0.08, progress) * 2.0 * .pi
        if morph > 0.05 || progress > 0.01 {
            let alpha = max(0.32, min(1.0, morph * 0.85 + 0.15))
            let startAngle = -CGFloat.pi / 2
            let endAngle = startAngle + arcSpan
            let arcPath = UIBezierPath(arcCenter: center, radius: outerRingR, startAngle: startAngle, endAngle: endAngle, clockwise: true)
            cg.addPath(arcPath.cgPath)
            cg.setStrokeColor(stage.uiFocalAccent.withAlphaComponent(alpha).cgColor)
            cg.setLineWidth(2.0)
            cg.setLineCap(.round)
            cg.strokePath()

            // Luminous tip dot at end of swept sapphire arc
            let tip = CGPoint(x: center.x + cos(endAngle) * outerRingR, y: center.y + sin(endAngle) * outerRingR)
            cg.setFillColor((stage.isDark ? stage.uiFocalGlow : stage.uiFocalAccent).withAlphaComponent(alpha).cgColor)
            cg.fillEllipse(in: CGRect(x: tip.x - 1.8, y: tip.y - 1.8, width: 3.6, height: 3.6))
        }
        cg.restoreGState()

        // 3. Sculpted convex porcelain / obsidian dome disc
        let discRect = CGRect(x: center.x - discR, y: center.y - discR, width: discR * 2, height: discR * 2)
        let discPath = UIBezierPath(ovalIn: discRect).cgPath

        if !stage.isDark && !suppressShadow {
            cg.saveGState()
            cg.setShadow(offset: CGSize(width: 0, height: 4), blur: 10, color: UIColor(panelHex: "0F172A").withAlphaComponent(0.08).cgColor)
            cg.addPath(discPath)
            cg.setFillColor(UIColor.white.cgColor)
            cg.fillPath()
            cg.restoreGState()
        }

        cg.saveGState()
        cg.addPath(discPath)
        cg.clip()
        let domeColors: [CGColor] = stage.isDark
            ? [stage.uiElevatedSurface.cgColor, stage.uiSurface.cgColor, stage.uiInsetSurface.cgColor]
            : [UIColor.white.cgColor, UIColor(panelHex: "F3F6FA").cgColor]
        if let grad = CGGradient(colorsSpace: space, colors: domeColors as CFArray, locations: stage.isDark ? [0, 0.5, 1] : [0, 1]) {
            cg.drawLinearGradient(
                grad,
                start: CGPoint(x: center.x, y: discRect.minY),
                end: CGPoint(x: center.x, y: discRect.maxY),
                options: [])
        }
        cg.restoreGState()

        // Crisp hairline rim around dome
        cg.saveGState()
        cg.addPath(discPath)
        let rimColor = stage.isDark
            ? stage.uiFocalGlow.withAlphaComponent(0.24)
            : UIColor(panelHex: "0F172A").withAlphaComponent(stage.increasedContrast ? 0.22 : 0.09)
        cg.setStrokeColor(rimColor.cgColor)
        cg.setLineWidth(stage.increasedContrast ? 1.2 : 0.9)
        cg.strokePath()
        cg.restoreGState()

        // 4. Continuous vertex-by-vertex Play triangle <-> Twin Pause bars morph
        let t = min(1.08, max(-0.08, morph))
        let unit = discR * 0.88
        func lerp(_ a: CGPoint, _ b: CGPoint, _ k: CGFloat) -> CGPoint {
            CGPoint(x: a.x + (b.x - a.x) * k, y: a.y + (b.y - a.y) * k)
        }

        // Left polygon: left half of Play triangle -> Left Pause bar
        let playL: [CGPoint] = [
            CGPoint(x: -0.34, y: -0.48),
            CGPoint(x:  0.08, y: -0.24),
            CGPoint(x:  0.08, y:  0.24),
            CGPoint(x: -0.34, y:  0.48),
        ]
        let pauseL: [CGPoint] = [
            CGPoint(x: -0.36, y: -0.44),
            CGPoint(x: -0.10, y: -0.44),
            CGPoint(x: -0.10, y:  0.44),
            CGPoint(x: -0.36, y:  0.44),
        ]

        // Right polygon: right tip of Play triangle -> Right Pause bar
        let playR: [CGPoint] = [
            CGPoint(x: 0.05, y: -0.25),
            CGPoint(x: 0.48, y: -0.015),
            CGPoint(x: 0.48, y:  0.015),
            CGPoint(x: 0.05, y:  0.25),
        ]
        let pauseR: [CGPoint] = [
            CGPoint(x: 0.10, y: -0.44),
            CGPoint(x: 0.36, y: -0.44),
            CGPoint(x: 0.36, y:  0.44),
            CGPoint(x: 0.10, y:  0.44),
        ]

        let clampedT = min(1, max(0, t))
        // Subtle restrained rotational energy peaking mid-transition
        let rotAngle = sin(clampedT * .pi) * 0.14

        cg.saveGState()
        cg.translateBy(x: center.x, y: center.y)
        cg.rotate(by: rotAngle)

        func buildRoundedQuad(_ pts: [CGPoint], corner: CGFloat) -> CGMutablePath {
            let scaled = pts.map { CGPoint(x: $0.x * unit, y: $0.y * unit) }
            let path = CGMutablePath()
            let n = scaled.count
            for i in 0..<n {
                let prev = scaled[(i + n - 1) % n]
                let curr = scaled[i]
                let next = scaled[(i + 1) % n]
                if i == 0 {
                    path.move(to: CGPoint(x: (prev.x + curr.x) / 2, y: (prev.y + curr.y) / 2))
                }
                path.addArc(tangent1End: curr, tangent2End: next, radius: corner)
            }
            path.closeSubpath()
            return path
        }

        let leftQuad = zip(playL, pauseL).map { lerp($0, $1, t) }
        let rightQuad = zip(playR, pauseR).map { lerp($0, $1, t) }
        let cornerR = max(1.2, unit * (0.07 + 0.03 * clampedT))

        let glyphPath = CGMutablePath()
        glyphPath.addPath(buildRoundedQuad(leftQuad, corner: cornerR))
        glyphPath.addPath(buildRoundedQuad(rightQuad, corner: cornerR))

        cg.addPath(glyphPath)
        cg.clip()

        // Deep ink when paused -> luminous cobalt/ice-blue gradient when playing (Dinggao #163)
        let activeBlend = clampedT
        let topFill = blendColor(stage.uiInkPrimary, stage.uiFocalAccent, t: activeBlend)
        let botFill = blendColor(stage.uiInkPrimary, stage.uiFocalDeep, t: activeBlend)
        if let fillGrad = CGGradient(colorsSpace: space, colors: [topFill.cgColor, botFill.cgColor] as CFArray, locations: [0, 1]) {
            cg.drawLinearGradient(
                fillGrad,
                start: CGPoint(x: 0, y: -unit * 0.5),
                end: CGPoint(x: 0, y: unit * 0.5),
                options: [])
        }
        cg.restoreGState()
    }

    private func blendColor(_ a: UIColor, _ b: UIColor, t: CGFloat) -> UIColor {
        var ar: CGFloat = 0, ag: CGFloat = 0, ab: CGFloat = 0, aa: CGFloat = 0
        var br: CGFloat = 0, bg: CGFloat = 0, bb: CGFloat = 0, ba: CGFloat = 0
        a.getRed(&ar, green: &ag, blue: &ab, alpha: &aa)
        b.getRed(&br, green: &bg, blue: &bb, alpha: &ba)
        return UIColor(
            red: ar + (br - ar) * t,
            green: ag + (bg - ag) * t,
            blue: ab + (bb - ab) * t,
            alpha: aa + (ba - aa) * t
        )
    }
}

// MARK: - 2B-Aux. Accessible 44x44pt Transport Icon & Mute Slash Buttons

struct DinggaoTransportIconButton: View {
    let symbolName: String
    let label: String
    let large: Bool
    let action: () -> Void

    @Environment(\.dinggaoStage) private var stage
    @State private var pressed = false

    var body: some View {
        Button(action: action) {
            Image(systemName: symbolName)
                .font(.system(size: large ? 20 : 18, weight: .semibold))
                .foregroundColor(stage.inkPrimary)
                .frame(width: large ? 48 : 44, height: 44)
                .background(
                    Circle()
                        .fill(stage.inkPrimary.opacity(pressed ? 0.10 : 0.0))
                )
                .contentShape(Rectangle())
        }
        .buttonStyle(TactilePressButtonStyle(isPressed: $pressed))
        .accessibilityLabel(label)
    }
}

struct DinggaoMuteButton: View {
    let muted: Bool
    let action: () -> Void

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var pressed = false

    var body: some View {
        Button(action: action) {
            Image(systemName: muted ? "speaker.slash.fill" : "speaker.wave.2.fill")
                .font(.system(size: 16, weight: .semibold))
                .foregroundColor(muted ? stage.danger : stage.inkPrimary)
                .frame(width: 44, height: 44)
                .background(
                    Circle()
                        .fill(muted ? stage.danger.opacity(0.12) : stage.inkPrimary.opacity(pressed ? 0.10 : 0.0))
                )
                .contentShape(Rectangle())
        }
        .buttonStyle(TactilePressButtonStyle(isPressed: $pressed))
        .animation(reduceMotion ? nil : .spring(response: 0.28, dampingFraction: 0.78), value: muted)
        .accessibilityLabel(muted ? "取消静音" : "静音")
        .accessibilityValue(muted ? "已静音" : "有声")
    }
}

// MARK: - 2C-Left. Dinggao #08 Precision Magnetic Vernier Seek Bar (60fps Exponential Damping)

/// Native iOS 15+ 60fps realization of Dinggao #08 (Precision Magnetic Vernier Scrubber)
/// adapted as a media playback progress scrubber with 44pt hit height, Gaussian focus tick
/// elongation around the active needle, exponential drag damping, and tabular time readout.
struct DinggaoVernierSeekBar: View {
    let positionMs: Double
    let durationMs: Double
    let canSeek: Bool
    let commit: (Int) -> Void

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var dragFraction: Double?
    @GestureState private var isDragging = false

    private var safeDuration: Double { max(1, durationMs) }
    private var liveFraction: Double { min(1, max(0, positionMs / safeDuration)) }
    private var activeFraction: Double { dragFraction ?? liveFraction }

    private func spokenTime(_ ms: Double) -> String {
        let seconds = max(0, Int(exactly: (ms / 1000).rounded(.down)) ?? 0)
        return seconds < 60 ? "\(seconds) 秒" : "\(seconds / 60) 分 \(seconds % 60) 秒"
    }

    private func formatTime(_ ms: Double) -> String {
        let totalSec = max(0, Int(exactly: (ms / 1000.0).rounded(.down)) ?? 0)
        return String(format: "%d:%02d", totalSec / 60, totalSec % 60)
    }

    var body: some View {
        VStack(spacing: 2) {
            GeometryReader { geo in
                let width = max(1, geo.size.width)
                let padX: CGFloat = 6
                let usable = max(1, width - padX * 2)
                let needleX = padX + usable * CGFloat(activeFraction)

                ZStack(alignment: .leading) {
                    VernierSeekRepresentable(
                        targetFraction: activeFraction,
                        isDragging: dragFraction != nil,
                        canSeek: canSeek,
                        stage: stage,
                        reduceMotion: reduceMotion
                    )

                    if let dragFraction {
                        Text(formatTime(dragFraction * safeDuration))
                            .font(.system(size: 12, weight: .semibold, design: .monospaced))
                            .monospacedDigit()
                            .foregroundColor(stage.inkPrimary)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 4)
                            .dinggaoChrome(cornerRadius: 8, elevated: true)
                            .position(x: min(max(30, needleX), max(30, width - 30)), y: -12)
                            .allowsHitTesting(false)
                    }
                }
                .frame(width: width, height: 44)
                .contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .updating($isDragging) { _, active, _ in active = true }
                        .onChanged { value in
                            guard canSeek else { return }
                            let f = min(1, max(0, Double((value.location.x - padX) / usable)))
                            dragFraction = f
                        }
                        .onEnded { _ in
                            if canSeek, let f = dragFraction,
                                let targetMs = Int(exactly: (f * safeDuration).rounded())
                            {
                                commit(targetMs)
                            }
                            dragFraction = nil
                        }
                )
                .onChange(of: isDragging) { active in
                    if !active { dragFraction = nil }
                }
            }
            .frame(height: 44)
            .reservesPanelDrag()

            HStack {
                Text(formatTime(activeFraction * safeDuration))
                Spacer()
                Text(formatTime(safeDuration))
            }
            .panelFont(size: 11.5, weight: .medium, design: .monospaced)
            .monospacedDigit()
            .foregroundColor(stage.inkSecondary)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("播放进度")
        .accessibilityValue("\(spokenTime(activeFraction * safeDuration))，共 \(spokenTime(safeDuration))")
        .accessibilityHint(canSeek ? "每次调整 5 秒" : "当前播放器不支持跳转")
        .accessibilityAdjustableAction { direction in
            guard canSeek else { return }
            let next = min(safeDuration, max(0, activeFraction * safeDuration + (direction == .increment ? 5000 : -5000)))
            if let ms = Int(exactly: next.rounded()) { commit(ms) }
        }
        .disabled(!canSeek)
    }
}

private struct VernierSeekRepresentable: UIViewRepresentable {
    let targetFraction: Double
    let isDragging: Bool
    let canSeek: Bool
    let stage: DinggaoStage
    let reduceMotion: Bool

    func makeUIView(context: Context) -> VernierSeekUIView {
        let v = VernierSeekUIView()
        v.backgroundColor = .clear
        v.isOpaque = false
        v.isUserInteractionEnabled = false
        return v
    }

    func updateUIView(_ uiView: VernierSeekUIView, context: Context) {
        uiView.apply(
            targetFraction: CGFloat(targetFraction),
            isDragging: isDragging,
            canSeek: canSeek,
            stage: stage,
            reduceMotion: reduceMotion
        )
    }
}

final class VernierSeekUIView: UIView {
    private var currentFraction: CGFloat = 0
    private var targetFraction: CGFloat = 0
    private var dragBoost: CGFloat = 0
    private var isDragging = false
    private var canSeek = true
    private var hasInitialized = false
    private var stage = DinggaoStage.resolve(themeName: "default", systemScheme: .dark)
    private var reduceMotion = false

    private var displayLink: CADisplayLink?
    private var lastFrameTime: CFTimeInterval = 0

    deinit { stopLink() }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil { stopLink() } else { ensureLinkIfNeeded() }
    }

    func apply(targetFraction: CGFloat, isDragging: Bool, canSeek: Bool, stage: DinggaoStage, reduceMotion: Bool) {
        self.targetFraction = min(1, max(0, targetFraction))
        self.isDragging = isDragging
        self.canSeek = canSeek
        self.stage = stage
        self.reduceMotion = reduceMotion
        if !hasInitialized || reduceMotion {
            hasInitialized = true
            currentFraction = self.targetFraction
            dragBoost = isDragging ? 1.0 : 0.0
        }
        setNeedsDisplay()
        ensureLinkIfNeeded()
    }

    private var needsAnimation: Bool {
        guard !reduceMotion else { return false }
        let targetBoost: CGFloat = isDragging ? 1.0 : 0.0
        return abs(currentFraction - targetFraction) > 0.0004 || abs(dragBoost - targetBoost) > 0.005
    }

    private func ensureLinkIfNeeded() {
        guard window != nil, needsAnimation else {
            stopLink()
            return
        }
        guard displayLink == nil else { return }
        let proxy = MediaDisplayLinkProxy(target: self, selector: #selector(step(_:)))
        let link = CADisplayLink(target: proxy, selector: #selector(MediaDisplayLinkProxy.tick(_:)))
        if #available(iOS 15.0, *) {
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: 60, preferred: 60)
        } else {
            link.preferredFramesPerSecond = 60
        }
        link.add(to: .main, forMode: .common)
        displayLink = link
        lastFrameTime = 0
    }

    private func stopLink() {
        displayLink?.invalidate()
        displayLink = nil
        lastFrameTime = 0
    }

    @objc private func step(_ link: CADisplayLink) {
        let now = link.timestamp
        let dt = lastFrameTime == 0 ? CGFloat(1.0 / 60.0) : CGFloat(min(1.0 / 30.0, max(1.0 / 120.0, now - lastFrameTime)))
        lastFrameTime = now

        // Dinggao exponential damping: fast flicks track cleanly without jumping
        let alpha = 1.0 - exp(-dt * (isDragging ? 20.0 : 12.0))
        currentFraction += (targetFraction - currentFraction) * alpha
        let targetBoost: CGFloat = isDragging ? 1.0 : 0.0
        dragBoost += (targetBoost - dragBoost) * (1.0 - exp(-dt * 15.0))

        if abs(currentFraction - targetFraction) < 0.0004 { currentFraction = targetFraction }
        if abs(dragBoost - targetBoost) < 0.005 { dragBoost = targetBoost }

        setNeedsDisplay()
        if !needsAnimation { stopLink() }
    }

    override func draw(_ rect: CGRect) {
        guard let cg = UIGraphicsGetCurrentContext(), bounds.width > 20 else { return }
        let padX: CGFloat = 6
        let usable = max(1, bounds.width - padX * 2)
        let midY = bounds.midY
        let needleX = padX + usable * currentFraction
        let space = CGColorSpaceCreateDeviceRGB()

        // 1. Fine architectural vernier graduation ticks (every 5th tick elongated, faded at edges,
        //    Gaussian focus elongation around active playback needle — zero foggy glow aura)
        let tickSpacing: CGFloat = 6.5
        let tickCount = max(15, Int(usable / tickSpacing))
        let stepX = usable / CGFloat(tickCount)
        let sigma: CGFloat = 22.0 + dragBoost * 8.0

        for i in 0...tickCount {
            let x = padX + CGFloat(i) * stepX
            let norm = CGFloat(i) / CGFloat(tickCount)
            let edgeFade = min(1.0, min(norm, 1.0 - norm) / 0.10)
            let major = i % 5 == 0
            let dx = x - needleX
            let focus = exp(-(dx * dx) / (2.0 * sigma * sigma))

            let baseH: CGFloat = major ? 10.5 : 5.5
            let focusLift: CGFloat = focus * (7.0 + dragBoost * 4.5)
            let tickH = baseH + focusLift
            let passed = x <= needleX + 0.5

            let baseAlpha: CGFloat = (major ? 0.42 : 0.20) * edgeFade
            let color: UIColor
            if focus > 0.12 {
                let accentAlpha = min(1.0, baseAlpha + focus * (0.68 + dragBoost * 0.22))
                color = stage.uiFocalAccent.withAlphaComponent(accentAlpha)
            } else if passed {
                color = stage.uiFocalAccent.withAlphaComponent(min(0.65, baseAlpha * 1.15))
            } else {
                color = stage.uiInkSecondary.withAlphaComponent(baseAlpha)
            }

            let w: CGFloat = major ? 1.25 : 0.9
            let tickRect = CGRect(x: x - w / 2, y: midY - tickH / 2, width: w, height: tickH)
            let path = UIBezierPath(roundedRect: tickRect, cornerRadius: w / 2).cgPath
            cg.addPath(path)
            cg.setFillColor(color.cgColor)
            cg.fillPath()
        }

        // 3. Crisp center elapsed rail hairline connecting origin to active needle
        let railH: CGFloat = 1.8
        let elapsedW = max(0, needleX - padX)
        if elapsedW > 1 {
            let railRect = CGRect(x: padX, y: midY - railH / 2, width: elapsedW, height: railH)
            cg.saveGState()
            cg.addPath(UIBezierPath(roundedRect: railRect, cornerRadius: railH / 2).cgPath)
            cg.clip()
            let colors: [CGColor] = [
                stage.uiFocalDeep.withAlphaComponent(0.35).cgColor,
                stage.uiFocalAccent.cgColor,
            ]
            if let grad = CGGradient(colorsSpace: space, colors: colors as CFArray, locations: [0, 1]) {
                cg.drawLinearGradient(
                    grad,
                    start: CGPoint(x: railRect.minX, y: midY),
                    end: CGPoint(x: railRect.maxX, y: midY),
                    options: [])
            }
            cg.restoreGState()
        }

        // 4. Precision center needle + specular cool-white top cap dot (matching Dinggao #08)
        let needleH: CGFloat = 20.0 + dragBoost * 5.0
        let needleRect = CGRect(x: needleX - 1.1, y: midY - needleH / 2, width: 2.2, height: needleH)
        cg.addPath(UIBezierPath(roundedRect: needleRect, cornerRadius: 1.1).cgPath)
        cg.setFillColor(stage.uiFocalAccent.cgColor)
        cg.fillPath()

        let capR: CGFloat = 2.6 + dragBoost * 0.8
        let capCenter = CGPoint(x: needleX, y: midY - needleH / 2 - capR - 1.5)
        cg.setFillColor((stage.isDark ? stage.uiFocalGlow : stage.uiFocalAccent).cgColor)
        cg.fillEllipse(in: CGRect(x: capCenter.x - capR, y: capCenter.y - capR, width: capR * 2, height: capR * 2))
    }
}

// MARK: - 2C-Right. Dinggao #303 Native Metal Liquid Glass Precision Slider (60fps + RGB Dispersion)

private struct LiquidSliderUniforms {
    var viewSize: SIMD2<Float>
    var trackOrigin: SIMD2<Float>
    var trackSize: SIMD2<Float>
    var thumbCenterX: Float
    var thumbCenterY: Float
    var thumbHalfW: Float
    var thumbHalfH: Float
    var stretchX: Float
    var squashY: Float
    var pressAmount: Float
    var isDark: Float
    var highContrast: Float
    var muted: Float
}

/// Native Metal (iOS 15+ / Apple A8 `half`-precision) realization of Dinggao #303
/// (WebGL2 Liquid Glass Precision Slider):
/// - Offscreen pre-rendered 21-tick cobalt track uploaded via `replaceRegion` only when changed
/// - True convex capsule refraction + RGB 1.12 / 1.00 / 0.88 chromatic dispersion
/// - Velocity-coupled elastic stretch (+22% X / -6% Y) and exponential damping at locked 60fps
/// - Auto-pauses `MTKView` immediately when settled for 0% idle GPU power on iPad mini 4
/// - Automatic opaque CoreGraphics fallback when Reduce Transparency is on or Metal unavailable
struct DinggaoLiquidGlassVolumeSlider: View {
    let value: Double
    let muted: Bool
    let enabled: Bool
    let commit: (Int) -> Void

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var dragLevel: Double?
    @GestureState private var isDragging = false

    private var activeLevel: Double { min(100, max(0, dragLevel ?? value)) }
    private var activeFraction: Double { activeLevel / 100.0 }

    var body: some View {
        GeometryReader { geo in
            let width = max(44, geo.size.width)
            let thumbHalfW: CGFloat = min(22, max(16, width * 0.11))
            let padX = thumbHalfW + 4
            let usable = max(1, width - padX * 2)
            let thumbX = padX + usable * CGFloat(activeFraction)

            ZStack(alignment: .leading) {
                if stage.reduceTransparency {
                    AccessibleFallbackVolumeSlider(
                        fraction: activeFraction,
                        muted: muted,
                        stage: stage
                    )
                } else {
                    MetalLiquidSliderRepresentable(
                        targetFraction: activeFraction,
                        isDragging: dragLevel != nil,
                        muted: muted,
                        stage: stage,
                        reduceMotion: reduceMotion
                    )
                }

                if let dragLevel {
                    Text("\(Int(dragLevel.rounded()))%")
                        .font(.system(size: 12, weight: .semibold, design: .monospaced))
                        .monospacedDigit()
                        .foregroundColor(stage.inkPrimary)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .dinggaoChrome(cornerRadius: 8, elevated: true)
                        .position(x: min(max(26, thumbX), max(26, width - 26)), y: -12)
                        .allowsHitTesting(false)
                }
            }
            .frame(width: width, height: 44)
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .updating($isDragging) { _, active, _ in active = true }
                    .onChanged { v in
                        guard enabled else { return }
                        let f = min(1, max(0, Double((v.location.x - padX) / usable)))
                        dragLevel = f * 100.0
                    }
                    .onEnded { _ in
                        if enabled, let dragLevel, let rounded = Int(exactly: dragLevel.rounded()) {
                            commit(rounded)
                        }
                        dragLevel = nil
                    }
            )
            .onChange(of: isDragging) { active in
                if !active { dragLevel = nil }
            }
        }
        .frame(height: 44)
        .reservesPanelDrag()
        .opacity(enabled ? 1.0 : 0.42)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("电脑音量")
        .accessibilityValue(muted ? "已静音，\(Int(activeLevel.rounded()))%" : "\(Int(activeLevel.rounded()))%")
        .accessibilityAdjustableAction { direction in
            guard enabled else { return }
            let next = min(100, max(0, activeLevel + (direction == .increment ? 5 : -5)))
            if let rounded = Int(exactly: next.rounded()) { commit(rounded) }
        }
        .disabled(!enabled)
    }
}

/// High-contrast opaque fallback when Reduce Transparency is enabled (`liquid-glass.md › Review checklist`).
private struct AccessibleFallbackVolumeSlider: View {
    let fraction: Double
    let muted: Bool
    let stage: DinggaoStage

    var body: some View {
        GeometryReader { geo in
            let w = max(20, geo.size.width)
            let trackH: CGFloat = 14
            let thumbW: CGFloat = 30
            let thumbH: CGFloat = 24
            let usable = max(1, w - thumbW)
            let x = usable * CGFloat(fraction)
            ZStack(alignment: .leading) {
                Capsule(style: .continuous)
                    .fill(stage.insetSurface)
                    .frame(height: trackH)
                    .overlay(Capsule(style: .continuous).strokeBorder(stage.hairline, lineWidth: 1))
                Capsule(style: .continuous)
                    .fill(muted ? stage.danger.opacity(0.65) : stage.focalAccent)
                    .frame(width: max(trackH, x + thumbW / 2), height: trackH)
                Capsule(style: .continuous)
                    .fill(stage.elevatedSurface)
                    .frame(width: thumbW, height: thumbH)
                    .overlay(Capsule(style: .continuous).strokeBorder(stage.inkPrimary.opacity(0.65), lineWidth: 1.4))
                    .offset(x: x)
            }
            .frame(height: geo.size.height)
        }
    }
}

private struct MetalLiquidSliderRepresentable: UIViewRepresentable {
    let targetFraction: Double
    let isDragging: Bool
    let muted: Bool
    let stage: DinggaoStage
    let reduceMotion: Bool

    func makeUIView(context: Context) -> MetalLiquidSliderView {
        MetalLiquidSliderView()
    }

    func updateUIView(_ uiView: MetalLiquidSliderView, context: Context) {
        uiView.apply(
            targetFraction: CGFloat(targetFraction),
            isDragging: isDragging,
            muted: muted,
            stage: stage,
            reduceMotion: reduceMotion
        )
    }
}

private enum DinggaoLiquidSliderShader {
    static let source = """
    #include <metal_stdlib>
    using namespace metal;

    struct LiquidSliderUniforms {
        float2 viewSize;
        float2 trackOrigin;
        float2 trackSize;
        float  thumbCenterX;
        float  thumbCenterY;
        float  thumbHalfW;
        float  thumbHalfH;
        float  stretchX;
        float  squashY;
        float  pressAmount;
        float  isDark;
        float  highContrast;
        float  muted;
    };

    struct VertexOut {
        float4 position [[position]];
        float2 uv;
    };

    vertex VertexOut liquidSliderVertex(uint vid [[vertex_id]]) {
        constexpr float2 pos[4] = {
            float2(-1.0, -1.0),
            float2( 1.0, -1.0),
            float2(-1.0,  1.0),
            float2( 1.0,  1.0)
        };
        constexpr float2 uv[4] = {
            float2(0.0, 1.0),
            float2(1.0, 1.0),
            float2(0.0, 0.0),
            float2(1.0, 0.0)
        };
        VertexOut out;
        out.position = float4(pos[vid], 0.0, 1.0);
        out.uv = uv[vid];
        return out;
    }

    inline half sdRoundBox(half2 p, half2 halfSize, half radius) {
        half2 q = abs(p) - halfSize + radius;
        return length(max(q, half2(0.0h))) + min(max(q.x, q.y), 0.0h) - radius;
    }

    inline half4 sampleTrack(texture2d<half> trackTex, sampler s, float2 pt, constant LiquidSliderUniforms& u) {
        float2 uv = (pt - u.trackOrigin) / max(u.trackSize, float2(1.0));
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
            return half4(0.0h);
        }
        return trackTex.sample(s, uv);
    }

    fragment half4 liquidSliderFragment(
        VertexOut in [[stage_in]],
        texture2d<half> trackTex [[texture(0)]],
        constant LiquidSliderUniforms& u [[buffer(0)]]
    ) {
        constexpr sampler s(coord::normalized, address::clamp_to_edge, filter::linear);

        float2 pt = in.uv * u.viewSize;
        half4 bg = sampleTrack(trackTex, s, pt, u);

        half2 halfExt = half2(half(u.thumbHalfW * u.stretchX), half(u.thumbHalfH * u.squashY));
        half cornerR = min(halfExt.x, halfExt.y);
        half2 rel = half2(pt - float2(u.thumbCenterX, u.thumbCenterY));
        half dist = sdRoundBox(rel, halfExt, cornerR);

        half aa = 0.85h;
        half lensMask = 1.0h - smoothstep(-aa, aa, dist);

        half2 shadowRel = rel - half2(0.0h, half(u.isDark > 0.5 ? 3.0 : 3.5));
        half shadowDist = sdRoundBox(shadowRel, halfExt * half2(0.96h, 0.94h), cornerR * 0.94h);
        half ambientShadow = exp(-max(shadowDist, 0.0h) * (u.isDark > 0.5 ? 0.24h : 0.28h))
            * (u.isDark > 0.5 ? 0.52h : 0.16h);

        half causticDist = sdRoundBox(rel - half2(0.0h, 1.5h), halfExt * half2(1.06h, 1.02h), cornerR);
        half pressMix = clamp(half(u.pressAmount), 0.0h, 1.0h);
        // Transient Liquid Glass: optical caustic & refraction emerge smoothly during active drag (liquid-glass.md)
        half causticAlpha = exp(-max(causticDist, 0.0h) * 0.16h)
            * (u.muted > 0.5 ? 0.04h : (u.isDark > 0.5 ? 0.22h : 0.12h))
            * pressMix;

        half3 causticColor = (u.muted > 0.5)
            ? half3(0.937h, 0.267h, 0.267h)
            : (u.isDark > 0.5 ? half3(0.220h, 0.741h, 0.973h) : half3(0.145h, 0.388h, 0.922h));

        half3 shadowTint = u.isDark > 0.5 ? half3(0.0h, 0.0h, 0.0h) : half3(0.059h, 0.090h, 0.165h);
        half4 outside = bg;
        half shA = ambientShadow * (1.0h - lensMask);
        outside.rgb = outside.rgb * (1.0h - shA) + shadowTint * shA;
        outside.a = shA + outside.a * (1.0h - shA);

        half cA = causticAlpha * (1.0h - lensMask);
        outside.rgb += causticColor * cA;
        outside.a = clamp(outside.a + cA * 0.65h, 0.0h, 1.0h);

        if (lensMask <= 0.001h) {
            return outside;
        }

        half2 normP = clamp(rel / max(halfExt, half2(1.0h)), half2(-1.0h), half2(1.0h));
        half edgeProximity = clamp(1.0h + dist / max(cornerR, 1.0h), 0.0h, 1.0h);
        half rimCurve = pow(edgeProximity, 1.65h);

        half2 gradDir = normalize(normP + half2(1e-4h, 0.0h));
        half nz = sqrt(max(0.04h, 1.0h - clamp(dot(normP * 0.88h, normP * 0.88h), 0.0h, 0.96h)));

        float refractStrength = (3.0f + u.pressAmount * 1.8f) * float(rimCurve);
        float magnifyFactor = 0.84f;
        float2 centerBase = float2(u.thumbCenterX, u.thumbCenterY) + float2(rel) * magnifyFactor;
        float2 refractVec = float2(gradDir) * refractStrength;

        // Physical chromatic dispersion (crown glass Cauchy order: B bends slightly more than R)
        half4 sampleR = sampleTrack(trackTex, s, centerBase - refractVec * 0.88f, u);
        half4 sampleG = sampleTrack(trackTex, s, centerBase - refractVec * 1.00f, u);
        half4 sampleB = sampleTrack(trackTex, s, centerBase - refractVec * 1.12f, u);

        half3 stageBase = (u.isDark > 0.5)
            ? half3(0.043h, 0.055h, 0.078h)
            : half3(0.985h, 0.990h, 0.998h);

        half3 refracted;
        refracted.r = sampleR.r + stageBase.r * (1.0h - sampleR.a);
        refracted.g = sampleG.g + stageBase.g * (1.0h - sampleG.a);
        refracted.b = sampleB.b + stageBase.b * (1.0h - sampleB.a);

        half3 glassBody = mix(
            refracted,
            (u.isDark > 0.5 ? half3(0.88h, 0.95h, 1.0h) : half3(1.0h, 1.0h, 1.0h)),
            (u.isDark > 0.5 ? 0.14h : 0.28h)
        );

        half fresnel = pow(clamp(1.0h - nz, 0.0h, 1.0h), 2.2h);
        // NOTE: MSL smoothstep strictly requires edge0 < edge1.
        half topMask = (1.0h - smoothstep(-0.85h, 0.15h, normP.y))
            * (1.0h - smoothstep(-0.65h, 0.65h, normP.x * 0.45h));
        half bottomMask = smoothstep(-0.15h, 0.90h, normP.y);
        half hairlineRim = smoothstep(-2.0h, -0.35h, dist) * (1.0h - smoothstep(-0.35h, 0.35h, dist));

        half2 crescentP = half2(normP.x * 0.82h, (normP.y + 0.42h) * 2.1h);
        half crescent = exp(-dot(crescentP, crescentP) * 3.4h) * (u.isDark > 0.5 ? 0.24h : 0.38h);

        // Combine specular + crescent scalar intensity before tinting (avoids an Apple Silicon AGX
        // compiler FMA miscompile when adding multiple `half3(..., 1.0h) * scalar` terms).
        half specEnergy = topMask * (0.34h + 0.36h * fresnel)
            + hairlineRim * (u.isDark > 0.5 ? 0.58h : 0.85h) * topMask
            + crescent;
        half bounceEnergy = bottomMask * fresnel * (u.isDark > 0.5 ? 0.52h : 0.30h);

        half3 glassRGB = half3(
            glassBody.r + specEnergy * 0.96h + causticColor.r * bounceEnergy,
            glassBody.g + specEnergy * 0.99h + causticColor.g * bounceEnergy,
            glassBody.b + specEnergy + causticColor.b * bounceEnergy
        );

        half borderAlpha = hairlineRim * half(u.highContrast > 0.5 ? 0.55 : (u.isDark > 0.5 ? 0.34 : 0.22));
        half3 borderColor = u.isDark > 0.5 ? half3(0.95h, 0.98h, 1.0h) : half3(0.06h, 0.09h, 0.17h);
        glassRGB = mix(glassRGB, borderColor, borderAlpha * (1.0h - topMask * 0.55h));

        // Calm matte tactile knob at rest; full Liquid Glass refraction + chromatic dispersion transiently while dragging
        half3 restingBody = u.isDark > 0.5 ? half3(0.102h, 0.133h, 0.196h) : half3(1.0h, 1.0h, 1.0h);
        half3 restingRGB = mix(restingBody, borderColor, borderAlpha);
        half3 finalRGB = mix(restingRGB, clamp(glassRGB, half3(0.0h), half3(1.0h)), pressMix);

        half4 lensColor = half4(finalRGB, 1.0h);
        return mix(outside, lensColor, lensMask);
    }
    """
}

final class MetalLiquidSliderView: UIView, MTKViewDelegate {
    private static let sharedDevice: MTLDevice? = MTLCreateSystemDefaultDevice()
    private static let sharedQueue: MTLCommandQueue? = sharedDevice?.makeCommandQueue()
    private static let sharedPipeline: MTLRenderPipelineState? = {
        guard let device = sharedDevice else { return nil }
        let library = (try? device.makeLibrary(source: DinggaoLiquidSliderShader.source, options: nil))
            ?? device.makeDefaultLibrary()
        guard let library,
            let vert = library.makeFunction(name: "liquidSliderVertex"),
            let frag = library.makeFunction(name: "liquidSliderFragment")
        else { return nil }
        let desc = MTLRenderPipelineDescriptor()
        desc.vertexFunction = vert
        desc.fragmentFunction = frag
        desc.colorAttachments[0].pixelFormat = .bgra8Unorm
        desc.colorAttachments[0].isBlendingEnabled = false
        return try? device.makeRenderPipelineState(descriptor: desc)
    }()

    private var mtkView: MTKView?
    private var trackTexture: MTLTexture?
    private var trackPixelBuffer: [UInt8] = []
    private var trackTexWidth = 0
    private var trackTexHeight = 0

    private var currentFraction: CGFloat = 0.5
    private var targetFraction: CGFloat = 0.5
    private var velocity: CGFloat = 0
    private var pressAmount: CGFloat = 0
    private var isDragging = false
    private var muted = false
    private var hasInitialized = false
    private var stage = DinggaoStage.resolve(themeName: "default", systemScheme: .dark)
    private var reduceMotion = false
    private var lastFrameTime: CFTimeInterval = 0
    private var lastRenderedFillPx: Int = -1
    private var lastTrackStage: DinggaoStage?
    private var lastTrackMuted: Bool?

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
        isUserInteractionEnabled = false
        setupMetalIfAvailable()
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    private func setupMetalIfAvailable() {
        guard let device = Self.sharedDevice, Self.sharedPipeline != nil else { return }
        let mtk = MTKView(frame: bounds, device: device)
        mtk.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        mtk.colorPixelFormat = .bgra8Unorm
        mtk.clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)
        mtk.framebufferOnly = true
        mtk.isOpaque = false
        mtk.backgroundColor = .clear
        mtk.layer.isOpaque = false
        mtk.enableSetNeedsDisplay = false
        mtk.isPaused = true
        mtk.preferredFramesPerSecond = 60
        mtk.delegate = self
        addSubview(mtk)
        mtkView = mtk
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            mtkView?.isPaused = true
        } else {
            mtkView?.contentScaleFactor = window?.screen.scale ?? UIScreen.main.scale
            requestRender()
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        mtkView?.frame = bounds
        rebuildTrackTextureIfNeeded(force: true)
        requestRender()
    }

    func apply(targetFraction: CGFloat, isDragging: Bool, muted: Bool, stage: DinggaoStage, reduceMotion: Bool) {
        self.targetFraction = min(1, max(0, targetFraction))
        self.isDragging = isDragging
        self.muted = muted
        self.stage = stage
        self.reduceMotion = reduceMotion

        if !hasInitialized || reduceMotion {
            hasInitialized = true
            currentFraction = self.targetFraction
            velocity = 0
            pressAmount = isDragging ? 1.0 : 0.0
        }

        if mtkView == nil {
            setNeedsDisplay()
            return
        }
        requestRender()
    }

    private var needsContinuousFrames: Bool {
        guard !reduceMotion else { return false }
        let targetPress: CGFloat = isDragging ? 1.0 : 0.0
        return abs(currentFraction - targetFraction) > 0.0005
            || abs(velocity) > 0.004
            || abs(pressAmount - targetPress) > 0.005
    }

    private func requestRender() {
        guard window != nil else {
            mtkView?.isPaused = true
            return
        }
        guard let mtkView else {
            setNeedsDisplay()
            return
        }
        if needsContinuousFrames {
            if mtkView.isPaused {
                lastFrameTime = 0
                mtkView.isPaused = false
            }
        } else {
            mtkView.isPaused = true
            mtkView.draw()
        }
    }

    // MARK: - Offscreen 21-Tick Track Texture (Zero Per-Frame Heap Allocation)

    private func trackGeometry() -> (origin: CGPoint, size: CGSize, thumbHalfW: CGFloat, thumbHalfH: CGFloat) {
        let w = max(24, bounds.width)
        let h = max(24, bounds.height)
        let thumbHalfW = min(21, max(15, w * 0.105))
        let thumbHalfH: CGFloat = 12.5
        let trackH: CGFloat = 16.0
        let insetX: CGFloat = 4.0
        let trackW = max(16, w - insetX * 2)
        let origin = CGPoint(x: insetX, y: (h - trackH) / 2.0)
        return (origin, CGSize(width: trackW, height: trackH), thumbHalfW, thumbHalfH)
    }

    private func rebuildTrackTextureIfNeeded(force: Bool = false) {
        guard let device = Self.sharedDevice, bounds.width > 16, bounds.height > 16 else { return }
        let scale = window?.screen.scale ?? UIScreen.main.scale
        let geom = trackGeometry()
        let pxW = max(16, Int((geom.size.width * scale).rounded()))
        let pxH = max(8, Int((geom.size.height * scale).rounded()))

        let usableTrack = max(1, geom.size.width - geom.thumbHalfW * 2)
        let thumbCenterXInTrack = geom.thumbHalfW + usableTrack * currentFraction
        let fillPx = Int((thumbCenterXInTrack * scale).rounded())

        let sizeChanged = pxW != trackTexWidth || pxH != trackTexHeight || trackTexture == nil
        let styleChanged = lastTrackStage != stage || lastTrackMuted != muted
        guard force || sizeChanged || styleChanged || fillPx != lastRenderedFillPx else { return }

        lastRenderedFillPx = fillPx
        lastTrackStage = stage
        lastTrackMuted = muted

        if sizeChanged {
            trackTexWidth = pxW
            trackTexHeight = pxH
            trackPixelBuffer = [UInt8](repeating: 0, count: pxW * pxH * 4)
            let desc = MTLTextureDescriptor.texture2DDescriptor(
                pixelFormat: .bgra8Unorm, width: pxW, height: pxH, mipmapped: false)
            desc.usage = [.shaderRead]
            desc.storageMode = .shared
            trackTexture = device.makeTexture(descriptor: desc)
        }

        guard let texture = trackTexture else { return }
        let bytesPerRow = pxW * 4
        trackPixelBuffer.withUnsafeMutableBytes { raw in
            guard let base = raw.baseAddress,
                let space = CGColorSpace(name: CGColorSpace.sRGB),
                let cg = CGContext(
                    data: base,
                    width: pxW,
                    height: pxH,
                    bitsPerComponent: 8,
                    bytesPerRow: bytesPerRow,
                    space: space,
                    bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
                )
            else { return }

            cg.clear(CGRect(x: 0, y: 0, width: pxW, height: pxH))
            cg.translateBy(x: 0, y: CGFloat(pxH))
            cg.scaleBy(x: scale, y: -scale)

            let trackRect = CGRect(origin: .zero, size: geom.size)
            let r = geom.size.height / 2.0
            let pillPath = UIBezierPath(roundedRect: trackRect, cornerRadius: r).cgPath

            // 1. Recessed track fill
            cg.saveGState()
            cg.addPath(pillPath)
            cg.clip()
            let baseFill = stage.isDark ? stage.uiInsetSurface : UIColor(panelHex: "EEF1F6")
            cg.setFillColor(baseFill.cgColor)
            cg.fill(trackRect)

            // 2. Active cobalt -> ice-blue fill up to thumb center
            let fillW = max(r, min(geom.size.width, thumbCenterXInTrack))
            let activeRect = CGRect(x: 0, y: 0, width: fillW, height: geom.size.height)
            let activeColors: [CGColor]
            if muted {
                activeColors = [
                    stage.uiDanger.withAlphaComponent(0.55).cgColor,
                    stage.uiDanger.withAlphaComponent(0.85).cgColor,
                ]
            } else if stage.isDark {
                activeColors = [
                    stage.uiFocalDeep.cgColor,
                    stage.uiFocalAccent.cgColor,
                    stage.uiFocalGlow.withAlphaComponent(0.90).cgColor,
                ]
            } else {
                activeColors = [
                    UIColor(panelHex: "1D4ED8").cgColor,
                    UIColor(panelHex: "2563EB").cgColor,
                    UIColor(panelHex: "38BDF8").cgColor,
                ]
            }
            if let grad = CGGradient(
                colorsSpace: space,
                colors: activeColors as CFArray,
                locations: activeColors.count == 3 ? [0, 0.72, 1] : [0, 1]
            ) {
                cg.saveGState()
                cg.clip(to: activeRect)
                cg.drawLinearGradient(
                    grad,
                    start: CGPoint(x: 0, y: geom.size.height / 2),
                    end: CGPoint(x: fillW, y: geom.size.height / 2),
                    options: [])
                cg.restoreGState()
            }

            // 3. 21 precision micro-ticks (every 5th tick elongated & brighter — exact Dinggao #303)
            let tickPad = r * 0.92
            let tickSpan = max(1, geom.size.width - tickPad * 2)
            for i in 0..<21 {
                let x = tickPad + tickSpan * CGFloat(i) / 20.0
                let major = i % 5 == 0
                let tickH: CGFloat = major ? geom.size.height * 0.56 : geom.size.height * 0.30
                let tickW: CGFloat = major ? 1.15 : 0.85
                let filled = x <= fillW
                let tickColor: UIColor
                if filled {
                    tickColor = UIColor.white.withAlphaComponent(major ? 0.86 : 0.42)
                } else {
                    tickColor = (stage.isDark ? UIColor.white : UIColor(panelHex: "0F172A"))
                        .withAlphaComponent(major ? 0.36 : 0.18)
                }
                let tRect = CGRect(x: x - tickW / 2, y: (geom.size.height - tickH) / 2, width: tickW, height: tickH)
                cg.addPath(UIBezierPath(roundedRect: tRect, cornerRadius: tickW / 2).cgPath)
                cg.setFillColor(tickColor.cgColor)
                cg.fillPath()
            }
            cg.restoreGState()

            // 4. Crisp 1px inner track bezel stroke
            cg.saveGState()
            cg.addPath(pillPath)
            let stroke = stage.isDark
                ? UIColor.white.withAlphaComponent(stage.increasedContrast ? 0.22 : 0.10)
                : UIColor(panelHex: "0F172A").withAlphaComponent(stage.increasedContrast ? 0.22 : 0.09)
            cg.setStrokeColor(stroke.cgColor)
            cg.setLineWidth(0.9)
            cg.strokePath()
            cg.restoreGState()
        }

        texture.replace(
            region: MTLRegionMake2D(0, 0, pxW, pxH),
            mipmapLevel: 0,
            withBytes: trackPixelBuffer,
            bytesPerRow: bytesPerRow
        )
    }

    // MARK: - MTKViewDelegate (60fps Metal Fragment Render)

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {
        rebuildTrackTextureIfNeeded(force: true)
    }

    func draw(in view: MTKView) {
        guard bounds.width > 16, bounds.height > 16,
            let pipeline = Self.sharedPipeline,
            let queue = Self.sharedQueue
        else { return }

        // Advance exponential damping + velocity-coupled elastic deformation
        let now = CACurrentMediaTime()
        let dt: CGFloat
        if lastFrameTime == 0 || view.isPaused {
            dt = 1.0 / 60.0
        } else {
            dt = CGFloat(min(1.0 / 30.0, max(1.0 / 120.0, now - lastFrameTime)))
        }
        lastFrameTime = now

        if !reduceMotion {
            let prev = currentFraction
            let alpha = 1.0 - exp(-dt * (isDragging ? 20.0 : 14.0))
            currentFraction += (targetFraction - currentFraction) * alpha
            let instVel = (currentFraction - prev) / max(0.001, dt)
            // Exponentially smooth velocity for silky elastic lens stretch/rebound
            velocity += (instVel - velocity) * (1.0 - exp(-dt * 18.0))
            let targetPress: CGFloat = isDragging ? 1.0 : 0.0
            pressAmount += (targetPress - pressAmount) * (1.0 - exp(-dt * 16.0))

            if abs(currentFraction - targetFraction) < 0.0005 { currentFraction = targetFraction }
            if abs(velocity) < 0.004 && currentFraction == targetFraction { velocity = 0 }
            if abs(pressAmount - targetPress) < 0.005 { pressAmount = targetPress }
        }

        rebuildTrackTextureIfNeeded()
        guard let texture = trackTexture,
            let drawable = view.currentDrawable,
            let passDesc = view.currentRenderPassDescriptor,
            let cmd = queue.makeCommandBuffer(),
            let enc = cmd.makeRenderCommandEncoder(descriptor: passDesc)
        else { return }

        let geom = trackGeometry()
        let usable = max(1, geom.size.width - geom.thumbHalfW * 2)
        let thumbCenterX = geom.origin.x + geom.thumbHalfW + usable * currentFraction

        // Velocity-coupled elastic deformation (+22% horizontal stretch / -6% vertical squash — Dinggao #303)
        let speedNorm = reduceMotion ? CGFloat(0) : min(1.0, abs(velocity) * 0.55)
        let stretchX = Float(1.0 + 0.22 * speedNorm + 0.04 * pressAmount)
        let squashY = Float(1.0 - 0.06 * speedNorm + 0.03 * pressAmount)

        var uniforms = LiquidSliderUniforms(
            viewSize: SIMD2<Float>(Float(bounds.width), Float(bounds.height)),
            trackOrigin: SIMD2<Float>(Float(geom.origin.x), Float(geom.origin.y)),
            trackSize: SIMD2<Float>(Float(geom.size.width), Float(geom.size.height)),
            thumbCenterX: Float(thumbCenterX),
            thumbCenterY: Float(bounds.midY),
            thumbHalfW: Float(geom.thumbHalfW),
            thumbHalfH: Float(geom.thumbHalfH),
            stretchX: stretchX,
            squashY: squashY,
            pressAmount: Float(pressAmount),
            isDark: stage.isDark ? 1.0 : 0.0,
            highContrast: stage.increasedContrast ? 1.0 : 0.0,
            muted: muted ? 1.0 : 0.0
        )

        enc.setRenderPipelineState(pipeline)
        enc.setFragmentTexture(texture, index: 0)
        enc.setFragmentBytes(&uniforms, length: MemoryLayout<LiquidSliderUniforms>.stride, index: 0)
        enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        enc.endEncoding()

        cmd.present(drawable)
        cmd.commit()

        if !needsContinuousFrames {
            view.isPaused = true
        }
    }

    // Software fallback only when Metal device is unavailable
    override func draw(_ rect: CGRect) {
        guard mtkView == nil, let cg = UIGraphicsGetCurrentContext() else { return }
        let geom = trackGeometry()
        let trackRect = CGRect(origin: geom.origin, size: geom.size)
        let r = geom.size.height / 2
        cg.addPath(UIBezierPath(roundedRect: trackRect, cornerRadius: r).cgPath)
        cg.setFillColor(stage.uiInsetSurface.cgColor)
        cg.fillPath()

        let usable = max(1, geom.size.width - geom.thumbHalfW * 2)
        let thumbX = geom.origin.x + geom.thumbHalfW + usable * currentFraction
        let fillRect = CGRect(x: geom.origin.x, y: geom.origin.y, width: max(r, thumbX - geom.origin.x), height: geom.size.height)
        cg.addPath(UIBezierPath(roundedRect: fillRect, cornerRadius: r).cgPath)
        cg.setFillColor((muted ? stage.uiDanger : stage.uiFocalAccent).cgColor)
        cg.fillPath()

        let thumbRect = CGRect(
            x: thumbX - geom.thumbHalfW, y: bounds.midY - geom.thumbHalfH,
            width: geom.thumbHalfW * 2, height: geom.thumbHalfH * 2)
        let thumbPath = UIBezierPath(roundedRect: thumbRect, cornerRadius: geom.thumbHalfH).cgPath
        cg.addPath(thumbPath)
        cg.setFillColor(stage.uiElevatedSurface.cgColor)
        cg.fillPath()
        cg.addPath(thumbPath)
        cg.setStrokeColor(stage.uiInkPrimary.withAlphaComponent(0.3).cgColor)
        cg.setLineWidth(1.0)
        cg.strokePath()
    }
}
