import PhoneBoxKit
import SwiftUI

typealias Value = PanelValue

extension String {
    var encoded: String { addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? "" }
    func or(_ fallback: String) -> String { isEmpty ? fallback : self }
}

@MainActor final class PanelFeed: ObservableObject {
    @Published private(set) var value = Value.null
    private(set) var receivedAt = Date()
    func set(_ next: Value) {
        if value != next { publish(next) }
    }

    fileprivate func publish(_ next: Value) {
        receivedAt = Date()
        value = next
    }
}

@MainActor final class PanelModel: ObservableObject {
    @Published private(set) var pages: [PanelPage] = []
    @Published private(set) var config = Value.null
    @Published private(set) var connection = "连接中"
    @Published var selected = ""
    private(set) var transitionForward = true
    @Published var paused = false
    @Published private(set) var night = false
    private var awakeUntil = Date.distantPast
    func wake() {
        awakeUntil = Date().addingTimeInterval(60)
        night = false
        touch()
    }
    @Published var notice = ""
    @Published private(set) var discordTarget: (page: String, tab: String, request: UUID)?
    func openDiscord(_ tab: String) {
        guard let page = pages.first(where: { $0.widgets.contains { $0["type"].string == "discord" } }) else {
            show("请先添加 Discord 主组件")
            return
        }
        discordTarget = (page.id, tab, UUID())
        select(page.id)
    }
    func takeDiscordTab(for page: String) -> String? {
        guard let target = discordTarget, target.page == page else { return nil }
        discordTarget = nil
        return target.tab
    }
    private(set) var agentOffset: TimeInterval = 0
    @Published var approvals: [Value] = []
    @Published var submitting = false
    let client: AgentClient
    let computers: [PairedComputer]
    let selectPC: @MainActor (String) -> Void
    let usb: USBLink
    let battery = PhoneBattery()
    let timers = PanelTimers()
    var viewport: CGSize = .zero
    private var stream: AgentStream?
    private var feeds: [String: PanelFeed] = [:]
    private var pending: [String: Task<Void, Never>] = [:]
    private var serviceReads: [String: Task<Value, Never>] = [:]
    private var lastFetch: [String: Date] = [:]
    private var mediaRevision = 0
    private var lastState = Date.distantPast
    private var lastMove = Date()
    private var lastTouch = Date.distantPast
    private var events = PanelEvents()
    private var active = false
    private var generation = 0
    private var route = "Wi-Fi"
    private var replay = true
    private var reconnect = 0
    private var held: (rule: String, page: String)?
    private var lastStamp: Double = 0
    private var lastSample = ""
    private var messageTask: Task<Void, Never>?
    private(set) var history: [String: [Double]] = [:]
    private(set) var version = ""
    var display: Value { config["display"] }
    var home: String {
        let id = config["homePage"].string.or(display["homePage"].string)
        return pages.first(where: { $0.id == id })?.id ?? pages.first?.id ?? ""
    }
    init(
        computer: PairedComputer, others: [PairedComputer], preferred: PairedComputer?, usb: USBLink,
        onSwitch: @escaping @MainActor (String, PairedComputer) -> Void, onSelect: @escaping @MainActor (String) -> Void
    ) {
        self.usb = usb
        self.computers = [computer] + others
        self.selectPC = onSelect
        client = AgentClient(
            computer: computer, others: others, preferred: preferred,
            usbAvailable: { [weak usb] in usb?.hasActiveTransport ?? false }, onSwitch: onSwitch)
        readArticles = UserDefaults.standard.stringArray(forKey: articleKey) ?? []
        if let bytes = UserDefaults.standard.data(forKey: notesKey) {
            notes = (try? JSONDecoder().decode([Note].self, from: bytes)) ?? []
        }
    }

    deinit {
        stream?.invalidate()
        client.invalidate()
        battery.stop()
        usb.stop()
    }

    func feed(_ name: String) -> PanelFeed {
        if let feed = feeds[name] { return feed }
        let feed = PanelFeed()
        feeds[name] = feed
        return feed
    }

    // Multiple cards on a page can share one snapshot. Never combine commands or per-widget reads.
    func serviceSnapshot(_ path: String) async -> Value {
        guard !Task.isCancelled else { return .null }
        if let existing = serviceReads[path] { return await existing.value }
        let token = generation
        let task = Task { [client] () -> Value in
            guard
                let reply = await client.request(
                    method: "GET", pathAndQuery: "/api/" + path, deadline: ProcessInfo.processInfo.systemUptime + 20),
                reply.status == 200, !Task.isCancelled
            else { return .null }
            return await Task.detached { Value.parse(reply.body) }.value
        }
        serviceReads[path] = task
        let response = await task.value
        if token == generation && serviceReads[path] == task { serviceReads[path] = nil }
        return response
    }

    func start() {
        guard !active else { return }
        active = true
        let token = generation
        UIApplication.shared.isIdleTimerDisabled = display["keepAwake"].bool(true)
        usb.start()
        battery.start { [weak self] in self?.reportBattery() }
        client.appResumed()
        stream = AgentStream(client: client, usb: usb) { [weak self] event, data in
            let payload = Value.parse(Data(data.utf8))
            DispatchQueue.main.async { [weak self] in
                guard let self, self.active, self.generation == token else { return }
                switch event {
                case "open":
                    self.reconnect += 1
                    self.route = payload["route"].string == "usb" ? "USB" : "Wi-Fi"
                    self.replay = true
                case "close":
                    self.reconnect += 1
                    self.replay = true
                case "state": self.state(payload)
                case "event": self.handle(self.events.receive(payload))
                case "work", "spectrum": self.feed(event).set(payload)
                default: break
                }
            }
        }
        stream?.start()
        refresh()
    }

    func stop() {
        guard active else { return }
        active = false
        submitting = false
        generation += 1
        for task in pending.values { task.cancel() }
        pending.removeAll()
        for task in serviceReads.values { task.cancel() }
        serviceReads.removeAll()
        stream?.invalidate()
        stream = nil
        battery.stop()
        usb.stop()
        UIApplication.shared.isIdleTimerDisabled = false
    }

    func refresh() {
        lastFetch.removeAll()
        request("config")
        replay = true
        tick()
    }

    func reportBattery() {
        guard active else { return }
        let b = PhoneBattery.snapshot()
        guard let level = b["level"] as? Int, level >= 0 else { return }
        let plugged = b["plugged"] as? Bool == true
        feed("battery").set(.object(["level": .number(Double(level)), "plugged": .flag(plugged)]))
        let path =
            "/api/phone/battery?level=\(level)&plugged=\(plugged)&viewWidth=\(Int(viewport.width))&viewHeight=\(Int(viewport.height))"
        Task { [client] in _ = await client.request(method: "POST", pathAndQuery: path) }
    }

    func touch() { lastTouch = Date() }
    func select(_ id: String, manual: Bool = true, forward: Bool? = nil) {
        guard let nextIndex = pages.firstIndex(where: { $0.id == id }) else { return }
        if let forward {
            transitionForward = forward
        } else if let currentIndex = pages.firstIndex(where: { $0.id == selected }), currentIndex != nextIndex {
            transitionForward = nextIndex > currentIndex
        }
        if manual {
            touch()
            held = nil
        }
        lastMove = Date()
        selected = id
        if active { Task { [weak self] in self?.tick() } }
    }

    func tick() {
        guard active else { return }
        let now = Date()
        if let finished = timers.finish(at: now) {
            wake()
            show(finished)
        }
        let dark = now >= awakeUntil && PanelSchedule.isNight(config["night"], at: now)
        if dark != night { night = dark }
        func due(_ key: String, _ seconds: Double) -> Bool {
            now.timeIntervalSince(lastFetch[key] ?? .distantPast) >= seconds
        }
        let stale = now.timeIntervalSince(lastState)
        if replay || events.hasGap || stale > 3 { request("state") }
        if pages.isEmpty && due("config", 5) || due("config", 60) { request("config") }
        if due("battery", 30) {
            lastFetch["battery"] = now
            reportBattery()
        }
        if stale > 10 && lastState != .distantPast && connection != "离线" { connection = "离线" }
        if stale < 10 && due("approvals", 5) { request("approvals") }
        guard let page = pages.first(where: { $0.id == selected }) else { return }
        let widgets = page.widgets.flatMap { widget in
            widget["type"].string == "stack" ? widget["options"].stackItems : [widget]
        }
        let types = Set(widgets.map { $0["type"].string })
        for (key, interval, kinds) in Self.feeds where !types.isDisjoint(with: kinds) && due(key, interval) {
            request(key)
        }
        // Only the Antigravity summary needs session metadata on a quota-only page.
        if due("work", 6), widgets.contains(where: { widget in
            guard ["quotas", "codexbar"].contains(widget["type"].string),
                widget["options"]["sessionDetails"].bool(true) else { return false }
            let selected = widget["options"]["providers"]
            let filter = selected == .null ? config["codexBar"]["providers"] : selected
            return filter == .null || filter.list.contains { $0.string == "antigravity" }
        }), feed("quotas").value["providers"].list.contains(where: { $0["id"].string == "antigravity" }) {
            request("work")
        }
        if !night && !types.isDisjoint(with: ["media", "lyrics"]) && due("media", 4) { request("media") }
        if !types.isDisjoint(with: ["weather", "forecast", "sun"])
            || widgets.contains(where: {
                $0["type"].string == "clock" && $0["options"]["weather"].bool(true)
            })
        {
            if due("weather", 900) { request("weather") }
        }
        guard !paused, !night, held == nil, approvals.isEmpty, pages.count > 1,
            !UIAccessibility.isVoiceOverRunning else { return }
        let dwell = now.timeIntervalSince(lastMove)
        if display["rotationEnabled"].bool() {
            let ids = display["rotationPages"].list.map(\.string).filter { id in pages.contains { $0.id == id } }
            let order = ids.isEmpty ? pages.map(\.id) : ids
            let delay = max(3, display["rotationSec"].int(15), display["minDwellSec"].int())
            if dwell >= Double(delay), now.timeIntervalSince(lastTouch) >= Double(display["touchGraceSec"].int(15)) {
                select(order[((order.firstIndex(of: selected) ?? -1) + 1) % order.count], manual: false)
            }
        } else {
            let idle = page.raw["idleSec"].int(display["idleReturnSec"].int(90))
            if idle > 0 && selected != home && now.timeIntervalSince(max(lastMove, lastTouch)) >= Double(idle) {
                select(home, manual: false)
            }
        }
    }

    static let feeds: [(String, Double, Set<String>)] = [
        ("quotas", 30, ["clock", "quotas", "codexbar", "quotaring", "ai-usage"]),
        ("work", 6, ["clock", "sessions", "github", "hermes-office", "ai-usage"]),
        ("ai-usage", 2, ["ai-usage"]),
        ("thermal", 2, ["thermal"]),
        ("procs?top=200", 2, ["processes", "topprocs"]),
        ("calendar", 120, ["agenda", "nextup", "calendar"]),
        ("push", 10, ["push", "onair", "meeting-status", "mqtt"]),
    ]

    private func request(_ key: String) {
        guard active, pending[key] == nil else { return }
        lastFetch[key] = Date()
        var path = "/api/" + key
        if key == "state", let cursor = events.cursor { path += "?ev=\(cursor)" }
        let weather = config["weather"]
        let token = generation
        let started = Date()
        let attempt = reconnect
        let revision = mediaRevision
        pending[key] = Task { [weak self, client, path] in
            let reply: AgentReply?
            if key == "weather" {
                reply = await Self.forecast(weather)
            } else {
                reply = await client.request(method: "GET", pathAndQuery: path)
            }
            guard let self, !Task.isCancelled, token == self.generation else { return }
            defer { if token == self.generation { self.pending[key] = nil } }
            guard let reply, (200...299).contains(reply.status) else {
                if key == "state" && self.lastState < started && self.connection != "离线" { self.connection = "离线" }
                if key == "weather" { self.lastFetch[key] = Date().addingTimeInterval(-780) }
                return
            }
            // Large snapshots (especially today's requests) must not interrupt touch handling.
            // Only the polled usage feed has a single writer, so its deep comparison is safe here.
            let previous = key == "ai-usage" ? self.feed(key).value : .null
            let value = await Task.detached(priority: .userInitiated) {
                let parsed = Value.parse(reply.body)
                return parsed == previous ? Value.null : parsed
            }.value
            guard !Task.isCancelled, token == self.generation, value != .null else { return }
            switch key {
            case "ai-usage": self.feed(key).publish(value)
            case "config": self.configure(value)
            case "media":
                if revision == self.mediaRevision && self.lastState <= started {
                    self.feed("media").set(value["media"])
                }
            case "state":
                guard attempt == self.reconnect else { return }
                self.replay = false
                if self.lastState <= started {
                    self.route = reply.route == "usb" ? "USB" : "Wi-Fi"
                    self.state(value)
                }
                self.handle(self.events.state(value, replay: true))
            case "approvals":
                if let now = value["now"].double { self.agentOffset = now / 1000 - Date().timeIntervalSince1970 }
                let items = value["items"].list
                if self.approvals != items { self.approvals = items }
            case "weather":
                if weather == self.config["weather"] { self.feed(key).set(value) }
            default: self.feed(key).set(value)
            }
        }
    }

    nonisolated static func forecast(_ settings: Value) async -> AgentReply? {
        guard let url = PanelPublicFeed.forecastURL(settings),
            let (data, response) = try? await URLSession.shared.data(from: url),
            let http = response as? HTTPURLResponse
        else { return nil }
        return AgentReply(status: http.statusCode, contentType: nil, body: data)
    }

    func configure(_ payload: Value) {
        let next = payload["config"]
        guard case .object = next else { return }
        version = payload["version"].string
        if next["weather"] != config["weather"] {
            feed("weather").set(.null)
            lastFetch["weather"] = nil
        }
        if config != next {
            let wasHome = selected.isEmpty || selected == home
            config = next
            pages = PanelPage.enabled(in: next)
            if wasHome || !pages.contains(where: { $0.id == selected }) { selected = home }
            lastMove = Date()
            if active { Task { [weak self] in self?.tick() } }
        }
        if active { UIApplication.shared.isIdleTimerDisabled = display["keepAwake"].bool(true) }
    }

    private func state(_ value: Value) {
        let ts = value["ts"].double ?? 0
        guard ts >= lastStamp || Date().timeIntervalSince(lastState) > 5 else { return }
        lastStamp = ts
        lastState = Date()
        if connection != route { connection = route }
        if !value["cfgVersion"].string.isEmpty && value["cfgVersion"].string != version { request("config") }
        let pc = value["pc"]
        let sample = pc["runId"].string + ":" + pc["seq"].string.or(value["ts"].string)
        if lastSample != sample {
            lastSample = sample
            for metric in Metric.keys {
                if let x = Metric.value(metric, value) {
                    history[metric] = Array(((history[metric] ?? []) + [x]).suffix(Metric.historyLength))
                }
            }
        }
        feed("state").set(value)
        for key in ["media", "audio", "privacy", "obs"] { feed(key).set(value[key]) }
        feed("mediaAudio").set(value["mediaAudio"] == .null ? value["audio"] : value["mediaAudio"])
        let previous = events.cursor
        handle(events.state(value))
        if let previous, (events.cursor ?? 0) < previous {
            reconnect += 1
            replay = true
        }
    }

    @Published private(set) var readArticles: [String] = []
    private var articleKey: String { "phonebox.articles." + computers[0].id }
    func markRead(_ id: String) {
        readArticles = [id] + Array(readArticles.filter { $0 != id }.prefix(499))
        UserDefaults.standard.set(readArticles, forKey: articleKey)
    }

    private var notesKey: String { "phonebox.notes." + computers[0].id }
    struct Note: Codable, Identifiable {
        let id = UUID()
        let title, text, level: String
        let at: Date
        let transient: Bool
        enum CodingKeys: String, CodingKey { case title, text, level, at, transient }
    }
    @Published private(set) var notes: [Note] = []
    func clearNotes() {
        notes.removeAll()
        UserDefaults.standard.removeObject(forKey: notesKey)
    }
    private func receiveNote(_ data: Value) {
        let note = Note(
            title: data["title"].string, text: data.first("text", "message"), level: data["level"].string, at: Date(),
            transient: data["source"].string == "computer")
        guard !note.title.isEmpty || !note.text.isEmpty else { return }
        let saved = ([note] + notes).filter { !$0.transient }.prefix(30)
        let temporary = ([note] + notes).filter { $0.transient }.prefix(30)
        notes = (Array(saved) + Array(temporary)).sorted { $0.at > $1.at }
        if !note.transient, let bytes = try? JSONEncoder().encode(Array(saved)) {
            UserDefaults.standard.set(bytes, forKey: notesKey)
        }
        show(joined(note.title, note.text))
    }

    private func handle(_ items: [Value]) {
        for item in items {
            let data = item["data"]
            switch item["kind"].string {
            case "approval", "approval-done": request("approvals")
            case "refresh", "reload": refresh()
            case "notify": receiveNote(data)
            case "push": request("push")
            case "goto":
                guard !paused, let index = pages.firstIndex(where: { $0.id == selected }) else { continue }
                let ref = data["page"].string
                let target: Int
                switch data["step"].string {
                case "next": target = index + 1
                case "prev": target = index - 1
                default: target = pages.firstIndex { $0.id == ref || $0.title == ref } ?? (max(0, Int(ref) ?? 0) - 1)
                }
                if pages.indices.contains(target) {
                    if data["hold"].bool() { held = (data["rule"].string, held?.page ?? selected) }
                    select(pages[target].id, manual: false)
                }
            case "back":
                if let held, held.rule == data["rule"].string {
                    self.held = nil
                    select(held.page, manual: false)
                }
            default: break
            }
        }
    }

    func show(_ text: String) {
        messageTask?.cancel()
        notice = text
        messageTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 3_000_000_000)
            if !Task.isCancelled { self?.notice = "" }
        }
    }

    func send(_ path: String, body: Data? = nil, completion: ((Value) -> Void)? = nil) {
        guard active else {
            completion?(.null)
            return
        }
        touch()
        let token = generation
        Task { [weak self, client] in
            let result = await client.request(
                method: "POST", pathAndQuery: "/api/" + path,
                body: body, contentType: body == nil ? nil : "application/json")
            guard let self, self.active, token == self.generation else {
                completion?(.null)
                return
            }
            guard let result else {
                self.show("操作未确认，请检查电脑连接")
                completion?(.null)
                return
            }
            let response = Value.parse(result.body)
            if let error = PanelRuntime.commandError(
                status: result.status, response: response, empty: result.body.isEmpty)
            {
                self.show(error)
                completion?(.null)
                return
            }
            if path.hasPrefix("media/") && !path.hasPrefix("media/volume") {
                self.mediaRevision += 1
                if response["media"] != .null {
                    self.feed("media").set(response["media"])
                } else {
                    self.lastFetch["media"] = nil
                }
            }
            if let path = Self.affectedSnapshot(path) { serviceReads[path] = nil }
            completion?(result.body.isEmpty ? .number(Double(result.status)) : response)
        }
    }

    private static func affectedSnapshot(_ action: String) -> String? {
        if action.hasPrefix("controls/obs/") { return "controls/obs" }
        if action.hasPrefix("controls/spotify/") { return "controls/spotify/state" }
        if action.hasPrefix("controls/command/") { return "controls/state" }
        if action.hasPrefix("discord/") { return "discord" }
        return nil
    }

    func answer(_ item: Value, _ decision: String) {
        guard !submitting, !item["id"].string.isEmpty else { return }
        submitting = true
        send("approvals/" + item["id"].string.encoded + "?decision=" + decision) { [weak self] value in
            self?.submitting = false
            if value != .null { self?.approvals.removeAll { $0["id"] == item["id"] } }
            self?.request("approvals")
        }
    }
}
