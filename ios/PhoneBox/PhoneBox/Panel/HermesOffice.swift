import PhoneBoxKit
import SwiftUI

struct HermesOffice: View {
    @ObservedObject var feed: PanelFeed
    let options: Value
    private var frame: Value { feed.value["hermes"] }
    private let labels = ["待办", "阻塞", "进行中", "完成"]
    private let colors: [Color] = [.secondary, .orange, .blue, .green]
    private func group(_ state: String) -> Int {
        switch state.lowercased() {
        case "blocked": return 1
        case "running", "doing", "in_progress", "active": return 2
        case "done", "completed", "archived": return 3
        default: return 0
        }
    }
    var body: some View {
        let agents = frame["agents"].list
        let keys = options["boards"].names.flatMap { $0.lowercased().components(separatedBy: .newlines) }.filter {
            !$0.isEmpty
        }
        let boards = frame["boards"].list.filter { b in
            keys.isEmpty
                || keys.contains(where: {
                    b["slug"].string.lowercased().contains($0) || $0 == b["name"].string.lowercased()
                })
        }
        GeometryReader { geo in
            let mode = options["view"].string
            let list = mode == "list" || (mode.or("auto") == "auto" && geo.size.width < 400)
            let cols = list ? 1 : max(1, Int(geo.size.width / 165))
            let cap = max(0, min(100, options["rows"].int())) * cols
            ServicePage("Hermes · " + (frame["online"].bool() ? "在线" : "离线"), "person.3") {
                if frame == .null { CardEmpty("请在电脑上启用 Hermes Office") }
                if options["show"].string != "kanban" && !agents.isEmpty {
                    let busy = agents.filter { $0["status"].string == "busy" }.count
                    Text("\(agents.count) 位助手 · \(busy) 位工作中").font(.caption)
                    LazyVGrid(columns: Array(repeating: GridItem(.flexible()), count: cols)) {
                        ForEach(Array(agents.indices.prefix(cap > 0 ? cap : agents.count)), id: \.self) { i in
                            agent(agents[i], list)
                        }
                    }
                    if cap > 0 && cap < agents.count { Text("另有 \(agents.count-cap) 位助手") }
                }
                if options["show"].string != "agents" {
                    ServiceRows(boards, "没有匹配看板") { board($0) }
                }
            }
        }
    }
    private func agent(_ a: Value, _ compact: Bool) -> some View {
        let status = a["status"].string
        let color: Color = status == "busy" ? .green : status == "idle" ? .orange : .secondary
        let cost = a["cost"].double.map { String(format: "$%.2f", $0) } ?? ""
        return VStack(alignment: .leading, spacing: 5) {
            HStack {
                Image(systemName: compact ? "circle.fill" : "person.crop.circle.fill").foregroundColor(color)
                Text(a["name"].string).bold().lineLimit(1)
                Spacer()
                Text(status).font(.caption).foregroundColor(color)
            }
            Text(joined(a["tokens"].string + " tokens", cost, moment(a["lastActive"]))).font(.caption2)
            Text(joined(a["model"].string, "\(a["sessions"].int()) 个会话")).font(.caption).foregroundStyle(.secondary)
        }.padding(8).background(color.opacity(0.09), in: RoundedRectangle(cornerRadius: 10))
    }
    private func board(_ b: Value) -> some View {
        var counts = [0, 0, 0, 0]
        if case .object(let values) = b["counts"] {
            for (key, value) in values { counts[group(key)] += min(100_000_000, max(0, value.int())) }
        }
        let total = counts.reduce(0, +)
        let show = frame["titles"].bool() && options["tasks"].string != "counts"
        return VStack(alignment: .leading) {
            InfoRow(joined(b["icon"].string, b.first("name", "slug")), value: "\(counts[3]) / \(total)")
            GeometryReader { geo in
                HStack(spacing: 0) {
                    ForEach(labels.indices, id: \.self) { i in
                        colors[i].frame(width: geo.size.width * CGFloat(counts[i]) / CGFloat(max(1, total)))
                    }
                }
            }.frame(height: 6).clipShape(Capsule())
            LazyVGrid(columns: [GridItem(.adaptive(minimum: show ? 140 : 86))], alignment: .leading) {
                ForEach(labels.indices, id: \.self) { i in
                    let tasks = b["tasks"].list.filter { group($0["status"].string) == i }
                    VStack(alignment: .leading) {
                        Text("\(labels[i]) \(counts[i])").font(.caption.bold()).foregroundColor(colors[i])
                        if show {
                            ForEach(tasks.indices, id: \.self) { j in
                                DetailLine(tasks[j].first("title", "id"), tasks[j]["assignee"].string)
                            }
                        }
                        Spacer(minLength: 0)
                    }
                }
            }
        }
    }
}
