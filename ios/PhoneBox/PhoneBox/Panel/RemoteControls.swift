import AVFoundation
import PhoneBoxKit
import SwiftUI

/// A hold is valid only on the visible page. Releasing while the lease request is
/// in flight must also release a late microphone lease.
struct HoldControl: View {
    let model: PanelModel
    let id: String
    let label: String
    let power: Bool
    @Environment(\.scenePhase) private var phase
    @Environment(\.dinggaoStage) private var stage
    @GestureState private var down = false
    @State private var pttActive = false
    @State private var confirmPower = false
    @State private var hold: Task<Void, Never>?
    @State private var token = UUID()

    private var active: Bool { down || pttActive }

    var body: some View {
        let tint = power ? stage.danger : stage.focalAccent
        VStack(spacing: 4) {
            Text(active ? (power ? "继续按住…" : "松开或轻点结束") : label)
                .font(.headline)
                .foregroundColor(stage.inkPrimary)
            if power {
                Text("长按两秒确认")
                    .font(.caption)
                    .foregroundColor(stage.inkSecondary)
            }
        }
        .frame(maxWidth: .infinity, minHeight: 52)
        .padding(.vertical, 6)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(tint.opacity(active ? 0.34 : 0.14))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(tint.opacity(active ? 0.55 : 0.28), lineWidth: 0.9)
        )
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 0).updating($down) { value, state, _ in
                state = abs(value.translation.width) < 32 && abs(value.translation.height) < 32
            }
        )
        .reservesPanelDrag()
        .onChange(of: down) { pressed in
            if !pressed {
                if !pttActive { cancel() }
            } else {
                begin(fromGesture: true)
            }
        }
        .onChange(of: phase) { _ in cancel() }
        .onDisappear { cancel() }
        .accessibilityElement(children: .ignore)
        .accessibilityAddTraits(.isButton)
        .accessibilityLabel(label)
        .accessibilityValue(active ? (power ? "准备执行" : "通话中") : "待命")
        .accessibilityHint(power ? "双击打开电源操作确认对话框" : "双击开始或结束按住说话")
        .accessibilityAction {
            if power {
                confirmPower = true
            } else if pttActive {
                cancel()
            } else {
                pttActive = true
                begin(fromGesture: false)
            }
        }
        .confirmationDialog("确认执行「\(label)」？", isPresented: $confirmPower, titleVisibility: .visible) {
            Button(label, role: .destructive) { executePowerNow() }
            Button("取消", role: .cancel) {}
        } message: {
            Text("此操作将立即向已配对电脑发送电源指令。")
        }
    }

    private func cancel() {
        pttActive = false
        hold?.cancel()
        hold = nil
        token = UUID()
    }

    private func executePowerNow() {
        let key = id.encoded
        Task { [client = model.client] in
            let reply = await client.request(method: "POST", pathAndQuery: "/api/controls/command/power-arm?op=begin&id=" + key)
            let lease = reply.map { Value.parse($0.body)["lease"].string.encoded } ?? ""
            guard !lease.isEmpty else {
                await MainActor.run { model.show("电脑未允许此操作") }
                return
            }
            await MainActor.run {
                model.send("controls/command/power?id=" + key + "&lease=" + lease)
            }
        }
    }

    private func begin(fromGesture: Bool) {
        hold?.cancel()
        hold = nil
        token = UUID()
        let attempt = token
        let key = id.encoded
        let base = "/api/controls/command/"
        hold = Task { [client = model.client] in
            guard !Task.isCancelled else { return }
            let kind = power ? "power-arm" : "ptt"
            let reply = await client.request(method: "POST", pathAndQuery: base + kind + "?op=begin&id=" + key)
            let lease = reply.map { Value.parse($0.body)["lease"].string.encoded } ?? ""
            guard !lease.isEmpty else {
                if !Task.isCancelled {
                    await MainActor.run {
                        pttActive = false
                        model.show("电脑未允许此操作")
                    }
                }
                return
            }
            if power {
                try? await Task.sleep(nanoseconds: 2_000_000_000)
                guard !Task.isCancelled, attempt == token, down, phase == .active else { return }
                model.send("controls/command/power?id=" + key + "&lease=" + lease)
            } else {
                while !Task.isCancelled && (fromGesture ? down : pttActive) && phase == .active {
                    try? await Task.sleep(nanoseconds: 900_000_000)
                    guard !Task.isCancelled, attempt == token, (fromGesture ? down : pttActive) else { break }
                    let renewed = await client.request(
                        method: "POST", pathAndQuery: base + "ptt?op=renew&lease=" + lease)
                    guard let renewed, renewed.status == 200, Value.parse(renewed.body)["ok"].bool() else {
                        if !Task.isCancelled {
                            await MainActor.run {
                                pttActive = false
                                model.show("麦克风控制已中断")
                            }
                        }
                        break
                    }
                }
                Task { _ = await client.request(method: "POST", pathAndQuery: base + "ptt?op=end&lease=" + lease) }
            }
        }
    }
}

/// Listen only after a tap, through the same certificate pin and device identity as /state.
@MainActor final class PanelAudio: ObservableObject {
    @Published private(set) var playing = false
    private var session: URLSession?
    private var engine = AVAudioEngine()
    private var player = AVAudioPlayerNode()
    private var format: AVAudioFormat?
    private var buffered = 0
    private var generation = 0

    func stop() {
        generation += 1
        session?.invalidateAndCancel()
        session = nil
        player.stop()
        engine.stop()
        buffered = 0
        playing = false
    }

    func start(model: PanelModel, widget: String) {
        let client = model.client
        guard !playing, let endpoint = client.currentEndpoints().first,
            let request = client.makeRequest(
                method: "GET", host: endpoint.host, port: endpoint.port,
                pathAndQuery: "/api/controls/listen?widget=" + widget.encoded, timeout: 15)
        else { return }
        let queue = OperationQueue()
        queue.maxConcurrentOperationCount = 1
        let (session, delegate) = PinnedStreamDelegate.makeStreamSession(pin: client.computerPin, delegateQueue: queue)
        self.session = session
        playing = true
        let token = generation
        var bytes = Data()
        delegate.onResponse = { _, response in response.statusCode == 200 ? .allow : .cancel }
        delegate.onData = { [weak self] task, data in
            bytes.append(data)
            guard bytes.count < 1_000_000 else {
                task.cancel()
                return
            }
            while let end = bytes.firstIndex(of: 10) {
                let packet = Value.parse(bytes.prefix(upTo: end))
                bytes.removeSubrange(...end)
                Task { @MainActor [weak self] in
                    guard let self, self.generation == token else { return }
                    self.enqueue(packet, token: token)
                }
            }
        }
        delegate.onComplete = { [weak self, weak model] _, _ in
            Task { @MainActor in
                guard let self, self.generation == token else { return }
                self.stop()
                model?.show("电脑音频流已关闭")
            }
        }
        session.dataTask(with: request).resume()
    }

    private func enqueue(_ packet: Value, token: Int) {
        let bits = packet["bits"].int()
        let channels = packet["channels"].int()
        let rate = packet["rate"].int()
        guard buffered < 10, (1...2).contains(channels), (8000...192000).contains(rate),
            bits == 16 || bits == 32, let raw = Data(base64Encoded: packet["data"].string),
            !raw.isEmpty, raw.count % (bits / 8 * channels) == 0
        else { return }
        let frames = AVAudioFrameCount(raw.count / (bits / 8 * channels))
        if format == nil {
            guard
                let f = AVAudioFormat(
                    standardFormatWithSampleRate: Double(rate), channels: AVAudioChannelCount(channels))
            else { return }
            engine.attach(player)
            engine.connect(player, to: engine.mainMixerNode, format: f)
            format = f
        }
        guard let format, format.channelCount == channels, format.sampleRate == Double(rate),
            let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames),
            let output = buffer.floatChannelData
        else { return }
        if !engine.isRunning {
            do {
                try engine.start()
                player.play()
            } catch {
                stop()
                return
            }
        }
        buffer.frameLength = frames
        let floating = packet["encoding"].string == "IeeeFloat"
        raw.withUnsafeBytes { pointer in
            for i in 0..<(Int(frames) * channels) {
                let x: Float
                if bits == 16 {
                    x = Float(pointer.loadUnaligned(fromByteOffset: i * 2, as: Int16.self)) / 32768
                } else {
                    let value = pointer.loadUnaligned(fromByteOffset: i * 4, as: UInt32.self)
                    x = floating ? Float(bitPattern: value) : Float(Int32(bitPattern: value)) / 2_147_483_648
                }
                output[i % channels][i / channels] = x.isFinite ? min(1, max(-1, x)) : 0
            }
        }
        buffered += 1
        player.scheduleBuffer(buffer) { [weak self] in
            Task { @MainActor in if let self, self.generation == token { self.buffered -= 1 } }
        }
    }
}

struct ListenCard: View {
    let model: PanelModel
    let widget: String
    @StateObject private var audio = PanelAudio()
    @Environment(\.scenePhase) private var phase
    var body: some View {
        Button(audio.playing ? "停止播放" : "播放电脑音频") {
            if audio.playing { audio.stop() } else { audio.start(model: model, widget: widget) }
        }.buttonStyle(.borderedProminent)
            .onDisappear { audio.stop() }
            .onChange(of: phase) { if $0 != .active { audio.stop() } }
    }
}
