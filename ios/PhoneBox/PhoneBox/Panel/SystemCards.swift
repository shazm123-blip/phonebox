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
    @Environment(\.panelCellHeight) private var cellHeight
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
            resources(pc)
        } else if type == "gpu" {
            ScrollView {
                VStack(spacing: 10) {
                    CardHeading(pc["gpu"]["name"].string.or("GPU"), "memorychip")
                    meter("GPU", pc["gpu"]["util"], .number(100), "%", Metric.color("gpu"))
                    meter("VRAM", pc["gpu"]["vramUsed"], pc["gpu"]["vramTotal"], " GB", Metric.color("vram"))
                }
            }
        } else if type == "gauge" {
            let key = keys.first ?? "cpu"
            let maxValue = key == "ram" ? pc["ramTotalGb"].double ?? 100 : options["max"].double ?? 100
            PanelRing(
                progress: (Metric.value(key, feed.value) ?? 0) / max(1, maxValue),
                value: Metric.reading(key, feed.value, bits: bits), title: Metric.title(key), color: Metric.color(key))
        } else {
            GeometryReader { geo in
                let key = keys.first ?? "cpu"
                let stat = type == "stat"
                let height = cellHeight ?? geo.size.height
                let size: CGFloat =
                    stat ? min(40, max(16, (height - 22) * 0.3)) : min(34, max(18, (height - 11) * 0.15))
                let net = key == "down" && keys.contains("up")
                let heading =
                    net
                    ? "网络"
                    : key == "ram"
                        ? "内存" : !stat && key == "cpu" ? "处理器" : !stat && key == "gpu" ? "图形" : Metric.title(key)
                let info =
                    net
                    ? networkInfo : key == "gpu" ? pc["gpu"]["name"].string : key == "cpu" ? pc["cpuName"].string : ""
                VStack(alignment: .leading, spacing: 0) {
                    HStack {
                        PanelCaption(name: heading, color: Metric.color(key))
                        Spacer(minLength: 2)
                        if !stat { Text(info).font(.system(size: 11)).foregroundColor(.panelMuted) }
                    }.frame(height: 14).padding(.bottom, 1)
                    if !stat && keys.count > 1 {
                        HStack(spacing: 14) {
                            ForEach(keys.indices, id: \.self) { i in
                                let k = keys[i]
                                let prefix = k == "up" ? "↑ " : k == "down" ? "↓ " : Metric.title(k) + " "
                                (Text(prefix).font(.system(size: 12))
                                    + Text(Metric.reading(k, feed.value, bits: bits)).kerning(-0.4).font(
                                        .system(size: 20, weight: .semibold)))
                                    .foregroundColor(Metric.color(k))
                            }
                        }.frame(height: 25)
                    } else {
                        let parts = reading(key, pc)
                        HStack(alignment: .firstTextBaseline, spacing: stat ? 2 : 3) {
                            Text(parts.0).kerning(-0.02 * size).font(.system(size: size, weight: .medium))
                            Text(parts.1).offset(x: -0.5).font(.system(size: stat ? 15 : 12.5)).foregroundColor(
                                .panelMuted)
                            if !stat && !parts.2.isEmpty {
                                Spacer()
                                Text(parts.2).font(.system(size: 11)).padding(.horizontal, 7).frame(height: 20)
                                    .background(
                                        Color.primary.opacity(15.0 / 255),
                                        in: RoundedRectangle(cornerRadius: 8, style: .circular)
                                    ).foregroundColor(Color(panelHex: "cdd5df"))
                            }
                        }.frame(height: (size * 1.23).rounded()).offset(y: stat ? 0.5 : 0)
                        if stat && !parts.2.isEmpty {
                            Text(parts.2).font(.system(size: 13)).foregroundColor(.panelMuted).frame(height: 17)
                        }
                    }
                    if !stat {
                        HistoryPlot(
                            series: keys.map { model.history[$0] ?? [] }, colors: keys.map(Metric.color),
                            limit: historyLimit(net), grid: true, historyLength: Metric.historyLength,
                            contentHeight: height - 30 - (keys.count > 1 ? 25 : (size * 1.23).rounded())
                        )
                        .padding(.horizontal, -12).padding(.top, 4).padding(.bottom, 1)
                    }
                }.lineLimit(1).minimumScaleFactor(0.5).monospacedDigit().padding(.top, stat ? 11 : 10).padding(
                    .horizontal, 13
                )
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .background(alignment: .bottom) {
                    if stat {
                        HistoryPlot(
                            series: keys.map { model.history[$0] ?? [] }, colors: keys.map(Metric.color),
                            limit: historyLimit(net), historyLength: Metric.historyLength
                        )
                        .frame(height: height * 0.52).opacity(0.5).padding([.horizontal, .bottom], 1)
                    }
                }
            }
        }
    }
    private func historyLimit(_ net: Bool) -> Double {
        if net {
            return max(1, model.history["down"]?.max() ?? 0, model.history["up"]?.max() ?? 0) * 1.15
        }
        return keys.contains("cpu") || keys.contains("gpu") ? 100 : 0
    }

    private var networkInfo: String {
        let ping = feed.value["ping"]
        let loss = ping["lossPct"].double.map { "丢包 \(number($0))%" } ?? ""
        return joined(ping["ms"].double.map { String(format: "Ping %.0f 毫秒", $0) } ?? "", loss)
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
        let parts = raw.split(separator: " ")
        let sub =
            key == "down" && keys.contains("up")
            ? joined(
                "↑ " + Metric.reading("up", feed.value, bits: bits),
                feed.value["ping"]["ms"].double == nil ? "" : Metric.reading("ping", feed.value)) : ""
        return (String(parts.first ?? "—"), parts.dropFirst().joined(separator: " "), sub)
    }
    private func resources(_ pc: Value) -> some View {
        let gpu = pc["gpu"]
        let disks = pc["disks"].list
        let uptime = pc["uptimeSec"].int()
        let rows =
            1 + ((gpu["vramTotal"].double ?? 0) > 0 ? 1 : 0) + (pc["swapTotalGb"].int() > 0 ? 1 : 0)
            + (disks.isEmpty ? 0 : 1)
        return VStack(spacing: 8) {
            HStack {
                PanelCaption(name: "内存", color: Metric.color("ram"))
                Spacer()
                if uptime > 0 {
                    Text("已运行 \(uptime/3600) 小时 \(uptime/60%60) 分钟").font(.system(size: 11)).foregroundColor(
                        .panelMuted)
                }
            }.frame(height: 14)
            GeometryReader { geo in
                let extra = max(
                    0, ((cellHeight.map { $0 - 43 } ?? geo.size.height) - CGFloat(rows * 29 - 6)) / CGFloat(rows + 1))
                VStack(spacing: 6 + extra) {
                    meter("内存", pc["ramUsedGb"], pc["ramTotalGb"], " GB", Metric.color("ram"))
                    if (gpu["vramTotal"].double ?? 0) > 0 {
                        meter(
                            joined("VRAM", gpu["name"].string), gpu["vramUsed"], gpu["vramTotal"], " GB",
                            Metric.color("vram"))
                    }
                    if pc["swapTotalGb"].int() > 0 {
                        meter("Swap", pc["swapUsedGb"], pc["swapTotalGb"], " GB", Metric.color("swap"))
                    }
                    if !disks.isEmpty {
                        HStack(spacing: 8) {
                            ForEach(disks.indices, id: \.self) { i in
                                let disk = disks[i]
                                meter(
                                    disk["name"].string == "/" ? "磁盘" : disk["name"].string, disk["usedGb"],
                                    disk["totalGb"], "", Color(panelHex: "94a3b8"))
                            }
                        }
                    }
                }.padding(.top, extra)
            }
        }.padding(.horizontal, 13).padding(.top, 10).padding(.bottom, 11)
    }
    private func meter(_ name: String, _ value: Value, _ total: Value, _ suffix: String, _ color: Color) -> some View {
        let ratio = min(1, max(0, (value.double ?? 0) / max(1, total.double ?? 1)))
        return VStack(spacing: 3) {
            HStack(spacing: 3) {
                Text(name).foregroundColor(.panelMuted)
                Spacer(minLength: 0)
                if let n = value.double, let t = total.double, t > 0 {
                    Text(
                        suffix.isEmpty ? String(format: "%.0f%%", ratio * 100) : number(n) + " / " + number(t) + suffix
                    ).monospacedDigit().foregroundColor(Color(panelHex: "d5dce5"))
                } else {
                    Text("—")
                }
            }.font(.system(size: 11.5)).lineLimit(1).minimumScaleFactor(0.5).frame(height: 14)
            GeometryReader { geo in
                Capsule().fill(Color.primary.opacity(20.0 / 255)).overlay(alignment: .leading) {
                    Capsule().fill(color).frame(width: geo.size.width * ratio)
                }
            }.frame(height: 6)
        }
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
    let options, defaults: Value
    let single: Bool
    @State private var index = 0
    @State private var last = Date()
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
        index = (index + 1) % max(1, providers.count)
        last = Date()
    }
    var body: some View {
        let overview = feed.value["overview"]
        let items = providers
        let requested = single ? 1 : options["pageSize"].int(defaults["pageSize"].int(2))
        let n = min(items.count, requested <= 0 || (!single && !rotating) ? items.count : min(6, requested))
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
        }
        if n == 0 {
            CardEmpty("暂无额度数据", "chart.pie")
        } else {
            GeometryReader { geo in
                let visible = (0..<n).map { items[(index + $0) % items.count] }
                let wide = geo.size.width > 420
                let insets = visible.map { CGFloat($0["limits"].list.count >= 4 ? 22 : 30) }
                let weights = visible.map {
                    items.count > n && n == 2 ? 1.0 : Double(max(1, $0["limits"].list.count)) + 0.3
                }
                let free = max(0, geo.size.width - insets.reduce(0, +) - CGFloat(n - 1) * 10)
                ZStack(alignment: .topLeading) {
                    ForEach(visible.indices, id: \.self) { i in
                        let width = insets[i] + free * weights[i] / weights.reduce(0, +)
                        let x =
                            insets.prefix(i).reduce(0, +) + free * weights.prefix(i).reduce(0, +) / weights.reduce(0, +)
                            + CGFloat(i * 10)
                        let h = max(1, (geo.size.height + 10) / CGFloat(n) - 10)
                        QuotaProvider(p: visible[i], options: options, single: single)
                            .frame(width: wide ? width : geo.size.width, height: wide ? geo.size.height : h)
                            .offset(x: wide ? x : 0, y: wide ? 0 : CGFloat(i) * (h + 10))
                    }
                }.frame(width: geo.size.width, height: geo.size.height, alignment: .topLeading)
            }
            .contentShape(Rectangle()).onTapGesture { if items.count > n { advance() } }
            .onReceive(Timer.publish(every: 1, on: .main, in: .common).autoconnect()) { now in
                let interval = options["rotateInterval"].int(defaults["rotateInterval"].int(8))
                if rotating && items.count > n && now.timeIntervalSince(last) >= Double(max(2, interval)) { advance() }
            }
        }
    }
}

private struct QuotaProvider: View {
    let p, options: Value
    let single: Bool
    @Environment(\.colorScheme) private var scheme
    private var style: (String, String) {
        let id = String(p["id"].string.prefix { $0 != "@" })
        return [
            "codex": ("◎", scheme == .light ? "161616" : "e5e7eb"), "antigravity": ("✦", "38bdf8"),
            "claude": ("✳", "d97757"), "commandcode": ("⌘", "fbbf24"), "cursor": ("◆", "67e8f9"),
            "grok": ("✶", "f8fafc"), "ollama": ("◉", "a5b4fc"), "zai": ("◇", "4ade80"), "minimax": ("◆", "f472b6"),
            "cline": ("⬡", "7dd3fc"), "vibe": ("◇", "9b59b6"),
        ][id] ?? ("●", "94a3b8")
    }
    var body: some View {
        let limits = PanelRuntime.quotaLimits(p, index: single ? options["limit"].int() : nil)
        let compact = limits.count >= 4
        let color = Color(panelHex: style.1)
        let shape = RoundedRectangle(cornerRadius: 18, style: .circular)
        GeometryReader { geo in
            let base = min(geo.size.width, geo.size.height)
            let font = max(14, min(21, base * 0.02 + 9))
            let size = max(11, min(16, base * 0.018 + 5))
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 8) {
                    Text(style.0).font(.system(size: font * 1.13)).foregroundColor(color)
                        .frame(width: style.0 == "✦" ? font * 0.68 : nil).minimumScaleFactor(1)
                    Text(p["name"].string).fontWeight(.bold).offset(y: -0.5)
                    if !p["plan"].string.isEmpty {
                        Text(p["plan"].string).font(.system(size: font * 0.73, weight: .semibold)).foregroundColor(
                            color
                        )
                        .padding(.horizontal, 8).padding(.vertical, 2).background(
                            color.opacity(0.15), in: RoundedRectangle(cornerRadius: 7))
                    }
                    Spacer(minLength: 0)
                    if let ts = p["updatedAt"].double {
                        Text(duration(Date().timeIntervalSince1970 - ts / 1000) + " ago").offset(y: 1).font(
                            .system(size: font * 0.73)
                        )
                        .foregroundColor(.panelDim)
                    }
                }.font(.system(size: font)).frame(height: max(19, (font * 1.2).rounded() + 1)).padding(
                    .bottom, compact ? 2 : 0)
                if limits.isEmpty {
                    CardEmpty(p["error"].string.or("暂无数据"))
                } else {
                    rings(limits, color, compact, size, geo.size)
                }
                if !single && options["sessionDetails"].bool(true) && p["codex"] != .null && geo.size.height > 300 {
                    details(p["codex"], base: base)
                }
                if geo.size.height > 175 && !p.first("extra", "error").isEmpty {
                    HStack {
                        Text(p["extra"].string).fontWeight(
                            p["extra"].string.hasPrefix("Limit reached") ? .bold : .regular
                        ).foregroundColor(
                            p["extra"].string.hasPrefix("Limit reached") ? Color(panelHex: "f87171") : .panelMuted)
                        Spacer()
                        Text(p["error"].string).foregroundColor(.red)
                    }.font(.system(size: 11)).frame(height: 14)
                }
            }.lineLimit(1).minimumScaleFactor(0.5).monospacedDigit()
        }.padding(.horizontal, compact ? 11 : 15).padding(.vertical, compact ? 9 : 11)
            .background(
                Canvas { ctx, size in
                    ctx.fill(Path(CGRect(origin: .zero, size: size)), with: .color(.primary.opacity(11.0 / 255)))
                    ctx.withCGContext { c in
                        let tint = UIColor(color)
                        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
                            let gradient = CGGradient(
                                colorsSpace: space,
                                colors: [
                                    tint.withAlphaComponent(0.13).cgColor, tint.withAlphaComponent(0).cgColor,
                                ] as CFArray, locations: [0, 1])
                        else { return }
                        c.translateBy(x: size.width / 2, y: 1)
                        c.scaleBy(x: max(1, size.width - 2) * 0.63, y: max(1, size.height - 2) * 0.49)
                        c.drawRadialGradient(
                            gradient, startCenter: .zero, startRadius: 0, endCenter: .zero, endRadius: 1, options: [])
                    }
                }
            ).clipShape(shape).overlay(
                shape.strokeBorder(Color.primary.opacity(20.0 / 255)))
    }

    private func rings(_ limits: [Value], _ color: Color, _ compact: Bool, _ size: CGFloat, _ card: CGSize) -> some View
    {
        GeometryReader { geo in
            let stacked = !compact && card.width <= card.height * 0.75
            let cols = stacked ? 1 : (compact && card.width < card.height * 2 ? 2 : limits.count)
            let rows = (limits.count + cols - 1) / cols
            let gap: CGFloat = compact ? 14 : min(28, max(6, min(card.width, card.height) * 0.03))
            let w = max(1, (geo.size.width + gap) / CGFloat(cols) - gap)
            let h = max(
                1,
                min(
                    stacked ? w + 69 : CGFloat.infinity,
                    (geo.size.height + (compact ? 6 : 0)) / CGFloat(rows) - (compact ? 6 : 0)))
            VStack(spacing: compact ? 6 : 0) {
                ForEach(0..<rows, id: \.self) { row in
                    HStack(spacing: gap) {
                        ForEach(0..<cols, id: \.self) { col in
                            let i = row * cols + col
                            if i < limits.count {
                                ring(limits[i], color, compact, size, card.height, stacked).frame(width: w, height: h)
                            }
                        }
                    }
                }
            }.frame(maxWidth: .infinity, maxHeight: .infinity)
        }.padding(.top, compact ? 2 : 6).padding(.bottom, compact ? 2 : 0)
    }
    private func ring(_ limit: Value, _ color: Color, _ compact: Bool, _ size: CGFloat, _ h: CGFloat, _ stacked: Bool)
        -> some View
    {
        let now = Date()
        let pct = limit["percent"].double ?? 0
        let win = limit["windowSec"].double ?? 0
        let reset = limit["resetsAt"].double.map { Date(timeIntervalSince1970: $0 / 1000) }
        let left = reset?.timeIntervalSince(now) ?? 0
        let elapsed = win > 0 && reset != nil ? min(1, max(0, 1 - left / win)) : nil
        let shade =
            pct >= 95 || limit["severity"].string == "critical"
            ? Color(panelHex: "ef4444")
            : pct >= 80 || limit["severity"].string == "warning" ? Color(panelHex: "f59e0b") : color
        let label = limit["label"].string.replacingOccurrences(of: "5-hour", with: "5小时").replacingOccurrences(
            of: "Weekly", with: "每周")
        return VStack(spacing: 0) {
            GeometryReader { geo in
                let d = min(geo.size.height, geo.size.width)
                ZStack {
                    Canvas { context, size in
                        let center = CGPoint(x: size.width / 2, y: size.height / 2)
                        let radius = d * 0.42
                        let style = StrokeStyle(lineWidth: d * 0.09, lineCap: .round)
                        func arc(_ fraction: Double) -> Path {
                            var path = Path()
                            path.addArc(
                                center: center, radius: radius, startAngle: .degrees(-90),
                                endAngle: .degrees(360 * fraction - 90), clockwise: false)
                            return path
                        }
                        context.stroke(arc(1), with: .color(.primary.opacity(20.0 / 255)), style: style)
                        if pct > 0 { context.stroke(arc(min(1, pct / 100)), with: .color(shade), style: style) }
                        if let elapsed {
                            context.translateBy(x: center.x, y: center.y)
                            context.rotate(by: .degrees(360 * elapsed))
                            var mark = Path()
                            mark.move(to: CGPoint(x: 0, y: -radius - d * 0.07))
                            mark.addLine(to: CGPoint(x: 0, y: -radius + d * 0.07))
                            context.stroke(
                                mark, with: .color(.primary.opacity(0.85)),
                                style: StrokeStyle(lineWidth: d * 0.025, lineCap: .round))
                        }
                    }.frame(width: d, height: d)
                    HStack(spacing: 1) {
                        Text(limit["percent"].double == nil ? "—" : String(format: "%.0f", pct)).kerning(-0.0042 * d)
                            .offset(x: 0.5)
                            .font(.system(size: max(12, d * 0.21), weight: .medium))
                        Text("%").font(.system(size: max(6, d * 0.0945), weight: .medium)).foregroundColor(.panelMuted)
                    }
                }.frame(width: d * 0.84, height: d * 0.84).position(x: geo.size.width / 2, y: geo.size.height / 2)
            }
            if h > 120 {
                VStack(spacing: 0) {
                    Text(label).font(.system(size: compact ? size : size * 1.08, weight: .semibold)).frame(
                        height: compact ? ceil(size * 1.24) : ceil(size * 1.08 * 1.24))
                    if h > 175 && !compact && p["id"].string == "codex" {
                        Text(String(format: "剩余 %.0f%%", max(0, 100 - pct))).fontWeight(.semibold).foregroundColor(
                            Color(panelHex: "86efac")
                        )
                        .frame(height: 14)
                    }
                    if h > 175, let reset {
                        Text(resetTime(reset, now) + " · " + duration(left) + "后").font(
                            .system(size: compact ? size * 0.92 : size)
                        ).foregroundColor(compact ? .panelDim : .panelMuted).frame(
                            height: (size * (compact ? 1.15 : 1.25)).rounded())
                    } else if h > 175 && !limit["resetDescription"].string.isEmpty {
                        Text(limit["resetDescription"].string).foregroundColor(.panelMuted)
                    }
                    if h > 230, !compact, let elapsed {
                        let untilFull = (100 - pct) * win * elapsed / max(1, pct)
                        let fast = elapsed >= 0.04 && pct >= 1 && untilFull < left
                        let calm = elapsed < 0.04 || pct < 1 || pct - elapsed * 100 < -10
                        let early = pct - elapsed * 100 > 10
                        Text(
                            pct >= 100
                                ? "已达上限"
                                : fast
                                    ? "按当前速率：" + duration(untilFull) + "后用尽" : calm ? "余量充足" : early ? "使用较快" : "进度正常"
                        )
                        .foregroundColor(
                            fast || pct >= 100
                                ? Color(panelHex: "f87171")
                                : calm ? Color(panelHex: "86efac") : early ? Color(panelHex: "fbbf24") : .panelMuted
                        ).frame(height: 14).padding(.top, 2)
                    } else if h > 230, !compact, let expected = limit["expectedPercent"].double {
                        Text(String(format: "预期 %.0f%%", expected))
                    }
                }.font(.system(size: size)).padding(.top, compact ? 2 : size * 0.35).padding(.bottom, stacked ? 6 : 0)
            }
        }
    }
    private func duration(_ seconds: Double) -> String {
        let mins = max(0, Int(exactly: (seconds / 60).rounded()) ?? 0)
        if mins >= 1440 { return "\(mins/1440) 天 \(mins/60%24) 小时" }
        if mins >= 60 { return "\(mins/60) 小时 \(mins%60) 分钟" }
        return "\(mins) 分钟"
    }
    private func resetTime(_ date: Date, _ now: Date) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "zh_CN")
        f.dateFormat = Calendar.current.isDate(date, inSameDayAs: now) ? "HH:mm" : "EEE HH:mm"
        return f.string(from: date)
    }
    private func tokens(_ v: Value) -> String {
        guard let n = v.double else { return "—" }
        if n >= 1e6 { return String(format: "%.1fM", n / 1e6) }
        if n >= 1e3 { return String(format: "%.1fk", n / 1e3) }
        return v.string
    }
    @ViewBuilder
    private func details(_ c: Value, base: CGFloat) -> some View {
        let font = min(14, max(10.5, 5 + base * 0.015))
        let line = (font * 1.24).rounded()
        let model = !c["model"].string.isEmpty
        let total = c["totalTokens"].double != nil
        let breakdown = c["totalInput"].double != nil || c["totalOutput"].double != nil
        let context = c["lastInput"].double != nil && (c["contextWindow"].double ?? 0) > 0
        if model || total || breakdown || context {
            VStack(alignment: .leading, spacing: 2) {
                if model {
                    HStack(spacing: 6) {
                        Text("最近本地会话")
                        Spacer(minLength: 0)
                        Text(joined(c["model"].string, c["effort"].string)).fontWeight(.semibold).foregroundColor(
                            .panelText)
                    }.frame(height: line)
                }
                if total {
                    HStack(spacing: 6) {
                        Text("会话 Token 数")
                        Spacer(minLength: 0)
                        Text(tokens(c["totalTokens"])).fontWeight(.semibold).foregroundColor(.panelText)
                    }.frame(height: line)
                }
                if breakdown {
                    Text(
                        "输入 \(tokens(c["totalInput"])) · 输出 \(tokens(c["totalOutput"])) · 缓存 \(tokens(c["totalCached"])) · 推理 \(tokens(c["totalReasoning"]))"
                    )
                    .frame(height: line)
                }
                if context {
                    Text("上次输入 \(tokens(c["lastInput"])) / \(tokens(c["contextWindow"]))（上下文容量）").frame(height: line)
                }
            }.font(.system(size: font)).foregroundColor(.panelMuted).minimumScaleFactor(1).lineLimit(1)
                .padding(.top, 6).padding(.bottom, 5).frame(maxWidth: .infinity, alignment: .leading)
                .overlay(alignment: .top) { Rectangle().fill(Color.primary.opacity(20.0 / 255)).frame(height: 1) }
                .padding(.top, 6)
        }
    }
}
