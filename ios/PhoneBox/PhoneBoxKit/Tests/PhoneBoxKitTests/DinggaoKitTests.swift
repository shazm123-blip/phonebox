import Foundation
import PhoneBoxKit
import XCTest

final class DinggaoKitTests: XCTestCase {
    func testThemeFollowsSystemAppearanceForDefaultThemes() {
        let dark = DinggaoThemeResolution.resolve(themeName: "default", systemIsDark: true)
        XCTAssertTrue(dark.isDark)
        XCTAssertEqual(dark.backgroundHex, "050608")
        XCTAssertEqual(dark.focalAccentHex, "38BDF8")

        let light = DinggaoThemeResolution.resolve(themeName: "", systemIsDark: false)
        XCTAssertFalse(light.isDark)
        XCTAssertEqual(light.backgroundHex, "F8F9FB")
        XCTAssertEqual(light.focalAccentHex, "2563EB")
    }

    func testThemePreservesLegacyExplicitThemes() {
        let white = DinggaoThemeResolution.resolve(themeName: "white", systemIsDark: true)
        XCTAssertFalse(white.isDark)
        XCTAssertEqual(white.backgroundHex, "FFFFFF")

        let amoled = DinggaoThemeResolution.resolve(themeName: "amoled", systemIsDark: false)
        XCTAssertTrue(amoled.isDark)
        XCTAssertEqual(amoled.backgroundHex, "000000")

        let midnight = DinggaoThemeResolution.resolve(themeName: "midnight", systemIsDark: false)
        XCTAssertTrue(midnight.isDark)
        XCTAssertEqual(midnight.backgroundHex, "060A17")

        let neumorphism = DinggaoThemeResolution.resolve(themeName: "neumorphism", systemIsDark: false)
        XCTAssertTrue(neumorphism.isDark)
        XCTAssertEqual(neumorphism.backgroundHex, "222A34")
    }

    func testAppearanceOverridePrecedence() {
        // Explicit light override beats dark desktop themes and dark system appearance.
        let forcedLightOverAmoled = DinggaoThemeResolution.resolve(
            themeName: "amoled", systemIsDark: true, override: .light
        )
        XCTAssertFalse(forcedLightOverAmoled.isDark)
        XCTAssertEqual(forcedLightOverAmoled.backgroundHex, "F8F9FB")

        // Explicit light override preserves desktop pure-white variant when selected.
        let forcedLightOverWhite = DinggaoThemeResolution.resolve(
            themeName: "white", systemIsDark: true, override: .light
        )
        XCTAssertFalse(forcedLightOverWhite.isDark)
        XCTAssertEqual(forcedLightOverWhite.backgroundHex, "FFFFFF")

        // Explicit dark override beats desktop white theme and light system appearance.
        let forcedDarkOverWhite = DinggaoThemeResolution.resolve(
            themeName: "white", systemIsDark: false, override: .dark
        )
        XCTAssertTrue(forcedDarkOverWhite.isDark)
        XCTAssertEqual(forcedDarkOverWhite.backgroundHex, "050608")

        // Explicit dark override preserves desktop dark flavor such as AMOLED.
        let forcedDarkOverAmoled = DinggaoThemeResolution.resolve(
            themeName: "amoled", systemIsDark: false, override: .dark
        )
        XCTAssertTrue(forcedDarkOverAmoled.isDark)
        XCTAssertEqual(forcedDarkOverAmoled.backgroundHex, "000000")

        // System mode preserves default system-following behavior.
        let systemLight = DinggaoThemeResolution.resolve(
            themeName: "default", systemIsDark: false, override: .system
        )
        XCTAssertFalse(systemLight.isDark)
        XCTAssertEqual(systemLight.backgroundHex, "F8F9FB")
    }

    func testAllResolvedThemesMeetWCAGAA() {
        let themes = ["default", "white", "amoled", "midnight", "warm", "graphite", "terminal", "instrument", "neumorphism"]
        for name in themes {
            for systemDark in [false, true] {
                let t = DinggaoThemeResolution.resolve(themeName: name, systemIsDark: systemDark)
                for surface in [t.backgroundHex, t.surfaceHex, t.elevatedSurfaceHex, t.insetSurfaceHex] {
                    let primaryRatio = DinggaoContrast.ratio(foregroundHex: t.inkPrimaryHex, backgroundHex: surface) ?? 0
                    let secondaryRatio = DinggaoContrast.ratio(foregroundHex: t.inkSecondaryHex, backgroundHex: surface) ?? 0
                    let tertiaryRatio = DinggaoContrast.ratio(foregroundHex: t.inkTertiaryHex, backgroundHex: surface) ?? 0
                    let accentRatio = DinggaoContrast.ratio(foregroundHex: t.focalAccentHex, backgroundHex: surface) ?? 0
                    let warningRatio = DinggaoContrast.ratio(foregroundHex: t.warningHex, backgroundHex: surface) ?? 0
                    let dangerRatio = DinggaoContrast.ratio(foregroundHex: t.dangerHex, backgroundHex: surface) ?? 0
                    XCTAssertGreaterThanOrEqual(
                        primaryRatio, 7.0, "Primary ink failed on \(name) (\(systemDark)) surface \(surface): \(primaryRatio)")
                    XCTAssertGreaterThanOrEqual(
                        secondaryRatio, 4.5, "Secondary ink failed on \(name) (\(systemDark)) surface \(surface): \(secondaryRatio)")
                    XCTAssertGreaterThanOrEqual(
                        tertiaryRatio, 4.5, "Tertiary ink failed on \(name) (\(systemDark)) surface \(surface): \(tertiaryRatio)")
                    XCTAssertGreaterThanOrEqual(
                        accentRatio, 4.5, "Focal accent failed on \(name) (\(systemDark)) surface \(surface): \(accentRatio)")
                    XCTAssertGreaterThanOrEqual(
                        warningRatio, 4.5, "Warning tint failed on \(name) (\(systemDark)) surface \(surface): \(warningRatio)")
                    XCTAssertGreaterThanOrEqual(
                        dangerRatio, 4.5, "Danger tint failed on \(name) (\(systemDark)) surface \(surface): \(dangerRatio)")

                    // Verify tinted accent pill composite contrast (10% Light / 14% Dark) meets WCAG AA
                    let pillAlpha = t.isDark ? 0.14 : 0.10
                    let pillBg = DinggaoContrast.compositeHex(
                        foregroundHex: t.focalAccentHex, alpha: pillAlpha, over: surface) ?? surface
                    let pillRatio = DinggaoContrast.ratio(foregroundHex: t.accentPillForegroundHex, backgroundHex: pillBg) ?? 0
                    XCTAssertGreaterThanOrEqual(
                        pillRatio, 4.5, "Accent pill foreground failed on \(name) (\(systemDark)) pill over \(surface): \(pillRatio)")
                }
            }
        }
    }

    func testSolarArcMiddayAndNightStates() {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0)!
        let noon = cal.date(from: DateComponents(year: 2026, month: 6, day: 21, hour: 12, minute: 30))!
        let arc = PanelSolarArc.compute(
            sunriseISO: "2026-06-21T06:00",
            sunsetISO: "2026-06-21T19:00",
            now: noon,
            calendar: cal
        )
        XCTAssertNotNil(arc)
        XCTAssertEqual(arc?.isDaylight, true)
        XCTAssertEqual(arc?.sunriseLabel, "06:00")
        XCTAssertEqual(arc?.sunsetLabel, "19:00")
        XCTAssertEqual(arc?.progress ?? -1, 0.5, accuracy: 0.001)
        XCTAssertEqual(arc?.altitude ?? -1, 1.0, accuracy: 0.001)

        let night = cal.date(from: DateComponents(year: 2026, month: 6, day: 21, hour: 22, minute: 0))!
        let nightArc = PanelSolarArc.compute(
            sunriseISO: "2026-06-21T06:00",
            sunsetISO: "2026-06-21T19:00",
            now: night,
            calendar: cal
        )
        XCTAssertEqual(nightArc?.isDaylight, false)
        XCTAssertEqual(nightArc?.progress, 1.0)
        XCTAssertEqual(nightArc?.altitude, 0.0)
    }

    func testMonotoneCubicSplineNeverOvershootsStepChanges() {
        // Sharp telemetry jump from 10 to 90 followed by flat plateau at 90 and drop to 20
        let pts = [
            DinggaoPoint(x: 0, y: 10),
            DinggaoPoint(x: 20, y: 10),
            DinggaoPoint(x: 40, y: 90),
            DinggaoPoint(x: 60, y: 90),
            DinggaoPoint(x: 80, y: 20),
            DinggaoPoint(x: 100, y: 20),
        ]
        let segments = DinggaoSparklineMath.monotoneCubicSegments(points: pts)
        XCTAssertEqual(segments.count, pts.count - 1)

        // Verify every sampled point inside every segment stays strictly within [min(p0.y, p1.y), max(p0.y, p1.y)]
        for seg in segments {
            let lo = min(seg.p0.y, seg.p1.y) - 1e-6
            let hi = max(seg.p0.y, seg.p1.y) + 1e-6
            for step in 0...20 {
                let t = Double(step) / 20.0
                let p = seg.point(at: t)
                XCTAssertGreaterThanOrEqual(p.y, lo, "Overshoot below segment range")
                XCTAssertLessThanOrEqual(p.y, hi, "Overshoot above segment range")
            }
        }

        // Exact knot hit & continuous evaluation at midpoint
        XCTAssertEqual(DinggaoSparklineMath.evaluateY(atX: 40, in: segments) ?? -1, 90, accuracy: 1e-6)
        let midY = DinggaoSparklineMath.evaluateY(atX: 30, in: segments) ?? -1
        XCTAssertGreaterThan(midY, 10)
        XCTAssertLessThan(midY, 90)

        // Non-uniform strictly increasing ramp that exercises both weighted harmonic mean and magSq > 9 limiter
        let ramp = [
            DinggaoPoint(x: 0, y: 0),
            DinggaoPoint(x: 1, y: 1),
            DinggaoPoint(x: 10, y: 2),
            DinggaoPoint(x: 11, y: 50),
            DinggaoPoint(x: 12, y: 51),
            DinggaoPoint(x: 20, y: 100),
        ]
        let rampSegs = DinggaoSparklineMath.monotoneCubicSegments(points: ramp)
        XCTAssertEqual(rampSegs.count, ramp.count - 1)
        var prevY = -Double.infinity
        for seg in rampSegs {
            let lo = min(seg.p0.y, seg.p1.y) - 1e-6
            let hi = max(seg.p0.y, seg.p1.y) + 1e-6
            for step in 0...25 {
                let p = seg.point(at: Double(step) / 25.0)
                XCTAssertGreaterThanOrEqual(p.y, lo)
                XCTAssertLessThanOrEqual(p.y, hi)
                XCTAssertGreaterThanOrEqual(p.y + 1e-6, prevY)
                prevY = p.y
            }
        }

        // Duplicate / sub-1e-6 X spacing never loops backwards in X; non-finite points filtered; NaN query returns nil
        let dupSegs = DinggaoSparklineMath.monotoneCubicSegments(points: [
            DinggaoPoint(x: 0, y: 10),
            DinggaoPoint(x: 10, y: 20),
            DinggaoPoint(x: 10, y: 40),
            DinggaoPoint(x: 10 + 1e-7, y: 60),
            DinggaoPoint(x: .nan, y: 80),
            DinggaoPoint(x: 20, y: 90),
        ])
        for seg in dupSegs {
            XCTAssertLessThanOrEqual(seg.p0.x, seg.c1.x + 1e-12)
            XCTAssertLessThanOrEqual(seg.c1.x, seg.c2.x + 1e-12)
            XCTAssertLessThanOrEqual(seg.c2.x, seg.p1.x + 1e-12)
        }
        XCTAssertNil(DinggaoSparklineMath.evaluateY(atX: .nan, in: dupSegs))
        XCTAssertTrue(DinggaoSparklineMath.monotoneCubicSegments(points: [DinggaoPoint(x: 0, y: 0)]).isEmpty)
        XCTAssertEqual(DinggaoSparklineMath.monotoneCubicSegments(points: [DinggaoPoint(x: 0, y: 1), DinggaoPoint(x: 10, y: 5)]).count, 1)
    }

    func testScrubSampleRightAlignedPartialHistory() {
        // 10 samples inside a 90-slot history over 178 pt width (step = 2.0 pt, startX = 160)
        let left = DinggaoSparklineMath.scrubSample(touchX: 0, width: 178, sampleCount: 10, historyCapacity: 90)
        XCTAssertEqual(left?.index, 0)
        XCTAssertEqual(left?.secondsAgo, 9)
        XCTAssertEqual(left?.snappedX ?? -1, 160, accuracy: 1e-6)

        let right = DinggaoSparklineMath.scrubSample(touchX: 178, width: 178, sampleCount: 10, historyCapacity: 90)
        XCTAssertEqual(right?.index, 9)
        XCTAssertEqual(right?.secondsAgo, 0)
        XCTAssertEqual(right?.snappedX ?? -1, 178, accuracy: 1e-6)

        let mid = DinggaoSparklineMath.scrubSample(touchX: 170, width: 178, sampleCount: 10, historyCapacity: 90)
        XCTAssertEqual(mid?.index, 5)
        XCTAssertEqual(mid?.secondsAgo, 4)
    }

    func testStatAlertThresholdsAndSymbols() {
        XCTAssertEqual(DinggaoStatAlert.evaluate(utilizationPercent: 89.9, temperatureCelsius: 89.9), .normal)
        XCTAssertNil(DinggaoStatAlert.normal.symbolName)

        let highLoad = DinggaoStatAlert.evaluate(utilizationPercent: 92, temperatureCelsius: 68)
        XCTAssertEqual(highLoad, .highLoad)
        XCTAssertEqual(highLoad.symbolName, "exclamationmark.triangle.fill")

        let highTemp = DinggaoStatAlert.evaluate(utilizationPercent: 45, temperatureCelsius: 91)
        XCTAssertEqual(highTemp, .highTemp)
        XCTAssertEqual(highTemp.symbolName, "flame.fill")

        let critical = DinggaoStatAlert.evaluate(utilizationPercent: 96, temperatureCelsius: 95)
        XCTAssertEqual(critical, .critical)
        XCTAssertEqual(critical.symbolName, "flame.fill")
    }

    func testQuotaSeverityPaceAndAdaptiveLayoutMode() {
        XCTAssertEqual(DinggaoQuotaSeverity.evaluate(percent: 42, serverSeverity: "normal"), .normal)
        XCTAssertNil(DinggaoQuotaSeverity.normal.symbolName)
        XCTAssertEqual(DinggaoQuotaSeverity.evaluate(percent: 82, serverSeverity: nil), .warning)
        XCTAssertEqual(DinggaoQuotaSeverity.warning.symbolName, "exclamationmark.circle.fill")
        XCTAssertEqual(DinggaoQuotaSeverity.evaluate(percent: 96, serverSeverity: nil), .critical)
        XCTAssertEqual(DinggaoQuotaSeverity.evaluate(percent: 50, serverSeverity: "critical"), .critical)
        XCTAssertEqual(DinggaoQuotaSeverity.critical.symbolName, "exclamationmark.triangle.fill")

        // Exhausted quota
        let ex = DinggaoQuotaPace.evaluate(percent: 100, windowSeconds: 18000, remainingSeconds: 3600)
        XCTAssertEqual(ex.pace, .exhausted)
        XCTAssertEqual(ex.elapsedFraction ?? -1, 0.8, accuracy: 0.001)

        // Burning fast: 60% used in only 20% of 5-hour window (delta = +40% > 20%) -> will exhaust before reset
        let burning = DinggaoQuotaPace.evaluate(percent: 60, windowSeconds: 18000, remainingSeconds: 14400)
        if case .burningFast(let untilFull) = burning.pace {
            XCTAssertEqual(untilFull, 2400, accuracy: 5)
        } else {
            XCTFail("Expected burningFast, got \(burning.pace)")
        }

        // Moderately fast: 65% used at 50% of window (delta = +15% in (10, 20])
        let fast = DinggaoQuotaPace.evaluate(percent: 65, windowSeconds: 18000, remainingSeconds: 9000)
        XCTAssertEqual(fast.pace, .fast)

        // On track: 51% used at 50% of window (delta = +1% within [-10, +10])
        let onTrack = DinggaoQuotaPace.evaluate(percent: 51, windowSeconds: 18000, remainingSeconds: 9000)
        XCTAssertEqual(onTrack.pace, .onTrack)

        // Missing timing metadata returns .unknown (not fabricated .onTrack) for non-zero usage, .idle for 0 / NaN
        XCTAssertEqual(DinggaoQuotaPace.evaluate(percent: 85, windowSeconds: nil, remainingSeconds: nil).pace, .unknown)
        XCTAssertEqual(DinggaoQuotaPace.evaluate(percent: 0, windowSeconds: nil, remainingSeconds: nil).pace, .idle)
        XCTAssertEqual(DinggaoQuotaPace.evaluate(percent: .nan, windowSeconds: 18000, remainingSeconds: 9000).pace, .idle)
        XCTAssertEqual(DinggaoQuotaSeverity.evaluate(percent: .nan, serverSeverity: nil), .normal)

        // Comfortable: 15% used in 50% of window
        let calm = DinggaoQuotaPace.evaluate(percent: 15, windowSeconds: 18000, remainingSeconds: 9000)
        XCTAssertEqual(calm.pace, .comfortable)

        // Adaptive Scheme C: 1-3 -> radial dials, 4+ -> horizontal cap meters
        XCTAssertFalse(DinggaoQuotaFormat.prefersHorizontalMeters(limitCount: 2, isSingleWidget: false))
        XCTAssertFalse(DinggaoQuotaFormat.prefersHorizontalMeters(limitCount: 3, isSingleWidget: false))
        XCTAssertTrue(DinggaoQuotaFormat.prefersHorizontalMeters(limitCount: 4, isSingleWidget: false))
        XCTAssertFalse(DinggaoQuotaFormat.prefersHorizontalMeters(limitCount: 4, isSingleWidget: true))

        // Early window (<4% elapsed) and expired window (remaining < 0)
        XCTAssertEqual(DinggaoQuotaPace.evaluate(percent: 50, windowSeconds: 18000, remainingSeconds: 17640).pace, .comfortable)
        XCTAssertEqual(DinggaoQuotaPace.evaluate(percent: 40, windowSeconds: 18000, remainingSeconds: -300).pace, .comfortable)

        // Localized Chinese formatting + non-finite guards
        XCTAssertEqual(DinggaoQuotaFormat.relativeAge(35), "刚刚更新")
        XCTAssertEqual(DinggaoQuotaFormat.relativeAge(300), "5 分钟前")
        XCTAssertEqual(DinggaoQuotaFormat.relativeAge(.infinity), "刚刚更新")
        XCTAssertEqual(DinggaoQuotaFormat.duration(.nan), "0 分钟")
        XCTAssertEqual(DinggaoQuotaFormat.localizeLimitLabel("5-hour (Gemini)"), "5小时 (Gemini)")
        XCTAssertEqual(DinggaoQuotaFormat.tokens(99_177_932), "99.2M")
        XCTAssertEqual(DinggaoQuotaFormat.tokens(.infinity), "—")
    }

    func testSessionStatusSortingTonesAndLocalization() {
        let waiting = DinggaoSessionStatus(rawStatus: "waiting")
        let failed = DinggaoSessionStatus(rawStatus: "failed")
        let busy = DinggaoSessionStatus(rawStatus: "busy")
        let shell = DinggaoSessionStatus(rawStatus: "shell")
        let idle = DinggaoSessionStatus(rawStatus: "idle")

        XCTAssertLessThan(waiting.sortRank, failed.sortRank)
        XCTAssertLessThan(failed.sortRank, busy.sortRank)
        XCTAssertLessThan(busy.sortRank, shell.sortRank)
        XCTAssertLessThan(shell.sortRank, idle.sortRank)

        XCTAssertEqual(busy.tone, .focal)
        XCTAssertEqual(busy.symbolName, "waveform.path.ecg")
        XCTAssertTrue(busy.usesOpticalShimmer)
        XCTAssertEqual(waiting.tone, .danger)
        XCTAssertTrue(waiting.usesOpticalShimmer)
        XCTAssertEqual(idle.tone, .neutral)
        XCTAssertFalse(idle.isActive)
        XCTAssertFalse(idle.usesOpticalShimmer)

        // Elapsed formatting (including extreme/non-finite timestamp guards)
        let now = Date(timeIntervalSince1970: 1_700_000_000)
        XCTAssertEqual(DinggaoSessionFormat.elapsedLabel(sinceMs: (1_700_000_000 - 20) * 1000, now: now), "现在")
        XCTAssertEqual(DinggaoSessionFormat.elapsedLabel(sinceMs: (1_700_000_000 - 720) * 1000, now: now), "12 分")
        XCTAssertEqual(DinggaoSessionFormat.elapsedLabel(sinceMs: (1_700_000_000 - 5400) * 1000, now: now), "1 时 30 分")
        XCTAssertEqual(DinggaoSessionFormat.elapsedLabel(sinceMs: 1e25, now: now), "现在")
        XCTAssertNil(DinggaoSessionFormat.elapsedLabel(sinceMs: .infinity, now: now))
        XCTAssertNil(DinggaoSessionFormat.elapsedLabel(sinceMs: .nan, now: now))
        XCTAssertNil(DinggaoSessionFormat.contextFill(lastInputTokens: .infinity, contextWindow: .infinity))

        // Context fill & detail localization
        XCTAssertEqual(DinggaoSessionFormat.contextFill(lastInputTokens: 129_200, contextWindow: 258_400) ?? -1, 0.5, accuracy: 0.001)
        XCTAssertNil(DinggaoSessionFormat.contextFill(lastInputTokens: 1000, contextWindow: 0))
        XCTAssertEqual(DinggaoSessionFormat.fieldLabel(for: "cachedInputTokens"), "缓存命中")
        XCTAssertEqual(DinggaoSessionFormat.formatFieldValue(key: "totalTokens", rawString: "99177932", numericValue: 99_177_932), "99.2M")
        XCTAssertEqual(DinggaoSessionFormat.formatFieldValue(key: "status", rawString: "busy", numericValue: nil), "思考中")
    }

    func testGitHubPRBadgesInitialsAndSafeURLs() {
        XCTAssertEqual(DinggaoGitHubCI(raw: "pass"), .passed)
        XCTAssertEqual(DinggaoGitHubCI(raw: "SUCCESS"), .passed)
        XCTAssertEqual(DinggaoGitHubCI(raw: "failure"), .failed)
        XCTAssertEqual(DinggaoGitHubCI(raw: "in_progress"), .pending)
        XCTAssertEqual(DinggaoGitHubCI(raw: "").chineseLabel, "")

        XCTAssertEqual(DinggaoGitHubReview(raw: "approved"), .approved)
        XCTAssertEqual(DinggaoGitHubReview(raw: "CHANGES_REQUESTED"), .changesRequested)
        XCTAssertEqual(DinggaoGitHubReview(raw: "pending"), .pending)

        XCTAssertEqual(DinggaoGitHubFormat.initials(for: "sazhongmao"), "SA")
        XCTAssertEqual(DinggaoGitHubFormat.initials(for: "@octo-cat"), "OC")
        XCTAssertEqual(DinggaoGitHubFormat.initials(for: "张三丰"), "张三")
        XCTAssertNil(DinggaoGitHubFormat.initials(for: "---"))
        XCTAssertNil(DinggaoGitHubFormat.initials(for: "   "))

        XCTAssertEqual(
            DinggaoGitHubFormat.safeURL(repo: "sazhongmao/PhoneBox", type: "PullRequest", number: 128)?.absoluteString,
            "https://github.com/sazhongmao/PhoneBox/pull/128"
        )
        XCTAssertEqual(
            DinggaoGitHubFormat.safeURL(repo: "sazhongmao/PhoneBox", type: "Issue", number: 42)?.absoluteString,
            "https://github.com/sazhongmao/PhoneBox/issues/42"
        )
        XCTAssertNil(DinggaoGitHubFormat.safeURL(repo: "sazhongmao/PhoneBox", type: "PullRequest", number: 0))
        XCTAssertNil(DinggaoGitHubFormat.safeURL(repo: "evil.com/x", type: "PullRequest", number: 1))
        XCTAssertNil(DinggaoGitHubFormat.safeURL(repo: "login?return_to=https://evil.com#", type: "PullRequest", number: 1))
        XCTAssertNil(DinggaoGitHubFormat.safeURL(repo: "a/../../settings/tokens?", type: "PullRequest", number: 1))
        XCTAssertNil(DinggaoGitHubFormat.safeURL(repo: "owner/..", type: "Issue", number: 1))
        XCTAssertNil(DinggaoGitHubFormat.safeURL(repo: "", type: "PullRequest", number: 1))
        XCTAssertNil(DinggaoGitHubFormat.safeURL(repo: "sazhongmao/PhoneBox", type: "Release", number: 5))
    }

    func testChartStatsAxisLabelsAndClampedProbePill() {
        let summary = DinggaoChartStats.summarize([20, 40, 80, 60])
        XCTAssertEqual(summary?.min, 20)
        XCTAssertEqual(summary?.avg, 50)
        XCTAssertEqual(summary?.peak, 80)
        XCTAssertNil(DinggaoChartStats.summarize([]))

        let pct = DinggaoChartStats.axisLabels(ceiling: 100, isPercentage: true, isNetworkRate: false)
        XCTAssertEqual(pct.top, "100%")
        XCTAssertEqual(pct.mid, "50%")
        XCTAssertEqual(pct.bottom, "0%")

        let net = DinggaoChartStats.axisLabels(ceiling: 50_000_000, isPercentage: false, isNetworkRate: true, bits: false)
        XCTAssertEqual(net.top, "50.0MB")
        XCTAssertEqual(net.mid, "25.0MB")

        let idleNet = DinggaoChartStats.axisLabels(ceiling: 1024, isPercentage: false, isNetworkRate: true, bits: false)
        XCTAssertEqual(idleNet.top, "1KB")
        XCTAssertEqual(idleNet.mid, "512B")

        let unitAxis = DinggaoChartStats.axisLabels(ceiling: 1.0, isPercentage: false, isNetworkRate: false)
        XCTAssertEqual(unitAxis.top, "1")
        XCTAssertEqual(unitAxis.mid, "0.5")
        XCTAssertEqual(unitAxis.bottom, "0")

        // Near right edge -> flips left cleanly without overflowing maxX
        let rightEdge = DinggaoChartStats.clampedPillCenterX(cursorX: 390, pillWidth: 110, minX: 0, maxX: 400)
        XCTAssertLessThanOrEqual(rightEdge + 55, 400)
        XCTAssertLessThan(rightEdge, 390)

        // Near left edge -> flips right cleanly without overflowing minX
        let leftEdge = DinggaoChartStats.clampedPillCenterX(cursorX: 10, pillWidth: 110, minX: 0, maxX: 400)
        XCTAssertGreaterThanOrEqual(leftEdge - 55, 0)
        XCTAssertGreaterThan(leftEdge, 10)

        // Narrow container where pillWidth > (maxX - minX) centers instead of inverting bounds
        XCTAssertEqual(DinggaoChartStats.clampedPillCenterX(cursorX: 20, pillWidth: 160, minX: 0, maxX: 100), 50, accuracy: 1e-6)

        // Non-finite guards and right-aligned companion sampling
        XCTAssertNil(DinggaoSparklineMath.scrubSample(touchX: 10, width: .infinity, sampleCount: 10, historyCapacity: 90))
        XCTAssertNil(DinggaoSparklineMath.scrubSample(touchX: .nan, width: 100, sampleCount: 10, historyCapacity: 90))
        let infAxis = DinggaoChartStats.axisLabels(ceiling: .infinity, isPercentage: true, isNetworkRate: false)
        XCTAssertEqual(infAxis.top, "1%")
        XCTAssertEqual(DinggaoChartStats.summarize([.nan, 10, .infinity, 30])?.avg, 20)
        XCTAssertNil(DinggaoChartStats.summarize([.nan, .infinity]))
        XCTAssertEqual(DinggaoChartStats.compactRate(-500, bits: false), "0B")
        XCTAssertEqual(DinggaoSparklineMath.rightAlignedSample(in: [50, 60, 70], secondsAgo: 0), 70)
        XCTAssertEqual(DinggaoSparklineMath.rightAlignedSample(in: [50, 60, 70], secondsAgo: 2), 50)
        XCTAssertNil(DinggaoSparklineMath.rightAlignedSample(in: [50, 60, 70], secondsAgo: 3))
    }

    func testProcessMemoryFormatAndTopBreakdown() {
        XCTAssertEqual(DinggaoProcessFormat.memory(mb: 851), "851 MB")
        XCTAssertEqual(DinggaoProcessFormat.memory(mb: 5743), "5.6 GB")
        XCTAssertEqual(DinggaoProcessFormat.memory(mb: 1024), "1.0 GB")
        XCTAssertEqual(DinggaoProcessFormat.cpu(4.14), "4.1%")
        XCTAssertEqual(DinggaoProcessFormat.cpu(142.6), "143%")
        XCTAssertTrue(DinggaoProcessFormat.isHighCPU(80.0))
        XCTAssertFalse(DinggaoProcessFormat.isHighCPU(79.9))

        // Unsorted input + non-finite/negative filtering
        let segments = DinggaoProcessBreakdown.compute(
            entries: [
                ("WindowServer", 1000),
                ("BadInf", .infinity),
                ("BadNaN", .nan),
                ("OtherA", 300),
                ("Chrome", 5000),
                ("Xcode", 1500),
                ("Neg", -50),
                ("Cindy", 2000),
                ("OtherB", 200),
            ],
            maxTop: 4
        )
        XCTAssertEqual(segments.count, 5)
        XCTAssertEqual(segments[0].name, "Chrome")
        XCTAssertEqual(segments[0].fraction, 0.5, accuracy: 0.001)
        XCTAssertTrue(segments[4].isOther)
        XCTAssertEqual(segments[4].fraction, 0.05, accuracy: 0.001)
        let sum = segments.reduce(0.0) { $0 + $1.fraction }
        XCTAssertEqual(sum, 1.0, accuracy: 0.001)

        // Tiny positive values with negligible remainder still re-normalize to 1.0
        let tiny = DinggaoProcessBreakdown.compute(
            entries: [("A", 5e-11), ("B", 5e-11), ("C", 1e-13)],
            maxTop: 2
        )
        XCTAssertEqual(tiny.count, 2)
        XCTAssertEqual(tiny.reduce(0.0) { $0 + $1.fraction }, 1.0, accuracy: 1e-6)
        XCTAssertEqual(DinggaoProcessFormat.memory(mb: .infinity), "0 MB")
        XCTAssertEqual(DinggaoProcessFormat.cpu(.nan), "0.0%")
        XCTAssertFalse(DinggaoProcessFormat.isHighCPU(.infinity))
    }
}

final class SessionAccountTests: XCTestCase {
    func testGroupsRespectUrgencyProviderAndAccountBoundaries() {
        let rows = PanelValue.parse(Data("""
            [
              {"tool":"codex","accountKey":"cindy-1234abcd","status":"idle","since":9},
              {"tool":"antigravity","accountKey":"cindy-1234abcd","status":"busy"},
              {"tool":"codex","accountKey":"cindy-1234abcd","status":"waiting"},
              {"tool":"codex","accountKey":"cindy-cafed00d","status":"failed"},
              {"tool":"antigravity","accountKey":"local-cli","status":"idle"}
            ]
            """.utf8)).list
        let groups = SessionAccountGroup.groups(rows)
        XCTAssertEqual(groups.map(\.title), ["Codex · Cindy 1234ABCD", "Codex · Cindy CAFED00D",
                                               "Antigravity · Cindy 1234ABCD", "Antigravity · 本机 CLI"])
        XCTAssertEqual(groups[0].sessions.map { $0["status"].string }, ["waiting", "idle"])
        XCTAssertEqual(groups.map(\.activeCount), [1, 1, 1, 0])
    }

    func testOlderAgentsAndInvalidKeysDoNotRevealIdentifiers() {
        let old = PanelValue.object(["tool": .text("codex")])
        let invalid = PanelValue.object(["tool": .text("codex"), "accountKey": .text("me@example.com")])
        let groups = SessionAccountGroup.groups([old, invalid])
        XCTAssertEqual(groups.map(\.title), ["Codex"])
        XCTAssertEqual(groups.first?.sessions.count, 2)
        XCTAssertTrue(SessionAccountGroup.groups([]).isEmpty)
    }

    func testQuotaFamiliesPreserveWindowsAndUnknownLimits() {
        let limits = ["5-hour (Gemini)", "Weekly (Claude/GPT)", "Weekly (Gemini)", "Legacy"].map {
            PanelValue.object(["label": .text($0), "percent": .number(25)])
        }
        let groups = AntigravityQuotaFamily.groups(limits)
        XCTAssertEqual(groups.map(\.name), ["Gemini", "Claude/GPT", ""])
        XCTAssertEqual(groups[0].limits.map { $0["label"].string }, ["5-hour", "Weekly"])
        XCTAssertEqual(groups[1].limits.first?["percent"].int(), 25)
        XCTAssertEqual(groups[2].limits.first, limits.last)
    }

    func testLocalUsageDoesNotMixAccountsOrInventMissingTokens() {
        let rows = PanelValue.parse(Data("""
            [
              {"tool":"antigravity","accountKey":"local-ide","model":"Gemini","status":"busy","totalTokens":20},
              {"tool":"antigravity","accountKey":"local-ide","model":"Gemini","totalTokens":12},
              {"tool":"antigravity","accountKey":"local-cli","totalTokens":1},
              {"tool":"antigravity","accountKey":"local-cli","model":"Claude"}
            ]
            """.utf8)).list
        let groups = SessionAccountGroup.groups(rows)
        XCTAssertEqual(groups[0].tokenSum("totalTokens"), 32)
        XCTAssertEqual(groups[0].modelNames, ["Gemini"])
        XCTAssertNil(groups[0].tokenSum("inputTokens"))
        XCTAssertNil(groups[1].tokenSum("totalTokens"))
    }
}
