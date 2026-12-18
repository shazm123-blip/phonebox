import Foundation

// Local, read-only contract check. No pairing secrets, command widgets, clipboard, chat reads or writes.
private final class NoRedirect: NSObject, URLSessionTaskDelegate {
    func urlSession(
        _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }
}

@main struct CheckLivePanel {
    typealias V = PanelValue
    static let session = URLSession(configuration: .ephemeral, delegate: NoRedirect(), delegateQueue: nil)

    static func read(_ path: String) async throws -> V {
        guard let url = URL(string: "http://127.0.0.1:8765/api/" + path) else { throw URLError(.badURL) }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 10)
        request.setValue("1", forHTTPHeaderField: "X-PhoneBox-Panel")
        request.setValue("ios", forHTTPHeaderField: "X-PhoneBox-Platform")
        let (bytes, response) = try await session.data(for: request)
        guard let http = response as? HTTPURLResponse, http.statusCode == 200 else {
            throw URLError(.badServerResponse)
        }
        let result = V.parse(bytes)
        guard case .object = result else { throw URLError(.cannotParseResponse) }
        return result
    }
    static func check(_ path: String, _ data: V) -> String? {
        let snap = data["snapshot"] == .null ? data : data["snapshot"]
        if data["enabled"] == .flag(false) || data["configured"] == .flag(false) || data["state"].string == "off" {
            return "disabled"
        }
        if snap["connected"] == .flag(false) || snap["available"] == .flag(false) || data["supported"] == .flag(false) {
            return "disconnected/unavailable"
        }
        if !snap.first("error", "errorKind").isEmpty { return "service error" }
        switch path {
        case "work":
            guard case .array(let sessions) = data["sessions"], sessions.allSatisfy({ !$0["id"].string.isEmpty }) else {
                return nil
            }
            let g = data["github"]
            let github =
                !g["error"].string.isEmpty
                ? "error"
                : g["user"].string.isEmpty
                    ? "unconfigured"
                    : "account, \(g["reviewRequests"].list.count + g["myPrs"].list.count + g["notificationItems"].list.count) rows"
            return "\(sessions.count) sessions, GitHub \(github)"
        case "quotas":
            guard case .array(let providers) = data["providers"] else { return nil }
            var n = 0
            for p in providers {
                let limits = p["limits"].list
                for i in limits.indices {
                    guard PanelRuntime.quotaLimits(p, index: i).first == limits[i] else { return nil }
                    if limits[i]["percent"].double != nil { n += 1 }
                }
            }
            return "\(providers.count) providers, \(n) measured limits"
        case "ai-usage":
            guard case .array(let daily) = data["daily"],
                case .array(let heatmap) = data["heatmap"],
                case .array(let sources) = data["sources"]
            else { return nil }
            return "\(daily.count) days, \(heatmap.count) heatmap cells, \(sources.count) sources"
        case "thermal":
            guard let snap = ThermalTelemetryMath.parse(data) else { return nil }
            return "\(snap.fans.count) fans, \(snap.cpu.cores.count) cores, \(snap.series10m.count) points"
        case "controls/state":
            guard case .array(let players) = data["media"] else { return nil }
            for p in players {
                guard PanelRuntime.player(data, options: .null, selection: p["id"].string) == p else { return nil }
            }
            return "\(players.count) players, \(data["audio"]["devices"].list.count) audio devices"
        case "controls/levels":
            guard case .array(let devices) = data["devices"] else { return nil }
            let levels = (devices + data["sessions"].list).compactMap { $0["peak"].double }.map(PanelRuntime.meterLevel)
            return levels.allSatisfy { (0...1).contains($0) } ? "\(levels.count) levels" : nil
        case "push":
            guard case .object(let items) = data["items"] else { return nil }
            let values = items.values.map(PanelRuntime.pushed)
            guard values.allSatisfy({ $0["value"] != .null || $0["items"] != .null || $0["sub"] != .null }) else {
                return nil
            }
            return "\(values.count) keys"
        case "calendar":
            guard case .array = data["events"] else { return nil }
            return "\(PanelRuntime.agenda(data,options:.null,next:false,now:.now).count) upcoming events"
        case "media":
            if case .object = data["media"] { return "player snapshot" }
            if case .object(let obj) = data, obj.keys.contains("media") { return "no player" }
            return nil
        case "state": return data["ts"].double == nil ? nil : "timestamped state"
        default:
            for key in [
                "apps", "devices", "items", "repos", "ids", "games", "accounts", "sites", "printers", "entities",
                "cards", "containers", "friends", "scenes", "channels", "queue", "playing", "models", "quotes",
                "loadedModels",
            ] {
                if case .array(let rows) = snap[key] { return "\(rows.count) \(key)" }
            }
            if snap["connected"] == .flag(true) || data["state"].string == "connected" {
                return "connected, content unchecked"
            }
            return nil
        }
    }
    static func main() async {
        guard let config = try? await read("config")["config"], !PanelPage.enabled(in: config).isEmpty else {
            print("No usable Agent panel configuration on loopback")
            exit(1)
        }
        let pages = PanelPage.enabled(in: config)
        print("config \(pages.count) enabled pages")
        let widgets = pages.flatMap(\.widgets).flatMap {
            $0["type"].string == "stack" ? $0["options"].stackItems : [$0]
        }
        let types = Set(widgets.map { $0["type"].string })
        var paths = Set(PanelRuntime.endpoints.values).union([
            "controls/state", "controls/levels", "state", "work", "quotas", "ai-usage", "thermal", "calendar", "push", "ha/states?ids=",
        ])
        paths.remove("clipboard")
        if !types.contains("stocks") { paths.remove("stocks") }
        if types.contains("media") { paths.insert("media") }
        var failed = 0
        for path in paths.sorted() {
            guard let d = try? await read(path), let result = check(path, d) else {
                print(path, "READ OR SCHEMA FAILURE")
                failed += 1
                continue
            }
            print(path, result)
        }
        if CommandLine.arguments.contains("--public") {
            let weather = config["weather"]
            if !types.isDisjoint(with: ["forecast", "weather", "sun"]), let url = PanelPublicFeed.forecastURL(weather) {
                if let (body, _) = try? await session.data(for: URLRequest(url: url, timeoutInterval: 12)) {
                    let d = V.parse(body)
                    let hours = PanelRuntime.forecast(d, daily: false)
                    let days = PanelRuntime.forecast(d, daily: true)
                    print("forecast \(days.count) days, \(hours.count) hours")
                    if hours.isEmpty || days.isEmpty { failed += 1 }
                } else {
                    print("forecast unavailable")
                    failed += 1
                }
            }
            for type in ["air", "exchange", "crypto", "hackernews"] {
                if type == "air" && !types.contains(type) { continue }
                let options = widgets.first { $0["type"].string == type }?["options"] ?? .null
                let rows = await PanelPublicFeed(type: type, options: options, weather: weather).load()
                let n = rows.filter { row in
                    switch type {
                    case "exchange": return row["price"].double != nil
                    case "crypto": return row["current_price"].double != nil
                    case "air": return row["european_aqi"].double != nil
                    default: return !row["title"].string.isEmpty
                    }
                }.count
                print(type, "\(n) usable rows")
                if n == 0 || n != rows.count { failed += 1 }
            }
        }
        exit(failed == 0 ? 0 : 1)
    }
}
