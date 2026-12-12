import PhoneBoxKit
import SwiftUI

struct AudioSpectrum: View {
    let model: PanelModel
    @ObservedObject var feed: PanelFeed
    @ObservedObject var media: PanelFeed
    @State private var albumColors = [Color]()
    let options: Value
    let visible: Bool
    @Environment(\.scenePhase) private var phase
    @State private var levels = [Double]()
    @State private var peaks = [Double]()
    @State private var peakTimes = [Date]()
    @State private var lastFrame = Date.distantPast
    @State private var lastStream = Date.distantPast
    @State private var status = "等待电脑音频"
    private var active: Bool { visible && phase == .active }
    private var palette: [Color] {
        switch options["style"].string {
        case "single": return [Color(panelHex: options["color"].string, fallback: .accentColor)]
        case "fire": return [.red, .orange, .yellow]
        case "ice": return [.indigo, .blue, .cyan, .white]
        case "album": return albumColors.isEmpty ? [.accentColor, .white] : albumColors
        default: return [.green, .yellow, .orange, .red]
        }
    }
    private var artwork: String {
        guard active, options["style"].string == "album", status.isEmpty else { return "" }
        let id = media.value["artId"].string
        return id == "0" ? "" : id
    }

    // Average the real cover on the decoding executor, only once per track.
    nonisolated private static func colors(_ bytes: Data) async -> [Color] {
        guard let cover = await AgentPicture.decode(bytes)?.cgImage,
            let context = CGContext(
                data: nil, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return [] }
        context.interpolationQuality = .high
        context.draw(cover, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        guard let pixel = context.data?.assumingMemoryBound(to: UInt8.self), pixel[3] > 0 else { return [] }
        let red = Double(pixel[0]) / 255
        let green = Double(pixel[1]) / 255
        let blue = Double(pixel[2]) / 255
        return [
            Color(red: red * 0.45, green: green * 0.45, blue: blue * 0.45), Color(red: red, green: green, blue: blue),
            Color(red: 0.6 + red * 0.4, green: 0.6 + green * 0.4, blue: 0.6 + blue * 0.4),
        ]
    }

    var body: some View {
        VStack {
            if !options["title"].string.isEmpty { CardHeading(options["title"].string, "waveform") }
            if !status.isEmpty {
                CardEmpty(status, "waveform")
            } else {
                Canvas { context, size in
                    let width = size.width / CGFloat(max(1, levels.count))
                    let gradient = GraphicsContext.Shading.linearGradient(
                        Gradient(colors: palette), startPoint: CGPoint(x: 0, y: size.height), endPoint: .zero)
                    for i in levels.indices {
                        let x = CGFloat(i) * width
                        let height = levels[i] * size.height
                        let bar = CGRect(x: x, y: size.height - height, width: width * 0.8, height: height)
                        context.fill(Path(bar), with: gradient)
                        if options["peaks"].bool(true) && peaks.indices.contains(i) && peaks[i] > 0 {
                            context.fill(
                                Path(
                                    CGRect(
                                        x: x, y: max(0, (1 - peaks[i]) * size.height - 2), width: bar.width, height: 2)),
                                with: gradient)
                        }
                    }
                    if options["segments"].bool(true) {
                        context.blendMode = .clear
                        for y in stride(from: CGFloat(0), to: size.height, by: 8) {
                            context.fill(Path(CGRect(x: 0, y: y, width: size.width, height: 1)), with: .color(.black))
                        }
                    }
                }
            }
        }.task(id: artwork) {
            let id = artwork
            guard !id.isEmpty else {
                albumColors = []
                return
            }
            let reply = await model.client.request(method: "GET", pathAndQuery: "/api/art?id=" + id.encoded)
            guard !Task.isCancelled else { return }
            guard let reply, reply.status == 200 else {
                albumColors = []
                return
            }
            let next = await Self.colors(reply.body)
            if !Task.isCancelled { albumColors = next }
        }.onReceive(feed.$value) { frame in
            if active && !frame["b"].list.isEmpty {
                lastStream = Date()
                update(frame)
            }
        }.task(id: active) {
            guard active else { return }
            while !Task.isCancelled {
                let frame = await model.serviceSnapshot("spectrum")
                guard !Task.isCancelled else { return }
                if frame["active"] == .flag(false) || frame["shown"] == .flag(false) {
                    status = "电脑未提供音频频谱"
                } else if Date().timeIntervalSince(lastStream) > 1 {
                    if frame["b"].list.isEmpty { status = "没有收到频谱数据" } else { update(frame) }
                }
                let poll = status.isEmpty && Date().timeIntervalSince(lastStream) > 1
                try? await Task.sleep(nanoseconds: poll ? 80_000_000 : 2_000_000_000)
            }
        }
    }
    private func update(_ frame: Value) {
        let bands = frame["b"].list
        guard !bands.isEmpty else { return }
        let count = min(48, max(4, options["bars"].int(24)))
        let now = Date()
        let fall = ["slow": 0.55, "fast": 2.0][options["falloff"].string] ?? 1.1
        let decay = max(0, now.timeIntervalSince(lastFrame)) * fall
        lastFrame = now
        status = ""
        if levels.count != count {
            levels = Array(repeating: 0, count: count)
            peaks = levels
            peakTimes = Array(repeating: now, count: count)
        }
        var next = levels
        var caps = peaks
        var times = peakTimes
        for i in 0..<count {
            let a = i * bands.count / count
            let b = max(a + 1, (i + 1) * bands.count / count)
            let magnitude = (bands[a..<b].compactMap(\.double).max() ?? 0) / 100
            next[i] = min(1, max(0, magnitude, levels[i] - decay))
            if next[i] >= caps[i] {
                caps[i] = next[i]
                times[i] = now
            } else if now.timeIntervalSince(times[i]) > 0.45 {
                caps[i] = max(next[i], caps[i] - decay)
            }
        }
        levels = next
        peaks = caps
        peakTimes = times
    }
}
