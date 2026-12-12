import XCTest
@testable import PhoneBoxKit

final class SSEParserTests: XCTestCase {
    func testParsesStateWorkSpectrumAndEventFrames() {
        var parser = SSEParser()
        let raw = """
        : ping

        event: state
        data: {"ts":1,"pc":{"cpu":12}}

        event: work
        data: {"sessions":[]}

        event: spectrum
        data: {"b":[0.1,0.5]}

        data: {"default":true}

        """ + "\n"
        let events = parser.feed(Data(raw.utf8))
        XCTAssertEqual(events, [
            SSEEvent(event: "state", data: #"{"ts":1,"pc":{"cpu":12}}"#),
            SSEEvent(event: "work", data: #"{"sessions":[]}"#),
            SSEEvent(event: "spectrum", data: #"{"b":[0.1,0.5]}"#),
            SSEEvent(event: "message", data: #"{"default":true}"#),
        ])
    }

    func testHandlesCRLFAndSingleByteChunkingWithMultiByteUTF8() {
        var parser = SSEParser()
        let payload = "\u{FEFF}event: state\r\ndata: {\"title\":\"先別急著買！🍎\"}\r\n\r\nevent: event\r\ndata: line1\r\ndata: line2\r\n\r\n"
        let bytes = Array(payload.utf8)
        var collected: [SSEEvent] = []
        for b in bytes {
            collected.append(contentsOf: parser.feed(Data([b])))
        }
        XCTAssertEqual(collected, [
            SSEEvent(event: "state", data: #"{"title":"先別急著買！🍎"}"#),
            SSEEvent(event: "event", data: "line1\nline2"),
        ])
    }

    func testRecoversCleanlyAfterOversizedLine() {
        var parser = SSEParser(maxBytes: 1024)
        let huge = "data: " + String(repeating: "x", count: 2048) + "\n\nevent: state\ndata: {\"ok\":true}\n\n"
        let events = parser.feed(Data(huge.utf8))
        XCTAssertEqual(events, [SSEEvent(event: "state", data: #"{"ok":true}"#)])
    }

    func testDiscardsEntireMultiLineEventWhenTotalDataOverflows() {
        var parser = SSEParser(maxBytes: 1024)
        let chunkA = String(repeating: "a", count: 600)
        let chunkB = String(repeating: "b", count: 600)
        let stream =
            "event: state\r\n" +
            "data: \(chunkA)\r\n" +
            "data: \(chunkB)\r\n" +
            "data: trailing-line-1\r\n" +
            "data: trailing-line-2\r\n" +
            "event: ignored\r\n" +
            "\r\n" +
            "event: work\r\n" +
            "data: {\"sessions\":[]}\r\n" +
            "\r\n"

        // Feed byte-by-byte to exercise chunked CRLF + overflow boundaries simultaneously.
        var events: [SSEEvent] = []
        for byte in stream.utf8 {
            events.append(contentsOf: parser.feed(Data([byte])))
        }
        XCTAssertEqual(events, [SSEEvent(event: "work", data: #"{"sessions":[]}"#)])
    }

    func testDiscardsTrailingDataLinesAfterOversizedSingleLineInSameEvent() {
        var parser = SSEParser(maxBytes: 1024)
        let huge = String(repeating: "z", count: 2048)
        let stream =
            "event: state\n" +
            "data: \(huge)\n" +
            "data: should-be-dropped-1\n" +
            "data: should-be-dropped-2\n" +
            "\n" +
            "event: state\n" +
            "data: {\"recovered\":true}\n" +
            "\n"

        let events = parser.feed(Data(stream.utf8))
        XCTAssertEqual(events, [SSEEvent(event: "state", data: #"{"recovered":true}"#)])
    }

    func testBackoffMatchesAndroidSchedule() {
        XCTAssertEqual(SSEBackoff.retryDelaySeconds(opened: true, failedStatus: nil, consecutiveFailures: 5), 0.3, accuracy: 0.001)
        XCTAssertEqual(SSEBackoff.retryDelaySeconds(opened: false, failedStatus: 403, consecutiveFailures: 5), 2.0, accuracy: 0.001)
        XCTAssertEqual(SSEBackoff.retryDelaySeconds(opened: false, failedStatus: nil, consecutiveFailures: 0), 2.0, accuracy: 0.001)
        XCTAssertEqual(SSEBackoff.retryDelaySeconds(opened: false, failedStatus: nil, consecutiveFailures: 1), 4.0, accuracy: 0.001)
        XCTAssertEqual(SSEBackoff.retryDelaySeconds(opened: false, failedStatus: nil, consecutiveFailures: 2), 8.0, accuracy: 0.001)
        XCTAssertEqual(SSEBackoff.retryDelaySeconds(opened: false, failedStatus: nil, consecutiveFailures: 3), 16.0, accuracy: 0.001)
        XCTAssertEqual(SSEBackoff.retryDelaySeconds(opened: false, failedStatus: nil, consecutiveFailures: 4), 30.0, accuracy: 0.001)
        XCTAssertEqual(SSEBackoff.retryDelaySeconds(opened: false, failedStatus: nil, consecutiveFailures: 10), 30.0, accuracy: 0.001)
    }
}
