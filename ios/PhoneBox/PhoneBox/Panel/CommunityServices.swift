import PhoneBoxKit
import SwiftUI

struct DiscordService: View {
    let c: ServiceContext
    @State private var tab = "voice"
    @State private var detail = Value.null
    @State private var guild = ""
    @State private var seenChannel = ""
    @State private var seenAt: Double = 0
    @State private var readAt: Double = 0
    private var readKey: String { "discord.chat." + c.model.computers[0].id + "." + seenChannel }
    @State private var picker = false
    @State private var cursor = 0
    @State private var cleared = Set<String>()
    private var d: Value { c.data }
    private var s: Value { c.snapshot }
    private var full: Bool { c.type == "discord" }
    private var section: String {
        full ? tab : c.type == "discord-chat" ? "chat" : c.type == "discord-pings" ? "pings" : "bar"
    }
    private var control: Bool { d["control"].bool() && c.o["control"].bool() }
    @State private var voiceServer = ""
    private var watching: String {
        guard c.visible, full, section == "voice", c.o["channels"].bool(true), s["connected"].bool() else { return "" }
        let groups = Set(s["channels"].list.map { $0["guildId"].string }.filter { !$0.isEmpty })
        if groups.contains(voiceServer) { return voiceServer.encoded }
        return groups.sorted().prefix(10).map { $0.encoded }.joined(separator: ",")
    }
    private var subpath: String {
        switch section {
        case "chat":
            guard d["chat"].bool() || d["chatTab"].bool() else { return "" }
            if picker { return "discord/chat?picker=true" + (guild.isEmpty ? "" : "&guild=" + guild.encoded) }
            return full ? "discord/chat" : "discord/chat?peek=true"
        case "share": return d["share"].bool() ? "discord/share?apps=true" : ""
        case "bar": return d["shareState"].bool() ? "discord/share" : ""
        case "sounds": return "discord/sounds"
        default: return ""
        }
    }
    var body: some View {
        Group {
            if section == "pings" { ticker } else if section == "bar" { callBar } else { expanded }
        }.task(id: c.model.discordTarget?.request) {
            if full && !c.widgetID.contains(":"), let target = c.model.takeDiscordTab(for: c.page) {
                tab = target
                picker = false
            }
        }.task(id: watching) {
            let ids = watching
            guard !ids.isEmpty else { return }
            while !Task.isCancelled {
                _ = await c.model.client.request(method: "POST", pathAndQuery: "/api/discord/watch?guilds=" + ids)
                try? await Task.sleep(nanoseconds: 10_000_000_000)
            }
        }.task(id: "\(c.visible)-\(subpath)") {
            detail = .null
            guard c.visible, !subpath.isEmpty else { return }
            while !Task.isCancelled {
                let next = await c.read(subpath)
                guard !Task.isCancelled else { return }
                let channel = next["channel"]["id"].string
                if section == "chat", !full, !channel.isEmpty, channel != seenChannel {
                    seenChannel = channel
                    seenAt = next["messages"].list.compactMap { $0["ts"].double }.max() ?? 0
                    readAt = UserDefaults.standard.double(forKey: readKey)
                }
                detail = next
                try? await Task.sleep(nanoseconds: 3_000_000_000)
            }
        }
    }
    private var expanded: some View {
        ServicePage(joined("Discord", s["user"].string), "bubble.left.and.bubble.right") {
            if !s["connected"].bool() {
                CardEmpty(s.serviceError.or("Discord 未连接"))
            } else {
                if full {
                    Picker("Discord", selection: $tab) {
                        Text("语音").tag("voice")
                        if d["chatTab"].bool() { Text(d["chatUnread"].bool() ? "消息 •" : "消息").tag("chat") }
                        Text("音效").tag("sounds")
                        if d["share"].bool() { Text("共享").tag("share") }
                    }.pickerStyle(.segmented)
                }
                switch section {
                case "chat": chat
                case "share": sharing
                case "sounds": sounds
                default:
                    if c.o["layout"].string == "focus" && c.o["channels"].bool(true) {
                        HStack(alignment: .top) {
                            voice
                            channelList
                        }
                    } else {
                        voice
                        if c.o["channels"].bool(true) { channelList }
                    }
                    if c.o["notifications"].bool(true) { notifications }
                }
            }
        }
    }
    @ViewBuilder private var callBar: some View {
        if s["channelId"] == .null {
            if c.o["autoHide"].bool(true) {
                Color.clear.preference(key: HiddenPanelCards.self, value: [c.widgetID])
            } else {
                CardEmpty("没有通话", "headphones")
            }
        } else {
            HStack {
                if !c.o["callButtons"].bool() {
                    DetailLine(s["channelName"].string, "\(s["members"].list.count) 人")
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack {
                            ForEach(s["members"].list.indices, id: \.self) { i in
                                let m = s["members"].list[i]
                                let art = m["avatar"].string
                                let path = "discord/img?kind=user&id=" + m["id"].string.encoded + "&hash=" + art.encoded
                                AgentPicture(
                                    client: c.model.client, path: art.isEmpty ? "" : path,
                                    symbol: "person.fill"
                                )
                                .frame(width: 36, height: 36).clipShape(Circle())
                                .overlay(
                                    Circle().stroke(m["speaking"].bool() ? Color.green : Color.clear, lineWidth: 2)
                                )
                                .accessibilityLabel(m["name"].string).padding(3).id(m["id"].string)
                            }
                        }
                    }.reservesPanelDrag()
                }
                if detail["active"].bool() {
                    Button {
                        c.send("discord/share/stop")
                    } label: {
                        Image(systemName: "rectangle.slash")
                    }.accessibilityLabel("停止共享").disabled(!control)
                } else if d["share"].bool() {
                    Button {
                        c.model.openDiscord("share")
                    } label: {
                        Image(systemName: "rectangle.on.rectangle")
                    }.accessibilityLabel("打开共享")
                }
                if d["chatTab"].bool() {
                    Button {
                        c.model.openDiscord("chat")
                    } label: {
                        Image(systemName: d["chatUnread"].bool() ? "message.fill" : "message")
                    }.accessibilityLabel("打开聊天")
                }
                Group {
                    Button {
                        c.send("discord/mute")
                    } label: {
                        Image(systemName: s["muted"].bool() ? "mic.slash.fill" : "mic.fill")
                    }.accessibilityLabel("切换麦克风")
                    Button {
                        c.send("discord/deafen")
                    } label: {
                        Image(systemName: s["deafened"].bool() ? "speaker.slash" : "headphones")
                    }.accessibilityLabel("切换声音")
                    Button(role: .destructive) {
                        c.send("discord/leave")
                    } label: {
                        Image(systemName: "phone.down.fill")
                    }.accessibilityLabel("离开语音频道")
                }.disabled(!control)
            }.buttonStyle(.bordered)
                .padding(4).background(
                    c.o["backgroundMode"].string == "custom"
                        ? Color(panelHex: c.o["backgroundColor"].string, fallback: .clear)
                        : c.o["backgroundMode"].string == "theme" ? .clear : Color(panelHex: "20232b")
                )
                .cornerRadius(8)
        }
    }
    private var ticker: some View {
        TimelineView(.periodic(from: .now, by: 10)) { clock in
            let rows = s["notifications"].list.filter { row in
                let stamp = (row["ts"].double ?? 0) / 1000
                return !cleared.contains(key(row)) && (stamp <= 0 || clock.date.timeIntervalSince1970 - stamp <= 14400)
            }
            if !rows.isEmpty {
                let index = (cursor + Int(clock.date.timeIntervalSince1970 / 10)) % rows.count
                let row = rows[index]
                HStack {
                    Image(systemName: "at").foregroundColor(.accentColor)
                    DetailLine(
                        row["title"].string, joined(c.o["text"].bool() ? row["body"].string : "", moment(row["ts"])))
                    Button("\(index+1) / \(rows.count)") { cursor = (cursor + 1) % rows.count }.disabled(
                        rows.count == 1)
                    Button("清除") { cleared.formUnion(rows.map(key)) }
                }.buttonStyle(.bordered)
            } else if !c.o["autoHide"].bool() {
                CardEmpty("没有新提醒", "bell")
            } else {
                Color.clear.preference(key: HiddenPanelCards.self, value: [c.widgetID])
            }
        }
    }
    private var voice: some View {
        VStack(alignment: .leading, spacing: 8) {
            Label(s["channelName"].string.or("未加入通话"), systemImage: "headphones").font(.headline)
            if control {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 96))]) {
                    Button(s["muted"].bool() ? "开麦" : "静音") { c.send("discord/mute") }
                    Button(s["deafened"].bool() ? "恢复" : "关闭声音") { c.send("discord/deafen") }
                    if full {
                        Button(s["inputMode"].string == "VOICE_ACTIVITY" ? "按键说话" : "语音激活") {
                            c.send("discord/inputmode")
                        }.disabled(!d["joinControl"].bool(control))
                    }
                    Button("退出") { c.send("discord/leave") }.disabled(s["channelId"] == .null)
                }.disabled(!control)
            }
            let grid = c.o["layout"].string == "focus" ? CGFloat(94) : CGFloat(156)
            LazyVGrid(columns: [GridItem(.adaptive(minimum: grid))], alignment: .leading) {
                ForEach(s["members"].list.indices, id: \.self) { i in
                    let m = s["members"].list[i]
                    Label(
                        m["name"].string,
                        systemImage: m["deafened"].bool()
                            ? "speaker.slash.fill" : m["muted"].bool() ? "mic.slash" : "mic.fill"
                    )
                    .foregroundColor(m["speaking"].bool() ? .green : .primary).lineLimit(1).font(.subheadline)
                }
            }
        }
    }
    @ViewBuilder private var channelList: some View {
        let rows = s["channels"].list
        let groups = Set(rows.map { $0["guildId"].string }.filter { !$0.isEmpty }).sorted()
        VStack(alignment: .leading) {
            if groups.count > 1 {
                Menu {
                    Button("全部服务器") { voiceServer = "" }
                    ForEach(groups, id: \.self) { id in
                        Button(rows.first { $0["guildId"].string == id }?["guild"].string ?? id) { voiceServer = id }
                    }
                } label: {
                    Label(
                        rows.first { $0["guildId"].string == voiceServer }?["guild"].string.or("全部服务器") ?? "全部服务器",
                        systemImage: "server.rack")
                }
            }
            channels
        }.onChange(of: groups) { if !$0.contains(voiceServer) { voiceServer = "" } }
    }
    private var channels: some View {
        let favorites = c.o["favChannels"].names
        let servers = c.o["favGuilds"].names
        let rows = s["channels"].list.filter { voiceServer.isEmpty || $0["guildId"].string == voiceServer }.sorted {
            a, b in
            func rank(_ item: Value) -> Int {
                favorites.contains(item["id"].string) ? 0 : servers.contains(item["guildId"].string) ? 1 : 2
            }
            return rank(a) < rank(b)
        }
        return ServiceRows(rows, "暂无语音频道") { row in
            let id = row["id"].string
            let favorite = favorites.contains(id)
            HStack {
                Button {
                    c.send("discord/join?channel=" + id.encoded)
                } label: {
                    let people = row["people"].names
                    let n = people.isEmpty ? row["count"].int() : people.count
                    DetailLine(
                        row["name"].string,
                        joined(row["guild"].string, n > 0 ? "\(n) 人" : "", people.joined(separator: ", ")))
                }
                .disabled(!c.o["control"].bool() || !d["joinControl"].bool(control) || s["channelId"] == row["id"])
                if !c.widgetID.contains(":") && !c.model.version.isEmpty {
                    Menu {
                        Button(favorite ? "取消频道收藏" : "收藏频道") { save("channel", id, !favorite) }
                        let group = row["guildId"].string
                        let saved = servers.contains(group)
                        Button(saved ? "取消服务器收藏" : "收藏服务器") { save("guild", group, !saved) }
                    } label: {
                        Image(systemName: favorite ? "star.fill" : "star")
                    }
                }
            }
        }
    }
    private func save(_ kind: String, _ id: String, _ on: Bool) {
        let base = "widget/" + c.page.encoded + "/" + c.widgetID.encoded + "/discord-favorite"
        c.send(
            base + "?kind=" + kind + "&id=" + id.encoded + "&on=" + String(on) + "&version=" + c.model.version.encoded)
    }
    private func key(_ n: Value) -> String { joined(n["id"].string, n["ts"].string, n["title"].string) }
    private var notifications: some View {
        let list = s["notifications"].list.filter { !cleared.contains(key($0)) }
        return VStack {
            HStack {
                Text("提醒 \(list.count)")
                Spacer()
                if !list.isEmpty { Button("清除") { cleared.formUnion(list.map(key)) } }
            }
            ServiceRows(list, "没有新提醒") { n in
                let text = full || c.o["text"].bool() ? n["body"].string : ""
                DetailLine(n["title"].string, joined(text, moment(n["ts"])))
            }
        }
    }
    @ViewBuilder private var chat: some View {
        if detail["enabled"] == .flag(false) || subpath.isEmpty {
            CardEmpty("未开启 Discord 聊天")
        } else if !detail["ready"].bool() {
            CardEmpty(detail.serviceError.or("暂无可用聊天频道"))
        } else {
            let allow = c.o["control"].bool() && (full ? d["widgetControl"].bool() : d["chatControl"].bool())
            HStack {
                Text(detail["channel"]["name"].string.or("聊天")).bold()
                Spacer()
                if full {
                    Button(picker ? "返回" : "选频道") {
                        guild = ""
                        picker.toggle()
                    }
                }
                Button("在电脑打开") { c.send("discord/chat/open") }.disabled(!allow || detail["channel"] == .null)
            }
            if picker {
                Button("跟随通话") { choose("voice") }.disabled(!allow)
                ServiceRows(detail[guild.isEmpty ? "servers" : "channels"].list) { row in
                    Button(row["name"].string + (row["unread"].bool() ? " •" : "")) {
                        if guild.isEmpty { guild = row["id"].string } else { choose(row["id"].string) }
                    }.disabled(!allow)
                }
            } else {
                let messages = detail["messages"].list
                if !full && !seenChannel.isEmpty && !messages.isEmpty {
                    let unread = messages.filter {
                        !$0["self"].bool() && !$0["selfMsg"].bool() && ($0["ts"].double ?? 0) > max(readAt, seenAt)
                    }
                    HStack {
                        Text("新消息 \(unread.count)").font(.caption)
                        Spacer()
                        let newest = messages.compactMap { $0["ts"].double }.max() ?? 0
                        Button("本机标为已读") {
                            readAt = newest
                            UserDefaults.standard.set(newest, forKey: readKey)
                        }.disabled(readAt >= newest)
                    }
                }
                ServiceRows(full ? messages : Array(messages.reversed()), "暂无消息") { m in
                    VStack(alignment: .leading) {
                        Text(joined(m["author"].string, moment(m["ts"]))).font(.caption.bold()).foregroundColor(
                            m["mention"].bool() ? .orange : .accentColor)
                        Text(m["text"].string).textSelection(.enabled)
                        if !m["embed"].string.isEmpty { Text(m["embed"].string).font(.caption) }
                        if m["attachments"].int() > 0 { Label("\(m["attachments"].int())", systemImage: "paperclip") }
                    }.opacity(!full && readAt > 0 && (m["ts"].double ?? .infinity) <= readAt ? 0.6 : 1)
                }
            }
        }
    }
    private func choose(_ id: String) {
        c.send("discord/chat/choose?channel=" + id.encoded)
        picker = false
        guild = ""
    }
    @ViewBuilder private var sharing: some View {
        if detail["active"].bool() {
            Text(detail["name"].string.or("共享中"))
            Button("停止共享") { c.send("discord/share/stop") }.disabled(!control)
        } else if detail["inCall"].bool() {
            Button("在电脑上选择窗口") { c.send("discord/share/pick") }.disabled(!control)
            ServiceRows(detail["apps"].list, "没有可直接共享的应用") { row in
                Button("共享 " + row["name"].string) { c.send("discord/share/app?pid=" + row["pid"].string.encoded) }
                    .disabled(!control)
            }
        } else {
            CardEmpty("请先加入语音通话")
        }
    }
    private var sounds: some View {
        let list = detail["sounds"].list
        return VStack {
            if list.isEmpty { CardEmpty(detail["code"].string.or("请先加入语音通话")) }
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 104))]) {
                ForEach(list.indices, id: \.self) { i in
                    let sound = list[i]
                    Button(joined(sound["emoji"].string, sound["name"].string)) {
                        let group = sound["guildId"].string
                        c.send(
                            "discord/sound?id=" + sound["id"].string.encoded
                                + (group.isEmpty ? "" : "&guild=" + group.encoded))
                    }.disabled(!c.o["control"].bool() || !detail["control"].bool())
                }
            }
        }
    }
}

struct SteamService: View {
    let c: ServiceContext
    @Environment(\.dinggaoStage) private var stage
    @State private var selected: Value = .null
    private var favorites: [String] { c.o["favorites"].names }
    var body: some View {
        if c.type == "steam-library" {
            library
        } else {
            let s = c.snapshot
            let activity = c.type == "steam-activity"
            let friends = s["friends"].list.filter { c.o["offline"].bool() || $0["state"].int() > 0 }.sorted {
                !$0["game"].string.isEmpty && $1["game"].string.isEmpty
            }
            ServicePage(
                activity ? "Steam 动态" : "Steam · \(s["onlineCount"].int())/\(s["totalFriends"].int()) 在线",
                "gamecontroller"
            ) {
                if !s.serviceError.isEmpty { Text(s.serviceError).foregroundColor(.orange) }
                ServiceRows(activity ? s["activity"].list : friends, activity ? "暂无动态" : "没有在线好友") { f in
                    let avatar =
                        f["hasAvatar"].bool() ? "steam/avatar?id=" + f["id"].string.encoded : ""
                    let status =
                        [0: "离线", 1: "在线", 2: "忙碌", 3: "离开", 4: "休息", 5: "交易", 6: "找人玩"][f["state"].int()] ?? ""
                    HStack {
                        AgentPicture(client: c.model.client, path: avatar, symbol: "person.fill").frame(
                            width: 42, height: 42
                        ).clipShape(Circle()).id(f["id"].string)
                        DetailLine(
                            f["name"].string,
                            joined(
                                activity ? f["kind"].string : status, f["game"].string,
                                moment(activity ? f["at"] : f["lastLogoff"])))
                    }
                }
            }
        }
    }
    private var games: [Value] {
        let ids = c.o["games"].names
        let own = c.model.config["shortcuts"].list.filter { ids.contains($0["id"].string) }.map { s -> Value in
            .object([
                "name": s["label"], "id": .text("sc:" + s["id"].string), "shortcut": s["id"], "cover": s["iconUpload"],
                "state": .text("ready"),
            ])
        }
        let others = c.data["others"].list.filter { g in
            !own.contains { $0["name"] == g["name"] || g["shortcuts"].names.contains($0["shortcut"].string) }
        }
        let steam = c.data["enabled"].bool() && c.data["found"].bool() ? c.data["games"].list : []
        let all = own + steam + others
        let first = favorites.compactMap { id in all.first { $0["id"].string == id } }
        let rest = c.o["onlyFavorites"].bool() ? [] : all.filter { !favorites.contains($0["id"].string) }
        return Array((first + rest).prefix(max(1, min(60, c.o["limit"].int(8)))))
    }
    private var library: some View {
        let rows = games
        return ServicePage(c.o["title"].string.or("Steam 游戏库") + " · \(rows.count)", "square.grid.2x2") {
            if rows.isEmpty { CardEmpty(c.data.serviceError.or("没有匹配游戏")) }
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 108))], alignment: .leading) {
                ForEach(rows.indices, id: \.self) { i in tile(rows[i]).id(rows[i]["id"].string) }
            }
        }.confirmationDialog(
            "启动 " + selected["name"].string + "？",
            isPresented: Binding(get: { selected != .null }, set: { if !$0 { selected = .null } })
        ) {
            let game = selected
            Button("启动") { launch(game) }
        }
    }
    private func tile(_ game: Value) -> some View {
        let id = game["id"].string
        let running = game["id"] == c.data["running"]
        let shortcut = game["shortcut"].string
        let path =
            shortcut.isEmpty ? "steam/cover?id=" + id.encoded : "shortcuts/icon?id=" + shortcut.encoded + "&upload=true"
        let can =
            c.o["allowLaunch"].bool()
            && ((!id.hasPrefix("x:") && game["source"].string.isEmpty) || c.o["allowLaunchOthers"].bool())
        let tile = VStack {
            AgentPicture(
                client: c.model.client, path: game["cover"].bool() ? path : "",
                symbol: "gamecontroller"
            ).frame(height: 118).cornerRadius(10)
                .overlay(alignment: .topTrailing) {
                    if favorites.contains(id) { Image(systemName: "star.fill").foregroundColor(stage.warning).padding(5) }
                }
            DetailLine(
                game["name"].string,
                joined(running ? "运行中" : game["state"].string, game["source"].string, moment(game["lastPlayed"])))
            if let progress = game["progress"].double { ProgressView(value: min(1, max(0, progress))) }
        }
        return Group {
            if can && !running {
                Button {
                    if c.o["confirm"].bool(true) { selected = game } else { launch(game) }
                } label: {
                    tile
                }.buttonStyle(.plain)
            } else {
                tile
            }
        }
    }
    private func launch(_ game: Value) {
        let shortcut = game["shortcut"].string
        c.send(
            shortcut.isEmpty
                ? "steam/launch?id=" + game["id"].string.encoded + "&" + c.widget : "run/" + shortcut.encoded)
    }
}
