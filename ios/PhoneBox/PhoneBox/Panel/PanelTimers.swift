import AudioToolbox
import PhoneBoxKit
import SwiftUI

/// Timers belong to the computer session so switching pages never resets a running timer.
@MainActor final class PanelTimers: ObservableObject {
    struct Entry {
        var label = ""
        var started: Date?
        var length: TimeInterval = 0
        var elapsed: TimeInterval = 0
        var focus = false
        func used(at now: Date) -> Double { elapsed + (started.map { max(0, now.timeIntervalSince($0)) } ?? 0) }
    }
    @Published var entries: [String: Entry] = [:]
    @Published var sessions: [Date] = []
    func finish(at now: Date) -> String? {
        var names: [String] = []
        for (id, item) in entries where item.started != nil && item.length > 0 && item.used(at: now) >= item.length {
            entries[id] = nil
            if item.focus { sessions.append(now) }
            names.append(item.label)
        }
        guard !names.isEmpty else { return nil }
        AudioServicesPlaySystemSound(1005)
        return names.joined(separator: " · ") + " 已到时间"
    }
}

struct TimeTool: View {
    let type: String
    let options: Value
    let key: String
    @ObservedObject var timers: PanelTimers
    @State private var minutes = 5
    @State private var alarm = Date().addingTimeInterval(3600)
    private var presets: [Int] {
        let values = options["presets"].list.map { $0.int() }.filter { (1...1440).contains($0) }
        return values.isEmpty ? [1, 3, 5, 10, 15, 25] : values
    }
    private var title: String {
        options.first("title", "label").or(
            ["timer": "计时器", "stopwatch": "秒表", "meeting-timer": "会议计时", "pomodoro": "专注", "alarm": "面板闹钟"][type] ?? "")
    }
    private func duration() -> Double {
        switch type {
        case "timer": return Double(minutes) * 60
        case "pomodoro": return min(1440, max(1, options["focus"].double ?? 25)) * 60
        case "alarm":
            let components = Calendar.current.dateComponents([.hour, .minute], from: alarm)
            return Calendar.current.nextDate(after: Date(), matching: components, matchingPolicy: .nextTime)?
                .timeIntervalSinceNow ?? 0
        default: return 0
        }
    }
    var body: some View {
        let entry = timers.entries[key]
        if type == "focushistory" {
            VStack {
                CardHeading("本次专注", "timer")
                Text("\(timers.sessions.count) 次").font(.title.bold())
                ScrollView {
                    ForEach(timers.sessions.indices, id: \.self) { i in Text(timers.sessions[i], style: .time) }
                }
            }
        } else {
            VStack(spacing: 4) {
                CardHeading(title, "timer")
                if type == "alarm" && entry == nil {
                    DatePicker("提醒", selection: $alarm, displayedComponents: .hourAndMinute).labelsHidden()
                    Text("仅在面板前台运行时提醒").font(.caption).foregroundStyle(.secondary)
                } else {
                    TimelineView(.periodic(from: .now, by: 1)) { clock in
                        let used = entry?.used(at: clock.date) ?? 0
                        let length = entry?.length ?? duration()
                        let value = Int(min(999999, max(0, length == 0 ? used : ceil(length - used))))
                        Text(String(format: "%02d:%02d", value / 60, value % 60)).font(
                            .system(size: 58, weight: .medium, design: .rounded)
                        )
                        .monospacedDigit().minimumScaleFactor(0.3).lineLimit(1)
                    }
                }
                HStack {
                    if type == "timer" && entry == nil {
                        Picker("分钟", selection: $minutes) {
                            ForEach(presets, id: \.self) { Text("\($0) 分钟").tag($0) }
                        }.pickerStyle(.menu).onAppear { if !presets.contains(minutes) { minutes = presets[0] } }
                    }
                    if type != "alarm" || entry == nil {
                        Button(entry?.started == nil ? "开始" : "暂停") {
                            var next =
                                entry ?? PanelTimers.Entry(label: title, length: duration(), focus: type == "pomodoro")
                            if next.started != nil {
                                next.elapsed = next.used(at: Date())
                                next.started = nil
                            } else {
                                next.started = Date()
                            }
                            timers.entries[key] = next
                        }
                    }
                    if entry != nil { Button("重置") { timers.entries[key] = nil } }
                }.buttonStyle(.bordered)
            }
        }
    }
}
