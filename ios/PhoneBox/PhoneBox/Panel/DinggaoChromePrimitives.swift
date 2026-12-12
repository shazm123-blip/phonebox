import PhoneBoxKit
import QuartzCore
import SwiftUI
import UIKit

// MARK: - Dinggao #239 Parallax Carousel & Morph Dots Floating Optical Dock

/// Floating optical pagination dock (`#239` liquid-stretching cobalt/ice-blue pill + quick menu
/// + optional rotation toggle + paired-computers `ellipsis` action).
/// Visual capsule stays razor-slim (`32 pt`) to preserve stage area, while every interactive control
/// maintains a full `>= 44×44 pt` Apple HIG touch target (`page-controls.md`, `accessibility.md`).
struct DinggaoMorphPaginationDock: View {
    @ObservedObject var model: PanelModel
    let onOpenOptions: (() -> Void)?
    var availableWidth: CGFloat = 1024

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var activeIndex: Int {
        model.pages.firstIndex(where: { $0.id == model.selected }) ?? 0
    }

    private var activeTitle: String {
        model.pages.indices.contains(activeIndex) ? model.pages[activeIndex].title : ""
    }

    var body: some View {
        let showDots = model.pages.count > 1
        let showRotation = model.display["rotationEnabled"].bool()
        let isPaused = showRotation && model.paused
        let capsuleShape = Capsule(style: .continuous)
        let fixedChromeWidth: CGFloat =
            8 + 44 + (showRotation ? 44 : 0) + (onOpenOptions != nil ? 45 : 0) + (showDots ? 13 : 0) + 16
        let maxTrackWidth = max(44, availableWidth - fixedChromeWidth)

        HStack(spacing: 0) {
            if showDots {
                DinggaoLiquidDotsTrack(
                    count: model.pages.count,
                    activeIndex: activeIndex,
                    activeTitle: activeTitle,
                    paused: isPaused,
                    maxWidth: maxTrackWidth,
                    stage: stage,
                    reduceMotion: reduceMotion
                ) { targetIndex in
                    guard model.pages.indices.contains(targetIndex) else { return }
                    let targetID = model.pages[targetIndex].id
                    if targetID != model.selected {
                        DinggaoChromeHaptics.pageStep()
                        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.22)) {
                            model.select(targetID)
                        }
                    }
                }
                .padding(.leading, 8)
                .padding(.trailing, 4)

                hairlineDivider
            }

            // Pages quick-jump menu (44x44 pt hit target)
            Menu {
                ForEach(model.pages) { page in
                    Button {
                        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.22)) {
                            model.select(page.id)
                        }
                    } label: {
                        if page.id == model.selected {
                            Label(page.title, systemImage: "checkmark")
                        } else {
                            Text(page.title)
                        }
                    }
                }
                Divider()
                Button {
                    model.refresh()
                } label: {
                    Label("刷新面板", systemImage: "arrow.clockwise")
                }
            } label: {
                Image(systemName: "square.grid.2x2")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundColor(stage.inkSecondary)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("页面列表 · \(model.connection)")

            if showRotation {
                Button {
                    DinggaoChromeHaptics.pageStep()
                    model.paused.toggle()
                } label: {
                    Image(systemName: model.paused ? "play.fill" : "pause.fill")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundColor(model.paused ? stage.focalAccent : stage.inkSecondary)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(model.paused ? "继续自动轮播" : "暂停自动轮播")
            }

            if let onOpenOptions {
                hairlineDivider

                Button {
                    onOpenOptions()
                } label: {
                    Image(systemName: "ellipsis")
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundColor(stage.inkSecondary)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel("已配对电脑")
            }
        }
        .buttonStyle(.plain)
        .padding(.horizontal, 4)
        .frame(height: 44)
        .background {
            Group {
                if stage.reduceTransparency {
                    capsuleShape.fill(stage.elevatedSurface)
                } else {
                    capsuleShape.fill(
                        stage.isDark
                            ? stage.elevatedSurface.opacity(0.86)
                            : stage.surface.opacity(0.92)
                    )
                }
            }
            .overlay(
                capsuleShape.strokeBorder(
                    isPaused ? stage.focalAccent.opacity(0.55) : stage.hairline,
                    lineWidth: isPaused ? 1.0 : 0.85
                )
            )
            .overlay(alignment: .top) {
                if stage.isDark {
                    LinearGradient(
                        colors: [.clear, stage.specularTop, .clear],
                        startPoint: .leading,
                        endPoint: .trailing
                    )
                    .frame(height: 0.75)
                    .padding(.horizontal, 14)
                }
            }
            .shadow(
                color: model.display["noShadows"].bool()
                    ? .clear
                    : (stage.isDark ? .black.opacity(0.45) : Color(panelHex: "0F172A").opacity(0.08)),
                radius: 12, x: 0, y: 4
            )
            .frame(height: 32)
            .allowsHitTesting(false)
        }
    }

    private var hairlineDivider: some View {
        Rectangle()
            .fill(stage.hairline)
            .frame(width: 1, height: 14)
            .accessibilityHidden(true)
    }
}

/// Interactive liquid-pill pagination strip (`#239`).
/// Supports both tap-to-page and smooth horizontal drag scrubbing across page slots,
/// while reserving panel drag inside its bounds so scrubbing never triggers an unintended swipe.
private struct DinggaoLiquidDotsTrack: View {
    let count: Int
    let activeIndex: Int
    let activeTitle: String
    let paused: Bool
    let maxWidth: CGFloat
    let stage: DinggaoStage
    let reduceMotion: Bool
    let onSelect: (Int) -> Void

    private var dotPitch: CGFloat {
        let preferred: CGFloat = count > 9 ? 13 : 16
        guard count > 1 else { return preferred }
        let maxPitch = max(4, (maxWidth - 28) / CGFloat(count - 1))
        return min(preferred, maxPitch)
    }

    private var trackWidth: CGFloat {
        let clampedCount = max(1, count)
        let ideal = max(44, CGFloat(clampedCount - 1) * dotPitch + 34)
        return min(maxWidth, ideal)
    }

    var body: some View {
        DinggaoLiquidDotsRepresentable(
            count: count,
            activeIndex: activeIndex,
            dotPitch: dotPitch,
            paused: paused,
            stage: stage,
            reduceMotion: reduceMotion
        )
        .frame(width: trackWidth, height: 44)
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 0)
                .onChanged { value in
                    selectForX(value.location.x)
                }
        )
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("页面切换")
        .accessibilityValue(
            activeTitle.isEmpty
                ? "第 \(activeIndex + 1) 页，共 \(count) 页"
                : "\(activeTitle)，第 \(activeIndex + 1) 页，共 \(count) 页"
        )
        .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment:
                if activeIndex + 1 < count { onSelect(activeIndex + 1) }
            case .decrement:
                if activeIndex > 0 { onSelect(activeIndex - 1) }
            @unknown default:
                break
            }
        }
    }

    private func selectForX(_ x: CGFloat) {
        guard count > 1 else { return }
        let span = CGFloat(count - 1) * dotPitch
        let startX = (trackWidth - span) / 2.0
        let restingPillW: CGFloat = 20.0
        let dotR: CGFloat = 2.65
        let halfExpand = (restingPillW - dotR * 2) * 0.34
        let centerIdx = CGFloat(min(count - 1, max(0, activeIndex)))

        var bestIdx = 0
        var bestDist = CGFloat.greatestFiniteMagnitude
        for i in 0..<count {
            let base = startX + CGFloat(i) * dotPitch
            let diff = CGFloat(i) - centerIdx
            let drawnX: CGFloat
            if abs(diff) < 0.01 {
                drawnX = base
            } else {
                let push = min(1.0, abs(diff)) * halfExpand
                drawnX = base + (diff > 0 ? push : -push)
            }
            let dist = abs(x - drawnX)
            if dist < bestDist {
                bestDist = dist
                bestIdx = i
            }
        }
        onSelect(bestIdx)
    }
}

private struct DinggaoLiquidDotsRepresentable: UIViewRepresentable {
    let count: Int
    let activeIndex: Int
    let dotPitch: CGFloat
    let paused: Bool
    let stage: DinggaoStage
    let reduceMotion: Bool

    func makeUIView(context: Context) -> DinggaoLiquidDotsCanvasView {
        DinggaoLiquidDotsCanvasView()
    }

    func updateUIView(_ uiView: DinggaoLiquidDotsCanvasView, context: Context) {
        uiView.apply(
            count: count,
            activeIndex: activeIndex,
            dotPitch: dotPitch,
            paused: paused,
            stage: stage,
            reduceMotion: reduceMotion
        )
    }

    static func dismantleUIView(_ uiView: DinggaoLiquidDotsCanvasView, coordinator: ()) {
        uiView.stopDisplayLink()
    }
}

/// 60fps `CADisplayLink` CoreGraphics liquid-stretching pill canvas (`#239`).
/// Uses dual exponential damping (`leadIndex` fast + `trailIndex` lagged) so the active pill
/// stretches into a fluid sapphire bridge during page transitions, then pauses at 0% idle CPU.
final class DinggaoLiquidDotsCanvasView: UIView {
    private var count: Int = 1
    private var targetIndex: CGFloat = 0
    private var leadIndex: CGFloat = 0
    private var trailIndex: CGFloat = 0
    private var hasInitialized = false
    private var dotPitch: CGFloat = 16
    private var paused: Bool = false
    private var stage = DinggaoStage.resolve(themeName: "default", systemScheme: .dark)
    private var reduceMotion: Bool = false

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
        count: Int,
        activeIndex: Int,
        dotPitch: CGFloat,
        paused: Bool,
        stage: DinggaoStage,
        reduceMotion: Bool
    ) {
        let clampedCount = max(1, count)
        let clampedTarget = CGFloat(min(clampedCount - 1, max(0, activeIndex)))
        let maxIdx = CGFloat(clampedCount - 1)

        if hasInitialized
            && self.count == clampedCount
            && self.targetIndex == clampedTarget
            && abs(self.dotPitch - dotPitch) < 0.01
            && self.paused == paused
            && self.stage == stage
            && self.reduceMotion == reduceMotion
        {
            return
        }

        self.count = clampedCount
        self.dotPitch = dotPitch
        self.paused = paused
        self.stage = stage
        self.reduceMotion = reduceMotion
        self.targetIndex = clampedTarget
        leadIndex = min(maxIdx, max(0, leadIndex))
        trailIndex = min(maxIdx, max(0, trailIndex))

        if !hasInitialized || reduceMotion {
            hasInitialized = true
            leadIndex = clampedTarget
            trailIndex = clampedTarget
            stopDisplayLink()
            setNeedsDisplay()
            return
        }

        updateDisplayLinkState()
        setNeedsDisplay()
    }

    private var needsFrames: Bool {
        guard !reduceMotion else { return false }
        return abs(leadIndex - targetIndex) > 0.004 || abs(trailIndex - targetIndex) > 0.004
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

        // Dual-rate exponential damping creates the signature Dinggao #239 liquid pill stretch
        leadIndex += (targetIndex - leadIndex) * (1.0 - exp(-dt * 24.0))
        trailIndex += (targetIndex - trailIndex) * (1.0 - exp(-dt * 12.5))

        if abs(leadIndex - targetIndex) < 0.004 { leadIndex = targetIndex }
        if abs(trailIndex - targetIndex) < 0.004 { trailIndex = targetIndex }

        setNeedsDisplay()
        if !needsFrames {
            stopDisplayLink()
        }
    }

    override func draw(_ rect: CGRect) {
        guard let cg = UIGraphicsGetCurrentContext(), count > 0 else { return }
        let cy = bounds.midY
        let restingPillW: CGFloat = 20.0
        let pillH: CGFloat = 5.5
        let dotR: CGFloat = 2.65
        let span = CGFloat(max(0, count - 1)) * dotPitch
        let startX = (bounds.width - span) / 2.0

        // Inactive dot positions shift slightly outward around the wider active pill
        let centerIdx = (leadIndex + trailIndex) * 0.5
        let halfExpand = (restingPillW - dotR * 2) * 0.34

        func dotCenterX(for index: Int) -> CGFloat {
            let base = startX + CGFloat(index) * dotPitch
            let diff = CGFloat(index) - centerIdx
            if abs(diff) < 0.01 { return base }
            let push = min(1.0, abs(diff)) * halfExpand
            return base + (diff > 0 ? push : -push)
        }

        // 1. Draw recessed inactive dots
        let inactiveColor = stage.isDark
            ? UIColor.white.withAlphaComponent(stage.increasedContrast ? 0.36 : 0.22)
            : UIColor(panelHex: "0F172A").withAlphaComponent(stage.increasedContrast ? 0.30 : 0.17)
        cg.setFillColor(inactiveColor.cgColor)
        for i in 0..<count {
            let cx = dotCenterX(for: i)
            let dRect = CGRect(x: cx - dotR, y: cy - dotR, width: dotR * 2, height: dotR * 2)
            cg.fillEllipse(in: dRect)
        }

        // 2. Compute liquid-stretched cobalt/ice-blue active pill
        let leftIdx = min(leadIndex, trailIndex)
        let rightIdx = max(leadIndex, trailIndex)
        let leftX = startX + leftIdx * dotPitch - restingPillW * 0.5
        let rightX = startX + rightIdx * dotPitch + restingPillW * 0.5
        let pillRect = CGRect(x: leftX, y: cy - pillH * 0.5, width: max(restingPillW, rightX - leftX), height: pillH)
        let pillPath = UIBezierPath(roundedRect: pillRect, cornerRadius: pillH * 0.5).cgPath

        // Soft sapphire optical glow underneath active pill
        if !stage.noShadows {
            cg.saveGState()
            let glowColor = stage.isDark
                ? stage.uiFocalAccent.withAlphaComponent(0.45)
                : stage.uiFocalAccent.withAlphaComponent(0.28)
            cg.setShadow(offset: CGSize(width: 0, height: 1), blur: 6, color: glowColor.cgColor)
            cg.addPath(pillPath)
            cg.setFillColor(stage.uiFocalAccent.cgColor)
            cg.fillPath()
            cg.restoreGState()
        }

        // Crisp cobalt -> ice-blue horizontal optical gradient fill (#239 signature)
        let space = DinggaoStage.sharedRGBColorSpace
        let gradColors: [CGColor]
        if paused {
            gradColors = [
                stage.uiFocalAccent.withAlphaComponent(0.62).cgColor,
                stage.uiFocalAccent.withAlphaComponent(0.88).cgColor,
            ]
        } else if stage.isDark {
            gradColors = [
                stage.uiFocalDeep.cgColor,
                stage.uiFocalAccent.cgColor,
                stage.uiFocalGlow.cgColor,
            ]
        } else {
            gradColors = [
                UIColor(panelHex: "1D4ED8").cgColor,
                UIColor(panelHex: "2563EB").cgColor,
                UIColor(panelHex: "38BDF8").cgColor,
            ]
        }
        if let grad = CGGradient(
            colorsSpace: space,
            colors: gradColors as CFArray,
            locations: gradColors.count == 3 ? [0, 0.58, 1] : [0, 1]
        ) {
            cg.saveGState()
            cg.addPath(pillPath)
            cg.clip()
            cg.drawLinearGradient(
                grad,
                start: CGPoint(x: pillRect.minX, y: cy),
                end: CGPoint(x: pillRect.maxX, y: cy),
                options: []
            )
            cg.restoreGState()
        }
    }
}

// MARK: - Fallback Floating Paired-Computers Pill (when pageBar == "hidden" or empty)

struct DinggaoFloatingOptionsButton: View {
    let action: () -> Void
    @Environment(\.dinggaoStage) private var stage

    var body: some View {
        Button(action: action) {
            Image(systemName: "ellipsis")
                .font(.system(size: 14, weight: .semibold))
                .foregroundColor(stage.inkSecondary)
                .frame(width: 34, height: 34)
                .dinggaoChrome(cornerRadius: 17, elevated: true)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("已配对电脑")
    }
}

// MARK: - Dinggao Stacked Glass Toast Pill (Replacing plain model.notice capsule)

struct DinggaoNoticeToast: View {
    let message: String
    @Environment(\.dinggaoStage) private var stage

    var body: some View {
        HStack(spacing: 8) {
            Circle()
                .fill(stage.focalAccent)
                .frame(width: 7, height: 7)
                .shadow(color: stage.noShadows ? .clear : stage.focalAccent.opacity(0.65), radius: 4, x: 0, y: 0)

            Text(message)
                .font(.system(size: 13, weight: .medium))
                .foregroundColor(stage.inkPrimary)
                .lineLimit(2)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
        .dinggaoChrome(cornerRadius: 16, elevated: true)
        .shadow(
            color: (stage.isDark && !stage.noShadows) ? .black.opacity(0.48) : .clear,
            radius: 12, x: 0, y: 4
        )
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isStaticText)
    }
}

private enum DinggaoChromeHaptics {
    private static let feedback = UISelectionFeedbackGenerator()
    static func pageStep() {
        feedback.selectionChanged()
    }
}
