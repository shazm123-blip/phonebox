import ImageIO
import PhoneBoxKit
import SwiftUI

extension Color {
    static let panelText = Color(
        UIColor {
            $0.userInterfaceStyle == .light
                ? UIColor(panelHex: "0F172A") : UIColor(panelHex: "F8FAFC")
        })
    static let panelMuted = Color(
        UIColor {
            let hc = $0.accessibilityContrast == .high
            if $0.userInterfaceStyle == .light {
                return UIColor(panelHex: hc ? "334155" : "475569")
            }
            return UIColor(panelHex: hc ? "CBD5E1" : "94A3B8")
        })
    static let panelDim = Color(
        UIColor {
            let hc = $0.accessibilityContrast == .high
            if $0.userInterfaceStyle == .light {
                return UIColor(panelHex: hc ? "334155" : "475569")
            }
            return UIColor(panelHex: hc ? "CBD5E1" : "94A3B8")
        })
}

private struct ArtworkColor: EnvironmentKey {
    static let defaultValue = Color(panelHex: "38BDF8")
}
extension EnvironmentValues {
    var artworkColor: Color {
        get { self[ArtworkColor.self] }
        set { self[ArtworkColor.self] = newValue }
    }
}

/// Preserved as an API-compatible no-op after removing full-screen radial ambient blobs
/// so the matte obsidian (#050608) and porcelain (#F8F9FB) stages remain crisp and calm.
struct PanelGlow: View {
    let model: PanelModel
    @ObservedObject var media: PanelFeed
    @Binding var tint: Color
    let accent: Color
    let background: Color

    var body: some View {
        Color.clear
            .allowsHitTesting(false)
            .onChange(of: accent) { tint = $0 }
    }
}

struct PanelCaption: View {
    let name: String
    let color: Color
    var body: some View {
        Text(name)
            .font(.system(size: 12, weight: .semibold))
            .foregroundColor(color)
            .lineLimit(1)
            .frame(minHeight: 16)
    }
}
