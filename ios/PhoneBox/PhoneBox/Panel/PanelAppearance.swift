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

/// Only resample when the actual cover changes, independently of position ticks.
struct PanelGlow: View {
    let model: PanelModel
    @ObservedObject var media: PanelFeed
    @Binding var tint: Color
    let accent: Color
    let background: Color
    @Environment(\.dinggaoStage) private var stage

    private var glowOpacity: Double {
        let theme = model.display["theme"].string
        if theme == "amoled" { return 0 }
        if !stage.isDark { return 0.16 }
        if theme == "graphite" { return 0.40 }
        return 0.55
    }

    var body: some View {
        let id = model.display["artTint"].bool(true) ? media.value["artId"].string : ""
        let taskKey = "\(id)|\(model.display["accent"].string)|\(stage.resolution.stageKey)|\(stage.increasedContrast)"
        Group {
            if glowOpacity > 0 {
                AmbientGradient(tint: tint, background: background, opacity: glowOpacity).equatable()
            } else {
                Color.clear
            }
        }
        .allowsHitTesting(false)
        .task(id: taskKey) {
            guard !id.isEmpty, id != "0",
                let r = await model.client.request(method: "GET", pathAndQuery: "/api/art?id=" + id.encoded),
                r.status == 200
            else {
                if !Task.isCancelled { tint = accent }
                return
            }
            let color = await Self.average(r.body)
            if !Task.isCancelled { tint = color ?? accent }
        }
    }

    nonisolated private static func average(_ data: Data) async -> Color? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any]
        let width = properties?[kCGImagePropertyPixelWidth] as? Int ?? 0
        let height = properties?[kCGImagePropertyPixelHeight] as? Int ?? 0
        let image: CGImage?
        // Downsampling already small covers changes the chroma before the 16×16 color pass.
        if width > 0, height > 0, max(width, height) <= 1536 {
            image = CGImageSourceCreateImageAtIndex(source, 0, nil)
        } else {
            image = await AgentPicture.decode(data)?.cgImage
        }
        guard let cg = image, let space = CGColorSpace(name: CGColorSpace.sRGB),
            let ctx = CGContext(
                data: nil, width: cg.width, height: cg.height, bitsPerComponent: 8, bytesPerRow: cg.width * 4,
                space: space,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue),
            let bytes = ctx.data?.assumingMemoryBound(to: UInt8.self)
        else { return nil }
        // Draw 1:1 before sampling. Asking the JPEG decoder for 16×16 can substitute
        // a lower-resolution mip level and change the tint of every page.
        ctx.draw(cg, in: CGRect(x: 0, y: 0, width: cg.width, height: cg.height))
        return artworkTint(bytes, width: cg.width, height: cg.height)
    }

    nonisolated private static func artworkTint(_ bytes: UnsafePointer<UInt8>, width: Int, height: Int) -> Color? {
        guard width > 0, height > 0 else { return nil }
        func axis(_ index: Int, _ length: Int) -> (Int, Int, Double) {
            let position = max(0, (Double(index) + 0.5) * Double(length) / 16 - 0.5)
            let lo = Int(position)
            return (lo, min(lo + 1, length - 1), position - Double(lo))
        }
        var sums = [0, 0, 0]
        for row in 0..<16 {
            let (top, bottom, v) = axis(row, height)
            for col in 0..<16 {
                let (left, right, u) = axis(col, width)
                func sample(_ channel: Int) -> Double {
                    func mix(_ y: Int) -> Double {
                        let offset = y * width * 4 + channel
                        return Double(bytes[offset + 4 * left]) * (1 - u) + Double(bytes[offset + 4 * right]) * u
                    }
                    return (mix(top) * (1 - v) + mix(bottom) * v).rounded()
                }
                let alpha = sample(3)
                guard alpha > 0 else { continue }
                func channel(_ i: Int) -> Int { min(255, Int((sample(i) * 255 / alpha).rounded())) }
                let r = channel(0)
                let g = channel(1)
                let b = channel(2)
                let hi = max(r, g, b)
                if hi >= 30, hi - min(r, g, b) >= 20 {
                    sums[0] += r
                    sums[1] += g
                    sums[2] += b
                }
            }
        }
        guard let peak = sums.max(), peak > 0 else { return nil }
        let channels = sums.map { (Double($0) * 220 / Double(peak)).rounded() / 255 }
        return Color(red: channels[0], green: channels[1], blue: channels[2])
    }
}

// Changing playback position must not invalidate the full-screen gradient.
private struct AmbientGradient: View, Equatable {
    let tint: Color
    let background: Color
    let opacity: Double
    var body: some View {
        Canvas(opaque: true) { context, size in
            context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(background))
            context.withCGContext { cg in
                guard let space = CGColorSpace(name: CGColorSpace.sRGB) else { return }
                let color = UIColor(tint)

                for (x, y, w, h, a) in [(0.1, 1.0, 0.35, 0.42, 0.06), (0.78, 0.30, 0.42, 0.56, 0.16)] {
                    let scaledAlpha = min(1.0, max(0.0, a * opacity))
                    guard
                        let gradient = CGGradient(
                            colorsSpace: space,
                            colors: [
                                color.withAlphaComponent((scaledAlpha * 255).rounded() / 255).cgColor,
                                color.withAlphaComponent(0).cgColor,
                            ] as CFArray, locations: [0, 1])
                    else { continue }
                    cg.saveGState()
                    cg.translateBy(x: x * size.width, y: y * size.height)
                    cg.scaleBy(x: w * size.width, y: h * size.height)
                    cg.drawRadialGradient(
                        gradient, startCenter: .zero, startRadius: 0, endCenter: .zero, endRadius: 1, options: [])
                    cg.restoreGState()
                }
            }
        }
    }
}

struct PanelCaption: View {
    let name: String
    let color: Color
    var body: some View {
        Text(name.uppercased()).tracking(1.54).font(.system(size: 11, weight: .bold)).foregroundColor(color).lineLimit(
            1
        ).frame(height: 14)
    }
}
