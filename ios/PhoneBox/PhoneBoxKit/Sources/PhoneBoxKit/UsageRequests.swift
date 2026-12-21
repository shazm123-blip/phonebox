import Foundation
import CryptoKit

/// Only join labels already present in the paired work feed. Usage does not disclose titles.
public struct UsageRequest: Identifiable, Equatable, Sendable {
    public let id, session, time, origin, tool, model, title: String
    public let input, output, cacheRead, cacheWrite: Int64?
    public let duration, first, turnDuration, turnFirst: Double?
    public let status, turnStatus: String
    public let estimated: Bool
    public let estimateUsd: Double?
    public let priceExcluded: Bool
    public var estimateLabel: String {
        estimateUsd.map { String(format: "≈$%.4f", $0) } ?? (priceExcluded ? "不计价" : "未定价")
    }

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

    public static func hitRate(_ rows: some Sequence<UsageRequest>) -> Double? {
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
        decode(usage, titles: sessionTitles(work), origin: origin)
    }

    static func sessionTitles(_ work: PanelValue) -> [String: String] {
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
        return titles
    }

    static func decode(_ usage: PanelValue, titles: [String: String], origin: DinggaoUsageOriginFilter) -> [Self]? {
        guard case let .array(rows) = usage["requestsToday"] else { return nil }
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
                title: (row["subagent"].bool() ? "子代理 · " : "") + (titles[session] ?? "\(tool) · #\(session.prefix(6))"),
                input: count("input"), output: count("output"), cacheRead: count("cacheRead"), cacheWrite: count("cacheWrite"),
                duration: seconds("durationMs"), first: seconds("firstMs"),
                turnDuration: seconds("turnDurationMs"), turnFirst: seconds("turnFirstMs"),
                status: row["status"].string, turnStatus: row["turnStatus"].string, estimated: row["estimated"].bool(),
                estimateUsd: row["estimateUsd"].double, priceExcluded: row["priceExcluded"].bool()
            )
        }
    }
}

/// Index once per snapshot. A nil index means the agent did not supply that metric.
public final class UsageRequestList: Equatable, Sendable {
    public let rows: [UsageRequest]
    public let zero, slow, failed: [Int]?
    public let knownDurations: Int
    private let sessions: [String: [Int]]
    private let positions: [String: (row: Int, session: Int)]
    private let hitRates: [String: Double]

    public init(_ rows: [UsageRequest]) {
        self.rows = rows
        var zero: [Int] = [], slow: [Int] = [], failed: [Int] = []
        var known = 0, hasHit = false, hasStatus = false
        var sessions: [String: [Int]] = [:]
        var positions: [String: (row: Int, session: Int)] = [:]
        positions.reserveCapacity(rows.count)
        for (i, row) in rows.enumerated() {
            positions[row.id] = (i, sessions[row.session]?.count ?? 0)
            sessions[row.session, default: []].append(i)
            if row.hit != nil { hasHit = true }
            if row.duration != nil { known += 1 }
            if !row.status.isEmpty { hasStatus = true }
            if row.isZero { zero.append(i) }
            if row.isSlow { slow.append(i) }
            if row.status == "failed" { failed.append(i) }
        }
        self.zero = hasHit ? zero : nil
        self.slow = known > 0 ? slow : nil
        self.failed = hasStatus ? failed : nil
        knownDurations = known
        self.sessions = sessions
        self.positions = positions
        hitRates = sessions.compactMapValues { indices in
            UsageRequest.hitRate(indices.lazy.map { rows[$0] })
        }
    }

    public func index(of id: String) -> Int? { positions[id]?.row }

    /// Rows arrive newest first. Keep the conversation independent of the table's filter and sort.
    public func conversation(for row: UsageRequest) -> (
        hit: Double?, recent: [UsageRequest], previous: UsageRequest?, next: UsageRequest?
    ) {
        guard let indices = sessions[row.session], let i = positions[row.id]?.session, indices.indices.contains(i) else {
            return (nil, [], nil, nil)
        }
        let recent = indices.prefix(12).reversed().map { rows[$0] }
        let previous = i + 1 < indices.count ? rows[indices[i + 1]] : nil
        let next = i > 0 ? rows[indices[i - 1]] : nil
        return (hitRates[row.session], recent, previous, next)
    }

    public static func == (lhs: UsageRequestList, rhs: UsageRequestList) -> Bool {
        lhs === rhs || lhs.rows == rhs.rows
    }

    public func searching(_ query: String) async -> UsageRequestList? {
        guard !query.isEmpty else { return self }
        var matches: [UsageRequest] = []
        for row in rows {
            if Task.isCancelled { return nil }
            if row.matches(query) { matches.append(row) }
        }
        return UsageRequestList(matches)
    }
}

/// Keep the last request snapshot while telemetry, quotas or display settings change.
struct UsageRequestCache {
    private var raw = PanelValue.null
    private var offset = 0
    private var titles: [String: String] = [:]
    private var all: UsageRequestList?
    private var filtered: (DinggaoUsageOriginFilter, UsageRequestList)?
    private(set) var origins: [String: String] = [:]

    mutating func list(usage: PanelValue, work: PanelValue, origin: DinggaoUsageOriginFilter) -> UsageRequestList? {
        let input = usage["requestsToday"]
        let timezone = usage["timezoneOffsetSec"].int()
        let labels = UsageRequest.sessionTitles(work)
        if timezone != offset || labels != titles || raw != input {
            raw = input
            offset = timezone
            titles = labels
            filtered = nil
            all = UsageRequest.decode(usage, titles: labels, origin: .all).map(UsageRequestList.init)
            origins.removeAll(keepingCapacity: true)
            for row in all?.rows ?? [] { origins[row.session] = row.origin }
        }
        guard origin != .all, let all else { return all }
        if let filtered, filtered.0 == origin { return filtered.1 }
        let list = UsageRequestList(all.rows.filter { $0.origin == origin.rawValue })
        filtered = (origin, list)
        return list
    }
}
