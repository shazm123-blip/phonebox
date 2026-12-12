import Foundation

public enum PanelRuntime {
    public static let sharedSnapshots: Set<String> = [
        "controls/obs", "controls/state", "controls/levels", "controls/spotify/state", "discord", "steam",
    ]
    public static let endpoints: [String: String] = [
        "stocks": "stocks", "llama-swap": "llamaswap", "photos": "photos", "batteries": "batteries",
        "feeds": "feeds", "websites": "websites", "docker": "docker", "apps": "apps", "obs": "obs", "mail": "mail",
        "clipboard": "clipboard", "slack": "slack", "trello": "trello", "gitea": "gitea",
        "github-stars": "github-stars",
        "mqtt": "mqtt/status", "jellyfin": "jellyfin", "klipper": "klipper", "octoprint": "octoprint", "bambu": "bambu",
        "steam": "steam", "steam-activity": "steam", "steam-library": "steam/library", "discord": "discord",
        "discord-bar": "discord", "discord-chat": "discord", "discord-pings": "discord",
        "media-favorites": "controls/spotify/state", "spotify-library": "controls/spotify/library",
        "plex-queue": "controls/plex/state", "media-queue": "controls/spotify/state",
        "obs-mixer": "controls/obs", "obs-scenes": "controls/obs", "obs-sources": "controls/obs",
        "obs-recording": "controls/obs", "obs-replay": "controls/obs", "obs-transition": "controls/obs",
        "obs-camera": "controls/obs",
    ]

    public static func meterLevel(_ peak: Double) -> Double {
        peak > 0 ? min(1, max(0, 1 + 20 * log10(peak) / 60)) : 0
    }

    public static func player(_ state: PanelValue, options: PanelValue, selection: String) -> PanelValue {
        let fixed = options["player"].string
        let id = fixed.isEmpty ? selection : fixed
        let players = state["media"].list.filter { !$0["id"].string.isEmpty }
        return players.first { $0["id"].string == id } ?? (fixed.isEmpty ? players.first ?? .null : .null)
    }

    public static func quotaLimits(_ provider: PanelValue, index: Int?) -> [PanelValue] {
        let limits = provider["limits"].list
        guard let index else { return limits }
        return limits.indices.contains(index) ? [limits[index]] : []
    }

    public static func commandError(status: Int, response: PanelValue, empty: Bool) -> String? {
        let message = response.first("error", "message", "reason")
        guard (200..<300).contains(status) else { return message.isEmpty ? "操作失败 (HTTP \(status))" : message }
        if response == .flag(false) || response["ok"] == .flag(false) || response["accepted"] == .flag(false)
            || response["success"] == .flag(false) || !response["error"].string.isEmpty
        {
            return message.isEmpty ? "电脑拒绝了操作" : message
        }
        if response == .null && !empty { return "无法解析电脑的操作结果" }
        return nil
    }

    public struct Forecast {
        public let time: String
        public let day: Bool
        public let high, low: PanelValue
        public let code: Int?
        public let rain: Double?
    }

    public static func forecast(_ data: PanelValue, daily: Bool, capacity: Int = 12) -> [Forecast] {
        let series = data[daily ? "daily" : "hourly"]
        let times = series["time"].list
        let current = String(data["current"]["time"].string.prefix(13)) + ":00"
        let start = daily ? 0 : times.firstIndex { $0.string == current } ?? 0
        let count = max(0, min(daily ? 7 : 12, capacity))
        let step = !daily && count < 10 ? 2 : 1
        let indices = stride(from: start, to: times.count, by: step).prefix(count)
        let highs = series[daily ? "temperature_2m_max" : "temperature_2m"].list
        return indices.prefix { highs.indices.contains($0) && highs[$0].double != nil }.compactMap { i in
            func field(_ key: String) -> PanelValue {
                let list = series[key].list
                return list.indices.contains(i) ? list[i] : .null
            }
            let high = field(daily ? "temperature_2m_max" : "temperature_2m")
            guard high.double != nil else { return nil }
            let code = field("weather_code")
            return Forecast(
                time: times[i].string, day: daily || field("is_day").int(1) == 1,
                high: high, low: field("temperature_2m_min"), code: code.double == nil ? nil : code.int(),
                rain: field(daily ? "precipitation_probability_max" : "precipitation_probability").double)
        }
    }

    public static func agenda(_ data: PanelValue, options: PanelValue, next: Bool, now: Date) -> [PanelValue] {
        let calendar = Calendar.current
        let days = min(14, max(1, options["days"].double ?? 7))
        guard let end = calendar.date(byAdding: .day, value: Int(days), to: calendar.startOfDay(for: now)) else {
            return []
        }
        let until = (end.timeIntervalSince1970 + days.truncatingRemainder(dividingBy: 1) * 86400) * 1000
        let events = data["events"].matching("calendar", filter: options["calendars"]).filter { e in
            guard let start = e["start"].double, let finish = e["end"].double, finish > now.timeIntervalSince1970 * 1000
            else { return false }
            return next ? !e["allDay"].bool() : start < until
        }.sorted { ($0["start"].double ?? 0) < ($1["start"].double ?? 0) }
        return next ? Array(events.prefix(1)) : events
    }

    public static func pushed(_ item: PanelValue) -> PanelValue {
        let data = item["data"] == .null ? item : item["data"]
        if case .array = data { return .object(["items": data]) }
        guard case .object(var values) = data else { return .object(["value": data]) }
        if data["value"] == .null { values["value"] = .text(data.first("state", "status")) }
        if data["title"] == .null { values["title"] = .text(data.first("label", "name")) }
        if data["sub"] == .null { values["sub"] = .text(data.first("subtitle", "text", "message")) }
        if let progress = data["progress"].double, progress > 1 { values["progress"] = .number(progress / 100) }
        return .object(values)
    }
}
