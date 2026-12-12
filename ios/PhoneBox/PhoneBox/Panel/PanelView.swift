import Combine
import PhoneBoxKit
import SwiftUI

extension Color {
    init(panelHex: String, fallback: Color = .teal) {
        let hex = panelHex.trimmingCharacters(in: CharacterSet(charactersIn: "#"))
        guard hex.count == 6, let bits = Int(hex, radix: 16) else {
            self = fallback
            return
        }
        self.init(red: Double(bits >> 16) / 255, green: Double((bits >> 8) & 255) / 255, blue: Double(bits & 255) / 255)
    }
}

struct PanelView: View {
    @StateObject private var model: PanelModel
    @Environment(\.scenePhase) private var phase
    @Environment(\.colorScheme) private var systemScheme
    @Environment(\.colorSchemeContrast) private var colorSchemeContrast
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @State private var artworkColor = Color(panelHex: "38BDF8")
    @State private var shift = CGSize.zero
    private let heartbeat = Timer.publish(every: 1, on: .main, in: .common).autoconnect()

    init(
        computer: PairedComputer, others: [PairedComputer], preferred: PairedComputer?, usb: USBLink,
        onSwitch: @escaping @MainActor (String, PairedComputer) -> Void, onSelect: @escaping @MainActor (String) -> Void
    ) {
        _model = StateObject(
            wrappedValue: PanelModel(
                computer: computer, others: others, preferred: preferred,
                usb: usb, onSwitch: onSwitch, onSelect: onSelect))
    }

    private var stage: DinggaoStage {
        DinggaoStage.resolve(
            themeName: model.display["theme"].string,
            systemScheme: systemScheme,
            increasedContrast: colorSchemeContrast == .increased,
            reduceTransparency: reduceTransparency
        )
    }
    private var background: Color { stage.background }
    private var accent: Color {
        let configured = model.display["accent"].string
            .trimmingCharacters(in: CharacterSet(charactersIn: "#"))
            .lowercased()
        let legacyDefaults: Set<String> = ["", "2dd4bf", "007269"]
        if legacyDefaults.contains(configured) {
            return stage.focalAccent
        }
        return Color(panelHex: configured, fallback: stage.focalAccent)
    }

    var body: some View {
        GeometryReader { geo in
            ZStack {
                background.ignoresSafeArea()
                PanelGlow(
                    model: model, media: model.feed("media"), tint: $artworkColor, accent: accent,
                    background: background
                ).offset(shift)
                if let page = model.pages.first(where: { $0.id == model.selected }) {
                    let picture = page.raw["photoBg"]["enabled"].bool() && page.raw["pictureRev"] != .null
                    let rev = picture ? page.raw["pictureRev"] : model.config["wallpaperRev"]
                    if rev != .null {
                        let prefix = picture ? "wallpaper?page=" + page.id.encoded + "&v=" : "wallpaper?v="
                        let settings = picture ? page.raw["photoBg"] : model.display["wallpaper"]
                        AgentPicture(client: model.client, path: prefix + rev.string.encoded, symbol: "")
                            .frame(width: geo.size.width, height: geo.size.height)
                            .blur(radius: min(20, max(0, settings["blur"].double ?? 0)))
                            .overlay(background.opacity(min(0.9, max(0, (settings["dim"].double ?? 45) / 100))))
                            .allowsHitTesting(false)
                    }
                }
                if model.pages.isEmpty {
                    VStack(spacing: 14) {
                        Image(systemName: "desktopcomputer").font(.largeTitle).foregroundColor(accent)
                        Text(model.computers[0].name).font(.title2.bold())
                        Text(model.config == .null ? model.connection : "请在电脑上启用一个面板页面").foregroundStyle(.secondary)
                        Button("重新连接") { model.refresh() }.buttonStyle(.bordered)
                    }
                } else {
                    VStack(spacing: 0) {
                        PanelPager(model: model)
                        if model.display["pageBar"].string == "bar" {
                            navigation
                        }
                    }
                    .overlay(alignment: model.display["controlsTop"].bool() ? .top : .bottom) {
                        if !["hidden", "bar"].contains(model.display["pageBar"].string) { dots(width: geo.size.width) }
                    }
                    .offset(shift)
                    .simultaneousGesture(TapGesture().onEnded { model.touch() })
                }
                if model.night {
                    Button {
                        model.wake()
                    } label: {
                        TimelineView(.periodic(from: .now, by: 1)) { clock in Text(clock.date, style: .time) }.font(
                            .system(size: 110, weight: .light, design: .rounded)
                        )
                        .monospacedDigit().minimumScaleFactor(0.3).lineLimit(1)
                        .foregroundColor(
                            .white.opacity(min(1, max(0.14, model.config["night"]["brightness"].double ?? 0.2)))
                        )
                        .padding().frame(maxWidth: .infinity, maxHeight: .infinity).background(Color.black)
                    }.buttonStyle(.plain).accessibilityHint("点按唤醒面板")
                }
                if !model.notice.isEmpty {
                    Text(model.notice).font(.callout).padding().background(.regularMaterial, in: Capsule())
                        .padding().frame(maxHeight: .infinity, alignment: .top).allowsHitTesting(false)
                }
                if let item = model.approvals.first {
                    DecisionCard(item: item, model: model).id(item["id"].string)
                }
            }
            .onAppear {
                model.viewport = geo.size
                if phase == .active { model.start() }
            }
            .onChange(of: geo.size) {
                model.viewport = $0
                model.reportBattery()
            }
        }
        .environment(\.artworkColor, artworkColor)
        .environment(\.dinggaoStage, stage)
        .environment(\.colorScheme, stage.colorScheme)
        .accentColor(accent)
        .tint(accent)
        .onChange(of: phase) { if $0 == .active { model.start() } else if $0 == .background { model.stop() } }
        .onDisappear { model.stop() }
        .onReceive(heartbeat) { date in
            guard phase == .active else { return }
            model.tick()
            let path = [(0, 0), (1, 0), (2, 1), (1, 2), (0, 2), (-1, 1), (-2, 0), (-1, -1), (0, -2), (1, -1)]
            let (x, y) = path[Int(date.timeIntervalSince1970 / 120) % path.count]
            let d = CGFloat(min(8, max(0, model.display["pixelShiftDistance"].int(2)))) / 2
            let next =
                model.display["pixelShift"].bool() ? CGSize(width: CGFloat(x) * d, height: CGFloat(y) * d) : .zero
            if next != shift { shift = next }
        }
    }

    private func dots(width: CGFloat) -> some View {
        HStack(spacing: 0) {
            if model.pages.count > 1 {
                ForEach(model.pages) { page in
                    let active = page.id == model.selected
                    Button {
                        model.select(page.id)
                    } label: {
                        Capsule().fill(
                            active && model.paused
                                ? Color(panelHex: "f59e0b") : .primary.opacity(active ? 179.0 / 255 : 56.0 / 255)
                        )
                        .frame(width: active ? 16 : 6, height: 6)
                        .background {
                            if active && !model.display["noShadows"].bool() {
                                RoundedRectangle(cornerRadius: 11, style: .circular)
                                    .fill(Color(panelHex: "22c55e").opacity(0.7)).frame(width: 24, height: 22)
                                    .blur(radius: 4)
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 11, style: .circular).blendMode(.destinationOut)
                                    )
                                    .compositingGroup()
                            }
                        }
                        .frame(
                            width: min(24, max(10, (width - 96) / CGFloat(max(1, model.pages.count)))), height: 22
                        )
                        .contentShape(Rectangle())
                    }.accessibilityLabel(page.title).accessibilityAddTraits(active ? .isSelected : [])
                }
            }
            Menu {
                ForEach(model.pages) { p in Button(p.title) { model.select(p.id) } }
                Button("刷新面板") { model.refresh() }
            } label: {
                PanelGlyph.pages.fill(Color.primary.opacity(0.5)).frame(width: 10, height: 10).frame(
                    width: 22, height: 22
                ).contentShape(Rectangle())
            }.padding(.leading, 4).padding(.trailing, 2).accessibilityLabel("页面 · " + model.connection)
            if model.display["rotationEnabled"].bool() {
                Button {
                    model.paused.toggle()
                } label: {
                    (model.paused ? PanelGlyph.play : .pause).fill(
                        model.paused ? Color(panelHex: "f59e0b") : .primary.opacity(0.65)
                    ).frame(width: 10, height: 10).frame(width: 22, height: 20)
                        .contentShape(Rectangle())
                }.accessibilityLabel(model.paused ? "继续轮播" : "暂停轮播")
            }
        }.buttonStyle(.plain)
            .padding(.leading, 5).padding(.trailing, model.display["rotationEnabled"].bool() ? 7 : 11).frame(height: 24)
            .background(model.paused ? Color(panelHex: "141008").opacity(0.78) : .clear, in: Capsule())
            .overlay(Capsule().strokeBorder(Color(panelHex: "f59e0b").opacity(model.paused ? 0.55 : 0)))
    }

    private var navigation: some View {
        HStack(spacing: 6) {
            Menu {
                ForEach(model.pages) { p in Button(p.title) { model.select(p.id) } }
                Button("刷新面板") { model.refresh() }
            } label: {
                Label(model.connection, systemImage: model.connection == "USB" ? "cable.connector" : "wifi")
                    .font(.caption.weight(.medium)).foregroundColor(model.connection == "离线" ? .orange : .secondary)
                    .frame(minWidth: 64, minHeight: 44)
            }
            Spacer(minLength: 0)
            if model.pages.count > 1 {
                ForEach(model.pages.prefix(7)) { page in
                    Button {
                        model.select(page.id)
                    } label: {
                        Text(page.title).font(.caption.bold()).lineLimit(1).minimumScaleFactor(0.7)
                            .foregroundColor(model.selected == page.id ? .accentColor : .secondary).frame(minHeight: 44)
                    }.accessibilityLabel(page.title).accessibilityAddTraits(
                        page.id == model.selected ? .isSelected : [])
                }
            }
            Spacer(minLength: 0)
            Button {
                model.paused.toggle()
            } label: {
                Image(systemName: model.paused ? "play.fill" : "pause.fill").frame(width: 56, height: 44)
            }.accessibilityLabel(model.paused ? "继续轮播" : "暂停轮播")
        }.padding(.horizontal, 16)
    }
}

struct HiddenPanelCards: PreferenceKey {
    static let defaultValue = Set<String>()
    static func reduce(value: inout Set<String>, nextValue: () -> Set<String>) { value.formUnion(nextValue()) }
}

// Horizontal controls reserve their own drag, even if the finger leaves the
// control before lifting. Vertical lists still allow a sideways page turn.
private struct PanelDragRegions: PreferenceKey {
    static let defaultValue: [CGRect] = []
    static func reduce(value: inout [CGRect], nextValue: () -> [CGRect]) { value += nextValue() }
}

extension View {
    func reservesPanelDrag() -> some View {
        background(GeometryReader { geo in
            Color.clear.preference(key: PanelDragRegions.self, value: [geo.frame(in: .global)])
        })
    }
}

private struct PanelPager: View {
    @ObservedObject var model: PanelModel
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var controls: [CGRect] = []
    @State private var forward = true

    var body: some View {
        ZStack {
            if let page = model.pages.first(where: { $0.id == model.selected }) {
                NativePage(page: page, model: model)
                    .id(page.id)
                    .transition(.asymmetric(
                        insertion: .move(edge: forward ? .trailing : .leading),
                        removal: .move(edge: forward ? .leading : .trailing)))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .clipped()
        .contentShape(Rectangle())
        .onPreferenceChange(PanelDragRegions.self) { controls = $0 }
        .simultaneousGesture(
            DragGesture(minimumDistance: 12, coordinateSpace: .global)
                .onChanged { value in
                    model.touch()
                    if value.translation.width != 0 { forward = value.translation.width < 0 }
                }
                .onEnded { value in
                    guard !model.night, !controls.contains(where: { $0.contains(value.startLocation) }),
                        let id = PanelPage.swipeDestination(in: model.pages, from: model.selected,
                            horizontal: value.translation.width, vertical: value.translation.height)
                    else { return }
                    withAnimation(reduceMotion ? nil : .easeOut(duration: 0.2)) { model.select(id) }
                }
        )
    }
}

private struct PanelCellHeightKey: EnvironmentKey {
    static let defaultValue: CGFloat? = nil
}
extension EnvironmentValues {
    var panelCellHeight: CGFloat? {
        get { self[PanelCellHeightKey.self] }
        set { self[PanelCellHeightKey.self] = newValue }
    }
}
private struct NativePage: View {
    @State private var hidden = Set<String>()
    @Environment(\.displayScale) private var displayScale
    @Environment(\.dinggaoStage) private var stage
    // Place each edge on a physical pixel. Rounding row heights independently
    // makes later rows drift when the viewport is divided into fractional tracks.
    private func edge(_ coordinate: CGFloat) -> CGFloat {
        (coordinate * displayScale).rounded(.toNearestOrEven) / displayScale
    }

    private var fill: Color {
        let scale = min(1, max(0, (model.display["widgetFill"].double ?? 100) / 100))
        if !stage.isDark { return stage.surface.opacity(scale) }
        switch model.display["theme"].string {
        case "white": return .white.opacity(scale)
        case "warm": return Color(panelHex: "ffc496").opacity(0.06 * scale)
        case "midnight": return Color(panelHex: "7896ff").opacity(0.07 * scale)
        case "amoled": return .white.opacity(0.035 * scale)
        case "graphite": return .white.opacity(0.06 * scale)
        default: return stage.surface.opacity(scale)
        }
    }

    let page: PanelPage
    @ObservedObject var model: PanelModel

    var body: some View {
        GeometryReader { geo in
            let layout = PanelLayout(
                page: page, width: geo.size.width, height: geo.size.height,
                tabletRows: model.display["tabletRows"].bool())
            let gap = CGFloat(min(24, max(0, page.raw["appearance"]["gap"].int(8))))
            let cw = (geo.size.width + gap) / CGFloat(layout.columns)
            let ch = (geo.size.height + gap) / CGFloat(layout.rows)
            ZStack(alignment: .topLeading) {
                ForEach(layout.reflow(hidden: hidden)) { cell in
                    let left = edge(cw * CGFloat(cell.x))
                    let top = edge(ch * CGFloat(cell.y))
                    let w = max(1, edge(cw * CGFloat(cell.x + cell.width) - gap) - left)
                    let rawHeight = max(1, ch * CGFloat(cell.height) - gap)
                    let h = max(1, edge(ch * CGFloat(cell.y + cell.height) - gap) - top)
                    let type = cell.widget["type"].string
                    let bare = [
                        "clock", "analog", "wordclock", "button", "note", "pagebuttons", "label", "quotas", "processes",
                    ].contains(type)
                    let inset: CGFloat =
                        [
                            "clock", "media", "processes", "quotas", "stat", "chart", "meters", "forecast", "sessions",
                            "github",
                        ].contains(type) ? 0 : min(16, min(w, h) * 0.075)
                    let radius = CGFloat(max(0, min(32, cell.widget["appearance"]["radius"].int(20))))
                    let shape = RoundedRectangle(cornerRadius: bare ? 0 : radius, style: .circular)
                    PanelWidget(widget: cell.widget, pageID: page.id, model: model)
                        .environment(\.panelCellHeight, ["stat", "chart", "meters"].contains(type) ? rawHeight : nil)
                        .id(cell.widget["type"].string)
                        .padding(inset)
                        .frame(width: w, height: h)
                        .foregroundColor(.panelText)
                        .background(bare ? Color.clear : fill)
                        .clipShape(shape).overlay(
                            shape.strokeBorder(bare ? Color.clear : Color.primary.opacity(20.0 / 255))
                        )
                        .opacity(hidden.contains(cell.id) ? 0 : 1)
                        .allowsHitTesting(!hidden.contains(cell.id))
                        .accessibilityHidden(hidden.contains(cell.id))
                        .offset(x: left, y: top)
                }
            }.frame(width: geo.size.width, height: geo.size.height, alignment: .topLeading)
        }.onPreferenceChange(HiddenPanelCards.self) { if hidden != $0 { hidden = $0 } }
            .padding(.horizontal, 14).padding(.top, 10).padding(.bottom, 17)
    }
}

struct CardHeading: View {
    let title: String
    let icon: String
    init(_ title: String, _ icon: String) {
        self.title = title
        self.icon = icon
    }
    var body: some View {
        Label(title, systemImage: icon).font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
            .lineLimit(1).minimumScaleFactor(0.7).frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct CardEmpty: View {
    let title: String
    let icon: String
    init(_ title: String, _ icon: String = "ellipsis.circle") {
        self.title = title
        self.icon = icon
    }
    var body: some View {
        VStack(spacing: 8) {
            Image(systemName: icon).font(.title2)
            Text(title).font(.callout).multilineTextAlignment(.center).minimumScaleFactor(0.7)
        }.foregroundStyle(.secondary).frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

private struct DecisionCard: View {
    let item: Value
    @ObservedObject var model: PanelModel
    @State private var confirm = ""
    @State private var answer = ""
    @State private var firstShown = Date()
    var body: some View {
        ZStack {
            Color.black.opacity(0.72).ignoresSafeArea()
            VStack(alignment: .leading, spacing: 12) {
                Text(item.first("tool", "title", "project").or("电脑请求")).font(.headline)
                if item["highRisk"].bool() {
                    Label("高风险操作", systemImage: "exclamationmark.triangle.fill").foregroundColor(.orange)
                }
                ScrollView {
                    VStack(alignment: .leading, spacing: 10) {
                        Text(joined(item["source"].string, item["project"].string)).font(.caption).foregroundStyle(
                            .secondary)
                        Text(item.first("description", "question"))
                        Text(item["detail"].string).font(.body.monospaced()).textSelection(.enabled)
                        if item["kind"].string == "question" {
                            ForEach(item["options"].list.indices, id: \.self) { i in
                                let option = item["options"].list[i]
                                Button(option.first("label", "value").or(option.string)) {
                                    decide("answer&value=" + option["value"].string.or(option.string).encoded)
                                }
                            }
                            if item["reply"].bool() || item["custom"].bool() {
                                TextField("回复", text: $answer).textFieldStyle(.roundedBorder)
                                Button("发送") { decide("answer&value=" + answer.encoded) }.disabled(
                                    answer.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || answer.count > 500
                                )
                                if answer.count > 500 { Text("回复最多 500 字").foregroundColor(.orange) }
                            }
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
                HStack {
                    if item["kind"].string == "question" {
                        if item["reply"].bool() || (item["options"].list.isEmpty && !item["custom"].bool()) {
                            Button(item["reply"].bool() ? "完成" : "知道了") { model.answer(item, "skip") }
                        }
                    } else {
                        Button("拒绝", role: .destructive) { model.answer(item, "deny") }
                        Spacer()
                        if item["always"].bool() {
                            TimelineView(.periodic(from: .now, by: 1)) { time in
                                let source =
                                    item["source"].string.lowercased() == "workbuddy" ? "workBuddy" : "opencode"
                                let delay = min(60, max(0, model.config[source]["alwaysCountdownSec"].int(10)))
                                let local = firstShown.addingTimeInterval(Double(delay)).timeIntervalSince(time.date)
                                let server =
                                    (item["alwaysNotBefore"].double ?? 0) / 1000 - time.date.timeIntervalSince1970
                                    - model.agentOffset
                                let wait = max(0, local, server).rounded(.up)
                                Button(wait > 0 ? "始终允许 · " + wait.formatted() : "始终允许") { confirm = "always" }
                                    .disabled(wait > 0)
                            }
                        }
                        Button("允许一次") { decide("allow") }.buttonStyle(.borderedProminent)
                    }
                }
            }.buttonStyle(.bordered).disabled(model.submitting).padding(22)
                .frame(maxWidth: 520, maxHeight: 430).background(
                    .regularMaterial, in: RoundedRectangle(cornerRadius: 20)
                ).padding()
        }
        .alert(
            confirm == "always" ? "确认长期授权？" : "确认执行高风险操作？",
            isPresented: Binding(get: { !confirm.isEmpty }, set: { if !$0 { confirm = "" } }),
            presenting: confirm
        ) { selection in
            Button("取消", role: .cancel) {}
            Button("确认", role: .destructive) { model.answer(item, selection) }
        } message: { selection in
            Text(
                selection == "always"
                    ? joined(item["project"].string, item["alwaysPattern"].string, item["detail"].string)
                    : item["detail"].string)
        }
    }
    private func decide(_ decision: String) {
        if item["highRisk"].bool() { confirm = decision } else { model.answer(item, decision) }
    }
}
