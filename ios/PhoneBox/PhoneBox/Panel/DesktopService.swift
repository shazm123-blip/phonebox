import PhoneBoxKit
import SwiftUI

struct DesktopService: View {
    let c: ServiceContext
    @State private var search = ""
    @State private var pending = Value.null
    @State private var clear = false
    @State private var period = ""
    @State private var output = Value.null
    private var d: Value { c.data }
    var body: some View {
        switch c.type {
        case "app-console": console
        case "apps": apps
        case "clipboard": clipboard
        case "computer-time": usage
        default: command
        }
    }
    private var command: some View {
        let value = output == .null ? d : output
        return ServicePage(c.o["title"].string.or("命令输出"), "terminal") {
            Text(value["output"].string.or(value["running"].bool() ? "执行中" : "没有输出")).font(
                .system(.body, design: .monospaced)
            ).textSelection(.enabled)
                .foregroundColor(value["ok"] == .flag(false) ? .orange : .primary)
            Text(joined(moment(value["at"]), value["durationMs"].string + " ms")).font(.caption)
            Button("重新运行") {
                Task {
                    output = await c.read("widget/" + c.page.encoded + "/" + c.widgetID.encoded + "?force=true")
                    c.refresh()
                }
            }.disabled(value["running"].bool())
        }.onChange(of: d) { _ in output = .null }
    }
    private var apps: some View {
        let pins = c.o["pinned"].names.map { $0.lowercased() }
        let rows = d["apps"].list.filter {
            search.isEmpty || $0["name"].string.localizedCaseInsensitiveContains(search)
        }.sorted {
            (pins.firstIndex(of: $0["name"].string.lowercased()) ?? Int.max)
                < (pins.firstIndex(of: $1["name"].string.lowercased()) ?? Int.max)
        }
        return ServicePage(c.o["title"].string.or("应用") + " · \(rows.count)", "square.grid.2x2") {
            if c.o["search"].bool(true) { TextField("搜索应用", text: $search).textFieldStyle(.roundedBorder) }
            if rows.isEmpty { CardEmpty(d.serviceError.or("暂无匹配应用")) }
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 90))]) {
                ForEach(rows.indices, id: \.self) { i in
                    let app = rows[i]
                    Button {
                        if c.o["confirm"].bool(true) { pending = app } else { open(app) }
                    } label: {
                        VStack {
                            AgentPicture(
                                client: c.model.client,
                                path: "apps/icon?id=" + app["id"].string.encoded, symbol: "app"
                            ).frame(width: 46, height: 46).cornerRadius(10)
                            Text(app["name"].string).font(.caption).lineLimit(2)
                        }
                    }.buttonStyle(.plain).id(app["id"].string)
                }
            }.disabled(!d["canOpen"].bool())
        }.confirmationDialog(
            "在电脑上打开 " + pending["name"].string + "？",
            isPresented: Binding(get: { pending != .null }, set: { if !$0 { pending = .null } })
        ) {
            let app = pending
            Button("打开") { open(app) }
        }
    }
    private func open(_ app: Value) { c.send("apps/open?id=" + app["id"].string.encoded) }
    private var clipboard: some View {
        let paste = c.o["paste"].bool()
        return ServicePage(c.o["title"].string.or("剪贴板"), "doc.on.clipboard") {
            if !d["windows"].bool(true) {
                CardEmpty("剪贴板历史需要 Windows")
            } else if !d["recording"].bool() {
                CardEmpty("请在电脑启用剪贴板记录")
            } else {
                ServiceRows(d["items"].list, "电脑上暂无复制记录") { row in
                    Button {
                        c.send("clipboard/" + row["id"].string.encoded + "?" + c.widget)
                    } label: {
                        HStack {
                            DetailLine(row["text"].string, joined(moment(row["at"]), row["chars"].string + " 字符"))
                            Text(paste ? "粘贴" : "复制")
                        }
                    }.buttonStyle(.plain)
                }
                Button("清空历史", role: .destructive) { clear = true }.disabled(d["items"].list.isEmpty)
            }
        }.confirmationDialog("清空电脑上的剪贴板历史？", isPresented: $clear) {
            Button("清空", role: .destructive) { c.send("clipboard/clear") }
        }
    }
    private var console: some View {
        let profile = d["profile"]
        let enabled = c.o["control"].bool() && d["control"].bool()
        let base = "console/" + profile["id"].string.encoded + "/"
        return ServicePage(profile["label"].string.or("应用控制台"), "keyboard") {
            if profile == .null {
                CardEmpty("当前应用没有控制配置")
            } else {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 88))]) {
                    ForEach(profile["keys"].list.indices, id: \.self) { i in
                        Button(profile["keys"].list[i].string) { c.send(base + "k\(i)?" + c.widget) }
                    }
                }.disabled(!enabled)
                if enabled && c.o["dial"].bool(true) {
                    HStack {
                        ForEach(["left", "press", "right"], id: \.self) { key in
                            if profile["dial"][key].bool() {
                                Button {
                                    c.send(base + "dial-" + key + "?" + c.widget + (key == "press" ? "" : "&times=1"))
                                } label: {
                                    Image(
                                        systemName: key == "press"
                                            ? "circle.fill"
                                            : key == "left" ? "arrow.counterclockwise" : "arrow.clockwise"
                                    ).frame(width: 44, height: 44)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    private var usage: some View {
        let key = period.or(c.o["period"].string.or("today"))
        let p = d[key]
        let days = d["days"].list
        let maxDay = max(1, days.compactMap { $0["sec"].double }.max() ?? 0)
        return ServicePage("电脑使用时间", "hourglass") {
            Picker("时间范围", selection: Binding(get: { key }, set: { period = $0 })) {
                Text("今天").tag("today")
                Text("本周").tag("week")
            }.pickerStyle(.segmented)
            if d["supported"] == .flag(false) {
                CardEmpty("电脑不支持用时统计")
            } else {
                Text(elapsed(p["sec"].double ?? 0)).font(.title.bold().monospacedDigit())
                if c.o["chart"].bool(true) && !days.isEmpty {
                    HStack(alignment: .bottom) {
                        ForEach(days.indices, id: \.self) { i in
                            VStack {
                                Capsule().fill(Color.accentColor).frame(
                                    height: max(2, 72 * (days[i]["sec"].double ?? 0) / maxDay))
                                Text(String(days[i]["date"].string.suffix(5))).font(.caption2).lineLimit(1)
                            }
                        }
                    }
                }
                ServiceRows(Array(p["apps"].list.prefix(max(1, c.o["count"].int(5))))) { row in
                    InfoRow(row["name"].string, value: elapsed(row["sec"].double ?? 0))
                    ProgressView(value: min(1, max(0, (row["sec"].double ?? 0) / max(1, p["sec"].double ?? 0))))
                }
            }
        }
    }
}

struct StockService: View {
    let c: ServiceContext
    @State private var page = 0
    var body: some View {
        let quotes = c.data["quotes"].list
        let charts = c.o["mode"].string == "chart"
        let grid = c.o["chartGrid"].string.or("2*4").split(whereSeparator: { $0 == "*" || $0 == "x" || $0 == "×" })
            .compactMap { Int($0) }
        let columns = min(5, max(1, grid.last ?? 2))
        let capacity = columns * max(1, min(5, grid.first ?? 2))
        let last = max(0, (quotes.count - 1) / capacity)
        let current = min(page, last)
        let rows = charts ? Array(quotes.dropFirst(current * capacity).prefix(capacity)) : quotes
        let forum = c.type == "guba"
        ServicePage(
            joined(
                forum ? "股吧 " + c.o["code"].string.or("002317") : "自选行情", moment(c.data["updated"]), c.data.serviceError
            ), "chart.xyaxis.line"
        ) {
            if forum {
                ServiceRows(c.data["posts"].list, "暂无帖子") { post in
                    DetailLine(
                        post["title"].string,
                        joined(
                            post["author"].string, post["time"].string, "阅读 " + post["reads"].string,
                            "评论 " + post["comments"].string))
                }
            } else if rows.isEmpty {
                CardEmpty("未配置自选股")
            } else if charts {
                if last > 0 {
                    HStack {
                        Button("上一页") { page = current - 1 }.disabled(current == 0)
                        Text("\(current+1)/\(last+1)")
                        Button("下一页") { page = current + 1 }.disabled(current == last)
                    }
                }
                LazyVGrid(columns: Array(repeating: GridItem(.flexible()), count: columns)) {
                    ForEach(rows.indices, id: \.self) { i in
                        StockTile(c: c, q: rows[i], chart: true).id(rows[i]["code"].string)
                    }
                }
            } else {
                ServiceRows(rows) { q in StockTile(c: c, q: q, chart: false) }
            }
        }
    }
}
private struct StockTile: View {
    let c: ServiceContext
    let q: Value
    let chart: Bool
    @State private var series = Value.null
    var body: some View {
        let pct = q["changePct"].double ?? 0
        let redUp = c.o["colours"].string != "green-up"
        let color: Color = pct == 0 ? .secondary : (pct > 0) == redUp ? .red : .green
        let prices = series["points"].list.compactMap { $0.list.last?.double }
        let base = series["prevClose"].double ?? prices.first ?? 0
        let extent = max(0.0001, prices.map { abs($0 - base) }.max() ?? 0)
        VStack {
            HStack {
                DetailLine(q["name"].string, q["code"].string)
                if !chart { Text(q["price"].string).bold() }
            }
            HStack {
                Text(chart ? q["price"].string : q["change"].string)
                Spacer()
                Text(q["changePct"].double == nil ? "—" : String(format: "%+.2f%%", pct))
            }.foregroundColor(color).font(.subheadline.bold().monospacedDigit()).lineLimit(1).minimumScaleFactor(0.6)
            if chart {
                if prices.isEmpty {
                    Text("暂无分时数据").font(.caption)
                } else {
                    ZStack {
                        Divider()
                        HistoryPlot(series: [prices.map { ($0 - base) / extent + 1 }], colors: [color], limit: 2)
                    }.frame(height: 85)
                    HStack {
                        Text(series["points"].list.first?.list.first?.string ?? "")
                        Spacer()
                        Text(series["points"].list.last?.list.first?.string ?? "")
                    }.font(.caption2)
                }
            }
        }.task(id: "\(c.visible)-\(q["code"])") {
            guard c.visible, chart else { return }
            while !Task.isCancelled {
                let d = await c.read("stocks/minutes?code=" + q["code"].string.encoded)
                if Task.isCancelled { return }
                if d != .null { series = d }
                try? await Task.sleep(nanoseconds: 60_000_000_000)
            }
        }
    }
}
