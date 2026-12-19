import PhoneBoxKit
import SwiftUI

enum RequestFilter: String, CaseIterable {
    case all = "全部", zero = "零命中", slow = "慢请求", failed = "失败"

    func includes(_ row: UsageRequest) -> Bool {
        switch self {
        case .all: return true
        case .zero: return row.isZero
        case .slow: return row.isSlow
        case .failed: return row.status == "failed"
        }
    }

    func count(_ rows: [UsageRequest]) -> String {
        switch self {
        case .zero where !rows.contains(where: { $0.hit != nil }),
             .slow where !rows.contains(where: { $0.duration != nil }),
             .failed where !rows.contains(where: { !$0.status.isEmpty }):
            return "—"
        default: return String(rows.filter(includes).count)
        }
    }
}

struct UsageRequestTable: View {
    @Environment(\.dinggaoStage) private var stage
    @Environment(\.panelReadingWidth) private var readingWidth
    let requests: [UsageRequest]?
    @State private var filter: RequestFilter = .all
    @State private var search = ""
    @State private var selected: String?
    @State private var oldestFirst = false

    var body: some View {
        GeometryReader { geo in
            let narrow = geo.size.width < 805 || readingWidth != nil
            let rows = requests ?? []
            let query = search.trimmingCharacters(in: .whitespacesAndNewlines)
            let matches = rows.filter { $0.matches(query) }
            let filtered = matches.filter(filter.includes)
            VStack(spacing: 0) {
                HStack(spacing: 10) {
                    Text("请求明细").panelFont(size: 16, weight: .bold)
                    if requests != nil {
                        Text("今日 \(filtered.count) 条").panelFont(size: 13, weight: .medium).foregroundColor(stage.inkSecondary)
                    }
                    Spacer(minLength: 0)
                    if !narrow, geo.size.width > 940, requests != nil {
                        Text("已知耗时 \(matches.filter { $0.duration != nil }.count)/\(matches.count)")
                            .font(.system(size: 12)).foregroundColor(stage.inkSecondary).lineLimit(1)
                    }
                    if !narrow || geo.size.width >= 470 { searchBar }
                    if !narrow { filters(matches) }
                }
                .padding(.horizontal, 13).frame(minHeight: 46)
                if narrow {
                    if geo.size.width < 470 { searchBar.padding(.horizontal, 12) }
                    ScrollView(.horizontal, showsIndicators: false) {
                        filters(matches).padding(.horizontal, 10)
                    }.frame(height: 42)
                }
                if !narrow {
                    Button { oldestFirst.toggle() } label: {
                        columns(nil, width: geo.size.width)
                            .frame(height: 32).background(stage.elevatedSurface)
                    }.buttonStyle(.plain).accessibilityLabel("时间排序，当前" + (oldestFirst ? "最早优先" : "最新优先"))
                }
                if filtered.isEmpty {
                    Text(requests == nil ? "当前 Mac 端未提供请求明细" : rows.isEmpty ? "今日暂无可用的逐次记录" : "没有符合条件的记录")
                        .foregroundColor(stage.inkSecondary).frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    ScrollViewReader { proxy in
                        ScrollView(.vertical) {
                            LazyVStack(spacing: 0) {
                                ForEach(oldestFirst ? Array(filtered.reversed()) : filtered) { row in
                                    VStack(spacing: 0) {
                                        Button {
                                            selected = selected == row.id ? nil : row.id
                                        } label: {
                                            Group {
                                                if narrow { compactRow(row) }
                                                else { columns(row, width: geo.size.width) }
                                            }
                                            .frame(minHeight: 44).contentShape(Rectangle())
                                        }.buttonStyle(.plain)
                                        if selected == row.id {
                                            expanded(row, all: rows, narrow: narrow)
                                        }
                                    }
                                    .background(selected == row.id ? stage.focalAccent.opacity(0.11) : Color.clear)
                                    .overlay(alignment: .top) { Rectangle().fill(stage.hairline).frame(height: 0.8) }
                                    .id(row.id)
                                }
                            }
                        }
                        .onChange(of: selected) { id in
                            if let id { DispatchQueue.main.async { proxy.scrollTo(id, anchor: .center) } }
                        }
                        .id(filter.rawValue + query + String(oldestFirst))
                    }
                }
            }
            .foregroundColor(stage.inkPrimary)
            .dinggaoChrome(cornerRadius: 16)
            .onChange(of: filter) { _ in selected = nil }
            .onChange(of: search) { _ in selected = nil }
        }
    }

    private var searchBar: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").foregroundColor(stage.inkSecondary)
            TextField("项目、对话或模型", text: $search)
                .textInputAutocapitalization(.never).disableAutocorrection(true)
            if !search.isEmpty {
                Button { search = "" } label: { Image(systemName: "xmark.circle.fill") }
                    .accessibilityLabel("清除搜索")
            }
        }
        .font(.system(size: 14)).padding(.horizontal, 9)
        .frame(maxWidth: 210, minHeight: 32)
        .background(RoundedRectangle(cornerRadius: 9).fill(stage.elevatedSurface))
    }

    private func filters(_ rows: [UsageRequest]) -> some View {
        HStack(spacing: 2) {
            ForEach(RequestFilter.allCases, id: \.self) { item in
                Button { filter = item } label: {
                    Text(item == .all ? item.rawValue : "\(item.rawValue) \(item.count(rows))")
                        .font(.system(size: 14, weight: .semibold)).monospacedDigit().lineLimit(1)
                        .foregroundColor(filter == item ? stage.accentPillForeground : stage.inkSecondary)
                        .padding(.horizontal, 9).frame(height: 29)
                        .background(RoundedRectangle(cornerRadius: 8).fill(filter == item ? stage.focalAccent.opacity(0.14) : Color.clear))
                        .frame(height: 40).contentShape(Rectangle())
                }.buttonStyle(.plain)
                .accessibilityAddTraits(filter == item ? .isSelected : [])
                .accessibilityHint(item == .slow ? "单次耗时至少 15 秒，含估算" : "只统计有对应数据的记录")
            }
        }.padding(.horizontal, 3).background(RoundedRectangle(cornerRadius: 10).fill(stage.insetSurface).frame(height: 35))
    }

    private func count(_ n: Int64?) -> String { n?.formatted(.number.locale(Locale(identifier: "en_US"))) ?? "—" }

    private func seconds(_ value: Double?, estimated: Bool = false) -> String {
        guard let value else { return "—" }
        return (estimated ? "≈" : "") + (value < 0.1 ? String(format: "%.0f ms", value * 1000) : String(format: "%.1f s", value))
    }

    private func status(_ raw: String) -> String {
        switch raw {
        case "failed": return "失败"
        case "cancelled": return "已取消"
        case "done": return "完成"
        default: return "—"
        }
    }

    private func tint(_ row: UsageRequest) -> Color {
        if row.isZero { return stage.danger }
        guard let hit = row.hit else { return stage.inkSecondary }
        return hit >= 90 ? DinggaoUsagePalette.okForeground(in: stage) : stage.inkPrimary
    }

    private func elapsed(_ row: UsageRequest) -> some View {
        let exception = row.status == "failed" || row.status == "cancelled"
        return Text(exception ? status(row.status) : seconds(row.duration, estimated: row.estimated))
            .foregroundColor(row.status == "failed" ? stage.danger : row.isSlow ? stage.warning : stage.inkPrimary)
    }

    private func columns(_ row: UsageRequest?, width: CGFloat) -> some View {
        let w = width - 26
        return HStack(spacing: 0) {
            Text(row?.time ?? (oldestFirst ? "时间 ↑" : "时间 ↓")).frame(width: w * 0.086, alignment: .leading)
            HStack(spacing: 6) {
                if let row {
                    Image(systemName: selected == row.id ? "chevron.down" : "chevron.right")
                        .font(.system(size: 10, weight: .bold)).foregroundColor(stage.inkSecondary)
                }
                Text(row?.title ?? "项目 / 对话").truncationMode(.middle)
            }.padding(.trailing, 8).frame(width: w * 0.225, alignment: .leading)
            Text(row?.model ?? "模型").padding(.trailing, 4).frame(width: w * 0.166, alignment: .leading)
            Text(row == nil ? "新输入" : count(row?.input)).frame(width: w * 0.093, alignment: .trailing)
            Text(row == nil ? "输出" : count(row?.output)).frame(width: w * 0.079, alignment: .trailing)
            Text(row == nil ? "缓存读取" : count(row?.cacheRead)).frame(width: w * 0.11, alignment: .trailing)
            HStack(spacing: 5) {
                if let row {
                    if let hit = row.hit, width > 910 {
                        ZStack(alignment: .leading) {
                            Capsule().fill(stage.hairlineStrong)
                            Capsule().fill(tint(row)).frame(width: CGFloat(hit) * 0.32)
                        }.frame(width: 32, height: 5)
                    }
                    Text(row.hit.map(DinggaoUsageFormat.percent) ?? "—").foregroundColor(tint(row)).bold()
                } else { Text("命中率") }
            }.frame(width: w * 0.131, alignment: .trailing)
            Group {
                if let row { elapsed(row) } else { Text("耗时 / 状态") }
            }.frame(width: w * 0.110, alignment: .trailing)
        }
        .font(.system(size: row == nil ? 14 : width < 930 ? 14 : 15, weight: row == nil ? .semibold : .medium))
        .monospacedDigit().lineLimit(1).minimumScaleFactor(0.82)
        .foregroundColor(row == nil ? stage.inkSecondary : stage.inkPrimary)
        .frame(width: width).contentShape(Rectangle())
    }

    private func compactRow(_ row: UsageRequest) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack {
                Text(row.time)
                Text(row.title).lineLimit(1)
                Spacer()
                elapsed(row)
            }
            Text("\(row.model) · 入 \(count(row.input)) · 出 \(count(row.output)) · 缓读 \(count(row.cacheRead))")
            Text("命中率 " + (row.hit.map(DinggaoUsageFormat.percent) ?? "—")).foregroundColor(tint(row))
        }.font(.subheadline).monospacedDigit().padding(.horizontal, 12).padding(.vertical, 9)
    }

    private func expanded(_ row: UsageRequest, all: [UsageRequest], narrow: Bool) -> some View {
        let conversation = all.filter { $0.session == row.session }
        let recent = Array(conversation.prefix(12).reversed())
        let hit = UsageRequest.hitRate(conversation).map(DinggaoUsageFormat.percent) ?? "—"
        let turn = row.turnDuration != nil || !row.turnStatus.isEmpty
        return VStack(alignment: .leading, spacing: 7) {
            Text("\(row.origin == "cindy" ? "Cindy" : "外部") · \(row.tool) · \(row.title) · \(row.model)")
                .fontWeight(.semibold).fixedSize(horizontal: false, vertical: true)
            Text("本次状态 \(status(row.status))　耗时 \(seconds(row.duration, estimated: row.estimated))　首 Token \(seconds(row.first))　输出 \(row.speed.map { String(format: "%.1f tok/s", $0) } ?? "—")　缓存写入 \(count(row.cacheWrite))")
            if turn {
                Text("整轮 \(status(row.turnStatus))　整轮耗时 \(seconds(row.turnDuration))　整轮首 Token \(seconds(row.turnFirst))")
            }
            if row.estimated { Text("≈ 由请求开始至最后一条响应记录估算") }
            if row.isSlow { Text("慢请求 · 单次耗时 ≥ 15 秒").foregroundColor(stage.warning) }
            if let index = conversation.firstIndex(where: { $0.id == row.id }) {
                let previous = conversation.dropFirst(index + 1).first
                if let previous, previous.model != "—", row.model != "—", previous.model != row.model {
                    Text("模型切换 · \(previous.model) → \(row.model)")
                }
                if row.isZero, index > 0, let next = conversation[index - 1].hit {
                    Text("本次未命中 · 下次命中率 \(DinggaoUsageFormat.percent(next))")
                }
            }
            HStack(spacing: narrow ? 4 : 8) {
                Text(narrow ? "今日 \(hit)" : "今日对话命中率 \(hit)")
                if !narrow { Text("· 最近 \(recent.count) 次（旧 → 新）") }
                ForEach(recent) { item in
                    RoundedRectangle(cornerRadius: 2)
                        .fill(item.hit == nil ? stage.hairlineStrong : tint(item))
                        .frame(width: narrow ? 6 : 14, height: 11)
                        .overlay(RoundedRectangle(cornerRadius: 2).stroke(item.id == row.id ? stage.inkPrimary : Color.clear, lineWidth: 1))
                        .accessibilityLabel(item.hit.map(DinggaoUsageFormat.percent) ?? "无数据")
                }
            }
        }.font(.system(size: 14)).monospacedDigit()
            .foregroundColor(stage.inkSecondary)
            .padding(.horizontal, 14).padding(.bottom, 12).frame(maxWidth: .infinity, alignment: .leading)
    }
}
