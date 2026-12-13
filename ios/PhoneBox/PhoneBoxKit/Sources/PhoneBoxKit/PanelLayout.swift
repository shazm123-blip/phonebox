import Foundation

/// A tolerant boundary for the agent's versioned config, stream and optional integrations.
public enum PanelValue: Equatable, Sendable {
    case object([String: PanelValue])
    case array([PanelValue])
    case text(String)
    case number(Double)
    case flag(Bool)
    case null

    public static func parse(_ data: Data) -> PanelValue {
        guard let value = try? JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed]) else {
            return .null
        }
        return convert(value)
    }

    private static func convert(_ value: Any) -> PanelValue {
        switch value {
        case let string as String: return .text(string)
        case let number as NSNumber:
            return String(cString: number.objCType) == "c" ? .flag(number.boolValue) : .number(number.doubleValue)
        case let array as [Any]: return .array(array.map(convert))
        case let object as [String: Any]: return .object(object.mapValues(convert))
        default: return .null
        }
    }

    public subscript(_ key: String) -> PanelValue {
        if case .object(let values) = self { return values[key] ?? .null }
        return .null
    }
    public var list: [PanelValue] {
        if case .array(let a) = self { return a }
        return []
    }
    public var string: String {
        switch self {
        case .text(let s): return s
        case .number(let n): return Int64(exactly: n).map(String.init) ?? String(n)
        case .flag(let b): return String(b)
        default: return ""
        }
    }
    public var double: Double? {
        if case .number(let n) = self { return n }
        if case .text(let s) = self, let d = Double(s), d.isFinite { return d }
        return nil
    }
    public func int(_ fallback: Int = 0) -> Int { double.flatMap { Int(exactly: $0.rounded()) } ?? fallback }
    public func bool(_ fallback: Bool = false) -> Bool {
        if case .flag(let b) = self { return b }
        return Bool(string) ?? fallback
    }
    public func first(_ keys: String...) -> String { keys.lazy.map { self[$0].string }.first { !$0.isEmpty } ?? "" }
}

public struct PanelPage: Identifiable, Equatable {
    public let id: String
    public let title: String
    public let raw: PanelValue
    public var widgets: [PanelValue] { raw["widgets"].list }
    /// Use the same minimum travel and direction bias as the original panel.
    /// Even a long swipe advances only one enabled page.
    public static func swipeDestination(
        in pages: [PanelPage], from id: String, horizontal: CGFloat, vertical: CGFloat
    ) -> String? {
        guard pages.count > 1, abs(horizontal) >= 40, abs(horizontal) > abs(vertical) * 1.3,
            let index = pages.firstIndex(where: { $0.id == id }) else { return nil }
        let step = horizontal < 0 ? 1 : -1
        return pages[(index + step + pages.count) % pages.count].id
    }

    public static func enabled(in config: PanelValue) -> [PanelPage] {
        var seen = Set<String>()
        return config["pages"].list.enumerated().compactMap { i, page in
            guard page["enabled"].bool(true), case .array = page["widgets"] else { return nil }
            let key = page["id"].string
            let id = key.isEmpty ? "page-\(i)" : key
            guard seen.insert(id).inserted else { return nil }
            let title = page["title"].string
            return PanelPage(id: id, title: title.isEmpty ? "\(i + 1)" : title, raw: page)
        }
    }
}

public struct PanelCell: Identifiable, Equatable {
    public let id: String
    public let widget: PanelValue
    public let x, y, width, height: Int
}

public struct PanelLayout {
    public let columns, rows: Int
    public let cells: [PanelCell]

    /// Follow the visible grid, including manual portrait placement and automatic gap filling.
    public var readingOrder: [PanelCell] {
        cells.sorted { ($0.y, $0.x, $0.id) < ($1.y, $1.x, $1.id) }
    }

    // Keep hidden cards mounted so that the next snapshot can bring them back.
    public func reflow(hidden: Set<String>) -> [PanelCell] {
        guard !hidden.isEmpty else { return cells }
        var result = cells
        var remaining = cells.filter { hidden.contains($0.id) }
        while !remaining.isEmpty {
            let count = remaining.count
            remaining.removeAll { gone in
                let candidates = result.indices.filter { i in
                    let cell = result[i]
                    return !hidden.contains(cell.id) && cell.x >= gone.x && cell.x + cell.width <= gone.x + gone.width
                }
                let below = candidates.filter { result[$0].y == gone.y + gone.height }
                let targets = below.isEmpty ? candidates.filter { result[$0].y + result[$0].height == gone.y } : below
                for i in targets {
                    let cell = result[i]
                    result[i] = PanelCell(
                        id: cell.id, widget: cell.widget, x: cell.x, y: below.isEmpty ? cell.y : gone.y,
                        width: cell.width, height: cell.height + gone.height)
                }
                return !targets.isEmpty
            }
            if remaining.count == count { break }
        }
        return result
    }

    public init(page: PanelPage, width: Double, height: Double, tabletRows: Bool) {
        let portrait = height > width * 1.05
        let tablet = tabletRows && min(width, height) >= 600
        let items = page.widgets.prefix(216).enumerated()
        let manual =
            portrait && page.raw["upright"].bool() && items.contains { $0.element["upright"]["x"].double != nil }
        let cols = portrait && (manual || !tablet) ? 6 : 12
        let aspect = max(1, width - 28) / max(1, height - 27)
        let base = tablet ? Int(min(18, max(6, (6 * 752 / 333 / aspect).rounded()))) : 6
        var count = portrait ? 12 : base
        var placed: [PanelCell] = []
        var used = Set<Int>()
        var ids = Set<String>()
        let ordered = items.sorted { a, b in
            let left = a.element
            let right = b.element
            return (left["y"].int(), left["x"].int(), a.offset) < (right["y"].int(), right["x"].int(), b.offset)
        }
        for (index, widget) in ordered {
            let spec = manual ? widget["upright"] : widget
            if manual && ["x", "y", "w", "h"].contains(where: { spec[$0].double == nil }) { continue }
            if !manual && widget["landscapeHidden"].bool() { continue }
            let original = min(12, max(1, spec["w"].int(1)))
            let w = min(cols, original)
            var h = min(18, max(1, spec["h"].int(1)))
            var x = max(0, spec["x"].int())
            var y = max(0, spec["y"].int())
            if portrait && !manual {
                h = (original * h + w - 1) / w
                guard
                    let start = (0..<(200 * cols)).first(where: { n in
                        n % cols + w <= cols
                            && (0..<h).allSatisfy { row in
                                (0..<w).allSatisfy { !used.contains(n + row * cols + $0) }
                            }
                    })
                else { continue }
                x = start % cols
                y = start / cols
                for r in 0..<h { for c in 0..<w { used.insert(start + r * cols + c) } }
                count = max(count, y + h)
            } else if manual {
                h = min(h, 12)
                x = min(x, cols - w)
                y = min(y, 12 - h)
            }
            guard x < cols, y < count else { continue }
            let key = widget["id"].string
            let id = key.isEmpty ? "slot-\(index)" : key
            guard ids.insert(id).inserted else { continue }
            placed.append(
                PanelCell(id: id, widget: widget, x: x, y: y, width: min(w, cols - x), height: min(h, count - y)))
        }
        columns = cols
        rows = count
        cells = placed
    }
}

/// A state frame can advertise a later sequence before a reconnect's replay arrives.
/// Only advance through actual events, otherwise the gap between transports gets lost.
public struct PanelEvents {
    public private(set) var cursor: Int?
    private var buffered: [Int: PanelValue] = [:]
    public init() {}

    public var hasGap: Bool { !buffered.isEmpty }

    public mutating func state(_ frame: PanelValue, replay: Bool = false) -> [PanelValue] {
        guard let sequence = frame["evSeq"].double.flatMap({ Int(exactly: $0) }), sequence >= 0 else { return [] }
        if cursor == nil {
            cursor = sequence
        } else if !replay, let cursor, sequence < cursor {
            self.cursor = 0
            buffered.removeAll()
        }
        guard replay else { return [] }
        // The server filters events addressed to other devices and expires old entries.
        // A completed replay therefore settles even the missing numbers up to its watermark.
        for event in frame["events"].list {
            let n = event["seq"].int()
            if n > (cursor ?? 0), n <= sequence { buffered[n] = event }
        }
        let ready = buffered.keys.sorted().filter { $0 <= sequence }.compactMap { buffered.removeValue(forKey: $0) }
        cursor = max(sequence, cursor ?? 0)
        return ready + drain()
    }

    public mutating func receive(_ event: PanelValue) -> [PanelValue] {
        let n = event["seq"].int()
        guard let position = cursor, n > position else { return [] }
        if buffered.count < 128 || n == position + 1 { buffered[n] = event }
        return drain()
    }

    private mutating func drain() -> [PanelValue] {
        var batch: [PanelValue] = []
        var next = cursor ?? 0
        while next < Int.max, let item = buffered.removeValue(forKey: next + 1) {
            next += 1
            batch.append(item)
        }
        cursor = next
        return batch
    }
}

extension PanelValue {
    public var stackItems: [PanelValue] {
        let source = self["widgets"]
        var items = source.list
        if case .text(let text) = source {
            let decoded = PanelValue.parse(Data(text.utf8))
            if case .array(let json) = decoded {
                items = json
            } else {
                items = text.components(separatedBy: CharacterSet(charactersIn: ",\n")).map(PanelValue.text)
            }
        } else if source == .null {
            items = [.text("clock"), .text("weather"), .text("media")]
        }
        return items.prefix(12).enumerated().compactMap { index, item in
            var object: [String: PanelValue]
            if case .object(let fields) = item {
                object = fields
            } else {
                object = ["type": .text(item.string.trimmingCharacters(in: .whitespacesAndNewlines))]
            }
            guard let type = object["type"]?.string, !type.isEmpty, !["stack", "command"].contains(type),
                item["enabled"].bool(true), !item["attentionOnly"].bool()
            else { return nil }
            if object["id"] == nil { object["id"] = .text("card-\(index)") }
            return .object(object)
        }
    }
}
