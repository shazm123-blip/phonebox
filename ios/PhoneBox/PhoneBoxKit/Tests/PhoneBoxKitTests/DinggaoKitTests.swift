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

    func testAllResolvedThemesMeetWCAGAA() {
        let themes = ["default", "white", "amoled", "midnight", "warm", "graphite", "terminal", "instrument", "neumorphism"]
        for name in themes {
            for systemDark in [false, true] {
                let t = DinggaoThemeResolution.resolve(themeName: name, systemIsDark: systemDark)
                for surface in [t.backgroundHex, t.surfaceHex, t.elevatedSurfaceHex, t.insetSurfaceHex] {
                    let primaryRatio = DinggaoContrast.ratio(foregroundHex: t.inkPrimaryHex, backgroundHex: surface) ?? 0
                    let secondaryRatio = DinggaoContrast.ratio(foregroundHex: t.inkSecondaryHex, backgroundHex: surface) ?? 0
                    let accentRatio = DinggaoContrast.ratio(foregroundHex: t.focalAccentHex, backgroundHex: surface) ?? 0
                    XCTAssertGreaterThanOrEqual(
                        primaryRatio, 7.0, "Primary ink failed on \(name) (\(systemDark)) surface \(surface): \(primaryRatio)")
                    XCTAssertGreaterThanOrEqual(
                        secondaryRatio, 4.5, "Secondary ink failed on \(name) (\(systemDark)) surface \(surface): \(secondaryRatio)")
                    XCTAssertGreaterThanOrEqual(
                        accentRatio, 4.5, "Focal accent failed on \(name) (\(systemDark)) surface \(surface): \(accentRatio)")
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
}
