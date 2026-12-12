import AVFoundation
import PhoneBoxKit
import Speech
import SwiftUI

@MainActor final class VoiceInput: ObservableObject {
    @Published var listening = false
    @Published var requesting = false
    @Published var speech = ""
    @Published var issue = ""
    private var recognition: SFSpeechRecognitionTask?
    private var recognizer: SFSpeechRecognizer?
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var engine: AVAudioEngine?
    private let speaker = AVSpeechSynthesizer()
    private var generation = 0
    private var timer: Task<Void, Never>?
    private var sessionActive = false

    func begin(_ options: Value) {
        stop()
        let token = generation
        requesting = true
        issue = ""
        SFSpeechRecognizer.requestAuthorization { [weak self] result in
            Task { @MainActor in
                guard let self, self.generation == token else { return }
                guard result == .authorized else {
                    self.fail("未授权语音识别，可使用文字输入")
                    return
                }
                let permission: Bool = await withCheckedContinuation { continuation in
                    if #available(iOS 17.0, *) {
                        AVAudioApplication.requestRecordPermission { continuation.resume(returning: $0) }
                    } else {
                        AVAudioSession.sharedInstance().requestRecordPermission { continuation.resume(returning: $0) }
                    }
                }
                guard self.generation == token else { return }
                guard permission else {
                    self.fail("未授权麦克风，可使用文字输入")
                    return
                }
                self.start(options, token: token)
            }
        }
    }
    private func start(_ o: Value, token: Int) {
        let lang = o["language"].string.or(Locale.current.identifier)
        guard let recognizer = SFSpeechRecognizer(locale: Locale(identifier: lang)), recognizer.isAvailable else {
            fail("当前语言的语音识别不可用")
            return
        }
        guard !o["offline"].bool() || recognizer.supportsOnDeviceRecognition else {
            fail("此设备不支持当前语言的离线识别")
            return
        }
        let audio = AVAudioSession.sharedInstance()
        do {
            try audio.setCategory(.record, mode: .measurement, options: [])
            try audio.setActive(true)
            sessionActive = true
            let engine = AVAudioEngine()
            let node = engine.inputNode
            let format = node.outputFormat(forBus: 0)
            guard format.sampleRate > 0, format.channelCount > 0 else {
                fail("麦克风不可用")
                return
            }
            let request = SFSpeechAudioBufferRecognitionRequest()
            request.shouldReportPartialResults = true
            request.requiresOnDeviceRecognition = o["offline"].bool()
            self.request = request
            self.engine = engine
            self.recognizer = recognizer
            node.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in request.append(buffer) }
            engine.prepare()
            try engine.start()
            requesting = false
            listening = true
            speech = ""
            recognition = recognizer.recognitionTask(with: request) { [weak self] result, error in
                let text = result?.bestTranscription.formattedString
                let finished = result?.isFinal == true || error != nil
                Task { @MainActor in
                    guard let self, self.generation == token else { return }
                    if let text { self.speech = text }
                    if finished {
                        self.stop()
                        if self.speech.isEmpty { self.issue = "没有识别到语音" }
                    }
                }
            }
            timer = Task { [weak self] in
                try? await Task.sleep(nanoseconds: 45_000_000_000)
                if !Task.isCancelled, self?.generation == token { self?.stop() }
            }
        } catch { fail("无法开始录音，请检查音频输入") }
    }
    private func fail(_ text: String) {
        stop()
        issue = text
    }
    func stop() {
        generation += 1
        timer?.cancel()
        timer = nil
        engine?.stop()
        engine?.inputNode.removeTap(onBus: 0)
        request?.endAudio()
        recognition?.cancel()
        engine = nil
        request = nil
        recognition = nil
        recognizer = nil
        if sessionActive {
            let session = AVAudioSession.sharedInstance()
            try? session.setActive(false, options: .notifyOthersOnDeactivation)
            try? session.setCategory(.ambient)
            sessionActive = false
        }
        speaker.stopSpeaking(at: .immediate)
        requesting = false
        listening = false
    }
    func speak(_ text: String, language: String) {
        stop()
        let utterance = AVSpeechUtterance(string: text)
        if !language.isEmpty { utterance.voice = AVSpeechSynthesisVoice(language: language) }
        speaker.speak(utterance)
    }
}

struct HomeAssistantVoice: View {
    let options: Value
    let widget: String
    let active: Bool
    let model: PanelModel
    @StateObject private var voice = VoiceInput()
    @Environment(\.scenePhase) private var phase
    @State private var draft = ""
    @State private var reply = ""
    @State private var busy = false
    @State private var requestID = UUID()
    var body: some View {
        ServicePage(options["title"].string.or("Home Assistant"), "waveform") {
            HStack {
                Button {
                    if voice.listening { voice.stop() } else { voice.begin(options) }
                } label: {
                    Image(systemName: voice.listening ? "stop.fill" : "mic.fill").frame(width: 32, height: 32)
                }
                .tint(voice.listening ? .red : .accentColor).accessibilityLabel(voice.listening ? "停止录音" : "语音输入")
                .disabled(voice.requesting || busy || !active)
                TextField("说话或输入指令", text: $draft).textFieldStyle(.roundedBorder).disabled(voice.listening)
                Button("发送") { submit() }.disabled(
                    busy || voice.listening || voice.requesting
                        || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !active)
            }
            if !voice.issue.isEmpty { Text(voice.issue).font(.caption).foregroundColor(.orange) }
            if busy { ProgressView() }
            if !reply.isEmpty { Text(reply) }
        }.onChange(of: voice.speech) { if !$0.isEmpty { draft = $0 } }
            .onChange(of: active) { if !$0 { cancel() } }
            .onChange(of: phase) { if $0 == .background { cancel() } }
            .onDisappear { cancel() }
    }
    private func cancel() {
        requestID = UUID()
        busy = false
        voice.stop()
    }
    private func submit() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let body = try? JSONSerialization.data(withJSONObject: ["text": text]) else { return }
        voice.stop()
        busy = true
        reply = ""
        let id = UUID()
        requestID = id
        model.send("conversation/process?widget=" + widget, body: body) { value in
            guard id == requestID else { return }
            busy = false
            let answer = value["reply"].string
            reply = answer.or(value.serviceError.or("没有收到答复"))
            if !answer.isEmpty {
                if draft == text { draft = "" }
                if options["tts"].bool() { voice.speak(answer, language: options["language"].string) }
            }
        }
    }
}
