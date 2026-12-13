import XCTest

@testable import PhoneBoxKit

final class PanelLayoutTests: XCTestCase {
    private func value(_ s: String) -> PanelValue { .parse(Data(s.utf8)) }
    private func page(_ widgets: String, upright: Bool = false) -> PanelPage {
        let config = value(
            """
            {"pages":[{"enabled":false,"widgets":[]},{"id":"home","upright":\(upright),"widgets":[\(widgets)]}]}
            """)
        let pages = PanelPage.enabled(in: config)
        XCTAssertEqual(pages.map(\.id), ["home"])
        return pages[0]
    }
    func testPageSwipeSkipsDisabledPagesAndWraps() {
        let pages = PanelPage.enabled(in: value("""
            {"pages":[{"id":"home","widgets":[]},{"id":"off","enabled":false,"widgets":[]},
                      {"id":"work","widgets":[]},{"id":"music","widgets":[]}]}
            """))
        func swipe(_ id: String, _ dx: CGFloat) -> String? {
            PanelPage.swipeDestination(in: pages, from: id, horizontal: dx, vertical: 10)
        }
        XCTAssertEqual(swipe("home", -40), "work")
        XCTAssertEqual(swipe("work", 40), "home")
        XCTAssertEqual(swipe("home", 140), "music")
        XCTAssertEqual(swipe("music", -1000), "home")
        XCTAssertNil(swipe("off", 100))
    }

    func testSwipingDoesNotOverrideTapsVerticalScrollingOrSinglePage() {
        let pages = PanelPage.enabled(in: value("""
            {"pages":[{"id":"a","widgets":[]},{"id":"b","widgets":[]}]}
            """))
        for (dx, dy): (CGFloat, CGFloat) in [(0, 0), (39, 0), (-39, 1), (52, 40), (-60, -160)] {
            XCTAssertNil(PanelPage.swipeDestination(in: pages, from: "a", horizontal: dx, vertical: dy))
        }
        for count in 0...1 {
            XCTAssertNil(PanelPage.swipeDestination(in: Array(pages.prefix(count)), from: "a",
                                                    horizontal: -200, vertical: 0))
        }
    }

    func testLargeTextUsesVisiblePortraitOrderAndExcludesUnplacedCards() {
        let custom = page("""
            {"id":"a","x":0,"y":0,"upright":{"x":0,"y":3,"w":6,"h":3}},
            {"id":"b","x":1,"y":0,"upright":{"x":3,"y":0,"w":3,"h":3}},
            {"id":"c","x":2,"y":0,"upright":{"x":0,"y":0,"w":3,"h":3}},
            {"id":"d","x":3,"y":0}
            """, upright: true)
        let layout = PanelLayout(page: custom, width: 343, height: 580, tabletRows: false)
        XCTAssertEqual(layout.readingOrder.map(\.id), ["c", "b", "a"])
    }

    func testMiniLandscapeAndPortrait() {
        let home = page(
            """
            {"type":"clock","x":0,"y":0,"w":6,"h":4},
            {"type":"media","x":6,"y":0,"w":6,"h":4},
            {"type":"stat","x":0,"y":4,"w":3,"h":2},
            {"type":"stat","x":3,"y":4,"w":3,"h":2},
            {"type":"stat","x":6,"y":4,"w":3,"h":2},
            {"type":"stat","x":9,"y":4,"w":3,"h":2}
            """)
        let wide = PanelLayout(page: home, width: 1024, height: 680, tabletRows: false)
        let tall = PanelLayout(page: home, width: 768, height: 936, tabletRows: false)
        XCTAssertEqual(wide.cells.count, 6)
        XCTAssertEqual(wide.cells.map(\.id), tall.cells.map(\.id))
        XCTAssertEqual(wide.cells.map(\.x), [0, 6, 0, 3, 6, 9])
        XCTAssertEqual(tall.cells.map(\.y), [0, 4, 8, 8, 10, 10])
        XCTAssertEqual(tall.rows, 12)
        XCTAssertEqual(PanelLayout(page: home, width: 1024, height: 768, tabletRows: true).rows, 10)
    }
    func testManualUprightAndHidden() {
        let p = page(
            """
            {"id":"a","landscapeHidden":true,"upright":{"x":4,"y":11,"w":4,"h":3}},
            {"id":"b","x":8,"y":4,"w":9,"h":5}
            """, upright: true)
        let tall = PanelLayout(page: p, width: 768, height: 960, tabletRows: true)
        XCTAssertEqual(tall.cells.map(\.id), ["a"])
        XCTAssertEqual(tall.cells.first?.x, 2)
        XCTAssertEqual(tall.cells.first?.y, 9)
        let wide = PanelLayout(page: p, width: 1024, height: 720, tabletRows: false)
        XCTAssertEqual(wide.cells.map(\.id), ["b"])
        XCTAssertEqual(wide.cells.first?.width, 4)
        XCTAssertEqual(wide.cells.first?.height, 2)
    }
    func testMalformedAndDuplicateCells() {
        let p = page(
            """
            {"id":"a","x":-1,"w":-2},{"id":"a","x":1},{"id":"z","y":999}
            """)
        let layout = PanelLayout(page: p, width: 1024, height: 700, tabletRows: false)
        XCTAssertEqual(layout.cells.map(\.id), ["a"])
        XCTAssertEqual(layout.cells.first?.width, 1)
        XCTAssertEqual(value("1"), .number(1))
        XCTAssertEqual(value("false"), .flag(false))
        XCTAssertEqual(value("bad"), .null)
    }
    func testReplayMergesLiveAndSkipsOtherDevices() {
        var events = PanelEvents()
        _ = events.state(value(#"{"evSeq":10}"#))
        _ = events.state(value(#"{"evSeq":13}"#))
        XCTAssertTrue(events.receive(value(#"{"seq":14}"#)).isEmpty)
        XCTAssertTrue(events.hasGap)
        let received = events.state(value(#"{"evSeq":13,"events":[{"seq":11},{"seq":13}]}"#), replay: true)
        XCTAssertEqual(received.map { $0["seq"].int() }, [11, 13, 14])
        XCTAssertFalse(events.hasGap)
        XCTAssertTrue(events.receive(value(#"{"seq":13}"#)).isEmpty)
        XCTAssertTrue(events.state(value(#"{"evSeq":12}"#), replay: true).isEmpty)
        XCTAssertEqual(events.cursor, 14)
        _ = events.state(value(#"{"evSeq":1}"#))
        XCTAssertEqual(events.cursor, 0)
        XCTAssertEqual(events.state(value(#"{"evSeq":1,"events":[{"seq":1}]}"#), replay: true).count, 1)
    }
}

extension PanelLayoutTests {
    func testNightSpansMidnightAndEndsOnTime() {
        let config = value(#"{"enabled":true,"start":"22:00","end":"06:30"}"#)
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0)!
        for (minute, expected) in [(0, true), (390, false), (1319, false), (1320, true)] {
            XCTAssertEqual(
                PanelSchedule.isNight(config, at: Date(timeIntervalSince1970: Double(minute * 60)), calendar: calendar),
                expected)
        }
    }

    func testSolarScheduleUsesSelectedLocation() {
        let day = Date(timeIntervalSince1970: 1_788_200_000)
        let settings = value(#"{"lat":31.2,"lon":121.5}"#)
        let entries = PanelSchedule.prayers(
            at: day, options: .null, weather: settings, zone: TimeZone(secondsFromGMT: 28800)!)
        XCTAssertEqual(entries.count, 5)
        XCTAssertEqual(entries.map { $0.1 }, entries.map { $0.1 }.sorted())
        XCTAssertTrue(PanelSchedule.prayers(at: day, options: value(#"{"lat":180}"#), weather: settings).isEmpty)
    }
}

extension PanelLayoutTests {
    func testStackHandlesShortNamesAndFiltersDisabledChildren() {
        let input = value(
            #"{"widgets":["clock",{"type":"command"},{"type":"weather","enabled":false},"media","stack"]}"#)
        XCTAssertEqual(input.stackItems.map { $0["type"].string }, ["clock", "media"])
        let text = value(#"{"widgets":"clock, weather"}"#)
        XCTAssertEqual(text.stackItems.map { $0["type"].string }, ["clock", "weather"])
    }
}
