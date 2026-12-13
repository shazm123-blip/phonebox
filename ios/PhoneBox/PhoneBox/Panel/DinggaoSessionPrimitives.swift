import PhoneBoxKit
import QuartzCore
import SwiftUI
import UIKit

// MARK: - Dinggao AI Thinking Shimmer Pill + Agent Tool-Call Trace Row

/// Complete Dinggao session card row for Page 3 (`work` / `sessions`).
/// - Active (`busy` / `shell` / `waiting` / `failed`): `AI Thinking Shimmer Pill` with 60fps
///   GPU-composited shimmer sweep (0% CPU), explicit status symbol + Chinese badge, and 3pt
///   Context Window hairline.
/// - Idle / completed / stopped: crisp recessed `Agent Tool-Call Trace` archive row with full
///   WCAG AA contrast (no `.opacity(0.62)` washout) and `>= 52 pt` touch height.
struct DinggaoSessionRowCard: View {
    @Environment(\.panelReadingWidth) private var readingWidth
    let session: Value
    let now: Date
    var animationsEnabled: Bool = true

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var status: DinggaoSessionStatus {
        DinggaoSessionStatus(rawStatus: session["status"].string)
    }

    private var accentColor: Color {
        switch status.tone {
        case .focal: return stage.accentPillForeground
        case .danger: return stage.danger
        case .neutral: return stage.inkSecondary
        }
    }

    private var uiAccentColor: UIColor {
        switch status.tone {
        case .focal: return stage.uiFocalAccent
        case .danger: return stage.uiDanger
        case .neutral: return stage.uiInkSecondary
        }
    }

    private var toolID: String { session["tool"].string }

    private var displayTitle: String {
        session.first("title", "project", "name", "tool").or("未命名会话")
    }

    private var subtitleText: String {
        var parts: [String] = []
        let waitingFor = session["waitingFor"].string
        let model = session["model"].string
        let effort = session["effort"].string
        let lastTool = session["lastTool"].string

        if status == .waiting && !waitingFor.isEmpty {
            parts.append("等待 \(waitingFor)")
        }
        if !model.isEmpty {
            parts.append(effort.isEmpty ? model : "\(model) · \(effort)")
        } else {
            if !toolID.isEmpty { parts.append(toolID) }
            if !effort.isEmpty { parts.append(effort) }
        }
        if !lastTool.isEmpty && lastTool != waitingFor {
            parts.append("\(lastTool)()")
        }
        return parts.joined(separator: " · ")
    }

    private var elapsedText: String? {
        DinggaoSessionFormat.elapsedLabel(sinceMs: session["since"].double, now: now)
    }

    private var contextFill: Double? {
        DinggaoSessionFormat.contextFill(
            lastInputTokens: session["lastInputTokens"].double,
            contextWindow: session["contextWindow"].double
        )
    }

    var body: some View {
        let active = status.isActive
        let cornerRadius: CGFloat = 8
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)

        VStack(spacing: 0) {
            if readingWidth != nil {
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        toolBadge(active: active)
                        Text(displayTitle).font(.headline).foregroundColor(stage.inkPrimary)
                    }
                    Text(status.chineseLabel).font(.callout.weight(.semibold)).foregroundColor(accentColor)
                    if !subtitleText.isEmpty {
                        Text(subtitleText).font(.caption).foregroundColor(stage.inkSecondary)
                    }
                    if let elapsedText { Text(elapsedText).font(.caption).foregroundColor(stage.inkSecondary) }
                    if let fill = contextFill {
                        Text("上下文占用 \(Int((fill * 100).rounded()))%")
                            .font(.caption).foregroundColor(fill >= 0.90 ? stage.danger : stage.inkSecondary)
                    }
                }
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(12)
            } else {
                compactRow(active: active)
            }

            // Bottom razor-slim Context Window Meter Hairline (3 pt)
            if let fill = contextFill {
                GeometryReader { geo in
                    let w = max(1, geo.size.width)
                    let fillW: CGFloat = fill > 0.001 ? min(w, max(3, w * CGFloat(fill))) : 0
                    let barColor: Color = fill >= 0.90
                        ? stage.danger
                        : (active ? accentColor : stage.inkSecondary.opacity(0.55))
                    ZStack(alignment: .leading) {
                        Rectangle()
                            .fill(stage.hairline.opacity(0.55))
                        if fillW > 0 {
                            Rectangle()
                                .fill(
                                    LinearGradient(
                                        colors: active && fill < 0.90
                                            ? [stage.focalDeep, barColor]
                                            : [barColor.opacity(0.85), barColor],
                                        startPoint: .leading,
                                        endPoint: .trailing
                                    )
                                )
                                .frame(width: fillW)
                        }
                    }
                }
                .frame(height: 2.5)
                .padding(.horizontal, 12)
                .padding(.bottom, 5)
            }
        }
        .background {
            ZStack {
                shape.fill(
                    active
                        ? (stage.isDark ? stage.elevatedSurface : stage.surface)
                        : stage.insetSurface
                )
                if status.usesOpticalShimmer && !reduceMotion && animationsEnabled {
                    DinggaoOpticalShimmerRepresentable(
                        tint: uiAccentColor,
                        isDark: stage.isDark,
                        isActive: animationsEnabled
                    )
                    .clipShape(shape)
                    .allowsHitTesting(false)
                }
            }
        }
        .overlay(
            shape.strokeBorder(
                active
                    ? accentColor.opacity(stage.isDark ? 0.36 : 0.28)
                    : stage.hairline,
                lineWidth: active ? 0.95 : 0.75
            )
        )
        .shadow(
            color: (active && !stage.isDark && !stage.noShadows)
                ? Color(panelHex: "0F172A").opacity(0.05)
                : .clear,
            radius: 8, x: 0, y: 3
        )
        .contentShape(shape)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(displayTitle)
        .accessibilityValue(accessibilitySummary)
        .accessibilityAddTraits(.isButton)
        .accessibilityHint("点按查看会话详情")
    }

    @ViewBuilder
    private func toolBadge(active: Bool) -> some View {
        let size: CGFloat = active ? 34 : 30
        let sym = DinggaoProviderEmblem.systemSymbol(for: toolID)

        ZStack {
            RoundedRectangle(cornerRadius: active ? 10 : 8.5, style: .continuous)
                .fill(active ? accentColor.opacity(stage.isDark ? 0.14 : 0.10) : stage.surface.opacity(0.75))
                .overlay(
                    RoundedRectangle(cornerRadius: active ? 10 : 8.5, style: .continuous)
                        .strokeBorder(
                            active ? accentColor.opacity(stage.isDark ? 0.34 : 0.24) : stage.hairline,
                            lineWidth: 0.75
                        )
                )

            if status == .busy && !reduceMotion && animationsEnabled {
                DinggaoSessionSpinnerRepresentable(tint: uiAccentColor, isActive: animationsEnabled)
                    .frame(width: size - 8, height: size - 8)
            }

            Image(systemName: status == .waiting ? status.symbolName : sym)
                .font(.system(size: active ? 12.5 : 12, weight: .semibold))
                .foregroundColor(active ? accentColor : stage.inkSecondary)
        }
        .frame(width: size, height: size)
        .overlay(alignment: .bottomTrailing) {
            if !active {
                Image(systemName: status.symbolName)
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundColor(stage.inkSecondary)
                    .padding(1.5)
                    .background(Circle().fill(stage.insetSurface))
                    .offset(x: 4, y: 4)
            }
        }
    }

    private func compactRow(active: Bool) -> some View {
        HStack(spacing: 10) {
            // Left: Pure vector SF Symbol tool badge + live optical status indicator
            toolBadge(active: active)

            // Center: Title + Status Badge + Monospaced Trace Subtitle
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(displayTitle)
                        .font(.system(size: active ? 13.5 : 13, weight: .semibold))
                        .foregroundColor(stage.inkPrimary)
                        .lineLimit(1)
                        .minimumScaleFactor(0.85)

                    if active {
                        statusPill
                    }
                }

                if !subtitleText.isEmpty {
                    Text(subtitleText)
                        .font(.system(size: 11.5, weight: .regular, design: .monospaced))
                        .foregroundColor(stage.inkSecondary)
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            // Right: Elapsed time + context % (if active) + chevron
            VStack(alignment: .trailing, spacing: 2) {
                if let elapsedText {
                    Text(elapsedText)
                        .font(.system(size: 11.5, weight: active ? .semibold : .medium, design: .monospaced))
                        .monospacedDigit()
                        .foregroundColor(active ? accentColor : stage.inkTertiary)
                        .lineLimit(1)
                        .fixedSize(horizontal: true, vertical: false)
                }

                if let fill = contextFill {
                    HStack(spacing: 3) {
                        if fill >= 0.90 {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundColor(stage.danger)
                        }
                        Text("CTX \(Int((fill * 100).rounded()))%")
                            .font(.system(size: 11, weight: .medium, design: .monospaced))
                            .monospacedDigit()
                            .foregroundColor(
                                fill >= 0.90
                                    ? stage.danger
                                    : stage.inkTertiary
                            )
                    }
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
                }
            }

            Image(systemName: "chevron.right")
                .font(.system(size: 11, weight: .semibold))
                .foregroundColor(stage.inkTertiary)
                .accessibilityHidden(true)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, active ? 11 : 9)
        .frame(minHeight: active ? 58 : 50)
    }

    private var statusPill: some View {
        HStack(spacing: 4) {
            Image(systemName: status.symbolName)
                .font(.system(size: 11, weight: .semibold))
            Text(status.chineseLabel)
                .font(.system(size: 11, weight: .semibold))
        }
        .foregroundColor(accentColor)
        .padding(.horizontal, 7)
        .padding(.vertical, 2)
        .background(
            Capsule(style: .continuous)
                .fill((status.tone == .focal ? stage.focalAccent : accentColor).opacity(stage.isDark ? 0.14 : 0.095))
        )
        .overlay(
            Capsule(style: .continuous)
                .strokeBorder((status.tone == .focal ? stage.focalAccent : accentColor).opacity(stage.isDark ? 0.34 : 0.24), lineWidth: 0.75)
        )
        .fixedSize(horizontal: true, vertical: false)
    }

    private var accessibilitySummary: String {
        var parts: [String] = [status.chineseLabel]
        let account = SessionAccountGroup.accountLabel(session)
        if !account.isEmpty { parts.append(account) }
        if !subtitleText.isEmpty { parts.append(subtitleText) }
        if let elapsedText { parts.append(elapsedText) }
        if let fill = contextFill { parts.append("上下文占用 \(Int((fill * 100).rounded()))%") }
        return parts.joined(separator: "，")
    }
}

// MARK: - Sessions Card Header Strip

struct DinggaoSessionsHeader: View {
    let activeCount: Int
    let waitingCount: Int
    var failedCount: Int = 0
    let idleCount: Int

    @Environment(\.panelReadingWidth) private var readingWidth
    @Environment(\.dinggaoStage) private var stage

    var body: some View {
        PanelRow(spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "terminal")
                    .accessibilityHidden(true)
                    .panelFont(size: 11.5, weight: .semibold)
                    .foregroundColor(stage.focalAccent)
                Text("AI 会话")
                    .accessibilityAddTraits(.isHeader)
                    .panelFont(size: 13, weight: .semibold)
                    .foregroundColor(stage.inkPrimary)
                    .lineLimit(readingWidth == nil ? 1 : nil)
            }

            if readingWidth == nil { Spacer(minLength: 4) }

            if waitingCount > 0 {
                HStack(spacing: 4) {
                    Image(systemName: "exclamationmark.bubble.fill")
                        .accessibilityHidden(true)
                        .panelFont(size: 11, weight: .semibold)
                    Text("\(waitingCount) 待审批")
                        .panelFont(size: 11, weight: .semibold, design: .monospaced)
                        .monospacedDigit()
                        .lineLimit(readingWidth == nil ? 1 : nil)
                }
                .foregroundColor(stage.danger)
                .padding(.horizontal, 8)
                .padding(.vertical, 2.5)
                .background(
                    Capsule(style: .continuous)
                        .fill(stage.danger.opacity(stage.isDark ? 0.14 : 0.095))
                )
                .overlay(
                    Capsule(style: .continuous)
                        .strokeBorder(stage.danger.opacity(0.34), lineWidth: 0.75)
                )
                .fixedSize(horizontal: readingWidth == nil, vertical: false)
            }

            if failedCount > 0 {
                HStack(spacing: 4) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .accessibilityHidden(true)
                        .panelFont(size: 11, weight: .semibold)
                    Text("\(failedCount) 失败")
                        .panelFont(size: 11, weight: .semibold, design: .monospaced)
                        .monospacedDigit()
                        .lineLimit(readingWidth == nil ? 1 : nil)
                }
                .foregroundColor(stage.danger)
                .padding(.horizontal, 8)
                .padding(.vertical, 2.5)
                .background(
                    Capsule(style: .continuous)
                        .fill(stage.danger.opacity(stage.isDark ? 0.14 : 0.095))
                )
                .overlay(
                    Capsule(style: .continuous)
                        .strokeBorder(stage.danger.opacity(0.34), lineWidth: 0.75)
                )
                .fixedSize(horizontal: readingWidth == nil, vertical: false)
            }

            let summaryParts = [
                activeCount > 0 ? "\(activeCount) 进行中" : nil,
                (idleCount > 0 || (activeCount == 0 && waitingCount == 0 && failedCount == 0)) ? "\(idleCount) 空闲" : nil,
            ].compactMap { $0 }
            if !summaryParts.isEmpty {
                Text(summaryParts.joined(separator: " · "))
                    .panelFont(size: 11, weight: .medium, design: .monospaced)
                    .monospacedDigit()
                    .foregroundColor(stage.inkTertiary)
                    .lineLimit(readingWidth == nil ? 1 : nil)
                    .fixedSize(horizontal: readingWidth == nil, vertical: false)
            }
        }
    }
}

// MARK: - 60fps CoreAnimation GPU-Composited Optical Shimmer Sweep (0% Main-Thread CPU)

private struct DinggaoOpticalShimmerRepresentable: UIViewRepresentable {
    let tint: UIColor
    let isDark: Bool
    let isActive: Bool

    func makeUIView(context: Context) -> DinggaoOpticalShimmerView {
        DinggaoOpticalShimmerView()
    }

    func updateUIView(_ uiView: DinggaoOpticalShimmerView, context: Context) {
        uiView.configure(tint: tint, isDark: isDark, isActive: isActive)
    }
}

final class DinggaoOpticalShimmerView: UIView {
    private let gradientLayer = CAGradientLayer()
    private var animating = false
    private var animationEnabled = true
    private var animatedWidth: CGFloat = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
        isUserInteractionEnabled = false
        clipsToBounds = true

        gradientLayer.startPoint = CGPoint(x: 0.0, y: 0.35)
        gradientLayer.endPoint = CGPoint(x: 1.0, y: 0.65)
        gradientLayer.locations = [0.0, 0.36, 0.50, 0.64, 1.0]
        layer.addSublayer(gradientLayer)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        gradientLayer.frame = CGRect(x: -bounds.width, y: 0, width: bounds.width * 3.0, height: bounds.height)
        CATransaction.commit()
        if window != nil && animationEnabled && bounds.width > 10 {
            if animating && abs(bounds.width - animatedWidth) > 1.0 {
                stopShimmer()
            }
            startShimmerIfNeeded()
        } else {
            stopShimmer()
        }
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil || !animationEnabled {
            stopShimmer()
        } else if bounds.width > 10 {
            startShimmerIfNeeded()
        }
    }

    func configure(tint: UIColor, isDark: Bool, isActive: Bool) {
        animationEnabled = isActive
        let peakAlpha: CGFloat = isDark ? 0.13 : 0.085
        let edgeAlpha: CGFloat = isDark ? 0.04 : 0.025
        gradientLayer.colors = [
            tint.withAlphaComponent(0).cgColor,
            tint.withAlphaComponent(edgeAlpha).cgColor,
            tint.withAlphaComponent(peakAlpha).cgColor,
            tint.withAlphaComponent(edgeAlpha).cgColor,
            tint.withAlphaComponent(0).cgColor,
        ]
        if isActive && window != nil && bounds.width > 10 {
            startShimmerIfNeeded()
        } else {
            stopShimmer()
        }
    }

    private func startShimmerIfNeeded() {
        guard !animating, animationEnabled, bounds.width > 10 else { return }
        animating = true
        animatedWidth = bounds.width
        let w = bounds.width
        let sweep = CAKeyframeAnimation(keyPath: "transform.translation.x")
        sweep.values = [-w, w, w]
        sweep.keyTimes = [0.0, 0.62, 1.0]
        sweep.timingFunctions = [
            CAMediaTimingFunction(name: .easeInEaseOut),
            CAMediaTimingFunction(name: .linear),
        ]
        sweep.duration = 2.8
        sweep.repeatCount = .infinity
        sweep.isRemovedOnCompletion = false
        gradientLayer.add(sweep, forKey: "dinggaoShimmerSweep")
    }

    private func stopShimmer() {
        guard animating else { return }
        animating = false
        animatedWidth = 0
        gradientLayer.removeAnimation(forKey: "dinggaoShimmerSweep")
    }
}

// MARK: - 60fps CoreAnimation Micro Optical Spinner Ring (0% Main-Thread CPU)

private struct DinggaoSessionSpinnerRepresentable: UIViewRepresentable {
    let tint: UIColor
    let isActive: Bool

    func makeUIView(context: Context) -> DinggaoSessionSpinnerView {
        DinggaoSessionSpinnerView()
    }

    func updateUIView(_ uiView: DinggaoSessionSpinnerView, context: Context) {
        uiView.configure(tint: tint, isActive: isActive)
    }
}

final class DinggaoSessionSpinnerView: UIView {
    private let arcLayer = CAShapeLayer()
    private var spinning = false
    private var animationEnabled = true

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
        isUserInteractionEnabled = false

        arcLayer.fillColor = UIColor.clear.cgColor
        arcLayer.lineWidth = 1.5
        arcLayer.lineCap = .round
        layer.addSublayer(arcLayer)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        arcLayer.frame = bounds
        let r = max(2, min(bounds.width, bounds.height) * 0.5 - 1)
        let center = CGPoint(x: bounds.midX, y: bounds.midY)
        arcLayer.path = UIBezierPath(
            arcCenter: center,
            radius: r,
            startAngle: -.pi * 0.5,
            endAngle: .pi * 0.85,
            clockwise: true
        ).cgPath
        CATransaction.commit()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil || !animationEnabled {
            stopSpinning()
        } else {
            startSpinningIfNeeded()
        }
    }

    func configure(tint: UIColor, isActive: Bool) {
        animationEnabled = isActive
        arcLayer.strokeColor = tint.withAlphaComponent(0.62).cgColor
        if isActive && window != nil {
            startSpinningIfNeeded()
        } else {
            stopSpinning()
        }
    }

    private func startSpinningIfNeeded() {
        guard !spinning, animationEnabled else { return }
        spinning = true
        let rot = CABasicAnimation(keyPath: "transform.rotation.z")
        rot.fromValue = 0
        rot.toValue = CGFloat.pi * 2
        rot.duration = 1.85
        rot.repeatCount = .infinity
        rot.isRemovedOnCompletion = false
        arcLayer.add(rot, forKey: "dinggaoSpinnerRot")
    }

    private func stopSpinning() {
        guard spinning else { return }
        spinning = false
        arcLayer.removeAnimation(forKey: "dinggaoSpinnerRot")
    }
}
