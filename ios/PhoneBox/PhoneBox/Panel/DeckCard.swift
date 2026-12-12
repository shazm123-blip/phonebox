import PhoneBoxKit
import SwiftUI

struct DeckCard: View {
    let type: String
    let options, data: Value
    let model: PanelModel
    @AppStorage private var source: String
    init(type: String, options: Value, data: Value, model: PanelModel, visible: Bool, send: @escaping (String) -> Void)
    {
        self.send = send
        self.visible = visible
        self.type = type
        self.options = options
        self.data = data
        self.model = model
        _source = AppStorage(wrappedValue: "", "phonebox.player." + model.computers[0].id)
    }
    private var player: Value {
        PanelRuntime.player(data, options: options, selection: source)
    }
    let visible: Bool
    @State private var peaks: Value = .null
    private var meterActive: Bool {
        visible
            && ["audio-meter", "audio-mixer", "app-volume", "device-volume", "microphone", "audio-balance"].contains(
                type)
    }
    private static let kinds: [String: [String]] = [
        "app-dock": ["app", "shortcut"], "hotkeys": ["keys"], "macro-pad": ["macro"],
        "window-layouts": ["window-layout"],
        "project-launcher": ["project", "app"], "snippets": ["snippet", "text"], "presentation": ["presentation"],
        "display-profiles": ["display-profile"], "focus-profile": ["focus", "macro"], "meeting-controls": ["meeting"],
        "discord-controls": ["discord"], "meeting-profile": ["meeting", "macro"], "task-runner": ["task"],
        "dev-servers": ["server"],
        "services": ["service"], "workflow-runner": ["workflow"], "script-pad": ["task", "shortcut"],
        "soundboard": ["sound"],
        "radio": ["radio"], "playlists": ["playlist"], "plex-playlists": ["plex-playlist"],
        "audio-routing": ["audio-route"],
        "external-mixer": ["mixer", "mixer-mute"], "midi-pad": ["midi"], "osc-pad": ["osc"],
    ]
    static func handles(_ type: String) -> Bool {
        kinds[type] != nil
            || [
                "pc-listen", "push-to-talk", "power-controls", "audio-profiles", "brightness", "audio-mixer",
                "app-volume", "device-volume", "audio-inputs",
                "audio-outputs", "audio-meter", "microphone", "audio-balance", "panic-mute", "mics-camera-off",
                "desktops", "system-keys",
                "audio-ducking", "media-remote", "media-seek", "media-sleep", "media-sources", "media-modes",
                "power-plans", "equalizer",
            ].contains(type)
    }
    let send: (String) -> Void
    private func command(_ name: String, _ args: String = "") {
        send("controls/command/" + name + (args.isEmpty ? "" : "?" + args))
    }
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                if type != "media-remote" || !options["hideTitle"].bool() {
                    CardHeading(
                        options["title"].string.or(type.replacingOccurrences(of: "-", with: " ").capitalized),
                        "slider.horizontal.3")
                }
                if data["platform"].string == "macos"
                    && [
                        "audio-inputs", "audio-outputs", "app-volume", "microphone", "push-to-talk", "audio-balance",
                        "desktops", "brightness", "power-plans",
                    ].contains(type)
                {
                    CardEmpty("当前 Mac Agent 不支持此控制项", "desktopcomputer")
                } else if ["media-remote", "media-seek", "media-modes", "media-sleep"].contains(type) && player == .null
                {
                    CardEmpty(data["mediaError"].string.or("找不到对应的播放器"), "music.note")
                } else {
                    switch type {
                    case "media-remote", "media-seek": remote
                    case "power-controls":
                        if data["allowPower"].bool() {
                            ForEach(["sleep", "restart", "shutdown", "hibernate"], id: \.self) { id in
                                let option = "show" + id.capitalized
                                let name =
                                    ["sleep": "睡眠", "restart": "重启", "shutdown": "关机", "hibernate": "休眠"][id] ?? id
                                if options[option].bool(id != "hibernate") {
                                    HoldControl(model: model, id: id, label: name, power: true)
                                }
                            }
                        } else {
                            CardEmpty("电脑未启用电源控制", "power")
                        }
                    case "push-to-talk":
                        let mic = data["audio"]["devices"].list.first {
                            $0["direction"].string == "input" && $0["default"].bool()
                        }
                        let id = options["device"].string.or(mic?["id"].string ?? "")
                        if id.isEmpty {
                            CardEmpty("没有可用的麦克风", "mic.slash")
                        } else {
                            HoldControl(model: model, id: id, label: "按住说话", power: false)
                        }
                    case "desktops":
                        Button("上一个桌面") { command("desktop", "value=-1") }
                        Button("下一个桌面") { command("desktop", "value=1") }
                    case "panic-mute", "mics-camera-off":
                        if type == "panic-mute" {
                            Button("全部静音") { command("panic") }
                        } else {
                            Button("静音麦克风并停止 OBS 虚拟相机") { command("mics-camera-off") }
                        }
                        if data["micsToUnmute"].int() > 0 { Button("恢复被 PhoneBox 静音的麦克风") { command("mics-on") } }
                    case "system-keys":
                        Button("锁定电脑") { command("lock") }
                        Button("关闭显示器") { command("monitor-off") }
                    case "audio-ducking":
                        let enabled = data["ducking"].bool()
                        Button(enabled ? "关闭音量衰减" : "启用音量衰减") {
                            command("duck", "op=" + (enabled ? "off" : "on") + "&value=\(options["level"].int(25))")
                        }
                    case "media-sleep":
                        let id = "id=" + player["id"].string.encoded
                        DetailLine(player["name"].string, player["title"].string)
                        if let timer = data["sleep"].list.first(where: { $0["id"] == player["id"] }) {
                            Text("暂停时间 " + moment(timer["at"]))
                        }
                        Button("\(options["minutes"].int(30)) 分钟后暂停") {
                            command("sleep", id + "&value=\(options["minutes"].int(30))")
                        }
                        Button("取消") { command("sleep", id + "&value=0") }
                    case "equalizer": equalizer
                    case "media-modes":
                        let id = "id=" + player["id"].string.encoded
                        let mode = player["repeat"].string
                        DetailLine(player["title"].string.or("未选择播放器"), player["name"].string)
                        Button(player["shuffle"].bool() ? "关闭随机" : "随机播放") {
                            command("media", id + "&op=shuffle&value=" + (player["shuffle"].bool() ? "0" : "1"))
                        }.disabled(!player["canShuffle"].bool())
                        Button("循环 · " + mode) {
                            command(
                                "media", id + "&op=repeat&value=" + (mode == "None" ? "1" : mode == "Track" ? "2" : "0")
                            )
                        }.disabled(!player["canRepeat"].bool())
                    case "brightness": levels(data["monitors"].list, "brightness")
                    case "audio-mixer", "app-volume", "device-volume", "audio-inputs", "audio-outputs", "audio-meter",
                        "microphone", "audio-balance":
                        if type != "app-volume" { levels(data["audio"]["devices"].list, "device") }
                        if type == "app-volume" || type == "audio-mixer" {
                            levels(data["audio"]["sessions"].list, "session")
                        }
                    default: buttons
                    }
                }
            }.buttonStyle(.bordered)
        }.task(id: meterActive) {
            guard meterActive else { return }
            while !Task.isCancelled {
                let levels = await model.serviceSnapshot("controls/levels")
                guard !Task.isCancelled else { return }
                if peaks != levels { peaks = levels }
                try? await Task.sleep(nanoseconds: levels == .null ? 2_000_000_000 : 220_000_000)
            }
        }
    }
    @ViewBuilder private var remote: some View {
        let id = "id=" + player["id"].string.encoded + "&op="
        let players = data["media"].list
        if type == "media-remote", options["showSources"].bool(), options["player"].string.isEmpty {
            Menu {
                ForEach(players.indices, id: \.self) { i in
                    Button(players[i].first("name", "title")) { source = players[i]["id"].string }
                }
            } label: {
                Label(player["name"].string, systemImage: "airplayaudio")
            }
        }
        DetailLine(player.first("title", "name"), player["name"].string)
        if type == "media-seek" {
            if let duration = player["duration"].double, duration > 0, let position = player["position"].double {
                Text(elapsed(position / 1000) + " / " + elapsed(duration / 1000)).font(.caption.monospacedDigit())
                CommitSlider(title: "进度", current: position, limit: duration) {
                    command("media", id + "seek&value=\($0)")
                }
                .disabled(!player["canSeek"].bool()).id(player["id"].string)
            } else {
                CardEmpty("此媒体没有可用的进度信息")
            }
        } else {
            HStack {
                Button {
                    command("media", id + "prev")
                } label: {
                    Image(systemName: "backward.fill")
                }.accessibilityLabel("上一首")
                Button {
                    command("media", id + "playpause")
                } label: {
                    Image(systemName: player["playing"].bool() ? "pause.fill" : "play.fill")
                }.accessibilityLabel("播放或暂停")
                Button {
                    command("media", id + "next")
                } label: {
                    Image(systemName: "forward.fill")
                }.accessibilityLabel("下一首")
            }
        }
    }
    private func label(_ name: String) -> String {
        let lines = options["labels"].string.components(separatedBy: .newlines)
        for line in lines {
            let parts = line.split(separator: "=", maxSplits: 1).map { $0.trimmingCharacters(in: .whitespaces) }
            if parts.count == 2 && parts[0] == name && !parts[1].isEmpty { return parts[1] }
        }
        return name
    }
    @ViewBuilder private func levels(_ entries: [Value], _ kind: String) -> some View {
        let rows = entries.filter { item in
            let input = item["direction"].string == "input"
            let app = options["application"].string
            let devices = options["devices"].names
            return (options["device"].string.isEmpty || item["id"] == options["device"])
                && (!(type == "microphone" || type == "audio-inputs") || input) && (type != "audio-outputs" || !input)
                && (devices.isEmpty || devices.contains(item["id"].string))
                && (app.isEmpty
                    || [item["name"], item["processName"]].contains(where: {
                        $0.string.localizedCaseInsensitiveContains(app)
                    }))
                && (type != "audio-balance"
                    || (!input && item["channels"].int() >= 2
                        && (!options["device"].string.isEmpty || item["default"].bool())))
                && (type != "device-volume" || !input)
        }
        if rows.isEmpty && (type != "audio-mixer" || kind == "device") {
            CardEmpty(data["audio"].serviceError.or(kind == "brightness" ? "没有匹配的显示器" : "没有匹配的音频设备或应用"))
        }
        ForEach(rows.indices, id: \.self) { i in
            let item = rows[i]
            let id = item["id"].string.encoded
            VStack(alignment: .leading) {
                HStack {
                    Text(label(item["name"].string)).font(.subheadline.bold())
                    Spacer()
                    if kind != "brightness" && type != "audio-meter" {
                        Button(item["muted"].bool() ? "恢复" : "静音") {
                            command(kind, "id=" + id + "&muted=" + String(!item["muted"].bool()))
                        }.disabled(!item["canControl"].bool(true))
                    }
                }
                if meterActive {
                    let sample = peaks[kind == "session" ? "sessions" : "devices"].list.first { $0["id"] == item["id"] }
                    if let peak = sample?["peak"].double ?? item["peak"].double {
                        let level = PanelRuntime.meterLevel(peak)
                        if options["meterStyle"].string == "vertical" {
                            GeometryReader { g in
                                Capsule().fill(Color.secondary.opacity(0.2)).overlay(alignment: .bottom) {
                                    Capsule().fill(Color.accentColor).frame(height: g.size.height * level)
                                }
                            }.frame(width: 12, height: 64)
                        } else {
                            ProgressView(value: level)
                        }
                    } else if type == "audio-meter" {
                        Text("暂无电平信号")
                    }
                }
                if type == "audio-inputs" || type == "audio-outputs" {
                    let role = options["role"].string.or("all")
                    let roleIndex = ["console": 0, "media": 1, "communications": 2][role]
                    let chosen =
                        roleIndex.map {
                            data["audio"]["defaults"][item["direction"].string + ":" + String($0)] == item["id"]
                        } ?? item["default"].bool()
                    Button(chosen ? "当前默认" : "设为默认") { command("default", "id=" + id + "&op=" + role.encoded) }
                        .disabled(chosen)
                } else if type == "audio-balance" {
                    ForEach(0..<2, id: \.self) { i in
                        let channels = item["channelVolumes"].list
                        if channels.indices.contains(i), let value = channels[i].double {
                            HStack {
                                Text(i == 0 ? "左" : "右")
                                CommitSlider(title: i == 0 ? "左声道" : "右声道", current: value, limit: 100) { level in
                                    command(
                                        "device",
                                        "id=" + id + "&op=" + (i == 0 ? "left" : "right") + "&value=\(level)")
                                }
                            }
                        }
                    }
                } else if type != "audio-meter",
                    let volume = item[kind == "brightness" ? "brightness" : "volume"].double
                {
                    CommitSlider(
                        title: item["name"].string,
                        current: volume, limit: 100
                    ) {
                        command(kind, "id=" + id + "&value=\($0)")
                    }.disabled(!item["canControl"].bool(true))
                }
            }
        }
    }
    @ViewBuilder private var equalizer: some View {
        let eq = data["equalizer"]
        let limit = min(100, max(1, eq["limit"].int(12)))
        let can = options["control"].bool()
        if !eq["available"].bool() {
            CardEmpty(eq.serviceError.or("此电脑不支持均衡器"))
        } else {
            HStack {
                Button(eq["enabled"].bool() ? "关闭" : "启用") {
                    command("equalizer", "op=" + (eq["enabled"].bool() ? "off" : "on"))
                }.disabled(!can && !eq["enabled"].bool())
                Button("重置") { command("equalizer", "op=reset") }.disabled(!can)
            }
            ForEach(eq["freqs"].list.indices, id: \.self) { i in
                let gains = eq["gains"].list
                if gains.indices.contains(i) {
                    let label = eq["freqs"].list[i].string + " Hz"
                    let gain = gains[i].double ?? 0
                    InfoRow(label, value: "\(gain.formatted()) dB")
                    CommitSlider(title: label, current: (gain + Double(limit)) * 2, limit: Double(limit) * 4) { half in
                        command("equalizer", "op=band&id=\(i)&value=\((half-limit*2)*5)")
                    }.disabled(!can)
                }
            }
        }
    }

    private var actions: [Value] {
        var all = data["actions"].list
        for shortcut in data["shortcuts"].list {
            if case .object(var row) = shortcut {
                row["id"] = .text("shortcut:" + shortcut["id"].string)
                all.append(.object(row))
            }
        }
        var list = all.filter { (Self.kinds[type] ?? []).contains($0["kind"].string) }
        if ["focus-profile", "meeting-profile", "audio-profiles"].contains(type) { list += data["profiles"].list }
        if type == "power-plans" { list = data["powerPlans"].list }
        if type == "media-sources" { list = data["media"].list }
        let ids = options["ids"].names
        return list.filter { ids.isEmpty || ids.contains($0["id"].string) }
    }
    private var buttons: some View {
        let list = actions
        let width: CGFloat =
            type == "external-mixer" || (type == "radio" && options["view"].string == "list") ? 300 : 116
        return LazyVGrid(columns: [GridItem(.adaptive(minimum: width))]) {
            if list.isEmpty { CardEmpty("请在电脑上配置控制项") }
            ForEach(list.indices, id: \.self) { i in
                let row = list[i]
                let id = "id=" + row["id"].string.encoded
                let kind = row["kind"].string
                let name = row.first("name", "title", "label")
                VStack {
                    if kind == "mixer" {
                        InfoRow(name, value: row["state"].string + " dB")
                        CommitSlider(title: name, current: (row["state"].double ?? 0) + 60, limit: 72) {
                            command("action", id + "&value=\($0-60)")
                        }
                    } else {
                        Button {
                            if kind == "profile" || type == "audio-profiles" {
                                command("profile", id)
                            } else if kind == "mixer-mute" {
                                command("action", id + "&value=" + (row["state"].int() > 0 ? "0" : "1"))
                            } else if type == "power-plans" {
                                command("power-plan", id)
                            } else if type == "media-sources" {
                                source = row["id"].string
                            } else {
                                command(
                                    "action",
                                    id + (type == "radio" ? "&op=toggle" : type == "app-dock" ? "&op=focus" : ""))
                            }
                        } label: {
                            HStack {
                                if type == "radio" {
                                    AgentPicture(
                                        client: model.client,
                                        path: "controls/radio-logo?" + id + "&v=" + row.first("rev", "name").encoded,
                                        symbol: "radio"
                                    ).frame(width: 42, height: 42).cornerRadius(7)
                                }
                                if type == "media-sources" && player["id"] == row["id"] {
                                    Image(systemName: "checkmark")
                                }
                                DetailLine(name, row.first("state", "title"))
                            }
                        }
                    }
                    if type == "dev-servers" || type == "soundboard" {
                        Button("停止") {
                            if type == "soundboard" {
                                command("sound-stop", id)
                            } else {
                                command("action", id + "&op=stop")
                            }
                        }
                    }
                }.disabled(!row["available"].bool(true))
            }
        }
    }
}

struct TrackpadCard: View {
    let model: PanelModel
    @State private var last = CGSize.zero
    @State private var delta = CGSize.zero
    @State private var busy = false
    @State private var taps: [String] = []

    var body: some View {
        VStack {
            RoundedRectangle(cornerRadius: 12).fill(Color.secondary.opacity(0.11))
                .overlay(Image(systemName: "hand.point.up.left").font(.largeTitle).foregroundStyle(.secondary))
                .contentShape(Rectangle())
                .highPriorityGesture(
                    DragGesture(minimumDistance: 1).onChanged { event in
                        delta.width += event.translation.width - last.width
                        delta.height += event.translation.height - last.height
                        last = event.translation
                        drain()
                    }.onEnded { _ in last = .zero }
                )
                .reservesPanelDrag()
                .onTapGesture {
                    taps.append("click")
                    drain()
                }
            HStack {
                Button("左键") {
                    taps.append("click")
                    drain()
                }
                Button("右键") {
                    taps.append("rightClick")
                    drain()
                }
            }.buttonStyle(.bordered)
        }
    }
    private func drain() {
        guard !busy else { return }
        let x = Int(max(-500, min(500, delta.width.rounded())))
        let y = Int(max(-500, min(500, delta.height.rounded())))
        let moving = x != 0 || y != 0
        guard moving || !taps.isEmpty else { return }
        let action = moving ? "move" : taps.removeFirst()
        delta.width -= CGFloat(x)
        delta.height -= CGFloat(y)
        let payload: [String: Any] = ["type": action, "dx": x, "dy": y, "delta": 0]
        guard let data = try? JSONSerialization.data(withJSONObject: payload) else { return }
        busy = true
        model.send("trackpad", body: data) { result in
            busy = false
            if result == .null {
                taps.removeAll()
                delta = .zero
            } else {
                drain()
            }
        }
    }
}
