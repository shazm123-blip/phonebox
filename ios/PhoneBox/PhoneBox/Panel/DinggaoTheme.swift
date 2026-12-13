import PhoneBoxKit
import SwiftUI
import UIKit

/// Device-local appearance preference storage and window-level UIKit sync
/// (ensuring returning to `.system` resets `overrideUserInterfaceStyle` on iOS 15+).
enum DinggaoAppearanceStorage {
    static let key = "phonebox.ios.appearance"

    @MainActor
    static func applyToWindows(_ override: DinggaoAppearanceOverride) {
        let style: UIUserInterfaceStyle
        switch override {
        case .system: style = .unspecified
        case .light: style = .light
        case .dark: style = .dark
        }
        for scene in UIApplication.shared.connectedScenes {
            guard let windowScene = scene as? UIWindowScene else { continue }
            for window in windowScene.windows {
                if window.overrideUserInterfaceStyle != style {
                    window.overrideUserInterfaceStyle = style
                }
                // Clear any sticky per-controller override so presented sheets always inherit the window style.
                var vc = window.rootViewController
                while let current = vc {
                    if current.overrideUserInterfaceStyle != .unspecified {
                        current.overrideUserInterfaceStyle = .unspecified
                    }
                    vc = current.presentedViewController
                }
            }
        }
    }
}

extension DinggaoAppearanceOverride {
    var localizedTitle: String {
        switch self {
        case .system: return "跟随系统"
        case .light: return "浅色"
        case .dark: return "深色"
        }
    }
}

/// Semantic Dinggao × Apple HIG stage palette resolved from system appearance
/// and optional desktop theme overrides, with Increase Contrast & Reduce Transparency support.
struct DinggaoStage: Equatable {
    let resolution: DinggaoThemeResolution
    let increasedContrast: Bool
    let reduceTransparency: Bool
    let noShadows: Bool

    static let sharedRGBColorSpace = CGColorSpaceCreateDeviceRGB()

    var isDark: Bool { resolution.isDark }
    var colorScheme: ColorScheme { isDark ? .dark : .light }

    var background: Color { Color(panelHex: resolution.backgroundHex) }
    var surface: Color { Color(panelHex: resolution.surfaceHex) }
    var elevatedSurface: Color { Color(panelHex: resolution.elevatedSurfaceHex) }
    var insetSurface: Color { Color(panelHex: resolution.insetSurfaceHex) }

    var inkPrimary: Color { Color(panelHex: resolution.inkPrimaryHex) }
    var inkSecondary: Color {
        if increasedContrast {
            return isDark ? Color(panelHex: "CBD5E1") : Color(panelHex: "334155")
        }
        return Color(panelHex: resolution.inkSecondaryHex)
    }
    var inkTertiary: Color {
        if increasedContrast { return inkSecondary }
        return Color(panelHex: resolution.inkTertiaryHex)
    }

    /// Sole optical focal accent: Ice-Blue (#38BDF8) in Dark, Cobalt (#2563EB / HC #1D4ED8) in Light.
    var focalAccent: Color {
        if !isDark && increasedContrast { return Color(panelHex: "1D4ED8") }
        if isDark && increasedContrast { return Color(panelHex: "7DD3FC") }
        return Color(panelHex: resolution.focalAccentHex)
    }
    /// High-contrast accent foreground for tinted capsule pills (Light #1D4ED8 = 5.83:1 on 10% Cobalt tint).
    var accentPillForeground: Color {
        if isDark && increasedContrast { return Color(panelHex: "7DD3FC") }
        return Color(panelHex: resolution.accentPillForegroundHex)
    }
    var focalGlow: Color { Color(panelHex: resolution.focalGlowHex) }
    var focalDeep: Color { isDark ? Color(panelHex: "2563EB") : Color(panelHex: "1D4ED8") }
    var warning: Color {
        if !isDark && increasedContrast { return Color(panelHex: "78350F") }
        if isDark && increasedContrast { return Color(panelHex: "FDE68A") }
        return Color(panelHex: resolution.warningHex)
    }
    var danger: Color {
        if !isDark && increasedContrast { return Color(panelHex: "991B1B") }
        if isDark && increasedContrast { return Color(panelHex: "FECACA") }
        return Color(panelHex: resolution.dangerHex)
    }

    var hairline: Color {
        let alpha: Double = increasedContrast ? (isDark ? 0.24 : 0.22) : (isDark ? 0.09 : 0.09)
        return isDark ? .white.opacity(alpha) : Color(panelHex: "0F172A").opacity(alpha)
    }
    var hairlineStrong: Color {
        let alpha: Double = increasedContrast ? (isDark ? 0.34 : 0.30) : (isDark ? 0.15 : 0.16)
        return isDark ? .white.opacity(alpha) : Color(panelHex: "0F172A").opacity(alpha)
    }
    var specularTop: Color {
        isDark ? Color(panelHex: "E0F2FE").opacity(increasedContrast ? 0.32 : 0.20) : .white.opacity(0.92)
    }

    // UIKit bridge colors for CoreGraphics / CADisplayLink high-frequency instruments
    var uiBackground: UIColor { UIColor(panelHex: resolution.backgroundHex) }
    var uiSurface: UIColor { UIColor(panelHex: resolution.surfaceHex) }
    var uiElevatedSurface: UIColor { UIColor(panelHex: resolution.elevatedSurfaceHex) }
    var uiInsetSurface: UIColor { UIColor(panelHex: resolution.insetSurfaceHex) }
    var uiInkPrimary: UIColor { UIColor(panelHex: resolution.inkPrimaryHex) }
    var uiInkSecondary: UIColor {
        if increasedContrast {
            return UIColor(panelHex: isDark ? "CBD5E1" : "334155")
        }
        return UIColor(panelHex: resolution.inkSecondaryHex)
    }
    var uiInkTertiary: UIColor {
        if increasedContrast { return uiInkSecondary }
        return UIColor(panelHex: resolution.inkTertiaryHex)
    }
    var uiFocalAccent: UIColor {
        if !isDark && increasedContrast { return UIColor(panelHex: "1D4ED8") }
        if isDark && increasedContrast { return UIColor(panelHex: "7DD3FC") }
        return UIColor(panelHex: resolution.focalAccentHex)
    }
    var uiFocalGlow: UIColor { UIColor(panelHex: resolution.focalGlowHex) }
    var uiFocalDeep: UIColor { UIColor(panelHex: isDark ? "2563EB" : "1D4ED8") }
    var uiWarning: UIColor {
        if !isDark && increasedContrast { return UIColor(panelHex: "78350F") }
        if isDark && increasedContrast { return UIColor(panelHex: "FDE68A") }
        return UIColor(panelHex: resolution.warningHex)
    }
    var uiDanger: UIColor {
        if !isDark && increasedContrast { return UIColor(panelHex: "991B1B") }
        if isDark && increasedContrast { return UIColor(panelHex: "FECACA") }
        return UIColor(panelHex: resolution.dangerHex)
    }

    static func resolve(
        themeName: String,
        systemScheme: ColorScheme,
        appearanceOverride: DinggaoAppearanceOverride = .system,
        increasedContrast: Bool = false,
        reduceTransparency: Bool = false,
        noShadows: Bool = false
    ) -> DinggaoStage {
        DinggaoStage(
            resolution: DinggaoThemeResolution.resolve(
                themeName: themeName,
                systemIsDark: systemScheme == .dark,
                override: appearanceOverride
            ),
            increasedContrast: increasedContrast,
            reduceTransparency: reduceTransparency,
            noShadows: noShadows
        )
    }

    static let adaptiveAccent = Color(
        UIColor { traits in
            let hc = traits.accessibilityContrast == .high
            if traits.userInterfaceStyle == .dark {
                return UIColor(panelHex: hc ? "7DD3FC" : "38BDF8")
            }
            return UIColor(panelHex: hc ? "1D4ED8" : "2563EB")
        }
    )
}

extension UIColor {
    convenience init(panelHex: String, fallback: UIColor = .systemBlue) {
        let hex = panelHex.trimmingCharacters(in: CharacterSet(charactersIn: "#"))
        guard hex.count == 6, let bits = Int(hex, radix: 16) else {
            self.init(cgColor: fallback.cgColor)
            return
        }
        self.init(
            red: CGFloat((bits >> 16) & 0xFF) / 255.0,
            green: CGFloat((bits >> 8) & 0xFF) / 255.0,
            blue: CGFloat(bits & 0xFF) / 255.0,
            alpha: 1.0
        )
    }
}

private struct DinggaoStageKey: EnvironmentKey {
    static let defaultValue = DinggaoStage.resolve(themeName: "default", systemScheme: .dark)
}

extension EnvironmentValues {
    var dinggaoStage: DinggaoStage {
        get { self[DinggaoStageKey.self] }
        set { self[DinggaoStageKey.self] = newValue }
    }
}

/// Applies Dinggao's dual-layer optical shadow in Light mode and crisp top specular bevel in Dark mode.
struct DinggaoSurfaceChrome: ViewModifier {
    @Environment(\.dinggaoStage) private var stage
    let cornerRadius: CGFloat
    let elevated: Bool
    let suppressShadow: Bool

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        content
            .background(
                shape.fill(elevated ? stage.elevatedSurface : stage.surface)
                    .opacity(stage.reduceTransparency ? 1.0 : (stage.isDark ? 0.96 : 1.0))
            )
            .overlay(
                shape.strokeBorder(
                    LinearGradient(
                        colors: stage.isDark
                            ? [stage.specularTop, stage.hairline, .white.opacity(0.03)]
                            : [Color(panelHex: "0F172A").opacity(stage.increasedContrast ? 0.22 : 0.08),
                               Color(panelHex: "0F172A").opacity(stage.increasedContrast ? 0.18 : 0.06)],
                        startPoint: .top,
                        endPoint: .bottom
                    ),
                    lineWidth: stage.increasedContrast ? 1.25 : 0.85
                )
            )
            .shadow(
                color: (!stage.isDark && !suppressShadow && !stage.noShadows) ? Color(panelHex: "0F172A").opacity(0.045) : .clear,
                radius: 8, x: 0, y: 2
            )
            .shadow(
                color: (!stage.isDark && !suppressShadow && !stage.noShadows) ? Color(panelHex: "0F172A").opacity(0.03) : .clear,
                radius: 2, x: 0, y: 1
            )
    }
}

/// Weak-target `CADisplayLink` trampoline that breaks the `RunLoop -> CADisplayLink -> UIView` retain cycle.
final class DinggaoWeakDisplayLinkProxy: NSObject {
    private weak var target: AnyObject?
    private let selector: Selector

    init(target: AnyObject, selector: Selector) {
        self.target = target
        self.selector = selector
    }

    @objc func tick(_ link: CADisplayLink) {
        guard let target else {
            link.invalidate()
            return
        }
        _ = target.perform(selector, with: link)
    }
}

extension View {
    func dinggaoChrome(cornerRadius: CGFloat, elevated: Bool = false, suppressShadow: Bool = false) -> some View {
        modifier(DinggaoSurfaceChrome(cornerRadius: cornerRadius, elevated: elevated, suppressShadow: suppressShadow))
    }
}
