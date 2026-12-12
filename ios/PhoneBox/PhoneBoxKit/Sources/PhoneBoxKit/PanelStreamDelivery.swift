import Foundation

/// A single serial SSE delegate submits to this queue. The callback parses off the
/// main thread and posts to DispatchQueue.main. A marker on the same main queue
/// acknowledges that post before we dispatch another frame.
public final class PanelStreamDelivery: @unchecked Sendable {
    private struct Frame {
        let name: String
        let data: String
        var replaceable: Bool { name == "state" || name == "work" || name == "spectrum" }
    }

    private let lock = NSCondition()
    private var pending: [Frame] = []
    private var running = false
    private let worker = DispatchQueue(label: "net.oxog.phonebox.panel-delivery")
    private let deliver: (String, String) -> Void
    private let acknowledge: (@escaping @Sendable () -> Void) -> Void
    static let capacity = 32

    public convenience init(deliver: @escaping (String, String) -> Void) {
        self.init(deliver: deliver) { done in DispatchQueue.main.async(execute: done) }
    }

    init(deliver: @escaping (String, String) -> Void,
         acknowledge: @escaping (@escaping @Sendable () -> Void) -> Void) {
        self.deliver = deliver
        self.acknowledge = acknowledge
    }

    /// Only call on the transport's serial background queue. Commands wait for
    /// capacity and form ordering barriers, including open and close on reconnect.
    public func submit(_ name: String, _ data: String) {
        dispatchPrecondition(condition: .notOnQueue(.main))
        let frame = Frame(name: name, data: data)
        lock.lock()
        defer { lock.unlock() }
        if frame.replaceable {
            for i in pending.indices.reversed() {
                if !pending[i].replaceable { break }
                if pending[i].name == name {
                    pending[i] = frame
                    return
                }
            }
        }
        while pending.count >= Self.capacity { lock.wait() }
        pending.append(frame)
        if !running {
            running = true
            worker.async { self.next() }
        }
    }

    private func next() {
        lock.lock()
        guard !pending.isEmpty else {
            running = false
            lock.unlock()
            return
        }
        let frame = pending.removeFirst()
        lock.signal()
        lock.unlock()
        deliver(frame.name, frame.data)
        acknowledge { self.worker.async { self.next() } }
    }
}
