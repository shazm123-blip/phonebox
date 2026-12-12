import Combine
import Foundation
import PhoneBoxKit

/// Maintains one live Server-Sent Events connection to the paired agent's `/api/stream` and hands
/// every parsed event (`open`, `close`, `state`, `work`, `spectrum`, `event`) to `deliver`.
///
/// Mirrors Android's `AgentStream.kt` while using `URLSessionDataDelegate` + `PinnedStreamDelegate`
/// (reusing strict SHA-256 certificate pinning with `timeoutIntervalForResource = 0`) and immediately
/// upgrading from Wi-Fi to the USB relay when `USBLink.$isConnected` transitions to `true`.
final class AgentStream {
    private let client: AgentClient
    private let usb: USBLink
    private let deliver: (_ event: String, _ data: String) -> Void

    private let queue = DispatchQueue(label: "net.oxog.phonebox.stream")
    private let delegateQueue: OperationQueue
    private let session: URLSession
    private let delegate: PinnedStreamDelegate

    private var usbCancellable: AnyCancellable?
    private var running = false
    private var invalidated = false
    private var generation = 0

    private var currentTask: URLSessionDataTask?
    private var retryWorkItem: DispatchWorkItem?
    private var attemptEndpoints: [(host: String, port: Int, isUSB: Bool)] = []
    private var endpointIndex = 0
    private var activeEndpoint: (host: String, port: Int, isUSB: Bool)?
    private var opened = false
    private var lastFailedStatus: Int?
    private var consecutiveFailures = 0
    private var parser = SSEParser()

    init(
        client: AgentClient,
        usb: USBLink,
        deliver: @escaping (_ event: String, _ data: String) -> Void
    ) {
        self.client = client
        self.usb = usb
        self.deliver = PanelStreamDelivery(deliver: deliver).submit

        let opQueue = OperationQueue()
        opQueue.maxConcurrentOperationCount = 1
        opQueue.underlyingQueue = queue
        self.delegateQueue = opQueue

        let (streamSession, streamDelegate) = PinnedStreamDelegate.makeStreamSession(
            pin: client.computerPin,
            delegateQueue: opQueue,
            requestTimeout: 15
        )
        self.session = streamSession
        self.delegate = streamDelegate

        streamDelegate.onResponse = { [weak self] task, response in
            self?.handleResponse(task: task, response: response) ?? .cancel
        }
        streamDelegate.onData = { [weak self] task, data in
            self?.handleData(task: task, data: data)
        }
        streamDelegate.onComplete = { [weak self] task, error in
            self?.handleComplete(task: task, error: error)
        }
    }

    func start() {
        queue.async { [weak self] in
            guard let self, !self.invalidated, !self.running else { return }
            self.running = true
            self.generation &+= 1
            self.consecutiveFailures = 0
            self.observeUSB()
            self.beginAttempt(gen: self.generation)
        }
    }

    /// Stops any active stream and immediately starts a fresh connection (used after panel reload
    /// so the newly loaded page receives an immediate `open` and initial `state` frame).
    func restart() {
        queue.async { [weak self] in
            guard let self, !self.invalidated else { return }
            self.cancelActiveLocked(emitClose: false)
            self.running = true
            self.generation &+= 1
            self.consecutiveFailures = 0
            self.observeUSB()
            self.beginAttempt(gen: self.generation)
        }
    }

    func stop() {
        queue.async { [weak self] in
            guard let self, self.running else { return }
            self.running = false
            self.generation &+= 1
            self.usbCancellable?.cancel()
            self.usbCancellable = nil
            self.cancelActiveLocked(emitClose: true)
        }
    }

    func invalidate() {
        // The coordinator releases its last reference immediately after invalidate().
        queue.async { [self] in
            guard !self.invalidated else { return }
            self.invalidated = true
            self.running = false
            self.generation &+= 1
            self.usbCancellable?.cancel()
            self.usbCancellable = nil
            self.cancelActiveLocked(emitClose: false)
            self.delegate.onResponse = nil
            self.delegate.onData = nil
            self.delegate.onComplete = nil
            self.session.invalidateAndCancel()
        }
    }

    // MARK: - Connection lifecycle (serial `queue` only)

    private func observeUSB() {
        guard usbCancellable == nil else { return }
        usbCancellable = usb.$isConnected
            .removeDuplicates()
            .receive(on: queue)
            .sink { [weak self] connected in
                guard let self, self.running, connected else { return }
                // If we are currently streaming over Wi-Fi (or waiting to retry), immediately pivot to USB.
                if let active = self.activeEndpoint, !active.isUSB {
                    self.cancelActiveLocked(emitClose: true)
                    self.generation &+= 1
                    self.beginAttempt(gen: self.generation)
                } else if self.currentTask == nil, self.retryWorkItem != nil {
                    self.retryWorkItem?.cancel()
                    self.retryWorkItem = nil
                    self.beginAttempt(gen: self.generation)
                }
            }
    }

    private func cancelActiveLocked(emitClose: Bool) {
        retryWorkItem?.cancel()
        retryWorkItem = nil
        let wasOpen = opened
        opened = false
        activeEndpoint = nil
        parser.reset()
        let task = currentTask
        currentTask = nil
        task?.cancel()
        if emitClose && wasOpen {
            deliver("close", "{}")
        }
    }

    private func beginAttempt(gen: Int) {
        guard running, !invalidated, gen == generation else { return }
        attemptEndpoints = client.currentEndpoints()
        endpointIndex = 0
        lastFailedStatus = nil
        connectNextEndpoint(gen: gen)
    }

    private func connectNextEndpoint(gen: Int) {
        guard running, !invalidated, gen == generation else { return }
        guard endpointIndex < attemptEndpoints.count else {
            // Every endpoint in this round failed before opening.
            client.noteStreamFailed()
            let delay = SSEBackoff.retryDelaySeconds(
                opened: false,
                failedStatus: lastFailedStatus,
                consecutiveFailures: consecutiveFailures
            )
            consecutiveFailures += 1
            scheduleRetry(gen: gen, delay: delay)
            return
        }

        let endpoint = attemptEndpoints[endpointIndex]
        endpointIndex += 1
        guard var request = client.makeRequest(
            method: "GET",
            host: endpoint.host,
            port: endpoint.port,
            pathAndQuery: "/api/stream",
            timeout: 15
        ) else {
            connectNextEndpoint(gen: gen)
            return
        }
        request.setValue("text/event-stream", forHTTPHeaderField: "Accept")
        request.setValue("no-cache", forHTTPHeaderField: "Cache-Control")

        opened = false
        activeEndpoint = endpoint
        parser.reset()

        let task = session.dataTask(with: request)
        currentTask = task
        task.resume()
    }

    private func handleResponse(task: URLSessionDataTask, response: HTTPURLResponse) -> URLSession.ResponseDisposition {
        guard running, !invalidated, task === currentTask else { return .cancel }
        if response.statusCode != 200 {
            lastFailedStatus = response.statusCode
            return .cancel
        }
        opened = true
        consecutiveFailures = 0
        let route = (activeEndpoint?.isUSB == true) ? "usb" : "wifi"
        client.noteStreamAnswered(host: activeEndpoint?.host)
        deliver("open", "{\"route\":\"\(route)\"}")
        return .allow
    }

    private func handleData(task: URLSessionDataTask, data: Data) {
        guard running, !invalidated, task === currentTask, opened else { return }
        let events = parser.feed(data)
        guard !events.isEmpty else { return }
        let host = activeEndpoint?.host
        for ev in events {
            guard running, !invalidated, task === currentTask else { return }
            if ev.event == "state" {
                client.noteStreamAnswered(host: host)
            }
            deliver(ev.event, ev.data)
        }
    }

    private func handleComplete(task: URLSessionTask, error: Error?) {
        guard running, !invalidated, task === currentTask else { return }
        let gen = generation
        let wasOpen = opened
        opened = false
        activeEndpoint = nil
        currentTask = nil
        parser.reset()

        if wasOpen {
            deliver("close", "{}")
            consecutiveFailures = 0
            let delay = SSEBackoff.retryDelaySeconds(opened: true, failedStatus: nil, consecutiveFailures: 0)
            scheduleRetry(gen: gen, delay: delay)
        } else {
            // Try the next endpoint in this attempt before backing off.
            connectNextEndpoint(gen: gen)
        }
    }

    private func scheduleRetry(gen: Int, delay: TimeInterval) {
        retryWorkItem?.cancel()
        let item = DispatchWorkItem { [weak self] in
            guard let self, self.running, !self.invalidated, self.generation == gen else { return }
            self.retryWorkItem = nil
            self.beginAttempt(gen: gen)
        }
        retryWorkItem = item
        queue.asyncAfter(deadline: .now() + delay, execute: item)
    }
}
