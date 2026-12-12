import XCTest
@testable import PhoneBoxKit

final class PanelStreamDeliveryTests: XCTestCase {
    func testStalledConsumerMergesOnlyUntilCommandOrReconnect() {
        let finished = expectation(description: "all barriers received")
        let gate = DispatchSemaphore(value: 0)
        let producer = DispatchQueue(label: "test.producer")
        let ackQueue = DispatchQueue(label: "test.ack")
        var output: [String] = []
        let delivery = PanelStreamDelivery(deliver: { name, data in
            output.append(name + data)
            if name == "end" { finished.fulfill() }
        }, acknowledge: { done in
            ackQueue.async { gate.wait(); done() }
        })
        producer.async {
            delivery.submit("open", "")
            for i in 0..<1000 {
                delivery.submit("state", String(i))
                delivery.submit("spectrum", String(i))
                delivery.submit("work", String(i))
            }
            delivery.submit("event", "1")
            delivery.submit("state", "1000")
            delivery.submit("event", "2")
            delivery.submit("close", "")
            delivery.submit("open", "")
            delivery.submit("state", "0")
            delivery.submit("end", "")
            for _ in 0..<11 { gate.signal() }
        }
        wait(for: [finished], timeout: 5)
        XCTAssertEqual(output, ["open", "state999", "spectrum999", "work999", "event1", "state1000",
                                "event2", "close", "open", "state0", "end"])
    }

    func testCommandsArriveInOrderPastCapacity() {
        let finished = expectation(description: "all commands received")
        var output: [Int] = []
        let delivery = PanelStreamDelivery { _, data in
            DispatchQueue.main.async {
                output.append(Int(data)!)
                if output.count == 256 { finished.fulfill() }
            }
        }
        DispatchQueue.global().async {
            for i in 0..<256 { delivery.submit("event", String(i)) }
        }
        wait(for: [finished], timeout: 5)
        XCTAssertEqual(output, Array(0..<256))
    }
}
