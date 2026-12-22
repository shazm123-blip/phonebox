import PhoneBoxKit
import SwiftUI
import UIKit

enum RequestFilter: String, CaseIterable {
    case all = "全部", zero = "零命中", slow = "慢请求", failed = "失败"

    func indices(_ list: UsageRequestList) -> [Int]? {
        switch self {
        case .all: return nil
        case .zero: return list.zero
        case .slow: return list.slow
        case .failed: return list.failed
        }
    }

    func count(_ list: UsageRequestList) -> String {
        if self == .all { return String(list.rows.count) }
        return indices(list).map { String($0.count) } ?? "—"
    }
}

/// Map visible offsets to the original rows without copying or reversing the full request history.
private struct DisplayedRequests: RandomAccessCollection {
    let list: UsageRequestList
    let offsets: [Int]?
    let oldestFirst: Bool
    let startIndex = 0
    var endIndex: Int { offsets?.count ?? list.rows.count }

    init(_ list: UsageRequestList, filter: RequestFilter, oldestFirst: Bool) {
        self.list = list
        self.oldestFirst = oldestFirst
        offsets = filter == .all ? nil : (filter.indices(list) ?? [])
    }

    func index(of id: String) -> Int? {
        guard let row = list.index(of: id) else { return nil }
        let i: Int
        if let offsets {
            guard let match = offsets.firstIndex(of: row) else { return nil }
            i = match
        } else {
            i = row
        }
        return oldestFirst ? endIndex - i - 1 : i
    }

    subscript(position: Int) -> UsageRequest {
        let i = oldestFirst ? endIndex - position - 1 : position
        return list.rows[offsets?[i] ?? i]
    }
}

// A single run-loop observation per tap, no continuously running display link.
final class UsageExpansion: ObservableObject {
    @Published private(set) var isExpanded = false
    private var started: CFTimeInterval?
    private(set) var timings: [UsageResizeSample] = []

    func toggle() {
        started = CACurrentMediaTime()
        isExpanded.toggle()
    }

    func didResize() {
        guard let start = started else { return }
        started = nil
        let layout = CACurrentMediaTime()
        let expanded = isExpanded
        let observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue,
                                                          false, CFIndex.max) { [weak self] _, _ in
            guard let self, let sample = UsageResizeSample(expanded: expanded, start: start,
                layoutEnd: layout, idle: CACurrentMediaTime()) else { return }
            if self.timings.count == 20 { self.timings.removeFirst() }
            self.timings.append(sample)
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }
}

struct UsageRequestTable: View {
    let requests: UsageRequestList?
    let expansion: UsageExpansion
    let origin: DinggaoUsageOriginFilter

    var body: some View {
        GeometryReader { geo in
            RequestContents(requests: requests, expansion: expansion, origin: origin, width: geo.size.width)
                .equatable()
                .onChange(of: geo.size.height) { _ in expansion.didResize() }
        }
    }
}

private struct RequestContents: View, Equatable {
    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.width == rhs.width && lhs.origin == rhs.origin
            && lhs.requests === rhs.requests && lhs.expansion === rhs.expansion
    }

    let requests: UsageRequestList?
    let expansion: UsageExpansion
    let origin: DinggaoUsageOriginFilter
    let width: CGFloat
    @Environment(\.dinggaoStage) private var stage
    @Environment(\.panelReadingWidth) private var readingWidth
    private static let empty = UsageRequestList([])
    private struct SearchKey: Equatable {
        let source: ObjectIdentifier
        let query: String
    }
    @State private var result: (query: String, list: UsageRequestList)?
    @State private var filter: RequestFilter = .all
    @State private var search = ""
    @State private var selected: String?
    @State private var oldestFirst = false

    var body: some View {
        let narrow = width < 805 || readingWidth != nil
        let source = requests ?? Self.empty
        let rows = source.rows
        let query = search.trimmingCharacters(in: .whitespacesAndNewlines)
        let searching = !query.isEmpty && requests != nil && result?.query != query
        let matches = query.isEmpty || requests == nil ? source : (result?.list ?? source)
        let filtered = DisplayedRequests(matches, filter: filter, oldestFirst: oldestFirst)
        let openID = selected
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Text("请求明细").panelFont(size: 16, weight: .bold)
                if requests != nil {
                    Text("今日 \(filtered.count) 条").panelFont(size: 13, weight: .medium).foregroundColor(stage.inkSecondary)
                }
                ExpansionButton(expansion: expansion, showLabel: width >= 900)
                Spacer(minLength: 0)
                if !narrow, width > 970, requests != nil {
                    Text("已知耗时 \(matches.knownDurations)/\(matches.rows.count)")
                        .font(.system(size: 12)).foregroundColor(stage.inkSecondary).lineLimit(1)
                }
                if !narrow || width >= 470 { searchBar }
                if !narrow { filters(matches) }
            }
            .padding(.horizontal, 13).frame(minHeight: 46)
            if narrow {
                if width < 470 { searchBar.padding(.horizontal, 12) }
                ScrollView(.horizontal, showsIndicators: false) {
                    filters(matches).padding(.horizontal, 10)
                }.frame(height: 42)
            }
            if !narrow {
                Button { oldestFirst.toggle() } label: {
                    columns(width: width)
                        .frame(height: 32).background(stage.elevatedSurface)
                }.buttonStyle(.plain).accessibilityLabel("时间排序，当前" + (oldestFirst ? "最早优先" : "最新优先"))
            }
            if searching {
                ProgressView("正在搜索…").frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if filtered.isEmpty {
                Text(requests == nil ? "当前 Mac 端未提供请求明细" : rows.isEmpty ? "今日暂无可用的逐次记录" : "没有符合条件的记录")
                    .foregroundColor(stage.inkSecondary).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if !narrow {
                RequestGrid(rows: filtered, source: source, stage: stage, width: width,
                            filter: filter, query: query, selected: $selected) { row in
                    AnyView(expanded(row, all: source, narrow: false)
                        .foregroundColor(stage.inkPrimary).frame(width: width)
                        .fixedSize(horizontal: false, vertical: true))
                }
            } else {
                ScrollViewReader { proxy in
                    ScrollView(.vertical) {
                        LazyVStack(spacing: 0) {
                            ForEach(filtered) { row in
                                VStack(spacing: 0) {
                                    Button {
                                        selected = openID == row.id ? nil : row.id
                                    } label: {
                                        compactRow(row)
                                        .frame(minHeight: 44).contentShape(Rectangle())
                                    }.buttonStyle(.plain)
                                    if openID == row.id {
                                        expanded(row, all: source, narrow: narrow)
                                    }
                                }
                                .background(openID == row.id ? stage.focalAccent.opacity(0.11) : Color.clear)
                                .overlay(alignment: .top) { Rectangle().fill(stage.hairline).frame(height: 0.8) }
                                .id(row.id)
                            }
                        }
                    }
                    .onChange(of: selected) { id in
                        if let id { DispatchQueue.main.async { proxy.scrollTo(id, anchor: .center) } }
                    }
                    .id(filter.rawValue + (query.isEmpty ? "" : result?.query ?? "") + String(oldestFirst))
                }
            }
        }
        .foregroundColor(stage.inkPrimary)
        .background { Color.clear.dinggaoChrome(cornerRadius: 16) }
        .task(id: SearchKey(source: ObjectIdentifier(source), query: query)) {
            guard !query.isEmpty, requests != nil else {
                if result != nil { result = nil }
                return
            }
            // Debounce typing, but don't delay a new snapshot for the same query.
            if result?.query != query { try? await Task.sleep(nanoseconds: 150_000_000) }
            guard !Task.isCancelled, let list = await source.searching(query), !Task.isCancelled else { return }
            result = (query, list)
        }
        .onChange(of: origin) { _ in
            result = nil
            filter = .all
            search = ""
            selected = nil
            oldestFirst = false
        }
        .onChange(of: filter) { _ in selected = nil }
        .onChange(of: search) { _ in selected = nil }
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

    private func filters(_ rows: UsageRequestList) -> some View {
        // Capture the value for this render so ForEach invalidates the selected pill.
        let activeFilter = filter
        return HStack(spacing: 2) {
            ForEach(RequestFilter.allCases, id: \.self) { item in
                Button { filter = item } label: {
                    Text(item == .all ? item.rawValue : "\(item.rawValue) \(item.count(rows))")
                        .font(.system(size: 14, weight: .semibold)).monospacedDigit().lineLimit(1)
                        .foregroundColor(activeFilter == item ? stage.accentPillForeground : stage.inkSecondary)
                        .padding(.horizontal, 9).frame(height: 29)
                        .background(RoundedRectangle(cornerRadius: 8).fill(activeFilter == item ? stage.focalAccent.opacity(0.14) : Color.clear))
                        .frame(height: 40).contentShape(Rectangle())
                }.buttonStyle(.plain)
                .accessibilityAddTraits(activeFilter == item ? .isSelected : [])
                .accessibilityHint(item == .slow ? "单次耗时至少 15 秒，含估算" : "只统计有对应数据的记录")
            }
        }.padding(.horizontal, 3).background(RoundedRectangle(cornerRadius: 10).fill(stage.insetSurface).frame(height: 35))
    }

    fileprivate static func count(_ n: Int64?) -> String { n?.formatted(.number.locale(Locale(identifier: "en_US"))) ?? "—" }

    fileprivate static func seconds(_ value: Double?, estimated: Bool = false) -> String {
        guard let value else { return "—" }
        return (estimated ? "≈" : "") + (value < 0.1 ? String(format: "%.0f ms", value * 1000) : String(format: "%.1f s", value))
    }

    fileprivate static func status(_ raw: String) -> String {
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
        return Text(exception ? Self.status(row.status) : Self.seconds(row.duration, estimated: row.estimated))
            .foregroundColor(row.status == "failed" ? stage.danger : row.isSlow ? stage.warning : stage.inkPrimary)
    }

    private func columns(width: CGFloat) -> some View {
        let widths = RequestGrid.widths
        let w = width - 26
        return HStack(spacing: 0) {
            Text(oldestFirst ? "时间 ↑" : "时间 ↓").frame(width: w * widths[0], alignment: .leading)
            Text("项目 / 对话").frame(width: w * widths[1], alignment: .leading)
            Text("模型").frame(width: w * widths[2], alignment: .leading)
            Text("新输入").frame(width: w * widths[3], alignment: .trailing)
            Text("输出").frame(width: w * widths[4], alignment: .trailing)
            Text("缓存读取").frame(width: w * widths[5], alignment: .trailing)
            Text("命中率").frame(width: w * widths[6], alignment: .trailing)
            Text("耗时 / 状态").frame(width: w * widths[7], alignment: .trailing)
        }
        .font(.system(size: 14, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.82)
        .foregroundColor(stage.inkSecondary)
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
            Text("\(row.model) · 入 \(Self.count(row.input)) · 出 \(Self.count(row.output)) · 缓读 \(Self.count(row.cacheRead))")
            Text("命中率 " + (row.hit.map(DinggaoUsageFormat.percent) ?? "—")).foregroundColor(tint(row))
        }.font(.subheadline).monospacedDigit().padding(.horizontal, 12).padding(.vertical, 9)
    }

    private func expanded(_ row: UsageRequest, all: UsageRequestList, narrow: Bool) -> some View {
        let conversation = all.conversation(for: row)
        let recent = conversation.recent
        let hit = conversation.hit.map(DinggaoUsageFormat.percent) ?? "—"
        let turn = row.turnDuration != nil || !row.turnStatus.isEmpty
        return VStack(alignment: .leading, spacing: 7) {
            Text("\(row.origin == "cindy" ? "Cindy" : "外部") · \(row.tool) · \(row.title) · \(row.model)　API \(row.estimateLabel)")
                .fontWeight(.semibold).fixedSize(horizontal: false, vertical: true)
            Text("本次状态 \(Self.status(row.status))　耗时 \(Self.seconds(row.duration, estimated: row.estimated))　首 Token \(Self.seconds(row.first))　输出 \(row.speed.map { String(format: "%.1f tok/s", $0) } ?? "—")　缓存写入 \(Self.count(row.cacheWrite))")
            if turn {
                Text("整轮 \(Self.status(row.turnStatus))　整轮耗时 \(Self.seconds(row.turnDuration))　整轮首 Token \(Self.seconds(row.turnFirst))")
            }
            if row.estimated { Text("≈ 由请求开始至最后一条响应记录估算") }
            if row.isSlow { Text("慢请求 · 单次耗时 ≥ 15 秒").foregroundColor(stage.warning) }
            if let previous = conversation.previous, previous.model != "—", row.model != "—", previous.model != row.model {
                Text("模型切换 · \(previous.model) → \(row.model)")
            }
            if row.isZero, let next = conversation.next?.hit {
                Text("本次未命中 · 下次命中率 \(DinggaoUsageFormat.percent(next))")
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

// Regular iPad layout has eight fixed columns. Reuse the visible native cells and
// only measure SwiftUI content for the one open detail. Narrow layouts keep Dynamic Type.
private struct RequestGrid: UIViewControllerRepresentable {
    static let widths: [CGFloat] = [0.086, 0.225, 0.166, 0.093, 0.079, 0.11, 0.131, 0.11]
    let rows: DisplayedRequests
    let source: UsageRequestList
    let stage: DinggaoStage
    let width: CGFloat
    let filter: RequestFilter
    let query: String
    @Binding var selected: String?
    let detail: (UsageRequest) -> AnyView

    func makeUIViewController(context: Context) -> Controller { Controller(style: .plain) }
    func updateUIViewController(_ controller: Controller, context: Context) { controller.apply(self) }

    final class Controller: UITableViewController {
        private var grid: RequestGrid?
        private var expanded: Int?
        private var detailHeight: CGFloat = 0
        private var host: UIHostingController<AnyView>?

        override func viewDidLoad() {
            super.viewDidLoad()
            tableView.backgroundColor = .clear
            tableView.separatorStyle = .none
            tableView.contentInsetAdjustmentBehavior = .never
            tableView.estimatedRowHeight = 44
            tableView.isPrefetchingEnabled = false
            tableView.register(RequestCell.self, forCellReuseIdentifier: "request")
        }

        func apply(_ next: RequestGrid) {
            loadViewIfNeeded()
            let reset = grid?.filter != next.filter || grid?.query != next.query
                || grid?.rows.oldestFirst != next.rows.oldestFirst
            let index = next.selected.flatMap { next.rows.index(of: $0) }
            let opened = index != nil && expanded != index
                && grid?.rows.list === next.rows.list
            guard reset || expanded != index || grid?.stage != next.stage || grid?.width != next.width
                    || grid?.rows.list !== next.rows.list || grid?.source !== next.source else { return }

            // When rows change in place (including sort), keep the scroll view
            // and cell hierarchy alive. No prepared off-screen cells can go stale.
            if expanded == nil, index == nil, grid?.rows.count == next.rows.count,
               reset || tableView.contentOffset.y <= 0 || grid?.rows.list === next.rows.list {
                grid = next
                if reset { tableView.contentOffset = .zero }
                for case let cell as RequestCell in tableView.visibleCells {
                    guard let path = tableView.indexPath(for: cell) else { continue }
                    cell.apply(next.rows[path.row], stage: next.stage, width: next.width, open: false)
                }
                return
            }

            // Keep the top visible request stationary as new requests arrive.
            let anchor = !reset && !opened && tableView.contentOffset.y > 0
                ? tableView.indexPathsForVisibleRows?.first : nil
            let anchorID = anchor.flatMap { grid?.rows[$0.row].id }
            let dy = anchor.map { tableView.contentOffset.y - tableView.rectForRow(at: $0).minY } ?? 0
            grid = next
            expanded = index
            host?.view.removeFromSuperview()
            if let index {
                let content = next.detail(next.rows[index])
                if let host {
                    host.rootView = content
                } else {
                    let child = UIHostingController(rootView: content)
                    child.view.backgroundColor = .clear
                    addChild(child)
                    child.didMove(toParent: self)
                    host = child
                }
                let size = CGSize(width: next.width, height: .greatestFiniteMagnitude)
                detailHeight = ceil(host?.view.sizeThatFits(size).height ?? 0)
            } else if let host {
                host.willMove(toParent: nil)
                host.removeFromParent()
                self.host = nil
            }
            tableView.reloadData()
            if reset {
                tableView.contentOffset = .zero
            } else if opened, let index {
                let alignment: UITableView.ScrollPosition = detailHeight + 44 > tableView.bounds.height ? .top : .middle
                tableView.scrollToRow(at: IndexPath(row: index, section: 0), at: alignment, animated: false)
            } else if let anchorID, let newIndex = next.rows.index(of: anchorID), newIndex != anchor?.row {
                let top = tableView.rectForRow(at: IndexPath(row: newIndex, section: 0)).minY
                tableView.contentOffset.y = max(0, top + dy)
            }
        }

        override func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
            grid?.rows.count ?? 0
        }

        override func tableView(_ tableView: UITableView, heightForRowAt indexPath: IndexPath) -> CGFloat {
            44 + (indexPath.row == expanded ? detailHeight : 0)
        }

        override func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
            let cell = tableView.dequeueReusableCell(withIdentifier: "request", for: indexPath) as! RequestCell
            guard let grid else { return cell }
            let open = indexPath.row == expanded
            cell.apply(grid.rows[indexPath.row], stage: grid.stage, width: grid.width, open: open)
            if open, let view = host?.view {
                view.frame = CGRect(x: 0, y: 44, width: grid.width, height: detailHeight)
                cell.contentView.addSubview(view)
                cell.detail = view
            }
            return cell
        }

        override func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
            guard let grid, grid.rows.indices.contains(indexPath.row) else { return }
            tableView.deselectRow(at: indexPath, animated: false)
            grid.selected = indexPath.row == expanded ? nil : grid.rows[indexPath.row].id
        }
    }
}

private final class RequestCell: UITableViewCell {
    private let fields = RequestGrid.widths.map { _ in UILabel() }
    private let arrow = UIImageView()
    private let track = UIView(), fill = UIView(), divider = UIView()
    weak var detail: UIView?
    private var last: (row: UsageRequest, stage: DinggaoStage, width: CGFloat, open: Bool)?

    override init(style: UITableViewCell.CellStyle, reuseIdentifier: String?) {
        super.init(style: style, reuseIdentifier: reuseIdentifier)
        selectionStyle = .none
        for (i, field) in fields.enumerated() {
            field.textAlignment = i < 3 ? .left : .right
            field.adjustsFontSizeToFitWidth = true
            field.minimumScaleFactor = 0.82
            if i == 1 { field.lineBreakMode = .byTruncatingMiddle }
            contentView.addSubview(field)
        }
        arrow.preferredSymbolConfiguration = UIImage.SymbolConfiguration(pointSize: 10, weight: .bold)
        track.layer.cornerRadius = 2.5
        fill.layer.cornerRadius = 2.5
        contentView.addSubview(arrow)
        contentView.addSubview(track)
        track.addSubview(fill)
        contentView.addSubview(divider)
        accessibilityTraits = .button
    }

    required init?(coder: NSCoder) { fatalError("Programmatic cell") }

    override func prepareForReuse() {
        super.prepareForReuse()
        if detail?.superview === contentView { detail?.removeFromSuperview() }
        detail = nil
    }

    func apply(_ row: UsageRequest, stage: DinggaoStage, width: CGFloat, open: Bool) {
        if let last, last.row == row, last.stage == stage, last.width == width, last.open == open { return }
        last = (row, stage, width, open)
        let ink = UIColor(stage.inkPrimary)
        let hit = row.hit
        let rateColor = row.isZero ? UIColor(stage.danger) : hit == nil ? UIColor(stage.inkSecondary)
            : (hit ?? 0) >= 90 ? UIColor(DinggaoUsagePalette.okForeground(in: stage)) : ink
        let exception = row.status == "failed" || row.status == "cancelled"
        let elapsed = exception ? RequestContents.status(row.status)
            : RequestContents.seconds(row.duration, estimated: row.estimated)
        let values = [row.time, row.title, row.model, RequestContents.count(row.input),
                      RequestContents.count(row.output), RequestContents.count(row.cacheRead),
                      hit.map(DinggaoUsageFormat.percent) ?? "—", elapsed]
        backgroundColor = open ? UIColor(stage.focalAccent.opacity(0.11)) : .clear
        isAccessibilityElement = !open
        accessibilityLabel = values.joined(separator: ", ")
        arrow.image = UIImage(systemName: open ? "chevron.down" : "chevron.right")
        arrow.tintColor = UIColor(stage.inkSecondary)
        divider.backgroundColor = UIColor(stage.hairline)
        divider.frame = CGRect(x: 0, y: 0, width: width, height: 0.8)
        let fontSize: CGFloat = width < 930 ? 14 : 15
        let font = UIFont.monospacedDigitSystemFont(ofSize: fontSize, weight: .medium)
        var x: CGFloat = 13
        for (i, label) in fields.enumerated() {
            let w = (width - 26) * RequestGrid.widths[i]
            let left: CGFloat = i == 1 ? 15 : 0
            let right: CGFloat = i == 1 ? 8 : i == 2 ? 4 : 0
            label.frame = CGRect(x: x + left, y: 0, width: w - left - right, height: 44)
            label.font = i == 6 ? .monospacedDigitSystemFont(ofSize: fontSize, weight: .bold) : font
            label.textColor = ink
            label.text = values[i]
            if i == 1 { arrow.frame = CGRect(x: x, y: 16, width: 9, height: 12) }
            if i == 6 {
                label.textColor = rateColor
                track.isHidden = hit == nil || width <= 910
                track.backgroundColor = UIColor(stage.hairlineStrong)
                track.frame = CGRect(x: x + w - label.intrinsicContentSize.width - 37, y: 19.5, width: 32, height: 5)
                fill.backgroundColor = rateColor
                fill.frame = CGRect(x: 0, y: 0, width: CGFloat(hit ?? 0) * 0.32, height: 5)
            }
            x += w
        }
        fields[7].textColor = row.status == "failed" ? UIColor(stage.danger) : row.isSlow ? UIColor(stage.warning) : ink
    }
}

private struct ExpansionButton: View {
    @Environment(\.dinggaoStage) private var stage
    @ObservedObject var expansion: UsageExpansion
    let showLabel: Bool

    var body: some View {
        let isExpanded = expansion.isExpanded
        Button {
            expansion.toggle()
        } label: {
            HStack(spacing: 4) {
                ZStack {
                    Image(systemName: "arrow.down.right.and.arrow.up.left").opacity(isExpanded ? 1 : 0)
                    Image(systemName: "arrow.up.left.and.arrow.down.right").opacity(isExpanded ? 0 : 1)
                }
                if showLabel { Text(isExpanded ? "收起" : "展开") }
            }
            .font(.system(size: 13, weight: .semibold))
            .foregroundColor(stage.accentPillForeground)
            .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(isExpanded ? "收起请求明细" : "展开请求明细")
    }
}
