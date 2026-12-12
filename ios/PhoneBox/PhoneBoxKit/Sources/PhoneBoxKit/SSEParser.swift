import Foundation

/// One complete Server-Sent Event frame emitted by `/api/stream`.
public struct SSEEvent: Equatable, Sendable {
    public let event: String
    public let data: String

    public init(event: String, data: String) {
        self.event = event
        self.data = data
    }
}

/// Incremental, chunk-safe SSE parser for `URLSessionDataDelegate` byte chunks.
///
/// Unlike Foundation's `AsyncBytes.lines` (which skips blank lines and breaks SSE frame boundaries),
/// this parser operates directly on raw UTF-8 bytes so `\n\n` / `\r\n\r\n` delimiters and multi-byte
/// UTF-8 characters split across TCP packets are decoded accurately.
public struct SSEParser {
    public static let defaultMaxBytes = 2 * 1024 * 1024

    private let maxBytes: Int
    private var lineBuffer = Data()
    private var currentEvent = "message"
    private var dataLines: [String] = []
    private var totalDataBytes = 0
    private var sawFirstLine = false
    private var pendingCR = false
    private var lineHasBytes = false
    private var eventOverflow = false

    public init(maxBytes: Int = defaultMaxBytes) {
        self.maxBytes = max(1024, maxBytes)
    }

    public mutating func reset() {
        lineBuffer.removeAll(keepingCapacity: false)
        currentEvent = "message"
        dataLines.removeAll(keepingCapacity: false)
        totalDataBytes = 0
        sawFirstLine = false
        pendingCR = false
        lineHasBytes = false
        eventOverflow = false
    }

    public mutating func feed(_ chunk: Data) -> [SSEEvent] {
        guard !chunk.isEmpty else { return [] }
        var events: [SSEEvent] = []
        let slice = chunk[...]

        var idx = slice.startIndex
        while idx < slice.endIndex {
            let byte = slice[idx]
            if pendingCR {
                pendingCR = false
                if byte == 0x0A { // LF right after CR: already terminated the line
                    idx = slice.index(after: idx)
                    continue
                }
            }

            if byte == 0x0A || byte == 0x0D {
                if byte == 0x0D {
                    pendingCR = true
                }
                if let emitted = finishLine() {
                    events.append(emitted)
                }
                idx = slice.index(after: idx)
                continue
            }

            // Fast-path scan up to the next CR/LF in this chunk
            let runStart = idx
            while idx < slice.endIndex {
                let b = slice[idx]
                if b == 0x0A || b == 0x0D { break }
                idx = slice.index(after: idx)
            }
            lineHasBytes = true
            if !eventOverflow {
                let spanLen = slice.distance(from: runStart, to: idx)
                if lineBuffer.count + spanLen > maxBytes {
                    eventOverflow = true
                    lineBuffer.removeAll(keepingCapacity: false)
                    dataLines.removeAll(keepingCapacity: false)
                    totalDataBytes = 0
                } else {
                    lineBuffer.append(contentsOf: slice[runStart..<idx])
                }
            }
        }
        return events
    }

    private mutating func finishLine() -> SSEEvent? {
        let wasEmptyLine = !lineHasBytes
        lineHasBytes = false

        if wasEmptyLine {
            sawFirstLine = true
            let hadOverflow = eventOverflow
            defer {
                currentEvent = "message"
                dataLines.removeAll(keepingCapacity: true)
                totalDataBytes = 0
                eventOverflow = false
            }
            guard !hadOverflow, !dataLines.isEmpty else { return nil }
            let payload = dataLines.count == 1 ? dataLines[0] : dataLines.joined(separator: "\n")
            return SSEEvent(event: currentEvent, data: payload)
        }

        if eventOverflow {
            lineBuffer.removeAll(keepingCapacity: false)
            return nil
        }

        var rawLine = lineBuffer[...]
        if !sawFirstLine {
            sawFirstLine = true
            if rawLine.count >= 3 {
                let i0 = rawLine.startIndex
                let i1 = rawLine.index(after: i0)
                let i2 = rawLine.index(after: i1)
                if rawLine[i0] == 0xEF && rawLine[i1] == 0xBB && rawLine[i2] == 0xBF {
                    rawLine = rawLine.dropFirst(3)
                }
            }
        }
        let line = String(decoding: rawLine, as: UTF8.self)
        lineBuffer.removeAll(keepingCapacity: true)

        if line.hasPrefix(":") {
            // Comment / keepalive line
            return nil
        }

        if let colon = line.firstIndex(of: ":") {
            let field = line[..<colon]
            var value = line[line.index(after: colon)...]
            if value.first == " " {
                value = value.dropFirst()
            }
            if field == "event" {
                let name = value.trimmingCharacters(in: .whitespaces)
                currentEvent = name.isEmpty ? "message" : name
            } else if field == "data" {
                appendDataLine(String(value))
            }
        } else if line == "data" {
            appendDataLine("")
        }
        return nil
    }

    private mutating func appendDataLine(_ line: String) {
        let separatorBytes = dataLines.isEmpty ? 0 : 1
        totalDataBytes += separatorBytes + line.utf8.count
        if totalDataBytes > maxBytes {
            eventOverflow = true
            dataLines.removeAll(keepingCapacity: false)
            totalDataBytes = 0
        } else {
            dataLines.append(line)
        }
    }
}

/// Reconnect delay calculation matching Android `AgentStream.retryWait`.
public enum SSEBackoff {
    public static func retryDelaySeconds(
        opened: Bool,
        failedStatus: Int?,
        consecutiveFailures: Int,
        minSeconds: TimeInterval = 2.0,
        maxSeconds: TimeInterval = 30.0,
        refusedSeconds: TimeInterval = 2.0
    ) -> TimeInterval {
        if opened { return 0.3 }
        if failedStatus == 403 { return refusedSeconds }
        let shift = min(max(0, consecutiveFailures), 16)
        let multiplier = Double(1 << shift)
        return min(maxSeconds, minSeconds * multiplier)
    }
}
