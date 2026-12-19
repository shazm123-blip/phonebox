import Foundation
import CryptoKit

/// Only join labels already present in the paired work feed. Usage does not disclose titles.
public struct UsageRequest: Identifiable, Equatable, Sendable {
    public let id, session, time, origin, tool, model, title: String
    public let input, output, cacheRead, cacheWrite: Int64?
    public let duration, first, turnDuration, turnFirst: Double?
    public let status, turnStatus: String
    public let estimated: Bool

    public var isSlow: Bool { (duration ?? 0) >= 15 }
    public var isZero: Bool { cacheRead == 0 && hit != nil }
    public var hit: Double? {
        guard let input, let cacheRead else { return nil }
        let total = Double(input) + Double(cacheRead) + Double(cacheWrite ?? 0)
        return total > 0 ? Double(cacheRead) * 100 / total : nil
    }
    public var speed: Double? {
        guard let duration, let first, let output, output > 0, duration > first else { return nil }
        return Double(output) / (duration - first)
    }

    public static func hitRate(_ rows: [Self]) -> Double? {
        var read = 0.0
        var total = 0.0
        for row in rows {
            guard let input = row.input, let cached = row.cacheRead else { continue }
            read += Double(cached)
            total += Double(input) + Double(cached) + Double(row.cacheWrite ?? 0)
        }
        return total > 0 ? read * 100 / total : nil
    }

    public func matches(_ query: String) -> Bool {
        query.isEmpty || [tool, model, title, String(session.prefix(6)), origin == "cindy" ? "Cindy" : "外部"]
            .contains { $0.localizedCaseInsensitiveContains(query) }
    }

    static func sessionKey(_ id: String) -> String {
        SHA256.hash(data: Data(id.utf8)).prefix(10).map { String(format: "%02x", $0) }.joined()
    }

    static func decode(_ usage: PanelValue, work: PanelValue, origin: DinggaoUsageOriginFilter) -> [Self]? {
        guard case let .array(rows) = usage["requestsToday"] else { return nil }
        var titles: [String:String] = [:]
        for item in work["sessions"].list {
            let sid = item["id"].string
            guard !sid.isEmpty else { continue }
            let key = sessionKey(sid)
            let project = item["project"].string
            let title = item.first("title", "name")
            let parts = [project, title == project ? "" : title].filter { !$0.isEmpty }
            if !parts.isEmpty { titles[key] = parts.joined(separator: " · ") }
        }
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.timeZone = TimeZone(secondsFromGMT: usage["timezoneOffsetSec"].int())
        format.dateFormat = "HH:mm:ss"
        return rows.compactMap { row in
            let source = row["origin"].string
            guard origin == .all || source == origin.rawValue else { return nil }
            let session = row["session"].string
            guard !session.isEmpty, let timestamp = row["time"].double else { return nil }
            let ordinal = row["ordinal"].int()
            func seconds(_ key: String) -> Double? {
                guard let n = row[key].double, n >= 0 else { return nil }
                return n / 1000
            }
            func count(_ key: String) -> Int64? {
                guard let n = row[key].double, n >= 0 else { return nil }
                return Int64(exactly: n)
            }
            let tool = row["tool"].string
            let model = row["model"].string
            return Self(
                id: "\(session)-\(row["time"].string)-\(ordinal)", session: session,
                time: format.string(from: Date(timeIntervalSince1970: timestamp / 1000)),
                origin: source, tool: tool, model: model.isEmpty || model == "unknown" ? "—" : model,
                title: titles[session] ?? "\(tool) · #\(session.prefix(6))",
                input: count("input"), output: count("output"), cacheRead: count("cacheRead"), cacheWrite: count("cacheWrite"),
                duration: seconds("durationMs"), first: seconds("firstMs"),
                turnDuration: seconds("turnDurationMs"), turnFirst: seconds("turnFirstMs"),
                status: row["status"].string, turnStatus: row["turnStatus"].string, estimated: row["estimated"].bool()
            )
        }
    }
}
