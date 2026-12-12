import Foundation

extension PanelValue {
    public var names: [String] {
        let parts = list.isEmpty ? string.components(separatedBy: ",") : list.map(\.string)
        return parts.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
    }
    public func matching(_ field: String, filter: PanelValue) -> [PanelValue] {
        let wanted = Set(filter.names.map { $0.lowercased() })
        return list.filter { wanted.isEmpty || wanted.contains($0[field].string.lowercased()) }
    }

    public var homeItems: [PanelValue] {
        var seen = Set<String>()
        let rows = self["items"].list
        let items =
            rows.isEmpty
            ? self["entities"].string.split(whereSeparator: { $0.isWhitespace || ",;".contains($0) }).map {
                PanelValue.text(String($0))
            } : rows
        return Array(
            items.compactMap { item -> PanelValue? in
                let id = item.first("id", "entity").isEmpty ? item.string : item.first("id", "entity")
                guard id.contains("."), id.utf8.count <= 512, seen.insert(id).inserted else { return nil }
                if case .object(var object) = item {
                    object["id"] = .text(id)
                    return .object(object)
                }
                return .object(["id": .text(id)])
            }.prefix(200))
    }

    public func canToggle(_ entity: PanelValue) -> Bool {
        let switches = [
            "light", "switch", "fan", "input_boolean", "automation", "siren", "humidifier", "group", "cover",
            "media_player", "scene", "script", "button", "input_button", "lock", "vacuum",
        ]
        let id = entity["id"].string
        guard let item = homeItems.first(where: { $0["id"].string == id }),
            let domain = id.split(separator: ".").first, switches.contains(String(domain)),
            !["", "unavailable", "unknown"].contains(entity["state"].string)
        else { return false }
        return item["control"].bool(self["control"].bool())
    }

    public func shownCards(options: PanelValue) -> [PanelValue] {
        matching("board", filter: options["boards"]).filter {
            (options["showDone"].bool() || !$0["done"].bool())
                && (options["noDue"].bool(true) || $0["due"].double != nil)
        }.sorted {
            if $0["done"] != $1["done"] { return !$0["done"].bool() }
            return ($0["due"].double ?? .infinity) < ($1["due"].double ?? .infinity)
        }
    }

    public func visibleSlackText(_ message: PanelValue, options: PanelValue, now: Date) -> String {
        guard options["text"].bool(), let updated = self["updated"].double,
            abs(now.timeIntervalSince1970 - updated / 1000) <= 3600
        else { return "" }
        return message["text"].string
    }

    public func mqttActions(_ config: PanelValue) -> [PanelValue] {
        guard self["control"].bool() else { return [] }
        var seen = Set<String>()
        return self["actions"].names.filter { seen.insert($0).inserted }.prefix(32).compactMap { id in
            config["mqttActions"].list.first { $0["id"].string == id }
        }
    }
}

public enum PanelService {
    public static func escape(_ text: String) -> String {
        text.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? ""
    }
    public static func homeRequests(_ options: PanelValue) -> [String] {
        var batches = [String]()
        for item in options.homeItems {
            let id = escape(item["id"].string)
            if let last = batches.last, last.count + 3 + id.count <= 6000 {
                batches[batches.count - 1] += "%2C" + id
            } else {
                batches.append(id)
            }
        }
        return batches.map { "ha/states?ids=" + $0 }
    }
    public static func library(view: String, playlist: String, page: Int) -> String {
        let tab = playlist.isEmpty ? (view == "liked" ? "liked" : "playlists") : "playlist"
        return "controls/spotify/library?view=\(tab)&page=\(max(0,page))"
            + (playlist.isEmpty ? "" : "&id=" + escape(playlist))
    }
    public static func spotifyCover(_ source: String) -> URL? {
        guard source.range(of: #"^https://i\.scdn\.co/image/[a-zA-Z0-9]+\z"#, options: .regularExpression) != nil else {
            return nil
        }
        return URL(string: source)
    }
    public static func lyrics(_ raw: String) -> [(time: Double, line: String)] {
        var result = [(time: Double, line: String)]()
        for row in raw.components(separatedBy: .newlines) {
            var rest = row[...]
            var starts = [Double]()
            while rest.first == "[", let end = rest.firstIndex(of: "]") {
                let stamp = rest[rest.index(after: rest.startIndex)..<end].split(separator: ":", maxSplits: 1)
                guard stamp.count == 2, let minute = Double(stamp[0]),
                    let s = Double(stamp[1].replacingOccurrences(of: ":", with: ".")), minute >= 0,
                    minute < 10000, s >= 0, s < 60
                else { break }
                starts.append(minute * 60 + s)
                rest = rest[rest.index(after: end)...]
            }
            for t in starts { result.append((t, rest.trimmingCharacters(in: .whitespaces))) }
        }
        return result.sorted { $0.time < $1.time }
    }
}
