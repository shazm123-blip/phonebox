import PhoneBoxKit
import SwiftUI

struct IntegrationCard: View {
    let type: String
    let options: Value
    let path, pageID, widgetID: String
    @ObservedObject var model: PanelModel
    @Environment(\.scenePhase) private var phase
    @State private var data: Value = .null
    @State private var error = ""
    @State private var busy = false
    @State private var stamp = Date()
    @State private var reload = 0
    @State private var slackCheck = Value.null
    @State private var slackDeadline = Date.distantPast
    private struct PollKey: Equatable {
        let visible: Bool
        let type: String
        let endpoint: String?
        let options: Value
        let revision: Int
    }
    private var widget: String { "widget=" + (pageID + "/" + widgetID).encoded }
    private var endpoint: String? {
        switch type {
        case "command": return path
        case "guba":
            let code = options["code"].string.or("002317").trimmingCharacters(in: .whitespacesAndNewlines)
            guard code.count == 6, code.utf8.allSatisfy({ (48...57).contains($0) }) else { return nil }
            return "guba?code=" + code
                + "&count=\(min(15,max(1,options["count"].int(10))))"
        case "camera", "lyrics", "computer-time": return type + "?" + widget
        case "app-console": return "console?" + widget
        case "ha": return "ha/states"
        default: return PanelRuntime.endpoints[type] ?? (DeckCard.handles(type) ? "controls/state" : nil)
        }
    }
    private var title: String { options["title"].string.or(type.replacingOccurrences(of: "-", with: " ").capitalized) }
    private var visible: Bool { model.selected == pageID && phase == .active && !model.night }
    private var context: ServiceContext {
        ServiceContext(
            type: type, o: options, data: data, page: pageID, widgetID: widgetID, model: model, visible: visible,
            stamp: stamp, refresh: { reload += 1 }
        ) { action in
            guard visible, !busy else { return }
            busy = true
            model.send(action) { result in
                if action == "slack/refresh", result["accepted"].bool() {
                    slackCheck = result["checked"]
                    slackDeadline = Date().addingTimeInterval(30)
                } else {
                    busy = false
                }
                if action.hasPrefix("feeds/open?id="), result != .null,
                    let id = String(action.dropFirst("feeds/open?id=".count)).removingPercentEncoding
                {
                    model.markRead(id)
                }
                reload += 1
            }
        }
    }

    var body: some View {
        VStack(spacing: 6) {
            if type == "guba" && endpoint == nil {
                CardEmpty("请输入六位股票代码")
            } else if type == "camera" || type == "photos" {
                PictureService(c: context)
            } else if type == "spotify-library" {
                SpotifyLibrary(c: context)
            } else if type == "lyrics" {
                LyricsService(c: context, media: model.feed("media"))
            } else if endpoint == nil {
                CardEmpty("未知组件 · " + type)
            } else if data == .null {
                if error.isEmpty {
                    ProgressView(title)
                } else {
                    Button {
                        reload += 1
                    } label: {
                        Label(error, systemImage: "arrow.clockwise")
                    }
                }
            } else {
                if !error.isEmpty { Button(error) { reload += 1 }.font(.caption).foregroundColor(.orange) }
                content.disabled(busy || !error.isEmpty || !visible)
            }
        }
        .disabled(busy && ["camera", "photos", "spotify-library", "lyrics"].contains(type))
        .onChange(of: visible) {
            if !$0 {
                busy = false
                slackDeadline = .distantPast
            }
        }
        .overlay(alignment: .topTrailing) { if busy { ProgressView().scaleEffect(0.8) } }
        .task(id: PollKey(visible: visible, type: type, endpoint: endpoint, options: options, revision: reload)) {
            guard visible, let endpoint, !["camera", "photos", "spotify-library", "lyrics"].contains(type) else {
                return
            }
            while !Task.isCancelled {
                let value: Value
                if type == "ha" { value = await home() } else { value = await context.read(endpoint) }
                guard !Task.isCancelled else { return }
                if type == "slack" && slackDeadline != .distantPast {
                    let checked = value["snapshot"]["checked"]
                    let done = checked != .null && checked != slackCheck
                    if done || Date() >= slackDeadline {
                        if !done { model.show("Slack 刷新超时，未确认更新") }
                        slackDeadline = .distantPast
                        busy = false
                    }
                }
                if value != .null {
                    if type == "slack", options["toast"].bool(), data != .null,
                        let latest = value["snapshot"]["items"].list.first,
                        let time = latest["at"].double, time > (data["snapshot"]["updated"].double ?? .infinity)
                    {
                        model.show(joined("Slack", latest["sender"].string, latest["conversation"].string))
                    }
                    if data != value {
                        data = value
                        stamp = Date()
                    }
                    error = ""
                } else {
                    error = title + " · 更新失败，点按重试"
                    if ["websites", "slack", "discord", "discord-chat", "discord-pings", "jellyfin", "clipboard"]
                        .contains(type)
                    {
                        data = .null
                    }
                }
                try? await Task.sleep(nanoseconds: interval * 1_000_000_000)
            }
        }
    }
    private var interval: UInt64 {
        if type == "slack" && slackDeadline != .distantPast { return 2 }
        if type.hasPrefix("obs") || type.hasPrefix("discord") || endpoint == "controls/state" || type == "app-console" {
            return 2
        }
        switch type {
        case "command": return UInt64(min(86400, max(1, options["interval"].int(5))))
        case "klipper", "octoprint", "bambu", "ha", "docker", "llama-swap", "mqtt", "clipboard",
            "media-queue", "plex-queue", "media-favorites":
            return 5
        case "guba": return 300
        case "trello", "gitea", "github-stars", "feeds", "apps": return 60
        default: return 15
        }
    }
    private func home() async -> Value {
        var entities: [Value] = []
        var error = Value.null
        for path in PanelService.homeRequests(options) {
            let result = await context.read(path)
            guard result != .null, !Task.isCancelled else { return .null }
            if result["configured"] == .flag(false) { return result }
            if result["error"] != .null { error = result["error"] }
            entities.append(contentsOf: result["entities"].list)
        }
        return .object(["configured": .flag(true), "entities": .array(entities), "error": error])
    }
    @ViewBuilder private var content: some View {
        let c = context
        if data["enabled"] == .flag(false) && type != "steam-library" {
            CardEmpty("请在电脑上启用 " + title, "gearshape")
        } else if ["trello", "steam", "steam-activity", "gitea"].contains(type)
            && c.snapshot["connected"] == .flag(false) && c.snapshot["updated"].int() == 0
        {
            CardEmpty(c.snapshot.serviceError.or(title + " 未连接"))
        } else if type == "pc-listen" {
            if data["allowListening"].bool() && visible {
                ListenCard(model: model, widget: pageID + "/" + widgetID)
            } else {
                CardEmpty("电脑未启用音频监听", "headphones")
            }
        } else if endpoint == "controls/state" {
            DeckCard(type: type, options: options, data: data, model: model, visible: visible, send: c.send)
        } else if type == "obs" || type.hasPrefix("obs-") {
            OBSService(c: c)
        } else if type.hasPrefix("discord") {
            DiscordService(c: c)
        } else {
            switch type {
            case "mail", "slack", "trello", "gitea", "github-stars", "feeds": InboxService(c: c)
            case "bambu", "octoprint", "klipper": PrinterService(c: c)
            case "media-queue", "media-favorites", "plex-queue": MusicQueue(c: c)
            case "jellyfin": JellyfinService(c: c)
            case "steam", "steam-activity", "steam-library": SteamService(c: c)
            case "ha": HomeService(c: c)
            case "mqtt": MQTTService(c: c, push: model.feed("push"))
            case "stocks", "guba": StockService(c: c)
            case "apps", "command", "clipboard", "app-console", "computer-time": DesktopService(c: c)
            case "docker", "websites", "llama-swap", "batteries": MonitorService(c: c, battery: model.feed("battery"))
            default: CardEmpty("未知组件 · " + type)
            }
        }
    }
}

struct ServiceContext {
    let type: String
    let o, data: Value
    let page, widgetID: String
    let model: PanelModel
    let visible: Bool
    let stamp: Date
    let refresh: () -> Void
    let send: (String) -> Void
    var widget: String { "widget=" + (page + "/" + widgetID).encoded }
    var snapshot: Value { data["snapshot"] }
    @MainActor func read(_ path: String) async -> Value {
        guard visible, !Task.isCancelled else { return .null }
        if PanelRuntime.sharedSnapshots.contains(path) { return await model.serviceSnapshot(path) }
        guard
            let reply = await model.client.request(
                method: "GET", pathAndQuery: "/api/" + path, deadline: ProcessInfo.processInfo.systemUptime + 20),
            reply.status == 200,
            !Task.isCancelled
        else { return .null }
        return Value.parse(reply.body)
    }
}

struct ServicePage<Content: View>: View {
    let title, icon: String
    let content: Content
    init(_ title: String, _ icon: String, @ViewBuilder content: () -> Content) {
        self.title = title
        self.icon = icon
        self.content = content()
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            CardHeading(title, icon)
            ScrollView {
                VStack(alignment: .leading, spacing: 10) { content }.frame(maxWidth: .infinity, alignment: .leading)
            }
        }.buttonStyle(.bordered)
    }
}
struct DetailLine: View {
    let name, detail: String
    init(_ name: String, _ detail: String = "") {
        self.name = name
        self.detail = detail
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(name).font(.subheadline.bold()).lineLimit(2)
            if !detail.isEmpty { Text(detail).font(.caption).foregroundStyle(.secondary).lineLimit(3) }
        }.frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct ServiceRows<Content: View>: View {
    let items: [Value]
    let empty: String
    let content: (Value) -> Content
    init(_ items: [Value], _ empty: String = "暂无内容", @ViewBuilder content: @escaping (Value) -> Content) {
        self.items = items
        self.empty = empty
        self.content = content
    }
    var body: some View {
        if items.isEmpty {
            CardEmpty(empty)
        } else {
            LazyVStack(alignment: .leading, spacing: 8) {
                ForEach(items.indices, id: \.self) { i in
                    if i > 0 { Divider() }
                    content(items[i])
                }
            }
        }
    }
}

func joined(_ parts: String...) -> String { parts.filter { !$0.isEmpty }.joined(separator: " · ") }
func moment(_ value: Value) -> String {
    guard let t = value.double, t > 0 else { return "" }
    let date = Date(timeIntervalSince1970: t > 1e11 ? t / 1000 : t)
    return date.formatted(date: Calendar.current.isDateInToday(date) ? .omitted : .abbreviated, time: .shortened)
}
func elapsed(_ seconds: Double) -> String {
    let n = Int(exactly: max(0, seconds).rounded(.down)) ?? 0
    return String(format: "%d:%02d:%02d", n / 3600, n / 60 % 60, n % 60)
}
extension Value {
    var serviceError: String { first("error", "errorKind", "message") }
    func percent(_ key: String) -> Double { min(1, max(0, (self[key].double ?? 0) / 100)) }
}
