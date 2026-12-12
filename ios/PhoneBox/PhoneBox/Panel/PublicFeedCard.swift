import PhoneBoxKit
import SwiftUI

struct PublicFeedCard: View {
    let type: String
    let options, weather: Value
    let visible: Bool
    @Environment(\.scenePhase) private var phase
    @State private var rows: [Value] = []
    @State private var loading = true
    @State private var stale = false
    private var base: String { options["base"].string.uppercased().or("EUR") }
    private var currency: String { options["currency"].string.lowercased().or("usd") }
    private var title: String {
        switch type {
        case "air": return joined("空气质量", weather["city"].string)
        case "exchange": return "汇率 · 1 " + base
        case "crypto": return "加密货币 · " + currency.uppercased() + " · 24h / 7d"
        default: return "Hacker News"
        }
    }
    var body: some View {
        ServicePage(title, type == "air" ? "wind" : type == "hackernews" ? "newspaper" : "chart.line.uptrend.xyaxis") {
            if rows.isEmpty {
                CardEmpty(loading ? "正在加载" : "暂无数据")
            } else {
                if stale { Label("更新失败，显示上次数据", systemImage: "clock").font(.caption).foregroundColor(.orange) }
                switch type {
                case "air": air(rows[0])
                case "hackernews": stories
                default: ServiceRows(rows) { row in market(row) }
                }
            }
        }.task(id: "\(visible && phase == .active)-\(type)-\(options)-\(weather)") {
            guard visible && phase == .active else { return }
            while !Task.isCancelled {
                let result = await PanelPublicFeed(type: type, options: options, weather: weather).load()
                if Task.isCancelled { return }
                loading = false
                stale = result.isEmpty
                if !stale && rows != result { rows = result }
                let seconds =
                    stale ? 60 : type == "exchange" ? 3600 : type == "air" ? 1800 : type == "hackernews" ? 900 : 300
                try? await Task.sleep(nanoseconds: UInt64(seconds) * 1_000_000_000)
            }
        }.onChange(of: options) { _ in
            rows = []
            loading = true
        }
        .onChange(of: weather) { _ in
            if type == "air" {
                rows = []
                loading = true
            }
        }
    }
    private func air(_ value: Value) -> some View {
        let aqi = max(0, value["european_aqi"].int())
        let band = max(0, min(5, (aqi - 1) / 20))
        let colors: [Color] = [.green, .mint, .yellow, .orange, .red, .purple]
        let names = ["优", "良", "中等", "较差", "很差", "极差"]
        return HStack {
            PanelRing(
                progress: Double(aqi) / 120, value: String(aqi), title: names[band] + " · 欧洲 AQI", color: colors[band]
            ).frame(width: 126, height: 142)
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 90))]) {
                ForEach(["pm2_5", "pm10", "ozone", "nitrogen_dioxide"], id: \.self) { key in
                    if value[key].double != nil {
                        DetailLine(
                            ["pm2_5": "PM2.5", "pm10": "PM10", "ozone": "O₃", "nitrogen_dioxide": "NO₂"][key] ?? key,
                            value[key].string + " µg/m³")
                    }
                }
            }
        }
    }
    private var stories: some View {
        ForEach(rows.indices, id: \.self) { i in
            let item = rows[i]
            if let url = URL(string: "https://news.ycombinator.com/item?id=\(item["id"].int())") {
                Link(destination: url) {
                    HStack(alignment: .top) {
                        Text("\(i+1)").bold().monospacedDigit().frame(width: 26)
                        DetailLine(
                            item["title"].string,
                            joined(
                                URL(string: item["url"].string)?.host ?? "", "\(item["score"].int()) 分",
                                "\(item["descendants"].int()) 评论"))
                    }
                }.buttonStyle(.plain)
                Divider()
            }
        }
    }
    private func market(_ row: Value) -> some View {
        let crypto = type == "crypto"
        let values = (crypto ? row["sparkline_in_7d"]["price"] : row["history"]).list.compactMap(\.double)
        let price = crypto ? row["current_price"].double : row["price"].double
        let low = values.min() ?? 0
        let range = max(0.0000000001, (values.max() ?? 0) - low)
        let pct = crypto ? row["price_change_percentage_24h"].double : change(values)
        let color: Color = pct.map { $0 < 0 ? .red : .green } ?? .secondary
        return HStack {
            DetailLine(
                row["symbol"].string.uppercased(),
                crypto ? row["name"].string : joined(row["source"].string, row["date"].string))
            VStack(alignment: .trailing) {
                Text(price.map { String(format: crypto ? "%.7g" : "%.4f", $0) } ?? "—").bold()
                if price != nil, let pct {
                    Text(String(format: "%+.2f%%", pct)).font(.caption).foregroundColor(color)
                }
            }.monospacedDigit()
            if values.count > 1 {
                HistoryPlot(series: [values.map { ($0 - low) / range }], colors: [color], limit: 1).frame(
                    width: 80, height: 38)
            }
        }
    }
    private func change(_ values: [Double]) -> Double? {
        guard values.count > 1, let last = values.last, values[values.count - 2] > 0 else { return nil }
        return (last / values[values.count - 2] - 1) * 100
    }
}
