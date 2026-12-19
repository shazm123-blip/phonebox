import Foundation
import XCTest
@testable import PhoneBoxKit

final class DinggaoUsageMathTests: XCTestCase {
    private func samplePayload() -> (usage: PanelValue, work: PanelValue, quotas: PanelValue) {
        let usageJSON = """
        {
          "updatedAt": 1797165000000,
          "today": "2026-12-13",
          "timezoneOffsetSec": 28800,
          "live": {
            "burnRatePerMin": { "all": 184600, "cindy": 72400, "external": 112200 },
            "peakRatePerMin60m": { "all": 210000, "cindy": 95000, "external": 140000 },
            "lastHourTokens": { "all": 9800000, "cindy": 4200000, "external": 5600000 },
            "lastHourCacheHitPct": { "all": 97.4, "cindy": 98.1, "external": 64.2 },
            "sparkline60m": {
              "all": [1000, 2000, 3000, 184600],
              "cindy": [500, 1000, 1500, 72400],
              "external": [500, 1000, 1500, 112200]
            },
            "activeToolIds": ["cindy-agy", "ext-codex"],
            "activeModels": ["Gemini 4 Neon", "GPT-6.2 Sol"],
            "modelRates": { "Gemini 4 Neon": 72400, "GPT-6.2 Sol": 112200 },
            "toolRates": { "cindy-agy": 72400, "ext-codex": 112200 },
            "sessionRates": { "antigravity:conv1": 72400, "codex:roll1.jsonl": 112200 }
          },
          "hourlyToday": [
            { "hour": 9, "entries": [{ "toolId": "cindy-agy", "family": "antigravity", "origin": "cindy", "total": 1000000 }] },
            { "hour": 10, "entries": [{ "toolId": "ext-codex", "family": "codex", "origin": "external", "total": 2000000 }] }
          ],
          "daily": [
            {
              "day": "2026-12-12",
              "entries": [
                { "toolId": "cindy-agy", "toolName": "Antigravity", "family": "antigravity", "origin": "cindy", "model": "Gemini 4 Neon", "input": 1000000, "output": 200000, "cacheRead": 8800000, "cacheWrite": 0, "turns": 10, "costUsd": 0 }
              ]
            },
            {
              "day": "2026-12-13",
              "entries": [
                { "toolId": "cindy-agy", "toolName": "Antigravity", "family": "antigravity", "origin": "cindy", "model": "Gemini 4 Neon", "input": 2000000, "output": 500000, "cacheRead": 17500000, "cacheWrite": 0, "turns": 20, "costUsd": 0 },
                { "toolId": "ext-agy-cli", "toolName": "Antigravity CLI", "family": "antigravity", "origin": "external", "model": "Gemini 4 Neon", "input": 1000000, "output": 300000, "cacheRead": 8700000, "cacheWrite": 0, "turns": 12, "costUsd": 0 },
                { "toolId": "ext-codex", "toolName": "Codex CLI", "family": "codex", "origin": "external", "model": "GPT-6.2 Sol", "input": 500000, "output": 100000, "cacheRead": 4400000, "cacheWrite": 0, "turns": 8, "costUsd": 0 }
              ]
            }
          ],
          "heatmap": [
            { "day": "2026-12-11", "all": 0, "cindy": 0, "external": 0 },
            { "day": "2026-12-12", "all": 10000000, "cindy": 10000000, "external": 0 },
            { "day": "2026-12-13", "all": 35000000, "cindy": 20000000, "external": 15000000 }
          ],
          "streak": {
            "currentAll": 2, "longestAll": 5,
            "currentCindy": 2, "longestCindy": 5,
            "currentExternal": 1, "longestExternal": 3
          },
          "sources": [
            { "id": "cindy", "name": "Cindy 全引擎账本", "origin": "cindy", "note": "AGY/Codex", "status": "synced", "sessionsCount": 1, "recordsCount": 20, "lastSyncedAt": 1797165000000 },
            { "id": "external-agy", "name": "独立 Antigravity IDE & CLI", "origin": "external", "note": "~/.gemini", "status": "synced", "sessionsCount": 282, "recordsCount": 400, "lastSyncedAt": 1797165000000 },
            { "id": "external-claude", "name": "独立 Claude Code", "origin": "external", "note": "~/.claude", "status": "idle", "sessionsCount": 0, "recordsCount": 0, "lastSyncedAt": null }
          ]
        }
        """

        let workJSON = """
        {
          "sessions": [
            {
              "id": "antigravity:conv1", "tool": "antigravity", "accountKey": "cindy-1234",
              "project": "PhoneBox", "status": "busy", "model": "gemini-4-neon-xhigh",
              "lastInputTokens": 680000, "contextWindow": 1000000, "lastTool": "edit_file"
            },
            {
              "id": "codex:roll1.jsonl", "tool": "codex", "accountKey": "local",
              "project": "Codex CLI", "status": "waiting", "model": "gpt-6.2-sol",
              "lastInputTokens": 420000, "contextWindow": 1000000
            }
          ]
        }
        """

        let quotasJSON = """
        {
          "providers": [
            {
              "id": "codex", "name": "Codex",
              "limits": [
                { "label": "5-hour", "percent": 78, "resetsAt": 1797171120000, "severity": "warning" },
                { "label": "Weekly", "percent": 25, "resetsAt": 1797500000000, "severity": "normal" }
              ]
            }
          ]
        }
        """

        return (
            PanelValue.parse(Data(usageJSON.utf8)),
            PanelValue.parse(Data(workJSON.utf8)),
            PanelValue.parse(Data(quotasJSON.utf8))
        )
    }

    func testFormattingHelpers() {
        XCTAssertEqual(DinggaoUsageFormat.tokens(4_380_000_000), "4.38B")
        XCTAssertEqual(DinggaoUsageFormat.tokens(612_400_000), "612.4M")
        XCTAssertEqual(DinggaoUsageFormat.tokens(184_600), "184.6K")
        XCTAssertEqual(DinggaoUsageFormat.tokens(920), "920")
        XCTAssertEqual(DinggaoUsageFormat.ratePerMin(184_600), "185K/分")
        XCTAssertEqual(DinggaoUsageFormat.ratePerMin(72_400), "72.4K/分")
        XCTAssertEqual(DinggaoUsageFormat.niceCeiling(784_000_000), 800_000_000)
    }

    func testToolBreakdownSeparatesCindyAndExternalAndPrioritizesWaitingAgents() {
        let (usage, work, quotas) = samplePayload()
        let now = Date(timeIntervalSince1970: 1_797_165_000)
        let summary = DinggaoUsageMath.compute(
            usage: usage,
            work: work,
            quotas: quotas,
            origin: .all,
            range: .days30,
            breakdown: .tools,
            heatmapWeeks: 26,
            now: now
        )

        XCTAssertTrue(summary.hasData)
        XCTAssertEqual(summary.todayTotal, 35_000_000)
        XCTAssertEqual(summary.todayCindy, 20_000_000)
        XCTAssertEqual(summary.todayExternal, 15_000_000)
        XCTAssertEqual(summary.periodTotals.total, 45_000_000)
        XCTAssertEqual(summary.syncedSourceCount, 2)

        // Tools split by Cindy vs External: Antigravity [Cindy] (30M), Antigravity CLI [外部] (10M), Codex CLI [外部] (5M)
        XCTAssertEqual(summary.breakdownRows.count, 3)
        XCTAssertEqual(summary.breakdownRows[0].name, "Antigravity")
        XCTAssertEqual(summary.breakdownRows[0].originTag, "Cindy")
        XCTAssertEqual(summary.breakdownRows[0].totals.total, 30_000_000)
        XCTAssertTrue(summary.breakdownRows[0].isLiveActive)
        XCTAssertEqual(summary.breakdownRows[1].name, "Antigravity CLI")
        XCTAssertEqual(summary.breakdownRows[1].originTag, "外部")
        XCTAssertEqual(summary.breakdownRows[2].name, "Codex CLI")
        XCTAssertEqual(summary.breakdownRows[2].originTag, "外部")
        XCTAssertTrue(summary.breakdownRows[2].isLiveActive)

        // Waiting session is prioritized ahead of busy session
        XCTAssertEqual(summary.liveAgents.count, 2)
        XCTAssertEqual(summary.waitingAgentsCount, 1)
        XCTAssertEqual(summary.liveAgents[0].title, "Codex CLI")
        XCTAssertEqual(summary.liveAgents[0].status, .waiting)
        XCTAssertEqual(summary.liveAgents[0].ratePerMin, 112_200)
        XCTAssertEqual(summary.liveAgents[1].title, "PhoneBox")
        XCTAssertTrue(summary.liveAgents[1].isCindy)

        // Tightest quota extracted with warning severity & short reset
        XCTAssertEqual(summary.tightestQuota?.providerName, "Codex")
        XCTAssertEqual(summary.tightestQuota?.limitLabel, "5h")
        XCTAssertEqual(summary.tightestQuota?.percent, 78)
        XCTAssertEqual(summary.tightestQuota?.severity, .warning)
        XCTAssertEqual(summary.tightestQuota?.resetShort, "1h42m")

        // Sparkline padded to 30 buckets
        XCTAssertEqual(summary.sparkline60m.count, 30)
        XCTAssertEqual(summary.sparkline60m.last, 184_600)
    }

    func testExternalOriginFilterTriggersLowLiveCacheWarningAndTodayUsesHourlyBars() {
        let (usage, work, quotas) = samplePayload()
        let summary = DinggaoUsageMath.compute(
            usage: usage,
            work: work,
            quotas: quotas,
            origin: .external,
            range: .today,
            breakdown: .models,
            heatmapWeeks: 26,
            now: Date(timeIntervalSince1970: 1_797_165_000)
        )

        XCTAssertTrue(summary.isHourlyBars)
        XCTAssertEqual(summary.barColumns.count, 2)
        XCTAssertEqual(summary.barPeakTotal, 2_000_000)
        // Hourly average is computed over active hours (1 active external hour = 2M), never exceeding peak!
        XCTAssertEqual(summary.barActiveBuckets, 1)
        XCTAssertEqual(summary.barAverage, 2_000_000)
        XCTAssertLessThanOrEqual(summary.barAverage, summary.barPeakTotal)
        XCTAssertEqual(summary.periodTotals.total, 15_000_000)
        // Today non-cached breakdown for external: input(1.5M) + output(0.4M) = 1.9M
        XCTAssertEqual(summary.todayTotals.input, 1_500_000)
        XCTAssertEqual(summary.todayTotals.output, 400_000)
        XCTAssertEqual(summary.todayTotals.nonCached, 1_900_000)
        XCTAssertEqual(summary.todayOriginSharePct, 15.0 / 35.0 * 100.0, accuracy: 0.01)
        XCTAssertEqual(summary.maxBreakdownSharePct, 10.0 / 15.0 * 100.0, accuracy: 0.01)
        XCTAssertTrue(summary.isLiveCacheLow) // 64.2% < 70% while burning
        XCTAssertEqual(summary.liveAgents.count, 1)
        XCTAssertFalse(summary.liveAgents[0].isCindy)
        XCTAssertEqual(summary.breakdownRows.map(\.name), ["Gemini 4 Neon", "GPT-6.2 Sol"])
    }

    func testGeneralModelNormalizationMatchesBackendRules() {
        XCTAssertEqual(DinggaoUsageMath.normalizeModelLabel("gemini-4-hydrogen-xhigh"), "Gemini 4 Hydrogen")
        XCTAssertEqual(DinggaoUsageMath.normalizeModelLabel("openai/gpt-6.2-astra-high"), "GPT-6.2 Astra")
        XCTAssertEqual(DinggaoUsageMath.normalizeModelLabel("claude-opus-5-5-medium"), "Claude Opus 5.5")
        XCTAssertEqual(DinggaoUsageMath.normalizeModelLabel("qwen4-35b-a3b-ud-q4_k_xl"), "Qwen4 35B A3B")
    }
}

extension DinggaoUsageMathTests {
    func testRequestOriginMissingTokensAndWeightedHits() throws {
        let work = samplePayload().work
        let key = UsageRequest.sessionKey("codex:roll1.jsonl")
        let payload = PanelValue.parse(Data("""
        {"timezoneOffsetSec":28800,"requestsToday":[
          {"session":"\(key)","origin":"cindy","time":0,"ordinal":2,"input":10,"cacheRead":80,"cacheWrite":10,
           "output":70,"durationMs":15000,"firstMs":1000,"estimated":true,"model":"Gemini Helium"},
          {"session":"\(key)","origin":"cindy","time":0,"ordinal":1,"input":20,"cacheRead":0},
          {"session":"\(key)","origin":"cindy","time":5,"input":11,"turnDurationMs":32000,"turnStatus":"cancelled"},
          {"session":"other","origin":"external","time":4,"input":0,"cacheRead":0,"status":"failed"}
        ]}
        """.utf8))
        let summary = DinggaoUsageMath.compute(usage: payload, work: work, quotas: .null,
                                                origin: .cindy, range: .days30, breakdown: .tools)
        let rows = try XCTUnwrap(summary.requestsToday)
        XCTAssertEqual(rows.count, 3)
        XCTAssertNotEqual(rows[0].id, rows[1].id)
        XCTAssertEqual(rows[0].time, "08:00:00")
        XCTAssertEqual(rows[0].hit, 80)
        XCTAssertEqual(rows[0].speed, 5)
        XCTAssertTrue(rows[0].estimated && rows[0].isSlow)
        XCTAssertTrue(rows[0].matches("codex cli") && rows[0].matches("helium"))
        XCTAssertTrue(rows[1].isZero)
        XCTAssertFalse(rows[2].isZero || rows[2].isSlow)
        XCTAssertNil(rows[2].hit)
        XCTAssertNil(rows[2].duration)
        XCTAssertEqual(rows[2].turnDuration, 32)
        XCTAssertEqual(try XCTUnwrap(UsageRequest.hitRate(rows)), 80 * 100.0 / 120, accuracy: 0.001)
        XCTAssertTrue(summary.liveAgents.contains { $0.id == "codex:roll1.jsonl" && $0.isCindy })
        let external = try XCTUnwrap(UsageRequest.decode(payload, work: work, origin: .external))
        XCTAssertEqual(external.count, 1)
        XCTAssertEqual(external[0].status, "failed")
        XCTAssertFalse(external[0].isZero)
    }

    func testOlderAgentDiffersFromEmptyToday() {
        XCTAssertNil(UsageRequest.decode(.object([:]), work: .null, origin: .all))
        XCTAssertEqual(UsageRequest.decode(.object(["requestsToday": .array([])]), work: .null, origin: .all), [])
    }
}
