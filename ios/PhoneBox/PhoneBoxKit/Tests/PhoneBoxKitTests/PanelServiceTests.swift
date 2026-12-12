import XCTest

@testable import PhoneBoxKit

final class PanelServiceTests: XCTestCase {
    func json(_ raw: String) -> PanelValue { PanelValue.parse(Data(raw.utf8)) }

    func testHomeAssistantUsesPerEntityControlAndBlocksMissingStates() {
        let options = json(
            #"{"items":[{"id":"light.hall","control":true},{"id":"lock.front","control":false},{"id":"sensor.test"},{"id":"light.hall"}],"control":true}"#
        )
        XCTAssertTrue(options.canToggle(json(#"{"id":"light.hall","state":"on"}"#)))
        XCTAssertFalse(options.canToggle(json(#"{"id":"lock.front","state":"locked"}"#)))
        XCTAssertFalse(options.canToggle(json(#"{"id":"light.hall","state":"unavailable"}"#)))
        XCTAssertFalse(options.canToggle(json(#"{"id":"sensor.test","state":"on"}"#)))
        XCTAssertFalse(options.canToggle(json(#"{"id":"light.other","state":"on"}"#)))
        XCTAssertEqual(options.homeItems.count, 3)
    }
    func testEntityBatchSizeAndOrder() {
        let ids = (0..<215).map { "switch." + String(repeating: "k", count: 100) + String($0) }
        let options = PanelValue.object(["items": .array(ids.map(PanelValue.text))])
        let calls = PanelService.homeRequests(options)
        XCTAssertGreaterThan(calls.count, 1)
        XCTAssertTrue(calls.allSatisfy { $0.count <= 6014 })
        let decoded = calls.flatMap {
            String($0.dropFirst("ha/states?ids=".count)).removingPercentEncoding!.components(separatedBy: ",")
        }
        XCTAssertEqual(decoded, Array(ids.prefix(200)))
    }
    func testMqttControlsRespectAllowListAndOrder() {
        let config = json(#"{"mqttActions":[{"id":"off"},{"id":"on"},{"id":"other"}]}"#)
        let options = json(#"{"actions":"on, missing, off, on","control":true}"#)
        XCTAssertEqual(options.mqttActions(config).map { $0["id"].string }, ["on", "off"])
        XCTAssertTrue(json(#"{"actions":"on"}"#).mqttActions(config).isEmpty)
    }
    func testSlackHidesTextByDefaultAndWhenStale() {
        let d = json(#"{"updated":10000000}"#)
        let message = json(#"{"text":"message"}"#)
        let show = json(#"{"text":true}"#)
        let now = Date(timeIntervalSince1970: 10001)
        XCTAssertEqual(d.visibleSlackText(message, options: .null, now: now), "")
        XCTAssertEqual(d.visibleSlackText(message, options: show, now: now), "message")
        XCTAssertEqual(d.visibleSlackText(message, options: show, now: now.addingTimeInterval(3600)), "")
    }
    func testTrelloBoardFiltersAndDueDateOrder() {
        let cards = json(
            #"[{"board":"Home","due":2},{"board":"Work","due":12},{"board":"Work","due":8},{"board":"Work","done":true,"due":5},{"board":"Work"}]"#
        )
        XCTAssertEqual(
            cards.shownCards(options: json(#"{"boards":"work","noDue":false}"#)).map { $0["due"].int() }, [8, 12])
        XCTAssertEqual(cards.shownCards(options: json(#"{"boards":"Work","showDone":true}"#)).count, 4)
    }
    func testLibraryRequestsEscapeTrackIDs() {
        XCTAssertEqual(
            PanelService.library(view: "liked", playlist: "", page: -1), "controls/spotify/library?view=liked&page=0")
        XCTAssertEqual(
            PanelService.library(view: "", playlist: "spotify:playlist:42&test=1", page: 2),
            "controls/spotify/library?view=playlist&page=2&id=spotify%3Aplaylist%3A42%26test%3D1")
    }
    func testCoverHostAndPath() {
        XCTAssertNotNil(PanelService.spotifyCover("https://i.scdn.co/image/01abc"))
        for path in [
            "http://i.scdn.co/image/ab", "https://i.scdn.co/image/a?b", "https://i.scdn.co.evil.test/image/a",
            "https://i.scdn.co/image/../a",
        ] {
            XCTAssertNil(PanelService.spotifyCover(path))
        }
    }
    func testSyncedLinesAreSortedAndRepeated() {
        let rows = PanelService.lyrics("[ar:test]\n[00:10.20][00:20.5] Line A\n[00:03.050]Line B\n[01:90]Bad")
        XCTAssertEqual(rows.map { $0.line }, ["Line B", "Line A", "Line A"])
        XCTAssertEqual(rows.map { $0.time }, [3.05, 10.2, 20.5])
    }

    func testRatesUseCommonObservationsForTrendOnly() {
        let data = ["EUR": ["01": 0.8, "02": 0.9, "03": 0.8], "JPY": ["01": 120.0, "03": 144.0, "04": 160.0]]
        XCTAssertEqual(PanelRates.pair("EUR", "JPY", data).last?.1, 200)
        XCTAssertEqual(PanelRates.comparable("EUR", "JPY", data), [150, 180])
        XCTAssertEqual(PanelRates.comparable("USD", "EUR", data), [0.8, 0.9, 0.8])
        XCTAssertEqual(PanelRates.comparable("EUR", "USD", data).last, 1.25)
        XCTAssertTrue(PanelRates.pair("RUB", "EUR", data).isEmpty)
    }
    func testOfficialRateParsers() {
        let directory = Data(#"<Valuta><Item ID="usd-id"><ISO_Char_Code>USD</ISO_Char_Code></Item></Valuta>"#.utf8)
        XCTAssertEqual(PanelRates.russianUSD(directory), "usd-id")
        let history = Data(
            #"<ValCurs><Record Date="01.07.2025"><Nominal>10</Nominal><Value>810,50</Value></Record></ValCurs>"#.utf8)
        XCTAssertEqual(PanelRates.russia(history)["2025-07-01"], 81.05)
        let ars = json(
            #"{"results":[{"fecha":"2025-07-01","detalle":[{"codigoMoneda":"USD","tipoCotizacion":1250}]}]}"#)
        XCTAssertEqual(PanelRates.argentina(ars)["2025-07-01"], 1250)
        XCTAssertEqual(PanelRates.colombia("TIME_PERIOD,OBS_VALUE\r\n2025-07-01,\"4120,25\"")["2025-07-01"], 4120.25)
    }
}
