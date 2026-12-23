import Combine
import PhoneBoxKit
import SwiftUI

struct PanelWidget: View {
    let widget: Value
    let pageID: String
    @ObservedObject var model: PanelModel
    var depth = 0
    var type: String { widget["type"].string }
    var options: Value { widget["options"] }
    var path: String { "widget/" + pageID.encoded + "/" + widget["id"].string.encoded }
    var localKey: String { "panel." + model.computers[0].id + "." + path }

    @ViewBuilder var body: some View {
        switch type {
        case "clock", "analog", "wordclock", "worldclock": ClockCard(model: model, options: options, type: type)
        case "weather", "forecast", "sun":
            WeatherCard(feed: model.feed("weather"), settings: model.config["weather"], type: type, options: options)
        case "media":
            if options["source"].string == "phone" {
                CardEmpty("iOS 无法读取其他应用的全局播放会话", "music.note")
            } else {
                MediaCard(model: model, feed: model.feed("media"), options: options)
            }
        case "volume": VolumeBar(model: model, feed: model.feed("audio"))
        case "stat", "gauge", "chart", "gpu", "meters":
            MetricCard(model: model, type: type, options: options, feed: model.feed("state"))
        case "processes", "topprocs":
            ProcessCard(feed: model.feed("procs?top=200"), model: model, allowKill: options["allowKill"].bool(true))
        case "hermes-office": HermesOffice(feed: model.feed("work"), options: options)
        case "sessions", "github":
            WorkCard(type: type, feed: model.feed("work"), model: model, options: options)
        case "quotas", "quotaring", "codexbar":
            QuotaCard(
                feed: model.feed("quotas"), work: model.feed("work"), options: options, defaults: model.config["codexBar"],
                single: type == "quotaring")
        case "ai-usage":
            AIUsageCard(
                feed: model.feed("ai-usage"), work: model.feed("work"), quotas: model.feed("quotas"),
                model: model, options: options)
        case "thermal":
            ThermalCard(feed: model.feed("thermal"), model: model, options: options)
        case "battery", "chargecare": BatteryLabel(feed: model.feed("battery")).font(.title)
        case "shortcuts", "button":
            ShortcutCard(model: model, options: options, single: type == "button", feed: model.feed("state"))
        case "timer", "pomodoro", "stopwatch", "meeting-timer", "alarm", "focushistory":
            TimeTool(type: type, options: options, key: localKey, timers: model.timers)
        case "prayer-times":
            TimelineView(.periodic(from: .now, by: 60)) { clock in
                let rows = PanelSchedule.prayers(at: clock.date, options: options, weather: model.config["weather"])
                if rows.isEmpty {
                    CardEmpty("当前地点无法计算时间", "location")
                } else {
                    ScrollView {
                        ForEach(rows.indices, id: \.self) { i in
                            InfoRow(rows[i].0, value: rows[i].1.formatted(date: .omitted, time: .shortened)).padding(
                                .vertical, 4)
                        }
                    }
                }
            }
        case "stack": stack
        case "pagebuttons", "pcswitch": destinations
        case "trackpad":
            if options["control"].bool() { TrackpadCard(model: model) } else { CardEmpty("请在电脑上启用触控板控制", "lock") }
        case "note", "checklist", "counter", "water-intake", "label", "quote", "countdown", "progress", "breathe",
            "calendar", "nextup", "agenda", "moon":
            PersonalCard(
                type: type, options: options, path: path, storageKey: localKey, model: model,
                calendar: model.feed("calendar"))
        case "air", "exchange", "crypto", "hackernews":
            PublicFeedCard(
                type: type, options: options, weather: model.config["weather"],
                visible: model.selected == pageID)
        case "dictate", "ha-voice":
            if options["control"].bool() {
                let key = (pageID + "/" + widget["id"].string).encoded
                if type == "ha-voice" {
                    HomeAssistantVoice(
                        options: options, widget: key, active: model.selected == pageID && !model.night,
                        model: model)
                } else {
                    TextCommandCard(
                        widget: key, model: model, options: options, active: model.selected == pageID && !model.night)
                }
            } else {
                CardEmpty("请在电脑上启用控制", "lock")
            }
        case "pet": NativePet(state: model.feed("state"), work: model.feed("work"), options: options)
        case "phoneapps": CardEmpty("iOS 不允许读取已安装的应用列表", "app")
        case "html", "hadash", "image": external
        case "inbox":
            ServicePage("通知", "tray") {
                if model.notes.isEmpty {
                    CardEmpty("暂无通知", "tray")
                } else {
                    Button("清空本机记录", role: .destructive) { model.clearNotes() }
                    ForEach(model.notes) { note in
                        DetailLine(
                            note.title.or(note.text), joined(note.title.isEmpty ? "" : note.text, note.at.formatted())
                        )
                        .foregroundColor(note.level == "err" ? .red : .primary)
                    }
                }
            }
        case "spectrum":
            AudioSpectrum(
                model: model, feed: model.feed("spectrum"), media: model.feed("media"), options: options,
                visible: model.selected == pageID && !model.night)
        case "rules", "onair", "meeting-status", "push":
            LiveCard(
                type: type, options: options, model: model,
                feed: model.feed(type == "push" ? "push" : "state"))
        default:
            IntegrationCard(
                type: type, options: options, path: path, pageID: pageID, widgetID: widget["id"].string, model: model)
        }
    }

    @ViewBuilder private var stack: some View {
        if depth < 3 {
            NativeStack(widget: widget, pageID: pageID, model: model, depth: depth)
        } else {
            CardEmpty("无法嵌套更多卡片")
        }
    }
    private var destinations: some View {
        ScrollView {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 96))]) {
                if type == "pagebuttons" {
                    let ids = options["ids"].names
                    let targets = ids.isEmpty ? model.pages : ids.compactMap { id in model.pages.first { $0.id == id } }
                    ForEach(targets) { p in
                        Button(p.title) { model.select(p.id) }.disabled(p.id == model.selected)
                    }
                } else {
                    ForEach(model.computers) { pc in
                        Button(pc.name) { model.selectPC(pc.id) }.disabled(pc.id == model.computers.first?.id)
                    }
                }
            }.buttonStyle(.bordered)
        }
    }
    @ViewBuilder private var external: some View {
        let address = options["address"].string.or(model.config["homeAssistant"]["url"].string).trimmingCharacters(
            in: CharacterSet(charactersIn: "/"))
        let view = options["dashboard"].string.trimmingCharacters(in: CharacterSet(charactersIn: "/")).or("lovelace")
        let raw =
            type == "hadash"
            ? address + "/" + view + (options["kiosk"].bool(true) ? "?kiosk" : "") : options["url"].string
        if let url = URL(string: raw), ["http", "https"].contains(url.scheme), url.host != nil {
            if type == "image" && url.scheme == "https" {
                RefreshingPicture(url: url, options: options, visible: model.selected == pageID && !model.night)
            } else {
                Link(destination: url) { Label(options["title"].string.or("在浏览器中打开"), systemImage: "safari") }
            }
        } else {
            CardEmpty("原生面板不执行网页脚本", "chevron.left.forwardslash.chevron.right")
        }
    }
}

private struct RefreshingPicture: View {
    let url: URL
    let options: Value
    let visible: Bool
    @Environment(\.scenePhase) private var phase
    @State private var image: UIImage?
    @State private var failed = false
    @State private var retry = 0
    var body: some View {
        Color.clear.overlay {
            if let image {
                Image(uiImage: image).resizable().aspectRatio(
                    contentMode: options["fit"].string == "contain" ? .fit : .fill)
            } else if !failed {
                ProgressView()
            }
        }.clipped().overlay(alignment: .bottomLeading) {
            if !options["caption"].string.isEmpty {
                Text(options["caption"].string).font(.caption).padding(6).foregroundColor(.white).background(
                    .black.opacity(0.7))
            }
        }.overlay(alignment: .top) {
            if failed { Button("图片更新失败，点按重试") { retry += 1 }.buttonStyle(.borderedProminent) }
        }.onChange(of: url) { _ in
            image = nil
            failed = false
        }
        .task(id: "\(url)-\(options["minutes"])-\(retry)-\(visible && phase == .active)") {
            guard visible, phase == .active else { return }
            let minutes = min(525600, max(0, options["minutes"].double ?? 0))
            while !Task.isCancelled {
                let request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 20)
                var next: UIImage?
                if let (bytes, response) = try? await URLSession.shared.data(for: request),
                    (response as? HTTPURLResponse)?.statusCode == 200
                {
                    next = await AgentPicture.decode(bytes)
                }
                guard !Task.isCancelled else { return }
                if let next { image = next }
                failed = next == nil
                guard minutes > 0 else { return }
                try? await Task.sleep(nanoseconds: UInt64(max(5, minutes * 60) * 1_000_000_000))
            }
        }
    }
}

private struct NativeStack: View {
    let widget: Value
    let pageID: String
    @ObservedObject var model: PanelModel
    let depth: Int
    @State private var index = 0
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @State private var paused = false
    var body: some View {
        let options = widget["options"]
        let items = options.stackItems.map { item -> Value in
            guard case .object(var child) = item else { return item }
            child["id"] = .text(widget["id"].string + ":" + item["id"].string)
            return .object(child)
        }
        if items.isEmpty {
            CardEmpty("未配置卡片")
        } else {
            VStack(spacing: 4) {
                PanelWidget(widget: items[index % items.count], pageID: pageID, model: model, depth: depth + 1)
                    .id(index % items.count)
                if items.count > 1 && (voiceOver || options["showDots"].bool(true)) {
                    HStack(spacing: 0) {
                        if !voiceOver {
                            Button {
                                paused.toggle()
                            } label: {
                                Image(systemName: paused ? "play.fill" : "pause.fill")
                                    .frame(minWidth: 44, minHeight: 44)
                                    .contentShape(Rectangle())
                            }
                            .accessibilityLabel(paused ? "继续轮播卡片" : "暂停轮播卡片")
                        }

                        ForEach(items.indices, id: \.self) { i in
                            Button {
                                index = i
                            } label: {
                                Image(systemName: i == index ? "circle.fill" : "circle")
                                    .frame(minWidth: 44, minHeight: 44)
                                    .contentShape(Rectangle())
                            }
                            .accessibilityLabel("第 \(i + 1) 张卡片，共 \(items.count) 张")
                            .accessibilityAddTraits(i == index ? .isSelected : [])
                        }
                    }.font(.caption)
                }
            }.onReceive(
                Timer.publish(every: Double(max(2, options["interval"].int(10))), on: .main, in: .common).autoconnect()
            ) { _ in
                if !voiceOver && !paused && model.selected == pageID { index = (index + 1) % items.count }
            }
        }
    }
}

struct LiveCard: View {
    let type: String
    let options: Value
    @ObservedObject var model: PanelModel
    @ObservedObject var feed: PanelFeed
    var body: some View {
        let data = feed.value
        switch type {
        case "rules":
            VStack {
                CardHeading("自动化规则", "bolt")
                Text(data["rules"].list.map(\.string).joined(separator: " · ").or("暂无生效规则"))
                let paused = data["rulesPaused"].double != nil
                Button(paused ? "恢复" : "暂停一小时") { model.send("rules/pause?minutes=" + (paused ? "0" : "60")) }
                    .buttonStyle(.bordered)
            }
        case "onair", "meeting-status":
            BroadcastStatus(feed: model.feed("push"), data: data, options: options)
        default:
            PushCard(item: data["items"][options["key"].string], options: options)
        }
    }
}

private struct BroadcastStatus: View {
    @ObservedObject var feed: PanelFeed
    let data, options: Value
    var body: some View {
        let source = options["source"].string.or("both")
        let p = data["privacy"]
        let obs = data["obs"]
        let mic = ["both", "mic"].contains(source) && p["mic"].bool()
        let camera = ["both", "camera"].contains(source) && p["camera"].bool()
        let live =
            ["both", "obs"].contains(source)
            && (obs["streaming"].bool() || (obs["recording"].bool() && !obs["recordPaused"].bool()))
        let key = options["key"] == .null ? "onair" : options["key"].string
        let value = key.isEmpty ? "" : PanelRuntime.pushed(feed.value["items"][key])["value"].string
        let pushed = !["", "0", "false", "off", "no"].contains(value.lowercased())
        let on = live || mic || camera || pushed
        VStack {
            Label(
                on ? options.first("text", "title").or("ON AIR") : "未在使用", systemImage: "dot.radiowaves.left.and.right"
            )
            .foregroundColor(on ? .red : .secondary)
            if mic { Text("麦克风 " + p["micApps"].names.joined(separator: ", ")) }
            if camera { Text("相机 " + p["cameraApps"].names.joined(separator: ", ")) }
            if live { Text(obs["streaming"].bool() ? "OBS 直播" : "OBS 录制") }
            if pushed { Text(value) }
            if !on && source != "obs" && p["mic"] == .null { Text("电脑无法检测设备使用状态").font(.caption) }
        }
    }
}

private struct PushCard: View {
    let item, options: Value
    var body: some View {
        let row = PanelRuntime.pushed(item)
        let value = item == .null ? options["initialValue"].string : row["value"].string
        let title = options["title"].string.or(row["title"].string).or(options["key"].string)
        let unit = row["unit"].string.or(options["unit"].string)
        let style = options["style"].string
        let rows = row["items"].list
        let color = Color(panelHex: row["color"].string, fallback: row["level"].string == "err" ? .red : .accentColor)
        VStack {
            DetailLine(joined(row["icon"].string, title), moment(item["at"]))
            if item == .null && value.isEmpty {
                CardEmpty("尚未收到推送", "tray")
            } else if style == "list" || (!rows.isEmpty && ["", "auto"].contains(style)) {
                ScrollView {
                    if rows.isEmpty { Text(value) }
                    ForEach(0..<min(30, rows.count), id: \.self) { i in
                        let entry = rows[i]
                        InfoRow(
                            entry.first("label", "title", "name").or(entry.string),
                            value: entry.first("value", "status"))
                    }
                }
            } else if style == "gauge", let number = Double(value), number.isFinite {
                let low = row["min"].double ?? options["min"].double ?? 0
                let high = row["max"].double ?? options["max"].double ?? 100
                PanelRing(
                    progress: row["progress"].double ?? ((number - low) / (high == low ? 1 : high - low)),
                    value: value + unit, title: row["sub"].string, color: color)
            } else {
                Text(value + unit).font(.title.bold()).foregroundColor(color)
                Text(row["sub"].string)
                if let progress = row["progress"].double { ProgressView(value: min(1, max(0, progress))) }
            }
        }
    }
}

struct PersonalCard: View {
    let type: String
    let options: Value
    let path, storageKey: String
    @ObservedObject var model: PanelModel
    @ObservedObject var calendar: PanelFeed
    @State private var editing = false
    @State private var draft = ""
    @State private var version = ""
    @State private var busy = false
    @State private var count = 0
    @State private var done = Set<Int>()
    @State private var date = Date()

    var body: some View {
        Group {
            switch type {
            case "note":
                Button {
                    draft = options["text"].string
                    version = model.version
                    editing = true
                } label: {
                    ScrollView {
                        Text(options["text"].string.or("点按编辑便签")).frame(maxWidth: .infinity, alignment: .leading)
                    }
                }.buttonStyle(.plain).sheet(isPresented: $editing) { editor }
            case "checklist":
                let rows = options["items"].list
                VStack {
                    CardHeading(options["title"].string.or("清单"), "checklist")
                    ScrollView {
                        ForEach(rows.indices, id: \.self) { i in
                            Button {
                                if !done.insert(i).inserted { done.remove(i) }
                                UserDefaults.standard.set(Array(done), forKey: storageKey)
                            } label: {
                                Label(
                                    rows[i].string, systemImage: done.contains(i) ? "checkmark.circle.fill" : "circle"
                                )
                                .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 5)
                            }
                        }
                    }
                }.onAppear { done = Set(UserDefaults.standard.array(forKey: storageKey) as? [Int] ?? []) }
            case "water-intake", "counter":
                let step = options["step"].int(type == "water-intake" ? 250 : 1)
                VStack {
                    Text(options["label"].string.or(type == "water-intake" ? "饮水 · ml" : "计数"))
                    HStack {
                        Button {
                            count = count &- step
                        } label: {
                            Image(systemName: "minus.circle")
                                .frame(minWidth: 44, minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .accessibilityLabel("减少 \(step)")
                        Text("\(count)").monospacedDigit().minimumScaleFactor(0.5)
                        Button {
                            count = count &+ step
                        } label: {
                            Image(systemName: "plus.circle")
                                .frame(minWidth: 44, minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .accessibilityLabel("增加 \(step)")
                    }.font(.largeTitle)
                }.onAppear { count = UserDefaults.standard.integer(forKey: storageKey) }
                    .onChange(of: count) { UserDefaults.standard.set($0, forKey: storageKey) }
            case "calendar":
                DatePicker("日历", selection: $date, displayedComponents: .date).datePickerStyle(.graphical)
                    .labelsHidden()
            case "agenda", "nextup":
                TimelineView(.periodic(from: .now, by: 15)) { clock in
                    let rows = PanelRuntime.agenda(
                        calendar.value, options: options, next: type == "nextup", now: clock.date)
                    ServicePage(options["title"].string.or(type == "nextup" ? "下一项" : "日程"), "calendar") {
                        if !calendar.value["errors"].list.isEmpty { Text("部分日历更新失败").foregroundColor(.orange) }
                        ServiceRows(rows, calendar.value["updated"].int() > 0 ? "暂无日程" : "请在电脑上配置日历") { event in
                            let start = Date(timeIntervalSince1970: (event["start"].double ?? 0) / 1000)
                            let end = Date(timeIntervalSince1970: (event["end"].double ?? 0) / 1000)
                            DetailLine(
                                event.first("title", "summary"),
                                joined(
                                    event["calendar"].string,
                                    options["location"].bool(true) ? event["location"].string : ""))
                            Text(
                                start.formatted(
                                    date: .abbreviated, time: event["allDay"].bool() ? .omitted : .shortened)
                                    + (event["allDay"].bool()
                                        ? " 全天" : " – " + end.formatted(date: .omitted, time: .shortened)))
                            if !event["allDay"].bool() {
                                if start <= clock.date {
                                    ProgressView(
                                        value: min(
                                            1,
                                            clock.date.timeIntervalSince(start) / max(1, end.timeIntervalSince(start))))
                                    Text("距结束 " + elapsed(end.timeIntervalSince(clock.date)))
                                } else {
                                    Text("距开始 " + elapsed(start.timeIntervalSince(clock.date)))
                                }
                            }
                        }
                    }
                }
            case "label": Text(options["text"].string).font(.title.bold()).minimumScaleFactor(0.4)
            default: timed
            }
        }
    }
    private var timed: some View {
        TimelineView(.periodic(from: .now, by: type == "breathe" ? 1 : 60)) { clock in
            let now = clock.date
            switch type {
            case "progress":
                VStack {
                    ForEach([Calendar.Component.day, .month, .year], id: \.self) { unit in
                        if let range = Calendar.current.dateInterval(of: unit, for: now) {
                            ProgressView(value: now.timeIntervalSince(range.start) / range.duration) {
                                Text(unit == .day ? "今天" : unit == .month ? "本月" : "今年")
                            }
                        }
                    }
                }
            case "countdown":
                VStack {
                    Text(options["label"].string)
                    if let target = ISO8601DateFormatter().date(from: options["target"].string) ?? dateTarget {
                        Text(target, style: .relative).font(.title.bold())
                    } else {
                        Text(options["target"].string)
                    }
                }
            case "quote":
                let quotes = options["quotes"].list
                if !quotes.isEmpty {
                    Text(
                        quotes[Int(now.timeIntervalSince1970 / 60) / max(1, options["minutes"].int(5)) % quotes.count]
                            .string
                    ).font(.title3)
                }
            case "breathe":
                let t = Int(now.timeIntervalSince1970) % 8
                Circle().fill(Color.accentColor.opacity(0.35)).scaleEffect(1 - Double(abs(4 - t)) / 10)
                    .animation(.linear(duration: 1), value: t).overlay(Text(t < 4 ? "吸气" : "呼气"))
            case "moon":
                let phase = (now.timeIntervalSince1970 - 947_182_440) / 86400 / 29.53059
                let illumination = (1 - cos(phase * 2 * Double.pi)) * 50
                Label(String(format: "月面照明 %.0f%%", illumination), systemImage: "moon.fill")
            default: CardEmpty(options["title"].string.or("暂无记录"), "clock")
            }
        }
    }
    private var dateTarget: Date? {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "yyyy-MM-dd"
        return f.date(from: String(options["target"].string.prefix(10)))
    }
    private var editor: some View {
        CompatNavigation {
            TextEditor(text: $draft).padding().navigationTitle("编辑便签").navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("取消") { editing = false } }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("保存") {
                            busy = true
                            model.send(path + "/note?text=" + draft.encoded + "&version=" + version.encoded) { reply in
                                busy = false
                                if reply != .null {
                                    editing = false
                                    model.refresh()
                                }
                            }
                        }.disabled(busy)
                    }
                }
        }
    }
}
