import PhoneBoxKit
import SwiftUI

struct OBSService: View {
    let c: ServiceContext
    private var main: Bool { c.type == "obs" }
    private var state: Value { main ? c.snapshot : c.data }
    private var allowed: Bool { c.o["control"].bool() && (!main || c.data["control"].bool()) }
    private func action(_ verb: String, _ args: String = "") {
        if allowed { c.send((main ? "obs/" : "controls/obs/") + verb + (args.isEmpty ? "" : "?" + args)) }
    }
    var body: some View {
        let s = state
        ServicePage(c.o["title"].string.or(joined("OBS", s["scene"].string)), "video") {
            if !s["connected"].bool() {
                CardEmpty(s.serviceError.or("OBS 未连接"))
            } else {
                Group {
                    switch c.type {
                    case "obs-mixer": mixer
                    case "obs-scenes": scenes
                    case "obs-sources":
                        ServiceRows(s["sources"].list, "当前场景没有来源") { source in
                            let on = source["enabled"].bool()
                            Button {
                                action("source", "id=" + source["id"].string.encoded + "&enabled=" + String(!on))
                            } label: {
                                Label(source["name"].string, systemImage: on ? "eye" : "eye.slash").frame(
                                    maxWidth: .infinity, alignment: .leading)
                            }.tint(on ? .accentColor : .secondary)
                        }
                    case "obs-replay":
                        Button(s["replayActive"].bool() ? "停止回放缓存" : "启动回放缓存") { action("replay") }.disabled(
                            !s["replayAvailable"].bool())
                        Button("保存回放") { action("save-replay") }.disabled(!s["replayActive"].bool())
                    case "obs-camera":
                        Button(s["cameraActive"].bool() ? "停止虚拟摄像头" : "开启虚拟摄像头") { action("camera") }.disabled(
                            !s["cameraAvailable"].bool())
                    case "obs-transition":
                        ForEach(s["transitions"].list.indices, id: \.self) { i in
                            let name = s["transitions"].list[i]["transitionName"].string
                            Button {
                                action("transition", "id=" + name.encoded)
                            } label: {
                                Label(
                                    name,
                                    systemImage: s["transition"].string == name ? "checkmark.circle.fill" : "circle")
                            }
                        }
                        if let duration = s["duration"].double {
                            Text("转场时长 \(s["duration"].int()) ms").font(.caption)
                            CommitSlider(title: "转场时长", current: duration, limit: 10000) {
                                action("duration", "value=\(max(50,($0+25)/50*50))")
                            }
                        } else {
                            Text("当前转场不支持时长调节")
                        }
                    default:
                        recording
                        if main && c.o["scenes"].bool(true) { scenes }
                    }
                }.disabled(!allowed)
                if !allowed { Label("只读", systemImage: "lock").font(.caption).foregroundStyle(.secondary) }
            }
        }
    }
    private var scenes: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 105))]) {
            ForEach(state["scenes"].names, id: \.self) { name in
                Button {
                    action("scene", (main ? "scene=" : "id=") + name.encoded)
                } label: {
                    Label(
                        name,
                        systemImage: state["scene"].string == name ? "checkmark.circle.fill" : "rectangle.on.rectangle"
                    ).lineLimit(2)
                }.tint(state["scene"].string == name ? Color.accentColor : .secondary)
            }
        }
    }
    private var recording: some View {
        let s = state
        return TimelineView(.periodic(from: .now, by: 1)) { clock in
            let dt = max(0, clock.date.timeIntervalSince(c.stamp))
            VStack(alignment: .leading) {
                ForEach(["stream", "record"], id: \.self) { name in
                    let on = s[name + "ing"].bool()
                    let time =
                        (s[name + "Ms"].double ?? 0) / 1000 + (name == "record" && s["recordPaused"].bool() ? 0 : dt)
                    HStack {
                        Circle().fill(on ? Color.red : .secondary).frame(width: 9, height: 9)
                        Text(name == "stream" ? "直播" : "录制")
                        Text(on ? elapsed(time) : "—").monospacedDigit()
                        Spacer()
                        Button(on ? "停止" : "开始") { action(name) }
                    }
                }
                HStack {
                    Button(s["recordPaused"].bool() ? "继续录制" : "暂停录制") { action("pause") }.disabled(
                        !s["recording"].bool())
                    if main && s["micMuted"] != .null {
                        Button {
                            action("mic")
                        } label: {
                            Label(
                                s["micName"].string.or("麦克风"), systemImage: s["micMuted"].bool() ? "mic.slash" : "mic")
                        }
                    }
                }
            }
        }
    }
    @ViewBuilder private var mixer: some View {
        let inputs = state["inputs"].list
        if c.o["layout"].string == "vertical" && !inputs.isEmpty {
            ScrollView(.horizontal) {
                HStack { ForEach(inputs.indices, id: \.self) { i in input(inputs[i], true).frame(width: 98) } }
            }.reservesPanelDrag()
        } else {
            ServiceRows(inputs, "未找到音频输入") { input($0, false) }
        }
    }
    private func input(_ row: Value, _ vertical: Bool) -> some View {
        let id = "id=" + row["id"].string.encoded
        let muted = row["muted"].bool()
        let slider = CommitSlider(title: row["name"].string, current: row["volume"].double ?? 0, limit: 100) {
            action("volume", id + "&value=\($0)")
        }.disabled(row["volume"] == .null)
        let volume = Text(row["volume"].double == nil ? "—" : "\(row["volume"].int())%").monospacedDigit().font(
            .caption)
        let mute = Button {
            action("mute", id + "&enabled=" + String(!muted))
        } label: {
            Image(systemName: muted ? "speaker.slash" : "speaker.wave.2")
        }.disabled(row["muted"] == .null).accessibilityLabel(muted ? "取消静音" : "静音")
        return VStack(spacing: 4) {
            let name = Text(row["name"].string).font(.subheadline.bold()).lineLimit(1)
            if vertical {
                name
                slider.frame(width: 140).rotationEffect(.degrees(-90)).frame(width: 42, height: 146)
                HStack {
                    volume
                    mute
                }
            } else {
                HStack {
                    name
                    Spacer()
                    volume
                    mute
                }
                slider
            }
        }
    }
}

struct TrackRow: View {
    let song: Value
    let covers: Bool
    var body: some View {
        HStack {
            if covers {
                AsyncImage(url: PanelService.spotifyCover(song["image"].string)) { image in
                    image.resizable().scaledToFill()
                } placeholder: {
                    Image(systemName: "music.note")
                }
                .frame(width: 42, height: 42).background(Color.secondary.opacity(0.13)).clipShape(
                    RoundedRectangle(cornerRadius: 7))
            }
            DetailLine(song["name"].string.or("暂无播放内容"), song["artist"].string)
        }.contentShape(Rectangle())
    }
}
struct MusicQueue: View {
    let c: ServiceContext
    private var plex: Bool { c.type == "plex-queue" }
    private var d: Value { c.data }
    private func send(_ action: String, _ id: String = "") {
        c.send(
            "controls/" + (plex ? "plex" : "spotify") + "/action/" + action + (id.isEmpty ? "" : "?id=" + id.encoded))
    }
    var body: some View {
        ServicePage(c.o["title"].string.or(plex ? "Plex" : "Spotify"), "music.note.list") {
            if !d["connected"].bool() {
                CardEmpty(d.serviceError.or("请在电脑上连接播放器"))
            } else {
                let covers = !plex && c.o["covers"].bool(true)
                TrackRow(song: d["current"], covers: covers)
                if c.type == "media-favorites" {
                    favorite
                } else {
                    if !plex && c.o["controls"].bool(true) && d["current"] != .null { controls }
                    Text("接下来").font(.caption.bold()).foregroundStyle(.secondary)
                    ServiceRows(d["queue"].list, d.serviceError.or("队列为空")) { song in
                        Button {
                            send("play-queued", song["id"].string)
                        } label: {
                            TrackRow(song: song, covers: covers)
                        }.buttonStyle(.plain).disabled(song["id"].string.isEmpty)
                    }
                }
            }
        }
    }
    private var favorite: some View {
        let on = d["liked"].bool()
        return Button {
            send(on ? "unfavorite" : "favorite", d["current"]["id"].string)
        } label: {
            Label(on ? "取消收藏" : "收藏", systemImage: on ? "heart.fill" : "heart")
        }.disabled(d["current"]["id"].string.isEmpty)
    }
    private var controls: some View {
        let no = d["disallows"].names
        let playing = d["playing"].bool()
        let modes = ["off", "context", "track"]
        let start = modes.firstIndex(of: d["repeat"].string) ?? 0
        let candidates: [String] = [modes[(start + 1) % 3], modes[(start + 2) % 3]]
        let next: String? = candidates.first { mode in
            mode == "off" || !no.contains("toggling_repeat_\(mode)")
        }
        return LazyVGrid(columns: [GridItem(.adaptive(minimum: 42), spacing: 4)]) {
            Button {
                send("shuffle", String(!d["shuffle"].bool()))
            } label: {
                Image(systemName: "shuffle")
            }.disabled(no.contains("toggling_shuffle")).tint(d["shuffle"].bool() ? .accentColor : .secondary)
                .accessibilityLabel("随机")
            Button {
                send("prev")
            } label: {
                Image(systemName: "backward.fill")
            }.disabled(no.contains("skipping_prev")).accessibilityLabel("上一首")
            Button {
                send(playing ? "pause" : "play")
            } label: {
                Image(systemName: playing ? "pause.fill" : "play.fill")
            }.disabled(no.contains(playing ? "pausing" : "resuming")).accessibilityLabel(playing ? "暂停" : "播放")
            Button {
                send("next")
            } label: {
                Image(systemName: "forward.fill")
            }.disabled(no.contains("skipping_next")).accessibilityLabel("下一首")
            Button {
                if let next { send("repeat", next) }
            } label: {
                Image(systemName: start == 2 ? "repeat.1" : "repeat")
            }.tint(start == 0 ? .secondary : .accentColor).disabled(next == nil).accessibilityLabel("循环")
            favorite.labelStyle(.iconOnly)
        }
    }
}

struct SpotifyLibrary: View {
    let c: ServiceContext
    @State private var tab = "playlists"
    @State private var playlist = Value.null
    @State private var items: [Value] = []
    @State private var more = false
    @State private var page = 0
    @State private var issue = ""
    @State private var retry = 0
    @State private var loaded = -1
    @State private var loading = false
    private var id: String { playlist["id"].string }
    var body: some View {
        ServicePage(c.o["title"].string.or("Spotify 音乐库"), "books.vertical") {
            if id.isEmpty {
                Picker(
                    "音乐库",
                    selection: Binding(
                        get: { tab },
                        set: {
                            tab = $0
                            reset()
                        })
                ) {
                    Text("歌单").tag("playlists")
                    Text("喜欢的歌曲").tag("liked")
                }.pickerStyle(.segmented)
            } else {
                HStack {
                    Button("返回") {
                        playlist = .null
                        reset()
                    }
                    Text(playlist["name"].string).lineLimit(1)
                    Spacer()
                    Button("全部播放") { c.send("controls/spotify/action/play-playlist?id=" + id.encoded) }
                }
            }
            if !issue.isEmpty { Button(issue + " · 重试") { retry += 1 } }
            if !items.isEmpty {
                ServiceRows(items) { item in
                    Button {
                        if tab == "playlists" && id.isEmpty {
                            playlist = item
                            reset()
                        } else {
                            c.send(
                                "controls/spotify/action/play-track?id=" + item["id"].string.encoded
                                    + (id.isEmpty ? "" : "&playlist=" + id.encoded))
                        }
                    } label: {
                        TrackRow(song: item, covers: c.o["covers"].bool(true))
                    }.buttonStyle(.plain).disabled(item["id"].string.isEmpty || !issue.isEmpty)
                }
            } else if !loading && issue.isEmpty {
                CardEmpty("列表为空")
            }
            if loading { ProgressView() } else if more && issue.isEmpty { Button("加载更多") { page += 1 } }
        }.task(id: "\(tab)-\(id)-\(c.visible)-\(page)-\(retry)") {
            guard c.visible else { return }
            var first = loaded == page - 1 ? page : 0
            while !Task.isCancelled {
                loading = true
                var rows = first == 0 ? [] : items
                var last = Value.null
                for n in first...page {
                    last = await c.read(PanelService.library(view: tab, playlist: id, page: n))
                    guard !Task.isCancelled else { return }
                    if !last["connected"].bool() { break }
                    rows += last["items"].list
                }
                loading = false
                guard last["connected"].bool() else {
                    issue = last.serviceError.or("无法读取音乐库")
                    return
                }
                loaded = page
                items = rows
                issue = ""
                more = last["more"].bool()
                first = 0
                try? await Task.sleep(nanoseconds: 600_000_000_000)
            }
        }
    }
    private func reset() {
        items = []
        page = 0
        loaded = -1
        more = false
        issue = ""
    }
}
