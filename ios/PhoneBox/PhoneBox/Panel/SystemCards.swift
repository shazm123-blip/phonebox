import Combine
import PhoneBoxKit
import SwiftUI

enum Metric {
    static let historyLength = 90
    static let keys = [
        "cpu", "gpu", "ram", "swap", "vram", "down", "up", "ping", "cputemp", "gputemp", "cpupower", "gpupower",
        "gpuclock", "hotspot",
    ]
    static func value(_ key: String, _ state: Value) -> Double? {
        let pc = state["pc"]
        let gpu = pc["gpu"]
        switch key {
        case "cpu": return pc["cpu"].double
        case "gpu": return gpu["util"].double
        case "ram", "swap": return pc[key + "UsedGb"].double
        case "vram": return gpu["vramUsed"].double
        case "down", "net": return pc["netDownBps"].double
        case "up": return pc["netUpBps"].double
        case "ping": return state["ping"]["ms"].double
        case "cputemp": return pc["cpuTemp"].double
        case "gputemp": return gpu["temp"].double
        case "cpupower": return pc["cpuPower"].double
        case "gpupower": return gpu["power"].double
        case "gpuclock": return gpu["clock"].double
        case "hotspot": return gpu["hotSpot"].double
        default: return pc[key].double
        }
    }
    static func title(_ key: String) -> String {
        [
            "net": "网络", "up": "上传", "down": "下载", "cputemp": "CPU 温度", "gputemp": "GPU 温度",
            "cpupower": "CPU 功耗", "gpupower": "GPU 功耗", "gpuclock": "GPU 频率",
        ][key] ?? key.uppercased()
    }
    static func color(_ key: String) -> Color {
        let codes = [
            "cpu": "2dd4bf", "gpu": "84cc16", "vram": "84cc16", "ram": "a78bfa", "swap": "f472b6", "net": "f59e0b",
            "down": "f59e0b", "up": "60a5fa", "ping": "38bdf8", "gputemp": "f97316", "cputemp": "fb7185",
            "cpupower": "a3e635", "gpupower": "facc15", "gpuclock": "a78bfa", "hotspot": "ef4444",
        ]
        return Color(panelHex: codes[key] ?? "2dd4bf")
    }
    static func reading(_ key: String, _ state: Value, bits: Bool = false) -> String {
        guard let v = value(key, state) else { return "—" }
        switch key {
        case "ram", "swap", "vram": return String(format: "%.1f GB", v)
        case "up", "down", "net":
            let rate = bits ? v * 8 : v
            let unit = bits ? "bps" : "B/s"
            if rate >= 1e9 { return String(format: "%.1f G", rate / 1e9) + unit }
            if rate >= 1e6 { return String(format: rate >= 1e8 ? "%.0f M" : "%.1f M", rate / 1e6) + unit }
            if rate >= 1000 { return String(format: "%.0f K", floor(rate / 1000 + 0.5)) + unit }
            return String(format: "%.0f ", floor(rate + 0.5)) + unit
        case "ping": return String(format: "%.0f ms", v)
        case "cputemp", "gputemp", "hotspot": return String(format: "%.0f°C", floor(v + 0.5))
        case "cpupower", "gpupower": return String(format: "%.0f W", v)
        case "gpuclock": return String(format: "%.0f MHz", v)
        default: return String(format: "%.0f%%", v)
        }
    }
}

struct HistoryPlot: View {
    let series: [[Double]]
    let colors: [Color]
    let limit: Double
    var grid = false
    var historyLength: Int?
    var contentHeight: CGFloat?
    @Environment(\.displayScale) private var scale
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        Canvas { context, size in
            let light = scheme == .light
            if grid {
                let pixels = max(1, ((contentHeight ?? size.height).rounded() * scale).rounded())
                for n in 1...3 {
                    let y = (pixels * CGFloat(n) / 4).rounded() / scale
                    context.fill(
                        Path(CGRect(x: 0, y: y, width: size.width, height: 1 / scale)),
                        with: .color(light ? Color(panelHex: "bcbcbc") : .white.opacity(14.0 / 255)))
                }
            }
            let ceiling = max(1, limit, series.compactMap { $0.max() }.max() ?? 0)
            var paths: [(Path, Color, Int)] = []
            for (index, values) in series.enumerated() where values.count > 1 && colors.indices.contains(index) {
                let color = colors[index]
                let step = size.width / CGFloat(max(values.count, historyLength ?? 0) - 1)
                let start = size.width - CGFloat(values.count - 1) * step
                var line = Path()
                for (n, v) in values.enumerated() {
                    let y = size.height - min(1, max(0, v) / ceiling) * max(0, size.height - 4)
                    let point = CGPoint(x: start + CGFloat(n) * step, y: y)
                    if n == 0 { line.move(to: point) } else { line.addLine(to: point) }
                }
                paths.append((line, color, index))
                line.addLine(to: CGPoint(x: size.width, y: size.height))
                line.addLine(to: CGPoint(x: start, y: size.height))
                line.closeSubpath()
                context.fill(
                    line,
                    with: .linearGradient(
                        Gradient(colors: [color.opacity(light ? 24.0 / 255 : 85.0 / 255), color.opacity(0)]),
                        startPoint: .zero, endPoint: CGPoint(x: 0, y: size.height)))
            }
            for (path, color, index) in paths {
                context.stroke(
                    path, with: .color(color),
                    style: StrokeStyle(
                        lineWidth: 1.6, lineJoin: .round, dash: light && index > 0 ? [CGFloat(2 + index), 3] : []))
            }
        }.accessibilityHidden(true)
    }
}

struct MetricCard: View {
    let model: PanelModel
    let type: String
    let options: Value
    @ObservedObject var feed: PanelFeed
    private var bits: Bool { model.display["networkSpeedUnit"].string == "bits" }
    var keys: [String] {
        let array = options["metrics"].list.map(\.string)
        let first = options["metric"].string.or("cpu")
        return array.isEmpty ? (first == "net" ? ["down", "up"] : [first]) : Array(array.prefix(4))
    }
    var body: some View {
        let pc = feed.value["pc"]
        if type == "meters" {
            DinggaoSystemMetersCard(pc: pc)
        } else if type == "gpu" {
            ScrollView(.vertical, showsIndicators: false) {
                VStack(spacing: 12) {
                    CardHeading(pc["gpu"]["name"].string.or("GPU"), "memorychip")
                    DinggaoResourceMeterRow(
                        symbol: "memorychip",
                        title: "GPU",
                        used: pc["gpu"]["util"].double,
                        total: 100,
                        unit: "%"
                    )
                    DinggaoResourceMeterRow(
                        symbol: "cube.transparent",
                        title: "VRAM",
                        used: pc["gpu"]["vramUsed"].double,
                        total: pc["gpu"]["vramTotal"].double,
                        unit: "GB"
                    )
                }
            }
        } else if type == "gauge" {
            let key = keys.first ?? "cpu"
            let maxValue = key == "ram" ? pc["ramTotalGb"].double ?? 100 : options["max"].double ?? 100
            PanelRing(
                progress: (Metric.value(key, feed.value) ?? 0) / max(1, maxValue),
                value: Metric.reading(key, feed.value, bits: bits), title: Metric.title(key), color: Metric.color(key))
        } else if type == "stat" {
            statCard(pc)
        } else {
            chartCard(pc)
        }
    }

    @ViewBuilder
    private func chartCard(_ pc: Value) -> some View {
        let orderedKeys: [String] = {
            if keys.contains("down") && keys.contains("up") {
                return ["down", "up"] + keys.filter { $0 != "down" && $0 != "up" }
            }
            return keys
        }()
        let key = orderedKeys.first ?? "cpu"
        let extraKeys = Array(orderedKeys.dropFirst())
        let net = key == "down" && extraKeys.contains("up")
        let heading = net
            ? "网络"
            : key == "ram"
                ? "内存" : key == "cpu" ? "处理器" : key == "gpu" ? "图形" : Metric.title(key)
        let primaryLabel: String = {
            if net { return "↓" }
            if key == "up" { return "↑" }
            if key == "down" { return "↓" }
            return Metric.title(key)
        }()
        let info = net
            ? networkInfo
            : key == "gpu" ? pc["gpu"]["name"].string : key == "cpu" ? pc["cpuName"].string : ""
        let parts = reading(key, pc)
        let extraSeries: [DinggaoChartExtraSeries] = extraKeys.map { ek in
            let label = ek == "up" ? "↑" : (ek == "down" ? "↓" : Metric.title(ek))
            return DinggaoChartExtraSeries(
                key: ek,
                label: label,
                liveText: Metric.reading(ek, feed.value, bits: bits),
                history: model.history[ek] ?? []
            )
        }
        let ramTotal: Double? = {
            switch key {
            case "ram": return pc["ramTotalGb"].double
            case "swap": return pc["swapTotalGb"].double
            case "vram": return pc["gpu"]["vramTotal"].double
            default: return nil
            }
        }()
        let isPct = ["cpu", "gpu"].contains(key)
        let isNetRate = ["down", "up", "net"].contains(key)
        let utilPct: Double? = {
            if isPct { return Metric.value(key, feed.value) }
            if ["ram", "swap", "vram"].contains(key), let used = Metric.value(key, feed.value), let total = ramTotal, total > 0 {
                return used * 100.0 / total
            }
            return nil
        }()
        let tempC: Double? = {
            if isPct { return Metric.value(key + "temp", feed.value) }
            if ["cputemp", "gputemp", "hotspot"].contains(key) { return Metric.value(key, feed.value) }
            return nil
        }()
        let alert = DinggaoStatAlert.evaluate(utilizationPercent: utilPct, temperatureCelsius: tempC)
        let extraMax = extraSeries.compactMap { $0.history.max() }.max() ?? 0
        let ceiling: Double = {
            if net || isNetRate {
                return max(1024, max(model.history[key]?.max() ?? 0, extraMax) * 1.18)
            }
            if isPct { return max(100, extraMax) }
            if let total = ramTotal, total > 0 { return max(total, extraMax) }
            return max(1, max(model.history[key]?.max() ?? 0, extraMax) * 1.15)
        }()

        DinggaoOpticalScannerChartCard(
            title: heading,
            hardwareInfo: info,
            primaryKey: key,
            primaryLabel: primaryLabel,
            liveValue: parts.0,
            liveUnit: parts.1,
            livePillText: net ? "" : parts.2,
            primaryHistory: model.history[key] ?? [],
            extraSeries: extraSeries,
            tempHistory: isPct ? (model.history[key + "temp"] ?? []) : [],
            ceiling: ceiling,
            historyCapacity: Metric.historyLength,
            ramTotalGb: ramTotal,
            isPercentage: isPct,
            isNetworkRate: isNetRate,
            bits: bits,
            alert: alert
        )
    }

    @ViewBuilder
    private func statCard(_ pc: Value) -> some View {
        let key = keys.first ?? "cpu"
        let net = key == "down" && keys.contains("up")
        let heading = net ? "网络" : key == "ram" ? "内存" : Metric.title(key)
        let parts = reading(key, pc)
        let ramTotal: Double? = {
            switch key {
            case "ram": return pc["ramTotalGb"].double
            case "swap": return pc["swapTotalGb"].double
            case "vram": return pc["gpu"]["vramTotal"].double
            default: return nil
            }
        }()

        let pillText: String = {
            if net {
                let upRaw = Metric.reading("up", feed.value, bits: bits)
                return upRaw == "—" ? "" : "↑ " + upRaw
            }
            if ["ram", "swap", "vram"].contains(key), let used = Metric.value(key, feed.value), let total = ramTotal, total > 0 {
                return "\(number(used)) / \(number(total)) GB"
            }
            return parts.2
        }()

        let cornerTag: String = {
            if net, let pingMs = feed.value["ping"]["ms"].double {
                return String(format: "%.0f ms", pingMs)
            }
            return "实时"
        }()

        let utilPct: Double? = {
            if ["cpu", "gpu"].contains(key) { return Metric.value(key, feed.value) }
            if ["ram", "swap", "vram"].contains(key), let used = Metric.value(key, feed.value), let total = ramTotal, total > 0 {
                return used * 100.0 / total
            }
            return nil
        }()
        let tempC: Double? = {
            if ["cpu", "gpu"].contains(key) { return Metric.value(key + "temp", feed.value) }
            if ["cputemp", "gputemp", "hotspot"].contains(key) { return Metric.value(key, feed.value) }
            return nil
        }()
        let alert = DinggaoStatAlert.evaluate(utilizationPercent: utilPct, temperatureCelsius: tempC)

        let ceiling: Double = {
            if net {
                return max(1024, max(model.history["down"]?.max() ?? 0, model.history["up"]?.max() ?? 0) * 1.18)
            }
            if ["cpu", "gpu"].contains(key) { return 100 }
            if let total = ramTotal, total > 0 { return total }
            return max(1, (model.history[key]?.max() ?? 0) * 1.15)
        }()

        DinggaoStatCardView(
            title: heading,
            primaryKey: key,
            secondaryKey: net ? "up" : nil,
            liveValue: parts.0,
            liveUnit: parts.1,
            livePillText: pillText,
            liveCornerTag: cornerTag,
            primaryHistory: model.history[key] ?? [],
            secondaryHistory: net ? (model.history["up"] ?? []) : [],
            tempHistory: ["cpu", "gpu"].contains(key) ? (model.history[key + "temp"] ?? []) : [],
            ceiling: ceiling,
            historyCapacity: Metric.historyLength,
            ramTotalGb: ramTotal,
            bits: bits,
            alert: alert,
            suppressShadow: model.display["noShadows"].bool()
        )
    }

    private var networkInfo: String {
        let ping = feed.value["ping"]
        let loss = ping["lossPct"].double.map { "丢包 \(number($0))%" } ?? ""
        return joined(ping["ms"].double.map { String(format: "Ping %.0f ms", $0) } ?? "", loss)
    }
    private func number(_ value: Double) -> String {
        String(format: "%.1f", value).replacingOccurrences(of: ".0", with: "", options: .anchored.union(.backwards))
    }
    private func reading(_ key: String, _ pc: Value) -> (String, String, String) {
        let raw = Metric.reading(key, feed.value, bits: bits)
        if ["cpu", "gpu"].contains(key) {
            let temp = Metric.value(key + "temp", feed.value).map { String(format: "%.0f°C", floor($0 + 0.5)) } ?? ""
            return (raw.replacingOccurrences(of: "%", with: ""), raw == "—" ? "" : "%", temp)
        }
        if ["ram", "swap", "vram"].contains(key), let used = Metric.value(key, feed.value),
            let total = (key == "vram" ? pc["gpu"]["vramTotal"] : pc[key + "TotalGb"]).double, total > 0
        {
            return (String(format: "%.0f", used * 100 / total), "%", number(used) + " / " + number(total) + " GB")
        }
        if ["cputemp", "gputemp", "hotspot"].contains(key), let temp = Metric.value(key, feed.value) {
            return (String(format: "%.0f", floor(temp + 0.5)), "°C", "")
        }
        let parts = raw.split(separator: " ")
        let sub =
            key == "down" && keys.contains("up")
            ? joined(
                "↑ " + Metric.reading("up", feed.value, bits: bits),
                feed.value["ping"]["ms"].double == nil ? "" : Metric.reading("ping", feed.value)) : ""
        return (String(parts.first ?? "—"), parts.dropFirst().joined(separator: " "), sub)
    }
}

struct PanelRing: View {
    let progress: Double
    let value, title: String
    let color: Color
    var body: some View {
        VStack(spacing: 8) {
            GeometryReader { geo in
                let d = min(geo.size.width, geo.size.height)
                let width = max(3, d * 0.075)
                ZStack {
                    Circle().stroke(color.opacity(0.14), lineWidth: width)
                    Circle().trim(from: 0, to: min(1, max(0, progress)))
                        .stroke(color, style: StrokeStyle(lineWidth: width, lineCap: .round)).rotationEffect(
                            .degrees(-90))
                    Text(value).font(.system(size: max(12, d * 0.23), weight: .semibold, design: .rounded))
                        .monospacedDigit().lineLimit(1).minimumScaleFactor(0.45).padding(5)
                }.padding(width / 2).frame(width: d, height: d).position(x: geo.size.width / 2, y: geo.size.height / 2)
            }
            Text(title).font(.subheadline.weight(.medium)).lineLimit(2).minimumScaleFactor(0.65).multilineTextAlignment(
                .center)
        }.accessibilityElement(children: .combine)
    }
}

struct QuotaCard: View {
    @ObservedObject var feed: PanelFeed
    let work: PanelFeed
    let options, defaults: Value
    let single: Bool
    @Environment(\.panelReadingWidth) private var readingWidth
    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @State private var index = 0
    @State private var last = Date()
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @State private var rotationPaused = false

    private var providers: [Value] {
        let filter = options["providers"] == .null ? defaults["providers"] : options["providers"]
        let ids = filter.list.map(\.string)
        return feed.value["providers"].list.filter { p in
            let id = p["id"].string
            if single { return id == options["provider"].string.or("claude") }
            return filter == .null || ids.contains(id) || ids.contains(String(id.prefix { $0 != "@" }))
        }
    }
    private var rotating: Bool { !single && options["rotate"].bool(defaults["rotate"].bool(true)) }

    private func advance() {
        guard !providers.isEmpty else { return }
        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.24)) {
            index = (index + 1) % providers.count
        }
        last = Date()
    }

    var body: some View {
        let overview = feed.value["overview"]
        let items = providers
        let requested = single ? 1 : options["pageSize"].int(defaults["pageSize"].int(2))
        // In the scrolling page every provider fits. Keep the content stable while reading.
        let showAll = readingWidth != nil || requested <= 0 || (!single && !rotating)
        let n = min(items.count, showAll ? items.count : min(6, requested))

        VStack(spacing: 10) {
            if !single && options["showOverview"].bool() && overview != .null {
                DisclosureGroup("用量总览 · " + overview["windowDays"].string + " 天") {
                    ScrollView {
                        InfoRow("预估费用", value: joined(overview["totalCost"].string, overview["currencyCode"].string))
                        InfoRow("Token", value: overview["totalTokens"].string)
                        let rows = overview["subscriptions"].list + overview["topModels"].list
                        ForEach(rows.indices, id: \.self) { i in
                            let row = rows[i]
                            DetailLine(
                                row.first("modelName", "name"),
                                joined(
                                    row["tokens"].string, row["cost"].string,
                                    row["currencyCode"].string.or(overview["currencyCode"].string)))
                        }
                    }
                }
                .foregroundColor(stage.inkPrimary)
            }

            if n == 0 {
                CardEmpty("暂无额度数据", "chart.pie")
            } else {
                let visibleIndicesList = (0..<n).map { (index + $0) % items.count }
                let visible = visibleIndicesList.map { items[$0] }

                if !single && items.count > n {
                    DinggaoQuotaProviderBar(
                        providers: items,
                        visibleIndices: Set(visibleIndicesList),
                        rotating: rotating && !voiceOver,
                        paused: rotationPaused,
                        onSelect: { picked in
                            withAnimation(reduceMotion ? nil : .easeOut(duration: 0.24)) {
                                index = picked % items.count
                            }
                            last = Date()
                        },
                        onTogglePause: {
                            rotationPaused.toggle()
                            last = Date()
                        }
                    )
                }

                let shouldRotate = rotating && !voiceOver && !rotationPaused && items.count > n && scenePhase == .active
                let interval = max(2, options["rotateInterval"].int(defaults["rotateInterval"].int(8)))
                Group {
                    if readingWidth != nil {
                        VStack(spacing: 12) {
                            ForEach(visible.indices, id: \.self) { i in
                                QuotaProvider(p: visible[i], work: work, options: options, single: single)
                            }
                        }
                    } else {
                        GeometryReader { geo in
                            let wide = geo.size.width > 420
                            let gap: CGFloat = 12
                            let w = wide ? max(1, (geo.size.width - gap * CGFloat(n - 1)) / CGFloat(n)) : geo.size.width
                            let h = wide ? geo.size.height : max(1, (geo.size.height - gap * CGFloat(n - 1)) / CGFloat(n))

                            ZStack(alignment: .topLeading) {
                                ForEach(visible.indices, id: \.self) { i in
                                    let provider = visible[i]
                                    QuotaProvider(p: provider, work: work, options: options, single: single)
                                        .id(provider["id"].string + "-\(i)")
                                        .frame(width: w, height: h)
                                        .offset(x: wide ? CGFloat(i) * (w + gap) : 0, y: wide ? 0 : CGFloat(i) * (h + gap))
                                }
                            }
                            .frame(width: geo.size.width, height: geo.size.height, alignment: .topLeading)
                        }
                    }
                }
                .contentShape(Rectangle())
                .onTapGesture {
                    if items.count > n { advance() }
                }
                .task(id: "\(shouldRotate)-\(interval)-\(items.count)-\(n)-\(last.timeIntervalSinceReferenceDate)") {
                    guard shouldRotate else { return }
                    try? await Task.sleep(nanoseconds: UInt64(interval) * 1_000_000_000)
                    guard !Task.isCancelled else { return }
                    advance()
                }
            }
        }
    }
}

private struct QuotaProvider: View {
    let p: Value
    let work: PanelFeed
    let options: Value
    let single: Bool
    private var isAntigravity: Bool {
        !single && p["id"].string.lowercased().split(separator: "@").first == "antigravity"
    }
    @Environment(\.panelReadingWidth) private var readingWidth
    @Environment(\.dinggaoStage) private var stage

    private static let sameDayFormatter: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "zh_CN")
        f.dateFormat = "HH:mm"
        return f
    }()

    private static let otherDayFormatter: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "zh_CN")
        f.dateFormat = "EEE HH:mm"
        return f
    }()

    var body: some View {
        let limits = PanelRuntime.quotaLimits(p, index: single ? options["limit"].int() : nil)
        let horizontal = DinggaoQuotaFormat.prefersHorizontalMeters(limitCount: limits.count, isSingleWidget: single)
        let symbolName = DinggaoProviderEmblem.systemSymbol(for: p["id"].string)
        let shape = RoundedRectangle(cornerRadius: 20, style: .continuous)
        let now = Date()

        Group {
            if readingWidth != nil {
                VStack(alignment: .leading, spacing: 10) {
                    let name = p["name"].string.or(p["id"].string)
                    HStack {
                        Image(systemName: symbolName).foregroundColor(stage.focalAccent)
                        Text(name).foregroundColor(stage.inkPrimary)
                    }
                    .font(.headline)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(name)
                    let plan = p["plan"].string
                    let age = p["updatedAt"].double.map { DinggaoQuotaFormat.relativeAge(now.timeIntervalSince1970 - $0 / 1000) }
                    let subtitle = joined(plan.lowercased() == name.lowercased() ? "" : plan, age ?? "")
                    if !subtitle.isEmpty { Text(subtitle).font(.caption).foregroundColor(stage.inkSecondary) }
                    if isAntigravity {
                        antigravityContent(limits, now: now)
                    } else {
                        if limits.isEmpty && p["error"].string.isEmpty { CardEmpty("暂无数据") }
                        horizontalMeters(limits, now: now)
                    }
                    if !single && options["sessionDetails"].bool(true) && p["codex"] != .null {
                        DinggaoCodexSessionFooter(codex: p["codex"])
                    }
                    if !p["extra"].string.isEmpty {
                        Text(p["extra"].string).font(.caption).foregroundColor(stage.inkSecondary)
                    }
                    if !p["error"].string.isEmpty {
                        Text(p["error"].string).font(.caption).foregroundColor(stage.danger)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(16)
            } else {
                gridProvider(limits: limits, horizontal: horizontal, symbolName: symbolName, now: now)
            }
        }
        .background(shape.fill(stage.surface))
        .clipShape(shape)
        .overlay(shape.strokeBorder(stage.hairline, lineWidth: 0.85))
        .shadow(
            color: (stage.isDark || stage.noShadows) ? .clear : Color(panelHex: "0F172A").opacity(0.045),
            radius: 8, x: 0, y: 2
        )
    }

    private func gridProvider(limits: [Value], horizontal: Bool, symbolName: String, now: Date) -> some View {
        GeometryReader { geo in
            let hPad: CGFloat = min(18, max(12, geo.size.width * 0.036))
            let vPad: CGFloat = min(16, max(11, geo.size.height * 0.032))
            let hasCriticalExtra = p["extra"].string.lowercased().contains("limit reached") || !p["error"].string.isEmpty

            VStack(alignment: .leading, spacing: 0) {
                // Provider Architectural Header (Monochrome SF Symbol emblem + bold title + clean plan badge + Chinese age)
                HStack(spacing: 9) {
                    Image(systemName: symbolName)
                        .accessibilityHidden(true)
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundColor(stage.focalAccent)
                        .frame(width: 28, height: 28)
                        .background(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .fill(stage.insetSurface)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .strokeBorder(stage.hairline, lineWidth: 0.75)
                        )

                    Text(p["name"].string.or(p["id"].string))
                        .font(.system(size: min(19, max(15, geo.size.width * 0.038)), weight: .semibold))
                        .foregroundColor(stage.inkPrimary)
                        .lineLimit(1)

                    let plan = p["plan"].string
                    if !plan.isEmpty && plan.lowercased() != p["name"].string.lowercased() {
                        Text(plan)
                            .font(.system(size: 11, weight: .medium, design: .monospaced))
                            .foregroundColor(stage.inkTertiary)
                            .lineLimit(1)
                    }

                    Spacer(minLength: 4)

                    if let ts = p["updatedAt"].double {
                        Text(DinggaoQuotaFormat.relativeAge(now.timeIntervalSince1970 - ts / 1000.0))
                            .font(.system(size: 11, weight: .medium, design: .monospaced))
                            .monospacedDigit()
                            .foregroundColor(stage.inkTertiary)
                            .lineLimit(1)
                    }
                }
                .padding(.bottom, horizontal ? 12 : 8)

                // Adaptive Scheme C Body: 1-3 limits -> #84/#04 Radial Dials | 4+ limits -> Monthly Budget Cap Meters
                if isAntigravity {
                    antigravityContent(limits, now: now)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                } else if limits.isEmpty {
                    CardEmpty(p["error"].string.or("暂无数据"))
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else if horizontal {
                    horizontalMeters(limits, now: now)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                } else {
                    radialDials(limits, now: now, cardSize: geo.size)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }

                // Codex Local Session Context Window Meter Footer
                if !single && options["sessionDetails"].bool(true) && p["codex"] != .null && geo.size.height > 290 {
                    DinggaoCodexSessionFooter(codex: p["codex"])
                }

                // Footer extra / error notice strip
                if geo.size.height > 175 && !p.first("extra", "error").isEmpty {
                    HStack(spacing: 6) {
                        if hasCriticalExtra {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundColor(stage.danger)
                        }
                        if !p["extra"].string.isEmpty {
                            Text(p["extra"].string)
                                .font(.system(size: 11.5, weight: hasCriticalExtra ? .semibold : .medium))
                                .foregroundColor(hasCriticalExtra ? stage.danger : stage.inkSecondary)
                                .lineLimit(1)
                                .minimumScaleFactor(0.8)
                        }
                        Spacer(minLength: 4)
                        if !p["error"].string.isEmpty {
                            Text(p["error"].string)
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundColor(stage.danger)
                                .lineLimit(1)
                        }
                    }
                    .padding(.top, 8)
                }
            }
            .padding(.horizontal, hPad)
            .padding(.vertical, vPad)
        }
    }

    private func radialDials(_ limits: [Value], now: Date, cardSize: CGSize) -> some View {
        let stacked = cardSize.width <= cardSize.height * 0.72 && limits.count > 1
        let gap: CGFloat = min(22, max(10, cardSize.width * 0.032))

        return Group {
            if stacked {
                VStack(spacing: gap) {
                    ForEach(limits.indices, id: \.self) { i in
                        dialItem(limits[i], now: now, showDetails: cardSize.height > 200)
                    }
                }
            } else {
                HStack(spacing: gap) {
                    ForEach(limits.indices, id: \.self) { i in
                        dialItem(limits[i], now: now, showDetails: cardSize.height > 175)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                }
            }
        }
    }

    private func dialItem(_ limit: Value, now: Date, showDetails: Bool) -> some View {
        let info = evaluateLimit(limit, now: now)
        let secondaryHint: String? = {
            if let pct = info.percent, pct.isFinite, p["id"].string.lowercased().hasPrefix("codex") {
                let clamped = min(100, max(0, pct))
                return String(format: "剩余 %.0f%%", max(0, 100 - clamped))
            }
            if let expected = limit["expectedPercent"].double {
                return String(format: "预期 %.0f%%", expected)
            }
            return nil
        }()

        return DinggaoQuotaArcDial(
            label: info.label,
            percent: info.percent,
            elapsedFraction: info.elapsed,
            severity: info.severity,
            statusText: info.statusText,
            resetLine: info.resetLine,
            secondaryHint: secondaryHint,
            showDetails: showDetails
        )
    }

    private func antigravityContent(_ limits: [Value], now: Date) -> some View {
        PanelList {
            VStack(alignment: .leading, spacing: 12) {
                if limits.isEmpty {
                    Text("暂无额度数据").font(.callout).foregroundColor(stage.inkSecondary)
                }
                ForEach(AntigravityQuotaFamily.groups(limits)) { family in
                    VStack(alignment: .leading, spacing: 8) {
                        if !family.name.isEmpty {
                            Text(family.name)
                                .panelFont(size: 14, weight: .semibold)
                                .foregroundColor(stage.inkPrimary)
                                .accessibilityAddTraits(.isHeader)
                        }
                        ForEach(family.limits.indices, id: \.self) { i in
                            let limit = family.limits[i]
                            let info = evaluateLimit(limit, now: now)
                            let expired = (limit["resetsAt"].double ?? .infinity) <= now.timeIntervalSince1970 * 1000
                            AntigravityWindowRow(
                                label: info.label, percent: info.percent, severity: info.severity,
                                elapsed: expired ? nil : info.elapsed, status: expired ? "" : info.statusText,
                                reset: expired ? "等待额度更新" : (info.resetLine.isEmpty ? "未提供重置时间" : "重置 " + info.resetLine)
                            )
                        }
                    }
                    .padding(12)
                    .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(stage.insetSurface))
                }
                if options["sessionDetails"].bool(true) && p["id"].string.lowercased() == "antigravity" {
                    AntigravitySessionSummary(work: work)
                }
            }
            .padding(.vertical, 2)
        }
    }

    private func horizontalMeters(_ limits: [Value], now: Date) -> some View {
        PanelList {
            VStack(spacing: 10) {
                ForEach(limits.indices, id: \.self) { i in
                    let info = evaluateLimit(limits[i], now: now)
                    DinggaoQuotaCapMeterRow(
                        label: info.label,
                        percent: info.percent,
                        elapsedFraction: info.elapsed,
                        severity: info.severity,
                        statusText: info.statusText,
                        resetLine: info.resetLine
                    )
                }
            }
            .padding(.vertical, 2)
        }
    }

    private struct EvaluatedLimit {
        let label: String
        let percent: Double?
        let elapsed: Double?
        let severity: DinggaoQuotaSeverity
        let statusText: String
        let resetLine: String
    }

    private func evaluateLimit(_ limit: Value, now: Date) -> EvaluatedLimit {
        let label = DinggaoQuotaFormat.localizeLimitLabel(limit["label"].string)
        let pct = limit["percent"].double
        let win = limit["windowSec"].double
        let resetDate = limit["resetsAt"].double.map { Date(timeIntervalSince1970: $0 / 1000.0) }
        let remaining = resetDate?.timeIntervalSince(now)
        let severity = DinggaoQuotaSeverity.evaluate(percent: pct, serverSeverity: limit["severity"].string)
        let (elapsed, pace) = DinggaoQuotaPace.evaluate(
            percent: pct,
            windowSeconds: win,
            remainingSeconds: remaining
        )

        let statusText: String = {
            switch pace {
            case .exhausted: return "已达上限"
            case .burningFast(let untilFull): return "\(DinggaoQuotaFormat.duration(untilFull))后用尽"
            case .fast: return "使用较快"
            case .onTrack:
                switch severity {
                case .critical: return "接近上限"
                case .warning: return "用量偏高"
                case .normal: return "进度正常"
                }
            case .comfortable:
                switch severity {
                case .critical: return "接近上限"
                case .warning: return "用量偏高"
                case .normal: return "余量充足"
                }
            case .unknown:
                switch severity {
                case .critical: return "接近上限"
                case .warning: return "用量偏高"
                case .normal: return ""
                }
            case .idle: return pct == nil ? "暂无数据" : "待机空闲"
            }
        }()

        let resetLine: String = {
            if let resetDate, let remaining {
                let fmt = Calendar.current.isDate(resetDate, inSameDayAs: now)
                    ? Self.sameDayFormatter
                    : Self.otherDayFormatter
                return "\(fmt.string(from: resetDate)) · \(DinggaoQuotaFormat.duration(remaining))后"
            }
            return limit["resetDescription"].string
        }()

        return EvaluatedLimit(
            label: label,
            percent: pct,
            elapsed: elapsed,
            severity: severity,
            statusText: statusText,
            resetLine: resetLine
        )
    }
}
