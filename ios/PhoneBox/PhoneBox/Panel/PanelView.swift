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
    private var onOpenOptions: (() -> Void)? = nil
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @Environment(\.scenePhase) private var phase
    @Environment(\.colorScheme) private var systemScheme
    @Environment(\.colorSchemeContrast) private var colorSchemeContrast
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage(DinggaoAppearanceStorage.key) private var appearanceRaw = DinggaoAppearanceOverride.system.rawValue
    @State private var artworkColor = Color(panelHex: "38BDF8")
    @State private var shift = CGSize.zero
    private let heartbeat = Timer.publish(every: 1, on: .main, in: .common).autoconnect()

    init(
        computer: PairedComputer, others: [PairedComputer], preferred: PairedComputer?, usb: USBLink,
        onSwitch: @escaping @MainActor (String, PairedComputer) -> Void,
        onSelect: @escaping @MainActor (String) -> Void,
        onOpenOptions: (() -> Void)? = nil
    ) {
        self.onOpenOptions = onOpenOptions
        _model = StateObject(
            wrappedValue: PanelModel(
                computer: computer, others: others, preferred: preferred,
                usb: usb, onSwitch: onSwitch, onSelect: onSelect))
    }

    private var appearanceOverride: DinggaoAppearanceOverride {
        DinggaoAppearanceOverride(rawValue: appearanceRaw) ?? .system
    }

    private var stage: DinggaoStage {
        DinggaoStage.resolve(
            themeName: model.display["theme"].string,
            systemScheme: systemScheme,
            appearanceOverride: appearanceOverride,
            increasedContrast: colorSchemeContrast == .increased,
            reduceTransparency: reduceTransparency,
            noShadows: model.display["noShadows"].bool()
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
        let modalOverlayVisible = model.night || !model.approvals.isEmpty
        GeometryReader { geo in
            ZStack {
                Group {
                    if model.pages.isEmpty {
                        ZStack(alignment: .topTrailing) {
                            VStack(spacing: 16) {
                                Image(systemName: "desktopcomputer")
                                    .font(.system(size: 36, weight: .light))
                                    .foregroundColor(stage.focalAccent)
                                Text(model.computers[0].name)
                                    .font(.title2.weight(.semibold))
                                    .foregroundColor(stage.inkPrimary)
                                Text(model.config == .null ? model.connection : "请在电脑上启用一个面板页面")
                                    .font(.callout)
                                    .foregroundColor(stage.inkSecondary)
                                HStack(spacing: 12) {
                                    Button("重新连接") { model.refresh() }
                                        .buttonStyle(.bordered)
                                        .frame(minHeight: 44)
                                    if let onOpenOptions {
                                        Button("已配对电脑", action: onOpenOptions)
                                            .buttonStyle(.bordered)
                                            .frame(minHeight: 44)
                                    }
                                }
                            }
                            .frame(maxWidth: .infinity, maxHeight: .infinity)

                            if let onOpenOptions {
                                DinggaoFloatingOptionsButton(action: onOpenOptions)
                                    .padding(.top, 8)
                                    .padding(.trailing, 12)
                            }
                        }
                    } else {
                        let configuredBar = model.display["pageBar"].string
                        // Keep a non-gesture route to every page while VoiceOver is active.
                        let pageBarMode = voiceOver && configuredBar == "hidden" && model.pages.count > 1
                            ? "dock" : configuredBar
                        let controlsTop = model.display["controlsTop"].bool()
                        let showDock = !["hidden", "bar"].contains(pageBarMode)

                        VStack(spacing: 0) {
                            if showDock && controlsTop {
                                DinggaoMorphPaginationDock(
                                    model: model,
                                    onOpenOptions: onOpenOptions,
                                    availableWidth: geo.size.width
                                )
                                .padding(.top, 4)
                            }

                            PanelPager(
                                model: model,
                                compactTop: showDock && controlsTop,
                                compactBottom: (showDock && !controlsTop) || pageBarMode == "bar"
                            )

                            if pageBarMode == "bar" {
                                navigation
                            } else if showDock && !controlsTop {
                                DinggaoMorphPaginationDock(
                                    model: model,
                                    onOpenOptions: onOpenOptions,
                                    availableWidth: geo.size.width
                                )
                                .padding(.bottom, 4)
                            }
                        }
                        .overlay(alignment: .bottomTrailing) {
                            if pageBarMode == "hidden", let onOpenOptions {
                                DinggaoFloatingOptionsButton(action: onOpenOptions)
                                    .opacity((stage.reduceTransparency || stage.increasedContrast) ? 1.0 : 0.78)
                                    .padding(.trailing, 12)
                                    .padding(.bottom, 8)
                            }
                        }
                        .offset(shift)
                        .simultaneousGesture(TapGesture().onEnded { model.touch() })
                    }
                }
                .accessibilityElement(children: .contain)
                .accessibilityHidden(modalOverlayVisible)

                if model.night && model.approvals.isEmpty {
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
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("夜间时钟")
                    .accessibilityHint("点按任意处唤醒面板")
                    .accessibilityAddTraits(.isModal)
                }
                VStack {
                    if !modalOverlayVisible && !model.notice.isEmpty {
                        DinggaoNoticeToast(message: model.notice)
                            .padding(.top, 12)
                            .padding(.horizontal, 16)
                            .transition(
                                reduceMotion
                                    ? .opacity
                                    : .move(edge: .top).combined(with: .opacity)
                            )
                    }
                    Spacer(minLength: 0)
                }
                .animation(
                    reduceMotion ? .easeOut(duration: 0.15) : .spring(response: 0.34, dampingFraction: 0.78),
                    value: model.notice
                )
                .allowsHitTesting(false)
                if let item = model.approvals.first {
                    DecisionCard(item: item, model: model)
                        .id(item["id"].string)
                        .accessibilityAddTraits(.isModal)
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
        .statusBar(hidden: model.night)
        .background {
            GeometryReader { fullGeo in
                ZStack {
                    background
                    if let page = model.pages.first(where: { $0.id == model.selected }) {
                        let picture = page.raw["photoBg"]["enabled"].bool() && page.raw["pictureRev"] != .null
                        let rev = picture ? page.raw["pictureRev"] : model.config["wallpaperRev"]
                        if rev != .null {
                            let prefix = picture ? "wallpaper?page=" + page.id.encoded + "&v=" : "wallpaper?v="
                            let settings = picture ? page.raw["photoBg"] : model.display["wallpaper"]
                            AgentPicture(client: model.client, path: prefix + rev.string.encoded, symbol: "")
                                .frame(width: fullGeo.size.width, height: fullGeo.size.height)
                                .blur(radius: min(20, max(0, settings["blur"].double ?? 0)))
                                .overlay(background.opacity(min(0.9, max(0, (settings["dim"].double ?? 45) / 100))))
                                .allowsHitTesting(false)
                        }
                    }
                }
            }
            .ignoresSafeArea()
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

    private var navigation: some View {
        HStack(spacing: 6) {
            Menu {
                ForEach(model.pages) { p in Button(p.title) { model.select(p.id) } }
                Divider()
                Button("刷新面板") { model.refresh() }
            } label: {
                Label(model.connection, systemImage: model.connection == "USB" ? "cable.connector" : "wifi")
                    .font(.caption.weight(.medium))
                    .foregroundColor(model.connection == "离线" ? stage.danger : stage.inkSecondary)
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
                    .frame(minWidth: 58, minHeight: 44)
            }
            if model.pages.count > 1 {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 4) {
                        ForEach(model.pages) { page in
                            let active = model.selected == page.id
                            Button {
                                model.select(page.id)
                            } label: {
                                Text(page.title)
                                    .font(.caption.weight(active ? .semibold : .medium))
                                    .lineLimit(1)
                                    .fixedSize(horizontal: true, vertical: false)
                                    .foregroundColor(active ? stage.focalAccent : stage.inkSecondary)
                                    .padding(.horizontal, 10)
                                    .frame(minWidth: 44, minHeight: 44)
                                    .contentShape(Rectangle())
                            }
                            .accessibilityLabel(page.title)
                            .accessibilityAddTraits(active ? .isSelected : [])
                        }
                    }
                    .frame(minWidth: 0)
                }
                .frame(maxWidth: .infinity)
            } else {
                Spacer(minLength: 0)
            }
            let showPause =
                model.display["rotationEnabled"].bool()
                || model.display["idleReturnSec"].int(90) > 0
                || model.paused
            if showPause && !voiceOver {
                Button {
                    model.paused.toggle()
                } label: {
                    Image(systemName: model.paused ? "play.fill" : "pause.fill")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundColor(model.paused ? stage.focalAccent : stage.inkSecondary)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(model.paused ? "继续自动切换" : "暂停自动切换")
            }
            if let onOpenOptions {
                Button(action: onOpenOptions) {
                    Image(systemName: "ellipsis")
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundColor(stage.inkSecondary)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel("已配对电脑")
            }
        }
        .buttonStyle(.plain)
        .padding(.horizontal, 14)
        .background(stage.surface.opacity(stage.reduceTransparency ? 1.0 : 0.88))
        .overlay(alignment: .top) {
            Rectangle().fill(stage.hairline).frame(height: 0.75)
        }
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
    func visibleHeatmap(_ visible: Bool) -> some View {
        opacity(visible ? 1 : 0)
            .allowsHitTesting(visible)
            .accessibilityHidden(!visible)
            .transformPreference(PanelDragRegions.self) { regions in
                if !visible { regions.removeAll() }
            }
    }

    func reservesPanelDrag() -> some View {
        background(GeometryReader { geo in
            Color.clear.preference(key: PanelDragRegions.self, value: [geo.frame(in: .global)])
        })
    }
}

private struct PanelPager: View {
    @ObservedObject var model: PanelModel
    var compactTop = false
    var compactBottom = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    // Drag hit regions are only read during gestures. Updating their geometry
    // should not trigger another layout pass on the entire page.
    private final class DragRegions { var frames: [CGRect] = [] }
    @State private var controls = DragRegions()
    @Environment(\.dynamicTypeSize) private var typeSize
    @GestureState private var scrub: DragGesture.Value?

    var body: some View {
        let forward = model.transitionForward
        ZStack {
            if let page = model.pages.first(where: { $0.id == model.selected }) {
                NativePage(page: page, model: model, compactTop: compactTop, compactBottom: compactBottom)
                    .id(page.id)
                    .transition(.asymmetric(
                        insertion: .move(edge: forward ? .trailing : .leading),
                        removal: .move(edge: forward ? .leading : .trailing)))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .clipped()
        .contentShape(Rectangle())
        .environment(\.pageScrub, scrub)
        .onPreferenceChange(PanelDragRegions.self) { controls.frames = $0 }
        .simultaneousGesture(
            DragGesture(minimumDistance: 12, coordinateSpace: .global)
                .updating($scrub) { value, state, _ in
                    guard typeSize > .large,
                        abs(value.translation.width) > abs(value.translation.height),
                        controls.frames.contains(where: { $0.contains(value.startLocation) })
                    else { return }
                    state = value
                }
                .onChanged { _ in
                    model.touch()
                }
                .onEnded { value in
                    guard !model.night, !controls.frames.contains(where: { $0.contains(value.startLocation) }),
                        let id = PanelPage.swipeDestination(in: model.pages, from: model.selected,
                            horizontal: value.translation.width, vertical: value.translation.height)
                    else { return }
                    let swipeForward = value.translation.width < 0
                    withAnimation(reduceMotion ? nil : .easeOut(duration: 0.2)) {
                        model.select(id, forward: swipeForward)
                    }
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
// Only direct children of the scrolling page can take their intrinsic height.
// Widgets inside a fixed-size stack still receive the normal grid proposal.
private struct PanelReadingWidth: EnvironmentKey {
    static let defaultValue: CGFloat? = nil
}

extension EnvironmentValues {
    var panelReadingWidth: CGFloat? {
        get { self[PanelReadingWidth.self] }
        set { self[PanelReadingWidth.self] = newValue }
    }
}

/// Use the outer page's scroll view when the text is enlarged.
struct PanelList<Content: View>: View {
    @Environment(\.panelReadingWidth) private var readingWidth
    @ViewBuilder let content: () -> Content

    var body: some View {
        if readingWidth != nil { content() }
        else { ScrollView(.vertical, showsIndicators: false) { content() } }
    }
}

/// The grid keeps its calibrated point sizes. Reading rows grow with the system
/// caption style and can wrap without shrinking their neighbours.
struct PanelRow<Content: View>: View {
    @Environment(\.panelReadingWidth) private var readingWidth
    let spacing: CGFloat
    @ViewBuilder let content: () -> Content

    var body: some View {
        if readingWidth != nil {
            VStack(alignment: .leading, spacing: 6) { content() }
                .frame(maxWidth: .infinity, alignment: .leading)
        } else {
            HStack(spacing: spacing) { content() }
        }
    }
}

private struct PanelType: ViewModifier {
    @Environment(\.panelReadingWidth) private var readingWidth
    @ScaledMetric(relativeTo: .caption) private var caption: CGFloat = 12
    let size: CGFloat
    let weight: Font.Weight
    let design: Font.Design

    func body(content: Content) -> some View {
        content.font(.system(size: readingWidth == nil ? size : max(12, size) * caption / 12, weight: weight, design: design))
    }
}

extension View {
    func panelFont(size: CGFloat, weight: Font.Weight, design: Font.Design = .default) -> some View {
        modifier(PanelType(size: size, weight: weight, design: design))
    }
}

private struct NativePage: View {
    @Environment(\.dynamicTypeSize) private var typeSize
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
    var compactTop = false
    var compactBottom = false

    private static let flexibleCards: Set<String> = [
        "clock", "media", "stat", "chart", "meters", "sessions", "github",
        "quotas", "quotaring", "codexbar", "ai-usage", "thermal", "forecast", "processes", "topprocs",
    ]

    var body: some View {
        GeometryReader { geo in
            let layout = PanelLayout(
                page: page, width: geo.size.width, height: geo.size.height,
                tabletRows: model.display["tabletRows"].bool())
            let gap = CGFloat(min(24, max(0, page.raw["appearance"]["gap"].int(8))))
            let cw = (geo.size.width + gap) / CGFloat(layout.columns)
            let ch = (geo.size.height + gap) / CGFloat(layout.rows)
            if typeSize > .large && layout.cells.contains(where: { Self.flexibleCards.contains($0.widget["type"].string) }) {
                ScrollView {
                    VStack(spacing: 0) {
                        ForEach(layout.readingOrder) { cell in
                            let isHidden = hidden.contains(cell.id)
                            let width = min(geo.size.width, 720)
                            let intrinsic = Self.flexibleCards.contains(cell.widget["type"].string)
                            let height = max(180, ch * CGFloat(cell.height) - gap)
                            card(cell, width: width, height: intrinsic ? nil : height)
                                .environment(\.panelReadingWidth, intrinsic ? width : nil)
                                .frame(height: isHidden ? 0 : nil)
                                .padding(.bottom, isHidden ? 0 : gap)
                        }
                    }
                    .frame(maxWidth: .infinity)
                }
            } else {
                ZStack(alignment: .topLeading) {
                    ForEach(layout.reflow(hidden: hidden)) { cell in
                        let left = edge(cw * CGFloat(cell.x))
                        let top = edge(ch * CGFloat(cell.y))
                        let w = max(1, edge(cw * CGFloat(cell.x + cell.width) - gap) - left)
                        let rawHeight = max(1, ch * CGFloat(cell.height) - gap)
                        let h = max(1, edge(ch * CGFloat(cell.y + cell.height) - gap) - top)
                        card(cell, width: w, height: h, rawHeight: rawHeight)
                            .offset(x: left, y: top)
                    }
                }.frame(width: geo.size.width, height: geo.size.height, alignment: .topLeading)
            }
        }.onPreferenceChange(HiddenPanelCards.self) { if hidden != $0 { hidden = $0 } }
            .padding(.horizontal, 16)
            .padding(.top, compactTop ? 4 : 12)
            .padding(.bottom, compactBottom ? 4 : 12)
    }

    private func card(_ cell: PanelCell, width w: CGFloat, height h: CGFloat?, rawHeight: CGFloat? = nil) -> some View {
        let type = cell.widget["type"].string
        let bare = [
            "clock", "analog", "wordclock", "button", "note", "pagebuttons", "label",
            "quotas", "quotaring", "codexbar", "ai-usage", "thermal", "processes", "topprocs",
        ].contains(type)
        let inset: CGFloat = Self.flexibleCards.contains(type) ? 0 : min(16, min(w, h ?? w) * 0.075)
        let radius = CGFloat(max(0, min(32, cell.widget["appearance"]["radius"].int(20))))
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        let noShadows = model.display["noShadows"].bool()
        let widget = PanelWidget(widget: cell.widget, pageID: page.id, model: model)
            .environment(\.panelCellHeight, ["stat", "chart", "meters"].contains(type) ? rawHeight : nil)
            .id(type)
            .padding(inset)
            .frame(width: w, height: h)
            .foregroundColor(stage.inkPrimary)

        return Group {
            if bare {
                widget
            } else {
                widget.clipShape(shape)
                    .background {
                        shape.fill(fill)
                            .shadow(
                                color: (stage.isDark || noShadows) ? .clear : Color(panelHex: "0F172A").opacity(0.055),
                                radius: 12, x: 0, y: 5
                            )
                    }
                    .overlay(shape.strokeBorder(stage.hairline, lineWidth: 0.85))
            }
        }
        .opacity(hidden.contains(cell.id) ? 0 : 1)
        .allowsHitTesting(!hidden.contains(cell.id))
        .accessibilityElement(children: .contain)
        .accessibilityHidden(hidden.contains(cell.id))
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
            Image(systemName: icon).font(.title2).accessibilityHidden(true)
            Text(title).font(.callout).multilineTextAlignment(.center).minimumScaleFactor(0.7)
        }.foregroundStyle(.secondary).frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

private struct DecisionHeight: PreferenceKey {
    static var defaultValue: CGFloat { 0 }
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = max(value, nextValue()) }
}

private struct DecisionCard: View {
    let item: Value
    @ObservedObject var model: PanelModel
    @Environment(\.dinggaoStage) private var stage
    @Environment(\.dynamicTypeSize) private var typeSize
    @AccessibilityFocusState(for: .voiceOver) private var headingFocused: Bool
    @State private var contentHeight: CGFloat = 0
    @State private var confirm = ""
    @State private var answer = ""
    @State private var firstShown = Date()

    var body: some View {
        let highRisk = item["highRisk"].bool()
        let title = item.first("tool", "title", "project").or("电脑请求")
        let outerShape = RoundedRectangle(cornerRadius: 20, style: .continuous)
        let innerShape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        let sourceLine = joined(item["source"].string, item["project"].string)
        let descriptionText = item.first("description", "question")
        let detailText = item["detail"].string

        ZStack {
            Color.black.opacity(stage.isDark ? 0.68 : 0.45)
                .ignoresSafeArea()

            GeometryReader { geo in
                let useFullWidth = geo.size.height < 480 || typeSize.isAccessibilitySize
                let width = min(geo.size.width, useFullWidth ? 720 : 532)
                let stackActions = width < 504 || typeSize > .large

                // One scroll surface keeps the request reachable even with the keyboard up.
                // Actions follow the details so they can never squeeze the text out of view.
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        Group {
                            let heading = Text(title)
                                .font(.headline.weight(.semibold))
                                .foregroundColor(stage.inkPrimary)
                            if highRisk && typeSize.isAccessibilitySize && width < 504 {
                                VStack(alignment: .leading, spacing: 8) {
                                    riskBadge
                                    heading
                                }
                            } else {
                                HStack(spacing: 8) {
                                    heading
                                    Spacer(minLength: 4)
                                    if highRisk { riskBadge }
                                }
                            }
                        }
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel(highRisk ? "高风险，\(title)" : title)
                        .accessibilityAddTraits(.isHeader)
                        .accessibilityFocused($headingFocused)
                        .onAppear { headingFocused = true }

                        if !sourceLine.isEmpty {
                            Text(sourceLine)
                                .font(.system(.caption, design: .monospaced))
                                .foregroundColor(stage.inkSecondary)
                        }

                        if !descriptionText.isEmpty {
                            Text(descriptionText)
                                .font(.subheadline)
                                .foregroundColor(stage.inkPrimary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        if !detailText.isEmpty {
                            Text(detailText)
                                .font(.system(.footnote, design: .monospaced))
                                .foregroundColor(stage.inkPrimary)
                                .textSelection(.enabled)
                                .padding(12)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(innerShape.fill(stage.insetSurface))
                                .overlay(innerShape.strokeBorder(stage.hairline, lineWidth: 0.8))
                        }
                        if item["kind"].string == "question" {
                            ForEach(item["options"].list.indices, id: \.self) { i in
                                let option = item["options"].list[i]
                                Button {
                                    decide("answer&value=" + option["value"].string.or(option.string).encoded)
                                } label: {
                                    Text(option.first("label", "value").or(option.string))
                                        .frame(maxWidth: .infinity, minHeight: 44)
                                }
                                .buttonStyle(.bordered)
                            }
                            if item["reply"].bool() || item["custom"].bool() {
                                TextField("回复", text: $answer)
                                    .textFieldStyle(.roundedBorder)
                                Button {
                                    decide("answer&value=" + answer.encoded)
                                } label: {
                                    Text("发送")
                                        .frame(maxWidth: .infinity, minHeight: 44)
                                }
                                .buttonStyle(.borderedProminent)
                                .disabled(
                                    answer.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || answer.count > 500
                                )
                                if answer.count > 500 {
                                    Text("回复最多 500 字")
                                        .font(.caption)
                                        .foregroundColor(stage.warning)
                                }
                            }
                        }

                        actionButtons(compact: stackActions)
                            .padding(.top, 4)
                    }
                    .lineLimit(nil)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(16)
                    .background {
                        GeometryReader { content in
                            Color.clear.preference(key: DecisionHeight.self, value: content.size.height)
                        }
                    }
                }
                .onPreferenceChange(DecisionHeight.self) { contentHeight = $0 }
                .frame(maxHeight: contentHeight == 0 ? .infinity : contentHeight)
                .disabled(model.submitting)
                .background(outerShape.fill(stage.elevatedSurface))
                .overlay(
                    outerShape.strokeBorder(
                        highRisk ? stage.danger.opacity(stage.isDark ? 0.36 : 0.28) : stage.hairlineStrong,
                        lineWidth: 1
                    )
                )
                .shadow(color: .black.opacity(stage.isDark ? 0.55 : 0.16), radius: 24, x: 0, y: 12)
                .padding(16)
                .frame(width: width)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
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

    private var riskBadge: some View {
        HStack(spacing: 4) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.caption.weight(.semibold))
            Text("高风险")
                .font(.caption.weight(.semibold))
        }
        .fixedSize(horizontal: true, vertical: false)
        .foregroundColor(stage.danger)
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(Capsule(style: .continuous).fill(stage.danger.opacity(stage.isDark ? 0.14 : 0.10)))
        .overlay(Capsule(style: .continuous).strokeBorder(stage.danger.opacity(stage.isDark ? 0.34 : 0.26), lineWidth: 0.8))
    }

    @ViewBuilder
    private func actionButtons(compact: Bool) -> some View {
        if item["kind"].string == "question" {
            if item["reply"].bool() || (item["options"].list.isEmpty && !item["custom"].bool()) {
                Button {
                    model.answer(item, "skip")
                } label: {
                    Text(item["reply"].bool() ? "完成" : "知道了")
                        .frame(maxWidth: .infinity, minHeight: 44)
                }
                .buttonStyle(.bordered)
            }
        } else if compact {
            // Keep long labels and countdowns readable in narrow or enlarged layouts.
            VStack(spacing: 8) {
                Button {
                    decide("allow")
                } label: {
                    Text("允许一次")
                        .font(.body.weight(.semibold))
                        .foregroundColor(stage.isDark ? Color(panelHex: "050608") : .white)
                        .frame(maxWidth: .infinity, minHeight: 44)
                }
                .buttonStyle(.borderedProminent)
                .tint(stage.focalAccent)

                if item["always"].bool() {
                    alwaysButton(fullWidth: true)
                }

                Button(role: .destructive) {
                    model.answer(item, "deny")
                } label: {
                    Text("拒绝")
                        .font(.body.weight(.semibold))
                        .frame(maxWidth: .infinity, minHeight: 44)
                }
                .buttonStyle(.bordered)
                .tint(stage.danger)
            }
        } else {
            HStack(spacing: 12) {
                Button(role: .destructive) {
                    model.answer(item, "deny")
                } label: {
                    Text("拒绝")
                        .frame(minWidth: 72, minHeight: 44)
                }
                .buttonStyle(.bordered)
                .tint(stage.danger)

                Spacer()

                if item["always"].bool() {
                    alwaysButton(fullWidth: false)
                }

                Button {
                    decide("allow")
                } label: {
                    Text("允许一次")
                        .font(.body.weight(.semibold))
                        .foregroundColor(stage.isDark ? Color(panelHex: "050608") : .white)
                        .frame(minWidth: 96, minHeight: 44)
                }
                .buttonStyle(.borderedProminent)
                .tint(stage.focalAccent)
            }
        }
    }

    private func alwaysButton(fullWidth: Bool) -> some View {
        TimelineView(.periodic(from: .now, by: 1)) { time in
            let source = item["source"].string.lowercased() == "workbuddy" ? "workBuddy" : "opencode"
            let delay = min(60, max(0, model.config[source]["alwaysCountdownSec"].int(10)))
            let local = firstShown.addingTimeInterval(Double(delay)).timeIntervalSince(time.date)
            let server = (item["alwaysNotBefore"].double ?? 0) / 1000 - time.date.timeIntervalSince1970 - model.agentOffset
            let wait = max(0, local, server).rounded(.up)
            Button {
                confirm = "always"
            } label: {
                Text(wait > 0 ? "始终允许 · \(Int(wait))s" : "始终允许")
                    .monospacedDigit()
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: fullWidth ? .infinity : nil, minHeight: 44)
            }
            .buttonStyle(.bordered)
            .accessibilityLabel("始终允许")
            .accessibilityValue(wait > 0 ? "\(Int(wait)) 秒后可用" : "")
            .accessibilityHint("需要再次确认长期授权")
            .disabled(wait > 0)
        }
    }

    private func decide(_ decision: String) {
        if item["highRisk"].bool() { confirm = decision } else { model.answer(item, decision) }
    }
}
