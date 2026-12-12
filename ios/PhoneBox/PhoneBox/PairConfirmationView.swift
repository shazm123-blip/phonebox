import SwiftUI
import PhoneBoxKit

/// Shown before anything is sent to the computer. The check code is the short value the settings page shows
/// next to the QR code, so a link that came from someone else is easy to spot.
struct PairConfirmationView: View {
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var colorSchemeContrast
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    let link: PairLink
    let busy: Bool
    let errorMessage: String?
    var onCancel: () -> Void
    var onConfirm: () -> Void

    private var stage: DinggaoStage {
        DinggaoStage.resolve(
            themeName: "default",
            systemScheme: colorScheme,
            increasedContrast: colorSchemeContrast == .increased,
            reduceTransparency: reduceTransparency
        )
    }

    var body: some View {
        let cardShape = RoundedRectangle(cornerRadius: 16, style: .continuous)
        ZStack {
            stage.background.ignoresSafeArea()
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("确认配对此电脑？")
                            .font(.title.weight(.bold))
                            .foregroundColor(stage.inkPrimary)
                        Text(link.computerName)
                            .font(.title3.weight(.semibold))
                            .foregroundColor(stage.focalAccent)
                    }

                    if let errorMessage {
                        Label {
                            Text(errorMessage)
                                .font(.footnote)
                                .fixedSize(horizontal: false, vertical: true)
                        } icon: {
                            Image(systemName: "exclamationmark.triangle.fill")
                        }
                        .foregroundColor(stage.warning)
                        .padding(12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(
                            RoundedRectangle(cornerRadius: 12, style: .continuous)
                                .fill(stage.warning.opacity(stage.isDark ? 0.14 : 0.10))
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 12, style: .continuous)
                                .strokeBorder(stage.warning.opacity(stage.isDark ? 0.34 : 0.26), lineWidth: 0.85)
                        )
                    }

                    VStack(spacing: 8) {
                        InfoRow("地址", value: link.hosts.joined(separator: ", "))
                        Rectangle().fill(stage.hairline).frame(height: 0.75)
                        InfoRow("端口", value: String(link.port))
                    }
                    .font(.subheadline)
                    .foregroundColor(stage.inkPrimary)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                    .background(cardShape.fill(stage.surface))
                    .overlay(cardShape.strokeBorder(stage.hairline, lineWidth: 0.85))
                    .shadow(
                        color: stage.isDark ? .clear : Color(panelHex: "0F172A").opacity(0.045),
                        radius: 8, x: 0, y: 2
                    )

                    VStack(alignment: .leading, spacing: 8) {
                        Text("安全核对码")
                            .font(.caption.weight(.medium))
                            .foregroundColor(stage.inkSecondary)
                        Text(link.checkCode)
                            .font(.system(.largeTitle, design: .monospaced).weight(.bold))
                            .tracking(1.2)
                            .foregroundColor(stage.inkPrimary)
                            .minimumScaleFactor(0.75)
                            .lineLimit(1)
                        Text("请确认与电脑二维码旁显示的核对码一致，如不一致请立即取消。")
                            .font(.footnote)
                            .foregroundColor(stage.inkSecondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .padding(16)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(cardShape.fill(stage.surface))
                    .overlay(
                        cardShape.strokeBorder(
                            stage.focalAccent.opacity(stage.isDark ? 0.30 : 0.24),
                            lineWidth: 0.9
                        )
                    )
                    .shadow(
                        color: stage.isDark ? .clear : Color(panelHex: "0F172A").opacity(0.045),
                        radius: 8, x: 0, y: 2
                    )

                    VStack(alignment: .leading, spacing: 4) {
                        Text("证书指纹 (SHA-256)")
                            .font(.caption.weight(.medium))
                            .foregroundColor(stage.inkTertiary)
                        Text(link.fingerprint)
                            .font(.system(.caption, design: .monospaced))
                            .foregroundColor(stage.inkSecondary)
                            .textSelection(.enabled)
                    }

                    // Equal-width buttons (buttons.md › Style) with inline progress state
                    HStack(spacing: 12) {
                        Button(role: .cancel, action: onCancel) {
                            Text("取消")
                                .font(.body.weight(.medium))
                                .foregroundColor(stage.inkPrimary)
                                .frame(maxWidth: .infinity, minHeight: 44)
                        }
                        .buttonStyle(.bordered)
                        .tint(stage.inkSecondary)
                        .controlSize(.large)
                        .disabled(busy)

                        Button(action: onConfirm) {
                            HStack(spacing: 8) {
                                if busy {
                                    ProgressView()
                                        .tint(stage.inkSecondary)
                                }
                                Text(busy ? "配对中…" : "配对")
                                    .font(.body.weight(.semibold))
                                    .foregroundColor(
                                        busy
                                            ? stage.inkSecondary
                                            : (stage.isDark ? Color(panelHex: "050608") : .white)
                                    )
                            }
                            .frame(maxWidth: .infinity, minHeight: 44)
                        }
                        .buttonStyle(.borderedProminent)
                        .tint(stage.focalAccent)
                        .controlSize(.large)
                        .disabled(busy)
                    }
                    .padding(.top, 4)

                    if busy {
                        Text("正在校验服务器证书并完成配对…")
                            .font(.footnote)
                            .foregroundColor(stage.inkSecondary)
                            .frame(maxWidth: .infinity, alignment: .center)
                    }
                }
                .padding(.horizontal, horizontalSizeClass == .compact ? 16 : 24)
                .padding(.vertical, 24)
                .frame(maxWidth: 620, alignment: .leading)
                .frame(maxWidth: .infinity)
            }
        }
    }
}
