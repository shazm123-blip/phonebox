import ImageIO
import PhoneBoxKit
import SwiftUI

/// Keep the existing artwork visible while decoding the next track off the main thread.
struct AgentPicture: View {
    let client: AgentClient
    let path: String
    var symbol = "music.note"
    var fit = false
    var discPlaceholder = false
    @State private var image: UIImage?
    var body: some View {
        Color.secondary.opacity(discPlaceholder ? 0 : 0.12).overlay {
            if let image {
                Image(uiImage: image).resizable().aspectRatio(contentMode: fit ? .fit : .fill)
            } else if discPlaceholder {
                DinggaoMediaDiscPlaceholder()
            } else if !symbol.isEmpty {
                Image(systemName: symbol).font(.largeTitle).foregroundColor(.accentColor)
            }
        }.clipped().task(id: path) {
            guard !path.isEmpty else {
                image = nil
                return
            }
            guard let reply = await client.request(method: "GET", pathAndQuery: "/api/" + path),
                reply.status == 200, !Task.isCancelled
            else {
                if !Task.isCancelled { image = nil }
                return
            }
            let next = await Self.decode(reply.body)
            if !Task.isCancelled { image = next }
        }
    }

    nonisolated static func decode(_ data: Data) async -> UIImage? {
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: 1536,
            kCGImageSourceShouldCacheImmediately: true,
        ]
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
            let cg = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
        else { return nil }
        return UIImage(cgImage: cg)
    }
}

struct CommitSlider: View {
    let title: String
    let current: Double
    let limit: Double
    let commit: (Int) -> Void
    @State private var drag: Double?
    var body: some View {
        Slider(
            value: Binding(get: { min(max(1, limit), max(0, drag ?? current)) }, set: { drag = $0 }),
            in: 0...max(1, limit),
            onEditingChanged: { active in
                if !active, let drag {
                    commit(Int(exactly: drag.rounded()) ?? 0)
                    self.drag = nil
                }
            }
        ).accessibilityLabel(title).reservesPanelDrag()
    }
}

struct VolumeBar: View {
    let model: PanelModel
    @ObservedObject var feed: PanelFeed
    var path = "volume"
    @Environment(\.dinggaoStage) private var stage
    var body: some View {
        let muted = feed.value["muted"].bool()
        let enabled = feed.value["canControl"].bool(true) && feed.value["volume"].double != nil
        HStack(spacing: 6) {
            DinggaoMuteButton(muted: muted) {
                model.send(path + "?op=mute")
            }
            .disabled(!enabled)

            DinggaoLiquidGlassVolumeSlider(
                value: feed.value["volume"].double ?? 0,
                muted: muted,
                enabled: enabled
            ) { level in
                model.send(path + "?level=\(level)")
            }

            if let vol = feed.value["volume"].double {
                Text("\(Int(vol.rounded()))%")
                    .font(.system(size: 12, weight: .medium, design: .monospaced))
                    .monospacedDigit()
                    .foregroundColor(stage.inkSecondary)
                    .frame(width: 34, alignment: .trailing)
                    .accessibilityHidden(true)
            }
        }
    }
}

private struct MediaVolume: View {
    let model: PanelModel
    @ObservedObject var feed: PanelFeed
    let path: String
    let showNumber: Bool
    @Environment(\.panelReadingWidth) private var readingWidth
    @Environment(\.dinggaoStage) private var stage

    var body: some View {
        let muted = feed.value["muted"].bool()
        let enabled = feed.value["canControl"].bool(true) && feed.value["volume"].double != nil
        HStack(spacing: 4) {
            DinggaoMuteButton(muted: muted) {
                model.send(path + "?op=mute")
            }
            .disabled(!enabled)

            DinggaoLiquidGlassVolumeSlider(
                value: feed.value["volume"].double ?? 0,
                muted: muted,
                enabled: enabled
            ) { level in
                model.send(path + "?level=\(level)")
            }

            if showNumber, let vol = feed.value["volume"].double {
                Text("\(Int(vol.rounded()))")
                    .panelFont(size: 11.5, weight: .medium, design: .monospaced)
                    .monospacedDigit()
                    .foregroundColor(stage.inkSecondary)
                    .frame(width: readingWidth == nil ? 24 : nil, alignment: .trailing)
                    .fixedSize(horizontal: true, vertical: false)
                    .accessibilityHidden(true)
            }
        }
    }
}

struct MediaCard: View {
    let model: PanelModel
    @ObservedObject var feed: PanelFeed
    let options: Value
    @Environment(\.dinggaoStage) private var stage

    @Environment(\.panelReadingWidth) private var readingWidth

    var body: some View {
        Group {
            if let width = readingWidth {
                player(width: width, height: nil)
            } else {
                GeometryReader { geo in player(width: geo.size.width, height: geo.size.height) }
            }
        }
        .buttonStyle(.plain)
    }

    private func player(width: CGFloat, height: CGFloat?) -> some View {
        let hPad: CGFloat = 16
        let vPad: CGFloat = 16
        let w = max(1, width - hPad * 2)
        let h = max(1, (height ?? 0) - vPad * 2)
        let large = w >= 420 && h >= 260
        let duration = feed.value["durMs"].double ?? 0
        let playing = feed.value["playing"].bool()
        let perApp = options["volume"].bool()
        let showSeek = (height == nil || h > 165) && duration > 0
        let showInlineVolume = height != nil && w >= 330
        let showStackedVolume = !showInlineVolume && (height == nil || h >= 250)

        return VStack(spacing: large ? 12 : 8) {
            if height == nil || h > 110 {
                track(width: w, height: h, large: large, showSeek: showSeek, playing: playing)
                    .frame(maxHeight: .infinity)
            }

            if showSeek {
                TimelineView(.periodic(from: .now, by: playing ? 1 : 60)) { clock in
                    DinggaoVernierSeekBar(
                        positionMs: position(clock.date),
                        durationMs: duration,
                        canSeek: feed.value["canSeek"].bool(true)
                    ) { targetMs in
                        model.send("media/seek?ms=\(targetMs)")
                    }
                }
            }

            HStack(spacing: large ? 8 : 4) {
                HStack(spacing: large ? 8 : 4) {
                    DinggaoTransportIconButton(symbolName: "backward.end.fill", label: "上一首", large: large) {
                        model.send("media/prev")
                    }

                    TimelineView(.periodic(from: .now, by: playing ? 1 : 60)) { clock in
                        let frac = duration > 0 ? min(1, max(0, position(clock.date) / duration)) : 0
                        DinggaoPlayPauseMorphButton(
                            playing: playing,
                            size: large ? 56 : 52,
                            progress: frac,
                            suppressShadow: model.display["noShadows"].bool()
                        ) {
                            model.send("media/playpause")
                        }
                    }

                    DinggaoTransportIconButton(symbolName: "forward.end.fill", label: "下一首", large: large) {
                        model.send("media/next")
                    }
                }

                if showInlineVolume {
                    Rectangle()
                        .fill(stage.hairline)
                        .frame(width: 1, height: 22)
                        .padding(.horizontal, 4)
                        .accessibilityHidden(true)

                    MediaVolume(
                        model: model,
                        feed: model.feed(perApp ? "mediaAudio" : "audio"),
                        path: perApp ? "media/volume" : "volume",
                        showNumber: w >= 390
                    )
                }
            }

            if showStackedVolume {
                MediaVolume(
                    model: model,
                    feed: model.feed(perApp ? "mediaAudio" : "audio"),
                    path: perApp ? "media/volume" : "volume",
                    showNumber: true
                )
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding(.horizontal, hPad)
        .padding(.vertical, vPad)
    }

    private func position(_ date: Date) -> Double {
        let m = feed.value
        let pos = m["posMs"].double ?? 0
        guard m["playing"].bool() else { return pos }
        let age = min(5000, max(0, m["ageMs"].double ?? 0))
        let rate = m["playbackRate"].double ?? 1
        // Extrapolate only until the next scheduled media poll.
        return pos + max(0, min(4000, date.timeIntervalSince(feed.receivedAt) * 1000) + age) * (rate > 0 ? rate : 1)
    }

    private func track(width: CGFloat, height: CGFloat, large: Bool, showSeek: Bool, playing: Bool) -> some View {
        let m = feed.value
        let art = m["artId"].string
        let controlsReserve: CGFloat = (large ? 64 : 56) + (showSeek ? 66 : 8) + 24
        let artSize = max(54, min(width * 0.34, height * 0.56, max(54, height - controlsReserve)))
        let artRadius: CGFloat = 12
        let centered = options["align"].string == "center"
        let spacing = max(12, min(20, width * 0.036))
        let textWidth = max(1, width - artSize - spacing)
        let titlePt = min(28, max(14, height * 0.072))
        let artistPt = min(17, max(12, height * 0.045))
        let suppressShadow = model.display["noShadows"].bool()

        return HStack(spacing: spacing) {
            let artShape = RoundedRectangle(cornerRadius: artRadius, style: .continuous)
            AgentPicture(
                client: model.client,
                path: art.isEmpty || art == "0" ? "" : "art?id=" + art.encoded,
                fit: options["artworkFit"].string == "fit",
                discPlaceholder: true
            )
            .frame(width: artSize, height: artSize)
            .clipShape(artShape)
            .overlay(
                artShape.strokeBorder(
                    LinearGradient(
                        colors: stage.isDark
                            ? [stage.specularTop.opacity(0.9), stage.hairline]
                            : [Color(panelHex: "0F172A").opacity(0.10), Color(panelHex: "0F172A").opacity(0.06)],
                        startPoint: .top,
                        endPoint: .bottom
                    ),
                    lineWidth: 0.85
                )
            )
            .shadow(
                color: suppressShadow ? .clear : (stage.isDark ? .black.opacity(0.42) : Color(panelHex: "0F172A").opacity(0.10)),
                radius: 12, x: 0, y: 6
            )

            VStack(alignment: centered ? .center : .leading, spacing: 6) {
                HStack(spacing: 8) {
                    sourcePill(appName: m["app"].string.or("正在播放"), multiplePlayers: m["players"].int() > 1)
                    DinggaoMicroEqualizer(playing: playing)
                }

                if readingWidth != nil {
                    Text(m["title"].string.or("暂无播放内容")).font(.headline)
                    let subtitle = m.first("artist", "album")
                    if !subtitle.isEmpty { Text(subtitle).font(.subheadline).foregroundColor(stage.inkSecondary) }
                } else {
                    TrackTitle(
                        title: m["title"].string.or("暂无播放内容"),
                        pointSize: titlePt,
                        centered: centered,
                        availableWidth: textWidth,
                        inkPrimaryHex: stage.resolution.inkPrimaryHex
                    )
                    .equatable()

                    let subtitle = m.first("artist", "album")
                    if !subtitle.isEmpty {
                        Text(subtitle)
                            .font(.system(size: artistPt, weight: .regular))
                            .foregroundColor(stage.inkSecondary)
                            .lineLimit(1)
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: centered ? .center : .leading)
        }
    }

    @ViewBuilder
    private func sourcePill(appName: String, multiplePlayers: Bool) -> some View {
        let label = HStack(spacing: 4) {
            Text(appName)
                .font(readingWidth == nil ? .system(size: 12, weight: .semibold) : .caption.weight(.semibold))
                .foregroundColor(stage.inkSecondary)
                .lineLimit(readingWidth == nil ? 1 : nil)
            if multiplePlayers {
                Image(systemName: "arrow.triangle.2.circlepath")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundColor(stage.focalAccent)
            }
        }

        if multiplePlayers {
            Button {
                model.send("media/select?step=1")
            } label: {
                label
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(Capsule(style: .continuous).fill(stage.insetSurface))
                    .overlay(Capsule(style: .continuous).strokeBorder(stage.hairline, lineWidth: 0.75))
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(Rectangle())
            }
            .padding(.vertical, -10)
            .accessibilityLabel("切换播放器，当前 \(appName)")
        } else {
            label
        }
    }
}

struct ShortcutCard: View {
    let model: PanelModel
    let options: Value
    let single: Bool
    @ObservedObject var feed: PanelFeed
    private var keys: [Value] {
        let all = model.config["shortcuts"].list
        let ids = single ? [options["id"].string] : options["ids"].list.map(\.string)
        return ids.isEmpty ? all : ids.compactMap { id in all.first { $0["id"].string == id } }
    }
    var body: some View {
        if keys.isEmpty {
            CardEmpty("请在电脑上配置快捷键", "command")
        } else if single, let key = keys.first {
            button(key)
        } else {
            ScrollView {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 92), spacing: 8)], spacing: 8) {
                    ForEach(keys.indices, id: \.self) { i in button(keys[i]).frame(minHeight: 80) }
                }
            }
        }
    }
    private func button(_ key: Value) -> some View {
        let id = key["id"].string
        let other = feed.value["cycles"][id].string
        let face = model.config["shortcuts"].list.first { $0["id"].string == other } ?? key
        let tint = Color(panelHex: face["color"].string, fallback: .accentColor)
        return Button {
            model.send("run/" + id.encoded)
        } label: {
            VStack(spacing: 5) {
                if face["iconRev"] != .null {
                    AgentPicture(
                        client: model.client,
                        path: "shortcuts/icon?id=" + face["id"].string.encoded + "&v=" + face["iconRev"].string.encoded,
                        symbol: "command"
                    ).frame(width: 36, height: 36)
                } else {
                    Text(face["icon"].string.or("⌘")).font(.title)
                }
                Text(face["label"].string.or(id)).font(.footnote.bold()).lineLimit(2)
            }.padding(6).frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(
                    tint.opacity(feed.value["toggles"][id].bool() ? 0.52 : 0.18), in: RoundedRectangle(cornerRadius: 12)
                )
        }.buttonStyle(.plain).contextMenu {
            if key["hold"].bool() || key["longPress"].string != "" {
                Button("长按操作") { model.send("run/" + id.encoded + "?hold=true") }
            }
        }
    }
}

/// SwiftUI's default text layout can tighten punctuation, balance lines and
/// break the title at a different word. Use the available line width directly.
private struct TrackTitle: View, Equatable {
    let title: String
    let pointSize: CGFloat
    let centered: Bool
    let availableWidth: CGFloat
    let inkPrimaryHex: String
    @Environment(\.dinggaoStage) private var stage
    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.title == rhs.title && lhs.pointSize == rhs.pointSize && lhs.centered == rhs.centered
            && lhs.availableWidth == rhs.availableWidth && lhs.inkPrimaryHex == rhs.inkPrimaryHex
    }
    private func attributedTitle(_ attributes: [NSAttributedString.Key: Any]) -> NSAttributedString {
        let string = NSMutableAttributedString(string: title, attributes: attributes)
        // Core Text scales its automatic CJK fallback. The panel uses a full em
        // for Han glyphs and tabular advances for Latin digits.
        if let han = UIFont(name: "PingFangSC-Semibold", size: pointSize * 0.986) {
            let text = title as NSString
            var start = 0
            while start < text.length {
                let range = text.rangeOfComposedCharacterSequence(at: start)
                let scalar = text.character(at: start)
                if (0x3400...0x9fff).contains(scalar) || (0x3000...0x303f).contains(scalar)
                    || (0xff01...0xff60).contains(scalar)
                {
                    string.addAttribute(.font, value: han, range: range)
                }
                start = NSMaxRange(range)
            }
        }
        return string
    }

    var body: some View {
        let font = UIFont.monospacedDigitSystemFont(ofSize: pointSize, weight: .semibold)
        let attributes: [NSAttributedString.Key: Any] = [
            .font: font,
            .foregroundColor: stage.uiInkPrimary,
        ]
        let string = attributedTitle(attributes)
        let leading = pointSize * 1.2
        let width = CTLineGetTypographicBounds(CTLineCreateWithAttributedString(string), nil, nil, nil)
        Color.clear.overlay {
            Canvas { context, size in
                let setter = CTTypesetterCreateWithAttributedString(string)
                var start = 0
                for index in 0..<2 where start < string.length {
                    let suggested = CTTypesetterSuggestLineBreak(setter, start, size.width)
                    let count =
                        suggested > 0
                        ? suggested : (title as NSString).rangeOfComposedCharacterSequence(at: start).length
                    var line = CTTypesetterCreateLine(setter, CFRange(location: start, length: count))
                    if index == 1 && start + count < string.length {
                        let remainder = CTTypesetterCreateLine(
                            setter, CFRange(location: start, length: string.length - start))
                        let token = CTLineCreateWithAttributedString(
                            NSAttributedString(string: "…", attributes: attributes))
                        line = CTLineCreateTruncatedLine(remainder, size.width, .end, token) ?? line
                    }
                    let x = centered ? CTLineGetPenOffsetForFlush(line, 0.5, size.width) : 0
                    let y = leading * (CGFloat(index) + 0.5) + (font.ascender + font.descender) / 2 - 0.5
                    context.withCGContext { ctx in
                        ctx.saveGState()
                        ctx.textMatrix = .identity
                        ctx.translateBy(x: x, y: y)
                        ctx.scaleBy(x: 1, y: -1)
                        ctx.textPosition = .zero
                        CTLineDraw(line, ctx)
                        ctx.restoreGState()
                    }
                    start += count
                }
            }
        }.frame(height: leading * (width > availableWidth ? 2 : 1))
            .accessibilityElement(children: .ignore).accessibilityLabel(title)
    }
}
