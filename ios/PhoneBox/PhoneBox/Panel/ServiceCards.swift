import PhoneBoxKit
import SwiftUI

struct TextCommandCard: View {
    let widget: String
    let model: PanelModel
    let options: Value
    let active: Bool
    @StateObject private var voice = VoiceInput()
    @Environment(\.scenePhase) private var phase
    @State private var message = ""
    @State private var busy = false
    @State private var held = Set<String>()
    private let mods = ["ctrl", "alt", "shift"]
    private let keys = ["esc", "tab", "backspace", "left", "up", "down", "right", "enter"]
    private let names = ["Esc", "Tab", "⌫", "←", "↑", "↓", "→", "⏎"]
    var body: some View {
        ServicePage("输入到电脑", "keyboard") {
            HStack {
                Button {
                    if voice.listening { voice.stop() } else { voice.begin(options) }
                } label: {
                    Image(systemName: voice.listening ? "stop.fill" : "mic.fill")
                }.accessibilityLabel(voice.listening ? "停止录音" : "语音输入")
                TextField("输入或听写", text: $message).textFieldStyle(.roundedBorder).disabled(voice.listening)
                Button(options["enter"].bool() ? "发送并回车" : "发送") {
                    send("text=" + message.encoded, original: message)
                }.disabled(voice.listening || message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            if !voice.issue.isEmpty { Text(voice.issue).font(.caption).foregroundColor(.orange) }
            if options["keys"].bool() {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 58))]) {
                    ForEach(mods, id: \.self) { mod in
                        Button(mod.capitalized) {
                            if held.contains(mod) { held.remove(mod) } else { held.insert(mod) }
                        }.tint(held.contains(mod) ? .accentColor : .secondary)
                    }
                    ForEach(keys.indices, id: \.self) { i in
                        Button(names[i]) {
                            let combo = mods.filter(held.contains).joined(separator: ",")
                            held.removeAll()
                            send("key=" + keys[i] + (combo.isEmpty ? "" : "&mods=" + combo.encoded))
                        }.accessibilityLabel(keys[i])
                    }
                }.disabled(voice.listening)
            }
        }.disabled(!active || busy || voice.requesting)
            .onChange(of: voice.speech) { if !$0.isEmpty { message = $0 } }
            .onChange(of: active) { if !$0 { cancel() } }
            .onChange(of: phase) { if $0 == .background { cancel() } }
            .onDisappear { cancel() }
    }
    private func cancel() {
        voice.stop()
        held.removeAll()
        busy = false
    }
    private func send(_ query: String, original: String? = nil) {
        guard active, !busy else { return }
        busy = true
        model.send("dictate?widget=" + widget + "&" + query) { result in
            busy = false
            if result["ok"].bool(), let original, original == message { message = "" }
        }
    }
}

struct NativePet: View {
    @ObservedObject var state: PanelFeed
    @ObservedObject var work: PanelFeed
    let options: Value
    @State private var tapped = false
    var body: some View {
        let busy = (state.value["pc"]["cpu"].double ?? 0) > (options["cpuHigh"].double ?? 85)
        let waiting = work.value["sessions"].list.contains { $0["status"].string == "waiting" }
        let playing = state.value["media"]["playing"].bool()
        VStack {
            ZStack {
                Capsule().fill(Color(panelHex: options["color"].string, fallback: .mint))
                HStack(spacing: 15) {
                    ForEach(0..<2, id: \.self) { _ in
                        Capsule().fill(Color.black.opacity(0.8)).frame(width: 9, height: tapped ? 4 : 16)
                    }
                }
                Image(systemName: waiting ? "exclamationmark.circle.fill" : playing ? "music.note" : "heart.fill")
                    .foregroundColor(busy ? .orange : .white).offset(y: 22)
            }.aspectRatio(1.32, contentMode: .fit)
            if options["caption"].bool(true) {
                Text(waiting ? "等待确认" : busy ? "电脑忙碌" : playing ? "正在听歌" : "休息中").font(.caption)
            }
        }.onTapGesture { tapped.toggle() }
    }
}
