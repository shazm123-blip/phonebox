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
                { "toolId": "cindy-agy", "toolName": "Antigravity", "family": "antigravity", "origin": "cindy", "model": "Gemini 4 Neon", "input": 1000000, "output": 200000, "cacheRead": 8800000, "cacheWrite": 0, "turns": 10, "costUsd": 0, "subagentTokens": 4000, "subagentRecoveredTokens": 2500 }
              ]
            },
            {
              "day": "2026-12-13",
              "entries": [
                { "toolId": "cindy-agy", "toolName": "Antigravity", "family": "antigravity", "origin": "cindy", "model": "Gemini 4 Neon", "input": 2000000, "output": 500000, "cacheRead": 17500000, "cacheWrite": 0, "turns": 20, "costUsd": 0, "subagentTokens": 6000, "subagentRecoveredTokens": 0 },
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

    func testSubagentUsageIsAlreadyIncludedAndFollowsRangeAndOrigin() {
        let (usage, work, quotas) = samplePayload()
        func view(_ range: DinggaoUsageRange, _ origin: DinggaoUsageOriginFilter) -> DinggaoUsageSummary {
            DinggaoUsageMath.compute(usage: usage, work: work, quotas: quotas, origin: origin,
                                     range: range, breakdown: .models)
        }
        let week = view(.week7, .all)
        XCTAssertEqual(week.periodTotals.total, 45_000_000)
        XCTAssertEqual(week.subagentTokens, 10_000)
        XCTAssertEqual(week.subagentRecoveredTokens, 2_500)
        let today = view(.today, .cindy)
        XCTAssertEqual(today.subagentTokens, 6_000)
        XCTAssertEqual(today.unallocatedToday, 19_000_000)
        XCTAssertEqual(week.unallocatedToday, 0)
        XCTAssertEqual(week.breakdownRows.reduce(0) { $0 + $1.totals.total }, week.periodTotals.total)
        XCTAssertEqual(week.barColumns.reduce(0) { $0 + $1.total }, week.periodTotals.total)
        XCTAssertEqual(today.subagentRecoveredTokens, 0)
        XCTAssertEqual(view(.days30, .external).subagentTokens, 0)
    }

    func testTightestQuotaRespondsToClaudeVisibilityOnTheSameSnapshot() {
        func summary(_ providers: String) -> DinggaoUsageSummary {
            let quotas = PanelValue.parse(Data("{\"providers\":[\(providers)]}".utf8))
            return DinggaoUsageMath.compute(usage: .null, work: .null, quotas: quotas,
                                            origin: .all, range: .today, breakdown: .tools)
        }
        let claude = #"{"id":"claude","name":"Claude Code","limits":[{"label":"Weekly","percent":98}]}"#
        let extra = #"{"id":"claude@office","name":"Office","limits":[{"label":"Weekly","percent":97}]}"#
        let codex = #"{"id":"codex","name":"Codex","limits":[{"label":"5-hour","percent":90}]}"#
        let ag = #"{"id":"antigravity","name":"Antigravity","limits":[{"label":"Weekly (Claude/GPT)","percent":96},{"label":"5-hour (Gemini)","percent":81}]}"#
        let all = summary([claude, extra, codex, ag].joined(separator: ","))
        XCTAssertEqual(all.tightestQuota(showClaude: false)?.providerName, "Codex")
        XCTAssertEqual(all.tightestQuota(showClaude: true)?.providerName, "Claude Code")
        XCTAssertEqual(all.tightestQuota(showClaude: false)?.percent, 90)
        let grouped = summary(ag)
        XCTAssertEqual(grouped.tightestQuota(showClaude: false)?.percent, 81)
        XCTAssertEqual(grouped.tightestQuota(showClaude: true)?.percent, 96)
        XCTAssertNil(summary(claude + "," + extra).tightestQuota(showClaude: false))
    }

    func testPiUltraActivityAndMixedModelSourcesDoNotChangeQuota() throws {
        let usage = PanelValue.parse(Data("""
        {"today":"2026-12-22","timezoneOffsetSec":28800,
         "piUltraMonth":{"from":"2026-12-01","tokens":125},
         "quotaCycles":[{"provider":"AG · Gemini","windowSec":18000,"usedPct":25,
            "startsAt":1798325853000,"resetsAt":1798343853000,"usedTokens":90}],
         "daily":[{"day":"2026-12-22","entries":[
           {"toolId":"cindy-agy","toolName":"Antigravity","family":"antigravity","origin":"cindy",
            "model":"Gemini 4 Neon","input":90,"turns":2,"requestCount":6},
           {"toolId":"cindy-pi","toolName":"Pi","family":"pi","origin":"cindy",
            "model":"Gemini 4 Neon","input":10,"turns":1,"requestCount":4},
           {"toolId":"ext-pi","toolName":"Pi","family":"pi","origin":"external",
            "model":"Legacy","input":5,"turns":17}
         ]}]}
        """.utf8))
        let summary = DinggaoUsageMath.compute(usage: usage, work: .null, quotas: .null,
                                               origin: .all, range: .today, breakdown: .models)
        XCTAssertEqual(summary.piUltraMonthTokens, 125)
        XCTAssertEqual(summary.quotaCycles.count, 1)
        XCTAssertEqual(summary.quotaCycles.first?.usedTokens, 90)
        XCTAssertEqual(summary.quotaCycles.first?.startLabel, "12/27 06:57")
        XCTAssertEqual(summary.quotaCycles.first?.resetLabel, "12/27 11:57")
        let model = try XCTUnwrap(summary.breakdownRows.first)
        XCTAssertEqual(model.sourceMix, "AG 90.0% · Pi 10.0%")
        XCTAssertEqual(model.totals.total, 100)
        XCTAssertEqual(model.totals.turns, 3)
        XCTAssertEqual(model.totals.requestCount, 10)
        XCTAssertEqual(summary.periodTotals.total, 105)
        XCTAssertEqual(summary.periodTotals.turns, 3)
        XCTAssertNil(summary.breakdownRows.last?.sourceMix)
        let pi = try XCTUnwrap(summary.displaying(.tools).breakdownRows.first { $0.id == "cindy-pi" })
        XCTAssertNil(pi.sourceMix)
        XCTAssertEqual(pi.totals.turns, 1)
        XCTAssertEqual(pi.totals.requestCount, 4)
    }

    func testQuotaUpdateTimeUsesProviderSnapshotAndMacCalendar() {
        let usage = PanelValue.parse(Data("""
        {"today":"2026-12-27","timezoneOffsetSec":28800,"quotaCycles":[
           {"provider":"Codex","windowSec":604800,"usedPct":33,"quotaUpdatedAt":1798325853000},
           {"provider":"AG · Gemini","windowSec":18000,"usedPct":40,"quotaUpdatedAt":1798239453000},
           {"provider":"Claude Code","windowSec":604800,"usedPct":0}
         ]}
        """.utf8))
        let summary = DinggaoUsageMath.compute(usage: usage, work: .null, quotas: .null,
                                               origin: .all, range: .today, breakdown: .models)
        XCTAssertEqual(summary.quotaCycles.filter { !$0.isClaudePool }.map(\.provider), ["Codex", "AG · Gemini"])
        XCTAssertEqual(summary.quotaCycles.map(\.syncLabel), ["06:57:33", "12/26 06:57", "—"])
        let sync = Date(timeIntervalSince1970: 1_798_325_853)
        XCTAssertFalse(summary.quotaCycles[0].isSyncOverdue(at: sync.addingTimeInterval(180)))
        XCTAssertTrue(summary.quotaCycles[0].isSyncOverdue(at: sync.addingTimeInterval(181)))
        XCTAssertTrue(summary.quotaCycles[1].isSyncOverdue(at: sync))
        XCTAssertFalse(summary.quotaCycles[2].isSyncOverdue(at: sync))
    }

    func testPassiveSampleIsNeverOverdueAndLowSampleHidesProjection() {
        let usage = PanelValue.parse(Data("""
        {"today":"2026-12-23","timezoneOffsetSec":28800,"quotaCycles":[
           {"provider":"Codex","windowSec":604800,"usedPct":46,"quotaUpdatedAt":1798038500000,"passiveSample":true},
           {"provider":"AG · Gemini","windowSec":18000,"usedPct":0.2,"usedTokens":3000000,"lowSample":true,
            "quotaUpdatedAt":1798039500000,"remainingTokens":null,"remainingUsd":null}
         ]}
        """.utf8))
        let summary = DinggaoUsageMath.compute(usage: usage, work: .null, quotas: .null,
                                               origin: .all, range: .today, breakdown: .models)
        let codex = summary.quotaCycles[0]
        let ag = summary.quotaCycles[1]
        let later = Date(timeIntervalSince1970: 1_798_040_000)
        XCTAssertTrue(codex.passiveSample)
        XCTAssertFalse(codex.isSyncOverdue(at: later))
        XCTAssertTrue(ag.lowSample)
        XCTAssertNil(ag.remainingTokens)
        XCTAssertTrue(ag.isSyncOverdue(at: later))
    }

    func testExcludedReviewTokensDoNotMaskOtherMissingPrices() throws {
        let usage = PanelValue.parse(Data("""
        {"quotaCycles":[
            {"provider":"Codex","windowSec":604800,"usedPct":50,"usedTokens":110,
             "estimateUsd":{"pricedTokens":100,"excludedTokens":10,"input":1.5},
             "remainingTokens":110,"remainingUsd":1.5}
         ],"daily":[{"day":"2026-12-21","entries":[
            {"origin":"cindy","model":"GPT","input":100,"estimateUsd":{"pricedTokens":100,"input":1.5}},
            {"origin":"cindy","model":"Codex Auto Review","input":10,"subagentTokens":10,"estimateUsd":{"excludedTokens":10}},
            {"origin":"external","model":"Unknown","input":5}
         ]}],"requestsToday":[{"session":"review","time":10,"input":10,"origin":"cindy","priceExcluded":true}]}
        """.utf8))
        func view(_ origin: DinggaoUsageOriginFilter) -> DinggaoUsageSummary {
            DinggaoUsageMath.compute(usage: usage, work: .null, quotas: .null, origin: origin, range: .today, breakdown: .models)
        }
        let cindy = view(.cindy)
        XCTAssertEqual(cindy.periodTotals.total, 110)
        XCTAssertEqual(cindy.subagentTokens, 10)
        XCTAssertEqual(cindy.periodTotals.estimate.label(tokens: 110), "≈$1.50")
        XCTAssertEqual(cindy.quotaCycles.first?.remainingPriceLabel, "$1.50")
        XCTAssertEqual(cindy.requestsToday?.first?.estimateLabel, "不计价")
        let all = view(.all).periodTotals
        XCTAssertEqual(all.estimate.unpricedTokens(in: all.total), 5)
        XCTAssertEqual(all.estimate.label(tokens: all.total), "部分 $1.50")
    }

    func testEstimatesAreFilteredAndNeverMixedWithSDKCharges() {
        let usage = PanelValue.parse(Data("""
        {"timezoneOffsetSec":28800,"quotaCycles":[
           {"provider":"Codex","windowSec":604800,"usedPct":33,"resetsAt":1798325853000,
            "usedTokens":100,"estimateUsd":{"pricedTokens":90,"input":0.002},"remainingTokens":203,"remainingUsd":0.004},
           {"provider":"AG · Claude/GPT","windowSec":18000,"usedPct":0,"resetsAt":null,"usedTokens":null}
         ],
         "daily":[{"day":"2026-12-21","entries":[
           {"model":"A","origin":"cindy","input":100,"costUsd":99,"estimateUsd":{"pricedTokens":100,"input":0.03,"output":1.5,"cacheRead":0.5,"cacheWrite":0.12}},
           {"model":"B","origin":"external","input":50}
         ]}]}
        """.utf8))
        func summary(_ origin: DinggaoUsageOriginFilter) -> DinggaoUsageSummary {
            DinggaoUsageMath.compute(usage: usage, work: .null, quotas: .null, origin: origin, range: .today, breakdown: .models)
        }
        let cindy = summary(.cindy)
        XCTAssertEqual(cindy.quotaCycles, summary(.external).quotaCycles)
        XCTAssertEqual(cindy.quotaCycles.first?.resetLabel, "12/27 06:57")
        XCTAssertEqual(cindy.quotaCycles.first?.remainingPercent, 67)
        XCTAssertTrue(cindy.quotaCycles.first?.remainingLabel.contains("部分 <$0.01") == true)
        XCTAssertEqual(cindy.quotaCycles.last?.isClaudePool, true)
        XCTAssertEqual(cindy.quotaCycles.first?.remainingPriceLabel, "部分 <$0.01")
        XCTAssertEqual(cindy.quotaCycles.last?.usedLabel, "暂无重置时间")
        XCTAssertNil(cindy.quotaCycles.last?.remainingTokens)
        XCTAssertEqual(cindy.periodTotals.estimate.label(tokens: 100), "≈$2.15")
        XCTAssertEqual(cindy.periodTotals.costUsd, 99)
        XCTAssertEqual(cindy.breakdownRows.first?.totals.estimate.cacheWrite, 0.12)
        XCTAssertEqual(summary(.all).periodTotals.estimate.label(tokens: 150), "部分 $2.15")
        XCTAssertEqual(summary(.external).periodTotals.estimate.label(tokens: 50), "未定价")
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
        XCTAssertEqual(summary.unallocatedToday, 13_000_000)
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
          {"session":"\(key)","origin":"cindy","time":0,"ordinal":2,"estimateUsd":0.0025,"subagent":true,"input":10,"cacheRead":80,"cacheWrite":10,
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
        let details = try XCTUnwrap(summary.requestList).conversation(for: rows[1])
        XCTAssertEqual(details.previous, rows[2])
        XCTAssertEqual(details.next, rows[0])
        XCTAssertEqual(details.recent, Array(rows.reversed()))
        XCTAssertEqual(details.hit, UsageRequest.hitRate(rows))
        XCTAssertNotEqual(rows[0].id, rows[1].id)
        XCTAssertTrue(rows[0].matches("子代理"))
        XCTAssertEqual(rows[0].estimateUsd, 0.0025)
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

extension DinggaoUsageMathTests {
    func testLandscapeHeatmapAndRequestExpansion() {
        func rows(_ layout: UsageDashboardLayout, height: CGFloat) -> Int {
            let fixed = 38 + layout.kpiHeight + layout.telemetryHeight + 4 * layout.gap
            return Int((height - fixed - layout.chartsHeight - 46 - 32) / 44)
        }

        let normal = UsageDashboardLayout(height: 724, expanded: false)
        let expanded = UsageDashboardLayout(height: 724, expanded: true)
        XCTAssertEqual(normal.heatmapHeight, 162)
        XCTAssertEqual(rows(normal, height: 724), 3)
        XCTAssertEqual(rows(expanded, height: 724), 4)
        XCTAssertEqual(normal.chartsHeight - normal.heatmapHeight, expanded.chartsHeight - expanded.heatmapHeight)
        XCTAssertGreaterThan(rows(UsageDashboardLayout(height: 980, expanded: false), height: 980), 3)
        for height in stride(from: CGFloat(650), through: 1100, by: 1) {
            let base = UsageDashboardLayout(height: height, expanded: false)
            let large = UsageDashboardLayout(height: height, expanded: true)
            XCTAssertGreaterThanOrEqual(rows(base, height: height), height >= 704 ? 3 : 2)
            XCTAssertGreaterThan(rows(large, height: height), rows(base, height: height))
            XCTAssertGreaterThanOrEqual(large.heatmapHeight, 96)
            XCTAssertGreaterThanOrEqual(large.chartsHeight - large.heatmapHeight - large.gap, 96)
        }
    }
}

extension DinggaoUsageMathTests {
    func testUsageSnapshotReusesRowsAndDisplaysBothBreakdowns() async throws {
        let (usage, work, quotas) = samplePayload()
        guard case var .object(values) = usage else { return XCTFail("Expected usage data") }
        values["requestsToday"] = .array([.object(["session": .text("a"), "time": .number(0), "origin": .text("external")])])
        let worker = UsageSummaryWorker()
        let first = await worker.summary(usage: .object(values), work: work, quotas: quotas,
                                         origin: .all, range: .days30, heatmapWeeks: 26)
        let original = try XCTUnwrap(first)
        let list = try XCTUnwrap(original.requestList)
        let models = original.displaying(.models)
        XCTAssertFalse(models.breakdownRows.isEmpty)
        XCTAssertNotEqual(original.breakdownRows, models.breakdownRows)
        XCTAssertEqual(models.displaying(.tools), original)
        XCTAssertTrue(models.requestList === list)
        values["updatedAt"] = .number(1234)
        let changed = await worker.summary(usage: .object(values), work: work, quotas: .null,
                                           origin: .all, range: .week7, heatmapWeeks: 31)
        XCTAssertEqual(changed?.updatedAtMs, 1234)
        XCTAssertTrue(changed?.requestList === list)
        let cindy = await worker.summary(usage: .object(values), work: work, quotas: quotas,
                                         origin: .cindy, range: .days30, heatmapWeeks: 26)
        XCTAssertEqual(cindy?.requestsToday, [])
    }

    func testRequestCacheInvalidationAndMissingMetrics() throws {
        var cache = UsageRequestCache()
        let id = UsageRequest.sessionKey("one")
        var row: [String: PanelValue] = ["session": .text(id), "time": .number(0), "origin": .text("cindy")]
        func list(_ offset: Int, _ title: String) throws -> UsageRequestList {
            let work: PanelValue = .object(["sessions": .array([.object(["id": .text("one"), "title": .text(title)])])])
            return try XCTUnwrap(cache.list(usage: .object(["requestsToday": .array([.object(row)]),
                "timezoneOffsetSec": .number(Double(offset))]), work: work, origin: .cindy))
        }
        let first = try list(0, "A")
        XCTAssertNil(first.zero)
        XCTAssertNil(first.slow)
        XCTAssertNil(first.failed)
        XCTAssertEqual(first.knownDurations, 0)
        XCTAssertTrue(try list(0, "A") === first)
        XCTAssertEqual(try list(28800, "A").rows.first?.time, "08:00:00")
        XCTAssertEqual(try list(28800, "B").rows.first?.title, "B")
        row["durationMs"] = .number(15000)
        row["status"] = .text("done")
        row["input"] = .number(11)
        row["cacheRead"] = .number(0)
        let updated = try list(28800, "B")
        XCTAssertEqual(updated.zero, [0])
        XCTAssertEqual(updated.slow, [0])
        XCTAssertEqual(updated.failed, [])
        XCTAssertEqual(updated.knownDurations, 1)
        XCTAssertNil(cache.list(usage: .null, work: .null, origin: .cindy))
        XCTAssertTrue(cache.origins.isEmpty)
    }

    func testLargeRequestSearchPreservesOrderAndCounts() async throws {
        var cache = UsageRequestCache()
        let rows = (0..<3200).map { i -> PanelValue in
            let tool = i % 2 == 0 ? "Codex" : "Antigravity"
            let status = i % 4 == 0 ? "failed" : "done"
            return .object(["session": .text("s\(i)"), "time": .number(Double(3200 - i)),
                     "tool": .text(tool),
                     "status": .text(status)])
        }
        let list = try XCTUnwrap(cache.list(usage: .object(["requestsToday": .array(rows)]), work: .null, origin: .all))
        let all = await list.searching("")
        XCTAssertTrue(all === list)
        let matches = await list.searching("codeX")
        XCTAssertEqual(matches?.rows.count, 1600)
        XCTAssertEqual(matches?.rows.last?.session, "s3198")
        XCTAssertEqual(matches?.failed?.count, 800)
        XCTAssertEqual(matches?.failed?.prefix(3), [0, 2, 4])
    }
}

extension DinggaoUsageMathTests {
    func testTimestampOnlyRefreshSkipsRenderingButPublishesChangedRequest() async throws {
        let worker = UsageSummaryWorker()
        let time = Date(timeIntervalSince1970: 1_700_000_000)
        func snapshot(_ stamp: Double, _ output: Double) -> PanelValue {
            .object(["updatedAt": .number(stamp), "requestsToday": .array([
                .object(["session": .text("one"), "time": .number(500), "output": .number(output)])
            ])])
        }
        func update(_ value: PanelValue, _ old: DinggaoUsageSummary?) async -> DinggaoUsageSummary? {
            await worker.summary(usage: value, work: .null, quotas: .null, origin: .all, range: .days30,
                                 heatmapWeeks: 26, now: time, replacing: old)
        }
        let first = await update(snapshot(1, 10), nil)
        let old = try XCTUnwrap(first)
        let skipped = await update(snapshot(2, 10), old)
        XCTAssertNil(skipped)
        let changed = await update(snapshot(3, 11), old)
        XCTAssertEqual(changed?.requestsToday?.first?.output, 11)
        XCTAssertEqual(changed?.updatedAtMs, 3)
        let retry = await update(snapshot(3, 11), old)
        XCTAssertNotNil(retry, "Cancelled results must not suppress retries")
        let skippedRetry = await update(snapshot(4, 11), retry)
        XCTAssertNil(skippedRetry)
    }

    func testInsertedRequestKeepsConversationNeighboursAndLookup() throws {
        var cache = UsageRequestCache()
        func list(_ sessions: [String]) throws -> UsageRequestList {
            let rows = sessions.enumerated().map { i, id in
                PanelValue.object(["session": .text(id), "time": .number(Double(sessions.count - i))])
            }
            return try XCTUnwrap(cache.list(usage: .object(["requestsToday": .array(rows)]), work: .null, origin: .all))
        }
        let first = try list(["a", "b", "a", "c", "a"])
        let selected = first.rows[2]
        let fresh = try list(["d", "a", "b", "a", "c", "a"])
        XCTAssertEqual(first.index(of: selected.id), 2)
        XCTAssertEqual(fresh.index(of: selected.id), 3)
        XCTAssertNil(first.index(of: fresh.rows[0].id))
        XCTAssertEqual(fresh.conversation(for: selected).next, first.rows[0])
        XCTAssertEqual(fresh.conversation(for: selected).previous, first.rows[4])
    }
}

extension DinggaoUsageMathTests {
    func testResizeTimingUsesMonotonicElapsedMilliseconds() throws {
        let sample = try XCTUnwrap(UsageResizeSample(expanded: true, start: 42, layoutEnd: 42.003, idle: 42.009))
        XCTAssertTrue(sample.expanded)
        XCTAssertEqual(sample.layout, 3, accuracy: 0.0001)
        XCTAssertEqual(sample.total, 9, accuracy: 0.0001)
        XCTAssertNil(UsageResizeSample(expanded: false, start: 12, layoutEnd: 11, idle: 13))
        XCTAssertNil(UsageResizeSample(expanded: true, start: 12, layoutEnd: 14, idle: 13))
        XCTAssertNil(UsageResizeSample(expanded: true, start: 12, layoutEnd: 14, idle: .infinity))
    }

    func testMiniLandscapeExpansionKeepsOtherPanelsInPlace() {
        for height in stride(from: CGFloat(650), through: 1100, by: 0.5) {
            let normal = UsageDashboardLayout(height: height, expanded: false)
            let open = UsageDashboardLayout(height: height, expanded: true)
            XCTAssertEqual(open.gap, normal.gap)
            XCTAssertEqual(open.kpiHeight, normal.kpiHeight)
            XCTAssertEqual(open.chartsHeight - open.heatmapHeight, normal.chartsHeight - normal.heatmapHeight)
        }
    }
}
