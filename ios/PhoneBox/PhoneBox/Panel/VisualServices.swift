import PhoneBoxKit
import SwiftUI

struct CameraFrame: View {
    let c: ServiceContext
    var printer: String = ""
    @State private var image: UIImage?
    @State private var status = "正在连接"
    @State private var zoom = false
    @State private var screenFrame = false
    private struct CameraKey: Equatable {
        let visible: Bool
        let printer, widget: String
        let camera, source: Value
    }
    @ViewBuilder private var screenBadge: some View {
        if screenFrame && image != nil {
            Label("电脑屏幕", systemImage: "record.circle").font(.caption.bold()).foregroundColor(.white).padding(5)
                .background(.red, in: Capsule())
        }
    }
    private var source: Value { c.model.config["cameras"].list.first { $0["id"] == c.o["camera"] } ?? .null }
    var body: some View {
        Color.black.overlay {
            if let image {
                Image(uiImage: image).resizable().aspectRatio(
                    contentMode: c.o["fit"].string == "contain" ? .fit : .fill)
            } else {
                CardEmpty(status, "video.slash").foregroundColor(.white)
            }
        }.clipped().overlay(alignment: .bottomLeading) {
            if !c.o["caption"].string.isEmpty {
                Text(c.o["caption"].string).font(.caption).padding(6).foregroundColor(.white).background(
                    .black.opacity(0.65))
            }
        }.overlay(alignment: .topLeading) { screenBadge }
            .onTapGesture { if c.o["enlarge"].bool() && image != nil { zoom = true } }
            .fullScreenCover(isPresented: $zoom) {
                ZStack(alignment: .topTrailing) {
                    Color.black.ignoresSafeArea()
                    if let image { Image(uiImage: image).resizable().scaledToFit().frame(maxHeight: .infinity) }
                    screenBadge.frame(maxWidth: .infinity, alignment: .leading)
                    Button("关闭") { zoom = false }.buttonStyle(.borderedProminent).padding()
                }
            }
            .task(
                id: CameraKey(
                    visible: c.visible, printer: printer, widget: c.widget, camera: c.o["camera"], source: source)
            ) {
                image = nil
                zoom = false
                status = "正在连接"
                guard c.visible else { return }
                let screen = source["screen"].bool() ? "&screen=1" : ""
                let fps = max(1, min(10, source["fps"].int(2)))
                while !Task.isCancelled {
                    let path =
                        printer.isEmpty
                        ? "camera?" + c.widget + screen + (image == nil ? "&fresh=true" : "")
                        : "bambu/camera?" + c.widget + "&printer=" + printer.encoded + "&fresh="
                            + (image == nil ? "1" : "0")
                    let reply = await c.model.client.request(method: "GET", pathAndQuery: "/api/" + path)
                    guard !Task.isCancelled else { return }
                    let delay = printer.isEmpty ? 1000 / fps : (c.o["camera"].string == "live" ? 600 : 10000)
                    // 204 means the displayed camera frame is still current.
                    if reply?.status == 204 {
                        try? await Task.sleep(nanoseconds: UInt64(delay) * 1_000_000)
                        continue
                    }
                    var frame: UIImage?
                    if let reply, reply.status == 200 { frame = await AgentPicture.decode(reply.body) }
                    guard !Task.isCancelled else { return }
                    screenFrame = !screen.isEmpty && printer.isEmpty
                    image = frame
                    if frame == nil {
                        zoom = false
                        status =
                            reply.map { Value.parse($0.body).first("state", "error", "errorKind") }?.or("画面暂不可用")
                            ?? "连接中断"
                    }
                    try? await Task.sleep(nanoseconds: UInt64(frame == nil ? max(2000, delay) : delay) * 1_000_000)
                }
            }
    }
}
struct PictureService: View {
    let c: ServiceContext
    @State private var photos: [String] = []
    @State private var index = 0
    @State private var name = ""
    @State private var image: UIImage?
    @State private var message = "正在读取照片"
    var body: some View {
        if c.type == "camera" {
            CameraFrame(c: c)
        } else {
            Color.clear.overlay {
                if let image {
                    Image(uiImage: image).resizable().aspectRatio(
                        contentMode: c.o["fit"].string == "contain" ? .fit : .fill)
                } else {
                    CardEmpty(message, "photo")
                }
            }.clipped().overlay(alignment: .bottomLeading) {
                if !name.isEmpty {
                    Text(name).font(.caption).padding(5).foregroundColor(.white).background(.black.opacity(0.65))
                }
            }.contentShape(Rectangle()).onTapGesture { advance() }
                .task(id: c.visible) {
                    guard c.visible else { return }
                    var previous: [String] = []
                    while !Task.isCancelled {
                        let d = await c.read("photos")
                        guard !Task.isCancelled else { return }
                        if !d["scanning"].bool() && d != .null {
                            let ids = d["ids"].names
                            if ids != previous || ids.isEmpty {
                                previous = ids
                                photos = c.o["shuffle"].bool(true) ? ids.shuffled() : ids
                                index = 0
                                if ids.isEmpty {
                                    image = nil
                                    name = ""
                                    message = d.serviceError.or("未配置照片")
                                }
                            }
                        } else {
                            message = d["scanning"].bool() ? "扫描照片中" : "无法读取照片"
                        }
                        try? await Task.sleep(nanoseconds: idsDelay(d))
                    }
                }.task(id: "\(c.visible)-\(photos.isEmpty ? "":photos[index%photos.count])") {
                    guard c.visible, !photos.isEmpty else { return }
                    let path = "photos/" + photos[index % photos.count].encoded
                    repeat {
                        let reply = await c.model.client.request(method: "GET", pathAndQuery: "/api/" + path)
                        if let reply, reply.status == 200, let pic = await AgentPicture.decode(reply.body),
                            !Task.isCancelled
                        {
                            image = pic
                            name = ""
                            if c.o["filename"].bool() {
                                let label = await c.read(path + "/name?" + c.widget)
                                if !Task.isCancelled { name = label["name"].string }
                            }
                        } else if !Task.isCancelled {
                            message = "无法加载这张照片"
                        }
                        try? await Task.sleep(
                            nanoseconds: UInt64(max(5, min(3600, c.o["interval"].int(30)))) * 1_000_000_000)
                    } while !Task.isCancelled && photos.count == 1
                    if !Task.isCancelled { advance() }
                }
        }
    }
    private func idsDelay(_ value: Value) -> UInt64 {
        value == .null || value["scanning"].bool() ? 60_000_000_000 : 600_000_000_000
    }
    private func advance() { if !photos.isEmpty { index = (index + 1) % photos.count } }
}

struct LyricsService: View {
    let c: ServiceContext
    @ObservedObject var media: PanelFeed
    @State private var lines: [(time: Double, line: String)] = []
    @State private var plain = ""
    @State private var note = ""
    private var offset: Double {
        var ms = c.o["offset"].double ?? 0
        for row in c.o["playerOffsets"].names {
            let parts = row.components(separatedBy: "=")
            if parts.count == 2,
                parts[0].trimmingCharacters(in: .whitespaces).lowercased() == media.value["app"].string.lowercased(),
                let n = Double(parts[1].trimmingCharacters(in: .whitespaces)), n.isFinite
            {
                ms = n
            }
        }
        return min(5000, max(-5000, ms)) / 1000
    }
    var body: some View {
        let song = media.value
        let time = (song["posMs"].double ?? 0) / 1000 + offset
        let current = lines.lastIndex { $0.time <= time } ?? -1
        VStack {
            CardHeading(c.o["title"].string.or(song["title"].string).or("歌词"), "music.note")
            if !lines.isEmpty && (song["posMs"].double == nil || song["durMs"].int() <= 0) {
                Text("播放器未提供进度").font(.caption).foregroundStyle(.secondary)
                ScrollView { Text(lines.map { $0.line }.joined(separator: "\n")) }
            } else if !lines.isEmpty {
                ScrollViewReader { proxy in
                    ScrollView {
                        VStack(spacing: 12) {
                            ForEach(lines.indices, id: \.self) { i in
                                let line = lines[i]
                                Button {
                                    let target = min(song["durMs"].double ?? 0, max(0, (line.time - offset) * 1000))
                                    c.send("media/seek?ms=\(Int(target.rounded()))")
                                } label: {
                                    Text(line.line.or("♪")).bold().foregroundColor(
                                        current == i ? .accentColor : .secondary
                                    )
                                    .frame(maxWidth: .infinity).contentShape(Rectangle())
                                }.buttonStyle(.plain).disabled(
                                    !song["canSeek"].bool() || song["durMs"].int() <= 0 || !c.visible
                                ).id(i)
                            }
                        }.frame(maxWidth: .infinity)
                    }.onAppear { proxy.scrollTo(max(0, current), anchor: .center) }.onChange(of: current) {
                        proxy.scrollTo(max(0, $0), anchor: .center)
                    }
                }
            } else if !plain.isEmpty {
                ScrollView { Text(plain) }
            } else {
                CardEmpty(note.or("正在查找歌词"), "music.note")
            }
            Text("LRCLIB").font(.caption2).foregroundStyle(.secondary)
        }.task(id: "\(c.visible)-\(song["title"])-\(song["artist"])-\(song["album"])-\(song["durMs"])-\(c.o)") {
            guard c.visible else { return }
            lines = []
            plain = ""
            note = ""
            guard c.o["lookup"].bool() else {
                note = "未启用歌词查询"
                return
            }
            guard !song["title"].string.isEmpty else {
                note = "等待播放"
                return
            }
            while !Task.isCancelled {
                let d = await c.read("lyrics?" + c.widget)
                guard !Task.isCancelled else { return }
                if d["status"].string == "off" {
                    note = "电脑未启用歌词查询"
                    return
                }
                if d["status"].string == "idle" {
                    note = "等待可识别的歌曲"
                    return
                }
                if ["ok", "notfound"].contains(d["status"].string) {
                    lines = PanelService.lyrics(d["synced"].string)
                    if c.o["plain"].bool(true) { plain = d["plain"].string }
                    note = d["instrumental"].bool() ? "纯音乐" : "未找到歌词"
                    return
                }
                note = "暂时无法获取歌词"
                try? await Task.sleep(nanoseconds: 30_000_000_000)
            }
        }
    }
}

struct JellyfinService: View {
    let c: ServiceContext
    var body: some View {
        let d = c.data
        ServicePage("Jellyfin", "tv") {
            if d["state"].string != "ok" {
                CardEmpty(d.serviceError.or(d["state"].string.or("请在电脑配置 Jellyfin")))
            } else {
                let playing = c.o["playing"].bool(true) ? d["playing"].list : []
                if !playing.isEmpty {
                    Text("正在播放").font(.headline)
                    ServiceRows(playing) { p in
                        HStack {
                            poster(p["item"])
                            VStack(alignment: .leading) {
                                title(p["item"])
                                Text(joined(p["user"].string, p["device"].string)).font(.caption)
                                Label(
                                    (p["position"].double.map(elapsed) ?? "")
                                        + (p["duration"].double.map { " / " + elapsed($0) } ?? ""),
                                    systemImage: p["paused"].bool() ? "pause.fill" : "play.fill"
                                ).font(.caption.monospacedDigit())
                            }
                        }
                    }
                }
                if !d["userError"].string.isEmpty { Text(d["userError"].string).foregroundColor(.orange) }
                shelf("resume", "继续观看")
                shelf("latest", "最近添加")
                if playing.isEmpty && ["resume", "latest"].allSatisfy({ !c.o[$0].bool(true) || d[$0].list.isEmpty }) {
                    CardEmpty("暂无影片")
                }
            }
        }
    }
    @ViewBuilder private func shelf(_ key: String, _ label: String) -> some View {
        let items = Array(c.data[key].list.prefix(min(12, max(1, c.o["limit"].int(8)))))
        if c.o[key].bool(true) && !items.isEmpty {
            Text(label).font(.headline)
            ScrollView(.horizontal) {
                LazyHStack(alignment: .top) {
                    ForEach(items.indices, id: \.self) { i in
                        VStack(alignment: .leading) {
                            poster(items[i])
                            title(items[i])
                        }.frame(width: 90)
                    }
                }
            }.reservesPanelDrag()
        }
    }
    private func title(_ item: Value) -> some View {
        let season = item["season"] == .null ? "" : "S" + item["season"].string
        let episode = item["episode"] == .null ? "" : "E" + item["episode"].string
        return VStack {
            DetailLine(item["title"].string, joined(season + episode, item["name"].string, item["year"].string))
            if item["progress"].double != nil { ProgressView(value: item.percent("progress")) }
        }
    }
    private func poster(_ item: Value) -> some View {
        let key = item["poster"].string
        return AgentPicture(
            client: c.model.client, path: key.isEmpty ? "" : "jellyfin/poster?id=" + key.encoded,
            symbol: "film"
        )
        .frame(width: 80, height: 116).cornerRadius(8).id(key + item["tag"].string)
    }
}
