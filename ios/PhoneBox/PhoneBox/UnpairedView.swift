import SwiftUI
import PhoneBoxKit

struct UnpairedView: View {
    @EnvironmentObject private var pairing: PairingStore
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var colorSchemeContrast
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @ScaledMetric(relativeTo: .caption) private var stepBadgeSize: CGFloat = 22
    @State private var pendingLink: PairLink?
    @State private var showScanner = false
    @State private var showPaste = false
    @State private var pastedLink = ""
    private var deviceName: String { UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone" }

    /// Shown from the paired computers sheet to add one more computer, pushed in its navigation stack.
    private let addingAnother: Bool
    private let onDone: () -> Void

    init(addingAnother: Bool = false, onDone: @escaping () -> Void = {}) {
        self.addingAnother = addingAnother
        self.onDone = onDone
    }

    private var stage: DinggaoStage {
        DinggaoStage.resolve(
            themeName: "default",
            systemScheme: colorScheme,
            increasedContrast: colorSchemeContrast == .increased,
            reduceTransparency: reduceTransparency
        )
    }

    var body: some View {
        Group {
            if let link = pendingLink {
                PairConfirmationView(
                    link: link,
                    busy: pairing.isPairing,
                    errorMessage: pairing.errorMessage,
                    onCancel: { pendingLink = nil },
                    onConfirm: { startPairing(link) }
                )
            } else {
                welcome
            }
        }
        .environment(\.dinggaoStage, stage)
    }

    private var welcome: some View {
        ZStack {
            stage.background.ignoresSafeArea()
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    header
                    steps
                    if let message = pairing.errorMessage { errorBox(message) }
                    if let message = pairing.linkErrorMessage { errorBox(message) }
                    buttons
                    if showPaste {
                        inlinePasteCard
                    }
                    footer
                }
                .padding(.horizontal, horizontalSizeClass == .compact ? 16 : 24)
                .padding(.vertical, 24)
                .frame(maxWidth: 620, alignment: .leading)
                .frame(maxWidth: .infinity)
            }
        }
        .navigationTitle(addingAnother ? "配对另一台电脑" : "")
        .navigationBarTitleDisplayMode(.inline)
        .fullScreenCover(isPresented: $showScanner) {
            QRScannerSheet(
                onResult: { value in
                    showScanner = false
                    accept(value)
                },
                onCancel: { showScanner = false }
            )
        }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 8) {
            if !addingAnother {
                HStack(spacing: 12) {
                    PhoneBoxBrandMark()
                        .frame(width: 36, height: 36)
                        .accessibilityHidden(true)
                    Text("PhoneBox")
                        .font(.system(.largeTitle, design: .rounded).weight(.bold))
                        .foregroundColor(stage.inkPrimary)
                }
            }
            Text(addingAnother ? "添加另一台电脑" : "尚未配对电脑")
                .font(.title3.weight(.semibold))
                .foregroundColor(stage.inkPrimary)
            Text(addingAnother
                 ? "可配对另一台电脑或双系统的另一系统，面板将自动切换到正在响应的电脑"
                 : "将这台 \(deviceName) 与电脑配对，即可全屏展示桌面监控面板")
                .font(.subheadline)
                .foregroundColor(stage.inkSecondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var steps: some View {
        let shape = RoundedRectangle(cornerRadius: 16, style: .continuous)
        return VStack(alignment: .leading, spacing: 12) {
            step(1, "在电脑端打开设置 → Wi-Fi 与 Tailscale，启用无线连接")
            step(2, "选择「通过 Wi-Fi 配对手机」，显示二维码与核对码")
            step(3, "扫描二维码并核对验证码一致即可完成配对")
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(shape.fill(stage.surface))
        .overlay(shape.strokeBorder(stage.hairline, lineWidth: 0.85))
        .shadow(
            color: stage.isDark ? .clear : Color(panelHex: "0F172A").opacity(0.045),
            radius: 8, x: 0, y: 2
        )
    }

    private func step(_ number: Int, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text("\(number)")
                .font(.caption.monospacedDigit().weight(.bold))
                .foregroundColor(stage.accentPillForeground)
                .frame(width: max(22, stepBadgeSize), height: max(22, stepBadgeSize))
                .background(
                    Circle().fill(stage.focalAccent.opacity(stage.isDark ? 0.16 : 0.10))
                )
            Text(text)
                .font(.subheadline)
                .foregroundColor(stage.inkPrimary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)
    }

    private func errorBox(_ message: String) -> some View {
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        return Label {
            Text(message)
                .font(.footnote)
                .fixedSize(horizontal: false, vertical: true)
        } icon: {
            Image(systemName: "exclamationmark.triangle.fill")
        }
        .foregroundColor(stage.warning)
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(shape.fill(stage.warning.opacity(stage.isDark ? 0.14 : 0.10)))
        .overlay(shape.strokeBorder(stage.warning.opacity(stage.isDark ? 0.34 : 0.26), lineWidth: 0.85))
    }

    private var buttons: some View {
        VStack(spacing: 12) {
            Button {
                showScanner = true
            } label: {
                Label("扫描配对二维码", systemImage: "qrcode.viewfinder")
                    .font(.body.weight(.semibold))
                    .foregroundColor(stage.isDark ? Color(panelHex: "050608") : .white)
                    .frame(maxWidth: .infinity, minHeight: 44)
            }
            .buttonStyle(.borderedProminent)
            .tint(stage.focalAccent)
            .controlSize(.large)

            Button {
                withAnimation(.easeOut(duration: 0.2)) {
                    showPaste.toggle()
                }
            } label: {
                Label(showPaste ? "收起配对链接输入" : "粘贴配对链接", systemImage: "link")
                    .font(.body.weight(.medium))
                    .foregroundColor(stage.inkPrimary)
                    .frame(maxWidth: .infinity, minHeight: 44)
            }
            .buttonStyle(.bordered)
            .tint(stage.inkSecondary)
            .controlSize(.large)
        }
    }

    private var inlinePasteCard: some View {
        let shape = RoundedRectangle(cornerRadius: 16, style: .continuous)
        let trimmed = pastedLink.trimmingCharacters(in: .whitespacesAndNewlines)
        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("配对链接")
                    .font(.subheadline.weight(.semibold))
                    .foregroundColor(stage.inkPrimary)
                Spacer()
                Button("从剪贴板粘贴") {
                    if let str = UIPasteboard.general.string {
                        pastedLink = str
                    }
                }
                .font(.footnote.weight(.medium))
                .foregroundColor(stage.accentPillForeground)
                .frame(minHeight: 44)
            }

            pasteField
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .font(.system(.footnote, design: .monospaced))
                .foregroundColor(stage.inkPrimary)
                .padding(10)
                .background(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(stage.insetSurface)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(stage.hairlineStrong, lineWidth: 0.85)
                )

            Button {
                let value = pastedLink
                showPaste = false
                accept(value)
            } label: {
                Text("使用此链接")
                    .font(.body.weight(.semibold))
                    .foregroundColor(
                        trimmed.isEmpty
                            ? stage.inkTertiary
                            : (stage.isDark ? Color(panelHex: "050608") : .white)
                    )
                    .frame(maxWidth: .infinity, minHeight: 44)
            }
            .buttonStyle(.borderedProminent)
            .tint(stage.focalAccent)
            .disabled(trimmed.isEmpty)

            Text("扫码通常更便捷。配对链接包含一次性配对码，请勿分享给他人。")
                .font(.caption)
                .foregroundColor(stage.inkTertiary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(16)
        .background(shape.fill(stage.surface))
        .overlay(shape.strokeBorder(stage.hairline, lineWidth: 0.85))
    }

    private var footer: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("请将这台 \(deviceName) 与电脑连接到同一 Wi-Fi 或 Tailscale 网络，并在系统弹窗时允许「本地网络」权限。")
            Text("完成配对后，也可直接通过 USB 数据线稳定连接。")
        }
        .font(.footnote)
        .foregroundColor(stage.inkTertiary)
    }

    @ViewBuilder
    private var pasteField: some View {
        if #available(iOS 16, *) {
            TextField("phonebox://pair?v=1&…", text: $pastedLink, axis: .vertical)
                .lineLimit(3...6)
        } else {
            TextEditor(text: $pastedLink)
                .frame(minHeight: 88)
        }
    }

    private func accept(_ value: String) {
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let link = PairLink(urlString: trimmed) else {
            pairing.linkErrorMessage = "这不是有效的 PhoneBox 配对链接。请扫描电脑端显示的二维码，或粘贴完整链接（以 phonebox://pair 开头）。"
            return
        }
        pairing.linkErrorMessage = nil
        pairing.errorMessage = nil
        pastedLink = ""
        pendingLink = link
    }

    private func startPairing(_ link: PairLink) {
        Task { @MainActor in
            await pairing.pair(with: link)
            if pairing.errorMessage == nil && addingAnother {
                onDone()
            }
        }
    }
}

/// Compact vector brand emblem matching the layered twin-window vernier App Icon.
struct PhoneBoxBrandMark: View {
    @Environment(\.dinggaoStage) private var stage

    var body: some View {
        Canvas { ctx, size in
            let s = min(size.width, size.height)
            let scale = s / 36.0
            ctx.scaleBy(x: scale, y: scale)

            let chassis = Path(roundedRect: CGRect(x: 0, y: 0, width: 36, height: 36), cornerRadius: 9, style: .continuous)
            ctx.fill(chassis, with: .color(stage.isDark ? Color(panelHex: "1C2433") : Color(panelHex: "0F172A")))
            if stage.isDark {
                ctx.stroke(chassis, with: .color(.white.opacity(0.14)), lineWidth: 1)
            }

            let winFill = stage.isDark ? Color(panelHex: "090C12") : Color(panelHex: "1E293B")
            for rect in [CGRect(x: 4, y: 5, width: 12, height: 16), CGRect(x: 20, y: 5, width: 12, height: 16)] {
                ctx.fill(Path(roundedRect: rect, cornerRadius: 3.5, style: .continuous), with: .color(winFill))
            }

            // Left twin instrument bars
            ctx.fill(Path(roundedRect: CGRect(x: 6.5, y: 10, width: 7, height: 2.3), cornerRadius: 1.15), with: .color(Color(panelHex: "F8FAFC")))
            ctx.fill(Path(roundedRect: CGRect(x: 6.5, y: 14.5, width: 4.5, height: 2.3), cornerRadius: 1.15), with: .color(Color(panelHex: "F8FAFC")))

            // Right 270° precision arc
            let c = CGPoint(x: 26, y: 13)
            var track = Path()
            track.addArc(center: c, radius: 4, startAngle: .degrees(135), endAngle: .degrees(405), clockwise: false)
            ctx.stroke(track, with: .color(.white.opacity(0.24)), style: StrokeStyle(lineWidth: 2, lineCap: .round))
            var active = Path()
            active.addArc(center: c, radius: 4, startAngle: .degrees(135), endAngle: .degrees(330), clockwise: false)
            ctx.stroke(active, with: .color(Color(panelHex: "38BDF8")), style: StrokeStyle(lineWidth: 2, lineCap: .round))

            // Bottom vernier ticks + focal needle
            for i in 0...6 {
                let x = 6.0 + CGFloat(i) * 4.0
                let major = i % 3 == 0
                let h: CGFloat = major ? 3.6 : 2.0
                ctx.fill(
                    Path(roundedRect: CGRect(x: x - 0.5, y: 27.5 - h / 2, width: 1, height: h), cornerRadius: 0.5),
                    with: .color(.white.opacity(0.30))
                )
            }
            ctx.fill(
                Path(roundedRect: CGRect(x: 21.0, y: 24.5, width: 2.2, height: 6.0), cornerRadius: 1.1),
                with: .color(Color(panelHex: "38BDF8"))
            )
        }
    }
}
